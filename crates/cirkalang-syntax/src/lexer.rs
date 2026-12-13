//! Lexical analysis (spec-v0.0.1.md §2).
//!
//! [`lex`] reads the legacy syntax and [`lex_v2`] the v2 syntax
//! (12-cirkalang.md §9.1, FEAT-0304), which differs only in that it
//! reserves more words ([`Kw::from_str_v2`]) and `===`, rejects tabs and
//! `ω` (E1001), and has no block comments: `{- … -}` and `/* … */` are
//! each one error E1001 and are skipped (FEAT-0306, ADR-164; `{-1}` is a
//! block).

use cirka_diagnostics::{Diagnostic, FileId, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// Lower-case identifier, possibly qualified (`A.B.x`).
    LIdent(Vec<String>, String),
    /// Upper-case identifier, possibly qualified (`A.B.C`).
    UIdent(Vec<String>, String),
    /// Operator, possibly qualified (`A.+`).
    Op(Vec<String>, String),
    Int(u128),
    Float(f64),
    Char(char),
    Str(String),
    Hole(String),
    Kw(Kw),
    // Reserved symbols.
    Colon,
    Equals,
    FatArrow,
    Arrow,
    Backslash,
    Bar,
    LArrow,
    At,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semi,
    Backtick,
    Underscore,
    /// A lone `?`: error propagation at the end of a `do` statement.
    Question,
    /// `ω`: the unrestricted multiplicity of a constructor field
    /// (spec-v0.0.2.md §5.6).
    Omega,
    /// `===`: propositional equality (v2 only; the legacy syntax writes
    /// `=`).
    TripleEq,
    // Inserted by the layout algorithm.
    VLBrace,
    VSemi,
    VRBrace,
    Eof,
}

/// Declares [`Kw`] from one table of the keywords and their words: the
/// variants, [`Kw::ALL`], [`Kw::name`] and the lexer's tables
/// ([`Kw::from_str_v2`] and `Kw::from_str`) all come from it, so a keyword
/// cannot be added without being in each of them (FEAT-0306: `cirka
/// bindgen` checks its reserved words against [`Kw::ALL`]).
macro_rules! keywords {
    (
        both: [$($b:ident = $bw:literal,)*]
        v2: [$($v:ident = $vw:literal,)*]
    ) => {
        /// A keyword. They are declared with their words in the table
        /// `keywords!` below, which also lists them in [`Kw::ALL`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Kw {
            $($b,)*
            // Reserved in the v2 syntax only (in the legacy syntax they
            // are names, some of them contextual keywords).
            $($v,)*
        }

        impl Kw {
            /// Every keyword: those of both syntaxes, then the words that
            /// the v2 syntax reserves in addition ([`Kw::from_str_v2`]), in
            /// the order of the declaration.
            pub const ALL: &'static [Kw] = &[$(Kw::$b,)* $(Kw::$v,)*];

            /// The words that the v2 syntax reserves in addition to the
            /// keywords of both syntaxes.
            pub fn from_str_v2(s: &str) -> Option<Kw> {
                match s {
                    $($vw => Some(Kw::$v),)*
                    _ => None,
                }
            }

            /// The keywords of both syntaxes.
            fn from_str(s: &str) -> Option<Kw> {
                match s {
                    $($bw => Some(Kw::$b),)*
                    _ => None,
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Kw::$b => $bw,)*
                    $(Kw::$v => $vw,)*
                }
            }
        }
    };
}

keywords! {
    both: [
        Module = "module",
        Import = "import",
        Data = "data",
        Where = "where",
        Let = "let",
        In = "in",
        Case = "case",
        Of = "of",
        If = "if",
        Then = "then",
        Else = "else",
        Do = "do",
        Private = "private",
        Infix = "infix",
        Infixl = "infixl",
        Infixr = "infixr",
        Prim = "prim",
        Total = "total",
        Partial = "partial",
        Covering = "covering",
        Trusted = "trusted",
        Trait = "trait",
        Impl = "impl",
        Mutual = "mutual",
        Deriving = "deriving",
        Decreasing = "decreasing",
        Rewrite = "rewrite",
        Requires = "requires",
        Ensures = "ensures",
        Invariant = "invariant",
        With = "with",
    ]
    v2: [
        Fn = "fn",
        Match = "match",
        Erased = "erased",
        Lin = "lin",
        Many = "many",
        Implicit = "implicit",
        Refined = "refined",
        Effect = "effect",
        Extern = "extern",
        Struct = "struct",
        Union = "union",
        Enum = "enum",
        Borrow = "borrow",
        BorrowIO = "borrowIO",
    ]
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::LIdent(m, n) | Tok::UIdent(m, n) | Tok::Op(m, n) => {
                let mut s = String::from("`");
                for x in m {
                    s.push_str(x);
                    s.push('.');
                }
                s.push_str(n);
                s.push('`');
                s
            }
            Tok::Int(n) => format!("integer `{n}`"),
            Tok::Float(x) => format!("number `{x}`"),
            Tok::Char(_) => "character literal".into(),
            Tok::Str(_) => "string literal".into(),
            Tok::Hole(h) => format!("hole `?{h}`"),
            Tok::Kw(k) => format!("keyword `{}`", k.name()),
            Tok::Colon => "`:`".into(),
            Tok::Equals => "`=`".into(),
            Tok::FatArrow => "`=>`".into(),
            Tok::Arrow => "`->`".into(),
            Tok::Backslash => "`\\`".into(),
            Tok::Bar => "`|`".into(),
            Tok::LArrow => "`<-`".into(),
            Tok::At => "`@`".into(),
            Tok::LParen => "`(`".into(),
            Tok::RParen => "`)`".into(),
            Tok::LBracket => "`[`".into(),
            Tok::RBracket => "`]`".into(),
            Tok::LBrace => "`{`".into(),
            Tok::RBrace => "`}`".into(),
            Tok::Comma => "`,`".into(),
            Tok::Semi => "`;`".into(),
            Tok::Backtick => "`` ` ``".into(),
            Tok::Underscore => "`_`".into(),
            Tok::Question => "`?`".into(),
            Tok::Omega => "`ω`".into(),
            Tok::TripleEq => "`===`".into(),
            Tok::VLBrace => "start of a block".into(),
            Tok::VSemi => "new line".into(),
            Tok::VRBrace => "end of a block".into(),
            Tok::Eof => "end of file".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
    /// 1-based line and column of the first character.
    pub line: u32,
    pub col: u32,
}

const SYMBOL: &str = "!#$%&*+./<=>?@\\^|-~:";

fn is_symbol(c: char) -> bool {
    SYMBOL.contains(c)
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '\''
}

struct Lexer<'s> {
    src: &'s str,
    chars: Vec<(usize, char)>,
    i: usize,
    file: FileId,
    line: u32,
    line_start: usize,
    /// The last column computed (byte offset, column).
    last_col: (usize, u32),
    toks: Vec<Token>,
    errs: Vec<Diagnostic>,
    /// Lexing the v2 syntax.
    v2: bool,
}

/// Splits `src` into tokens (without layout tokens). Lexical errors are
/// reported and the offending characters skipped.
pub fn lex(file: FileId, src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    lex_with(file, src, false)
}

/// Splits a source in the v2 syntax into tokens (FEAT-0304). Tabs (one
/// error for the file), each `ω` (read as `many`) and each block comment
/// (skipped, [`block_comments`]) are errors E1001.
pub fn lex_v2(file: FileId, src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    lex_v2_ends(file, src, false).0
}

/// [`lex_v2`] that also ends a block comment at a `-}` or `*/` that its
/// tokens do not show, because a string or a line comment in the
/// comment hides it (`{- say "hi -}`). The parser uses it only for a
/// module that has errors anyway: in a valid module, such an end can be in
/// a string after a block `{-1}`. `None` when it ends no more comments
/// than [`lex_v2`].
pub fn lex_v2_ending_in_text(file: FileId, src: &str) -> Option<(Vec<Token>, Vec<Diagnostic>)> {
    let (r, more) = lex_v2_ends(file, src, true);
    more.then_some(r)
}

fn lex_v2_ends(file: FileId, src: &str, in_text: bool) -> ((Vec<Token>, Vec<Diagnostic>), bool) {
    let (toks, errs) = lex_with(file, src, true);
    let (regions, more) = block_comments(src, &toks, in_text);
    let (toks, mut errs) = if regions.is_empty() {
        (toks, errs)
    } else {
        without_block_comments(file, src, &regions, errs)
    };
    errs.extend(toks.iter().filter_map(reserved_operator));
    // The tabs are reported before the other errors: keep the source order.
    errs.sort_by_key(|d| d.primary_span().map_or(0, |s| s.start));
    ((toks, errs), more)
}

/// E1001 for an operator of a v2 source, outside the block comments,
/// that holds `/*` or `*/` (ADR-164): the v2 syntax reserves them, so
/// that no operator changes meaning when a block comment is written
/// around it.
fn reserved_operator(t: &Token) -> Option<Diagnostic> {
    let Tok::Op(_, n) = &t.tok else {
        return None;
    };
    let part = ["/*", "*/"].into_iter().find(|p| n.contains(p))?;
    let message = if n == part {
        format!("`{part}` is reserved in the v2 syntax")
    } else {
        format!("the operator `{n}` contains `{part}`, which the v2 syntax reserves")
    };
    let label = if part == "/*" {
        "a block comment that does not end, or an operator"
    } else {
        "the end of a block comment that does not start, or an operator"
    };
    Some(
        Diagnostic::error(message)
            .with_code("E1001")
            .with_label(t.span, label)
            .with_help(
                "a comment starts with `--` and runs to the end of the line; an operator cannot contain `/*` or `*/`",
            ),
    )
}

/// The block comments of a v2 source (FEAT-0306, ADR-164): `{- … -}`
/// (nested, the outermost) and `/* … */`, as byte ranges. An opening is a
/// `{` directly followed by `-`, or an operator that starts with `/*`; it
/// ends at the `-}` (an operator that ends in `-`, directly followed by
/// `}`) that pairs with it, or at the first operator with `*/`. A valid
/// program has neither end (`-` needs an operand, and `/*` is reserved),
/// so `{-1}` stays a block. With `in_text`, an opening that no token ends
/// ends at its end in the text, if any (for `{-`, only when no `}` closes
/// its `{` before that end); the second result says whether that
/// happened. An opening that does not end is not a comment.
fn block_comments(src: &str, toks: &[Token], in_text: bool) -> (Vec<(usize, usize)>, bool) {
    let at = |i: usize| toks[i].span.start as usize;
    let brace_opens = |i: usize| toks[i].tok == Tok::LBrace && src[at(i) + 1..].starts_with('-');
    let slash_opens =
        |i: usize| matches!(&toks[i].tok, Tok::Op(q, n) if q.is_empty() && n.starts_with("/*"));
    if !(0..toks.len()).any(|i| brace_opens(i) || slash_opens(i)) {
        return (Vec::new(), false);
    }
    // `{-` and `-}` pair like brackets: the ending `}` of each opening.
    let mut brace_end = std::collections::HashMap::new();
    let mut open = Vec::new();
    // The `}` that closes each `{`, as brackets.
    let mut brace_close = std::collections::HashMap::new();
    let mut braces = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::LBrace => braces.push(i),
            Tok::RBrace => {
                if let Some(o) = braces.pop() {
                    brace_close.insert(o, i);
                }
            }
            _ => {}
        }
    }
    for i in 0..toks.len() {
        if brace_opens(i) {
            open.push(i);
        } else if matches!(&toks[i].tok, Tok::Op(_, n) if n.ends_with('-'))
            && toks.get(i + 1).is_some_and(|t| {
                t.tok == Tok::RBrace && t.span.start == toks[i].span.end
            })
            // Not the `-` of the opening itself (`{-}`).
            && open.last().is_some_and(|&o| toks[i].span.end as usize >= at(o) + 3)
            && let Some(o) = open.pop()
        {
            brace_end.insert(o, i + 1);
        }
    }
    // The end of `*/` in the operator `i` (after its own `/*` if it opens).
    let slash_end = |i: usize, opens: bool| match &toks[i].tok {
        Tok::Op(_, n) => {
            let from = if opens { 2 } else { 0 };
            n.get(from..)?.find("*/").map(|k| at(i) + from + k + 2)
        }
        _ => None,
    };
    let mut regions = Vec::new();
    let mut more = false;
    let mut no_slash_end_after = usize::MAX;
    let mut i = 0;
    while i < toks.len() {
        let start = at(i);
        // The end, and whether only the text shows it.
        let end = if brace_opens(i) {
            match brace_end.get(&i) {
                Some(&j) => Some((toks[j].span.end as usize, false)),
                // Only when no `}` closes the `{` before that end: then the
                // `-}` is hidden in a string or a line comment of the
                // comment (`{- say "hi -}`), not in one after a block
                // (`{-x}` and later `"a -} b"`).
                None if in_text => brace_end_in_text(src, start)
                    .filter(|&e| brace_close.get(&i).is_none_or(|&j| at(j) + 1 >= e))
                    .map(|e| (e, true)),
                None => None,
            }
        } else if slash_opens(i) {
            let in_toks = if i >= no_slash_end_after {
                None
            } else {
                (i..toks.len()).find_map(|j| slash_end(j, j == i))
            };
            if in_toks.is_none() {
                no_slash_end_after = no_slash_end_after.min(i);
            }
            match in_toks {
                Some(e) => Some((e, false)),
                None if in_text => src[start + 2..]
                    .find("*/")
                    .map(|k| (start + 2 + k + 2, true)),
                None => None,
            }
        } else {
            None
        };
        match end {
            Some((end, from_text)) => {
                more |= from_text;
                regions.push((start, end));
                while i < toks.len() && at(i) < end {
                    i += 1;
                }
            }
            None => i += 1,
        }
    }
    (regions, more)
}

/// The end of the `{-` at `start` in the text: after the `-}` that pairs
/// with it.
fn brace_end_in_text(src: &str, start: usize) -> Option<usize> {
    let b = src.as_bytes();
    let mut depth = 0usize;
    let mut k = start;
    while k + 1 < b.len() {
        match (b[k], b[k + 1]) {
            (b'{', b'-') => {
                depth += 1;
                k += 2;
            }
            (b'-', b'}') => {
                depth -= 1;
                k += 2;
                if depth == 0 {
                    return Some(k);
                }
            }
            _ => k += 1,
        }
    }
    None
}

/// Lexes `src` again with the block comments `regions` blanked out (the
/// byte offsets, and so the spans, stay those of `src`), and adds one
/// E1001 for each. The error of the tabs stays the one of all of `src`.
fn without_block_comments(
    file: FileId,
    src: &str,
    regions: &[(usize, usize)],
    first_errs: Vec<Diagnostic>,
) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut bytes = src.as_bytes().to_vec();
    for &(s, e) in regions {
        for b in &mut bytes[s..e] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    let blanked = String::from_utf8(bytes).expect("spaces and newlines replace whole characters");
    let tabs = |d: &Diagnostic| d.message == TABS;
    let (toks, mut errs) = lex_with(file, &blanked, true);
    errs.retain(|d| !tabs(d));
    errs.extend(first_errs.into_iter().filter(tabs));
    for &(s, e) in regions {
        errs.push(block_comment_error(file, src, s, e));
    }
    (toks, errs)
}

/// The text of a block comment as line comments (FEAT-0306; `cirka fmt
/// --to-v2` writes the same): the body `body` (without `{-`/`-}` or
/// `/*`/`*/`) split into lines with tabs expanded to the next multiple of
/// 8 columns, the blank lines at the start and the end dropped, the first
/// line without its leading spaces (they follow the opening) and the
/// others without the indentation common to those that are not blank;
/// each line becomes `-- line`, and a blank one `--`. The lines are joined
/// with `\n`, without a final newline; a blank body is `--`.
pub fn comment_to_lines(body: &str) -> String {
    let expand = |l: &str| {
        let mut out = String::new();
        let mut col = 0;
        for c in l.chars() {
            if c == '\t' {
                let n = 8 - col % 8;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            } else {
                out.push(c);
                col += 1;
            }
        }
        out.trim_end().to_string()
    };
    let mut lines: Vec<String> = body.split('\n').map(expand).collect();
    // The first line follows the opening: its leading spaces are not an
    // indentation. When it is blank, the others are all indented alike.
    lines[0] = lines[0].trim_start().to_string();
    let first = usize::from(!lines[0].is_empty());
    while lines.first().is_some_and(|l| l.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return "--".to_string();
    }
    // Spaces only (tabs are expanded): the slices below start at a char
    // boundary.
    let indent = lines[first..]
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    lines
        .iter()
        .enumerate()
        .map(|(k, l)| {
            if l.is_empty() {
                "--".to_string()
            } else if k < first {
                format!("-- {l}")
            } else {
                format!("-- {}", &l[indent..])
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// E1001 for the block comment `src[s..e]`, with the help to write it as
/// line comments and, when that is exact (nothing follows it on its last
/// line), the edit.
fn block_comment_error(file: FileId, src: &str, s: usize, e: usize) -> Diagnostic {
    let text = &src[s..e];
    let body = &text[2..text.len() - 2];
    let lines = comment_to_lines(body);
    let one_line = !text.contains('\n');
    let label = if one_line {
        Span::new(file, s as u32, e as u32)
    } else {
        Span::new(file, s as u32, s as u32 + 2)
    };
    let mut d = Diagnostic::error("block comments are not part of the v2 syntax")
        .with_code("E1001")
        .with_label(label, "a block comment");
    if !one_line {
        d = d.with_secondary(Span::new(file, e as u32 - 2, e as u32), "it ends here");
    }
    let shown = if !lines.contains('\n') && lines.chars().count() <= 60 {
        format!(": `{lines}`")
    } else {
        ": start each line of it with `--`".to_string()
    };
    d = d.with_help(format!(
        "a comment starts with `--` and runs to the end of the line{shown}"
    ));
    let line_start = src[..s].rfind('\n').map_or(0, |k| k + 1);
    let rest = src[e..].split('\n').next().unwrap_or("");
    if rest.trim().is_empty() {
        let indent: String = src[line_start..s]
            .chars()
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let by = lines.replace('\n', &format!("\n{indent}"));
        d = d.with_suggestion(Span::new(file, s as u32, e as u32), by);
    }
    d
}

const TABS: &str = "tabs are not allowed in the v2 syntax";

fn lex_with(file: FileId, src: &str, v2: bool) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut l = Lexer {
        src,
        chars: src.char_indices().collect(),
        i: 0,
        file,
        line: 1,
        line_start: 0,
        last_col: (0, 1),
        toks: Vec::new(),
        errs: Vec::new(),
        v2,
    };
    if v2 {
        l.tabs();
    }
    l.run();
    let end = src.len() as u32;
    l.toks.push(Token {
        tok: Tok::Eof,
        span: Span::new(file, end, end),
        line: l.line + 1,
        col: 0,
    });
    (l.toks, l.errs)
}

impl Lexer<'_> {
    fn peek(&self, k: usize) -> Option<char> {
        self.chars.get(self.i + k).map(|x| x.1)
    }

    fn pos(&self) -> usize {
        self.chars
            .get(self.i)
            .map(|x| x.0)
            .unwrap_or(self.src.len())
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek(0)?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.line_start = self.pos();
        }
        Some(c)
    }

    fn col_of(&mut self, byte: usize) -> u32 {
        // Columns count characters; a tab advances to the next multiple of 8.
        // The count goes on from the last column of the line computed, so
        // that long lines take linear time.
        let (from, mut col) = match self.last_col {
            (at, col) if self.line_start <= at && at <= byte => (at, col),
            _ => (self.line_start, 1),
        };
        for c in self.src[from..byte].chars() {
            if c == '\t' {
                col = ((col - 1) / 8 + 1) * 8 + 1;
            } else {
                col += 1;
            }
        }
        self.last_col = (byte, col);
        col
    }

    fn error(&mut self, start: usize, end: usize, msg: impl Into<String>, label: &str) {
        self.errs.push(
            Diagnostic::error(msg)
                .with_code("E1001")
                .with_label(Span::new(self.file, start as u32, end as u32), label),
        );
    }

    /// The v2 syntax has no tabs, also in comments and literals (where a
    /// tab is invisible): one error at the first run of tabs, which counts
    /// the others (a file indented with tabs has one on every line). The
    /// lexer then reads them as the legacy one does.
    fn tabs(&mut self) {
        let b = self.src.as_bytes();
        let mut first = None;
        let mut more = 0usize;
        let mut i = 0;
        while i < b.len() {
            if b[i] != b'\t' {
                i += 1;
                continue;
            }
            let s = i;
            while i < b.len() && b[i] == b'\t' {
                i += 1;
            }
            if first.is_none() {
                first = Some((s, i));
            } else {
                more += 1;
            }
        }
        let Some((s, e)) = first else {
            return;
        };
        let mut d = Diagnostic::error(TABS)
            .with_code("E1001")
            .with_label(Span::new(self.file, s as u32, e as u32), "tab")
            .with_help("indent with spaces; in a literal, write `\\t`");
        if more > 0 {
            let runs = if more == 1 { "run" } else { "runs" };
            d = d.with_note(format!("the file has {more} more {runs} of tabs"));
        }
        self.errs.push(d);
    }

    fn push(&mut self, tok: Tok, start: usize, line: u32, col: u32) {
        let end = self.pos();
        self.toks.push(Token {
            tok,
            span: Span::new(self.file, start as u32, end as u32),
            line,
            col,
        });
    }

    fn run(&mut self) {
        while let Some(c) = self.peek(0) {
            let start = self.pos();
            let line = self.line;
            let col = self.col_of(start);
            if c.is_whitespace() {
                self.bump();
                continue;
            }
            if c == '-' && self.peek(1) == Some('-') {
                // `--` comment unless the symbol run has other characters.
                let mut k = 0;
                while self.peek(k).is_some_and(is_symbol) {
                    k += 1;
                }
                let run: String = (0..k).filter_map(|j| self.peek(j)).collect();
                if run.chars().all(|x| x == '-') {
                    while self.peek(0).is_some_and(|x| x != '\n') {
                        self.bump();
                    }
                    continue;
                }
            }
            if c == '{' && self.peek(1) == Some('-') && !self.v2 {
                self.block_comment(start);
                continue;
            }
            if c == 'ω' && self.v2 {
                // Read as `many` so that parsing goes on as if it were
                // written.
                self.bump();
                let sp = Span::new(self.file, start as u32, self.pos() as u32);
                self.errs.push(
                    Diagnostic::error("`ω` is not part of the v2 syntax")
                        .with_code("E1001")
                        .with_label(sp, "`ω`")
                        .with_help("write `many` for the unrestricted multiplicity")
                        .with_suggestion(sp, "many"),
                );
                self.push(Tok::Kw(Kw::Many), start, line, col);
                continue;
            }
            if c.is_ascii_digit() {
                let t = self.number(start);
                self.push(t, start, line, col);
                continue;
            }
            if c.is_ascii_alphabetic() || c == '_' {
                let t = self.ident(start);
                self.push(t, start, line, col);
                continue;
            }
            match c {
                '\'' => {
                    self.bump();
                    let t = match self.escaped_char(start, '\'') {
                        Some(ch) => {
                            if self.peek(0) == Some('\'') {
                                self.bump();
                            } else {
                                self.error(
                                    start,
                                    self.pos(),
                                    "unterminated character literal",
                                    "expected `'`",
                                );
                            }
                            Tok::Char(ch)
                        }
                        None => Tok::Char('\0'),
                    };
                    self.push(t, start, line, col);
                    continue;
                }
                '"' => {
                    self.bump();
                    let mut s = String::new();
                    loop {
                        match self.peek(0) {
                            None | Some('\n') => {
                                self.error(
                                    start,
                                    self.pos(),
                                    "unterminated string literal",
                                    "string starts here",
                                );
                                break;
                            }
                            Some('"') => {
                                self.bump();
                                break;
                            }
                            Some(_) => {
                                if let Some(ch) = self.escaped_char(start, '"') {
                                    s.push(ch);
                                }
                            }
                        }
                    }
                    self.push(Tok::Str(s), start, line, col);
                    continue;
                }
                '?' if self
                    .peek(1)
                    .is_some_and(|x| x.is_ascii_lowercase() || x == '_') =>
                {
                    self.bump();
                    let s = self.pos();
                    while self.peek(0).is_some_and(is_ident_char) {
                        self.bump();
                    }
                    let name = self.src[s..self.pos()].to_string();
                    self.push(Tok::Hole(name), start, line, col);
                    continue;
                }
                _ => {}
            }
            let simple = match c {
                '(' => Some(Tok::LParen),
                ')' => Some(Tok::RParen),
                '[' => Some(Tok::LBracket),
                ']' => Some(Tok::RBracket),
                '{' => Some(Tok::LBrace),
                '}' => Some(Tok::RBrace),
                ',' => Some(Tok::Comma),
                ';' => Some(Tok::Semi),
                '`' => Some(Tok::Backtick),
                'ω' => Some(Tok::Omega),
                _ => None,
            };
            if let Some(t) = simple {
                self.bump();
                self.push(t, start, line, col);
                continue;
            }
            if is_symbol(c) {
                let s = self.pos();
                while self.peek(0).is_some_and(is_symbol) {
                    self.bump();
                }
                let op = &self.src[s..self.pos()];
                let t = match op {
                    ":" => Tok::Colon,
                    "=" => Tok::Equals,
                    "=>" => Tok::FatArrow,
                    "->" => Tok::Arrow,
                    "\\" => Tok::Backslash,
                    "|" => Tok::Bar,
                    "<-" => Tok::LArrow,
                    "@" => Tok::At,
                    "?" => Tok::Question,
                    "===" if self.v2 => Tok::TripleEq,
                    _ => Tok::Op(Vec::new(), op.to_string()),
                };
                self.push(t, start, line, col);
                continue;
            }
            self.bump();
            self.error(
                start,
                self.pos(),
                format!("unexpected character `{}`", c.escape_debug()),
                "not valid here",
            );
        }
    }

    fn block_comment(&mut self, start: usize) {
        self.bump();
        self.bump();
        let mut depth = 1;
        while depth > 0 {
            match (self.peek(0), self.peek(1)) {
                (None, _) => {
                    self.error(
                        start,
                        start + 2,
                        "unterminated block comment",
                        "comment starts here",
                    );
                    return;
                }
                (Some('{'), Some('-')) => {
                    self.bump();
                    self.bump();
                    depth += 1;
                }
                (Some('-'), Some('}')) => {
                    self.bump();
                    self.bump();
                    depth -= 1;
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn number(&mut self, start: usize) -> Tok {
        let radix = match (self.peek(0), self.peek(1)) {
            (Some('0'), Some('x' | 'X')) => 16,
            (Some('0'), Some('b' | 'B')) => 2,
            (Some('0'), Some('o' | 'O')) => 8,
            _ => 10,
        };
        if radix != 10 {
            self.bump();
            self.bump();
        }
        let mut digits = String::new();
        while let Some(c) = self.peek(0) {
            if c == '_' {
                self.bump();
            } else if c.is_digit(radix) {
                digits.push(c);
                self.bump();
            } else {
                break;
            }
        }
        let mut is_float = false;
        if radix == 10 {
            if self.peek(0) == Some('.') && self.peek(1).is_some_and(|c| c.is_ascii_digit()) {
                is_float = true;
                digits.push('.');
                self.bump();
                while let Some(c) = self.peek(0) {
                    if c.is_ascii_digit() {
                        digits.push(c);
                        self.bump();
                    } else if c == '_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            if matches!(self.peek(0), Some('e' | 'E'))
                && (self.peek(1).is_some_and(|c| c.is_ascii_digit())
                    || (matches!(self.peek(1), Some('+' | '-'))
                        && self.peek(2).is_some_and(|c| c.is_ascii_digit())))
            {
                is_float = true;
                digits.push('e');
                self.bump();
                if let Some(s @ ('+' | '-')) = self.peek(0) {
                    digits.push(s);
                    self.bump();
                }
                while let Some(c) = self.peek(0).filter(|c| c.is_ascii_digit()) {
                    digits.push(c);
                    self.bump();
                }
            }
        }
        if self
            .peek(0)
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            let s = self.pos();
            while self.peek(0).is_some_and(is_ident_char) {
                self.bump();
            }
            self.error(
                start,
                self.pos(),
                "invalid number literal",
                "unexpected characters after the number",
            );
            let _ = s;
        }
        if is_float {
            return Tok::Float(digits.parse().unwrap_or(0.0));
        }
        if digits.is_empty() {
            self.error(
                start,
                self.pos(),
                "number literal without digits",
                "expected digits",
            );
            return Tok::Int(0);
        }
        match u128::from_str_radix(&digits, radix) {
            Ok(n) => Tok::Int(n),
            Err(_) => {
                self.error(
                    start,
                    self.pos(),
                    "integer literal is too large",
                    "does not fit in 128 bits",
                );
                Tok::Int(0)
            }
        }
    }

    /// An identifier, possibly qualified: `A.B.x`, `A.B`, `A.+`.
    fn ident(&mut self, start: usize) -> Tok {
        let mut path = Vec::new();
        loop {
            let s = self.pos();
            while self.peek(0).is_some_and(is_ident_char) {
                self.bump();
            }
            let part = self.src[s..self.pos()].to_string();
            let upper = part.starts_with(|c: char| c.is_uppercase());
            if upper && self.peek(0) == Some('.') {
                match self.peek(1) {
                    Some(c) if c.is_alphabetic() || c == '_' => {
                        path.push(part);
                        self.bump();
                        continue;
                    }
                    Some(c) if is_symbol(c) && c != '.' => {
                        path.push(part);
                        self.bump();
                        let s = self.pos();
                        while self.peek(0).is_some_and(is_symbol) {
                            self.bump();
                        }
                        return Tok::Op(path, self.src[s..self.pos()].to_string());
                    }
                    _ => {}
                }
            }
            let _ = start;
            if path.is_empty() && part == "_" {
                return Tok::Underscore;
            }
            if path.is_empty()
                && let Some(k) = Kw::from_str(&part)
            {
                return Tok::Kw(k);
            }
            if self.v2
                && path.is_empty()
                && let Some(k) = Kw::from_str_v2(&part)
            {
                return Tok::Kw(k);
            }
            return if upper {
                Tok::UIdent(path, part)
            } else {
                Tok::LIdent(path, part)
            };
        }
    }

    /// One (possibly escaped) character of a char/string literal.
    fn escaped_char(&mut self, start: usize, quote: char) -> Option<char> {
        let c = self.bump()?;
        if c == '\n' {
            self.error(
                start,
                self.pos(),
                "unterminated literal",
                "literal starts here",
            );
            return None;
        }
        if c == quote && quote == '\'' {
            self.error(
                start,
                self.pos(),
                "empty character literal",
                "write a character between the quotes",
            );
            return None;
        }
        if c != '\\' {
            return Some(c);
        }
        let e = self.pos();
        let Some(k) = self.bump() else {
            self.error(
                start,
                self.pos(),
                "unterminated literal",
                "literal starts here",
            );
            return None;
        };
        let r = match k {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '0' => '\0',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            'x' => {
                let h: String = (0..2)
                    .filter_map(|_| {
                        self.peek(0).filter(|c| c.is_ascii_hexdigit()).inspect(|_| {
                            self.bump();
                        })
                    })
                    .collect();
                match u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    Some(c) if h.len() == 2 => c,
                    _ => {
                        self.error(
                            e - 1,
                            self.pos(),
                            "invalid `\\x` escape",
                            "expected two hex digits",
                        );
                        return None;
                    }
                }
            }
            'u' => {
                if self.peek(0) != Some('{') {
                    self.error(
                        e - 1,
                        self.pos(),
                        "invalid `\\u` escape",
                        "expected `\\u{...}`",
                    );
                    return None;
                }
                self.bump();
                let mut h = String::new();
                while let Some(c) = self.peek(0).filter(|c| c.is_ascii_hexdigit()) {
                    h.push(c);
                    self.bump();
                }
                let closed = self.peek(0) == Some('}');
                if closed {
                    self.bump();
                }
                match u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    Some(c) if closed && h.len() <= 6 => c,
                    _ => {
                        self.error(
                            e - 1,
                            self.pos(),
                            "invalid `\\u{...}` escape",
                            "not a Unicode scalar value",
                        );
                        return None;
                    }
                }
            }
            other => {
                self.error(
                    e - 1,
                    self.pos(),
                    format!("unknown escape `\\{other}`"),
                    "unknown escape",
                );
                return None;
            }
        };
        Some(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`Kw::ALL`] lists the keywords of both syntaxes, then the v2-only
    /// ones, each once; each one is a keyword of the syntaxes it belongs
    /// to and a name in the others (FEAT-0306). `keywords!` makes the
    /// variants, `Kw::ALL` and the lexer's tables from one table, so no
    /// keyword is missing from `Kw::ALL`.
    #[test]
    fn all_keywords_are_listed() {
        let first = |(toks, errs): (Vec<Token>, Vec<Diagnostic>)| {
            assert!(errs.is_empty());
            toks[0].tok.clone()
        };
        let mut words = std::collections::HashSet::new();
        let mut v2_only_seen = false;
        for &k in Kw::ALL {
            let word = k.name();
            assert!(words.insert(word), "`{word}` twice in Kw::ALL");
            let v2_only = Kw::from_str_v2(word) == Some(k);
            assert!(!v2_only_seen || v2_only, "`{word}` after the v2-only words");
            v2_only_seen |= v2_only;
            assert_eq!(Kw::from_str(word), (!v2_only).then_some(k), "{word}");
            assert_eq!(first(lex_v2(FileId(0), word)), Tok::Kw(k), "{word} (v2)");
            let legacy = first(lex(FileId(0), word));
            if v2_only {
                assert_eq!(legacy, Tok::LIdent(Vec::new(), word.into()), "{word}");
            } else {
                assert_eq!(legacy, Tok::Kw(k), "{word}");
            }
        }
        assert!(v2_only_seen);
        // Contextual words, and words kept for later, are names to the
        // lexer in both syntaxes.
        for word in [
            "type", "const", "packed", "link", "as", "test", "tests", "property",
        ] {
            assert_eq!(Kw::from_str(word), None, "{word}");
            assert_eq!(Kw::from_str_v2(word), None, "{word}");
            let name = Tok::LIdent(Vec::new(), word.into());
            assert_eq!(first(lex(FileId(0), word)), name, "{word}");
            assert_eq!(first(lex_v2(FileId(0), word)), name, "{word} (v2)");
        }
    }
}
