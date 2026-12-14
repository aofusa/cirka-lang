//! The document model of the printer and its renderer: Wadler's groups
//! with Lindig's strict layout, and prettier's line suffixes for trailing
//! comments (ADR-165).
//!
//! A group is printed flat (its line breaks as spaces) when it fits in
//! the rest of the line, else broken. Line breaks are made only when text
//! follows them, so successive breaks make one, an empty line is kept at
//! most once, never right after an opening bracket or before a closing
//! one, and no line ends in spaces.
//!
//! A line holds at most one comment, at its end: a comment that would
//! follow another on its line (two trailing comments with no line break
//! between them, or one after a comment on a line of its own) goes on a
//! line of its own instead, so two comments never become one. Every
//! layout choice depends only on the widths and on the breaks that the
//! document holds, which a second run finds again: formatting is
//! idempotent.

use cirka_diagnostics::char_width;

/// The width of a line, fixed like gofmt's style (no configuration).
pub const WIDTH: usize = 100;
/// The indentation of a nested level.
pub const INDENT: usize = 2;

#[derive(Clone, Debug)]
pub enum Doc {
    Text(String),
    /// A space, or a line break when its group is broken.
    Line,
    /// Nothing, or a line break when its group is broken.
    SoftLine,
    /// A line break, which breaks the groups around it.
    Hard,
    /// A line break after an empty line.
    Blank,
    /// A comment at the end of the line: written before the next line
    /// break (on the line before it, when a break is pending), or on a
    /// line of its own when that line has a comment already.
    Suffix(String),
    /// A line of a comment on a line of its own (after a line break): no
    /// text follows it on its line.
    Comment(String),
    /// The document indented one more level after its line breaks.
    Nest(Box<Doc>),
    /// A group; `true`: it holds a hard break, so it is always broken.
    Group(Box<Doc>, bool),
    /// A sequence; `true`: it holds a hard break.
    Concat(Vec<Doc>, bool),
    /// A list whose last item may hug the others ([`hug`]).
    Hug(Box<Hug>),
}

/// The parts of [`Doc::Hug`].
#[derive(Clone, Debug)]
pub struct Hug {
    /// The items before the last one, with their line breaks (nested).
    lead: Doc,
    /// What separates the last item from them on their line.
    flat: Doc,
    /// What starts the line of the last item when they are broken.
    broken: Doc,
    last: Doc,
}

/// `lead`, then `last` on its line after `flat` (`last` itself may be
/// broken) when `lead` fits there flat with the start of `last`; else
/// `lead` broken and `last` on a line of its own one level deeper, after
/// `broken` (prettier's last-argument expansion: `f a (\x => do {`, or
/// `f\n  a\n  b\n  (\x => do {`). The choice depends only on the width of
/// `lead` and on whether it holds a hard break, never on what the source
/// did with `last` or with the line breaks of a group of `lead` that the
/// width broke, so a second run makes it again.
pub fn hug(lead: Doc, flat: Doc, broken: Doc, last: Doc) -> Doc {
    Doc::Hug(Box::new(Hug {
        lead,
        flat,
        broken,
        last,
    }))
}

impl Doc {
    /// Whether the document holds a hard break (which breaks the groups
    /// around it): a hard line, an empty line or a comment.
    pub fn is_hard(&self) -> bool {
        match self {
            Doc::Hard | Doc::Blank | Doc::Suffix(_) | Doc::Comment(_) => true,
            Doc::Text(_) | Doc::Line | Doc::SoftLine => false,
            Doc::Nest(d) => d.is_hard(),
            Doc::Group(_, h) | Doc::Concat(_, h) => *h,
            Doc::Hug(h) => h.lead.is_hard() || h.last.is_hard(),
        }
    }

    /// Whether the document starts with a line break (a comment before
    /// it): it cannot follow other text on its line.
    pub fn starts_hard(&self) -> bool {
        match self {
            Doc::Hard | Doc::Blank | Doc::Suffix(_) | Doc::Comment(_) => true,
            Doc::Text(_) | Doc::Line | Doc::SoftLine => false,
            Doc::Nest(d) | Doc::Group(d, _) => d.starts_hard(),
            Doc::Concat(v, _) => v
                .iter()
                .find(|d| !d.is_empty())
                .is_some_and(Doc::starts_hard),
            Doc::Hug(h) => h.lead.starts_hard(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Doc::Text(s) => s.is_empty(),
            Doc::Concat(v, _) => v.iter().all(Doc::is_empty),
            _ => false,
        }
    }
}

pub fn text(s: impl Into<String>) -> Doc {
    Doc::Text(s.into())
}

pub fn nil() -> Doc {
    Doc::Concat(Vec::new(), false)
}

pub fn concat(v: Vec<Doc>) -> Doc {
    let hard = v.iter().any(Doc::is_hard);
    Doc::Concat(v, hard)
}

pub fn nest(d: Doc) -> Doc {
    Doc::Nest(Box::new(d))
}

pub fn group(d: Doc) -> Doc {
    let hard = d.is_hard();
    Doc::Group(Box::new(d), hard)
}

/// A group that is always broken.
pub fn broken(d: Doc) -> Doc {
    Doc::Group(Box::new(d), true)
}

/// Builds a [`Doc::Concat`] piece by piece.
#[derive(Default)]
pub struct Seq(Vec<Doc>);

impl Seq {
    pub fn new() -> Seq {
        Seq(Vec::new())
    }

    pub fn push(&mut self, d: Doc) -> &mut Seq {
        if !d.is_empty() {
            self.0.push(d);
        }
        self
    }

    pub fn text(&mut self, s: impl Into<String>) -> &mut Seq {
        self.push(text(s))
    }

    pub fn doc(self) -> Doc {
        concat(self.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Flat,
    Break,
}

type Cmd<'d> = (usize, Mode, &'d Doc);

/// The line break before the last item of a broken [`Doc::Hug`].
static LINE: Doc = Doc::Line;

/// Lays `d` out in [`WIDTH`] columns: the text ends with one `\n` (an
/// empty text stays empty).
pub fn render(d: &Doc) -> String {
    let mut r = Renderer::default();
    let mut stack: Vec<Cmd> = vec![(0, Mode::Break, d)];
    while let Some((i, m, d)) = stack.pop() {
        match d {
            Doc::Text(s) => r.text(s),
            Doc::Line => match m {
                Mode::Flat => r.text(" "),
                Mode::Break => r.newline(1, i),
            },
            Doc::SoftLine => {
                if m == Mode::Break {
                    r.newline(1, i);
                }
            }
            Doc::Hard => r.newline(1, i),
            Doc::Blank => r.newline(2, i),
            Doc::Suffix(s) => r.suffix(s, i),
            Doc::Comment(s) => r.comment(s, i),
            Doc::Nest(d) => stack.push((i + INDENT, m, d)),
            Doc::Group(d, hard) => {
                let mode = if *hard {
                    Mode::Break
                } else if m == Mode::Flat {
                    Mode::Flat
                } else {
                    let room = WIDTH as isize - r.column() as isize;
                    if fits(room, &[(i, Mode::Flat, d)], &stack) {
                        Mode::Flat
                    } else {
                        Mode::Break
                    }
                };
                stack.push((i, mode, d));
            }
            Doc::Concat(v, _) => {
                for x in v.iter().rev() {
                    stack.push((i, m, x));
                }
            }
            Doc::Hug(h) => {
                let together = m == Mode::Flat || {
                    let room = WIDTH as isize - r.column() as isize;
                    !h.lead.is_hard()
                        && fits(
                            room,
                            &[
                                (i, Mode::Break, &h.last),
                                (i, Mode::Flat, &h.flat),
                                (i, Mode::Flat, &h.lead),
                            ],
                            &stack,
                        )
                };
                if together {
                    // In a flat group, all of it is flat; else the last
                    // item is laid out on its own.
                    stack.push((i, m, &h.last));
                    stack.push((i, Mode::Flat, &h.flat));
                    stack.push((i, Mode::Flat, &h.lead));
                } else {
                    stack.push((i + INDENT, Mode::Break, &h.last));
                    stack.push((i + INDENT, Mode::Break, &h.broken));
                    stack.push((i + INDENT, Mode::Break, &LINE));
                    stack.push((i, Mode::Break, &h.lead));
                }
            }
        }
    }
    r.finish()
}

/// Whether the commands `first` (popped from its end) and what follows
/// them on the stack `rest`, up to the next line break, fit in `room`
/// columns.
fn fits(mut room: isize, first: &[Cmd], rest: &[Cmd]) -> bool {
    let mut cmds: Vec<Cmd> = first.to_vec();
    let mut next_rest = rest.len();
    loop {
        let (i, m, d) = match cmds.pop() {
            Some(c) => c,
            None => {
                if next_rest == 0 {
                    return true;
                }
                next_rest -= 1;
                rest[next_rest]
            }
        };
        match d {
            Doc::Text(s) => {
                room -= width(s) as isize;
                if room < 0 {
                    return false;
                }
            }
            Doc::Line => match m {
                Mode::Flat => {
                    room -= 1;
                    if room < 0 {
                        return false;
                    }
                }
                Mode::Break => return true,
            },
            Doc::SoftLine => {
                if m == Mode::Break {
                    return true;
                }
            }
            // (A comment is on a line of its own, after a line break.)
            Doc::Hard | Doc::Blank | Doc::Comment(_) => return true,
            Doc::Suffix(_) => {}
            Doc::Nest(d) => cmds.push((i + INDENT, m, d)),
            Doc::Group(d, hard) => cmds.push((i, if *hard { Mode::Break } else { m }, d)),
            Doc::Concat(v, _) => {
                for x in v.iter().rev() {
                    cmds.push((i, m, x));
                }
            }
            // Measured as hugged: the start of the last item after the
            // others (or, broken, the first line of the others).
            Doc::Hug(h) => {
                cmds.push((i, m, &h.last));
                cmds.push((i, Mode::Flat, &h.flat));
                cmds.push((i, m, &h.lead));
            }
        }
    }
}

/// The display width of `s` (wide characters take two columns).
pub fn width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

#[derive(Default)]
struct Renderer {
    out: String,
    col: usize,
    /// A line break that is made when text follows: the number of line
    /// breaks (2: after an empty line) and the indentation after it.
    pending: Option<(usize, usize)>,
    /// The comment for the end of the current line.
    suffix: Option<String>,
    /// The current line is a comment (of a line of its own).
    comment_line: bool,
    /// The last text was an opening bracket.
    after_open: bool,
}

impl Renderer {
    fn newline(&mut self, n: usize, indent: usize) {
        let n = match self.pending {
            Some((m, _)) => n.max(m),
            None => n,
        };
        self.pending = Some((n, indent));
    }

    /// The column where the next text starts.
    fn column(&self) -> usize {
        self.pending.map_or(self.col, |(_, at)| at)
    }

    fn text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if let Some((n, indent)) = self.pending.take() {
            if s.trim().is_empty() {
                // A space before a line break.
                self.pending = Some((n, indent));
                return;
            }
            let closing = matches!(s, "}" | ")" | "]");
            if !self.out.is_empty() {
                let n = if self.after_open || closing { 1 } else { n };
                self.end_line();
                for _ in 0..n {
                    self.out.push('\n');
                }
            }
            for _ in 0..indent {
                self.out.push(' ');
            }
            self.col = indent;
            self.comment_line = false;
        }
        self.out.push_str(s);
        self.col += width(s);
        self.after_open = matches!(s, "{" | "(" | "[");
    }

    /// A comment for the end of the current line (at `indent`): on a line
    /// of its own when the line has a comment already, which it would
    /// become part of.
    fn suffix(&mut self, s: &str, indent: usize) {
        if self.suffix.is_none() && !self.comment_line {
            self.suffix = Some(s.to_string());
        } else {
            self.newline(1, indent);
            self.comment(s, indent);
        }
    }

    /// A comment on a line of its own (its line break is pending): the
    /// next text goes on the next line.
    fn comment(&mut self, s: &str, indent: usize) {
        if self.pending.is_none() && !self.out.is_empty() {
            self.newline(1, indent);
        }
        self.text(s);
        self.comment_line = true;
        self.newline(1, indent);
    }

    /// Ends the current line: its trailing spaces removed, its comment
    /// written.
    fn end_line(&mut self) {
        let trimmed = self.out.trim_end_matches(' ').len();
        self.out.truncate(trimmed);
        if let Some(c) = self.suffix.take() {
            if !self.out.is_empty() && !self.out.ends_with('\n') {
                self.out.push(' ');
            }
            self.out.push_str(&c);
        }
    }

    fn finish(mut self) -> String {
        self.end_line();
        let trimmed = self.out.trim_end().len();
        self.out.truncate(trimmed);
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(n: usize, w: &str) -> Doc {
        let mut v = vec![text(w)];
        for _ in 1..n {
            v.push(Doc::Line);
            v.push(text(w));
        }
        group(concat(vec![
            text("f"),
            nest(concat(vec![Doc::Line, concat(v)])),
        ]))
    }

    #[test]
    fn group_fits_on_one_line() {
        assert_eq!(render(&words(3, "x")), "f x x x\n");
    }

    #[test]
    fn group_breaks_when_too_wide() {
        let w = "y".repeat(30);
        let out = render(&words(4, &w));
        assert_eq!(out, format!("f\n  {w}\n  {w}\n  {w}\n  {w}\n"));
    }

    #[test]
    fn hard_line_breaks_enclosing_groups() {
        let d = group(concat(vec![
            text("a"),
            Doc::Line,
            text("b"),
            nest(concat(vec![Doc::Hard, text("c")])),
        ]));
        assert_eq!(render(&d), "a\nb\n  c\n");
    }

    #[test]
    fn line_suffix_stays_on_its_line() {
        // A suffix after a pending break goes to the line before it.
        let d = concat(vec![
            text("a;"),
            Doc::Hard,
            Doc::Suffix("-- c".into()),
            Doc::Hard,
            text("b;"),
            Doc::Suffix("-- d".into()),
        ]);
        assert_eq!(render(&d), "a; -- c\nb; -- d\n");
    }

    #[test]
    fn a_line_holds_one_comment() {
        // Two comments for the end of one line: the second goes on a line
        // of its own, at its indentation (`-- a -- b` would be one).
        let d = concat(vec![
            text("{"),
            nest(concat(vec![
                Doc::Hard,
                text("x;"),
                Doc::Suffix("-- a".into()),
                Doc::Hard,
                Doc::Suffix("-- b".into()),
                Doc::Hard,
                text("y;"),
            ])),
            Doc::Hard,
            text("}"),
        ]);
        assert_eq!(render(&d), "{\n  x; -- a\n  -- b\n  y;\n}\n");
        // Without a line break between them.
        let d = concat(vec![
            text("x"),
            Doc::Suffix("-- a".into()),
            Doc::Suffix("-- b".into()),
            text(","),
        ]);
        assert_eq!(render(&d), "x -- a\n-- b\n,\n");
        // After a comment on a line of its own.
        let d = concat(vec![
            text("{"),
            nest(concat(vec![
                Doc::Hard,
                Doc::Comment("-- own".into()),
                Doc::Hard,
                Doc::Suffix("-- trailing".into()),
                Doc::Hard,
                text("x"),
            ])),
            Doc::Hard,
            text("}"),
        ]);
        assert_eq!(render(&d), "{\n  -- own\n  -- trailing\n  x\n}\n");
    }

    /// `f a b` whose last argument hugs the others.
    fn call(head: &str, args: &[&str], last: Doc) -> Doc {
        let mut v = vec![text(head)];
        for a in args {
            v.push(nest(concat(vec![Doc::Line, text(*a)])));
        }
        hug(concat(v), text(" "), nil(), last)
    }

    fn block(items: &[&str]) -> Doc {
        let mut v = Vec::new();
        for it in items {
            v.push(Doc::Line);
            v.push(text(*it));
        }
        group(concat(vec![
            text("{"),
            nest(concat(v)),
            Doc::Line,
            text("}"),
        ]))
    }

    #[test]
    fn a_last_item_hugs_when_the_others_fit() {
        let w = "y".repeat(50);
        let d = call("f", &["a"], block(&[&w, &w]));
        assert_eq!(render(&d), format!("f a {{\n  {w}\n  {w}\n}}\n"));
        // The others do not fit on the line: each on its own, the last
        // one too, as when they are broken in the source (idempotent).
        let long = "z".repeat(98);
        let d = call("f", &[&long], block(&["x"]));
        assert_eq!(render(&d), format!("f\n  {long}\n  {{ x }}\n"));
        let d = call("f", &["a"], block(&["x"]));
        let d = hug(
            concat(vec![text("g"), nest(concat(vec![Doc::Hard, text("b")]))]),
            text(" "),
            nil(),
            d,
        );
        assert_eq!(render(&d), "g\n  b\n  f a { x }\n");
    }

    #[test]
    fn blank_lines_collapse() {
        let d = concat(vec![
            text("{"),
            nest(concat(vec![
                Doc::Blank,
                text("a"),
                Doc::Blank,
                Doc::Blank,
                Doc::Hard,
                text("b"),
                Doc::Blank,
            ])),
            Doc::Hard,
            text("}"),
        ]);
        assert_eq!(render(&d), "{\n  a\n\n  b\n}\n");
    }

    #[test]
    fn width_counts_wide_characters() {
        assert_eq!(width("日本"), 4);
        let w = "日".repeat(26);
        // 2 + 52 + 1 + 52 > 100.
        let out = render(&words(2, &w));
        assert_eq!(out, format!("f\n  {w}\n  {w}\n"));
    }
}
