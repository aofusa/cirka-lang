//! The CirkaLang side of `cirka repl` (FEAT-0309, ADR-217, ADR-218): how
//! an input of the v2 syntax is told apart, the generated module, and its
//! compilation by the front end. The loop is `cirka_driver::repl`.
//!
//! The session's module is `module ReplSession;`, which imports the base
//! (`:load`) by its module name; its own definitions hide the base's. The
//! REPL reads the v2 syntax only; a loaded file keeps its own syntax.

use cirka_diagnostics::{Diagnostic, FileId, SourceMap};
use cirka_driver::repl::{self, Base, Input, Language, Request, Want, Wrap};
use cirkalang_resolve::{Chooser, FsLoader, Loader, Source, Syntax};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The name of the session's module.
pub const ROOT: &str = "ReplSession";

/// The variable that the probe binds the expression to: its type is the
/// expression's.
const PROBE: &str = "it";

/// Words before a declaration.
const MODIFIERS: &[&str] = &["private", "total", "partial", "covering", "trusted"];

/// The language of `cirka repl`.
pub struct Cirka;

/// The offset of `part` (a slice of `whole`) in `whole`.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

/// The name at the start of `s` (after blanks), and the rest.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\''))
        .unwrap_or(s.len());
    (&s[..end], &s[end..])
}

fn is_symbol(c: char) -> bool {
    "!#$%&*+./<=>?@\\^|-~:".contains(c)
}

/// The offset in `s` of the first `=` that is not part of an operator,
/// outside brackets and strings.
fn lone_equals(s: &str) -> Option<usize> {
    let cs: Vec<(usize, char)> = s.char_indices().collect();
    let mut depth = 0i64;
    let mut in_str = false;
    let mut k = 0;
    while k < cs.len() {
        let (i, c) = cs[k];
        if in_str {
            if c == '\\' {
                k += 1;
            } else if c == '"' {
                in_str = false;
            }
            k += 1;
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '=' if depth == 0 => {
                let before = k > 0 && is_symbol(cs[k - 1].1);
                let after = k + 1 < cs.len() && is_symbol(cs[k + 1].1);
                if !before && !after {
                    return Some(i);
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// The range of `part` (a slice of `input`) without blanks and a final
/// `;`.
fn trimmed(input: &str, part: &str) -> Range<usize> {
    let t = part
        .trim_start()
        .trim_end_matches(|c: char| c == ';' || c.is_whitespace());
    let start = offset(input, t);
    start..start + t.len()
}

/// The names in a list of at most one name (none for an empty name).
fn names_of(name: &str) -> Vec<String> {
    if name.is_empty() {
        Vec::new()
    } else {
        vec![name.to_string()]
    }
}

/// The names of the declarations in a `mutual { ... }` block (`rest` is
/// the text after `mutual`): those at depth 1, and one after the `{` on
/// the first line.
fn mutual_names(rest: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |ns: Vec<String>| {
        for n in ns {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    };
    if let Some(i) = rest.find('{')
        && !rest[..i].contains('\n')
    {
        add(declared(&rest[i + 1..]).unwrap_or_default());
    }
    for (off, depth) in repl::line_starts(rest, "--") {
        if depth == 1 {
            add(declared(&rest[off..]).unwrap_or_default());
        }
    }
    out
}

/// The names that the declaration at the start of `s` defines (none for
/// an instance or a test), or `None` when `s` does not start with a
/// declaration: by its first word, after the modifiers.
fn declared(s: &str) -> Option<Vec<String>> {
    let mut rest = s;
    loop {
        let (w, r) = word(rest);
        if MODIFIERS.contains(&w) {
            rest = r;
            continue;
        }
        return match w {
            "fn" => {
                let r = r.trim_start();
                Some(match r.strip_prefix('(') {
                    // An operator: `fn (<+>)(...)`.
                    Some(op) => names_of(op.split(')').next().unwrap_or("").trim()),
                    None => names_of(word(r).0),
                })
            }
            "data" | "trait" | "effect" => Some(names_of(word(r).0)),
            "impl" | "extern" | "infix" | "infixl" | "infixr" | "prim" | "module" => {
                Some(Vec::new())
            }
            "mutual" => Some(mutual_names(r)),
            "test" if r.trim_start().starts_with('"') => Some(Vec::new()),
            "tests" if r.trim_start().starts_with('{') => Some(Vec::new()),
            _ => None,
        };
    }
}

/// Every name that the input defines: those of its first declaration and
/// of the declarations that start a line without a blank outside
/// brackets (a `:{ ... :}` block of several).
fn declared_names(input: &str) -> Vec<String> {
    let mut names = declared(input).unwrap_or_default();
    for (off, depth) in repl::line_starts(input, "--") {
        if depth != 0 || !input[off..].starts_with(|c: char| !c.is_whitespace()) {
            continue;
        }
        for n in declared(&input[off..]).unwrap_or_default() {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

/// What an input of the v2 syntax is: by its first word (after the
/// modifiers of a declaration).
pub fn classify(input: &str) -> Input {
    let all = trimmed(input, input);
    let mut rest = input;
    let mut modified = false;
    let first = loop {
        let (w, r) = word(rest);
        if MODIFIERS.contains(&w) {
            modified = true;
            rest = r;
            continue;
        }
        rest = r;
        break w;
    };
    match first {
        "import" if !modified => Input::Import { text: all },
        "let" if !modified => {
            let (w, r) = word(rest);
            let (name, r) = if ["erased", "lin", "many"].contains(&w) {
                word(r)
            } else {
                (w, r)
            };
            let Some(eq) = lone_equals(r) else {
                return Input::Expression { expr: all };
            };
            let head = r[..eq].trim();
            let ty = match head.strip_prefix(':') {
                Some(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
                _ if head.is_empty() => None,
                _ => return Input::Expression { expr: all },
            };
            if name.is_empty() {
                return Input::Expression { expr: all };
            }
            Input::Let {
                name: name.to_string(),
                ty,
                expr: trimmed(input, &r[eq + 1..]),
            }
        }
        _ if declared(input).is_some() => Input::Definition {
            names: declared_names(input),
            text: all,
        },
        _ => Input::Expression { expr: all },
    }
}

/// The syntax of the base's text: the v2 syntax, unless it parses only in
/// the legacy syntax (the test of E1011, with its limits).
fn syntax_of(text: &str) -> Syntax {
    let (_, errs) = cirkalang_syntax::parse_v2(FileId(0), text);
    if errs.is_empty() {
        return Syntax::V2;
    }
    match cirkalang_syntax::wrong_syntax(Syntax::V2, &Chooser::Program, FileId(0), text, &errs) {
        Some(_) => Syntax::Legacy,
        None => Syntax::V2,
    }
}

/// Loads the base from its text as it was read, under its module name,
/// and the other modules from the roots; the modules of the base's
/// directory are read in the base's syntax.
struct ReplLoader<'a> {
    base: Option<(&'a Base, Syntax)>,
    fs: FsLoader,
    own_syntax: Syntax,
}

impl Loader for ReplLoader<'_> {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<Source> {
        if let Some((b, syntax)) = self.base
            && path.join(".") == b.module
        {
            let file = sm.add(b.path.display().to_string(), b.text.clone());
            return Some(Source {
                file,
                text: b.text.clone(),
                syntax: Some((syntax, Chooser::Program)),
            });
        }
        let mut s = self.fs.load(sm, path)?;
        if s.syntax.is_none() {
            s.syntax = Some((self.own_syntax, Chooser::Program));
        }
        Some(s)
    }

    fn key(&self, sm: &SourceMap, file: FileId) -> Option<PathBuf> {
        self.fs.key(sm, file)
    }
}

impl Language for Cirka {
    fn tool(&self) -> &'static str {
        "cirka"
    }

    fn banner(&self) -> String {
        format!(
            "CirkaLang v{} repl (the v2 syntax; `:help` lists the commands)",
            env!("CARGO_PKG_VERSION")
        )
    }

    fn classify(&self, input: &str) -> Input {
        classify(input)
    }

    fn header(&self, base: Option<&Base>, _hidden: &[String]) -> String {
        // The session's own definitions hide those of the base: the
        // resolver prefers the names of the module to those it imports.
        match base {
            Some(b) => format!("module {ROOT};\nimport {};\n", b.module),
            None => format!("module {ROOT};\n"),
        }
    }

    fn wrap(&self, how: Wrap) -> (String, String) {
        // The library's `print` and `pure` are named through `Prelude`
        // (always importable qualified), so that a definition of the
        // session with the same name cannot capture them.
        let (before, after) = match how {
            Wrap::Unit => ("fn main() -> IO () { Prelude.pure () }\n".to_string(), ""),
            Wrap::Probe | Wrap::Force => (
                format!("fn main() -> IO () do {{ let {PROBE} = ("),
                "\n); Prelude.pure () }\n",
            ),
            Wrap::Show => (
                "fn main() -> IO () { Prelude.print (".to_string(),
                "\n) }\n",
            ),
            Wrap::Run => (
                "fn main() -> IO () do { (".to_string(),
                "\n); Prelude.pure () }\n",
            ),
        };
        (before, after.to_string())
    }

    fn value(&self, name: &str, ty: &str) -> (String, String) {
        (format!("fn {name}() -> {ty} {{\n"), "\n}\n".to_string())
    }

    fn is_action(&self, ty: &str) -> bool {
        ty == "IO" || ty.starts_with("IO ")
    }

    fn type_line(&self, expr: &str, ty: &str) -> String {
        format!("{expr} : {ty}")
    }

    fn verify_flag(&self) -> Option<&'static str> {
        Some("--contracts=verify")
    }

    fn base_module(&self, _path: &Path, text: &str) -> Result<String, String> {
        let (m, _) = match syntax_of(text) {
            Syntax::V2 => cirkalang_syntax::parse_v2(FileId(0), text),
            Syntax::Legacy => cirkalang_syntax::parse(FileId(0), text),
        };
        let name = m
            .name
            .map(|(p, _)| p.join("."))
            .unwrap_or_else(|| "Main".to_string());
        if name == ROOT {
            return Err(format!(
                "a module named `{ROOT}` cannot be loaded: the session's module has that name"
            ));
        }
        Ok(name)
    }

    fn compile(
        &self,
        sm: &mut SourceMap,
        req: &Request<'_>,
    ) -> Result<repl::Compiled, Vec<Diagnostic>> {
        let flags = crate::frontend_flags(req.opts).map_err(|d| vec![d])?;
        let base = req
            .base
            .map(|b| (b, flags.syntax.unwrap_or_else(|| syntax_of(&b.text))));
        let own_syntax = base.map(|(_, s)| s).unwrap_or(Syntax::V2);
        let dir = req
            .base
            .and_then(|b| b.path.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let mut roots = vec![dir];
        roots.extend(crate::lib_roots());
        let mut loader = ReplLoader {
            base,
            fs: FsLoader::new(roots, 1),
            own_syntax,
        };
        // The session's own module is in the v2 syntax.
        let ropts = crate::resolve_options(req.opts, Syntax::V2);
        let rp = cirkalang_resolve::resolve_program(sm, req.file, req.text, &mut loader, &ropts)
            .map_err(|mut ds| {
                cirka_diagnostics::dedup(&mut ds);
                ds
            })?;
        match req.want {
            Want::Type => {
                let (el, binders) = cirkalang_elab::elaborate_recording(&rp, sm, req.file);
                let (errors, warnings): (Vec<Diagnostic>, Vec<Diagnostic>) =
                    el.diags.into_iter().partition(|d| d.is_error());
                if !errors.is_empty() {
                    let mut all = errors;
                    all.extend(warnings);
                    return Err(all);
                }
                // The last record of the probe: the elaborator may bind it
                // twice.
                let ty = binders
                    .into_iter()
                    .rev()
                    .find(|b| {
                        b.name == PROBE
                            && b.span.file == req.file
                            && !b.ty.contains("<error>")
                            && b.ty.trim() != "_"
                    })
                    .map(|b| b.ty);
                Ok(repl::Compiled {
                    program: None,
                    ty,
                    warnings,
                })
            }
            Want::Program => {
                let libs = crate::library_modules(sm, &rp);
                let c = crate::once_each(crate::compile_resolved(sm, rp, &libs, req.opts, "repl"))?;
                Ok(repl::Compiled {
                    program: Some(c.core),
                    ty: None,
                    warnings: c.warnings,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(input: &str, r: Range<usize>) -> &str {
        &input[r]
    }

    #[test]
    fn definitions_are_told_from_expressions() {
        let def = |s: &str| match classify(s) {
            Input::Definition { names, text: r } => (names, text(s, r).to_string()),
            other => panic!("{s:?}: {other:?}"),
        };
        let names = |s: &str| def(s).0;
        assert_eq!(
            def("fn f(x : Int) -> Int { x + 1 }\n"),
            (
                vec!["f".to_string()],
                "fn f(x : Int) -> Int { x + 1 }".into()
            )
        );
        assert_eq!(names("total fn g() -> Int { 1 };"), ["g"]);
        assert_eq!(names("fn (<+>)(a : Int, b : Int) -> Int { a }"), ["<+>"]);
        assert_eq!(names("data Shape { Circle Int; }"), ["Shape"]);
        assert_eq!(names("trait Size(a) { fn size(x : a) -> Int; }"), ["Size"]);
        assert!(names("impl Show Shape { fn show(s) { \"s\" } }").is_empty());
        assert!(names("test \"one\" { pure () }").is_empty());
        assert!(names("tests {\n  test \"in\" { pure () }\n}").is_empty());
        // An input of several declarations defines all their names (those
        // that start a line outside brackets).
        assert_eq!(
            names("fn a() -> Int { 1 }\nfn b() -> Int {\n  2\n}\ndata T { A; }\n"),
            ["a", "b", "T"]
        );
        assert_eq!(
            names(
                "mutual {\n  fn even(n : Int) -> Bool { odd n }\n  fn odd(n : Int) -> Bool { even n }\n}\n"
            ),
            ["even", "odd"]
        );
        assert_eq!(names("mutual { fn p() -> Int { 1 } }"), ["p"]);
        match classify("  import Std.Effect;\n") {
            Input::Import { text: r } => {
                assert_eq!(&"  import Std.Effect;\n"[r], "import Std.Effect")
            }
            other => panic!("{other:?}"),
        }
        // Expressions, also those that start like a name of a declaration.
        for s in [
            "1 + 2",
            "f 3;",
            "test 3",
            "match x { _ => 1 }",
            "do { pure () }",
            "let",
        ] {
            assert!(matches!(classify(s), Input::Expression { .. }), "{s}");
        }
        let s = " area (Circle 2) ;\n";
        let Input::Expression { expr } = classify(s) else {
            panic!("not an expression");
        };
        assert_eq!(&s[expr], "area (Circle 2)");
    }

    #[test]
    fn let_inputs_are_values() {
        let s = "let x = 1 + 2;\n";
        assert_eq!(
            classify(s),
            Input::Let {
                name: "x".into(),
                ty: None,
                expr: 8..13
            }
        );
        let s = "let ys : List Int = [1, 2]\n";
        let Input::Let { name, ty, expr } = classify(s) else {
            panic!("not a let");
        };
        assert_eq!(
            (name.as_str(), ty.as_deref(), &s[expr]),
            ("ys", Some("List Int"), "[1, 2]")
        );
        // `==` is not the `=` of a `let`.
        assert!(matches!(classify("let b = 1 == 2"), Input::Let { .. }));
        assert!(matches!(classify("let b == 2"), Input::Expression { .. }));
        assert!(matches!(classify("let = 2"), Input::Expression { .. }));
    }

    #[test]
    fn the_base_module_is_named_by_its_header() {
        let p = Path::new("x.cirka");
        assert_eq!(
            Cirka.base_module(p, "module Shapes;\nfn f() -> Int { 1 }\n"),
            Ok("Shapes".into())
        );
        assert_eq!(
            Cirka.base_module(p, "fn f() -> Int { 1 }\n"),
            Ok("Main".into())
        );
        assert_eq!(Cirka.base_module(p, "module A.B;\n"), Ok("A.B".into()));
        // A legacy file keeps its syntax.
        assert_eq!(syntax_of("module Old\n\nf : Int\nf = 1\n"), Syntax::Legacy);
        assert_eq!(
            Cirka.base_module(p, "module Old\n\nf : Int\nf = 1\n"),
            Ok("Old".into())
        );
        assert!(Cirka.base_module(p, "module ReplSession;\n").is_err());
    }

    #[test]
    fn the_loader_tells_a_file_reached_twice() {
        // BUG-0179: with the source roots `Sub` and its parent, `A.cirka`
        // is both `A` and `Sub.A`; the session's loader forwards the
        // identity of the files, so that the resolver rejects it.
        let dir = std::env::temp_dir().join(format!("cirka-repl-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Sub/A.cirka"), "module A;\nfn a() -> Int { 1 }\n").unwrap();
        let text = "module ReplSession;\nimport A;\nimport Sub.A;\n";
        let mut sm = SourceMap::new();
        let id = sm.add("<repl>", text);
        let mut loader = ReplLoader {
            base: None,
            fs: FsLoader::new(vec![dir.join("Sub"), dir.clone()], 1),
            own_syntax: Syntax::V2,
        };
        let opts = cirkalang_resolve::Options {
            prelude: false,
            syntax: Syntax::V2,
            ..Default::default()
        };
        let e = cirkalang_resolve::resolve_program(&mut sm, id, text, &mut loader, &opts)
            .map(|_| ())
            .unwrap_err();
        assert!(
            e.iter()
                .any(|d| d.message.contains("is already loaded as module `A`")),
            "{e:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
