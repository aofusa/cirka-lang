//! The diagnostics of one document: the front end run on its text in
//! memory, as `cirka check` and `cirka lint` run it on a file.

use cirka_diagnostics::{Diagnostic, FileId, SourceMap};
use cirkalang_lint::{Analysis, Config};
use cirkalang_resolve::{Loader, Syntax, TestMode};
use cirkalang_syntax::ast;
use std::collections::HashSet;
use std::path::Path;

/// What the server needs from the command that runs it: how a document is
/// read. `cirka lsp` reads it as `cirka lint` reads a file (its package,
/// its `cirka.toml`, the libraries); the crate cannot depend on `cirka`.
pub trait Host {
    /// How the document at `path` is read (`None`: a document that is not
    /// a file), or the error that prevents reading it (a `cirka.toml`
    /// that cannot be read; its labels are dropped).
    fn project(&self, path: Option<&Path>) -> Result<Box<dyn Project + '_>, Diagnostic>;
}

/// How one document is read.
pub trait Project {
    /// The syntax of the document.
    fn syntax(&self) -> Syntax;

    /// A new loader of the imports of `module` (the document, parsed in
    /// [`Project::syntax`]).
    fn loader(&self, module: &ast::Module) -> Box<dyn Loader + '_>;
}

/// How far the front end runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// While the document is edited: parsing, name resolution,
    /// elaboration and the linter. Nothing runs an external program.
    Edit,
    /// When it is saved: also the checks of totality, refinements and
    /// contracts (`cirkalang-check`), which may run Z3.
    Save,
}

/// The diagnostics of a document, and the sources they point into.
pub struct Report {
    /// The document and the modules it imports.
    pub sm: SourceMap,
    /// The document.
    pub file: FileId,
    pub diags: Vec<Diagnostic>,
}

/// The diagnostics of the document `text` named `name` (at `path`, if it
/// is a file): the errors of the first stage that has errors (with its
/// warnings), else the warnings of the compiler and of the linter.
pub fn analyze(
    host: &dyn Host,
    name: &str,
    path: Option<&Path>,
    text: &str,
    depth: Depth,
) -> Report {
    let mut sm = SourceMap::new();
    let file = sm.add(name, text);
    let mut diags = run(host, &mut sm, file, path, text, depth);
    cirka_diagnostics::dedup(&mut diags);
    Report { sm, file, diags }
}

fn run(
    host: &dyn Host,
    sm: &mut SourceMap,
    file: FileId,
    path: Option<&Path>,
    text: &str,
    depth: Depth,
) -> Vec<Diagnostic> {
    let project = match host.project(path) {
        Ok(p) => p,
        Err(mut d) => {
            // Its spans would be in no file of `sm`.
            d.labels.clear();
            d.suggestions.clear();
            return vec![d];
        }
    };
    let syntax = project.syntax();
    let (module, _) = cirkalang_syntax::parse_with(syntax, file, text);
    // As the linter reads a module: with the Prelude and its tests.
    let opts = cirkalang_resolve::Options {
        tests: TestMode::Check,
        syntax,
        ..Default::default()
    };
    let resolved = {
        let mut loader = project.loader(&module);
        cirkalang_resolve::resolve_program(sm, file, text, loader.as_mut(), &opts)
    };
    let program = match resolved {
        Ok(p) => p,
        Err(errs) => return errs,
    };
    let el = cirkalang_elab::elaborate_in(&program, sm, false);
    let (errors, mut out): (Vec<Diagnostic>, Vec<Diagnostic>) =
        el.diags.into_iter().partition(Diagnostic::is_error);
    let tt = match el.program {
        Some(tt) if errors.is_empty() => tt,
        _ => {
            let mut all = errors;
            all.extend(out);
            return all;
        }
    };
    if depth == Depth::Save {
        // Only the document's own obligations: those of the modules it
        // imports are theirs (as `cirka check` trusts the libraries').
        let trusted: HashSet<String> = program
            .modules
            .iter()
            .filter(|m| m.file != file)
            .map(|m| m.name.clone())
            .collect();
        let checked = cirkalang_check::check_with(
            &program,
            &tt,
            None,
            cirkalang_check::Contracts::Verify,
            &trusted,
        );
        out.extend(checked.diags);
    }
    // The linter reads the AST and the comments of the document again.
    let (ast, surface, errs) = cirkalang_syntax::parse_with_surface(syntax, file, text);
    if errs.iter().any(Diagnostic::is_error) {
        return out;
    }
    let analysis = Analysis {
        file,
        syntax,
        ast,
        surface,
        program,
        warnings: Vec::new(),
    };
    out.extend(cirkalang_lint::lint(
        &analysis.input(sm),
        &Config::default(),
    ));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cirkalang_resolve::FsLoader;
    use std::path::PathBuf;

    /// Reads every document in the v2 syntax, with its imports from the
    /// directory of its file and from the libraries of the repository.
    pub(crate) struct TestHost;

    struct TestProject {
        roots: Vec<PathBuf>,
    }

    impl Host for TestHost {
        fn project(&self, path: Option<&Path>) -> Result<Box<dyn Project + '_>, Diagnostic> {
            if path.is_some_and(|p| p.ends_with("bad-project.cirka")) {
                return Err(Diagnostic::error("cannot read cirka.toml"));
            }
            let lib = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang");
            let own = path
                .and_then(Path::parent)
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            Ok(Box::new(TestProject {
                roots: vec![own, lib.join("core"), lib.join("std")],
            }))
        }
    }

    impl Project for TestProject {
        fn syntax(&self) -> Syntax {
            Syntax::V2
        }

        fn loader(&self, _module: &ast::Module) -> Box<dyn Loader + '_> {
            Box::new(FsLoader {
                roots: self.roots.clone(),
                own_roots: 1,
            })
        }
    }

    fn codes(text: &str, depth: Depth) -> Vec<(String, u32, u32)> {
        let r = analyze(&TestHost, "/nowhere/Main.cirka", None, text, depth);
        r.diags
            .iter()
            .map(|d| {
                let s = d.primary_span().unwrap_or_default();
                (d.code.clone().unwrap_or_default(), s.start, s.end)
            })
            .collect()
    }

    #[test]
    fn reports_the_errors_of_each_stage() {
        // Name resolution.
        let src = "module Main;\n\nfn main() -> IO () { printInt zzz }\n";
        let at = src.find("zzz").unwrap() as u32;
        assert_eq!(codes(src, Depth::Edit), [("E1101".to_string(), at, at + 3)]);
        // A program without errors has none.
        let ok = "module Main;\n\nfn main() -> IO () { printInt 1 }\n";
        assert!(codes(ok, Depth::Edit).is_empty());
        assert!(codes(ok, Depth::Save).is_empty());
    }

    #[test]
    fn reports_the_warnings_of_the_linter() {
        let src = "module Main;\n\nfn f(x : Int, y : Int) -> Int { x }\n\nfn main() -> IO () { printInt (f 1 2) }\n";
        let got = codes(src, Depth::Edit);
        let at = src.find("y :").unwrap() as u32;
        assert_eq!(got, [("W1402".to_string(), at, at + 1)]);
    }

    #[test]
    fn a_project_that_cannot_be_read_is_one_diagnostic() {
        let r = analyze(
            &TestHost,
            "x",
            Some(Path::new("/x/bad-project.cirka")),
            "",
            Depth::Edit,
        );
        assert_eq!(r.diags.len(), 1);
        assert_eq!(r.diags[0].message, "cannot read cirka.toml");
    }

    /// Every prefix of a program (cut anywhere, also inside a character)
    /// gives diagnostics, never a panic.
    #[test]
    fn truncated_sources_do_not_panic() {
        let src = "module Main;\n\n-- あ𝄞\ndata T { A; B Int; }\n\n\
                   fn f(t : T) -> Int {\n  match t { A => 0; B n => n + 1; }\n}\n\n\
                   fn main() -> IO () { let s = \"é\"; printInt (f (B 2)) }\n";
        for (i, _) in src.char_indices() {
            let _ = analyze(
                &TestHost,
                "/nowhere/Main.cirka",
                None,
                &src[..i],
                Depth::Edit,
            );
        }
    }
}
