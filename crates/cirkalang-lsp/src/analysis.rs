//! The diagnostics of one document: the front end run on its text in
//! memory, as `cirka check` and `cirka lint` run it on a file.

use cirka_diagnostics::{Diagnostic, FileId, SourceMap, Span};
use cirkalang_elab::{BinderType, tt};
use cirkalang_lint::{Analysis, Config};
use cirkalang_resolve::{Loader, Syntax, TestMode, rast};
use cirkalang_syntax::ast;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What the server needs from the command that runs it: how a document is
/// read. `cirka lsp` reads it as `cirka lint` reads a file (its package,
/// its `cirka.toml`, the libraries); the crate cannot depend on `cirka`.
pub trait Host {
    /// How the document at `path` is read (`None`: a document that is not
    /// a file), or the error that prevents reading it (a `cirka.toml`
    /// that cannot be read; its labels are dropped).
    fn project(&self, path: Option<&Path>) -> Result<Box<dyn Project + '_>, Diagnostic>;

    /// The directory of the crash marker ([`crate::crash`]), or `None` for
    /// no marker.
    fn state_dir(&self) -> Option<PathBuf> {
        None
    }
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
    /// elaboration, the checks that need no solver
    /// ([`cirkalang_check::check_without_solver`]) and the linter. Nothing
    /// runs an external program.
    Edit,
    /// When it is opened or saved: also the full checks
    /// (`--contracts=verify`: refinements and contracts, and what Z3
    /// decides about termination).
    Save,
}

/// The diagnostics of a document, and the sources they point into.
pub struct Report {
    /// The document and the modules it imports.
    pub sm: SourceMap,
    /// The document.
    pub file: FileId,
    /// The diagnostics of the stages that run at every depth.
    pub diags: Vec<Diagnostic>,
    /// At [`Depth::Save`], the diagnostics of the full checks that the
    /// checks without a solver do not give (the verification).
    pub verification: Vec<Diagnostic>,
    /// The syntax the document was read in.
    pub syntax: Syntax,
    /// What the front end knew of the document, for the requests of the
    /// editor (hover, definition, symbols).
    pub front: Front,
}

/// What the stages of the front end made of the document, as far as they
/// ran: each is `None` (or empty) when an earlier stage stopped. They are
/// the results of the analysis of the text that the report is for.
#[derive(Default)]
pub struct Front {
    /// The document as parsed, also when it has errors.
    pub module: Option<ast::Module>,
    /// The resolved program: the document and what it imports.
    pub program: Option<rast::Program>,
    /// The elaborated program, when elaboration had no errors.
    pub tt: Option<tt::Program>,
    /// The types of the binders of the document (also from a program that
    /// does not elaborate), from the elaborator's opt-in record.
    pub binders: HashMap<Span, BinderType>,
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
    let mut front = Front::default();
    let mut syntax = Syntax::DEFAULT;
    let (mut diags, mut verification) = run(
        host,
        &mut sm,
        file,
        path,
        text,
        depth,
        &mut front,
        &mut syntax,
    );
    cirka_diagnostics::dedup(&mut diags);
    cirka_diagnostics::dedup(&mut verification);
    Report {
        sm,
        file,
        diags,
        verification,
        syntax,
        front,
    }
}

/// What makes two diagnostics the same (as for
/// [`cirka_diagnostics::dedup`]).
fn key(d: &Diagnostic) -> (Option<String>, Option<Span>, String) {
    (d.code.clone(), d.primary_span(), d.message.clone())
}

fn run(
    host: &dyn Host,
    sm: &mut SourceMap,
    file: FileId,
    path: Option<&Path>,
    text: &str,
    depth: Depth,
    front: &mut Front,
    syntax_out: &mut Syntax,
) -> (Vec<Diagnostic>, Vec<Diagnostic>) {
    let project = match host.project(path) {
        Ok(p) => p,
        Err(mut d) => {
            // Its spans would be in no file of `sm`.
            d.labels.clear();
            d.suggestions.clear();
            return (vec![d], Vec::new());
        }
    };
    let syntax = project.syntax();
    *syntax_out = syntax;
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
    front.module = Some(module);
    match resolved {
        Ok(p) => front.program = Some(p),
        Err(errs) => return (errs, Vec::new()),
    }
    let Some(program) = front.program.as_ref() else {
        return (Vec::new(), Vec::new());
    };
    let (el, binders) = cirkalang_elab::elaborate_recording(program, sm, file);
    // The last record of a place: the elaborator may bind a name twice.
    // (A name `_` binds nothing, and a type with an error says nothing: the
    // record before it, if there is one, stays.)
    front.binders = binders
        .into_iter()
        .filter(|b| b.name != "_" && !b.ty.contains("<error>"))
        .map(|b| (b.span, b))
        .collect();
    let (errors, mut out): (Vec<Diagnostic>, Vec<Diagnostic>) =
        el.diags.into_iter().partition(Diagnostic::is_error);
    let tt = match el.program {
        Some(tt) if errors.is_empty() => tt,
        _ => {
            let mut all = errors;
            all.extend(out);
            return (all, Vec::new());
        }
    };
    // Only the document's own obligations: those of the modules it
    // imports are theirs (as `cirka check` trusts the libraries').
    let trusted: HashSet<String> = program
        .modules
        .iter()
        .filter(|m| m.file != file)
        .map(|m| m.name.clone())
        .collect();
    let live = cirkalang_check::check_without_solver(program, &tt, &trusted);
    let mut stop = live.diags.iter().any(Diagnostic::is_error);
    let mut verification = Vec::new();
    if depth == Depth::Save {
        let full = cirkalang_check::check_with(
            program,
            &tt,
            None,
            cirkalang_check::Contracts::Verify,
            &trusted,
        );
        let seen: HashSet<_> = live.diags.iter().map(key).collect();
        verification = full
            .diags
            .into_iter()
            .filter(|d| !seen.contains(&key(d)))
            .collect();
        stop |= verification.iter().any(Diagnostic::is_error);
    }
    out.extend(live.diags);
    front.tt = Some(tt);
    // The first stage with errors stops the later ones (ADR-190, 203).
    if stop {
        return (out, verification);
    }
    // The linter reads the AST and the comments of the document again.
    let (ast, surface, errs) = cirkalang_syntax::parse_with_surface(syntax, file, text);
    if errs.iter().any(Diagnostic::is_error) {
        return (out, verification);
    }
    // The linter takes the program for its run; it is given back.
    let Some(program) = front.program.take() else {
        return (out, verification);
    };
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
    front.program = Some(analysis.program);
    (out, verification)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cirkalang_resolve::FsLoader;

    /// Reads every document in the v2 syntax (in the legacy syntax when
    /// its path has `legacy` in it), with its imports from the directory
    /// of its file and from the libraries of the repository.
    pub(crate) struct TestHost;

    /// [`TestHost`] with a directory for the crash marker.
    pub(crate) struct DirHost(pub(crate) PathBuf);

    struct TestProject {
        syntax: Syntax,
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
            let legacy = path.is_some_and(|p| p.to_string_lossy().contains("legacy"));
            Ok(Box::new(TestProject {
                syntax: if legacy { Syntax::Legacy } else { Syntax::V2 },
                roots: vec![own, lib.join("core"), lib.join("std")],
            }))
        }
    }

    impl Host for DirHost {
        fn project(&self, path: Option<&Path>) -> Result<Box<dyn Project + '_>, Diagnostic> {
            let host: &'static TestHost = &TestHost;
            host.project(path)
        }

        fn state_dir(&self) -> Option<PathBuf> {
            Some(self.0.clone())
        }
    }

    impl Project for TestProject {
        fn syntax(&self) -> Syntax {
            self.syntax
        }

        fn loader(&self, _module: &ast::Module) -> Box<dyn Loader + '_> {
            Box::new(FsLoader {
                roots: self.roots.clone(),
                own_roots: 1,
            })
        }
    }

    /// The code and the bytes of the primary label of every diagnostic,
    /// the verification included.
    fn codes(text: &str, depth: Depth) -> Vec<(String, u32, u32)> {
        let r = analyze(&TestHost, "/nowhere/Main.cirka", None, text, depth);
        r.diags
            .iter()
            .chain(&r.verification)
            .map(|d| {
                let s = d.primary_span().unwrap_or_default();
                (d.code.clone().unwrap_or_default(), s.start, s.end)
            })
            .collect()
    }

    fn code_list(text: &str, depth: Depth) -> Vec<String> {
        codes(text, depth).into_iter().map(|(c, _, _)| c).collect()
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

    /// A definition that cannot be shown to terminate is reported while
    /// the document is edited (no solver is needed for it) and when it is
    /// saved; a precondition that does not hold only when it is saved. The
    /// precondition is decided by evaluation, so the test needs no Z3 (it
    /// is an error with Z3 or without it). An error of the checks stops the
    /// linter.
    #[test]
    fn the_checks_run_at_each_depth() {
        let spin = "module Main;\n\ntotal fn spin(s : String) -> Int { spin s }\n";
        assert_eq!(code_list(spin, Depth::Edit), ["E0502"]);
        assert_eq!(code_list(spin, Depth::Save), ["E0502"]);
        let r = analyze(&TestHost, "/nowhere/Main.cirka", None, spin, Depth::Save);
        assert!(r.verification.is_empty());
        let pre = "module Main;\n\n\
                   fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }\n\n\
                   fn bad() -> Int { clamp 5 1 0 }\n\n\
                   fn f(x : Int, y : Int) -> Int { x }\n";
        assert_eq!(code_list(pre, Depth::Edit), ["W1402"]);
        assert_eq!(code_list(pre, Depth::Save), ["E0501"]);
        let r = analyze(&TestHost, "/nowhere/Main.cirka", None, pre, Depth::Save);
        assert!(r.diags.is_empty());
        let at = pre.find("clamp 5").unwrap() as u32;
        assert_eq!(r.verification[0].primary_span().map(|s| s.start), Some(at));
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

    /// Truncated sources give diagnostics, never a panic: one program cut
    /// at every character (also inside one), and programs of the test
    /// suite in both syntaxes cut at every line and at a few offsets (the
    /// whole of each also at the depth of a save).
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
        let programs = [
            (
                "/nowhere/Main.cirka",
                include_str!("../../../tests/cirkalang/run/v001/fib.cirka"),
            ),
            (
                "/nowhere/Main.cirka",
                include_str!("../../../tests/cirkalang/run/v004/proof_none.cirka"),
            ),
            (
                "/nowhere/legacy/Main.cirka",
                include_str!("../../../tests/cirkalang/run/v004/refine.cirka"),
            ),
            (
                "/nowhere/legacy/Main.cirka",
                include_str!("../../../tests/cirkalang/run/v002/derive.cirka"),
            ),
        ];
        for (path, text) in programs {
            let mut cuts: Vec<usize> = text.match_indices('\n').map(|(i, _)| i + 1).collect();
            for at in [1, 7, 13, 40, 97, 211] {
                let mut at = at.min(text.len());
                while !text.is_char_boundary(at) {
                    at -= 1;
                }
                cuts.push(at);
            }
            for at in cuts {
                let _ = analyze(
                    &TestHost,
                    path,
                    Some(Path::new(path)),
                    &text[..at],
                    Depth::Edit,
                );
            }
            let _ = analyze(&TestHost, path, Some(Path::new(path)), text, Depth::Save);
        }
    }
}
