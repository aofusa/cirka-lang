//! The Haskell side of `achc repl` (FEAT-0309, ADR-217, ADR-218): how an
//! input is told apart, the generated module and its compilation. The loop
//! is `cirka_driver::repl`.
//!
//! The session's module is `module Main where`: top-level declarations,
//! then a generated `main` (`main = print (…)` for an expression, which
//! also gives `check` the `main` it needs, E0606). A loaded module named
//! `Main` is imported as `ReplBase` (its header is renamed in the text
//! the session reads); a file without a header cannot be loaded.

use cirka_diagnostics::{Diagnostic, FileId, SourceMap};
use cirka_driver::repl::{self, Base, Input, Language, Request, Want, Wrap};
use std::path::{Path, PathBuf};

/// The variable that the probe binds the expression to.
const PROBE: &str = "it";

/// The name a loaded module `Main` is imported by.
pub const BASE_MAIN: &str = "ReplBase";

/// The language of `achc repl`.
pub struct Haskell;

fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

/// The name at the start of `s` (after blanks), and the rest.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\'' || c == '.'))
        .unwrap_or(s.len());
    (&s[..end], &s[end..])
}

fn is_symbol(c: char) -> bool {
    "!#$%&*+./<=>?@\\^|-~:".contains(c)
}

/// The byte offset in `s` of the first `op` outside brackets and strings
/// (a whole run of symbols, or the word `op`).
fn top_pos(s: &str, op: &str) -> Option<usize> {
    let cs: Vec<(usize, char)> = s.char_indices().collect();
    let mut depth = 0i64;
    let mut k = 0;
    while k < cs.len() {
        let (at, c) = cs[k];
        match c {
            '"' => {
                k += 1;
                while k < cs.len() && cs[k].1 != '"' {
                    if cs[k].1 == '\\' {
                        k += 1;
                    }
                    k += 1;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 && is_symbol(c) => {
                let run: String = cs[k..]
                    .iter()
                    .map(|&(_, c)| c)
                    .take_while(|&c| is_symbol(c))
                    .collect();
                if run == op {
                    return Some(at);
                }
                k += run.chars().count();
                continue;
            }
            _ if depth == 0 && c.is_alphabetic() => {
                let w: String = cs[k..]
                    .iter()
                    .map(|&(_, c)| c)
                    .take_while(|&c| c.is_alphanumeric() || c == '_' || c == '\'')
                    .collect();
                if w == op {
                    return Some(at);
                }
                k += w.chars().count();
                continue;
            }
            _ => {}
        }
        k += 1;
    }
    None
}

/// Whether `s` has, outside brackets and strings, the operator `op` (a
/// whole run of symbols), or the word `op`.
fn has_top(s: &str, op: &str) -> bool {
    top_pos(s, op).is_some()
}

fn is_var(name: &str) -> bool {
    name.starts_with(|c: char| c.is_lowercase() || c == '_')
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

/// The words of `s` outside brackets: a group in brackets and a name in
/// backquotes are one word.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i64;
    let mut tick = false;
    for c in s.chars() {
        match c {
            '`' if depth <= 0 => {
                tick = !tick;
                cur.push(c);
            }
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(c);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && depth <= 0 && !tick => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The operator that a word is that a function can define: symbols (not
/// a constructor operator, which starts with `:`), or a variable in
/// backquotes.
fn operator_of(t: &str) -> Option<String> {
    if t.len() > 2 && t.starts_with('`') && t.ends_with('`') {
        let name = &t[1..t.len() - 1];
        return is_var(name).then(|| name.to_string());
    }
    (!t.is_empty() && !t.starts_with(':') && t.chars().all(is_symbol)).then(|| t.to_string())
}

/// The names that start with a lower-case letter in the pattern `s`.
fn vars_of(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if is_ident_char(c) {
            cur.push(c);
            continue;
        }
        let w = std::mem::take(&mut cur);
        if is_var(&w) && w != "_" && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// The names that the left side `lhs` of a binding defines: the operator
/// of an infix definition (`x <+> y`, ``a `op` b``), the function of
/// `f x y` and `(<+>) a b`, or the variables of a pattern binding.
fn lhs_names(lhs: &str) -> Vec<String> {
    let ts = tokens(lhs);
    let Some(first) = ts.first() else {
        return Vec::new();
    };
    if let Some(inner) = first
        .strip_prefix('(')
        .and_then(|f| f.strip_suffix(')'))
        .map(str::trim)
        && !inner.is_empty()
        && inner.chars().all(is_symbol)
    {
        return vec![inner.to_string()];
    }
    if let Some(op) = ts.iter().skip(1).find_map(|t| operator_of(t)) {
        return vec![op];
    }
    if is_var(first) {
        return vec![first.clone()];
    }
    vars_of(lhs)
}

/// The names of the signature at the start of `s` (`f, g :: T`,
/// `(<+>) :: T`), when everything before its `::` is a list of names:
/// `read "5" :: Int` is an expression.
fn sig_names(s: &str) -> Option<Vec<String>> {
    let at = top_pos(s, "::")?;
    let mut out = Vec::new();
    for part in s[..at].split(',') {
        let p = part.trim();
        let op = p
            .strip_prefix('(')
            .and_then(|x| x.strip_suffix(')'))
            .map(str::trim)
            .filter(|x| !x.is_empty() && x.chars().all(is_symbol));
        match op {
            Some(op) => out.push(op.to_string()),
            None if is_var(p) && p.chars().all(is_ident_char) => out.push(p.to_string()),
            None => return None,
        }
    }
    Some(out)
}

/// The names that the declaration `chunk` defines.
fn chunk_names(chunk: &str) -> Vec<String> {
    let (first, rest) = word(chunk);
    match first {
        "data" | "newtype" | "type" | "class" => {
            let (w, r) = word(rest);
            let name = if ["family", "instance"].contains(&w) {
                word(r).0
            } else {
                w
            };
            if name.is_empty() {
                Vec::new()
            } else {
                vec![name.to_string()]
            }
        }
        "instance" | "infix" | "infixl" | "infixr" | "foreign" | "deriving" | "import" => {
            Vec::new()
        }
        _ => sig_names(chunk)
            .or_else(|| {
                let eq = top_pos(chunk, "=")?;
                let end = top_pos(chunk, "|").filter(|&p| p < eq).unwrap_or(eq);
                Some(lhs_names(&chunk[..end]))
            })
            .unwrap_or_default(),
    }
}

/// Every name that the input `t` (without blanks around it) defines: its
/// declarations are the lines that start without a blank outside brackets.
fn all_names(t: &str) -> Vec<String> {
    let starts: Vec<usize> = repl::line_starts(t, "--")
        .into_iter()
        .filter(|&(off, depth)| depth == 0 && t[off..].starts_with(|c: char| !c.is_whitespace()))
        .map(|(off, _)| off)
        .collect();
    let mut names: Vec<String> = Vec::new();
    for (i, &off) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(t.len());
        for n in chunk_names(&t[off..end]) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    names
}

/// What a Haskell input is: an import, a declaration (by its first word,
/// or a top-level `=`, or a `::` with only names before it), `let x = e`
/// (a binding, without `in`), or an expression.
pub fn classify(input: &str) -> Input {
    let t = input.trim();
    let start = offset(input, t);
    let all = start..start + t.len();
    let (first, rest) = word(t);
    match first {
        "import" => Input::Import { text: all },
        "data" | "newtype" | "type" | "class" | "instance" | "infix" | "infixl" | "infixr"
        | "foreign" | "deriving" => Input::Definition {
            names: all_names(t),
            text: all,
        },
        "let" if !has_top(rest, "in") => {
            let body = rest.trim_start();
            let s = offset(input, body);
            Input::Definition {
                names: all_names(body.trim_end()),
                text: s..start + t.len(),
            }
        }
        "let" | "if" | "case" | "do" => Input::Expression { expr: all },
        _ if has_top(t, "=") || sig_names(t).is_some() => Input::Definition {
            names: all_names(t),
            text: all,
        },
        _ => Input::Expression { expr: all },
    }
}

/// Loads the base from its text as it was read, under the name the
/// session imports it by (a module `Main` renamed `ReplBase`), and the
/// other modules from the roots.
struct ReplLoader<'a> {
    base: Option<&'a Base>,
    fs: achc_rename::FsLoader,
}

/// The text of the base as the session reads it: a module `Main` renamed
/// [`BASE_MAIN`] in its header (the lines stay where they are).
fn base_text(b: &Base) -> String {
    if b.module != BASE_MAIN {
        return b.text.clone();
    }
    let (m, _) = achc_syntax::parse_with(FileId(0), &b.text, &[]);
    match m.name {
        Some(id) if id.name == "Main" => {
            let (s, e) = (id.span.start as usize, id.span.end as usize);
            format!("{}{BASE_MAIN}{}", &b.text[..s], &b.text[e..])
        }
        _ => b.text.clone(),
    }
}

impl achc_rename::Loader for ReplLoader<'_> {
    fn load(&mut self, sm: &mut SourceMap, name: &str) -> Option<(FileId, String, bool)> {
        if let Some(b) = self.base
            && name == b.module
        {
            let text = base_text(b);
            let id = sm.add(b.path.display().to_string(), text.clone());
            let chs = b.path.extension().is_some_and(|e| e == "chs");
            return Some((id, text, chs));
        }
        achc_rename::Loader::load(&mut self.fs, sm, name)
    }
}

impl Language for Haskell {
    fn tool(&self) -> &'static str {
        "achc"
    }

    fn banner(&self) -> String {
        "aCHC repl (Haskell; `:help` lists the commands)".to_string()
    }

    fn classify(&self, input: &str) -> Input {
        classify(input)
    }

    fn header(&self, base: Option<&Base>, hidden: &[String]) -> String {
        // What the session defines hides what the base and the Prelude
        // export under the same name (a name that is not exported is
        // hidden without an error).
        let list = hidden
            .iter()
            .map(|n| {
                if n.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                    n.clone()
                } else {
                    format!("({n})")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let hiding = if hidden.is_empty() {
            String::new()
        } else {
            format!(" hiding ({list})")
        };
        let mut h = "module Main where\n".to_string();
        if !hidden.is_empty() {
            h.push_str(&format!("import Prelude{hiding}\n"));
        }
        if let Some(b) = base {
            h.push_str(&format!("import {}{hiding}\n", b.module));
        }
        h
    }

    fn wrap(&self, how: Wrap) -> (String, String) {
        // The expression starts on the line of `main`; the lines after it
        // are indented, so that the layout goes on.
        let unit = "main :: IO ()\nmain = return ()\n";
        match how {
            Wrap::Unit => (unit.to_string(), String::new()),
            Wrap::Probe => (format!("{PROBE} = ("), format!("\n  )\n{unit}")),
            // Forced to its head normal form: `it` is used by `main`.
            Wrap::Force => (
                format!("{PROBE} = ("),
                format!("\n  )\nmain :: IO ()\nmain = {PROBE} `seq` return ()\n"),
            ),
            Wrap::Show => (
                "main :: IO ()\nmain = print (".to_string(),
                "\n  )\n".to_string(),
            ),
            Wrap::Run => (
                "main :: IO ()\nmain = (".to_string(),
                "\n  ) >> return ()\n".to_string(),
            ),
        }
    }

    fn value(&self, name: &str, ty: &str) -> (String, String) {
        (format!("{name} :: {ty}\n{name} = "), "\n".to_string())
    }

    fn is_action(&self, ty: &str) -> bool {
        ty == "IO" || ty.starts_with("IO ")
    }

    fn type_line(&self, expr: &str, ty: &str) -> String {
        format!("{expr} :: {ty}")
    }

    fn verify_flag(&self) -> Option<&'static str> {
        None
    }

    fn base_module(&self, path: &Path, text: &str) -> Result<String, String> {
        let (m, _) = achc_syntax::parse_with(FileId(0), text, &[]);
        match m.name {
            Some(id) if id.name == "Main" => Ok(BASE_MAIN.to_string()),
            Some(id) => Ok(id.name),
            None => Err(format!(
                "{} has no `module NAME where` header: `achc repl` loads modules with one",
                path.display()
            )),
        }
    }

    fn compile(
        &self,
        sm: &mut SourceMap,
        req: &Request<'_>,
    ) -> Result<repl::Compiled, Vec<Diagnostic>> {
        let fopts = crate::frontend_options(req.opts).map_err(|d| vec![d])?;
        let dir = req
            .base
            .and_then(|b| b.path.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let mut loader = ReplLoader {
            base: req.base,
            fs: achc_rename::FsLoader {
                roots: vec![dir, crate::lib_dir()],
            },
        };
        let rn = achc_rename::rename_program(
            sm,
            req.file,
            req.text,
            false,
            &mut loader,
            &achc_rename::Options::default(),
        )?;
        match req.want {
            Want::Type => {
                let lib = crate::lib_dir();
                let tp = achc_typeck::typecheck_in(
                    &rn,
                    Some(&*sm),
                    &|f| Path::new(f).starts_with(&lib),
                    fopts.ownership,
                )?;
                let probe = format!("Main.{PROBE}");
                let ty = tp
                    .binds
                    .iter()
                    .flat_map(|g| g.binds())
                    .find(|b| b.name == probe)
                    .map(|b| achc_typeck::types::show(&b.ty));
                Ok(repl::Compiled {
                    program: None,
                    ty,
                    warnings: tp.warnings.clone(),
                })
            }
            Want::Program => {
                let c = crate::compile_renamed(sm, &rn, fopts, req.opts, "repl")?;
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

    #[test]
    fn haskell_inputs_are_told_apart() {
        let def = |s: &str| match classify(s) {
            Input::Definition { names, text } => (names, s[text].to_string()),
            other => panic!("{s:?}: {other:?}"),
        };
        let names = |s: &str| def(s).0;
        assert_eq!(
            def("double x = x * 2\n"),
            (vec!["double".to_string()], "double x = x * 2".into())
        );
        assert_eq!(names("f :: Int -> Int; f x = x\n"), ["f"]);
        assert_eq!(names("data Shape = Circle Int | Rect Int Int"), ["Shape"]);
        assert!(names("instance Show T where show _ = \"T\"").is_empty());
        assert_eq!(def("let y = 3"), (vec!["y".to_string()], "y = 3".into()));
        assert_eq!(names("f x | x > 0 = 1"), ["f"]);
        assert!(matches!(classify("import Data.List"), Input::Import { .. }));
        for s in [
            "1 + 2",
            "x == 3",
            "let z = 1 in z + 1",
            "map (\\x -> x) [1]",
            "Circle 2",
            "(1 :: Int)",
            "case x of { _ -> 1 }",
            "y >= 2",
            // An annotated expression is not a signature.
            "read \"5\" :: Int",
            "length xs :: Int",
            "fromIntegral n :: Double",
            "(+ 1) <$> Just 2",
        ] {
            assert!(matches!(classify(s), Input::Expression { .. }), "{s}");
        }
    }

    #[test]
    fn signatures_and_infix_definitions_are_named() {
        let names = |s: &str| match classify(s) {
            Input::Definition { names, .. } => names,
            other => panic!("{s:?}: {other:?}"),
        };
        assert_eq!(names("f, g :: Int -> Int"), ["f", "g"]);
        assert_eq!(names("(<+>) :: Int -> Int -> Int"), ["<+>"]);
        assert_eq!(names("x <+> y = x + y"), ["<+>"]);
        assert_eq!(names("a `op` b = a - b"), ["op"]);
        assert_eq!(names("(<+>) a b = a"), ["<+>"]);
        assert_eq!(names("Just a <+> b = a"), ["<+>"]);
        assert_eq!(names("(a, b) = (1, 2)"), ["a", "b"]);
        assert_eq!(names("f 0 = 1\nf n = n"), ["f"]);
        // A block of several declarations defines all their names.
        assert_eq!(
            names(
                "triple :: Int -> Int\ntriple x = x * 3\ndata T = A\nclass C a where\n  m :: a\n"
            ),
            ["triple", "T", "C"]
        );
    }

    #[test]
    fn the_header_hides_what_the_session_defines() {
        let b = Base {
            path: "A.hs".into(),
            module: "A".into(),
            text: String::new(),
        };
        assert_eq!(Haskell.header(None, &[]), "module Main where\n");
        assert_eq!(
            Haskell.header(Some(&b), &["f".into(), "<+>".into()]),
            "module Main where\nimport Prelude hiding (f, (<+>))\nimport A hiding (f, (<+>))\n"
        );
        // The value that has no `Show` is forced.
        assert!(Haskell.wrap(Wrap::Force).1.contains("it `seq` return ()"));
    }

    #[test]
    fn a_main_module_is_loaded_renamed() {
        let p = Path::new("Main.hs");
        let text = "module Main where\n\nmain :: IO ()\nmain = print 1\n";
        assert_eq!(Haskell.base_module(p, text), Ok(BASE_MAIN.to_string()));
        let b = Base {
            path: p.to_path_buf(),
            module: BASE_MAIN.to_string(),
            text: text.to_string(),
        };
        assert_eq!(
            base_text(&b),
            "module ReplBase where\n\nmain :: IO ()\nmain = print 1\n"
        );
        assert_eq!(
            Haskell.base_module(p, "module Shapes where\nx = 1\n"),
            Ok("Shapes".to_string())
        );
        assert!(Haskell.base_module(p, "main = print 1\n").is_err());
    }
}
