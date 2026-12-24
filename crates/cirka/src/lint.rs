//! `cirka lint` (FEAT-0310, ADR-193): the warnings of the linter
//! ([`cirkalang_lint`]) for CirkaLang files, written as `cirka check`
//! writes diagnostics (`--error-format=human|json`; in JSON, each warning
//! with its exact edits).
//!
//! Each file is read as the compiler reads it: in the syntax of
//! `--syntax=`, else of the nearest `cirka.toml`, else
//! [`Syntax::DEFAULT`], with its imports from its package (or from the
//! directory of its modules) and the libraries. A file with errors is
//! not linted: its errors are reported instead. The exit code is 0 when
//! there are only warnings, 1 when a file has errors, 2 for a usage
//! error.
//!
//! An argument may be a directory: every `*.cirka` file under it is
//! linted, in sorted order. A module of the libraries (`lib/cirkalang`)
//! is read as the compiler reads it, in the library syntax with only the
//! libraries as roots, so that `cirka lint lib/cirkalang` works.
//!
//! `--fix` (lint.md section 5) writes the safe fixes of each file at once
//! (a temporary file renamed over it, with its permissions), only when
//! the text changes. Each round of fixes is checked by reading the fixed
//! text again: if it has an error, nothing is written for the file and
//! the linter reports an internal error. Rounds repeat until nothing is
//! left to fix, so that a second `--fix` changes nothing.

use crate::package::Workspace;
use cirka_diagnostics::json::{self, Emitter, ErrorFormat};
use cirka_diagnostics::{Diagnostic, SourceMap};
use cirkalang_lint::Config;
use cirkalang_resolve::{FsLoader, LIBRARY_SYNTAX, Loader, Syntax};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The name of the command in its messages.
const TOOL: &str = "cirka lint";

pub const USAGE: &str =
    "usage: cirka lint [--fix] [--syntax=legacy|v2] [--error-format=human|json] FILES...
  reports the warnings of the linter for each file (FILES: files, or directories whose `*.cirka`
  files are all linted); a file with errors is not linted, and its errors are reported
  (exit code: 0 with only warnings, 1 with errors)
  --fix writes the safe fixes (the edits in the `suggestions` of the warnings) into the files, at
       once, then reports the warnings that are left; a file with errors is not written
  --syntax=legacy|v2 the syntax of the files, over `syntax` in their cirka.toml (default:
       that key, else v2); the modules of the libraries are always in the v2 syntax";

/// Runs `cirka lint` with the arguments after `lint`.
pub fn main(args: &[String]) -> ExitCode {
    let format = json::error_format_in(args);
    cirka_diagnostics::install_ice_hook_with("cirka", format);
    // As in the compiler: deeply nested modules get a diagnostic, not an
    // overflow (BUG-0070).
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

/// The options of `cirka lint`.
#[derive(Debug, Default, PartialEq)]
struct Args {
    fix: bool,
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
            "--fix" => a.fix = true,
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
    if a.files.is_empty() && !a.help {
        return Err("no file to lint".to_string());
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
    let mut failed = false;
    for p in &inputs(&a.files, em) {
        if !lint_file(p, a.syntax, a.fix, em) {
            failed = true;
        }
    }
    if failed || em.error_count() > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// The files of the arguments, each once: a directory gives its `*.cirka`
/// files (as `cirka fmt` walks them), sorted.
fn inputs(files: &[PathBuf], em: &mut Emitter) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in files {
        match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => {
                let mut found = Vec::new();
                if let Err(e) = crate::fmt::walk(p, &mut found) {
                    let msg = format!("cannot read the directory {}: {e}", p.display());
                    em.tool_error(TOOL, &msg, &[], &[]);
                }
                found.sort();
                out.extend(found);
            }
            Ok(_) => out.push(p.clone()),
            Err(e) => {
                let msg = format!("cannot read {}: {e}", p.display());
                em.tool_error(TOOL, &msg, &[], &[]);
            }
        }
    }
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(identity(p)));
    out
}

/// What names a file once: its canonical path (`..` and symbolic links
/// resolved), else its absolute path.
fn identity(p: &Path) -> PathBuf {
    std::fs::canonicalize(p)
        .or_else(|_| std::path::absolute(p))
        .unwrap_or_else(|_| p.to_path_buf())
}

/// How a file is read: its syntax, and where its imports come from.
struct Setup {
    syntax: Syntax,
    workspace: Option<Workspace>,
    roots: Vec<PathBuf>,
    own_roots: usize,
}

impl Setup {
    /// A new loader of the imports (one for each analysis).
    fn loader(&self) -> Box<dyn Loader + '_> {
        match &self.workspace {
            Some(w) => Box::new(w.loader(crate::lib_roots(), self.syntax)),
            None => Box::new(FsLoader {
                roots: self.roots.clone(),
                own_roots: self.own_roots,
            }),
        }
    }
}

/// Whether the file at `path` is a module of the libraries
/// (`lib/cirkalang`): the compiler reads it in [`LIBRARY_SYNTAX`] with
/// only the libraries as roots, whatever package or flag is around it.
pub(crate) fn in_library(path: &Path) -> bool {
    let file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let lib = std::fs::canonicalize(crate::lib_dir()).unwrap_or_else(|_| crate::lib_dir());
    file.starts_with(&lib)
}

/// Prints a line to stdout (what `--fix` did).
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
}

/// Lints the file at `path` and reports its warnings; false when it has
/// errors (reported) or cannot be read or written. With `fix`, the safe
/// fixes are applied first and the warnings that are left are reported.
fn lint_file(path: &Path, flag: Option<Syntax>, fix: bool, em: &mut Emitter) -> bool {
    // One source map for each file: it holds the modules the file imports,
    // and a run over a directory would grow it with every Prelude.
    let mut sm = SourceMap::new();
    let name = path.display().to_string();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            em.tool_error(TOOL, &format!("cannot read {name}: {e}"), &[], &[]);
            return false;
        }
    };
    let library = in_library(path);
    let workspace = if library {
        None
    } else {
        match crate::fmt::workspace_of(Some(path)) {
            Ok(w) => w,
            Err(d) => {
                em.emit(&d, &sm);
                return false;
            }
        }
    };
    let syntax = match &workspace {
        _ if library => LIBRARY_SYNTAX,
        Some(w) => w.root_syntax(flag),
        None => flag.unwrap_or_default(),
    };
    let file = sm.add(name.clone(), text.clone());
    let (m, _) = cirkalang_syntax::parse_with(syntax, file, &text);
    let (roots, own_roots) = crate::fmt::module_roots(Some(path), &m);
    let setup = Setup {
        syntax,
        workspace,
        roots,
        own_roots,
    };
    let analysis = {
        let mut loader = setup.loader();
        cirkalang_lint::analyze(&mut sm, file, syntax, loader.as_mut())
    };
    let mut cur = match analysis {
        Ok(a) => a,
        Err(mut errs) => {
            cirka_diagnostics::dedup(&mut errs);
            em.emit_all(&errs, &sm);
            return false;
        }
    };
    let config = Config::default();
    let original = text.clone();
    let mut text = text;
    let mut fixes = 0;
    if fix {
        // Each round fixes what the last one left (a fix may show another),
        // so that a second `--fix` finds nothing to change. The analysis of
        // the fixed text is the safety net of lint.md section 5: a fix that
        // leaves an error is never written.
        for _ in 0..MAX_ROUNDS {
            let warnings = cirkalang_lint::lint(&cur.input(&sm), &config);
            let fixed = cirkalang_lint::apply_fixes(syntax, cur.file, &text, &warnings);
            if fixed.text == text {
                break;
            }
            let id = sm.add(name.clone(), fixed.text.clone());
            let next = {
                let mut loader = setup.loader();
                cirkalang_lint::analyze(&mut sm, id, syntax, loader.as_mut())
            };
            match next {
                Ok(a) => {
                    cur = a;
                    text = fixed.text;
                    fixes += fixed.applied.len();
                }
                Err(errs) => {
                    internal_error(em, &name, &errs);
                    return false;
                }
            }
        }
    }
    let warnings = cirkalang_lint::lint(&cur.input(&sm), &config);
    if fixes > 0 {
        // A save made while the rounds ran (by an editor or an agent) must
        // not be lost: the file is written only if it is as it was read.
        if let Err(e) = unchanged_since(path, &original) {
            em.tool_error(TOOL, &format!("cannot write {name}: {e}"), &[], &[]);
            return false;
        }
        if let Err(e) = crate::fmt::write_at_once(path, &text) {
            em.tool_error(TOOL, &format!("cannot write {name}: {e}"), &[], &[]);
            return false;
        }
        say(&format!(
            "fixed: {name} ({fixes} {})",
            if fixes == 1 { "fix" } else { "fixes" }
        ));
    }
    em.emit_all(&warnings, &sm);
    true
}

/// Whether the file at `path` still holds `original`, the text that was
/// linted; the error says why not.
fn unchanged_since(path: &Path, original: &str) -> Result<(), String> {
    match std::fs::read_to_string(path) {
        Ok(now) if now == original => Ok(()),
        Ok(_) => Err("it changed while it was being linted".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// The most rounds of fixes for one file.
const MAX_ROUNDS: usize = 8;

/// A fix left errors in the file `name`: a bug of the linter. Nothing was
/// written.
fn internal_error(em: &mut Emitter, name: &str, errs: &[Diagnostic]) {
    let notes: Vec<String> = errs
        .iter()
        .filter(|d| d.is_error())
        .take(3)
        .map(|d| format!("the fixed text has the error: {}", d.message))
        .collect();
    let notes: Vec<&str> = notes.iter().map(String::as_str).collect();
    let message = format!("internal error: the fixes for {name} would leave errors in it");
    em.tool_error(
        TOOL,
        &message,
        &notes,
        &["nothing was written; this is a bug in cirka lint: please report it with the file"],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(xs: &[&str]) -> Result<Args, String> {
        parse_args(&xs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn a_file_that_changed_is_not_written() {
        let dir = std::env::temp_dir().join(format!("cirka-lint-changed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("m.cirka");
        std::fs::write(&p, "one").unwrap();
        assert_eq!(unchanged_since(&p, "one"), Ok(()));
        std::fs::write(&p, "two").unwrap();
        let e = unchanged_since(&p, "one").unwrap_err();
        assert_eq!(e, "it changed while it was being linted");
        assert!(unchanged_since(&dir.join("gone.cirka"), "one").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_same_file_under_other_names_is_one_input() {
        let dir = std::env::temp_dir().join(format!("cirka-lint-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pkg")).unwrap();
        let p = dir.join("pkg/a.cirka");
        std::fs::write(&p, "").unwrap();
        std::os::unix::fs::symlink(&p, dir.join("link.cirka")).unwrap();
        let mut em = Emitter::buffered(ErrorFormat::Human, cirka_diagnostics::Style::Plain);
        let files = [
            dir.join("pkg"),
            dir.join("pkg/../pkg/a.cirka"),
            dir.join("link.cirka"),
        ];
        assert_eq!(inputs(&files, &mut em), [dir.join("pkg/a.cirka")]);
        assert_eq!(em.error_count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_the_options() {
        let a = args(&[
            "--syntax=legacy",
            "--error-format=json",
            "a.cirka",
            "--",
            "-b.cirka",
        ])
        .unwrap();
        assert_eq!(a.syntax, Some(Syntax::Legacy));
        assert_eq!(
            a.files,
            [PathBuf::from("a.cirka"), PathBuf::from("-b.cirka")]
        );
        assert!(args(&["--help"]).unwrap().help);
        assert!(args(&[]).is_err());
        assert!(args(&["--syntax=v3", "a.cirka"]).is_err());
        assert!(args(&["--error-format=xml", "a.cirka"]).is_err());
        assert!(args(&["--fix", "a.cirka"]).unwrap().fix);
        assert!(!a.fix);
        assert!(args(&["--fix"]).is_err());
        assert!(args(&["--fixx", "a.cirka"]).is_err());
    }
}
