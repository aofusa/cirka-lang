//! A strict JSON parser (RFC 8259) and the checks of the machine-readable
//! diagnostics (`--error-format=json`, FEAT-0306): every record is valid
//! JSON and has every field of its schema, with the types and positions
//! of the human output. Test code only: no external crate.

use cirka_diagnostics::json::{diagnostic_json, summary_json};
use cirka_diagnostics::{Diagnostic, FileId, Severity, SourceMap, Span, Style, render};
use std::path::Path;

/// Reads a file that a record names.
pub type Read<'a> = &'a dyn Fn(&str) -> Option<String>;

/// Reads the files that records name relative to `dir` (as the compiler
/// named them: relative to the directory it ran in, or absolute).
pub fn read_in(dir: &Path) -> impl Fn(&str) -> Option<String> + '_ {
    move |file| std::fs::read_to_string(dir.join(file)).ok()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The text of the number as written.
    Num(String),
    Str(String),
    Arr(Vec<Value>),
    /// The members in their order.
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(ms) => ms.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// An unsigned integer (no sign, fraction or exponent).
    pub fn uint(&self) -> Option<u64> {
        match self {
            Value::Num(n) if n.bytes().all(|b| b.is_ascii_digit()) => n.parse().ok(),
            _ => None,
        }
    }

    pub fn arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(xs) => Some(xs),
            _ => None,
        }
    }

    fn keys(&self) -> Vec<&str> {
        match self {
            Value::Obj(ms) => ms.iter().map(|(k, _)| k.as_str()).collect(),
            _ => Vec::new(),
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

/// Parses one JSON text (surrounded by optional whitespace).
pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser {
        s: text.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(format!("trailing text at byte {}", p.i));
    }
    Ok(v)
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self
            .s
            .get(self.i)
            .is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.i += 1;
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    fn eat(&mut self, lit: &str) -> bool {
        if self.s[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: u32) -> Result<Value, String> {
        if depth > 64 {
            return self.err("nested too deeply");
        }
        match self.s.get(self.i) {
            None => self.err("end of input"),
            Some(b'{') => {
                self.i += 1;
                let mut ms: Vec<(String, Value)> = Vec::new();
                self.ws();
                if self.eat("}") {
                    return Ok(Value::Obj(ms));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    if ms.iter().any(|(x, _)| *x == k) {
                        return self.err(&format!("duplicate key `{k}`"));
                    }
                    self.ws();
                    if !self.eat(":") {
                        return self.err("expected `:`");
                    }
                    self.ws();
                    let v = self.value(depth + 1)?;
                    ms.push((k, v));
                    self.ws();
                    if self.eat("}") {
                        return Ok(Value::Obj(ms));
                    }
                    if !self.eat(",") {
                        return self.err("expected `,` or `}`");
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut xs = Vec::new();
                self.ws();
                if self.eat("]") {
                    return Ok(Value::Arr(xs));
                }
                loop {
                    self.ws();
                    xs.push(self.value(depth + 1)?);
                    self.ws();
                    if self.eat("]") {
                        return Ok(Value::Arr(xs));
                    }
                    if !self.eat(",") {
                        return self.err("expected `,` or `]`");
                    }
                }
            }
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') if self.eat("true") => Ok(Value::Bool(true)),
            Some(b'f') if self.eat("false") => Ok(Value::Bool(false)),
            Some(b'n') if self.eat("null") => Ok(Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => self.err("expected a value"),
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
        self.i - start
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.i;
        self.eat("-");
        match self.s.get(self.i) {
            Some(b'0') => self.i += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return self.err("expected a digit"),
        }
        if self.eat(".") && self.digits() == 0 {
            return self.err("expected a digit after `.`");
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                return self.err("expected a digit in the exponent");
            }
        }
        Ok(Value::Num(
            String::from_utf8(self.s[start..self.i].to_vec()).unwrap(),
        ))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).ok_or("short `\\u` escape")?;
        let h = std::str::from_utf8(h).map_err(|e| e.to_string())?;
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return self.err("bad `\\u` escape");
        }
        self.i += 4;
        Ok(u32::from_str_radix(h, 16).unwrap())
    }

    fn string(&mut self) -> Result<String, String> {
        if !self.eat("\"") {
            return self.err("expected a string");
        }
        let mut out = Vec::new();
        loop {
            let Some(&b) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match b {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b if b < 0x20 => return self.err("raw control character in a string"),
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else {
                        return self.err("unterminated escape");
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
                            let code = if (0xD800..0xDC00).contains(&hi) {
                                if !self.eat("\\u") {
                                    return self.err("lone high surrogate");
                                }
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return self.err("bad low surrogate");
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                hi
                            };
                            match char::from_u32(code) {
                                Some(c) => c,
                                None => return self.err("lone surrogate"),
                            }
                        }
                        _ => return self.err("unknown escape"),
                    };
                    let mut buf = [0; 4];
                    out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                }
                b => out.push(b),
            }
        }
    }
}

const POSITION: [&str; 7] = [
    "file",
    "line",
    "col",
    "end_line",
    "end_col",
    "byte_start",
    "byte_end",
];

/// Checks the fields of a position (`labels`, `suggestions`) and returns
/// the file and the byte range.
fn check_position(v: &Value, last: &[&str]) -> Result<(String, u64, u64), String> {
    let mut want: Vec<&str> = POSITION.to_vec();
    want.extend(last);
    if v.keys() != want {
        return Err(format!("fields {:?}, expected {want:?}", v.keys()));
    }
    let file = v
        .get("file")
        .and_then(Value::str)
        .ok_or("`file` is not a string")?;
    let mut n = [0u64; 6];
    for (i, k) in POSITION[1..].iter().enumerate() {
        n[i] = v
            .get(k)
            .and_then(Value::uint)
            .ok_or(format!("`{k}` is not an unsigned integer"))?;
    }
    let [line, col, end_line, end_col, start, end] = n;
    if line == 0 || col == 0 || end_line == 0 || end_col == 0 {
        return Err("lines and columns start at 1".into());
    }
    if (end_line, end_col) < (line, col) || end < start {
        return Err("a position ends before it starts".into());
    }
    Ok((file.to_string(), start, end))
}

/// Checks one record of type `diagnostic`: exactly the fields of the
/// schema, in order, with their types.
pub fn check_diagnostic(v: &Value) -> Result<(), String> {
    let want = [
        "type",
        "code",
        "severity",
        "message",
        "labels",
        "notes",
        "help",
        "suggestions",
    ];
    if v.keys() != want {
        return Err(format!("fields {:?}, expected {want:?}", v.keys()));
    }
    if v.get("type").and_then(Value::str) != Some("diagnostic") {
        return Err("`type` is not `diagnostic`".into());
    }
    match v.get("code") {
        Some(Value::Null | Value::Str(_)) => {}
        _ => return Err("`code` is neither a string nor null".into()),
    }
    let sev = v.get("severity").and_then(Value::str).unwrap_or("");
    if !["error", "warning", "note", "ice"].contains(&sev) {
        return Err(format!("unknown severity `{sev}`"));
    }
    v.get("message")
        .and_then(Value::str)
        .ok_or("`message` is not a string")?;
    for l in v
        .get("labels")
        .and_then(Value::arr)
        .ok_or("`labels` is not an array")?
    {
        check_position(l, &["message", "primary"])?;
        l.get("message")
            .and_then(Value::str)
            .ok_or("a label's `message` is not a string")?;
        if !matches!(l.get("primary"), Some(Value::Bool(_))) {
            return Err("`primary` is not a boolean".into());
        }
    }
    for k in ["notes", "help"] {
        let xs = v
            .get(k)
            .and_then(Value::arr)
            .ok_or(format!("`{k}` is not an array"))?;
        if !xs.iter().all(|x| x.str().is_some()) {
            return Err(format!("`{k}` has a value that is not a string"));
        }
    }
    for s in v
        .get("suggestions")
        .and_then(Value::arr)
        .ok_or("`suggestions` is not an array")?
    {
        check_position(s, &["replacement"])?;
        s.get("replacement")
            .and_then(Value::str)
            .ok_or("`replacement` is not a string")?;
    }
    Ok(())
}

/// Checks the JSON lines that a compiler wrote to stderr: each is a valid
/// record; exactly one `summary`, which counts the errors and warnings
/// before it. After it come only the lines of a program that ran
/// (`program_ran`), which are not checked. Returns the records.
pub fn check_stream(stderr: &str, program_ran: bool) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut summary = None;
    for (i, line) in stderr.lines().enumerate() {
        if summary.is_some() {
            if program_ran {
                break;
            }
            return Err(format!("line {} after the summary: {line}", i + 1));
        }
        let v = parse(line).map_err(|e| format!("line {}: {e}: {line}", i + 1))?;
        match v.get("type").and_then(Value::str) {
            Some("diagnostic") => {
                check_diagnostic(&v).map_err(|e| format!("line {}: {e}: {line}", i + 1))?
            }
            Some("timing") => {
                if v.keys() != ["type", "stage", "seconds"]
                    || v.get("stage").and_then(Value::str).is_none()
                    || !matches!(v.get("seconds"), Some(Value::Num(_)))
                {
                    return Err(format!("line {}: bad timing record: {line}", i + 1));
                }
            }
            Some("summary") => {
                if v.keys() != ["type", "errors", "warnings"] {
                    return Err(format!("line {}: bad summary: {line}", i + 1));
                }
                let count = |sevs: &[&str]| {
                    out.iter()
                        .filter(|r: &&Value| {
                            sevs.contains(&r.get("severity").and_then(Value::str).unwrap_or(""))
                        })
                        .count() as u64
                };
                let errors = v.get("errors").and_then(Value::uint);
                let warnings = v.get("warnings").and_then(Value::uint);
                if errors != Some(count(&["error", "ice"])) || warnings != Some(count(&["warning"]))
                {
                    return Err(format!("the summary does not count the records: {line}"));
                }
                summary = Some(v.clone());
            }
            t => return Err(format!("line {}: unknown record type {t:?}", i + 1)),
        }
        out.push(v);
    }
    if summary.is_none() {
        return Err("no summary".into());
    }
    Ok(out)
}

/// 1-based line and column (in scalar values) of byte `pos` of `text`,
/// computed independently of `cirka-diagnostics`.
fn line_col(text: &str, pos: usize) -> (u64, u64) {
    let before = &text[..pos];
    let line = before.matches('\n').count() as u64 + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].chars().count() as u64 + 1)
}

/// Checks the positions of the labels and suggestions of `records`
/// against the files they name: the line and column of each end are those
/// of its byte offset.
pub fn check_positions(records: &[Value], read: Read) -> Result<(), String> {
    for r in records {
        let items = ["labels", "suggestions"]
            .into_iter()
            .flat_map(|k| r.get(k).and_then(Value::arr).unwrap_or(&[]));
        for l in items {
            let file = l.get("file").and_then(Value::str).unwrap_or("");
            let text = read(file).ok_or(format!("cannot read {file}"))?;
            let n = |k: &str| l.get(k).and_then(Value::uint).unwrap_or(0);
            let (s, e) = (n("byte_start") as usize, n("byte_end") as usize);
            if e > text.len() || !text.is_char_boundary(s) || !text.is_char_boundary(e) {
                return Err(format!("{file}: bad byte range {s}..{e}"));
            }
            if line_col(&text, s) != (n("line"), n("col"))
                || line_col(&text, e) != (n("end_line"), n("end_col"))
            {
                return Err(format!(
                    "{file}: {s}..{e} is not at {}:{}..{}:{}",
                    n("line"),
                    n("col"),
                    n("end_line"),
                    n("end_col")
                ));
            }
        }
    }
    Ok(())
}

/// Renders the diagnostic records as the human output (`Style::Plain`),
/// from the JSON alone and the files it names: when it equals what the
/// compiler wrote for people, the JSON holds everything they are shown.
pub fn render_records(records: &[Value], read: Read) -> String {
    let mut sm = SourceMap::new();
    let mut files: Vec<(String, FileId)> = Vec::new();
    let mut out = String::new();
    for r in records {
        if r.get("type").and_then(Value::str) != Some("diagnostic") {
            continue;
        }
        let severity = match r.get("severity").and_then(Value::str) {
            Some("ice") => Severity::Bug,
            Some("warning") => Severity::Warning,
            Some("note") => Severity::Note,
            _ => Severity::Error,
        };
        let s = |v: &Value| v.str().unwrap_or("").to_string();
        let mut d = Diagnostic::new(severity, s(r.get("message").unwrap()));
        d.code = r.get("code").and_then(Value::str).map(String::from);
        for l in r.get("labels").and_then(Value::arr).unwrap_or(&[]) {
            let file = s(l.get("file").unwrap());
            let id = match files.iter().find(|(f, _)| *f == file) {
                Some((_, id)) => *id,
                None => {
                    let id = sm.add(file.clone(), read(&file).unwrap_or_default());
                    files.push((file, id));
                    id
                }
            };
            let n = |k: &str| l.get(k).and_then(Value::uint).unwrap_or(0) as u32;
            let span = Span::new(id, n("byte_start"), n("byte_end"));
            let message = s(l.get("message").unwrap());
            d = if l.get("primary") == Some(&Value::Bool(true)) {
                d.with_label(span, message)
            } else {
                d.with_secondary(span, message)
            };
        }
        for k in ["notes", "help"] {
            let xs: Vec<String> = r
                .get(k)
                .and_then(Value::arr)
                .unwrap_or(&[])
                .iter()
                .map(s)
                .collect();
            match k {
                "notes" => d.notes = xs,
                _ => d.help = xs,
            }
        }
        out.push_str(&render(&d, &sm, Style::Plain));
    }
    out
}

/// The text of the file named `name` in `sm`.
pub fn text_in(sm: &SourceMap, name: &str) -> Option<String> {
    (0..)
        .map(FileId)
        .map_while(|id| sm.get(id))
        .find(|f| f.name == name)
        .map(|f| f.text.clone())
}

/// Checks the JSON of diagnostics that a compiler reported in the
/// process (FEAT-0306): each record is valid and has every field, the
/// positions are those of the byte offsets, and the records hold all of
/// the human output (rendering them gives `render`).
pub fn check_in_process(ds: &[Diagnostic], sm: &SourceMap) -> Result<(), String> {
    let errors = ds.iter().filter(|d| d.is_error()).count();
    let warnings = ds
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let mut stream: String = ds.iter().map(|d| diagnostic_json(d, sm) + "\n").collect();
    stream.push_str(&summary_json(errors, warnings));
    let records = check_stream(&stream, false)?;
    let read = |name: &str| text_in(sm, name);
    check_positions(&records, &read)?;
    let human: String = ds.iter().map(|d| render(d, sm, Style::Plain)).collect();
    let back = render_records(&records, &read);
    if back != human {
        return Err(format!(
            "the JSON does not hold the human output:\n{}",
            cirka_testkit::line_diff(&human, &back)
        ));
    }
    Ok(())
}

/// Checks what a compiler run with `--error-format=json` wrote to stderr
/// against what the same run without it wrote (`human`): the records are
/// valid (see [`check_stream`]) and hold the human output. The files are
/// read with `read`.
pub fn check_against_human(json: &str, human: &str, read: Read) -> Result<Vec<Value>, String> {
    let records = check_stream(json, false)?;
    check_positions(&records, read)?;
    let back = render_records(&records, read);
    if back != human {
        return Err(format!(
            "the JSON does not hold the human output:\n{}",
            cirka_testkit::line_diff(human, &back)
        ));
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strict_json() {
        assert_eq!(
            parse(" {\"a\":[1,-0.5e+3,true,null,\"x\\u00e9\\ud83d\\ude00\\n\"]} ").unwrap(),
            Value::Obj(vec![(
                "a".into(),
                Value::Arr(vec![
                    Value::Num("1".into()),
                    Value::Num("-0.5e+3".into()),
                    Value::Bool(true),
                    Value::Null,
                    Value::Str("xé😀\n".into()),
                ])
            )])
        );
        for bad in [
            "{\"a\":1,}",
            "[1,]",
            "01",
            "1.",
            "\"a\tb\"",
            "\"\\ud83d\"",
            "{\"a\":1,\"a\":2}",
            "{} x",
            "'a'",
            "\"\\x41\"",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn checks_the_schema() {
        let ok = "{\"type\":\"diagnostic\",\"code\":null,\"severity\":\"ice\",\"message\":\"m\",\
                  \"labels\":[],\"notes\":[],\"help\":[],\"suggestions\":[]}";
        check_diagnostic(&parse(ok).unwrap()).unwrap();
        let missing = ok.replace(",\"suggestions\":[]", "");
        assert!(check_diagnostic(&parse(&missing).unwrap()).is_err());
        let bad_sev = ok.replace("\"ice\"", "\"fatal\"");
        assert!(check_diagnostic(&parse(&bad_sev).unwrap()).is_err());
        let stream = format!("{ok}\n{{\"type\":\"summary\",\"errors\":1,\"warnings\":0}}\n");
        assert_eq!(check_stream(&stream, false).unwrap().len(), 2);
        let wrong = format!("{ok}\n{{\"type\":\"summary\",\"errors\":0,\"warnings\":0}}\n");
        assert!(check_stream(&wrong, false).is_err());
        assert!(check_stream(ok, false).is_err());
        assert!(check_stream(&format!("{stream}program output\n"), false).is_err());
        assert!(check_stream(&format!("{stream}program output\n"), true).is_ok());
        assert_eq!(line_col("a\nあb", 5), (2, 2));
    }

    #[test]
    fn checks_diagnostics_of_the_process() {
        let mut sm = SourceMap::new();
        let f = sm.add("a.cirka", "fn f(x : Int) -> Int { y }\n");
        let d = Diagnostic::error("`y` is not defined")
            .with_code("E1101")
            .with_label(Span::new(f, 23, 24), "not in scope")
            .with_secondary(Span::new(f, 5, 6), "")
            .with_note("n")
            .with_help("did you mean `x`?")
            .with_suggestion(Span::new(f, 23, 24), "x");
        let w = Diagnostic::warning("w").with_label(Span::DUMMY, "");
        check_in_process(&[d.clone(), w], &sm).unwrap();
        let records = check_stream(
            &format!("{}\n{}\n", diagnostic_json(&d, &sm), summary_json(1, 0)),
            false,
        )
        .unwrap();
        let read = |name: &str| text_in(&sm, name);
        assert_eq!(
            render_records(&records, &read),
            render(&d, &sm, Style::Plain)
        );
    }
}
