//! What a module says beyond its AST (FEAT-0306, ADR-166): its comments,
//! and the parameters of the function headers of the v2 syntax as they are
//! written (the labels of effect operations, the number of parameters of a
//! function without a body). `cirka fmt` prints a module back from its AST
//! with them. Compilation never asks for them, so they cost it nothing.

use crate::ast::Module;
use crate::lexer::Token;
use crate::{Syntax, add_parse_errors, layout, lexer, parser, parser_v2};
use cirka_diagnostics::{Diagnostic, FileId, Span};
use std::collections::HashMap;

/// A comment: `-- …` to the end of the line, or a block `{- … -}` of the
/// legacy syntax (nested).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// From `--` to the end of the line (without the `\n`), or from `{-`
    /// to `-}`.
    pub span: Span,
    pub kind: CommentKind,
    /// Only white space precedes it on its line.
    pub own_line: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    Line,
    /// `{- … -}`: the legacy syntax only.
    Block,
}

/// The parameters of a function header (`fn f[…](…) -> R`) as written:
/// what the AST does not keep.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FnParams {
    /// The number of parameters between `(` and `)`, without `...`.
    pub count: usize,
    /// For each of them, the label of an argument of an effect operation
    /// (`fn tick(n : Int) -> ();`, whose type is `Int -> ()`): its name
    /// and position. `None` for the other parameters.
    pub labels: Vec<Option<(String, Span)>>,
}

/// The surface of a module: what [`parse_with_surface`] finds besides its
/// AST.
#[derive(Clone, Debug, Default)]
pub struct Surface {
    /// In the order of the source.
    pub comments: Vec<Comment>,
    /// The parameters of each function header of the v2 syntax (also
    /// extern functions, trait methods and effect operations), by the span
    /// of the function's name.
    pub fn_params: HashMap<Span, FnParams>,
    /// The tokens of the module (without layout), in order: where its
    /// literals and brackets are.
    pub tokens: Vec<Token>,
}

/// Parses a module like [`crate::parse_with`] (without the trial in the
/// other syntax) and also returns its [`Surface`].
pub fn parse_with_surface(
    syntax: Syntax,
    file: FileId,
    src: &str,
) -> (Module, Surface, Vec<Diagnostic>) {
    match syntax {
        Syntax::Legacy => {
            let (toks, mut errs) = lexer::lex(file, src);
            let comments = comments(file, src, &toks, true);
            let (m, perrs) = parser::parse_module(layout::layout(toks.clone()));
            errs.extend(perrs);
            let surface = Surface {
                comments,
                fn_params: HashMap::new(),
                tokens: toks,
            };
            (m, surface, errs)
        }
        Syntax::V2 => {
            let (toks, mut errs) = lexer::lex_v2(file, src);
            let comments = comments(file, src, &toks, false);
            let (m, fn_params, perrs) = parser_v2::parse_module_with_surface(src, toks.clone());
            add_parse_errors(&mut errs, perrs);
            let surface = Surface {
                comments,
                fn_params,
                tokens: toks,
            };
            (m, surface, errs)
        }
    }
}

/// The comments of `src`, whose tokens are `toks`: they are in the gaps
/// between the tokens, which hold only white space and comments. Block
/// comments only with `blocks` (the legacy syntax).
pub fn comments(file: FileId, src: &str, toks: &[Token], blocks: bool) -> Vec<Comment> {
    let mut out = Vec::new();
    let mut prev = 0usize;
    for t in toks {
        let start = (t.span.start as usize).min(src.len());
        if start > prev {
            gap_comments(file, src, prev, start, blocks, &mut out);
        }
        prev = prev.max(t.span.end as usize);
    }
    if prev < src.len() {
        gap_comments(file, src, prev, src.len(), blocks, &mut out);
    }
    out
}

fn gap_comments(
    file: FileId,
    src: &str,
    from: usize,
    to: usize,
    blocks: bool,
    out: &mut Vec<Comment>,
) {
    let bytes = src.as_bytes();
    let mut i = from;
    while i < to {
        let c = bytes[i];
        if c == b'-' && bytes.get(i + 1) == Some(&b'-') {
            let end = src[i..to].find('\n').map_or(to, |k| i + k);
            out.push(Comment {
                span: Span::new(file, i as u32, end as u32),
                kind: CommentKind::Line,
                own_line: own_line(src, i),
            });
            i = end;
            continue;
        }
        if blocks && c == b'{' && bytes.get(i + 1) == Some(&b'-') {
            let mut depth = 0usize;
            let mut j = i;
            let mut end = to;
            while j < to {
                if bytes[j] == b'{' && bytes.get(j + 1) == Some(&b'-') {
                    depth += 1;
                    j += 2;
                } else if bytes[j] == b'-' && bytes.get(j + 1) == Some(&b'}') {
                    depth -= 1;
                    j += 2;
                    if depth == 0 {
                        end = j;
                        break;
                    }
                } else {
                    j += 1;
                }
            }
            out.push(Comment {
                span: Span::new(file, i as u32, end as u32),
                kind: CommentKind::Block,
                own_line: own_line(src, i),
            });
            i = end;
            continue;
        }
        // White space (a multi-byte character too).
        i += src[i..].chars().next().map_or(1, char::len_utf8);
    }
}

/// Whether only white space precedes `at` on its line.
fn own_line(src: &str, at: usize) -> bool {
    let line_start = src[..at].rfind('\n').map_or(0, |k| k + 1);
    src[line_start..at].chars().all(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, syntax: Syntax) -> Vec<(String, bool)> {
        let (_, s, errs) = parse_with_surface(syntax, FileId(0), src);
        assert!(errs.is_empty(), "{errs:?}");
        s.comments
            .iter()
            .map(|c| {
                (
                    src[c.span.start as usize..c.span.end as usize].to_string(),
                    c.own_line,
                )
            })
            .collect()
    }

    #[test]
    fn collects_line_comments() {
        let src =
            "-- head\nmodule M; -- after\n\n  -- own\nfn f(x : Int) -> Int { x --> x }\n-- end";
        assert_eq!(
            texts(src, Syntax::V2),
            [
                ("-- head".to_string(), true),
                ("-- after".to_string(), false),
                ("-- own".to_string(), true),
                ("-- end".to_string(), true),
            ]
        );
    }

    #[test]
    fn collects_nested_block_comments_in_the_legacy_syntax() {
        let src = "{- a {- b -} c -}\nmodule M\n\nx : Int -- t\nx = {- in -} 1\n";
        assert_eq!(
            texts(src, Syntax::Legacy),
            [
                ("{- a {- b -} c -}".to_string(), true),
                ("-- t".to_string(), false),
                ("{- in -}".to_string(), false),
            ]
        );
    }

    #[test]
    fn records_the_parameters_of_function_headers() {
        let src = "effect E { fn tick(n : Int, _ : Int, Int, Bool) -> (); }\n\
                   trait C(a : Type) { fn m(a) -> a -> a; }\n\
                   extern \"C\" { fn printf(Int, ...) -> IO Int; }\n";
        let (m, s, errs) = parse_with_surface(Syntax::V2, FileId(0), src);
        assert!(errs.is_empty(), "{errs:?}");
        let at = |name: &str| {
            let k = src.find(&format!("fn {name}")).unwrap() as u32 + 3;
            s.fn_params[&Span::new(FileId(0), k, k + name.len() as u32)].clone()
        };
        let tick = at("tick");
        assert_eq!(tick.count, 4);
        let labels: Vec<Option<&str>> = tick
            .labels
            .iter()
            .map(|l| l.as_ref().map(|(n, _)| n.as_str()))
            .collect();
        assert_eq!(labels, [Some("n"), Some("_"), None, None]);
        assert_eq!(at("m").count, 1);
        assert_eq!(at("printf").count, 1);
        // The AST is that of a parse without the surface.
        assert_eq!(m, crate::parse_v2(FileId(0), src).0);
    }
}
