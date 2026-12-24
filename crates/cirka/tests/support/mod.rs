//! Shared by the `cirka lint` tests: a small JSON parser (the standard
//! library only), the records of `--error-format=json`, and the way an
//! agent applies all the edits of one output in one step (lint.md
//! section 7).

#![allow(dead_code)]

use cirka_testkit::{RunOutput, run_with_stdin};
use std::path::Path;
use std::process::Command;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Result<Json, String> {
        let mut p = Parser {
            b: text.as_bytes(),
            i: 0,
        };
        let v = p.value()?;
        p.ws();
        if p.i != p.b.len() {
            return Err(format!("trailing text at byte {}", p.i));
        }
        Ok(v)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn usize(&self) -> Option<usize> {
        match self {
            Json::Num(n) if *n >= 0.0 && n.fract() == 0.0 => Some(*n as usize),
            _ => None,
        }
    }

    pub fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(v) => v,
            _ => &[],
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), String> {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("expected `{}` at byte {}", c as char, self.i))
        }
    }

    fn word(&mut self, w: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(format!("unexpected text at byte {}", self.i))
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match self.b.get(self.i) {
            None => Err("unexpected end".to_string()),
            Some(b'n') => self.word("null", Json::Null),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err(format!("expected `,` or `]` at byte {}", self.i)),
                    }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(items));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.eat(b':')?;
                    items.push((k, self.value()?));
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(items));
                        }
                        _ => return Err(format!("expected `,` or `}}` at byte {}", self.i)),
                    }
                }
            }
            Some(_) => {
                let start = self.i;
                while self.i < self.b.len()
                    && matches!(
                        self.b[self.i],
                        b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'
                    )
                {
                    self.i += 1;
                }
                std::str::from_utf8(&self.b[start..self.i])
                    .ok()
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(Json::Num)
                    .ok_or_else(|| format!("bad value at byte {start}"))
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .b
            .get(self.i..self.i + 4)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or_else(|| format!("bad \\u escape at byte {}", self.i))?;
        self.i += 4;
        Ok(h)
    }

    fn string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return Err(format!("expected a string at byte {}", self.i));
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.i) else {
                return Err("unterminated string".to_string());
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else {
                        return Err("unterminated escape".to_string());
                    };
                    self.i += 1;
                    let ch = match e {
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
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                if !self.b[self.i..].starts_with(b"\\u") {
                                    return Err("lone surrogate".to_string());
                                }
                                self.i += 2;
                                let lo = self.hex4()?;
                                0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF)
                            } else {
                                hi
                            };
                            char::from_u32(cp).ok_or_else(|| "bad code point".to_string())?
                        }
                        _ => return Err(format!("bad escape at byte {}", self.i)),
                    };
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|e| e.to_string())
    }
}

/// An edit of a suggestion: replace the bytes `start..end` of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub file: String,
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// A diagnostic record of the JSON output.
#[derive(Clone, Debug)]
pub struct Diag {
    pub code: Option<String>,
    pub severity: String,
    pub message: String,
    /// The file and the bytes of the primary label.
    pub primary: Option<(String, usize, usize)>,
    pub line: usize,
    pub col: usize,
    pub notes: Vec<String>,
    pub edits: Vec<Edit>,
}

/// The records of the JSON lines on stderr: the diagnostics, and the
/// last record (`summary`: errors and warnings).
#[derive(Clone, Debug)]
pub struct Report {
    pub diags: Vec<Diag>,
    pub summary: Option<(usize, usize)>,
}

impl Report {
    pub fn parse(stderr: &str) -> Report {
        let mut diags = Vec::new();
        let mut summary = None;
        for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
            let v = Json::parse(line).unwrap_or_else(|e| panic!("{e}: {line}"));
            match v.get("type").and_then(Json::str) {
                Some("diagnostic") => diags.push(diag(&v)),
                Some("summary") => {
                    let n = |k: &str| v.get(k).and_then(Json::usize).unwrap();
                    summary = Some((n("errors"), n("warnings")));
                }
                other => panic!("unknown record {other:?}: {line}"),
            }
        }
        Report { diags, summary }
    }

    pub fn warnings(&self) -> Vec<&Diag> {
        self.diags
            .iter()
            .filter(|d| d.severity == "warning")
            .collect()
    }

    pub fn errors(&self) -> Vec<&Diag> {
        self.diags
            .iter()
            .filter(|d| d.severity != "warning" && d.severity != "note")
            .collect()
    }
}

fn diag(v: &Json) -> Diag {
    let s = |k: &str| v.get(k).and_then(Json::str).map(str::to_string);
    let primary = v
        .get("labels")
        .map_or(&[][..], Json::arr)
        .iter()
        .find(|l| matches!(l.get("primary"), Some(Json::Bool(true))));
    let at = |l: &Json, k: &str| l.get(k).and_then(Json::usize).unwrap();
    Diag {
        code: s("code"),
        severity: s("severity").unwrap(),
        message: s("message").unwrap(),
        primary: primary.map(|l| {
            (
                l.get("file").and_then(Json::str).unwrap().to_string(),
                at(l, "byte_start"),
                at(l, "byte_end"),
            )
        }),
        line: primary.map_or(0, |l| at(l, "line")),
        col: primary.map_or(0, |l| at(l, "col")),
        notes: v
            .get("notes")
            .map_or(&[][..], Json::arr)
            .iter()
            .filter_map(|n| n.str().map(str::to_string))
            .collect(),
        edits: v
            .get("suggestions")
            .map_or(&[][..], Json::arr)
            .iter()
            .map(|e| Edit {
                file: e.get("file").and_then(Json::str).unwrap().to_string(),
                start: at(e, "byte_start"),
                end: at(e, "byte_end"),
                replacement: e
                    .get("replacement")
                    .and_then(Json::str)
                    .unwrap()
                    .to_string(),
            })
            .collect(),
    }
}

/// Whether two edits touch: they share a byte, or one inserts where the
/// other starts.
fn touch(a: &Edit, b: &Edit) -> bool {
    a.start < b.end.max(b.start + 1) && b.start < a.end.max(a.start + 1)
}

/// Applies the edits of every warning of `file` to `src` in one pass, as
/// lint.md section 7 tells an agent to: a warning's edits go together; a
/// warning whose edits touch those of one taken before it (in the order of
/// the source) is left out; the edits apply from the end of the text to
/// its start, so that each one meets the bytes it was computed for.
pub fn apply_all(src: &str, file: &str, warnings: &[&Diag]) -> String {
    let mut fixes: Vec<&[Edit]> = warnings
        .iter()
        .filter(|d| !d.edits.is_empty() && d.edits.iter().all(|e| e.file == file))
        .map(|d| &d.edits[..])
        .collect();
    fixes.sort_by_key(|f| f.iter().map(|e| (e.start, e.end)).min());
    let mut taken: Vec<&Edit> = Vec::new();
    for f in fixes {
        if !f.iter().any(|e| taken.iter().any(|t| touch(e, t))) {
            taken.extend(f);
        }
    }
    taken.sort_by_key(|e| (e.start, e.end));
    let mut out = src.to_string();
    for e in taken.iter().rev() {
        out.replace_range(e.start..e.end, &e.replacement);
    }
    out
}

/// Runs `cirka lint ARGS` in `dir`.
pub fn lint_in(dir: &Path, args: &[&str]) -> RunOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("lint").args(args).current_dir(dir);
    run_with_stdin(cmd, None).unwrap()
}
