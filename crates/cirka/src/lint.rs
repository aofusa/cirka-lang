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
//! error. (`--fix` and whole packages come with P2A-L2.)

use cirka_diagnostics::SourceMap;
use cirka_diagnostics::json::{self, Emitter, ErrorFormat};
use cirkalang_lint::Config;
use cirkalang_resolve::{FsLoader, Loader, Syntax};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The name of the command in its messages.
const TOOL: &str = "cirka lint";

pub const USAGE: &str =
    "usage: cirka lint [--syntax=legacy|v2] [--error-format=human|json] FILES...
  reports the warnings of the linter for each file; a file with errors is not linted, and its
  errors are reported (exit code: 0 with only warnings, 1 with errors)
  --syntax=legacy|v2 the syntax of the files, over `syntax` in their cirka.toml (default:
       that key, else v2)";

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
    let mut sm = SourceMap::new();
    let mut failed = false;
    for p in &a.files {
        if !lint_file(&mut sm, p, a.syntax, em) {
            failed = true;
        }
    }
    if failed || em.error_count() > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Lints the file at `path` and reports its warnings; false when it has
/// errors (reported) or cannot be read.
fn lint_file(sm: &mut SourceMap, path: &Path, flag: Option<Syntax>, em: &mut Emitter) -> bool {
    let name = path.display().to_string();
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            em.tool_error(TOOL, &format!("cannot read {name}: {e}"), &[], &[]);
            return false;
        }
    };
    let workspace = match crate::fmt::workspace_of(Some(path)) {
        Ok(w) => w,
        Err(d) => {
            em.emit(&d, sm);
            return false;
        }
    };
    let syntax = match &workspace {
        Some(w) => w.root_syntax(flag),
        None => flag.unwrap_or_default(),
    };
    let file = sm.add(name, text.clone());
    let (m, _) = cirkalang_syntax::parse_with(syntax, file, &text);
    let (roots, own_roots) = crate::fmt::module_roots(Some(path), &m);
    let mut loader: Box<dyn Loader + '_> = match &workspace {
        Some(w) => Box::new(w.loader(crate::lib_roots(), syntax)),
        None => Box::new(FsLoader { roots, own_roots }),
    };
    match cirkalang_lint::analyze(sm, file, syntax, loader.as_mut()) {
        Ok(a) => {
            let warnings = cirkalang_lint::lint(&a.input(sm), &Config::default());
            em.emit_all(&warnings, sm);
            true
        }
        Err(mut errs) => {
            cirka_diagnostics::dedup(&mut errs);
            em.emit_all(&errs, sm);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(xs: &[&str]) -> Result<Args, String> {
        parse_args(&xs.iter().map(|s| s.to_string()).collect::<Vec<_>>())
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
        assert!(args(&["--fix", "a.cirka"]).is_err());
    }
}
