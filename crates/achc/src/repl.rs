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
use std::ops::Range;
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

/// Whether `s` has, outside brackets and strings, the operator `op` (a
/// whole run of symbols), or the word `in` when `op` is `in`.
fn has_top(s: &str, op: &str) -> bool {
    let cs: Vec<char> = s.chars().collect();
    let mut depth = 0i64;
    let mut k = 0;
    while k < cs.len() {
        let c = cs[k];
        match c {
            '"' => {
                k += 1;
                while k < cs.len() && cs[k] != '"' {
                    if cs[k] == '\\' {
                        k += 1;
                    }
                    k += 1;
                }
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ if depth == 0 && is_symbol(c) => {
                let run: String = cs[k..].iter().take_while(|&&c| is_symbol(c)).collect();
                if run == op {
                    return true;
                }
                k += run.chars().count();
                continue;
            }
            _ if depth == 0 && c.is_alphabetic() => {
                let w: String = cs[k..]
                    .iter()
                    .take_while(|&&c| c.is_alphanumeric() || c == '_' || c == '\'')
                    .collect();
                if w == op {
                    return true;
                }
                k += w.chars().count();
                continue;
            }
            _ => {}
        }
        k += 1;
    }
    false
}

fn is_var(name: &str) -> bool {
    name.starts_with(|c: char| c.is_lowercase() || c == '_')
}

/// What a Haskell input is: an import, a declaration (by its first word,
/// or a top-level `=` or `::`), `let x = e` (a binding, without `in`), or
/// an expression.
pub fn classify(input: &str) -> Input {
    let t = input.trim();
    let start = offset(input, t);
    let all = start..start + t.len();
    let (first, rest) = word(t);
    let named = |name: &str, text: Range<usize>| Input::Definition {
        name: is_var(name).then(|| name.to_string()),
        text,
    };
    match first {
        "import" => Input::Import { text: all },
        "data" | "newtype" | "type" | "class" => {
            let (w, r) = word(rest);
            let name = if ["family", "instance"].contains(&w) {
                word(r).0
            } else {
                w
            };
            Input::Definition {
                name: (!name.is_empty()).then(|| name.to_string()),
                text: all,
            }
        }
        "instance" | "infix" | "infixl" | "infixr" | "foreign" | "deriving" => Input::Definition {
            name: None,
            text: all,
        },
        "let" if !has_top(rest, "in") => {
            let body = rest.trim_start();
            let s = offset(input, body);
            named(word(body).0, s..start + t.len())
        }
        "let" | "if" | "case" | "do" => Input::Expression { expr: all },
        _ if is_var(first) && (has_top(t, "=") || has_top(t, "::")) => named(first, all),
        _ if t.starts_with('(') && has_top(t, "=") => {
            // `(<+>) a b = …`
            let op = t[1..].split(')').next().unwrap_or("").trim();
            Input::Definition {
                name: (!op.is_empty()).then(|| op.to_string()),
                text: all,
            }
        }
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

    fn header(&self, base: Option<&Base>) -> String {
        match base {
            Some(b) => format!("module Main where\nimport {}\n", b.module),
            None => "module Main where\n".to_string(),
        }
    }

    fn wrap(&self, how: Wrap) -> (String, String) {
        // The expression starts on the line of `main`; the lines after it
        // are indented, so that the layout goes on.
        let unit = "main :: IO ()\nmain = return ()\n";
        match how {
            Wrap::Unit => (unit.to_string(), String::new()),
            Wrap::Probe => (format!("{PROBE} = ("), format!("\n  )\n{unit}")),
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
            Input::Definition { name, text } => (name, s[text].to_string()),
            other => panic!("{s:?}: {other:?}"),
        };
        assert_eq!(
            def("double x = x * 2\n"),
            (Some("double".into()), "double x = x * 2".into())
        );
        assert_eq!(def("f :: Int -> Int; f x = x\n").0, Some("f".into()));
        assert_eq!(
            def("data Shape = Circle Int | Rect Int Int").0,
            Some("Shape".into())
        );
        assert_eq!(def("instance Show T where show _ = \"T\"").0, None);
        assert_eq!(def("let y = 3"), (Some("y".into()), "y = 3".into()));
        assert_eq!(def("f x | x > 0 = 1").0, Some("f".into()));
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
        ] {
            assert!(matches!(classify(s), Input::Expression { .. }), "{s}");
        }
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
