//! JSON (RFC 8259), written by hand with the standard library only: a
//! value, a parser that never panics, and a writer that escapes strings
//! as `cirka_diagnostics::json` does.
//!
//! The parser takes bytes, not text: a message with invalid UTF-8 is a
//! parse error, not a panic. It limits the size of its input
//! ([`MAX_SIZE`]) and the nesting of arrays and objects ([`MAX_DEPTH`]),
//! so that no input can exhaust the stack or the memory.

use cirka_diagnostics::json::escape_into;
use std::fmt;

/// The largest input the parser reads, in bytes.
pub const MAX_SIZE: usize = 64 << 20;

/// The deepest nesting of arrays and objects the parser reads.
pub const MAX_DEPTH: usize = 128;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// A number, as its text (a valid JSON number): an id is echoed
    /// exactly as the client wrote it.
    Number(String),
    String(String),
    Array(Vec<Value>),
    /// The members in their order (a repeated key is kept; [`Value::get`]
    /// finds the last one, as JavaScript does).
    Object(Vec<(String, Value)>),
}

impl Value {
    /// An object of the members `pairs`, in their order.
    pub fn object<'a>(pairs: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
        Value::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(ms) => ms.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// An integer (no fraction or exponent) that fits in an `i64`.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    /// A non-negative integer that fits in a `u32` (LSP's `uinteger`).
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Value::Number(n) => n.parse().ok(),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(xs) => Some(xs),
            _ => None,
        }
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Value::Object(_))
    }

    /// Appends the JSON text of the value to `out`, on one line. A
    /// [`Value::Number`] whose text is not a JSON number is written as
    /// `null`, so that the output is always valid JSON.
    pub fn write_to(&self, out: &mut String) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Number(n) if is_number(n.as_bytes()) => out.push_str(n),
            Value::Number(_) => out.push_str("null"),
            Value::String(s) => write_string(out, s),
            Value::Array(xs) => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    x.write_to(out);
                }
                out.push(']');
            }
            Value::Object(ms) => {
                out.push('{');
                for (i, (k, v)) in ms.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(out, k);
                    out.push(':');
                    v.write_to(out);
                }
                out.push('}');
            }
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::new();
        self.write_to(&mut s);
        f.write_str(&s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Number(n.to_string())
    }
}

impl From<u32> for Value {
    fn from(n: u32) -> Value {
        Value::Number(n.to_string())
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::String(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::String(s)
    }
}

impl From<Vec<Value>> for Value {
    fn from(xs: Vec<Value>) -> Value {
        Value::Array(xs)
    }
}

fn write_string(out: &mut String, s: &str) {
    out.push('"');
    escape_into(out, s);
    out.push('"');
}

/// Whether `b` is exactly one JSON number:
/// `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`.
fn is_number(b: &[u8]) -> bool {
    let mut p = Parser::new(b);
    p.number().is_ok() && p.i == b.len()
}

/// Why a text is not JSON, and where (a byte offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for ParseError {}

/// Parses one JSON value, with optional white space around it (and an
/// optional UTF-8 byte order mark before it).
pub fn parse(input: &[u8]) -> Result<Value, ParseError> {
    if input.len() > MAX_SIZE {
        return Err(ParseError {
            offset: 0,
            message: format!("the input is larger than {MAX_SIZE} bytes"),
        });
    }
    let input = input.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(input);
    let mut p = Parser::new(input);
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != input.len() {
        return Err(p.err("unexpected text after the value"));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn new(b: &'a [u8]) -> Parser<'a> {
        Parser { b, i: 0, depth: 0 }
    }

    fn err(&self, message: &str) -> ParseError {
        ParseError {
            offset: self.i,
            message: message.to_string(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn value(&mut self) -> Result<Value, ParseError> {
        match self.peek() {
            None => Err(self.err("unexpected end of the input")),
            Some(b'n') => self.literal(b"null", Value::Null),
            Some(b't') => self.literal(b"true", Value::Bool(true)),
            Some(b'f') => self.literal(b"false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(),
            Some(b'{') => self.object(),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.err("unexpected character")),
        }
    }

    fn literal(&mut self, word: &[u8], v: Value) -> Result<Value, ParseError> {
        if self.b[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(self.err("unexpected word"))
        }
    }

    /// One level deeper into an array or an object.
    fn enter(&mut self) -> Result<(), ParseError> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err("arrays and objects are nested too deeply"));
        }
        self.depth += 1;
        Ok(())
    }

    fn array(&mut self) -> Result<Value, ParseError> {
        self.enter()?;
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.ws();
            items.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(self.err("expected `,` or `]`")),
            }
        }
        self.depth -= 1;
        Ok(Value::Array(items))
    }

    fn object(&mut self) -> Result<Value, ParseError> {
        self.enter()?;
        self.i += 1;
        let mut members = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            self.depth -= 1;
            return Ok(Value::Object(members));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected a string (the name of a member)"));
            }
            let k = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected `:`"));
            }
            self.i += 1;
            self.ws();
            let v = self.value()?;
            members.push((k, v));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                _ => return Err(self.err("expected `,` or `}`")),
            }
        }
        self.depth -= 1;
        Ok(Value::Object(members))
    }

    fn digits(&mut self) {
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
    }

    fn number(&mut self) -> Result<Value, ParseError> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.err("expected a digit")),
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected a digit after `.`"));
            }
            self.digits();
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("expected a digit in the exponent"));
            }
            self.digits();
        }
        // Only ASCII bytes were taken.
        let text = String::from_utf8_lossy(&self.b[start..self.i]).into_owned();
        Ok(Value::Number(text))
    }

    fn string(&mut self) -> Result<String, ParseError> {
        let start = self.i;
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(ParseError {
                    offset: start,
                    message: "unterminated string".to_string(),
                });
            };
            match c {
                b'"' => {
                    self.i += 1;
                    break;
                }
                b'\\' => {
                    self.i += 1;
                    self.escape(&mut out)?;
                }
                0x00..=0x1f => return Err(self.err("control character in a string")),
                _ => {
                    out.push(c);
                    self.i += 1;
                }
            }
        }
        String::from_utf8(out).map_err(|_| ParseError {
            offset: start,
            message: "invalid UTF-8 in a string".to_string(),
        })
    }

    /// The escape after a `\` (taken). A surrogate that is not half of a
    /// pair becomes U+FFFD: a string holds Unicode scalar values only.
    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), ParseError> {
        let Some(e) = self.peek() else {
            return Err(self.err("unterminated escape"));
        };
        self.i += 1;
        let c = match e {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let hi = self.hex4()?;
                if (0xD800..0xDC00).contains(&hi) {
                    self.low_surrogate(hi)?
                } else {
                    char::from_u32(hi).unwrap_or('\u{FFFD}')
                }
            }
            _ => {
                self.i -= 1;
                return Err(self.err("unknown escape"));
            }
        };
        let mut buf = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        Ok(())
    }

    /// The character of the high surrogate `hi` and the `\uDC00`..`\uDFFF`
    /// after it; U+FFFD when no low surrogate follows (what follows is
    /// then read on its own).
    fn low_surrogate(&mut self, hi: u32) -> Result<char, ParseError> {
        if !self.b[self.i..].starts_with(b"\\u") {
            return Ok('\u{FFFD}');
        }
        let back = self.i;
        self.i += 2;
        let lo = self.hex4()?;
        if !(0xDC00..0xE000).contains(&lo) {
            self.i = back;
            return Ok('\u{FFFD}');
        }
        Ok(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{FFFD}'))
    }

    fn hex4(&mut self) -> Result<u32, ParseError> {
        let mut v = 0u32;
        for _ in 0..4 {
            let d = match self.peek() {
                Some(c @ b'0'..=b'9') => c - b'0',
                Some(c @ b'a'..=b'f') => c - b'a' + 10,
                Some(c @ b'A'..=b'F') => c - b'A' + 10,
                _ => return Err(self.err("expected four hexadecimal digits after `\\u`")),
            };
            v = v * 16 + u32::from(d);
            self.i += 1;
        }
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Value {
        parse(s.as_bytes()).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    fn bad(b: &[u8]) -> ParseError {
        match parse(b) {
            Ok(v) => panic!("{:?} parsed as {v}", String::from_utf8_lossy(b)),
            Err(e) => e,
        }
    }

    #[test]
    fn parses_every_kind_of_value() {
        assert_eq!(p("null"), Value::Null);
        assert_eq!(p(" true "), Value::Bool(true));
        assert_eq!(p("false"), Value::Bool(false));
        assert_eq!(p("-12.5e+3"), Value::Number("-12.5e+3".into()));
        assert_eq!(p("0"), Value::Number("0".into()));
        assert_eq!(p("\"a\\\"b\""), Value::String("a\"b".into()));
        assert_eq!(p("[]"), Value::Array(vec![]));
        assert_eq!(p("{}"), Value::Object(vec![]));
        let v = p("{\"a\": [1, {\"b\": null}], \"c\": \"d\"}");
        assert_eq!(v.get("c").and_then(Value::as_str), Some("d"));
        let a = v.get("a").and_then(Value::as_array).unwrap();
        assert_eq!(a[0].as_i64(), Some(1));
        assert_eq!(a[1].get("b"), Some(&Value::Null));
        // A byte order mark is skipped.
        assert_eq!(parse(b"\xEF\xBB\xBF1").unwrap().as_u32(), Some(1));
    }

    #[test]
    fn reads_escapes_and_surrogates() {
        assert_eq!(
            p(r#""\b\f\n\r\t\/\\\u0041\u00e9\u3042""#),
            Value::String("\u{8}\u{c}\n\r\t/\\Aéあ".into())
        );
        // A pair makes one character; a lone half is U+FFFD.
        assert_eq!(p(r#""\ud834\udd1e""#), Value::String("𝄞".into()));
        assert_eq!(p(r#""\ud834x""#), Value::String("\u{FFFD}x".into()));
        assert_eq!(p(r#""\udd1e""#), Value::String("\u{FFFD}".into()));
        assert_eq!(p(r#""\ud834\u0041""#), Value::String("\u{FFFD}A".into()));
        // UTF-8 as it is.
        assert_eq!(p("\"あ𝄞\""), Value::String("あ𝄞".into()));
    }

    #[test]
    fn numbers_follow_the_grammar() {
        for ok in ["0", "-0", "1", "123", "1.5", "1e5", "1E-5", "-0.0e+0"] {
            assert_eq!(p(ok), Value::Number(ok.into()), "{ok}");
        }
        for b in [
            "01", "-", "+1", "1.", ".5", "1e", "1e+", "0x1", "--1", "1.e3",
        ] {
            bad(b.as_bytes());
        }
        assert_eq!(p("9223372036854775807").as_i64(), Some(i64::MAX));
        assert_eq!(p("9223372036854775808").as_i64(), None);
        assert_eq!(p("1.0").as_i64(), None);
        assert_eq!(p("-1").as_u32(), None);
        assert_eq!(p("4294967296").as_u32(), None);
    }

    #[test]
    fn rejects_invalid_input_with_an_offset() {
        assert_eq!(bad(b"").message, "unexpected end of the input");
        assert_eq!(bad(b"[1,]").offset, 3);
        assert_eq!(bad(b"{\"a\" 1}").message, "expected `:`");
        assert_eq!(bad(b"{1:2}").offset, 1);
        assert_eq!(bad(b"[1 2]").message, "expected `,` or `]`");
        assert_eq!(bad(b"nul").message, "unexpected word");
        assert_eq!(bad(b"1 2").message, "unexpected text after the value");
        assert_eq!(bad(b"\"abc").message, "unterminated string");
        assert_eq!(bad(b"\"a\nb\"").message, "control character in a string");
        assert_eq!(bad(b"\"\\x\"").message, "unknown escape");
        assert_eq!(bad(b"\"\\u12\"").offset, 5);
        assert_eq!(bad(b"\"\\").message, "unterminated escape");
        assert_eq!(bad(b"'a'").message, "unexpected character");
        assert_eq!(bad(b"[1,2").message, "expected `,` or `]`");
        assert_eq!(bad(b"{\"a\":1").message, "expected `,` or `}`");
    }

    #[test]
    fn invalid_utf8_is_an_error() {
        assert_eq!(bad(b"\"\xff\"").message, "invalid UTF-8 in a string");
        assert_eq!(bad(b"\"\xe3\x81\"").message, "invalid UTF-8 in a string");
        assert_eq!(bad(b"\xff").message, "unexpected character");
        assert_eq!(bad(b"{\"a\xc0\":1}").message, "invalid UTF-8 in a string");
    }

    #[test]
    fn limits_the_depth_and_the_size() {
        let ok = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        p(&ok);
        let deep = format!("{}{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
        assert_eq!(bad(deep.as_bytes()).offset, MAX_DEPTH);
        // Far deeper than the stack would allow: still an error.
        let deeper = "{\"a\":".repeat(1_000_000);
        assert!(bad(deeper.as_bytes()).message.contains("nested too deeply"));
        let big = vec![b' '; MAX_SIZE + 1];
        assert!(bad(&big).message.contains("larger than"));
    }

    /// Every prefix of a valid message, and every byte changed, gives a
    /// value or an error, never a panic.
    #[test]
    fn never_panics_on_truncated_or_corrupted_input() {
        let msg = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"m\",\"params\":\
                   {\"a\":[1,-2.5e3,true,false,null,\"\\u00e9\\ud834\\udd1e あ\"]}}";
        let b = msg.as_bytes();
        for n in 0..=b.len() {
            let _ = parse(&b[..n]);
        }
        for i in 0..b.len() {
            for x in [0u8, b'"', b'\\', b'{', b']', 0x80, 0xff] {
                let mut c = b.to_vec();
                c[i] = x;
                let _ = parse(&c);
            }
        }
    }

    #[test]
    fn writes_compact_json_that_parses_back() {
        let v = Value::object([
            ("s", Value::from("a\"b\\c\n\u{1}あ")),
            ("n", Value::from(-3i64)),
            ("u", Value::from(7u32)),
            ("b", Value::from(true)),
            ("z", Value::Null),
            (
                "a",
                Value::from(vec![Value::from(1u32), Value::Object(vec![])]),
            ),
        ]);
        let text = v.to_string();
        assert_eq!(
            text,
            "{\"s\":\"a\\\"b\\\\c\\n\\u0001あ\",\"n\":-3,\"u\":7,\"b\":true,\"z\":null,\"a\":[1,{}]}"
        );
        assert_eq!(parse(text.as_bytes()).unwrap(), v);
        // A number that is not one is written as null.
        assert_eq!(Value::Number("1x".into()).to_string(), "null");
        assert_eq!(Value::Number(String::new()).to_string(), "null");
    }

    #[test]
    fn get_finds_the_last_of_repeated_keys() {
        let v = p("{\"a\":1,\"a\":2}");
        assert_eq!(v.get("a").and_then(Value::as_i64), Some(2));
        assert_eq!(v.get("b"), None);
        assert_eq!(p("[1]").get("a"), None);
    }
}
