//! cirkalang-syntax: lexer, layout algorithm, AST and parser of CirkaLang
//! (docs/design/cirkalang/spec-v0.0.1.md §2–3).
//!
//! Two surface syntaxes build the same AST (FEAT-0304, 12-cirkalang.md
//! §9.1): the legacy syntax of v0.0.7 ([`parse`]: layout and equations)
//! and the v2 syntax of v0.1.0 ([`parse_v2`]: explicit blocks `{ … }` and
//! `;`, no layout). The later stages do not know which one a module used,
//! except that name resolution binds the free lower-case names of types
//! implicitly only in the legacy syntax ([`Syntax::binds_free_names`]).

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

    /// The syntax of a program that does not choose one (`--syntax=`, the
    /// `syntax` key of `cirka.toml`): legacy until v0.1.0 makes the v2
    /// syntax the default (Phase 1-2 of 12-cirkalang.md §9.1).
    pub const DEFAULT: Syntax = Syntax::Legacy;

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

    /// Whether name resolution makes the unbound lower-case names of a
    /// type implicit arguments (`f : a -> a` is `f : {0 a : _} -> a -> a`,
    /// spec-v0.0.1.md §4.5): only in the legacy syntax. In the v2 syntax
    /// every type variable is declared (`fn f[implicit a : Type](x : a)
    /// -> a`), and such a name is an error (E1101, FEAT-0305). This is the
    /// only thing that name resolution takes from the syntax of a module;
    /// with it goes the scope of the variables of an `impl` (in the v2
    /// syntax they are seen by the later sorts and hide globals).
    pub fn binds_free_names(self) -> bool {
        self == Syntax::Legacy
    }
}

impl Default for Syntax {
    fn default() -> Syntax {
        Syntax::DEFAULT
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
    add_parse_errors(&mut errs, perrs);
    (m, errs)
}

/// Parses a standalone expression in the v2 syntax (all of `src`).
pub fn parse_expr_v2(file: FileId, src: &str) -> (Option<ast::Expr>, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex_v2(file, src);
    let (e, perrs) = parser_v2::parse_expr_tokens(toks);
    add_parse_errors(&mut errs, perrs);
    (e, errs)
}

/// Adds the errors of the v2 parser to those of its lexer, in the order
/// of the source. A parse error at the span of a lexical error (`ω` read as
/// `many` where no multiplicity goes) is a consequence of it: dropped.
fn add_parse_errors(errs: &mut Vec<Diagnostic>, perrs: Vec<Diagnostic>) {
    let lexical: std::collections::HashSet<cirka_diagnostics::Span> =
        errs.iter().filter_map(Diagnostic::primary_span).collect();
    errs.extend(
        perrs
            .into_iter()
            .filter(|d| d.primary_span().is_none_or(|s| !lexical.contains(&s))),
    );
    in_source_order(errs);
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
