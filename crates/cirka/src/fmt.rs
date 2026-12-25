//! `cirka fmt` (FEAT-0306, ADR-165): writes the modules of the v2 syntax
//! in their one canonical form ([`cirkalang_fmt::format_v2`]), and with
//! `--to-v2` converts modules of the legacy syntax to it
//! ([`cirkalang_fmt::to_v2`], ADR-167).
//!
//! The inputs are files, or directories walked for `*.cirka` files
//! (without `_build`, `target`, hidden directories and symbolic links);
//! without them, stdin is formatted to stdout. The syntax of a file is
//! `--syntax=`, else the `syntax` of the nearest `cirka.toml`, else
//! [`Syntax::DEFAULT`] (the v2 syntax): no header in the file chooses it. A
//! file read in the legacy syntax (`--syntax=legacy`, or the `syntax` of
//! its `cirka.toml`) is not formatted (E1013, or E1011 when it is in the
//! v2 syntax); a legacy file read in the v2 syntax is E1011. A file is
//! written only when its text changes, at once (a temporary file renamed
//! over it).
//!
//! `--to-v2` reads every input in the legacy syntax, with its imports as
//! they are on disk (its package, or the directory of its modules, and the
//! libraries), and converts them all before it writes any: converting a
//! package never reads a module converted by the same run. It writes them
//! only when every one converts, so that the same command can be run again
//! once the errors are fixed; an import that is in the v2 syntax already
//! (converted by an earlier run, one file at a time) is read in it.

use crate::package::{Package, Workspace};
use cirka_diagnostics::json::{self, Emitter, ErrorFormat};
use cirka_diagnostics::{Diagnostic, FileId, Severity, SourceMap, Span};
use cirkalang_fmt::FmtError;
use cirkalang_resolve::{Chooser, FsLoader, Loader, Source, Syntax};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The name of the command in its messages.
const TOOL: &str = "cirka fmt";

pub const USAGE: &str =
    "usage: cirka fmt [--check] [--stdout] [--to-v2 [--no-sorts]] [--syntax=legacy|v2]
                 [--error-format=human|json] [FILES...]
  writes the files of the v2 syntax in its canonical form, in place (FILES: files, or
  directories of `*.cirka` files; none: from stdin to stdout)
  --check writes nothing: lists the files that would change, and exits with 1 if there are any
       (with `--to-v2`: only reports what cannot be converted)
  --stdout writes the result for the one file to stdout instead
  --to-v2 converts files of the legacy syntax to the v2 syntax, and writes them only if all
       of them convert (then lists them)
  --no-sorts with `--to-v2`: does not elaborate: writes `_` for the sorts of type variables, and
       declares a variable that an `impl` declares with a sort by the sort as written
       (`implicit`, erased, for a sort or `_`; else `many`)
  --syntax=legacy|v2 the syntax of the files, over `syntax` in their cirka.toml (default:
       that key, else v2)";

/// What `--to-v2` prints after writing the converted files.
const TO_V2_HINT: &str = "hint: the converted files are read in the v2 syntax unless the cirka.toml of their package sets `syntax = \"legacy\"` under `[package]` (change it to \"v2\", or pass `--syntax=v2`)\n";

/// Runs `cirka fmt` with the arguments after `fmt`: 0 when every file is
/// formatted (or, with `--check`, already was), 1 when one is not (or
/// would change), 2 for a usage error.
pub fn main(args: &[String]) -> ExitCode {
    let format = json::error_format_in(args);
    cirka_diagnostics::install_ice_hook_with("cirka", format);
    // As in the compiler (`cirka_driver::cli::main`): deeply nested
    // modules get a diagnostic, not an overflow (BUG-0070).
    let stack = cirka_driver::cli::STACK_SIZE;
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(stack);
                run_reported(args, format)
            })
            .map(|h| h.join().unwrap_or(ExitCode::from(101)))
            .unwrap_or_else(|_| run_reported(args, format))
    })
}

fn run_reported(args: &[String], format: ErrorFormat) -> ExitCode {
    let mut em = Emitter::new(format);
    let code = run(args, &mut em);
    em.finish();
    code
}

/// The options of `cirka fmt`.
#[derive(Debug, Default, PartialEq)]
struct Args {
    check: bool,
    stdout: bool,
    to_v2: bool,
    /// `--no-sorts`.
    no_sorts: bool,
    syntax: Option<Syntax>,
    files: Vec<PathBuf>,
    help: bool,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut only_files = false;
    for arg in args {
        if only_files || !arg.starts_with('-') {
            a.files.push(PathBuf::from(arg));
            continue;
        }
        match arg.as_str() {
            "--" => only_files = true,
            "--check" => a.check = true,
            "--stdout" => a.stdout = true,
            "--to-v2" => a.to_v2 = true,
            "--no-sorts" => a.no_sorts = true,
            "--help" | "-h" => a.help = true,
            _ => {
                if let Some(v) = arg.strip_prefix("--syntax=") {
                    a.syntax = Some(Syntax::from_name(v).ok_or_else(|| {
                        format!("unknown syntax mode in `{arg}` (use `--syntax=legacy` or `--syntax=v2`)")
                    })?);
                } else if let Some(v) = arg.strip_prefix("--error-format=") {
                    ErrorFormat::from_name(v).ok_or_else(|| json::unknown_format(v))?;
                } else {
                    return Err(format!("unknown option `{arg}`"));
                }
            }
        }
    }
    if a.check && a.stdout {
        return Err("`--check` and `--stdout` cannot be used together".to_string());
    }
    if a.stdout && a.files.len() > 1 {
        return Err("`--stdout` writes the result for one file".to_string());
    }
    if a.no_sorts && !a.to_v2 {
        return Err("`--no-sorts` is an option of `--to-v2`".to_string());
    }
    if a.to_v2 && a.syntax == Some(Syntax::V2) {
        return Err(
            "`--to-v2` reads the legacy syntax: it cannot be used with `--syntax=v2`".to_string(),
        );
    }
    Ok(a)
}

fn run(args: &[String], em: &mut Emitter) -> ExitCode {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            em.tool_error(TOOL, &e, &[], &[USAGE]);
            return ExitCode::from(2);
        }
    };
    if a.help {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let mut f = Fmt {
        args: &a,
        em,
        sm: SourceMap::new(),
        tomls: HashMap::new(),
        changed: false,
    };
    if a.files.is_empty() {
        if a.to_v2 {
            f.stdin_to_v2();
        } else {
            f.stdin();
        }
    } else {
        let files = f.inputs();
        if a.stdout && files.len() != 1 && f.em.error_count() == 0 {
            let e = format!(
                "`--stdout` writes the result for one file, and there are {}",
                files.len()
            );
            f.em.tool_error(TOOL, &e, &[], &[USAGE]);
            return ExitCode::from(2);
        }
        if a.to_v2 {
            f.files_to_v2(&files);
        } else {
            for p in &files {
                f.file(p);
            }
        }
    }
    if f.em.error_count() > 0 || f.changed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Where the syntax of an input comes from (for E1013).
enum Why {
    Flag,
    Toml(PathBuf),
}

struct Fmt<'a> {
    args: &'a Args,
    em: &'a mut Emitter,
    sm: SourceMap,
    /// The `syntax` of each `cirka.toml` read so far (`None`: it does not
    /// load, which was reported).
    tomls: HashMap<PathBuf, Option<Option<Syntax>>>,
    /// A file would change (`--check`).
    changed: bool,
}

impl Fmt<'_> {
    fn error(&mut self, message: String) {
        self.em.tool_error(TOOL, &message, &[], &[]);
    }

    /// The files of the arguments, each once: a directory gives its
    /// `*.cirka` files, sorted.
    fn inputs(&mut self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for p in &self.args.files {
            match std::fs::metadata(p) {
                Ok(m) if m.is_dir() => {
                    let mut found = Vec::new();
                    if let Err(e) = walk(p, &mut found) {
                        self.error(format!("cannot read the directory {}: {e}", p.display()));
                    }
                    found.sort();
                    out.extend(found);
                }
                Ok(_) => out.push(p.clone()),
                Err(e) => self.error(format!("cannot read {}: {e}", p.display())),
            }
        }
        let mut seen = HashSet::new();
        out.retain(|p| seen.insert(std::path::absolute(p).unwrap_or_else(|_| p.clone())));
        out
    }

    fn stdin(&mut self) {
        let mut text = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut text) {
            self.error(format!("cannot read stdin: {e}"));
            return;
        }
        let name = "<stdin>";
        let Some((syntax, why)) = self.syntax_of(None) else {
            return;
        };
        let id = self.sm.add(name, text.clone());
        let Some(out) = self.format(id, name, &text, syntax, why.as_ref()) else {
            return;
        };
        if self.args.check {
            if out != text {
                self.print(&format!("would reformat: {name}\n"));
                self.changed = true;
            }
            return;
        }
        self.print(&out);
    }

    fn file(&mut self, path: &Path) {
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) => return self.error(format!("cannot read {name}: {e}")),
        };
        let Some((syntax, why)) = self.syntax_of(Some(path)) else {
            return;
        };
        let id = self.sm.add(name.clone(), text.clone());
        let Some(out) = self.format(id, &name, &text, syntax, why.as_ref()) else {
            return;
        };
        if self.args.stdout {
            return self.print(&out);
        }
        if out == text {
            return;
        }
        if self.args.check {
            self.print(&format!("would reformat: {name}\n"));
            self.changed = true;
            return;
        }
        if let Err(e) = write_at_once(path, &out) {
            self.error(format!("cannot write {name}: {e}"));
        }
    }

    /// `--to-v2` from stdin to stdout, with the modules of the current
    /// directory.
    fn stdin_to_v2(&mut self) {
        let mut text = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut text) {
            self.error(format!("cannot read stdin: {e}"));
            return;
        }
        let name = "<stdin>";
        let id = self.sm.add(name, text.clone());
        let Some(out) = self.convert(id, name, &text, None) else {
            return;
        };
        if !self.args.check {
            self.print(&out);
        }
    }

    /// `--to-v2` on files: all of them are converted, then, if every one
    /// converted, written (or printed, or nothing with `--check`). When
    /// one does not, none is written: a half-converted package would
    /// need another command to finish it.
    fn files_to_v2(&mut self, files: &[PathBuf]) {
        let mut done = Vec::new();
        let mut failed = 0;
        for p in files {
            let name = p.display().to_string();
            let text = match std::fs::read_to_string(p) {
                Ok(t) => t,
                Err(e) => {
                    self.error(format!("cannot read {name}: {e}"));
                    failed += 1;
                    continue;
                }
            };
            let id = self.sm.add(name.clone(), text.clone());
            match self.convert(id, &name, &text, Some(p)) {
                Some(out) => done.push((p, name, out)),
                None => failed += 1,
            }
        }
        if self.args.check {
            return;
        }
        if failed > 0 {
            let n = files.len();
            let d = Diagnostic::new(
                Severity::Note,
                format!(
                    "no file was written: {failed} of {n} {} cannot be converted",
                    if n == 1 { "file" } else { "files" }
                ),
            )
            .with_help("fix the errors above, then run the command again");
            self.em.emit(&d, &self.sm);
            return;
        }
        if !self.args.stdout {
            // All or nothing: every target must be writable before the
            // first is written.
            let mut refused = false;
            for (p, name, _) in &done {
                if let Err(e) = check_writable(p) {
                    self.error(format!("cannot write {name}: {e}"));
                    refused = true;
                }
            }
            if refused {
                let d = Diagnostic::new(Severity::Note, "no file was written")
                    .with_help("make the files above writable, then run the command again");
                self.em.emit(&d, &self.sm);
                return;
            }
        }
        let mut wrote = false;
        for (p, name, out) in done {
            if self.args.stdout {
                self.print(&out);
                continue;
            }
            match write_at_once(p, &out) {
                Ok(()) => {
                    self.print(&format!("converted: {name}\n"));
                    wrote = true;
                }
                Err(e) => self.error(format!("cannot write {name}: {e}")),
            }
        }
        if wrote {
            self.print(TO_V2_HINT);
        }
    }

    /// The module `id` (`name`, `text`, at `path`) of the legacy syntax
    /// in the v2 syntax; `None` when it cannot be converted (reported).
    fn convert(
        &mut self,
        id: FileId,
        name: &str,
        text: &str,
        path: Option<&Path>,
    ) -> Option<String> {
        let sorts = !self.args.no_sorts;
        match to_v2_module(&mut self.sm, id, name, text, path, sorts) {
            Ok(out) => Some(out),
            Err(errs) => {
                self.em.emit_all(&errs, &self.sm);
                None
            }
        }
    }

    fn print(&mut self, text: &str) {
        let mut out = std::io::stdout().lock();
        if let Err(e) = out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
            drop(out);
            self.error(format!("cannot write to stdout: {e}"));
        }
    }

    /// The syntax of the file at `path` (stdin: `None`), and why. `None`
    /// when its `cirka.toml` does not load (reported).
    fn syntax_of(&mut self, path: Option<&Path>) -> Option<(Syntax, Option<Why>)> {
        if let Some(s) = self.args.syntax {
            return Some((s, Some(Why::Flag)));
        }
        let start = match path {
            Some(p) => std::path::absolute(p)
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            None => std::env::current_dir().ok(),
        };
        let Some(start) = start else {
            return Some((Syntax::DEFAULT, None));
        };
        for dir in start.ancestors() {
            let toml = dir.join("cirka.toml");
            if !toml.is_file() {
                continue;
            }
            return match self.package_syntax(&toml)? {
                Some(s) => Some((s, Some(Why::Toml(toml)))),
                None => Some((Syntax::DEFAULT, None)),
            };
        }
        Some((Syntax::DEFAULT, None))
    }

    fn package_syntax(&mut self, toml: &Path) -> Option<Option<Syntax>> {
        if let Some(r) = self.tomls.get(toml) {
            return *r;
        }
        let r = match Package::load(toml) {
            Ok(p) => Some(p.syntax),
            Err(d) => {
                self.em.emit(&d, &self.sm);
                None
            }
        };
        self.tomls.insert(toml.to_path_buf(), r);
        r
    }

    /// The formatted text of the file `id` (`name`, `text`), read in
    /// `syntax`; `None` when it has errors (reported).
    fn format(
        &mut self,
        id: FileId,
        name: &str,
        text: &str,
        syntax: Syntax,
        why: Option<&Why>,
    ) -> Option<String> {
        let errs = match syntax {
            Syntax::Legacy => {
                // Only a flag or a `cirka.toml` chooses the legacy syntax:
                // the default is v2.
                let why = why.expect("the legacy syntax is chosen, not the default");
                vec![legacy_input(id, name, text, why)]
            }
            Syntax::V2 => match cirkalang_fmt::format_v2(id, text) {
                Ok(out) => return Some(out),
                // As the compiler reports them (FEAT-0306, ADR-163).
                Err(FmtError::Syntax(mut errs)) => {
                    let program = Chooser::Program;
                    match cirkalang_syntax::wrong_syntax(syntax, &program, id, text, &errs) {
                        // The compiler's help (compile it with
                        // `--syntax=legacy`) is not for a formatter.
                        Some(mut d) => {
                            d.help = vec![
                                "convert it to the v2 syntax with `cirka fmt --to-v2`".to_string(),
                            ];
                            errs = vec![d];
                        }
                        None => cirkalang_syntax::note_other_syntax(
                            syntax, &program, id, text, &mut errs,
                        ),
                    }
                    errs
                }
                Err(e) => e.into_diagnostics(),
            },
        };
        self.em.emit_all(&errs, &self.sm);
        None
    }
}

/// The error for a file read in the legacy syntax: E1011 when it is in
/// the v2 syntax (as the compiler reports it), else E1013.
fn legacy_input(id: FileId, name: &str, text: &str, why: &Why) -> Diagnostic {
    if cirkalang_syntax::parse_v2(id, text).1.is_empty() {
        let (_, errs) = cirkalang_syntax::parse(id, text);
        let program = Chooser::Program;
        if let Some(d) = cirkalang_syntax::wrong_syntax(Syntax::Legacy, &program, id, text, &errs) {
            return d.with_help("format it with `cirka fmt --syntax=v2`");
        }
    }
    let why = match why {
        Why::Flag => "`--syntax=legacy`".to_string(),
        Why::Toml(p) => format!("`syntax = \"legacy\"` in {}", p.display()),
    };
    let convert = if name == "<stdin>" {
        "convert it to the v2 syntax with `cirka fmt --to-v2`".to_string()
    } else {
        format!("convert it to the v2 syntax with `cirka fmt --to-v2 {name}`")
    };
    Diagnostic::error(format!(
        "`cirka fmt` formats the v2 syntax, and `{name}` is read in the legacy syntax"
    ))
    .with_code("E1013")
    .with_label(Span::new(id, 0, 0), format!("read in the legacy syntax: {why}"))
    .with_help(convert)
    .with_help(
        "if it is in the v2 syntax, pass `--syntax=v2`, or set `syntax = \"v2\"` under `[package]` in its `cirka.toml`",
    )
}

/// The module `id` of `sm` (`name`, `text`, read from `path`; stdin:
/// `None`) of the legacy syntax in the v2 syntax, as `cirka fmt --to-v2`
/// writes it (ADR-167), with the sorts of its type variables when `sorts`:
/// else the errors of `cirka fmt`. Its imports are read as the compiler
/// reads them: the modules of its package (the nearest `cirka.toml`) or
/// of its directory, and the libraries ([`loader`]).
pub fn to_v2_module(
    sm: &mut SourceMap,
    id: FileId,
    name: &str,
    text: &str,
    path: Option<&Path>,
    sorts: bool,
) -> Result<String, Vec<Diagnostic>> {
    // The compiler would report its errors in its words (E1011 for a file
    // of the v2 syntax): these are those of `cirka fmt`.
    let (m, errs) = cirkalang_syntax::parse(id, text);
    if errs.iter().any(Diagnostic::is_error) {
        let program = Chooser::Program;
        return Err(
            match cirkalang_syntax::wrong_syntax(Syntax::Legacy, &program, id, text, &errs) {
                Some(d) => vec![d.with_help("format it with `cirka fmt --syntax=v2`")],
                None => {
                    let mut errs = errs;
                    cirkalang_syntax::note_other_syntax(
                        Syntax::Legacy,
                        &program,
                        id,
                        text,
                        &mut errs,
                    );
                    errs
                }
            },
        );
    }
    let workspace = workspace_of(path).map_err(|d| vec![d])?;
    let (roots, own) = module_roots(path, &m);
    let info = {
        let mut loader = loader(workspace.as_ref(), &roots, own);
        cirkalang_fmt::analyze_legacy(sm, id, text, loader.as_mut(), sorts)
    };
    let out = info.map_err(FmtError::Syntax).and_then(|info| {
        let out = cirkalang_fmt::to_v2(id, text, &info)?;
        let mut loader = loader(workspace.as_ref(), &roots, own);
        cirkalang_fmt::check_v2_resolves(sm, name, &out, loader.as_mut())?;
        Ok(out)
    });
    out.map_err(FmtError::into_diagnostics)
}

/// The workspace of the package of the file at `path` (stdin: the current
/// directory), if it is in one (the nearest `cirka.toml`).
pub(crate) fn workspace_of(path: Option<&Path>) -> Result<Option<Workspace>, Diagnostic> {
    let start = match path {
        Some(p) => std::path::absolute(p)
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
        None => std::env::current_dir().ok(),
    };
    let Some(start) = start else {
        return Ok(None);
    };
    match start.ancestors().find(|d| d.join("cirka.toml").is_file()) {
        Some(dir) => Workspace::load(dir).map(Some),
        None => Ok(None),
    }
}

/// The roots of the modules of a file outside a package (`--to-v2`): the
/// directory of its modules (that of the file without the directories of
/// its module name `A.B`), and the libraries; a library module, the
/// libraries alone. Stdin: the current directory. With the number of the
/// roots that are not libraries (the first ones).
pub(crate) fn module_roots(
    path: Option<&Path>,
    m: &cirkalang_syntax::ast::Module,
) -> (Vec<PathBuf>, usize) {
    let libs = crate::lib_roots();
    let Some(path) = path else {
        let cwd = std::env::current_dir().unwrap_or_default();
        return (std::iter::once(cwd).chain(libs).collect(), 1);
    };
    let file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let lib = std::fs::canonicalize(crate::lib_dir()).unwrap_or_else(|_| crate::lib_dir());
    if file.starts_with(&lib) {
        return (libs, 0);
    }
    let mut dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    if let Some((parts, _)) = &m.name {
        for _ in 1..parts.len() {
            if let Some(up) = dir.parent() {
                dir = up.to_path_buf();
            }
        }
    }
    (std::iter::once(dir).chain(libs).collect(), 1)
}

/// The loader of the imports of a module converted by `--to-v2` (outside a
/// package: from `roots`, whose first `own` are not libraries): the
/// libraries and the dependencies of its package in their syntax, the
/// other modules ([`Imports`]) in the legacy syntax.
fn loader<'w>(w: Option<&'w Workspace>, roots: &[PathBuf], own: usize) -> Box<dyn Loader + 'w> {
    let inner: Box<dyn Loader + 'w> = match w {
        Some(w) => Box::new(w.loader(crate::lib_roots(), Syntax::Legacy)),
        None => Box::new(FsLoader::new(roots.to_vec(), own)),
    };
    Box::new(Imports(inner))
}

/// The modules of [`loader`]: those of the program are read in the legacy
/// syntax, and those of the packages that it depends on in theirs, but a
/// module read in the legacy syntax that is in the v2 syntax already (it
/// parses only in it: converted by an earlier `--to-v2`) is read in the v2
/// syntax, so that a package can be converted one file at a time. The
/// libraries keep theirs.
struct Imports<'w>(Box<dyn Loader + 'w>);

impl Loader for Imports<'_> {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        let mut src = self.0.load(sm, path)?;
        let (syntax, chooser) = match src.syntax.take() {
            Some((syntax, Chooser::Compiler)) => {
                src.syntax = Some((syntax, Chooser::Compiler));
                return Some(src);
            }
            Some(chosen) => chosen,
            None => (Syntax::Legacy, Chooser::Program),
        };
        // The v2 parser first: it bounds the depth of nesting, and it
        // stops most legacy modules at their first line.
        let parses = |errs: &[Diagnostic]| !errs.iter().any(Diagnostic::is_error);
        let converted = syntax == Syntax::Legacy
            && parses(&cirkalang_syntax::parse_v2(src.file, &src.text).1)
            && !parses(&cirkalang_syntax::parse(src.file, &src.text).1);
        let syntax = if converted { Syntax::V2 } else { syntax };
        src.syntax = Some((syntax, chooser));
        Some(src)
    }

    fn forbidden(&self, path: &[String], importer: &str) -> Option<String> {
        self.0.forbidden(path, importer)
    }

    fn not_found_hint(&self, path: &[String]) -> Option<String> {
        self.0.not_found_hint(path)
    }

    fn key(&self, sm: &SourceMap, file: FileId) -> Option<PathBuf> {
        self.0.key(sm, file)
    }
}

/// Adds the `*.cirka` files under `dir` to `out`, without `_build`,
/// `target`, hidden directories and symbolic links.
pub(crate) fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        // `file_type` does not follow symbolic links.
        let t = e.file_type()?;
        if t.is_dir() {
            if !(name.starts_with('.') || name == "_build" || name == "target") {
                walk(&e.path(), out)?;
            }
        } else if t.is_file() && name.ends_with(".cirka") && !name.starts_with('.') {
            out.push(e.path());
        }
    }
    Ok(())
}

/// Whether the file at `path` may be written by this user: it has a
/// write permission bit, and opening it for writing (without changing it)
/// works. `--to-v2` checks every target with it before it writes any.
pub(crate) fn check_writable(path: &Path) -> std::io::Result<()> {
    let target = std::fs::canonicalize(path)?;
    if std::fs::metadata(&target)?.permissions().readonly() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "the file is read-only",
        ));
    }
    // Not truncating: the file is not changed.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&target)
        .map(drop)
        .map_err(|e| std::io::Error::new(e.kind(), format!("the file cannot be written ({e})")))
}

/// Replaces the file at `path` (that of a symbolic link) with `text` at
/// once: a temporary file in its directory, created with the permissions
/// of the file (so that the text is never readable by more than the file
/// was), renamed over it. A read-only file is not replaced.
pub(crate) fn write_at_once(path: &Path, text: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let target = std::fs::canonicalize(path)?;
    check_writable(&target)?;
    let permissions = std::fs::metadata(&target)?.permissions();
    let dir = target.parent().unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(permissions.mode() & 0o777);
        let mut f = options.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        // The mode given to `open` is cut by the umask: set it exactly.
        std::fs::set_permissions(&tmp, permissions)?;
        std::fs::rename(&tmp, &target)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(xs: &[&str]) -> Result<Args, String> {
        parse_args(&xs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_the_options() {
        let a = args(&["--check", "--syntax=v2", "a.cirka", "--", "--b.cirka"]).unwrap();
        assert!(a.check && !a.stdout);
        assert_eq!(a.syntax, Some(Syntax::V2));
        assert_eq!(
            a.files,
            [PathBuf::from("a.cirka"), PathBuf::from("--b.cirka")]
        );
        assert_eq!(args(&[]).unwrap(), Args::default());
        assert!(args(&["--error-format=json", "--stdout"]).unwrap().stdout);
        let a = args(&["--to-v2", "--no-sorts", "--syntax=legacy", "--check"]).unwrap();
        assert!(a.to_v2 && a.no_sorts && a.check);
        for (bad, why) in [
            (&["--check", "--stdout"][..], "cannot be used together"),
            (
                &["--to-v2", "--syntax=v2"],
                "cannot be used with `--syntax=v2`",
            ),
            (&["--no-sorts"], "an option of `--to-v2`"),
            (&["--stdout", "a", "b"], "one file"),
            (&["--syntax=v3"], "unknown syntax mode in `--syntax=v3`"),
            (&["--error-format=xml"], "unknown error format `xml`"),
            (&["--to-v3"], "unknown option `--to-v3`"),
            (&["-x"], "unknown option `-x`"),
        ] {
            let e = args(bad).unwrap_err();
            assert!(e.contains(why), "{bad:?}: {e}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn walks_directories_for_cirka_files() {
        let dir = std::env::temp_dir().join(format!("cirka-fmt-walk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in [
            "b.cirka",
            "a/c.cirka",
            "a/notes.txt",
            ".hidden/d.cirka",
            "_build/e.cirka",
            "target/f.cirka",
            "a/.g.cirka",
        ] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
        }
        std::os::unix::fs::symlink(dir.join("a"), dir.join("link")).unwrap();
        let mut found = Vec::new();
        walk(&dir, &mut found).unwrap();
        found.sort();
        let rel: Vec<String> = found
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect();
        assert_eq!(rel, ["a/c.cirka", "b.cirka"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn writes_a_file_at_once_with_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-fmt-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("m.cirka");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::os::unix::fs::symlink(&p, dir.join("l.cirka")).unwrap();
        write_at_once(&dir.join("l.cirka"), "new").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
        let mode = std::fs::metadata(&p).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(
            std::fs::symlink_metadata(dir.join("l.cirka"))
                .unwrap()
                .is_symlink()
        );
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 2, "no temporary file is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_file_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-fmt-readonly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("m.cirka");
        std::fs::write(&p, "old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
        let e = write_at_once(&p, "new").unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "old");
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            1,
            "no temporary file"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn check_writable_refuses_a_read_only_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-fmt-writable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("m.cirka");
        std::fs::write(&p, "text").unwrap();
        assert!(check_writable(&p).is_ok());
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
        let e = check_writable(&p).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(check_writable(&dir.join("gone.cirka")).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "text");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
