//! The CirkaLang frontend of the shared driver: `.cirka` source files and
//! packages described by `cirka.toml` (FEAT-0205).
//!
//! Pipeline: parse + resolve (`cirkalang-resolve`) → elaborate and check
//! (`cirkalang-elab`, TT Lint in debug builds) → erase and lower to Core
//! (`cirkalang-lower`). Frontend dumps: `--dump=rn` (resolved program) and
//! `--dump=tt` (elaborated TT).

pub mod fmt;
pub mod lint;
pub mod lsp;
pub mod package;
pub mod repl;

use cirka_core::Program;
use cirka_diagnostics::{Diagnostic, SourceMap};
use cirka_driver::cli::FrontendOutput;
use cirka_driver::pipeline::{Options, SourceTests, dump_frontend, report_time, timed};
use cirkalang_resolve::rast;
use cirkalang_resolve::{Syntax, TestMode};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The version of the language implemented (`edition` in `cirka.toml`).
pub const EDITION: &str = "0.1.0";

/// Frontend stages accepted by `--dump=`.
pub const DUMPS: &[&str] = &["rn", "tt"];

/// Directory of the CirkaLang libraries: `CIRKA_LIB_DIR`, else
/// `../lib/cirkalang` next to the executable's directory (installed
/// layout), else the repository's `lib/cirkalang` (the source tree the
/// compiler was built from, else the checkout it runs in or from: the
/// executable's or the current directory's ancestors).
pub fn lib_dir() -> PathBuf {
    if let Ok(d) = std::env::var("CIRKA_LIB_DIR")
        && !d.is_empty()
    {
        return PathBuf::from(d);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        let cand = bin.join("../lib/cirkalang");
        if cirka_diagnostics::exact_case::ExactCase::new()
            .find(&cand, &["core", "Prelude.cirka"])
            .is_some()
        {
            return cand;
        }
    }
    let built = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang");
    if built.join("core/Prelude.cirka").exists() {
        return built;
    }
    // Not built here (a cross build): the libraries of the checkout the
    // compiler runs in or from.
    cirka_driver::config::dir_in_checkout("lib/cirkalang", "core/Prelude.cirka").unwrap_or(built)
}

/// Source roots of the libraries.
pub fn lib_roots() -> Vec<PathBuf> {
    // `vulkan`: `Vulkan` and the bindings `Vulkan.Sys` (spec-v0.0.6.md §3);
    // `linalg`: `Linalg` on OpenBLAS and LAPACKE (§4.2); `gui`: `Gui` and
    // its backends (21-gui-input-audio.md §1); `game`: `Game.*`, the common
    // layer of the 2D games (22-games-2d.md §2).
    vec![
        lib_dir().join("core"),
        lib_dir().join("std"),
        lib_dir().join("vulkan"),
        lib_dir().join("linalg"),
        lib_dir().join("gui"),
        lib_dir().join("game"),
    ]
}

/// The syntax that `cirka bindgen` writes without `--syntax=`: the
/// compiler's default ([`Syntax::DEFAULT`], 12-cirkalang.md §9.1 design
/// decision 15), so that the two change together (FEAT-0306, ADR-160).
/// The shared `cirka-bindgen` has its own type: it cannot depend on the
/// CirkaLang front end.
pub fn bindgen_syntax() -> cirka_bindgen::Syntax {
    // No wildcard: a new syntax is mapped here.
    match Syntax::DEFAULT {
        Syntax::Legacy => cirka_bindgen::Syntax::Legacy,
        Syntax::V2 => cirka_bindgen::Syntax::V2,
    }
}

/// Formats what `cirka bindgen` writes in the v2 syntax: the canonical
/// form of `cirka fmt` ([`cirkalang_fmt::format_v2`]; open item 32 of
/// 12-cirkalang.md §9.1). `cirka` passes it to the bindgen CLI, which the
/// shared `cirka-bindgen` cannot depend on. It runs as `cirka fmt` does,
/// on a thread with the compiler's stack. The error says why the text was
/// not formatted, and where in it.
pub fn format_bindgen_v2(text: &str) -> Result<String, String> {
    let go = || {
        let mut sm = SourceMap::new();
        let file = sm.add("bindgen.cirka", text.to_string());
        cirkalang_fmt::format_v2(file, text).map_err(|e| {
            let ds = e.into_diagnostics();
            let Some(d) = ds.iter().find(|d| d.is_error()).or(ds.first()) else {
                return "the formatter failed".to_string();
            };
            match d.primary_span().filter(|sp| !sp.is_dummy()) {
                Some(sp) => {
                    let (line, col) = sm.file(sp.file).line_col(sp.start);
                    format!("{} (line {line}, column {col})", d.message)
                }
                None => d.message.clone(),
            }
        })
    };
    let stack = cirka_driver::cli::STACK_SIZE;
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(stack);
                go()
            })
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("the formatter panicked".to_string()))
            })
            .unwrap_or_else(|_| go())
    })
}

/// The result of compiling a CirkaLang program.
pub struct Compiled {
    pub core: Program,
    /// Warnings (the program has no errors).
    pub warnings: Vec<Diagnostic>,
    /// With `--emit-header`: the C header of the program's exports
    /// (`cirkalang_lower::c_header`, FEAT-0313).
    pub header: Option<String>,
}

fn resolve_options(opts: &Options, syntax: Syntax) -> cirkalang_resolve::Options {
    cirkalang_resolve::Options {
        tests: match opts.tests {
            SourceTests::Strip => TestMode::Strip,
            SourceTests::Check => TestMode::Check,
            SourceTests::Run => TestMode::Run,
        },
        syntax,
        ..Default::default()
    }
}

/// Compiles the program whose `main` module is `main_file` down to Core.
/// Diagnostics refer to files added to `sm`.
pub fn compile(
    sm: &mut SourceMap,
    main_file: &Path,
    roots: &[PathBuf],
    opts: &Options,
    name: &str,
) -> Result<Compiled, Vec<Diagnostic>> {
    once_each(compile_file(sm, main_file, roots, opts, name))
}

/// The diagnostics of `r`, each once: a declaration that the compiler
/// copies is checked in each copy (BUG-0085).
fn once_each(r: Result<Compiled, Vec<Diagnostic>>) -> Result<Compiled, Vec<Diagnostic>> {
    match r {
        Ok(mut c) => {
            cirka_diagnostics::dedup(&mut c.warnings);
            Ok(c)
        }
        Err(mut ds) => {
            cirka_diagnostics::dedup(&mut ds);
            Err(ds)
        }
    }
}

fn compile_file(
    sm: &mut SourceMap,
    main_file: &Path,
    roots: &[PathBuf],
    opts: &Options,
    name: &str,
) -> Result<Compiled, Vec<Diagnostic>> {
    let flags = frontend_flags(opts).map_err(|d| vec![d])?;
    let ropts = resolve_options(opts, flags.syntax.unwrap_or_default());
    let rp = timed(opts, "parse and resolve", || {
        cirkalang_resolve::resolve_file(sm, main_file, roots, &ropts)
    })?;
    let libs = library_modules(sm, &rp);
    compile_resolved(sm, rp, &libs, opts, name)
}

/// [`compile`] whose modules read from the directories `libs` count as
/// library modules, like those of [`lib_dir`] (FEAT-0306): they may
/// declare `prim` and `trusted` (no E1009), and their proof obligations
/// are trusted. They are read in the program's syntax, before the
/// libraries of the compiler, so that a module of theirs replaces one of
/// the libraries: the test of `cirka fmt --to-v2` compiles programs with
/// the library modules it converted.
pub fn compile_with_library_dirs(
    sm: &mut SourceMap,
    main_file: &Path,
    libs: &[PathBuf],
    opts: &Options,
    name: &str,
) -> Result<Compiled, Vec<Diagnostic>> {
    let compiled = (|| {
        let flags = frontend_flags(opts).map_err(|d| vec![d])?;
        let ropts = resolve_options(opts, flags.syntax.unwrap_or_default());
        let mut roots = vec![
            main_file
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default(),
        ];
        roots.extend(libs.iter().cloned());
        let own_roots = roots.len();
        roots.extend(lib_roots());
        let mut loader = cirkalang_resolve::FsLoader::new(roots, own_roots);
        let rp = timed(opts, "parse and resolve", || {
            cirkalang_resolve::resolve_main(sm, main_file, &mut loader, &ropts)
        })?;
        let mut dirs = vec![lib_dir()];
        dirs.extend(libs.iter().cloned());
        let lib_mods = library_modules_in(sm, &rp, &dirs);
        compile_resolved(sm, rp, &lib_mods, opts, name)
    })();
    once_each(compiled)
}

/// The modules read from the libraries of the compiler (`lib_dir()`): the
/// core library and the standard library.
pub fn library_modules(sm: &SourceMap, rp: &rast::Program) -> HashSet<String> {
    library_modules_in(sm, rp, &[lib_dir()])
}

/// The modules read from the directories `dirs` (the libraries).
pub fn library_modules_in(sm: &SourceMap, rp: &rast::Program, dirs: &[PathBuf]) -> HashSet<String> {
    let dirs: Vec<PathBuf> = dirs
        .iter()
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .collect();
    rp.modules
        .iter()
        .filter(|m| {
            std::fs::canonicalize(&sm.file(m.file).name)
                .is_ok_and(|p| dirs.iter().any(|d| p.starts_with(d)))
        })
        .map(|m| m.name.clone())
        .collect()
}

/// Declarations that only the libraries of the compiler may contain
/// (spec-v0.0.1.md §5.6, BUG-0023): `prim`, whose implementation the
/// compiler gives, and `trusted` (spec-v0.0.5.md §4.2), whose result is
/// assumed. Some primitives rely on what the library proved before
/// calling them (`primArrayIndexProved` reads without a bounds check), so
/// a program declaring them, or assuming a false size, could break memory
/// safety.
fn library_only(rp: &rast::Program, libs: &HashSet<String>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for m in rp.modules.iter().filter(|m| !libs.contains(&m.name)) {
        for it in &m.items {
            match it {
                rast::Item::Prim(g, _) => out.push(
                    Diagnostic::error(format!(
                        "the primitive `{}` is declared outside the libraries",
                        rp.info(*g).name
                    ))
                    .with_code("E1009")
                    .with_label(
                        rp.info(*g).span,
                        "only `lib/cirkalang` may declare primitives",
                    )
                    .with_help("declare a function of another language in an `extern` block"),
                ),
                rast::Item::Def(d) if d.trusted.is_some() => out.push(
                    Diagnostic::error(format!(
                        "`{}` is trusted outside the libraries",
                        rp.info(d.name).name
                    ))
                    .with_code("E1009")
                    .with_label(
                        d.trusted.unwrap_or(d.span),
                        "only `lib/cirkalang` may assume what it does not prove",
                    )
                    .with_help("prove the contract, or check it at run time (`--contracts=check`)"),
                ),
                _ => {}
            }
        }
    }
    out
}

/// Compiles the package at `path` (a directory or its `cirka.toml`) and its
/// dependencies down to Core (FEAT-0214).
pub fn compile_package(
    sm: &mut SourceMap,
    path: &Path,
    opts: &Options,
) -> Result<Compiled, Vec<Diagnostic>> {
    once_each(compile_package_at(sm, path, opts))
}

fn compile_package_at(
    sm: &mut SourceMap,
    path: &Path,
    opts: &Options,
) -> Result<Compiled, Vec<Diagnostic>> {
    let flags = frontend_flags(opts).map_err(|d| vec![d])?;
    let w = package::Workspace::load(path).map_err(|e| vec![e])?;
    // `--syntax=` overrides the syntax of this package, not that of its
    // dependencies (FEAT-0304).
    let syntax = w.root_syntax(flags.syntax);
    let ropts = resolve_options(opts, syntax);
    let mut loader = w.loader(lib_roots(), syntax);
    let main = w.root.main_file();
    if !main.exists() && opts.tests == SourceTests::Strip {
        return Err(vec![
            Diagnostic::error(format!(
                "package `{}` is a library: it has no `src/Main.cirka` to run",
                w.root.name
            ))
            .with_code("E1107")
            .with_help("check it with `cirka check` or run its tests with `cirka test`"),
        ]);
    }
    let rp = if main.exists() {
        timed(opts, "parse and resolve", || {
            cirkalang_resolve::resolve_main(sm, &main, &mut loader, &ropts)
        })?
    } else {
        // A library: all its modules are checked and tested; there is
        // nothing to run (E1107 for `build` and `run`).
        let mods = w.root.modules();
        let end = match syntax {
            Syntax::Legacy => "",
            Syntax::V2 => ";",
        };
        let text: String = mods.iter().map(|m| format!("import {m}{end}\n")).collect();
        let id = sm.add(
            format!("{} (library)", w.root.src_dir().display()),
            text.clone(),
        );
        timed(opts, "parse and resolve", || {
            cirkalang_resolve::resolve_program(sm, id, &text, &mut loader, &ropts)
        })?
    };
    let libs = library_modules(sm, &rp);
    compile_resolved(sm, rp, &libs, opts, &w.root.name)
}

/// The frontend options.
struct Flags {
    /// `--contracts=off|check|verify` (spec-v0.0.4.md §4.3).
    contracts: cirkalang_check::Contracts,
    /// `--libraries=verify` (spec-v0.0.5.md §4.3): the proof obligations of
    /// the libraries are checked too (`--libraries=trust`, the default:
    /// their own tests verify them).
    verify_libraries: bool,
    /// `--extern-items=all` (spec-v0.0.6.md §1.10): the items of extern
    /// blocks that the program does not use are checked too
    /// (`--extern-items=used`, the default: only those it uses).
    every_extern_item: bool,
    /// `--syntax=legacy|v2` (FEAT-0304): the surface syntax of the
    /// program's own modules: those of the file's directory, or of the
    /// package being built, whatever its `cirka.toml` declares. Default:
    /// that declaration, else [`Syntax::DEFAULT`]. The dependencies and the
    /// libraries keep theirs.
    syntax: Option<Syntax>,
}

/// Parses the frontend options; others are unknown.
fn frontend_flags(opts: &Options) -> Result<Flags, Diagnostic> {
    let mut flags = Flags {
        contracts: cirkalang_check::Contracts::default(),
        verify_libraries: false,
        every_extern_item: false,
        syntax: None,
    };
    for f in &opts.frontend_flags {
        if let Some(v) = f.strip_prefix("--syntax=") {
            let Some(s) = Syntax::from_name(v) else {
                return Err(Diagnostic::error(format!("unknown syntax mode in `{f}`"))
                    .with_help("use `--syntax=legacy` or `--syntax=v2`"));
            };
            flags.syntax = Some(s);
            continue;
        }
        if let Some(v) = f.strip_prefix("--extern-items=") {
            flags.every_extern_item = match v {
                "all" => true,
                "used" => false,
                _ => {
                    return Err(
                        Diagnostic::error(format!("unknown extern items mode in `{f}`"))
                            .with_help("use `--extern-items=used` or `--extern-items=all`"),
                    );
                }
            };
            continue;
        }
        if let Some(v) = f.strip_prefix("--libraries=") {
            flags.verify_libraries = match v {
                "verify" => true,
                "trust" => false,
                _ => {
                    return Err(
                        Diagnostic::error(format!("unknown libraries mode in `{f}`"))
                            .with_help("use `--libraries=trust` or `--libraries=verify`"),
                    );
                }
            };
            continue;
        }
        let parsed = f
            .strip_prefix("--contracts=")
            .and_then(cirkalang_check::Contracts::parse);
        match parsed {
            Some(m) => flags.contracts = m,
            None if f.starts_with("--contracts=") => {
                return Err(
                    Diagnostic::error(format!("unknown contracts mode in `{f}`")).with_help(
                        "use `--contracts=verify`, `--contracts=check` or `--contracts=off`",
                    ),
                );
            }
            None => return Err(Diagnostic::error(format!("unknown option `{f}`"))),
        }
    }
    Ok(flags)
}

/// The stage name of the time spent in `z3` processes during the stage
/// "totality and refinements" (part of it, not after it).
pub const SOLVER_STAGE: &str = "SMT solver (part of totality and refinements)";

fn compile_resolved(
    sm: &SourceMap,
    rp: rast::Program,
    libs: &HashSet<String>,
    opts: &Options,
    name: &str,
) -> Result<Compiled, Vec<Diagnostic>> {
    let errs = library_only(&rp, libs);
    if !errs.is_empty() {
        return Err(errs);
    }
    dump_frontend(opts, "rn", name, "rn", || {
        cirkalang_resolve::print::print_program(&rp)
    })?;
    let flags = frontend_flags(opts).map_err(|d| vec![d])?;
    let el = timed(opts, "elaborate", || {
        cirkalang_elab::elaborate_in(&rp, sm, flags.every_extern_item)
    });
    let (errors, warnings): (Vec<Diagnostic>, Vec<Diagnostic>) =
        el.diags.into_iter().partition(|d| d.is_error());
    let Some(mut tt) = el.program else {
        let mut all = errors;
        all.extend(warnings);
        return Err(all);
    };
    dump_frontend(opts, "tt", name, "tt", || {
        cirkalang_elab::tt::print_program(&tt)
    })?;
    // Totality and refinements (spec-v0.0.4.md §1, §3, §4). The libraries'
    // obligations are verified by their own tests (spec-v0.0.5.md §4.3).
    let mode = flags.contracts;
    let verified = if flags.verify_libraries {
        HashSet::new()
    } else {
        libs.clone()
    };
    let solver_before = cirka_smt::stats();
    let checked = timed(opts, "totality and refinements", || {
        cirkalang_check::check_with(
            &rp,
            &tt,
            Some(opts.build_dir.join("verify")),
            mode,
            &verified,
        )
    });
    // The part of it spent waiting for Z3 (FEAT-0309).
    let solver = cirka_smt::stats().since(solver_before);
    report_time(opts, SOLVER_STAGE, solver.seconds());
    let (errors, more): (Vec<Diagnostic>, Vec<Diagnostic>) =
        checked.diags.into_iter().partition(|d| d.is_error());
    let mut warnings = warnings;
    warnings.extend(more);
    if !errors.is_empty() {
        let mut all = errors;
        all.extend(warnings);
        return Err(all);
    }
    if !checked.unproved.is_empty() {
        cirkalang_check::insert_checks(&mut tt, &checked.unproved);
    }
    // Every refinement is now proved or checked at run time (spec-v0.0.4.md
    // §5); with `off`, nothing is.
    tt.proofs_trusted = mode != cirkalang_check::Contracts::Off;
    // A library (no `main`) can be checked: its Core is still linted.
    if tt.main.is_none() && opts.tests != SourceTests::Check {
        let root = rp.modules.last();
        // The help is written in the syntax of the root module.
        let help = match root.map(|m| m.syntax) {
            Some(cirkalang_resolve::Syntax::Legacy) => "define `main : IO ()`",
            _ => "define `fn main() -> IO ()`",
        };
        let root = root.map(|m| m.name.clone()).unwrap_or_default();
        return Err(vec![
            Diagnostic::error(format!("module `{root}` has no `main`"))
                .with_code("E1107")
                .with_help(help),
        ]);
    }
    let core = timed(opts, "lower to Core", || {
        cirkalang_lower::lower_unlinted(&tt)
    })?;
    // The C header of the exports (`--emit-header`), named by its file.
    let header = match &opts.emit_header {
        Some(path) => {
            let file = path
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("exports.h");
            Some(cirkalang_lower::c_header(&tt, file)?)
        }
        None => None,
    };
    // The whole program, libraries included, is linted in debug builds;
    // every build lints what runs, after `Core cleanups` (ADR-214).
    if cirka_driver::pipeline::build_frontend_lints().whole_program {
        timed(opts, "Core lint (whole program)", || {
            cirkalang_lower::lint(&core)
        })?;
    }
    Ok(Compiled {
        core,
        warnings,
        header,
    })
}

/// What the driver's in-process cache of compiles needs of this front end
/// (`cirka_driver::cache`, FEAT-0309, ADR-213): a `.cirka` main file looks
/// up its modules in its own directory, then in [`lib_roots`].
pub fn cache_spec() -> cirka_driver::cache::FrontendSpec {
    fn roots(main: &Path) -> Vec<PathBuf> {
        let mut v = vec![main.parent().map(Path::to_path_buf).unwrap_or_default()];
        v.extend(lib_roots());
        v
    }
    cirka_driver::cache::FrontendSpec {
        frontend,
        module_exts: &["cirka"],
        roots,
    }
}

/// The frontend callback of `cirka_driver::cli::main`: the driver reports
/// the warnings.
pub fn frontend(
    sm: &mut SourceMap,
    path: &Path,
    opts: &Options,
) -> Option<Result<FrontendOutput, Vec<Diagnostic>>> {
    if let Some(st) = opts
        .frontend_dumps
        .iter()
        .find(|s| *s != "all" && !DUMPS.contains(&s.as_str()))
    {
        return Some(Err(vec![Diagnostic::error(format!(
            "unknown dump stage `{st}` (frontend stages: {})",
            DUMPS.join(", ")
        ))]));
    }
    if let Err(d) = frontend_flags(opts) {
        return Some(Err(vec![d]));
    }
    let compiled = if path.is_dir() || path.file_name().is_some_and(|f| f == "cirka.toml") {
        compile_package(sm, path, opts)
    } else if path.extension().is_some_and(|e| e == "cirka") {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("out")
            .to_string();
        compile(sm, path, &lib_roots(), opts, &stem)
    } else {
        return None;
    };
    Some(compiled.map(|c| FrontendOutput {
        program: c.core,
        warnings: c.warnings,
        header: c.header,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirka_diagnostics::{Style, render};

    fn opts(flags: &[&str], dir: &Path) -> Options {
        let mut o = Options::new("t");
        o.frontend_flags = flags.iter().map(|f| f.to_string()).collect();
        o.build_dir = dir.join("_build");
        o
    }

    #[test]
    fn parses_the_syntax_flag() {
        let d = Path::new("unused");
        let syntax = |flags: &[&str]| frontend_flags(&opts(flags, d)).map(|f| f.syntax);
        assert_eq!(syntax(&[]), Ok(None));
        assert_eq!(syntax(&["--syntax=v2"]), Ok(Some(Syntax::V2)));
        assert_eq!(
            syntax(&["--syntax=v2", "--syntax=legacy"]),
            Ok(Some(Syntax::Legacy))
        );
        let Err(e) = syntax(&["--syntax=v3"]) else {
            panic!("`--syntax=v3` was accepted");
        };
        assert_eq!(e.message, "unknown syntax mode in `--syntax=v3`");
        assert!(
            e.help.iter().any(|h| h.contains("`--syntax=v2`")),
            "{:?}",
            e.help
        );
        // One default, for the flag, the packages and the resolver.
        assert_eq!(Syntax::DEFAULT, Syntax::V2);
        assert_eq!(Syntax::default(), Syntax::DEFAULT);
        assert_eq!(
            cirkalang_resolve::Options::default().syntax,
            Syntax::DEFAULT
        );
    }

    /// `cirka bindgen --syntax=v2` writes the canonical form of `cirka
    /// fmt` (open item 32 of 12-cirkalang.md §9.1): the hook formats, and
    /// says where a text that it cannot format goes wrong.
    #[test]
    fn bindgen_v2_output_is_formatted_by_fmt() {
        let src = "module M;\n\n\n\nextern \"C\" {\n    fn   f(x : CInt) -> IO CInt;\n}\n";
        let out = format_bindgen_v2(src).unwrap();
        assert_ne!(out, src);
        assert_eq!(format_bindgen_v2(&out).as_deref(), Ok(out.as_str()));
        let e = format_bindgen_v2("extern \"C\" {\n  fn f(x : CInt) -> ;\n}\n").unwrap_err();
        assert!(e.contains(" (line 2, column "), "{e}");
    }

    /// `cirka bindgen` writes the compiler's default syntax (FEAT-0306).
    #[test]
    fn bindgen_follows_the_default_syntax() {
        assert_eq!(bindgen_syntax().name(), Syntax::DEFAULT.name());
        for s in [Syntax::Legacy, Syntax::V2] {
            assert_eq!(
                cirka_bindgen::Syntax::from_name(s.name()).map(|b| b.name()),
                Some(s.name())
            );
        }
    }

    const V2_MAIN: &str = r#"module Main;

data Shape { Circle Int; Rect Int Int; }

fn area(s : Shape) -> Int {
  match s {
    Circle r => 3 * r * r;
    Rect w h => w * h;
  }
}

fn sumAreas(xs : List Shape) -> Int {
  match xs {
    Nil => 0;
    x :: rest => area x + sumAreas rest;
  }
}

fn main() -> IO () {
  do {
    let shapes = [Circle 1, Rect 2 3];
    putStrLn (showInt (sumAreas shapes));
    if (sumAreas shapes > 5) { putStrLn "big" } else { putStrLn "small" }
  }
}
"#;

    /// Data types with a sort whose constructors have fields: they get the
    /// constructor types of the legacy syntax (`MkPair : a -> b -> Pair a
    /// b`), which the elaborator checks against the sort.
    const V2_SORTED_DATA: &str = r#"module Main;

data Pair(a : Type, b : Type) -> Type { MkPair a b; }

data LPair(a : LType, b : LType) -> LType { MkLPair a b; }

fn first[implicit a : Type, implicit b : Type](p : Pair a b) -> a {
  match p { MkPair x _ => x; }
}

fn main() -> IO () { putStrLn (showInt (first (MkPair 1 "one"))) }
"#;

    /// Compiles the program `src` with `flags` down to Core: the rendered
    /// errors, if any.
    fn compile_source(name: &str, src: &str, flags: &[&str]) -> Result<(), String> {
        let name = name.to_string();
        let src = src.to_string();
        let flags: Vec<String> = flags.iter().map(|f| f.to_string()).collect();
        let run = move || {
            let dir = std::env::temp_dir().join(format!("cirka-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("temporary directory");
            let main = dir.join("Main.cirka");
            std::fs::write(&main, src).expect("write Main.cirka");
            let flags: Vec<&str> = flags.iter().map(String::as_str).collect();
            let mut sm = SourceMap::new();
            let out = compile(&mut sm, &main, &lib_roots(), &opts(&flags, &dir), "Main")
                .map(|_| ())
                .map_err(|errs| {
                    errs.iter()
                        .map(|e| render(e, &sm, Style::Plain))
                        .collect::<String>()
                });
            let _ = std::fs::remove_dir_all(&dir);
            out
        };
        // The compiler runs on a large stack (cirka-driver).
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(run)
            .expect("spawn a thread")
            .join()
            .expect("the frontend does not panic")
    }

    /// The modules of the directories given to
    /// [`compile_with_library_dirs`] are library modules: they may be
    /// `trusted` (E1009 elsewhere), and they replace those of the libraries
    /// of the compiler (FEAT-0306).
    #[test]
    fn compile_with_library_dirs_counts_them_as_libraries() {
        let dir = std::env::temp_dir().join(format!("cirka-library-dirs-{}", std::process::id()));
        let lib = dir.join("lib");
        std::fs::create_dir_all(lib.join("Data")).unwrap();
        std::fs::write(
            lib.join("Extra.cirka"),
            "module Extra;\n\ntrusted fn one() -> Int { 1 }\n",
        )
        .unwrap();
        // A module that replaces `Data.Nat` of the libraries.
        std::fs::write(
            lib.join("Data/Nat.cirka"),
            "module Data.Nat;\n\nfn two() -> Int { 2 }\n",
        )
        .unwrap();
        let main = dir.join("Main.cirka");
        std::fs::write(
            &main,
            "module Main;\nimport Extra;\nimport Data.Nat;\nfn main() -> IO () { printInt (one + two) }\n",
        )
        .unwrap();
        let run = move || {
            let mut sm = SourceMap::new();
            // The modules are written in the v2 syntax: that of the
            // program, in which `compile_with_library_dirs` reads them, and
            // that of the libraries (`LIBRARY_SYNTAX`, FEAT-0307), in which
            // `compile` reads the root `lib` below.
            let o = opts(&["--syntax=v2"], &dir);
            let ok =
                compile_with_library_dirs(&mut sm, &main, std::slice::from_ref(&lib), &o, "Main")
                    .map(|_| ())
                    .map_err(|es| {
                        es.iter()
                            .map(|e| render(e, &sm, Style::Plain))
                            .collect::<String>()
                    });
            let mut roots = vec![lib.clone()];
            roots.extend(lib_roots());
            let mut sm = SourceMap::new();
            let elsewhere = compile(&mut sm, &main, &roots, &o, "Main")
                .map(|_| ())
                .map_err(|es| {
                    es.iter()
                        .map(|e| render(e, &sm, Style::Plain))
                        .collect::<String>()
                });
            let _ = std::fs::remove_dir_all(&dir);
            (ok, elsewhere)
        };
        let (ok, elsewhere) = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(run)
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(ok, Ok(()));
        let e = elsewhere.unwrap_err();
        assert!(
            e.contains("error[E1009]: `one` is trusted outside the libraries"),
            "{e}"
        );
    }

    /// A program in the v2 syntax goes through the whole frontend with the
    /// libraries (FEAT-0304), which are in the v2 syntax too (FEAT-0307).
    /// It needs no flag: v2 is the default syntax (FEAT-0307).
    #[test]
    fn compiles_a_program_in_the_v2_syntax() {
        assert_eq!(compile_source("v2", V2_MAIN, &[]), Ok(()));
        assert_eq!(compile_source("v2-flag", V2_MAIN, &["--syntax=v2"]), Ok(()));
        // `--syntax=legacy` does not read it, and says which syntax the
        // file is in (E1011, FEAT-0306).
        let e = compile_source("v2-legacy", V2_MAIN, &["--syntax=legacy"]).unwrap_err();
        assert!(
            e.contains("error[E1011]: this file is in the v2 syntax")
                && e.contains("`--syntax=v2`"),
            "{e}"
        );
        assert_eq!(e.matches("error").count(), 1, "{e}");
    }

    /// A program in the legacy syntax is read in the default syntax (v2)
    /// unless it says otherwise: E1011, whose help names `--syntax=legacy`
    /// and the conversion (FEAT-0307). With the flag it compiles.
    #[test]
    fn a_legacy_program_without_the_flag_is_one_e1011() {
        let legacy = "module Main\n\nmain : IO ()\nmain = printInt 42\n";
        let e = compile_source("legacy-default", legacy, &[]).unwrap_err();
        assert!(
            e.contains(
                "error[E1011]: this file is in the legacy syntax, but it is read in the v2 syntax"
            ),
            "{e}"
        );
        assert!(e.contains("`--syntax=legacy`"), "{e}");
        assert!(e.contains("`cirka fmt --to-v2`"), "{e}");
        assert_eq!(e.matches("error").count(), 1, "{e}");
        assert_eq!(
            compile_source("legacy-flag", legacy, &["--syntax=legacy"]),
            Ok(())
        );
    }

    #[test]
    fn compiles_data_types_with_a_sort_in_the_v2_syntax() {
        assert_eq!(
            compile_source("v2-sorted", V2_SORTED_DATA, &["--syntax=v2"]),
            Ok(())
        );
        // With indices, the constructors need their types: a syntax error,
        // not an internal one.
        let indexed = "data Vect(a : Type) -> (erased n : Nat) -> Type { VNil; VCons a; }\nfn main() -> IO () { pure () }\n";
        let e = compile_source("v2-indexed", indexed, &["--syntax=v2"]).unwrap_err();
        assert!(
            e.contains("E1002") && e.contains("`VNil : Vect a …;`"),
            "{e}"
        );
        assert!(!e.contains("internal"), "{e}");
    }

    /// In the v2 syntax a lower-case name that a type does not declare is
    /// an error that shows how to declare it, not an implicit argument
    /// (FEAT-0305): `nat` written for `Nat`.
    #[test]
    fn reports_undeclared_type_variables_in_the_v2_syntax() {
        let src = "fn addTwo(n : nat) -> nat { S (S n) }\n\
                   fn main() -> IO () { printInt (natToInt (addTwo Z)) }\n";
        let e = compile_source("v2-nat", src, &["--syntax=v2"]).unwrap_err();
        assert!(e.contains("error[E1101]: `nat` is not defined"), "{e}");
        assert!(e.contains("did you mean `Nat`?"), "{e}");
        assert!(e.contains("`fn addTwo[implicit nat : Type](…)`"), "{e}");
        assert_eq!(e.matches("error").count(), 1, "{e}");
        let fixed = src.replace("(n : nat) -> nat", "(n : Nat) -> Nat");
        assert_eq!(
            compile_source("v2-nat-fixed", &fixed, &["--syntax=v2"]),
            Ok(())
        );
        // The legacy syntax makes it an implicit argument, as before: the
        // error is the type's.
        let legacy = "module Main\naddTwo : nat -> nat\naddTwo n = S (S n)\n\
                      main : IO ()\nmain = printInt (natToInt (addTwo Z))\n";
        let e = compile_source("legacy-nat", legacy, &["--syntax=legacy"]).unwrap_err();
        assert!(!e.contains("E1101"), "{e}");
    }

    /// The code that `deriving` and `effect` generate declares its own
    /// variables, so it compiles in the v2 syntax too (FEAT-0305).
    #[test]
    fn compiles_generated_code_in_the_v2_syntax() {
        let src = r#"import Std.Effect;

data Box(a) deriving (Eq, Show) { MkBox a; }

effect Store(s : Type) {
  fn load() -> s;
  fn save(s) -> ();
}

fn bump[implicit es : List Type, Has (Store Int) es](k : Int) -> Eff es Int {
  do { n <- load; save (n + k); load }
}

fn main() -> IO () {
  do {
    putStrLn (show (MkBox 1));
    print (MkBox 2 == MkBox 2)
  }
}
"#;
        assert_eq!(
            compile_source("v2-generated", src, &["--syntax=v2"]),
            Ok(())
        );
        // A variable that an operation uses and the effect does not
        // declare: reported once, at the field of the handlers that has
        // the same type.
        let poly = "effect E { fn op(a) -> a; }\nfn main() -> IO () { pure () }\n";
        let e = compile_source("v2-effect-poly", poly, &["--syntax=v2"]).unwrap_err();
        assert_eq!(
            e.matches("error[E1101]: `a` is not defined").count(),
            2,
            "{e}"
        );
        assert_eq!(e.matches("error").count(), 2, "{e}");
        // The type of a constant of an extern block has no type variables:
        // no help to declare one.
        let ext = "extern \"C\" {\n  const LIMIT : int = 3;\n}\nfn main() -> IO () { pure () }\n";
        let e = compile_source("v2-extern-const", ext, &["--syntax=v2"]).unwrap_err();
        assert!(e.contains("error[E1101]: `int` is not defined"), "{e}");
        assert!(e.contains("did you mean `Int`?"), "{e}");
        assert!(!e.contains("type variable"), "{e}");
    }
}
