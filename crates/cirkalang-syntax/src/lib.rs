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
pub mod surface;
pub mod testing;

pub use lexer::comment_to_lines;
pub use surface::{Comment, CommentKind, FnParams, Surface, parse_with_surface};

use cirka_diagnostics::{Diagnostic, FileId, Span};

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
    /// `syntax` key of `cirka.toml`): the v2 syntax since v0.1.0 (Phase 1-4
    /// of 12-cirkalang.md §9.1, FEAT-0307). A program in the legacy syntax
    /// chooses it with `--syntax=legacy` or `syntax = "legacy"`.
    pub const DEFAULT: Syntax = Syntax::V2;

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

/// Who chooses the syntax that a module is read in (FEAT-0306): what E1011
/// tells to change when the module is written in the other syntax.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Chooser {
    /// The program being compiled: `--syntax=`, else the `syntax` key of
    /// its `cirka.toml`.
    Program,
    /// The package of this name that the program depends on: the `syntax`
    /// key of its `cirka.toml` (`--syntax=` does not reach it).
    Package(String),
    /// The compiler, for the libraries: they are read in the syntax they
    /// are written in, which nothing changes.
    Compiler,
}

impl Chooser {
    /// How to read the module in `syntax`, when its user can choose.
    fn how_to_choose(&self, syntax: Syntax) -> Option<String> {
        let s = syntax.name();
        match self {
            Chooser::Program => Some(format!(
                "compile it with `--syntax={s}`, or set `syntax = \"{s}\"` under `[package]` in its `cirka.toml`"
            )),
            Chooser::Package(p) => Some(format!(
                "set `syntax = \"{s}\"` under `[package]` in the `cirka.toml` of package `{p}`"
            )),
            Chooser::Compiler => None,
        }
    }
}

/// E1010 where a pass over the program (the legacy parser, elaboration,
/// lowering to Core) used up the stack budget of the compiler
/// (`cirka_diagnostics::stack`, BUG-0069): the program nests deeper than
/// the compiler's stack allows. The v2 parser stops sooner, at a fixed
/// depth (`parser_v2`); a long chain of operators, which does not nest in
/// the source, nests in the elaborated program, and so does a long list
/// literal.
pub fn nested_too_deeply(span: Span) -> Diagnostic {
    Diagnostic::error("the program is nested too deeply")
        .with_code("E1010")
        .with_label(span, "nested too deeply here")
        .with_note(
            "expressions, patterns and types can nest only as deeply as the compiler's stack \
             allows; a long chain of operators and a long list literal nest too",
        )
        .with_help("name the inner parts with `let` or with functions")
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
    let (m, perrs) = parser_v2::parse_module(src, toks);
    add_parse_errors(&mut errs, perrs);
    // A module with errors also ends block comments where only the text
    // shows their end (inside a string or a line comment in them).
    if !errs.is_empty()
        && let Some((toks, mut errs)) = lexer::lex_v2_ending_in_text(file, src)
    {
        let (m, perrs) = parser_v2::parse_module(src, toks);
        add_parse_errors(&mut errs, perrs);
        return (m, errs);
    }
    (m, errs)
}

/// Parses a standalone expression in the v2 syntax (all of `src`).
pub fn parse_expr_v2(file: FileId, src: &str) -> (Option<ast::Expr>, Vec<Diagnostic>) {
    let (toks, mut errs) = lexer::lex_v2(file, src);
    let (e, perrs) = parser_v2::parse_expr_tokens(src, toks);
    add_parse_errors(&mut errs, perrs);
    (e, errs)
}

/// Adds the errors of the v2 parser to those of its lexer, in the order
/// of the source. A parse error at the span of a lexical error (`ω` read as
/// `many` where no multiplicity goes) is a consequence of it: dropped. The
/// parser did not take the token that the lexical error made there, so
/// the edit of that error (`ω` → `many`) would not fix it: dropped too.
pub(crate) fn add_parse_errors(errs: &mut Vec<Diagnostic>, perrs: Vec<Diagnostic>) {
    use std::collections::HashSet;
    let lexical: HashSet<cirka_diagnostics::Span> =
        errs.iter().filter_map(Diagnostic::primary_span).collect();
    let mut not_taken = HashSet::new();
    for d in perrs {
        match d.primary_span() {
            Some(s) if lexical.contains(&s) => {
                not_taken.insert(s);
            }
            _ => errs.push(d),
        }
    }
    for d in errs.iter_mut() {
        if d.primary_span().is_some_and(|s| not_taken.contains(&s)) {
            d.suggestions.clear();
        }
    }
    in_source_order(errs);
}

/// Sorts diagnostics by position (stable: those at one position keep their
/// order). The checks that run after a block is parsed report its errors
/// after those found inside it.
fn in_source_order(errs: &mut [Diagnostic]) {
    errs.sort_by_key(|d| d.primary_span().map(|s| s.start));
}

/// Parses a module of the program in the given syntax ([`parse_chosen`]
/// with [`Chooser::Program`]).
pub fn parse_with(syntax: Syntax, file: FileId, src: &str) -> (ast::Module, Vec<Diagnostic>) {
    parse_chosen(syntax, &Chooser::Program, file, src)
}

/// Parses a module in `syntax`, which `chooser` chose. A module that does
/// not parse is checked against the other syntax (FEAT-0306, ADR-163):
/// when it parses there, its errors become the one E1011 of
/// [`wrong_syntax`]; otherwise the first error notes the lines that look
/// like the other syntax ([`note_other_syntax`]). A module without errors
/// costs nothing more.
pub fn parse_chosen(
    syntax: Syntax,
    chooser: &Chooser,
    file: FileId,
    src: &str,
) -> (ast::Module, Vec<Diagnostic>) {
    let (m, mut errs) = match syntax {
        Syntax::Legacy => parse(file, src),
        Syntax::V2 => parse_v2(file, src),
    };
    if !errs.is_empty() {
        match wrong_syntax(syntax, chooser, file, src, &errs) {
            Some(d) => errs = vec![d],
            None => note_other_syntax(syntax, chooser, file, src, &mut errs),
        }
    }
    (m, errs)
}

/// Whether `name` is a keyword of the v2 syntax (FEAT-0306): it cannot be
/// a name there. The words come from the one table of the keywords
/// ([`lexer::Kw::ALL`]).
pub fn is_v2_keyword(name: &str) -> bool {
    lexer::Kw::ALL.iter().any(|k| k.name() == name)
}

impl Syntax {
    /// The other of the two syntaxes.
    pub fn other(self) -> Syntax {
        match self {
            Syntax::Legacy => Syntax::V2,
            Syntax::V2 => Syntax::Legacy,
        }
    }
}

/// The work that the trial of a module in the legacy syntax may do per
/// token ([`parser::Budget`]): the legacy modules of the tests, and those
/// of the libraries when they were in the legacy syntax, take at most 1.5.
const TRIAL_STEPS_PER_TOKEN: u64 = 16;

/// Whether `src` parses without errors in `syntax`. The legacy parser has
/// no limits of its own (BUG-0069, BUG-0089), so it tries a module within
/// the depth of nesting that the v2 syntax allows
/// ([`parser_v2::MAX_DEPTH`]) and work in proportion to its length: a
/// module that needs more is taken not to parse (FEAT-0306), and keeps
/// the errors of the syntax it is read in.
fn parses_in(syntax: Syntax, file: FileId, src: &str) -> bool {
    match syntax {
        Syntax::V2 => parse_v2(file, src).1.is_empty(),
        Syntax::Legacy => {
            let (toks, errs) = lexer::lex(file, src);
            if !errs.is_empty() {
                return false;
            }
            let toks = layout::layout(toks);
            let budget = parser::Budget {
                depth: parser_v2::MAX_DEPTH,
                steps: TRIAL_STEPS_PER_TOKEN * (toks.len() as u64 + 64),
            };
            parser::parse_module_within(toks, budget).is_some_and(|(_, errs)| errs.is_empty())
        }
    }
}

/// E1011 (FEAT-0306, ADR-163): the module `src`, read in `read_as` with
/// the errors `errs`, is in the other syntax: it parses there without
/// errors. The label is at the first error, and the help tells what
/// `chooser` changes. `None` when it does not parse in the other syntax
/// either. `cirka fmt` reports the same diagnostic.
pub fn wrong_syntax(
    read_as: Syntax,
    chooser: &Chooser,
    file: FileId,
    src: &str,
    errs: &[Diagnostic],
) -> Option<Diagnostic> {
    let other = read_as.other();
    if errs.is_empty() || !parses_in(other, file, src) {
        return None;
    }
    let first = errs
        .iter()
        .filter(|d| d.primary_span().is_some())
        .min_by_key(|d| d.primary_span().map(|s| s.start))
        .unwrap_or(&errs[0]);
    let mut d = Diagnostic::error(format!(
        "this file is in the {} syntax, but it is read in the {} syntax",
        other.name(),
        read_as.name()
    ))
    .with_code("E1011");
    if let Some(sp) = first.primary_span() {
        d = d.with_label(sp, format!("the {} syntax stops here", read_as.name()));
    }
    let n = errs.len();
    d = d.with_note(format!(
        "the file parses in the {} syntax; the {} syntax finds {n} problem{} in it, the first: {}",
        other.name(),
        read_as.name(),
        if n == 1 { "" } else { "s" },
        first.message
    ));
    if let Some(how) = chooser.how_to_choose(other) {
        d = d.with_help(how);
        // A legacy file meant for the v2 syntax can be converted
        // (FEAT-0306).
        if read_as == Syntax::V2 {
            d = d.with_help("or convert it to the v2 syntax with `cirka fmt --to-v2`");
        }
    }
    Some(d)
}

/// The first line of `src` that only the other syntax than `read_as`
/// writes, with its number: in the v2 syntax a `fn` (after modifiers),
/// `module M;` or `match … {`; in the legacy syntax `module M` without
/// `;`, or an equation or a signature at the start of a line (`f x = …`,
/// `f : T`).
fn other_syntax_line(read_as: Syntax, file: FileId, src: &str) -> Option<(u32, String)> {
    use lexer::{Kw, Tok};
    let (toks, _) = lexer::lex_v2(file, src);
    let line_of = |i: usize| -> Option<(u32, String)> {
        let line = toks[i].line;
        let text = src.lines().nth(line as usize - 1)?.trim();
        let text = if text.chars().count() <= 60 {
            text.to_string()
        } else {
            let head: String = text.chars().take(59).collect();
            format!("{head}…")
        };
        Some((line, text))
    };
    for (i, t) in toks.iter().enumerate() {
        let starts_line = i == 0 || toks[i - 1].line < t.line;
        let next = |k: usize| toks.get(i + k).map(|t| &t.tok);
        let looks_other = match read_as {
            // A v2 file read in the legacy syntax.
            Syntax::Legacy => match &t.tok {
                Tok::Kw(Kw::Fn) if starts_line => true,
                Tok::Kw(Kw::Private | Kw::Total | Kw::Partial | Kw::Covering | Kw::Trusted)
                    if starts_line =>
                {
                    let mut k = 1;
                    while matches!(
                        next(k),
                        Some(Tok::Kw(
                            Kw::Private | Kw::Total | Kw::Partial | Kw::Covering | Kw::Trusted
                        ))
                    ) {
                        k += 1;
                    }
                    matches!(next(k), Some(Tok::Kw(Kw::Fn)))
                }
                Tok::Kw(Kw::Module) if starts_line => {
                    matches!(next(1), Some(Tok::UIdent(..))) && matches!(next(2), Some(Tok::Semi))
                }
                Tok::Kw(Kw::Match) => toks[i + 1..]
                    .iter()
                    .take_while(|u| u.line == t.line)
                    .any(|u| u.tok == Tok::LBrace),
                _ => false,
            },
            // A legacy file read in the v2 syntax.
            Syntax::V2 => match &t.tok {
                Tok::Kw(Kw::Module) if starts_line => {
                    matches!(next(1), Some(Tok::UIdent(..)))
                        && toks
                            .get(i + 2)
                            .is_none_or(|u| u.tok == Tok::Eof || u.line > t.line)
                }
                Tok::LIdent(..) if starts_line && t.col == 1 => toks[i + 1..]
                    .iter()
                    .take_while(|u| u.line == t.line)
                    .find(|u| !matches!(u.tok, Tok::LIdent(..) | Tok::Underscore))
                    .is_some_and(|u| matches!(u.tok, Tok::Equals | Tok::Colon)),
                _ => false,
            },
        };
        if looks_other {
            return line_of(i);
        }
    }
    None
}

/// Adds to the first of `errs` (a module read in `read_as` that does not
/// parse in either syntax) a note on the first line that looks like the
/// other syntax, and what `chooser` changes to choose it (FEAT-0306).
pub fn note_other_syntax(
    read_as: Syntax,
    chooser: &Chooser,
    file: FileId,
    src: &str,
    errs: &mut [Diagnostic],
) {
    let Some((line, text)) = other_syntax_line(read_as, file, src) else {
        return;
    };
    let Some(first) = errs
        .iter_mut()
        .min_by_key(|d| d.primary_span().map(|s| s.start))
    else {
        return;
    };
    let other = read_as.other();
    first.notes.push(format!(
        "this file looks like the {} syntax (`{text}` on line {line}), but it is read in the {} syntax",
        other.name(),
        read_as.name()
    ));
    if let Some(how) = chooser.how_to_choose(other) {
        first.help.push(format!("if it is, {how}"));
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_v2;
