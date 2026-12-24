//! Machine-readable diagnostics (`--error-format=json`, FEAT-0306,
//! ADR-161): JSON Lines on stderr, one object per line, written by hand
//! (no external crate).
//!
//! ```text
//! {"type":"diagnostic","code":"E1101"|null,"severity":"error"|"warning"|"note"|"ice",
//!  "message":…,"labels":[{"file":…,"line":n,"col":n,"end_line":n,"end_col":n,
//!  "byte_start":n,"byte_end":n,"message":…,"primary":bool}],"notes":[…],"help":[…],
//!  "suggestions":[{"file":…,"line":n,…,"byte_end":n,"replacement":…}]}
//! {"type":"timing","stage":…,"seconds":x}      (--time-passes)
//! {"type":"summary","errors":n,"warnings":n}   (once, the last record of a compile)
//! ```
//!
//! Positions are those of the human output (`-->`): lines and columns
//! start at 1, a column counts Unicode scalar values (a tab is one), and
//! the end is exclusive. `byte_start`/`byte_end` are the offsets of the
//! span in the file's text. Keys are only ever added, never renamed or
//! retyped: readers ignore keys and record types they do not know.

use crate::{Diagnostic, Severity, SourceMap, Span, Style, render};
use std::fmt::Write as _;

/// The format of the diagnostics on stderr.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ErrorFormat {
    /// Text for people (`render`), the default.
    #[default]
    Human,
    /// JSON Lines for programs.
    Json,
}

impl ErrorFormat {
    /// The value of `--error-format=`: `human` or `json`.
    pub fn from_name(s: &str) -> Option<ErrorFormat> {
        match s {
            "human" => Some(ErrorFormat::Human),
            "json" => Some(ErrorFormat::Json),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ErrorFormat::Human => "human",
            ErrorFormat::Json => "json",
        }
    }
}

/// The format of the diagnostics that the arguments `argv` ask for, read
/// before they are parsed (so that a usage error is reported in it too):
/// the last valid `--error-format=` before `--` (after it, the arguments
/// are a program's).
pub fn error_format_in(argv: &[String]) -> ErrorFormat {
    argv.iter()
        .take_while(|a| *a != "--")
        .filter_map(|a| a.strip_prefix("--error-format="))
        .filter_map(ErrorFormat::from_name)
        .last()
        .unwrap_or_default()
}

/// The usage error for an unknown value `v` of `--error-format=`.
pub fn unknown_format(v: &str) -> String {
    format!("unknown error format `{v}` (expected `human` or `json`)")
}

/// Appends the body of a JSON string for `s` (RFC 8259): `"` and `\`
/// escaped, the control characters U+0000..U+001F as `\b`, `\f`, `\n`,
/// `\r`, `\t` or `\u00XX`; everything else (DEL, U+2028, non-ASCII) as it
/// is in UTF-8.
pub fn escape_into(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
}

fn string(out: &mut String, s: &str) {
    out.push('"');
    escape_into(out, s);
    out.push('"');
}

fn strings(out: &mut String, xs: &[String]) {
    out.push('[');
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        string(out, x);
    }
    out.push(']');
}

/// The name of a severity in JSON: an internal compiler error is `ice`.
pub fn severity_name(s: Severity) -> &'static str {
    match s {
        Severity::Bug => "ice",
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    }
}

/// The position fields of `span` (`"file":…,"line":…,…,"byte_end":…`),
/// or `None` when the span has no file in `sm` (a dummy span).
fn position(out: &mut String, sm: &SourceMap, span: Span) -> bool {
    if span.is_dummy() {
        return false;
    }
    let Some(f) = sm.get(span.file) else {
        return false;
    };
    // Clamped to the text and to character boundaries, as `line_col`
    // clamps: the offsets are those of the line and column.
    let at = |pos: u32| {
        let mut p = (pos as usize).min(f.text.len());
        while !f.text.is_char_boundary(p) {
            p -= 1;
        }
        p as u32
    };
    let start = at(span.start);
    let end = at(span.end).max(start);
    let (line, col) = f.line_col(start);
    let (end_line, end_col) = f.line_col(end);
    out.push_str("\"file\":");
    string(out, &f.name);
    let _ = write!(
        out,
        ",\"line\":{line},\"col\":{col},\"end_line\":{end_line},\"end_col\":{end_col},\
         \"byte_start\":{start},\"byte_end\":{end}"
    );
    true
}

/// One diagnostic as a JSON object on one line (no newline). Labels and
/// suggestions whose span has no file in `sm` are left out, as `render`
/// leaves them out.
pub fn diagnostic_json(d: &Diagnostic, sm: &SourceMap) -> String {
    let mut out = String::with_capacity(256);
    out.push_str("{\"type\":\"diagnostic\",\"code\":");
    match &d.code {
        Some(c) => string(&mut out, c),
        None => out.push_str("null"),
    }
    out.push_str(",\"severity\":");
    string(&mut out, severity_name(d.severity));
    out.push_str(",\"message\":");
    string(&mut out, &d.message);
    out.push_str(",\"labels\":[");
    let mut first = true;
    for l in &d.labels {
        let mut item = String::from("{");
        if !position(&mut item, sm, l.span) {
            continue;
        }
        item.push_str(",\"message\":");
        string(&mut item, &l.message);
        let _ = write!(item, ",\"primary\":{}}}", l.primary);
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&item);
    }
    out.push_str("],\"notes\":");
    strings(&mut out, &d.notes);
    out.push_str(",\"help\":");
    strings(&mut out, &d.help);
    out.push_str(",\"suggestions\":[");
    let mut first = true;
    for s in &d.suggestions {
        let mut item = String::from("{");
        if !position(&mut item, sm, s.span) {
            continue;
        }
        item.push_str(",\"replacement\":");
        string(&mut item, &s.replacement);
        item.push('}');
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&item);
    }
    out.push_str("]}");
    out
}

/// The last record of a compile: how many errors (internal errors
/// included) and warnings were reported.
pub fn summary_json(errors: usize, warnings: usize) -> String {
    format!("{{\"type\":\"summary\",\"errors\":{errors},\"warnings\":{warnings}}}")
}

/// How long the stage `stage` took (`--time-passes`).
pub fn timing_json(stage: &str, seconds: f64) -> String {
    let mut out = String::from("{\"type\":\"timing\",\"stage\":");
    string(&mut out, stage);
    let seconds = if seconds.is_finite() { seconds } else { 0.0 };
    let _ = write!(out, ",\"seconds\":{seconds:.6}}}");
    out
}

/// The record of an internal compiler error (a panic): `message` with
/// the notes `at FILE:LINE` (when known) and the request to report it.
pub fn ice_json(
    tool: &str,
    message: &str,
    location: Option<&str>,
    backtrace: Option<&str>,
) -> String {
    let mut d = Diagnostic::new(Severity::Bug, message);
    if let Some(l) = location {
        d = d.with_note(format!("at {l}"));
    }
    d = d.with_note(format!(
        "this is a bug in {tool}; please report it with the input program"
    ));
    if let Some(b) = backtrace {
        d = d.with_note(b.to_string());
    }
    diagnostic_json(&d, &SourceMap::new())
}

enum Sink {
    Stderr,
    Buffer(String),
}

/// Writes diagnostics to stderr in one format and counts them: an error
/// is a diagnostic of severity `Error` or `Bug`, a warning one of
/// severity `Warning`.
pub struct Emitter {
    format: ErrorFormat,
    style: Style,
    errors: usize,
    warnings: usize,
    finished: bool,
    sink: Sink,
}

impl Emitter {
    /// An emitter that writes to stderr, in color when stderr is a
    /// terminal ([`Style::for_stderr`]).
    pub fn new(format: ErrorFormat) -> Emitter {
        Emitter {
            format,
            style: Style::for_stderr(),
            errors: 0,
            warnings: 0,
            finished: false,
            sink: Sink::Stderr,
        }
    }

    /// An emitter that keeps what it writes, for [`Emitter::take_output`].
    pub fn buffered(format: ErrorFormat, style: Style) -> Emitter {
        Emitter {
            sink: Sink::Buffer(String::new()),
            style,
            ..Emitter::new(format)
        }
    }

    pub fn format(&self) -> ErrorFormat {
        self.format
    }

    /// What a buffered emitter wrote so far.
    pub fn take_output(&mut self) -> String {
        match &mut self.sink {
            Sink::Buffer(b) => std::mem::take(b),
            Sink::Stderr => String::new(),
        }
    }

    fn write(&mut self, text: &str) {
        match &mut self.sink {
            Sink::Stderr => eprint!("{text}"),
            Sink::Buffer(b) => b.push_str(text),
        }
    }

    fn count(&mut self, d: &Diagnostic) {
        if d.is_error() {
            self.errors += 1;
        } else if d.severity == Severity::Warning {
            self.warnings += 1;
        }
    }

    /// Reports one diagnostic of the compiler.
    pub fn emit(&mut self, d: &Diagnostic, sm: &SourceMap) {
        self.count(d);
        let text = match self.format {
            ErrorFormat::Human => render(d, sm, self.style),
            ErrorFormat::Json => diagnostic_json(d, sm) + "\n",
        };
        self.write(&text);
    }

    pub fn emit_all(&mut self, ds: &[Diagnostic], sm: &SourceMap) {
        for d in ds {
            self.emit(d, sm);
        }
    }

    /// A message of the tool itself (a usage error, a file it cannot
    /// write), with no position: `{tool}: {message}` and each text of
    /// `notes`, then of `help`, on its own line for people; a diagnostic
    /// without labels in JSON.
    pub fn tool_error(&mut self, tool: &str, message: &str, notes: &[&str], help: &[&str]) {
        let mut d = Diagnostic::error(message);
        d.notes = notes.iter().map(|s| s.to_string()).collect();
        d.help = help.iter().map(|s| s.to_string()).collect();
        self.count(&d);
        let text = match self.format {
            ErrorFormat::Human => {
                let mut t = format!("{tool}: {message}\n");
                for x in notes.iter().chain(help) {
                    t.push_str(x);
                    t.push('\n');
                }
                t
            }
            ErrorFormat::Json => diagnostic_json(&d, &SourceMap::new()) + "\n",
        };
        self.write(&text);
    }

    /// How long a stage took (`--time-passes`).
    pub fn timing(&mut self, stage: &str, seconds: f64) {
        let text = match self.format {
            ErrorFormat::Human => format!("time: {seconds:>9.3} s  {stage}\n"),
            ErrorFormat::Json => timing_json(stage, seconds) + "\n",
        };
        self.write(&text);
    }

    /// Ends the report: in JSON, the summary record (once); nothing for
    /// people.
    pub fn finish(&mut self) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        if self.format == ErrorFormat::Json {
            let text = summary_json(self.errors, self.warnings) + "\n";
            self.write(&text);
        }
    }

    pub fn error_count(&self) -> usize {
        self.errors
    }

    pub fn warning_count(&self) -> usize {
        self.warnings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileId;

    fn esc(s: &str) -> String {
        let mut out = String::new();
        escape_into(&mut out, s);
        out
    }

    #[test]
    fn escapes_every_control_character() {
        assert_eq!(esc("a\"b\\c/d"), "a\\\"b\\\\c/d");
        assert_eq!(esc("\u{8}\u{c}\n\r\t"), "\\b\\f\\n\\r\\t");
        for c in 0u32..0x20 {
            let s = esc(&char::from_u32(c).unwrap().to_string());
            assert!(s.starts_with('\\'), "U+{c:04X}: {s}");
            if !matches!(c, 8 | 9 | 10 | 12 | 13) {
                assert_eq!(s, format!("\\u{c:04x}"));
            }
        }
        // DEL, the line separators and other characters stay as they are.
        assert_eq!(esc("\u{7f}\u{2028}\u{2029}あ"), "\u{7f}\u{2028}\u{2029}あ");
    }

    fn sample() -> (SourceMap, Diagnostic) {
        let mut sm = SourceMap::new();
        let a = sm.add("a.cirka", "let x = 1\n\tlet あy = z\n");
        let d = Diagnostic::error("`z` is not defined")
            .with_code("E1101")
            .with_label(Span::new(a, 22, 23), "not in scope")
            .with_secondary(Span::new(a, 4, 5), "")
            .with_label(Span::DUMMY, "generated")
            .with_note("a \"note\"")
            .with_help("did you mean `x`?")
            .with_suggestion(Span::new(a, 22, 23), "x");
        (sm, d)
    }

    #[test]
    fn diagnostic_has_every_field_in_order() {
        let (sm, d) = sample();
        let line2 = 10;
        assert_eq!(sm.file(FileId(0)).line_start(1), line2);
        let got = diagnostic_json(&d, &sm);
        assert_eq!(
            got,
            "{\"type\":\"diagnostic\",\"code\":\"E1101\",\"severity\":\"error\",\
             \"message\":\"`z` is not defined\",\"labels\":[\
             {\"file\":\"a.cirka\",\"line\":2,\"col\":11,\"end_line\":2,\"end_col\":12,\
             \"byte_start\":22,\"byte_end\":23,\"message\":\"not in scope\",\"primary\":true},\
             {\"file\":\"a.cirka\",\"line\":1,\"col\":5,\"end_line\":1,\"end_col\":6,\
             \"byte_start\":4,\"byte_end\":5,\"message\":\"\",\"primary\":false}],\
             \"notes\":[\"a \\\"note\\\"\"],\"help\":[\"did you mean `x`?\"],\
             \"suggestions\":[{\"file\":\"a.cirka\",\"line\":2,\"col\":11,\"end_line\":2,\
             \"end_col\":12,\"byte_start\":22,\"byte_end\":23,\"replacement\":\"x\"}]}"
        );
        assert!(!got.contains('\n'));
        let ice = Diagnostic::ice("lint failed");
        let got = diagnostic_json(&ice, &sm);
        assert!(
            got.starts_with("{\"type\":\"diagnostic\",\"code\":null,\"severity\":\"ice\","),
            "{got}"
        );
        assert!(got.contains("\"labels\":[],"), "{got}");
    }

    /// Columns count scalar values (a tab is one, `あ` is one); the end is
    /// exclusive; an empty span ends where it starts; a span that ends
    /// after a newline ends at column 1 of the next line; offsets past the
    /// text are clamped.
    #[test]
    fn positions_follow_the_human_output() {
        let mut sm = SourceMap::new();
        let f = sm.add("t", "\tあx\nb");
        let label = |s, e| {
            let d = Diagnostic::error("m").with_label(Span::new(f, s, e), "");
            diagnostic_json(&d, &sm)
        };
        // `x` is at byte 4 (tab 1 + `あ` 3).
        assert!(label(4, 5).contains("\"line\":1,\"col\":3,\"end_line\":1,\"end_col\":4,"));
        assert!(label(4, 4).contains("\"col\":3,\"end_line\":1,\"end_col\":3,"));
        assert!(label(4, 6).contains("\"end_line\":2,\"end_col\":1,"));
        assert!(label(6, 99).contains(
            "\"line\":2,\"col\":1,\"end_line\":2,\"end_col\":2,\"byte_start\":6,\"byte_end\":7,"
        ));
        // Inside `あ` (bytes 1..4): the start of the character.
        assert!(
            label(2, 3).contains(
                "\"col\":2,\"end_line\":1,\"end_col\":2,\"byte_start\":1,\"byte_end\":1,"
            )
        );
        let human = render(
            &Diagnostic::error("m").with_label(Span::new(f, 4, 5), ""),
            &sm,
            Style::Plain,
        );
        assert!(human.contains("--> t:1:3"), "{human}");
    }

    #[test]
    fn labels_without_a_file_are_left_out() {
        let sm = SourceMap::new();
        let d = Diagnostic::error("m")
            .with_label(Span::DUMMY, "dummy")
            .with_secondary(Span::new(FileId(7), 0, 1), "unknown file");
        assert!(diagnostic_json(&d, &sm).contains("\"labels\":[],"));
    }

    #[test]
    fn labels_keep_their_order_across_files() {
        let mut sm = SourceMap::new();
        let a = sm.add("a", "aa\n");
        let b = sm.add("b", "bb\n");
        let d = Diagnostic::error("m")
            .with_secondary(Span::new(b, 0, 1), "first")
            .with_label(Span::new(a, 1, 2), "second");
        let j = diagnostic_json(&d, &sm);
        let first = j.find("\"file\":\"b\"").unwrap();
        let second = j.find("\"file\":\"a\"").unwrap();
        assert!(first < second, "{j}");
    }

    #[test]
    fn summary_timing_and_ice_records() {
        assert_eq!(
            summary_json(2, 1),
            "{\"type\":\"summary\",\"errors\":2,\"warnings\":1}"
        );
        assert_eq!(
            timing_json("frontend (total)", 0.0123456789),
            "{\"type\":\"timing\",\"stage\":\"frontend (total)\",\"seconds\":0.012346}"
        );
        assert_eq!(
            timing_json("x", f64::NAN),
            "{\"type\":\"timing\",\"stage\":\"x\",\"seconds\":0.000000}"
        );
        let ice = ice_json("cirka", "boom \"x\"\n", Some("src/a.rs:3"), None);
        assert_eq!(
            ice,
            "{\"type\":\"diagnostic\",\"code\":null,\"severity\":\"ice\",\"message\":\"boom \\\"x\\\"\\n\",\
             \"labels\":[],\"notes\":[\"at src/a.rs:3\",\"this is a bug in cirka; please report it with \
             the input program\"],\"help\":[],\"suggestions\":[]}"
        );
    }

    #[test]
    fn emitter_counts_and_finishes_once() {
        let (sm, d) = sample();
        let mut e = Emitter::buffered(ErrorFormat::Json, Style::Plain);
        e.emit(&d, &sm);
        e.emit(&Diagnostic::warning("w"), &sm);
        e.emit(&Diagnostic::ice("i"), &sm);
        e.tool_error("cirka", "unknown option `--x`", &[], &["usage: …"]);
        e.timing("parse", 0.5);
        e.finish();
        e.finish();
        assert_eq!((e.error_count(), e.warning_count()), (3, 1));
        let out = e.take_output();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 6, "{out}");
        assert!(lines[3].contains("\"message\":\"unknown option `--x`\",\"labels\":[],\"notes\":[],\"help\":[\"usage: …\"]"));
        assert!(lines[4].starts_with("{\"type\":\"timing\""));
        assert_eq!(lines[5], summary_json(3, 1));
    }

    /// For people, the emitter writes what the driver wrote before it:
    /// `render`, and the tool's messages as `tool: message` lines.
    #[test]
    fn human_emitter_output_equals_render() {
        let (sm, d) = sample();
        let mut e = Emitter::buffered(ErrorFormat::Human, Style::Plain);
        e.emit(&d, &sm);
        e.tool_error("cirka", "no input file", &[], &["usage: cirka …"]);
        e.tool_error(
            "cirka",
            "cannot list the tests of t",
            &["stderr text\n"],
            &[],
        );
        e.timing("parse", 0.5);
        e.finish();
        assert_eq!(
            e.take_output(),
            format!(
                "{}cirka: no input file\nusage: cirka …\ncirka: cannot list the tests of t\nstderr text\n\ntime:     0.500 s  parse\n",
                render(&d, &sm, Style::Plain)
            )
        );
    }

    #[test]
    fn error_format_prescan_stops_at_double_dash() {
        let v = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        assert_eq!(error_format_in(&v("check x.cirka")), ErrorFormat::Human);
        assert_eq!(
            error_format_in(&v("check --bogus --error-format=json x.cirka")),
            ErrorFormat::Json
        );
        // The last valid one wins; an invalid one is a usage error later.
        assert_eq!(
            error_format_in(&v("check --error-format=json --error-format=xml")),
            ErrorFormat::Json
        );
        assert_eq!(
            error_format_in(&v("run x.cirka -- --error-format=json")),
            ErrorFormat::Human
        );
    }

    #[test]
    fn error_format_names() {
        for f in [ErrorFormat::Human, ErrorFormat::Json] {
            assert_eq!(ErrorFormat::from_name(f.name()), Some(f));
        }
        assert_eq!(ErrorFormat::from_name("xml"), None);
        assert_eq!(ErrorFormat::default(), ErrorFormat::Human);
    }
}
