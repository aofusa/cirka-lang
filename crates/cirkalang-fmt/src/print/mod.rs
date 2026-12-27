//! The printer of the v2 syntax: a module (its AST and its surface) back
//! to canonical text (ADR-165, 12-cirkalang.md §9.1 設計判断 30).
//!
//! The AST does not keep the parentheses, the line breaks or the comments
//! of the source. Parentheses are made where the grammar needs them (and
//! around closed forms that are not the last operand, for readability).
//! A brace list is printed on one line when its first item is on the line
//! of its opening brace in the source and it fits, else one item per line.
//! Comments are flushed in the order of the source before the first node
//! that starts after them; a comment at the end of a line stays at the end
//! of the line of the code printed before it. The comments at the end of
//! the line of an item of a list (a parameter, a name of an import, an
//! element) or of the last item of a block are printed with that item,
//! before the `,`, `)`, `]` or `}` that follows it, and those after a
//! branch of `if` before its `else` ([`Printer::trailing`]).

mod decl;
mod expr;
pub(crate) mod fixity;

use crate::doc::{Doc, Seq, broken, concat, group, nest, nil, text};
use cirka_diagnostics::{FileId, Span};
use cirkalang_syntax::ast::*;
use cirkalang_syntax::lexer::{Tok, Token};
use cirkalang_syntax::{CommentKind, FnParams, Surface};
use std::collections::{HashMap, HashSet};

/// A comment to print: its lines (each `-- …`).
#[derive(Clone, Debug)]
pub(crate) struct Note {
    pub start: u32,
    pub lines: Vec<String>,
    pub own_line: bool,
    /// An empty line precedes it in the source.
    pub blank_before: bool,
}

/// The comments of `surface` as they are printed: a line comment as it is
/// (with its tabs expanded, which only the legacy syntax has), a block
/// comment of the legacy syntax as line comments
/// ([`cirkalang_syntax::comment_to_lines`]).
pub(crate) fn notes(src: &str, surface: &Surface) -> Vec<Note> {
    surface
        .comments
        .iter()
        .map(|c| {
            let (s, e) = (c.span.start as usize, c.span.end as usize);
            let body = &src[s..e];
            let lines = match c.kind {
                CommentKind::Line => vec![expand_tabs(body.trim_end(), column(src, s))],
                CommentKind::Block => {
                    let inner = body
                        .strip_prefix("{-")
                        .and_then(|b| b.strip_suffix("-}"))
                        .unwrap_or(body);
                    cirkalang_syntax::comment_to_lines(inner)
                        .lines()
                        .map(str::to_string)
                        .collect()
                }
            };
            Note {
                start: c.span.start,
                lines,
                own_line: c.own_line,
                blank_before: blank_before(src, s),
            }
        })
        .collect()
}

/// The column of `at` with tabs to the next multiple of 8.
fn column(src: &str, at: usize) -> usize {
    let line_start = src[..at].rfind('\n').map_or(0, |k| k + 1);
    let mut col = 0;
    for c in src[line_start..at].chars() {
        col = if c == '\t' {
            col + 8 - col % 8
        } else {
            col + 1
        };
    }
    col
}

/// `s`, which starts at column `col`, with its tabs expanded to the next
/// multiple of 8.
pub(crate) fn expand_tabs(s: &str, col: usize) -> String {
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut c0 = col;
    for c in s.chars() {
        if c == '\t' {
            let n = 8 - c0 % 8;
            out.extend(std::iter::repeat_n(' ', n));
            c0 += n;
        } else {
            out.push(c);
            c0 += 1;
        }
    }
    out
}

/// Whether an empty line precedes `at` (only white space between it and
/// the text before it, with two line breaks or more).
pub(crate) fn blank_before(src: &str, at: usize) -> bool {
    let before = &src[..at];
    let ws = before.len() - before.trim_end().len();
    before[before.len() - ws..].matches('\n').count() >= 2
}

/// The level of an expression or of a position: what may appear there
/// without parentheses (12-cirkalang.md §9.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Lvl {
    /// Any expression: lambdas, function types, `===`.
    E,
    /// An operator sequence.
    O,
    /// An operand: the closed forms (blocks, `if`, `match`, `do`, …) and
    /// applications.
    P,
    /// An application.
    A,
    /// An atom.
    T,
}

/// How the items of a brace list end.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Semis {
    /// `;` after each item, the last one too (`match` arms).
    All,
    /// `;` between the items (statements, the items of a block).
    Between,
    /// The items print their own ends (declarations).
    Own,
}

pub(crate) struct Printer<'a> {
    pub src: &'a str,
    pub file: FileId,
    toks: &'a [Token],
    notes: Vec<Note>,
    next: usize,
    pub fn_params: &'a HashMap<Span, FnParams>,
    /// Write a tab in a literal as `\t` (`--to-v2`: the v2 syntax has no
    /// tabs).
    pub escape_tabs: bool,
    /// Brace lists that are printed one item per line (made by
    /// `--to-v2`).
    pub multiline: &'a HashSet<Span>,
    /// The first thing that cannot be printed in the v2 syntax.
    pub error: Option<(Span, String)>,
}

impl<'a> Printer<'a> {
    pub fn new(
        src: &'a str,
        file: FileId,
        surface: &'a Surface,
        notes: Vec<Note>,
        multiline: &'a HashSet<Span>,
    ) -> Printer<'a> {
        Printer {
            src,
            file,
            toks: &surface.tokens,
            notes,
            next: 0,
            fn_params: &surface.fn_params,
            escape_tabs: false,
            multiline,
            error: None,
        }
    }

    /// Records that `sp` cannot be printed (the first such place).
    pub fn fail(&mut self, sp: Span, what: impl Into<String>) {
        if self.error.is_none() {
            self.error = Some((sp, what.into()));
        }
    }

    // ---- comments ----

    /// The comments that start before `at` and are not printed yet.
    pub fn flush(&mut self, at: u32) -> Doc {
        let mut s = Seq::new();
        while self.next < self.notes.len() && self.notes[self.next].start < at {
            let n = self.notes[self.next].clone();
            self.next += 1;
            let mut lines = n.lines.iter();
            if !n.own_line
                && let Some(first) = lines.next()
            {
                s.push(Doc::Suffix(first.clone()));
            } else {
                s.push(if n.blank_before {
                    Doc::Blank
                } else {
                    Doc::Hard
                });
            }
            for l in lines {
                s.push(Doc::Hard);
                s.push(Doc::Comment(l.clone()));
            }
            s.push(Doc::Hard);
        }
        s.doc()
    }

    /// The comments at the end of the line of the code that ends at
    /// `end`, before what follows it there (`)`, `]`, `->`, `else`, …):
    /// those not printed yet that start before the first token after
    /// `end` that is not `,` or `;`, up to the first one on a line of its
    /// own (which goes before the code after it). Each is a
    /// [`Doc::Suffix`], so it stays at the end of the line that `end` is
    /// printed on. When that token is `)` or `]` (`end` is the end of the
    /// last item of a list), the comments on lines of their own before it
    /// follow, in the list.
    pub fn trailing(&mut self, end: Span) -> Doc {
        if !self.real(end) {
            return nil();
        }
        let mut i = self.tok_at(end.end);
        while self
            .toks
            .get(i)
            .is_some_and(|t| matches!(t.tok, Tok::Comma | Tok::Semi))
        {
            i += 1;
        }
        let limit = self.toks.get(i).map_or(u32::MAX, |t| t.span.start);
        let closer = self
            .toks
            .get(i)
            .is_some_and(|t| matches!(t.tok, Tok::RParen | Tok::RBracket));
        let mut s = Seq::new();
        while let Some(n) = self
            .notes
            .get(self.next)
            .filter(|n| n.start < limit && !n.own_line)
        {
            let n = n.clone();
            self.next += 1;
            let mut lines = n.lines.iter();
            if let Some(first) = lines.next() {
                s.push(Doc::Suffix(first.clone()));
            }
            // (The lines of a block comment of the legacy syntax.)
            let mut more = false;
            for l in lines {
                s.push(Doc::Hard);
                s.push(Doc::Comment(l.clone()));
                more = true;
            }
            if more {
                s.push(Doc::Hard);
            }
        }
        if closer {
            s.push(self.flush(limit));
        }
        s.doc()
    }

    /// The comments before the node at `sp` (none for a node made by
    /// `--to-v2`).
    pub fn lead(&mut self, sp: Span) -> Doc {
        if sp.is_dummy() || sp.file != self.file {
            return Doc::Concat(Vec::new(), false);
        }
        self.flush(sp.start)
    }

    /// The comments left at the end of the module.
    pub fn rest(&mut self) -> Doc {
        self.flush(u32::MAX)
    }

    // ---- the source ----

    fn tok_at(&self, pos: u32) -> usize {
        self.toks.partition_point(|t| t.span.start < pos)
    }

    /// The tokens that start at `pos` or after it.
    pub fn tokens_from(&self, pos: u32) -> &'a [Token] {
        let toks: &'a [Token] = self.toks;
        &toks[self.tok_at(pos)..]
    }

    /// Whether `sp` is in the source being printed.
    pub fn real(&self, sp: Span) -> bool {
        !sp.is_dummy() && sp.file == self.file
    }

    /// The start of the item whose first part (after the words `kws`)
    /// starts at `sp`: `private C …`, `let lin x = …`, `fn f(…)`.
    pub fn back_over(&self, sp: Span, kws: &[Tok]) -> Span {
        if !self.real(sp) {
            return sp;
        }
        let mut i = self.tok_at(sp.start);
        while i > 0 && kws.contains(&self.toks[i - 1].tok) {
            i -= 1;
        }
        match self.toks.get(i) {
            Some(t) if t.span.start <= sp.start => Span::new(sp.file, t.span.start, sp.end),
            _ => sp,
        }
    }

    /// Whether the token at `at` is on the line of the token before it (an
    /// item on the line of the opening brace of its list).
    pub fn same_line_as_prev(&self, at: Span) -> bool {
        if !self.real(at) {
            return false;
        }
        let i = self.tok_at(at.start);
        match (
            i.checked_sub(1).and_then(|k| self.toks.get(k)),
            self.toks.get(i),
        ) {
            (Some(p), Some(t)) if t.span.start == at.start => p.line == t.line,
            _ => false,
        }
    }

    /// The position of the `}` that closes the block whose last item ends
    /// at `end` (the end of `end` when there is none: the legacy syntax).
    pub fn close_after(&self, end: Span) -> u32 {
        if !self.real(end) {
            return 0;
        }
        let mut i = self.tok_at(end.end);
        while self.toks.get(i).is_some_and(|t| t.tok == Tok::Semi) {
            i += 1;
        }
        match self.toks.get(i) {
            Some(t) if t.tok == Tok::RBrace => t.span.start,
            _ => end.end,
        }
    }

    /// Whether an empty line precedes the item at `sp` in the source.
    pub fn blank(&self, sp: Span) -> bool {
        self.real(sp) && blank_before(self.src, sp.start as usize)
    }

    /// The text of the literal of the node at `sp` (as written: its base,
    /// `_` and escapes), with its sign for a negative pattern.
    pub fn literal(&mut self, sp: Span, neg: bool) -> String {
        if !self.real(sp) {
            self.fail(sp, "a literal without a position");
            return "0".into();
        }
        let mut i = self.tok_at(sp.start);
        let mut minus = neg;
        while let Some(t) = self.toks.get(i).filter(|t| t.span.start < sp.end) {
            match &t.tok {
                Tok::Int(_) | Tok::Float(_) | Tok::Char(_) | Tok::Str(_) => {
                    let mut s = self.src[t.span.start as usize..t.span.end as usize].to_string();
                    if self.escape_tabs {
                        s = s.replace('\t', "\\t");
                    }
                    if minus {
                        s.insert(0, '-');
                    }
                    return s;
                }
                Tok::Op(q, o) if q.is_empty() && o == "-" => minus = true,
                _ => {}
            }
            i += 1;
        }
        self.fail(sp, "a literal not in the source");
        "0".into()
    }

    // ---- lists ----

    /// `{ items }`: on one line when `one_line` and it fits, else one item
    /// per line; the comments in it before `close` are printed in it.
    /// `start` is where an item starts (for its comments and the empty
    /// line before it).
    #[allow(clippy::too_many_arguments)]
    pub fn braces<T>(
        &mut self,
        items: &[T],
        start: impl Fn(&Self, &T) -> Span,
        one_line: bool,
        close: u32,
        semis: Semis,
        item: impl FnMut(&mut Self, &T) -> Doc,
    ) -> Doc {
        let (d, one_line) = self.braces_parts(items, start, one_line, close, semis, item);
        if one_line { group(d) } else { broken(d) }
    }

    /// [`Printer::braces`] without its group: the list and whether it may
    /// be on one line. The bodies of an `if` share one group.
    #[allow(clippy::too_many_arguments)]
    pub fn braces_parts<T>(
        &mut self,
        items: &[T],
        start: impl Fn(&Self, &T) -> Span,
        one_line: bool,
        close: u32,
        semis: Semis,
        mut item: impl FnMut(&mut Self, &T) -> Doc,
    ) -> (Doc, bool) {
        let mut inner = Seq::new();
        let n = items.len();
        for (k, it) in items.iter().enumerate() {
            let sp = start(self, it);
            inner.push(Doc::Line);
            inner.push(self.lead(sp));
            // (An empty line after `{` is not printed.)
            if self.blank(sp) {
                inner.push(Doc::Blank);
            }
            inner.push(item(self, it));
            let semi = match semis {
                Semis::All => true,
                Semis::Between => k + 1 < n,
                Semis::Own => false,
            };
            if semi {
                inner.text(";");
            }
        }
        // The comments at the end of the line of the last item stay there
        // (in the legacy syntax, which has no `}`, those after it), then
        // those before the `}`.
        let comments = if close > 0 {
            let t = self.trailing(Span::new(self.file, close, close));
            concat(vec![t, self.flush(close)])
        } else {
            Doc::Concat(Vec::new(), false)
        };
        if n == 0 && comments.is_empty() {
            return (text("{}"), true);
        }
        inner.push(comments);
        let body = inner.doc();
        let d = concat(vec![text("{"), nest(body), Doc::Line, text("}")]);
        (d, one_line)
    }

    /// `(items)` or `[items]`, broken one per line when it does not fit,
    /// without a trailing comma. Each item comes with the comments at the
    /// end of its line ([`Printer::trailing`]), which follow its comma.
    pub fn delimited(&mut self, open: &str, items: Vec<(Doc, Doc)>, close: &str) -> Doc {
        self.delimited_then(open, items, close, nil())
    }

    /// [`Printer::delimited`] followed by `tail` in its group: the items
    /// are broken when they do not fit with it (the parameters of a
    /// function with its result).
    pub fn delimited_then(
        &mut self,
        open: &str,
        items: Vec<(Doc, Doc)>,
        close: &str,
        tail: Doc,
    ) -> Doc {
        if items.is_empty() {
            return group(concat(vec![text(format!("{open}{close}")), tail]));
        }
        let n = items.len();
        let mut inner = Seq::new();
        for (k, (d, comments)) in items.into_iter().enumerate() {
            if k > 0 {
                inner.push(Doc::Line);
            }
            inner.push(d);
            if k + 1 < n {
                inner.text(",");
            }
            inner.push(comments);
        }
        group(concat(vec![
            text(open),
            nest(concat(vec![Doc::SoftLine, inner.doc()])),
            Doc::SoftLine,
            text(close),
            tail,
        ]))
    }

    /// An item of [`Printer::delimited`] that ends at `end`, with the
    /// comments at the end of its line.
    pub fn listed(&mut self, d: Doc, end: Span) -> (Doc, Doc) {
        let t = self.trailing(end);
        (d, t)
    }

    /// Whether the list of the node at `node` whose first item is at
    /// `first` is printed on one line when it fits.
    pub fn one_line(&self, node: Span, first: Option<Span>) -> bool {
        if self.multiline.contains(&node) {
            return false;
        }
        first.is_none_or(|f| self.same_line_as_prev(f))
    }
}

/// A name in a definition or an import list: an operator in parentheses.
pub(crate) fn def_name(n: &str) -> String {
    if is_op_name(n) {
        format!("({n})")
    } else {
        n.to_string()
    }
}

pub(crate) fn is_op_name(n: &str) -> bool {
    !n.starts_with(|c: char| c.is_alphanumeric() || c == '_')
}

pub(crate) fn qname(q: &QName) -> String {
    let mut s = String::new();
    for m in &q.module {
        s.push_str(m);
        s.push('.');
    }
    s.push_str(&q.name);
    s
}

pub(crate) fn mult_word(m: Option<Mult>) -> &'static str {
    match m {
        None => "",
        Some(Mult::Zero) => "erased ",
        Some(Mult::One) => "lin ",
        Some(Mult::Many) => "many ",
    }
}

/// Prints `m` in the v2 syntax. `Err`: a place that cannot be printed (an
/// internal error).
pub(crate) fn print_module(p: &mut Printer, m: &Module) -> Result<String, (Span, String)> {
    let d = p.module(m);
    if let Some(e) = p.error.take() {
        return Err(e);
    }
    Ok(crate::doc::render(&d))
}
