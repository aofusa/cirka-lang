//! cirkalang-syntax: lexer, layout algorithm, AST and parser of CirkaLang
//! (docs/design/cirkalang/spec-v0.0.1.md §2–3).
//!
//! Two surface syntaxes build the same AST (FEAT-0304, 12-cirkalang.md
//! §9.1): the legacy syntax of v0.0.7 ([`parse`]: layout and equations)
//! and the v2 syntax of v0.1.0 ([`parse_v2`]: explicit blocks `{ … }` and
//! `;`, no layout). The later stages do not know which one a module used.

pub mod ast;
pub mod cextern;
pub mod derive;
pub mod effect;
pub mod layout;
pub mod lexer;
pub mod parser;
pub mod parser_v2;
pub mod print;
pub mod testing;

use cirka_diagnostics::{Diagnostic, FileId};

/// The surface syntax of a source file (FEAT-0304).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Syntax {
    /// The syntax of v0.0.7: the layout rule and definitions by equations.
    Legacy,
    /// The AI-First syntax of v0.1.0: explicit blocks `{ … }` separated by
    /// `;`, `fn`, `match`, multiplicities as words (12-cirkalang.md §9.1).
    V2,
}

impl Syntax {
    pub const ALL: [Syntax; 2] = [Syntax::Legacy, Syntax::V2];

    /// The name used by `--syntax=` and `cirka.toml`.
    pub fn name(self) -> &'static str {
        match self {
            Syntax::Legacy => "legacy",
            Syntax::V2 => "v2",
        }
    }

    pub fn from_name(s: &str) -> Option<Syntax> {
        Syntax::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// Lexes, lays out and parses a module. Always returns a (possibly
/// partial) AST together with the syntax errors.
pub fn parse(file: FileId, src: &str) -> (ast::Module, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex(file, src);
    let toks = layout::layout(toks);
    let (m, perrs) = parser::parse_module(toks);
    errs.extend(perrs);
    (m, errs)
}

/// Parses a standalone expression.
pub fn parse_expr(file: FileId, src: &str) -> (Option<ast::Expr>, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex(file, src);
    let toks = layout::layout(toks);
    let (e, perrs) = parser::parse_expr_tokens(toks);
    errs.extend(perrs);
    (e, errs)
}

/// Lexes and parses a module in the v2 syntax, without the layout
/// algorithm. Always returns a (possibly partial) AST together with the
/// syntax errors, in the order of the source; never panics.
pub fn parse_v2(file: FileId, src: &str) -> (ast::Module, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex_v2(file, src);
    let (m, perrs) = parser_v2::parse_module(toks);
    errs.extend(perrs);
    in_source_order(&mut errs);
    (m, errs)
}

/// Parses a standalone expression in the v2 syntax (all of `src`).
pub fn parse_expr_v2(file: FileId, src: &str) -> (Option<ast::Expr>, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex_v2(file, src);
    let (e, perrs) = parser_v2::parse_expr_tokens(toks);
    errs.extend(perrs);
    in_source_order(&mut errs);
    (e, errs)
}

/// Sorts diagnostics by position (stable: those at one position keep their
/// order). The checks that run after a block is parsed report its errors
/// after those found inside it.
fn in_source_order(errs: &mut [Diagnostic]) {
    errs.sort_by_key(|d| d.primary_span().map(|s| s.start));
}

/// Parses a module in the given syntax.
pub fn parse_with(syntax: Syntax, file: FileId, src: &str) -> (ast::Module, Vec<Diagnostic>) {
    match syntax {
        Syntax::Legacy => parse(file, src),
        Syntax::V2 => parse_v2(file, src),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_v2;
