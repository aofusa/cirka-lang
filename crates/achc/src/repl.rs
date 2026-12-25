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

/// The alias that the generated `main` reaches the library's `print`,
/// `return`, `seq`, `fmap` and `const` by: a session definition of the
/// same name cannot capture them. It is `Cirka.Base`, where they are
/// defined: an import of `Prelude` itself (even a qualified one) would
/// turn off the implicit `Prelude`.
const LIB: &str = "ReplPrelude";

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

/// The parts of `s` between the `sep`s outside brackets.
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i64;
    let mut from = 0;
    for (at, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&s[from..at]);
                from = at + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// Whether `w` is a name that starts with a capital letter.
fn is_con(w: &str) -> bool {
    w.starts_with(char::is_uppercase) && w.chars().all(is_ident_char)
}

/// The constructors and the fields that the alternatives `alts` (the text
/// after the `=` of a `data` or `newtype`) define. Constructor operators
/// (`a :+: b`) cannot be named in a `hiding` list and are left out.
fn constructor_names(alts: &str) -> Vec<String> {
    let alts = match top_pos(alts, "deriving") {
        Some(p) => &alts[..p],
        None => alts,
    };
    let mut out = Vec::new();
    for alt in split_top(alts, '|') {
        let alt = match top_pos(alt, "=>") {
            Some(p) => &alt[p + 2..],
            None => alt,
        };
        let mut ts = tokens(alt);
        // `forall a b. C a b`: the quantifier is no part of it.
        if ts.first().is_some_and(|t| t == "forall")
            && let Some(dot) = ts.iter().position(|t| t.ends_with('.'))
        {
            ts.drain(..=dot);
        }
        // `P{x :: Int}`: a record written without a blank is two words.
        let ts: Vec<String> = ts
            .into_iter()
            .flat_map(|t| match t.find('{') {
                Some(at) if at > 0 => vec![t[..at].to_string(), t[at..].to_string()],
                _ => vec![t],
            })
            .collect();
        if ts.iter().any(|t| t.starts_with(':') || t.starts_with('`')) {
            continue;
        }
        let Some(first) = ts.first().map(|t| t.trim_start_matches('!')) else {
            continue;
        };
        if is_con(first) {
            out.push(first.to_string());
        }
        for t in &ts {
            let Some(fields) = t
                .strip_prefix('{')
                .and_then(|f| f.strip_suffix('}'))
                .filter(|_| ts.len() > 1)
            else {
                continue;
            };
            out.extend(field_names(fields));
        }
    }
    out
}

/// The names of the record fields `fields` (the text in the braces).
fn field_names(fields: &str) -> Vec<String> {
    let mut out = Vec::new();
    for f in split_top(fields, ',') {
        let name = f.split("::").next().unwrap_or("").trim();
        if is_var(name) && name.chars().all(is_ident_char) {
            out.push(name.to_string());
        }
    }
    out
}

/// Where the `--` line comment of `line` starts: a run of two or more
/// dashes, outside a string, that is no part of an operator (as in
/// Haskell, `-->` and `|--` are operators).
fn comment_start(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    let mut in_string = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_string {
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
        } else if c == b'"' {
            in_string = true;
        } else if c == b'-' && b.get(i + 1) == Some(&b'-') {
            let mut j = i;
            while b.get(j) == Some(&b'-') {
                j += 1;
            }
            let before = line[..i].chars().next_back();
            let after = line[j..].chars().next();
            if !before.is_some_and(is_symbol) && !after.is_some_and(is_symbol) {
                return Some(i);
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

/// `s` without its `--` line comments.
fn strip_line_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for l in s.split_inclusive('\n') {
        match comment_start(l) {
            Some(at) => {
                out.push_str(&l[..at]);
                if l.ends_with('\n') {
                    out.push('\n');
                }
            }
            None => out.push_str(l),
        }
    }
    out
}

/// The lines of the `where` block `body` that start at its own indent
/// (the first line is the rest of the `where` line).
fn block_lines(body: &str) -> Vec<&str> {
    let mut lines = body.split('\n');
    let first = lines.next().unwrap_or("");
    let rest: Vec<&str> = lines.filter(|l| !l.trim().is_empty()).collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let m = rest.iter().map(|l| indent(l)).min().unwrap_or(0);
    let mut out: Vec<&str> = rest.into_iter().filter(|l| indent(l) == m).collect();
    if !first.trim().is_empty() {
        out.insert(0, first);
    }
    out
}

/// The names that a `data`, `newtype` or `class` declaration (without its
/// first word) defines: the type or class, then its constructors, fields
/// and methods.
fn type_names(rest: &str) -> Vec<String> {
    let eq = top_pos(rest, "=");
    let wh = top_pos(rest, "where");
    let head_end = [eq, wh].into_iter().flatten().min().unwrap_or(rest.len());
    let head = &rest[..head_end];
    let head = match top_pos(head, "=>") {
        Some(p) => &head[p + 2..],
        None => head,
    };
    let (w, r) = word(head);
    let name = if ["family", "instance"].contains(&w) {
        word(r).0
    } else {
        w
    };
    let mut out = Vec::new();
    if !name.is_empty() {
        out.push(name.to_string());
    }
    if let Some(p) = eq.filter(|&p| wh.is_none_or(|w| p < w)) {
        out.extend(constructor_names(&rest[p + 1..]));
    } else if let Some(p) = wh {
        // A class has methods, a GADT-style `data` has constructors.
        let body = rest[p + "where".len()..].trim();
        let lines = match body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
            // Explicit braces: the declarations are split by `;`.
            Some(inner) => split_top(inner, ';'),
            None => block_lines(body),
        };
        for l in lines {
            if let Some(names) = sig_names(l) {
                out.extend(names);
            } else if let Some(at) = top_pos(l, "::") {
                out.extend(
                    split_top(&l[..at], ',')
                        .into_iter()
                        .map(str::trim)
                        .filter(|n| is_con(n))
                        .map(String::from),
                );
                // `C :: { f :: Int } -> T`: the fields of a record GADT
                // constructor.
                let after = tokens(&l[at + 2..]);
                if let Some(fields) = after
                    .first()
                    .and_then(|g| g.strip_prefix('{'))
                    .and_then(|g| g.strip_suffix('}'))
                {
                    out.extend(field_names(fields));
                }
            }
        }
    }
    out
}

/// The names that the declaration `chunk` defines.
fn chunk_names(chunk: &str) -> Vec<String> {
    let (first, rest) = word(chunk);
    match first {
        // A comment could look like more alternatives or declarations.
        "data" | "newtype" | "class" => type_names(&strip_line_comments(rest)),
        "type" => {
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

    fn key(&self, sm: &SourceMap, file: FileId) -> Option<PathBuf> {
        achc_rename::Loader::key(&self.fs, sm, file)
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
        h.push_str(&format!("import qualified Cirka.Base as {LIB}\n"));
        if let Some(b) = base {
            h.push_str(&format!("import {}{hiding}\n", b.module));
        }
        h
    }

    fn wrap(&self, how: Wrap) -> (String, String) {
        // The expression starts on the line of `main`; the lines after it
        // are indented, so that the layout goes on.
        let unit = format!("main :: IO ()\nmain = {LIB}.return ()\n");
        match how {
            Wrap::Unit => (unit, String::new()),
            Wrap::Probe => (format!("{PROBE} = ("), format!("\n  )\n{unit}")),
            // Forced to its head normal form: `it` is used by `main`.
            Wrap::Force => (
                format!("{PROBE} = ("),
                format!("\n  )\nmain :: IO ()\nmain = {LIB}.seq {PROBE} ({LIB}.return ())\n"),
            ),
            Wrap::Show => (
                format!("main :: IO ()\nmain = {LIB}.print ("),
                "\n  )\n".to_string(),
            ),
            Wrap::Run => (
                format!("main :: IO ()\nmain = {LIB}.fmap ({LIB}.const ()) ("),
                "\n  )\n".to_string(),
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
            fs: achc_rename::FsLoader::new(vec![dir, crate::lib_dir()]),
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
        assert_eq!(
            names("data Shape = Circle Int | Rect Int Int"),
            ["Shape", "Circle", "Rect"]
        );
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
            ["triple", "T", "A", "C", "m"]
        );
    }

    #[test]
    fn constructors_fields_and_methods_are_named() {
        let names = |s: &str| match classify(s) {
            Input::Definition { names, .. } => names,
            other => panic!("{s:?}: {other:?}"),
        };
        assert_eq!(
            names("data P = P { px, py :: Int, pn :: (Int, Int) } | Q !Int deriving Show"),
            ["P", "px", "py", "pn", "Q"]
        );
        assert_eq!(names("newtype N = MkN { unN :: Int }"), ["N", "MkN", "unN"]);
        assert_eq!(names("data E = forall a. Show a => MkE a"), ["E", "MkE"]);
        assert_eq!(names("data V = Int :+: Int | W"), ["V", "W"]);
        assert_eq!(
            names("data G a where\n  GI :: Int -> G Int\n  GA, GB :: G Bool"),
            ["G", "GI", "GA", "GB"]
        );
        assert_eq!(
            names("class Eq a => C a where\n  m, (<?>) :: a -> a\n  m x = x\n  d :: a"),
            ["C", "m", "<?>", "d"]
        );
        assert_eq!(names("class D a where { dm :: a }"), ["D", "dm"]);
        assert_eq!(names("data Empty"), ["Empty"]);
        // A record without a blank before its brace.
        assert_eq!(names("data R = R{rx::Int, ry :: Int}"), ["R", "rx", "ry"]);
        // A comment is no part of the declaration; `-->` is an operator.
        assert_eq!(
            names("data T = A | B -- | C, or Int :+: D"),
            ["T", "A", "B"]
        );
        assert_eq!(names("data W = Int :--> Int | X"), ["W", "X"]);
        assert_eq!(
            names("class K a where\n  -- , Kx :: a\n  km :: a"),
            ["K", "km"]
        );
        // The fields of a record GADT constructor.
        assert_eq!(
            names("data Q where\n  MkQ :: { qf, qg :: Int } -> Q"),
            ["Q", "MkQ", "qf", "qg"]
        );
    }

    #[test]
    fn line_comments_are_told_from_operators() {
        assert_eq!(comment_start("a -- b"), Some(2));
        assert_eq!(comment_start("a --- b"), Some(2));
        assert_eq!(comment_start("--"), Some(0));
        assert_eq!(comment_start("a --> b"), None);
        assert_eq!(comment_start("a |-- b"), None);
        assert_eq!(comment_start("f \"--\" x"), None);
        assert_eq!(comment_start("f \"a\\\"--\" -- c"), Some(10));
        assert_eq!(strip_line_comments("A -- x\n| B"), "A \n| B");
    }

    #[test]
    fn the_header_hides_what_the_session_defines() {
        let b = Base {
            path: "A.hs".into(),
            module: "A".into(),
            text: String::new(),
        };
        assert_eq!(
            Haskell.header(None, &[]),
            "module Main where\nimport qualified Cirka.Base as ReplPrelude\n"
        );
        assert_eq!(
            Haskell.header(Some(&b), &["f".into(), "<+>".into()]),
            "module Main where\nimport Prelude hiding (f, (<+>))\n\
             import qualified Cirka.Base as ReplPrelude\nimport A hiding (f, (<+>))\n"
        );
        // The value that has no `Show` is forced.
        assert!(
            Haskell
                .wrap(Wrap::Force)
                .1
                .contains("ReplPrelude.seq it (ReplPrelude.return ())")
        );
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

    #[test]
    fn the_loader_tells_a_file_reached_twice() {
        // BUG-0179: with the search roots `Sub` and its parent, `A.hs` is
        // both `A` and `Sub.A`; the session's loader forwards the identity
        // of the files, so that the renamer rejects it.
        let dir = std::env::temp_dir().join(format!("achc-repl-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Sub")).unwrap();
        std::fs::write(dir.join("Sub/A.hs"), "module A where\na = 1\n").unwrap();
        let text = "module Main where\nimport A\nimport Sub.A\nmain = a\n";
        let mut sm = SourceMap::new();
        let id = sm.add("<repl>", text);
        let mut loader = ReplLoader {
            base: None,
            fs: achc_rename::FsLoader::new(vec![dir.join("Sub"), dir.clone()]),
        };
        let opts = achc_rename::Options {
            implicit_prelude: false,
        };
        let e = achc_rename::rename_program(&mut sm, id, text, false, &mut loader, &opts)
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
