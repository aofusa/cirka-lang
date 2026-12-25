//! The shared pipeline from common Core to an executable (01-architecture.md
//! §1): Core Lint → dead code and cleanups → Core optimizations → Core→MIR
//! → Perceus → MIR verifier → LLVM IR → clang + runtime. Intermediate
//! results go to `_build/`.

use crate::Config;
use crate::native::{NativeOptions, RuntimeKind, link_ir};
use cirka_core::Program;
use cirka_diagnostics::Diagnostic;
use cirka_diagnostics::json::ErrorFormat;
use std::path::{Path, PathBuf};

/// Stages that can be dumped with `--dump=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Core,
    CoreOpt,
    Mir,
    MirOpt,
    Llvm,
}

impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::Core,
        Stage::CoreOpt,
        Stage::Mir,
        Stage::MirOpt,
        Stage::Llvm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Core => "core",
            Stage::CoreOpt => "core-opt",
            Stage::Mir => "mir",
            Stage::MirOpt => "mir-opt",
            Stage::Llvm => "llvm",
        }
    }

    /// File extension of the dump.
    pub fn ext(self) -> &'static str {
        match self {
            Stage::Core => "core",
            Stage::CoreOpt => "opt.core",
            Stage::Mir => "mir",
            Stage::MirOpt => "opt.mir",
            Stage::Llvm => "ll",
        }
    }

    pub fn from_name(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// What the frontend does with tests written in source files
/// (CirkaLang: 12-cirkalang.md §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SourceTests {
    /// Remove them (`build`, `run`).
    #[default]
    Strip,
    /// Keep and check them (`check`).
    Check,
    /// Build a test executable (`test`): its `main` lists the tests with
    /// `--list` and runs test number N given as the argument `N`.
    Run,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub tests: SourceTests,
    /// 0: no Core optimizations, clang -O0; 1 / 2: optimizations.
    pub opt_level: u8,
    pub runtime: RuntimeKind,
    pub dumps: Vec<Stage>,
    /// Dumps of frontend stages (e.g. `rn`, `tt`), checked by the frontend;
    /// `all` requests every stage.
    pub frontend_dumps: Vec<String>,
    /// Options of the form `--name=value` that the common driver does not
    /// know (e.g. aCHC's `--ownership=`), in order; checked by the frontend.
    pub frontend_flags: Vec<String>,
    /// Directory for intermediate files (default `_build/<name>`).
    pub build_dir: PathBuf,
    pub link_args: Vec<String>,
    /// `--time-passes`: print how long each stage takes (stderr).
    pub time_passes: bool,
    /// Where the stage times are also kept, in the process, for a caller
    /// that measures the stages itself (the edit-run benchmark,
    /// FEAT-0309). `None` (the CLI): only `time_passes` prints them.
    pub timings: Option<Timings>,
    /// `--unwind`: the unwinding mode's code also without a `catch`
    /// (measuring its cost and testing it, 07-backend.md §2).
    pub unwind: bool,
    /// `--error-format=human|json`: diagnostics (and `--time-passes`) as
    /// text or as JSON lines on stderr (FEAT-0306, ADR-161).
    pub error_format: ErrorFormat,
    /// `--interp`: the program runs on the MIR, so no LLVM IR is made
    /// ([`Output::llvm`] is empty) unless `--dump=llvm` asks for it
    /// (FEAT-0309).
    pub skip_llvm: bool,
    /// `--emit=`: what `build` makes. A library (`obj`, `staticlib`,
    /// `cdylib`) is compiled in library mode (ADR-236).
    pub emit: crate::native::Emit,
    /// `build --emit-header <path.h>`: also write the C header of the
    /// program's exports there (FEAT-0313). The frontend makes the text
    /// ([`crate::cli::FrontendOutput::header`]); the driver writes it
    /// after the program compiled.
    pub emit_header: Option<PathBuf>,
}

impl Options {
    pub fn new(name: &str) -> Options {
        Options {
            tests: SourceTests::Strip,
            opt_level: 2,
            runtime: RuntimeKind::Release,
            dumps: Vec::new(),
            frontend_dumps: Vec::new(),
            frontend_flags: Vec::new(),
            build_dir: PathBuf::from("_build").join(name),
            link_args: Vec::new(),
            time_passes: false,
            timings: None,
            unwind: false,
            error_format: ErrorFormat::Human,
            skip_llvm: false,
            emit: crate::native::Emit::Exe,
            emit_header: None,
        }
    }
}

/// Stage times kept in the process ([`Options::timings`]), in the order
/// the stages ended: what `--time-passes` prints, for a caller that reads
/// them (FEAT-0309). Clones share one record.
#[derive(Clone, Debug, Default)]
pub struct Timings(std::sync::Arc<std::sync::Mutex<Vec<(String, f64)>>>);

impl Timings {
    pub fn new() -> Timings {
        Timings::default()
    }

    /// Adds that the stage `stage` took `seconds`.
    pub fn record(&self, stage: &str, seconds: f64) {
        if let Ok(mut v) = self.0.lock() {
            v.push((stage.to_string(), seconds));
        }
    }

    /// The stages recorded so far (stage, seconds), emptying the record.
    pub fn take(&self) -> Vec<(String, f64)> {
        self.0
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
}

/// Reports that the stage `what` took `secs` seconds: with
/// `--time-passes`, on stderr (a `timing` record with
/// `--error-format=json`); in [`Options::timings`] when it is set.
pub fn report_time(opts: &Options, what: &str, secs: f64) {
    if let Some(t) = &opts.timings {
        t.record(what, secs);
    }
    if !opts.time_passes {
        return;
    }
    match opts.error_format {
        ErrorFormat::Human => eprintln!("time: {secs:>9.3} s  {what}"),
        ErrorFormat::Json => eprintln!("{}", cirka_diagnostics::json::timing_json(what, secs)),
    }
}

/// Runs the stage `what` and reports how long it took ([`report_time`]).
pub fn timed<T>(opts: &Options, what: &str, f: impl FnOnce() -> T) -> T {
    if !opts.time_passes && opts.timings.is_none() {
        return f();
    }
    let start = std::time::Instant::now();
    let r = f();
    report_time(opts, what, start.elapsed().as_secs_f64());
    r
}

/// Result of a successful compilation.
#[derive(Clone)]
pub struct Output {
    pub mir: cirka_mir::Module,
    /// Empty when the options skip it (`Options::skip_llvm`).
    pub llvm: String,
}

fn to_ice(d: Diagnostic) -> Diagnostic {
    Diagnostic::ice(d.message)
}

/// Writes the dump of `stage` when it was requested (`text` is only
/// printed then).
fn dump(
    opts: &Options,
    stage: Stage,
    name: &str,
    text: impl FnOnce() -> String,
) -> Result<(), Vec<Diagnostic>> {
    if !opts.dumps.contains(&stage) {
        return Ok(());
    }
    let p = opts.build_dir.join(format!("{name}.{}", stage.ext()));
    write_file(&p, &text())
}

/// Writes the dump of a frontend stage to `<build_dir>/<name>.<ext>` when
/// it was requested with `--dump=<stage>` (or `--dump=all`).
pub fn dump_frontend(
    opts: &Options,
    stage: &str,
    name: &str,
    ext: &str,
    text: impl FnOnce() -> String,
) -> Result<(), Vec<Diagnostic>> {
    if !opts.frontend_dumps.iter().any(|s| s == stage || s == "all") {
        return Ok(());
    }
    write_file(&opts.build_dir.join(format!("{name}.{ext}")), &text())
}

fn write_file(p: &Path, text: &str) -> Result<(), Vec<Diagnostic>> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| {
            vec![Diagnostic::error(format!(
                "cannot create {}: {e}",
                d.display()
            ))]
        })?;
    }
    std::fs::write(p, text).map_err(|e| {
        vec![Diagnostic::error(format!(
            "cannot write {}: {e}",
            p.display()
        ))]
    })
}

/// Where the Core a front end made is linted (ADR-214). A failure is an
/// ICE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontendLints {
    /// The whole program, the libraries included, by the front end right
    /// after making it (`Core lint (whole program)`).
    pub whole_program: bool,
    /// What can run, by [`compile_core`] after `Core cleanups`
    /// (`Core lint (after cleanups)`).
    pub after_cleanups: bool,
}

/// [`FrontendLints`] of a build with or without `debug_assertions`: a
/// debug build lints both, a release build only what can run.
pub fn frontend_lints(debug_assertions: bool) -> FrontendLints {
    FrontendLints {
        whole_program: debug_assertions,
        after_cleanups: true,
    }
}

/// [`frontend_lints`] of this build.
pub fn build_frontend_lints() -> FrontendLints {
    frontend_lints(cfg!(debug_assertions))
}

/// Core → LLVM IR. `user_core` is true when the Core came from a `.core`
/// file: it is linted here (Lint errors are user errors). A frontend lints
/// the Core it produces itself (a failure is an ICE), so it is not linted
/// twice (FEAT-0255).
pub fn compile_core(
    p: Program,
    name: &str,
    opts: &Options,
    user_core: bool,
) -> Result<Output, Vec<Diagnostic>> {
    let mut p = p;
    dump(opts, Stage::Core, name, || cirka_core::print_program(&p))?;
    if user_core {
        let errs = timed(opts, "Core lint", || cirka_core::lint::lint_program(&p));
        if !errs.is_empty() {
            return Err(errs);
        }
    }
    // Every build, unoptimized ones too, drops the library code `main`
    // never uses, then replaces each `cleanup` (MIR has none) by what the
    // rest of the program needs (06-ir.md §1.8).
    timed(opts, "Core cleanups", || {
        cirka_core::opt::resolve_cleanups(&mut p)
    })
    .map_err(|e| vec![to_ice(e)])?;
    // A frontend lints its whole Core in debug builds only; what runs is
    // linted here in every build (ADR-214). A failure is an ICE.
    if !user_core && build_frontend_lints().after_cleanups {
        let errs = timed(opts, "Core lint (after cleanups)", || {
            cirka_core::lint::lint_program(&p)
        });
        if !errs.is_empty() {
            return Err(errs
                .into_iter()
                .map(|d| Diagnostic::ice(format!("Core Lint after cleanups: {}", d.message)))
                .collect());
        }
    }
    if opts.opt_level > 0 {
        timed(opts, "Core optimizations", || {
            if opts.time_passes || opts.timings.is_some() {
                cirka_core::opt::optimize_reporting(&mut p, &mut |pass: &str, secs: f64| {
                    report_time(opts, &format!("Core opt: {pass}"), secs)
                })
                .map(|_| ())
            } else {
                cirka_core::opt::optimize(&mut p)
            }
        })
        .map_err(|e| vec![to_ice(e)])?;
    } else {
        // The optimizations give every top-level action the state token;
        // without them, those without parameters still get it: as CAFs
        // they would keep the actions they have run (BUG-0067).
        timed(opts, "IO actions", || cirka_core::io::split_actions(&mut p))
            .map_err(|e| vec![to_ice(e)])?;
    }
    dump(opts, Stage::CoreOpt, name, || cirka_core::print_program(&p))?;
    let mut m = timed(opts, "Core to MIR", || cirka_mir::lower::lower_program(&p))?;
    dump(opts, Stage::Mir, name, || cirka_mir::print_module(&m))?;
    timed(opts, "Perceus", || cirka_mir::perceus::run(&mut m));
    dump(opts, Stage::MirOpt, name, || cirka_mir::print_module(&m))?;
    let errs = timed(opts, "MIR verifier", || {
        cirka_mir::verify::verify_module(&m)
    });
    if !errs.is_empty() {
        return Err(errs.into_iter().map(to_ice).collect());
    }
    let llvm = if opts.skip_llvm && !opts.dumps.contains(&Stage::Llvm) {
        String::new()
    } else {
        timed(opts, "LLVM IR", || {
            cirka_codegen_llvm::emit(
                &m,
                cirka_codegen_llvm::Options {
                    unwind: opts.unwind,
                    library: opts.emit.is_library(),
                    ..opts.runtime.codegen_options()
                },
            )
        })
    };
    dump(opts, Stage::Llvm, name, || llvm.clone())?;
    Ok(Output { mir: m, llvm })
}

/// Links the LLVM IR of `out` into `exe`, or into the library of
/// `opts.emit` (ADR-236).
pub fn link(cfg: &Config, out: &Output, opts: &Options, exe: &Path) -> Result<(), Vec<Diagnostic>> {
    let nopts = NativeOptions {
        opt_level: opts.opt_level.min(3),
        runtime: opts.runtime,
        link_args: opts
            .link_args
            .iter()
            .cloned()
            .chain(crate::native::lib_args(&out.mir.libs))
            .collect(),
        unwind: opts.unwind,
    };
    timed(opts, "LLVM and linking", || {
        if opts.emit.is_library() {
            let exports: Vec<String> = out.mir.exports.iter().map(|x| x.symbol.clone()).collect();
            crate::native::link_library(
                cfg,
                &out.llvm,
                &opts.build_dir,
                exe,
                opts.emit,
                &nopts,
                &exports,
            )
        } else {
            link_ir(cfg, &out.llvm, &opts.build_dir, exe, &nopts)
        }
    })
    .map_err(|e| vec![Diagnostic::error(e)])
}

/// What the link of a C host needs besides the library (ADR-236,
/// 08-ffi.md §10): `--emit=obj` and `staticlib` do not link the program's
/// C libraries or the linker arguments (a `cdylib` does), and libm comes
/// before the Cirka object or archive too (BUG-0154). `None` for the other
/// outputs.
pub fn host_link_note(cfg: &Config, out: &Output, opts: &Options, lib: &Path) -> Option<String> {
    let mut flags = vec!["-lm".to_string(), lib.display().to_string()];
    match opts.emit {
        crate::native::Emit::Obj => flags.push(
            crate::native::find_pic_runtime(cfg, opts.runtime)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| {
                    // Not built yet: where `scripts/build-runtime.sh` puts
                    // the flavour (the debug one for `--runtime=debug`).
                    let (target, _) = opts.runtime.pic_dirs().unwrap_or(("target/rt-pic", "pic"));
                    format!("<{target}/release/libcirka_rt.a>")
                }),
        ),
        crate::native::Emit::Staticlib => {}
        _ => return None,
    }
    flags.extend(opts.link_args.iter().cloned());
    flags.extend(crate::native::lib_args(&out.mir.libs));
    flags.extend(["-lm".to_string(), "-lpthread".to_string()]);
    Some(format!("link the host with: {}", flags.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Options::timings` keeps the stage times without `--time-passes`,
    /// in the order the stages ran, and clones of it share the record.
    #[test]
    fn stage_times_are_kept_in_the_process() {
        let p =
            cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)").unwrap();
        let mut opts = Options::new("timings");
        opts.skip_llvm = true;
        let t = Timings::new();
        opts.timings = Some(t.clone());
        let out = compile_core(p, "timings", &opts, true).unwrap();
        assert!(out.llvm.is_empty());
        let stages: Vec<String> = t
            .take()
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| !s.starts_with("Core opt: "))
            .collect();
        assert_eq!(
            stages,
            [
                "Core lint",
                "Core cleanups",
                "Core optimizations",
                "Core to MIR",
                "Perceus",
                "MIR verifier"
            ]
        );
        assert!(t.take().is_empty());
        report_time(&opts, "elsewhere", 0.5);
        assert_eq!(t.take(), [("elsewhere".to_string(), 0.5)]);
    }

    /// The note of `--emit=staticlib` names what the host's link needs:
    /// libm first, the archive, the program's linker arguments, libm and
    /// pthread (ADR-236, BUG-0154); that of `obj` also the runtime of its
    /// flavour; none for the other outputs.
    #[test]
    fn host_link_note_of_a_staticlib() {
        let p =
            cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)").unwrap();
        let mut opts = Options::new("note");
        opts.skip_llvm = true;
        let out = compile_core(p, "note", &opts, true).unwrap();
        opts.link_args = vec!["-L/opt/z".into(), "-lz".into()];
        let cfg = Config::default();
        let lib = Path::new("libnote.a");
        for e in [
            crate::native::Emit::Exe,
            crate::native::Emit::Llvm,
            crate::native::Emit::Cdylib,
        ] {
            opts.emit = e;
            assert_eq!(host_link_note(&cfg, &out, &opts, lib), None, "{e:?}");
        }
        opts.emit = crate::native::Emit::Staticlib;
        assert_eq!(
            host_link_note(&cfg, &out, &opts, lib).as_deref(),
            Some("link the host with: -lm libnote.a -L/opt/z -lz -lm -lpthread")
        );
        // `obj` also names the runtime's library flavour of `--runtime=`,
        // built or not.
        opts.emit = crate::native::Emit::Obj;
        for (kind, debug) in [(RuntimeKind::Release, false), (RuntimeKind::Debug, true)] {
            opts.runtime = kind;
            let note = host_link_note(&cfg, &out, &opts, lib).unwrap();
            assert!(
                note.starts_with("link the host with: -lm libnote.a "),
                "{note}"
            );
            assert_eq!(note.contains("pic-debug"), debug, "{note}");
            assert!(note.ends_with(" -L/opt/z -lz -lm -lpthread"), "{note}");
        }
    }

    /// ADR-214: a debug build lints the front end's whole Core and what
    /// can run; a release build only what can run.
    #[test]
    fn frontend_core_lints_by_build() {
        assert_eq!(
            frontend_lints(true),
            FrontendLints {
                whole_program: true,
                after_cleanups: true,
            }
        );
        assert_eq!(
            frontend_lints(false),
            FrontendLints {
                whole_program: false,
                after_cleanups: true,
            }
        );
        assert_eq!(
            build_frontend_lints(),
            frontend_lints(cfg!(debug_assertions))
        );
    }

    /// The Core of a front end is linted right after `Core cleanups`, in
    /// every build; a `.core` input before them instead.
    #[test]
    fn frontend_core_is_linted_after_cleanups() {
        let stages = |user_core: bool| {
            let p = cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)")
                .unwrap();
            let mut opts = Options::new("lints");
            opts.skip_llvm = true;
            let t = Timings::new();
            opts.timings = Some(t.clone());
            compile_core(p, "lints", &opts, user_core).unwrap();
            t.take()
                .into_iter()
                .map(|(s, _)| s)
                .take(2)
                .collect::<Vec<String>>()
        };
        assert_eq!(
            stages(false),
            ["Core cleanups", "Core lint (after cleanups)"]
        );
        assert_eq!(stages(true), ["Core lint", "Core cleanups"]);
    }
}
