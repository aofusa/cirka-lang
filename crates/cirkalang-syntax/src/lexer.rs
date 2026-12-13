//! Lexical analysis (spec-v0.0.1.md §2).
//!
//! [`lex`] reads the legacy syntax and [`lex_v2`] the v2 syntax
//! (12-cirkalang.md §9.1, FEAT-0304), which differs only in that it
//! reserves more words ([`Kw::from_str_v2`]) and `===`, rejects tabs and
//! `ω` (E1001), and has no block comments `{- -}` (`{-1}` is a block).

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
/// error for the file) and each `ω` (read as `many`) are errors E1001.
pub fn lex_v2(file: FileId, src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
    let (toks, mut errs) = lex_with(file, src, true);
    // The tabs are reported before the other errors: keep the source order.
    errs.sort_by_key(|d| d.primary_span().map_or(0, |s| s.start));
    (toks, errs)
}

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
        let mut d = Diagnostic::error("tabs are not allowed in the v2 syntax")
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
                self.errs.push(
                    Diagnostic::error("`ω` is not part of the v2 syntax")
                        .with_code("E1001")
                        .with_label(Span::new(self.file, start as u32, self.pos() as u32), "`ω`")
                        .with_help("write `many` for the unrestricted multiplicity"),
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
