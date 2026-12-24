//! `cirka lsp` (FEAT-0311, ADR-200..204): the language server of
//! CirkaLang ([`cirkalang_lsp`]) on stdin and stdout. Only messages are
//! written to stdout; logs and internal errors go to stderr.
//!
//! A document is read as `cirka lint` reads a file: in the syntax of the
//! nearest `cirka.toml` (else [`Syntax::DEFAULT`]), with its imports from
//! its package (or from the directory of its modules) and the libraries;
//! a module of the libraries in [`LIBRARY_SYNTAX`] with only the libraries
//! as roots. A document that is not a file is read from the current
//! directory.

use crate::package::Workspace;
use cirka_diagnostics::Diagnostic;
use cirkalang_lsp::{Host, Project};
use cirkalang_resolve::{FsLoader, LIBRARY_SYNTAX, Loader, Syntax};
use cirkalang_syntax::ast;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "usage: cirka lsp [--stdio]
  runs the language server of CirkaLang (LSP, JSON-RPC 2.0) on stdin and stdout, for an editor
  (`--stdio`, the only transport, may be given); the exit code is 0 after `shutdown`, else 1";

/// Runs `cirka lsp` with the arguments after `lsp`.
pub fn main(args: &[String]) -> ExitCode {
    for a in args {
        match a.as_str() {
            "--stdio" => {}
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!("cirka lsp: unknown argument `{a}`\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    cirka_diagnostics::install_ice_hook("cirka");
    // A panic aborts the process (both profiles): the crash marker of the
    // server keeps a restarted server from analyzing the same text again.
    // As in the compiler: deeply nested modules get a diagnostic, not an
    // overflow (BUG-0070).
    let stack = cirka_driver::cli::STACK_SIZE;
    let code = std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(stack);
                serve()
            })
            .map(|h| h.join().unwrap_or(101))
            .unwrap_or_else(|_| serve())
    });
    ExitCode::from(code)
}

fn serve() -> u8 {
    let mut input = std::io::stdin().lock();
    let output = std::io::stdout().lock();
    cirkalang_lsp::run(&CirkaHost, &mut input, output)
}

/// Reads documents as `cirka lint` reads files.
struct CirkaHost;

/// How one document is read.
struct Setup {
    syntax: Syntax,
    workspace: Option<Workspace>,
    path: Option<PathBuf>,
}

impl Host for CirkaHost {
    fn project(&self, path: Option<&Path>) -> Result<Box<dyn Project + '_>, Diagnostic> {
        let library = path.is_some_and(crate::lint::in_library);
        let workspace = if library {
            None
        } else {
            crate::fmt::workspace_of(path)?
        };
        let syntax = match &workspace {
            _ if library => LIBRARY_SYNTAX,
            Some(w) => w.root_syntax(None),
            None => Syntax::DEFAULT,
        };
        Ok(Box::new(Setup {
            syntax,
            workspace,
            path: path.map(Path::to_path_buf),
        }))
    }

    /// The crash marker of a server (lsp.md section 6): in a directory of
    /// the user under the temporary directory, one for each workspace (the
    /// directory the editor starts the server in).
    fn state_dir(&self) -> Option<PathBuf> {
        let user: String = std::env::var("USER")
            .or_else(|_| std::env::var("LOGNAME"))
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        let root = std::env::current_dir().ok()?;
        let key = cirkalang_lsp::crash::hash(&root.display().to_string());
        Some(
            std::env::temp_dir()
                .join(format!("cirka-lsp-{user}"))
                .join(format!("{key:016x}")),
        )
    }
}

impl Project for Setup {
    fn syntax(&self) -> Syntax {
        self.syntax
    }

    fn loader(&self, module: &ast::Module) -> Box<dyn Loader + '_> {
        match &self.workspace {
            Some(w) => Box::new(w.loader(crate::lib_roots(), self.syntax)),
            None => {
                let (roots, own_roots) = crate::fmt::module_roots(self.path.as_deref(), module);
                Box::new(FsLoader { roots, own_roots })
            }
        }
    }
}
