//! The server: JSON-RPC 2.0 messages, the lifecycle of LSP, the open
//! documents and their diagnostics. One thread reads a message, handles
//! it and writes what it answers, in order.

use crate::analysis::{self, Depth, Host, Report};
use crate::crash::{self, Marker};
use crate::json::{self, Value};
use crate::position::{LineIndex, Position, Range, path_to_uri, uri_to_path};
use crate::transport::{self, Frame};
use cirka_diagnostics::{Diagnostic, Severity, Span};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

/// The error codes of JSON-RPC 2.0 and of LSP.
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// A request before `initialize` (LSP).
    pub const SERVER_NOT_INITIALIZED: i64 = -32002;
}

/// The name of the server in `initialize` and in its logs.
pub const NAME: &str = "cirka lsp";

/// Where the server is in the lifecycle of LSP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Before `initialize`: requests get `ServerNotInitialized`,
    /// notifications are dropped (but `exit`).
    Uninitialized,
    Running,
    /// After `shutdown`: requests get `InvalidRequest`, notifications are
    /// dropped (but `exit`).
    ShutDown,
}

/// An open document.
struct Document {
    text: String,
    version: Option<i64>,
    /// The verification diagnostics of the last full check that are still
    /// valid: their positions are in the text that has not changed since.
    verification: Vec<Kept>,
}

/// A diagnostic of the verification, as published, and the end of what it
/// points to in the document (the largest end of its labels there, in
/// bytes).
struct Kept {
    end: usize,
    value: Value,
}

/// An error answered to a request.
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError {
            code,
            message: message.into(),
        }
    }

    fn params(message: impl Into<String>) -> RpcError {
        RpcError::new(code::INVALID_PARAMS, message)
    }
}

/// The language server, writing its messages to `out`.
pub struct Server<'h, W: Write> {
    host: &'h dyn Host,
    out: W,
    state: State,
    docs: HashMap<String, Document>,
    /// Set when `out` cannot be written: the client is gone.
    broken: bool,
    /// The directory of the crash markers, made private to the user.
    state_dir: Option<PathBuf>,
    /// The pid of this server, in the name of its marker.
    pid: u32,
    /// The texts whose analysis did not finish in servers that stopped.
    crashed: Vec<Marker>,
}

/// Runs the server until `exit` or the end of `input`, and returns the
/// exit code of LSP: 0 after `shutdown`, else 1.
pub fn run(host: &dyn Host, input: &mut impl BufRead, out: impl Write) -> u8 {
    let mut server = Server::new(host, out);
    loop {
        match transport::read_frame(input) {
            Ok(Frame::Message(body)) => {
                if let Some(code) = server.handle(&body) {
                    return code;
                }
                if server.broken {
                    log("cannot write to the client; stopping");
                    return 1;
                }
            }
            Ok(Frame::Invalid(why)) => log(&format!("skipped a message: {why}")),
            Ok(Frame::Eof) => return server.exit_code(),
            Err(e) => {
                log(&format!("cannot read from the client: {e}"));
                return 1;
            }
        }
    }
}

/// Writes a line to stderr: stdout carries only messages.
fn log(message: &str) {
    eprintln!("{NAME}: {message}");
}

/// The id of a message, if it has a valid one (a number or a string).
fn valid_id(msg: &Value) -> Value {
    match msg.get("id") {
        Some(id @ (Value::Number(_) | Value::String(_))) => id.clone(),
        _ => Value::Null,
    }
}

impl<'h, W: Write> Server<'h, W> {
    /// A server for `host`. The crash markers that stopped servers left in
    /// the directory of the host are read (and removed); without a usable
    /// directory the server runs without markers.
    pub fn new(host: &'h dyn Host, out: W) -> Server<'h, W> {
        let pid = std::process::id();
        let state_dir = host.state_dir().filter(|d| {
            let usable = crash::prepare(d);
            if !usable {
                log(&format!(
                    "{} is not a private directory; running without crash markers",
                    d.display()
                ));
            }
            usable
        });
        let crashed = match &state_dir {
            Some(dir) => Marker::take_left(dir, pid, &crash::alive),
            None => Vec::new(),
        };
        for m in &crashed {
            log(&format!(
                "an earlier server stopped while it analyzed {}; that text is not analyzed again",
                m.uri
            ));
        }
        Server {
            host,
            out,
            state: State::Uninitialized,
            docs: HashMap::new(),
            broken: false,
            state_dir,
            pid,
            crashed,
        }
    }

    /// The writer of the messages.
    pub fn output(&self) -> &W {
        &self.out
    }

    fn exit_code(&self) -> u8 {
        if self.state == State::ShutDown { 0 } else { 1 }
    }

    fn send(&mut self, msg: Value) {
        if self.broken {
            return;
        }
        if transport::write_frame(&mut self.out, &msg.to_string()).is_err() {
            self.broken = true;
        }
    }

    fn respond(&mut self, id: Value, result: Result<Value, RpcError>) {
        let msg = match result {
            Ok(result) => Value::object([
                ("jsonrpc", Value::from("2.0")),
                ("id", id),
                ("result", result),
            ]),
            Err(e) => Value::object([
                ("jsonrpc", Value::from("2.0")),
                ("id", id),
                (
                    "error",
                    Value::object([
                        ("code", Value::from(e.code)),
                        ("message", Value::from(e.message)),
                    ]),
                ),
            ]),
        };
        self.send(msg);
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(Value::object([
            ("jsonrpc", Value::from("2.0")),
            ("method", Value::from(method)),
            ("params", params),
        ]));
    }

    /// Handles the content of one message; `Some(code)` when the server
    /// must exit with `code`.
    pub fn handle(&mut self, body: &[u8]) -> Option<u8> {
        let msg = match json::parse(body) {
            Ok(v) => v,
            Err(e) => {
                let err = RpcError::new(code::PARSE_ERROR, format!("invalid JSON: {e}"));
                self.respond(Value::Null, Err(err));
                return None;
            }
        };
        if !msg.is_object() {
            let err = RpcError::new(code::INVALID_REQUEST, "a message must be a JSON object");
            self.respond(Value::Null, Err(err));
            return None;
        }
        if msg.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            let err = RpcError::new(code::INVALID_REQUEST, "`jsonrpc` must be \"2.0\"");
            self.respond(valid_id(&msg), Err(err));
            return None;
        }
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        match (msg.get("method"), msg.get("id")) {
            (Some(Value::String(m)), None) => self.notification(m, &params),
            (Some(Value::String(m)), Some(id @ (Value::Number(_) | Value::String(_)))) => {
                let id = id.clone();
                let result = self.request(m, &params);
                self.respond(id, result);
                None
            }
            (Some(Value::String(_)), Some(_)) => {
                let err = RpcError::new(
                    code::INVALID_REQUEST,
                    "the id of a request must be a number or a string",
                );
                self.respond(Value::Null, Err(err));
                None
            }
            (None, Some(_)) if msg.get("result").is_some() || msg.get("error").is_some() => {
                // A response: the server sends no requests, so none is
                // awaited.
                None
            }
            _ => {
                let err = RpcError::new(code::INVALID_REQUEST, "a message without a method");
                self.respond(valid_id(&msg), Err(err));
                None
            }
        }
    }

    fn request(&mut self, method: &str, params: &Value) -> Result<Value, RpcError> {
        match self.state {
            State::Uninitialized if method != "initialize" => {
                return Err(RpcError::new(
                    code::SERVER_NOT_INITIALIZED,
                    format!("`{method}` before `initialize`"),
                ));
            }
            State::ShutDown => {
                return Err(RpcError::new(
                    code::INVALID_REQUEST,
                    format!("`{method}` after `shutdown`"),
                ));
            }
            _ => {}
        }
        match method {
            "initialize" => {
                if self.state != State::Uninitialized {
                    return Err(RpcError::new(
                        code::INVALID_REQUEST,
                        "`initialize` was already received",
                    ));
                }
                if !params.is_object() {
                    return Err(RpcError::params(
                        "the params of `initialize` must be an object",
                    ));
                }
                self.state = State::Running;
                Ok(initialize_result())
            }
            "shutdown" => {
                self.state = State::ShutDown;
                Ok(Value::Null)
            }
            _ => Err(RpcError::new(
                code::METHOD_NOT_FOUND,
                format!("unknown method `{method}`"),
            )),
        }
    }

    fn notification(&mut self, method: &str, params: &Value) -> Option<u8> {
        if method == "exit" {
            return Some(self.exit_code());
        }
        if self.state != State::Running {
            log(&format!("ignored `{method}`: the server is not running"));
            return None;
        }
        let result = match method {
            "initialized" | "$/cancelRequest" | "$/setTrace" => Ok(()),
            "textDocument/didOpen" => self.did_open(params),
            "textDocument/didChange" => self.did_change(params),
            "textDocument/didSave" => self.did_save(params),
            "textDocument/didClose" => self.did_close(params),
            _ => {
                if !method.starts_with("$/") {
                    log(&format!("ignored the unknown notification `{method}`"));
                }
                Ok(())
            }
        };
        if let Err(e) = result {
            log(&format!("ignored `{method}`: {}", e.message));
        }
        None
    }

    fn did_open(&mut self, params: &Value) -> Result<(), RpcError> {
        let doc = text_document(params)?;
        let uri = string(doc, "uri")?;
        let text = string(doc, "text")?;
        let version = doc.get("version").and_then(Value::as_i64);
        self.docs.insert(
            uri.to_string(),
            Document {
                text: text.to_string(),
                version,
                verification: Vec::new(),
            },
        );
        self.publish(uri, Depth::Save);
        Ok(())
    }

    fn did_change(&mut self, params: &Value) -> Result<(), RpcError> {
        let doc = text_document(params)?;
        let uri = string(doc, "uri")?;
        let version = doc.get("version").and_then(Value::as_i64);
        let changes = params
            .get("contentChanges")
            .and_then(Value::as_array)
            .ok_or_else(|| RpcError::params("`contentChanges` must be an array"))?;
        let Some(open) = self.docs.get(uri) else {
            return Err(RpcError::params(format!("`{uri}` is not open")));
        };
        // All the changes, or none.
        let mut text = open.text.clone();
        for c in changes {
            apply_change(&mut text, c)?;
        }
        if let Some(open) = self.docs.get_mut(uri) {
            // The verification of the last full check stays where the text
            // before it has not changed.
            let same = open
                .text
                .bytes()
                .zip(text.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            open.verification.retain(|k| k.end <= same);
            open.text = text;
            open.version = version.or(open.version);
        }
        self.publish(uri, Depth::Edit);
        Ok(())
    }

    fn did_save(&mut self, params: &Value) -> Result<(), RpcError> {
        let doc = text_document(params)?;
        let uri = string(doc, "uri")?;
        let Some(open) = self.docs.get_mut(uri) else {
            return Err(RpcError::params(format!("`{uri}` is not open")));
        };
        // The server asks for no text; a client that sends it is right.
        if let Some(text) = params.get("text").and_then(Value::as_str) {
            open.text = text.to_string();
        }
        self.publish(uri, Depth::Save);
        Ok(())
    }

    fn did_close(&mut self, params: &Value) -> Result<(), RpcError> {
        let doc = text_document(params)?;
        let uri = string(doc, "uri")?;
        if self.docs.remove(uri).is_none() {
            return Err(RpcError::params(format!("`{uri}` is not open")));
        }
        self.notify(
            "textDocument/publishDiagnostics",
            Value::object([
                ("uri", Value::from(uri)),
                ("diagnostics", Value::Array(Vec::new())),
            ]),
        );
        Ok(())
    }

    /// Analyzes the open document `uri` and publishes its diagnostics: those
    /// of the analysis at `depth`, then the verification (new at
    /// [`Depth::Save`], else what is kept of the last).
    fn publish(&mut self, uri: &str, depth: Depth) {
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        let version = doc.version;
        let marker = Marker::new(uri, &doc.text);
        let crashed = self.crashed.contains(&marker);
        let (mut diags, kept) = if crashed {
            (vec![crash_diagnostic()], None)
        } else {
            if let Some(dir) = &self.state_dir {
                marker.write(dir, self.pid);
            }
            let path = uri_to_path(uri);
            let name = match &path {
                Some(p) => p.display().to_string(),
                None => uri.to_string(),
            };
            let report = analysis::analyze(self.host, &name, path.as_deref(), &doc.text, depth);
            if let Some(dir) = &self.state_dir {
                Marker::clear(dir, self.pid);
            }
            let kept = (depth == Depth::Save).then(|| kept_diagnostics(&report, uri));
            (lsp_diagnostics(&report, &report.diags, uri), kept)
        };
        if let Some(doc) = self.docs.get_mut(uri) {
            if let Some(k) = kept {
                doc.verification = k;
            }
            if crashed {
                doc.verification.clear();
            }
            diags.extend(doc.verification.iter().map(|k| k.value.clone()));
        }
        let mut params = vec![("uri", Value::from(uri))];
        if let Some(v) = version {
            params.push(("version", Value::from(v)));
        }
        params.push(("diagnostics", Value::Array(diags)));
        self.notify("textDocument/publishDiagnostics", Value::object(params));
    }
}

/// The result of `initialize`: what the server supports.
fn initialize_result() -> Value {
    Value::object([
        (
            "capabilities",
            Value::object([
                ("positionEncoding", Value::from("utf-16")),
                (
                    "textDocumentSync",
                    Value::object([
                        ("openClose", Value::from(true)),
                        // 1: Full (each change is the whole text).
                        ("change", Value::from(1i64)),
                        ("save", Value::object([("includeText", Value::from(false))])),
                    ]),
                ),
            ]),
        ),
        (
            "serverInfo",
            Value::object([
                ("name", Value::from(NAME)),
                ("version", Value::from(env!("CARGO_PKG_VERSION"))),
            ]),
        ),
    ])
}

fn text_document(params: &Value) -> Result<&Value, RpcError> {
    params
        .get("textDocument")
        .filter(|d| d.is_object())
        .ok_or_else(|| RpcError::params("`textDocument` must be an object"))
}

fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str, RpcError> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| RpcError::params(format!("`{key}` must be a string")))
}

fn position(v: Option<&Value>) -> Result<Position, RpcError> {
    let v = v.ok_or_else(|| RpcError::params("a range needs `start` and `end`"))?;
    let n = |k: &str| {
        v.get(k)
            .and_then(Value::as_u32)
            .ok_or_else(|| RpcError::params(format!("`{k}` of a position must be an integer")))
    };
    Ok(Position::new(n("line")?, n("character")?))
}

/// Applies one change of `didChange` to `text`: the whole text, or (when
/// the client sends a range anyway) the text of a range.
fn apply_change(text: &mut String, change: &Value) -> Result<(), RpcError> {
    let new = string(change, "text")?;
    match change.get("range") {
        None | Some(Value::Null) => *text = new.to_string(),
        Some(r) => {
            let start = position(r.get("start"))?;
            let end = position(r.get("end"))?;
            let ix = LineIndex::new(text);
            let a = ix.offset(text, start);
            let b = ix.offset(text, end).max(a);
            text.replace_range(a..b, new);
        }
    }
    Ok(())
}

fn severity(s: Severity) -> i64 {
    match s {
        Severity::Bug | Severity::Error => 1,
        Severity::Warning => 2,
        Severity::Note => 3,
    }
}

fn range_value(r: Range) -> Value {
    let p = |p: Position| {
        Value::object([
            ("line", Value::from(p.line)),
            ("character", Value::from(p.character)),
        ])
    };
    Value::object([("start", p(r.start)), ("end", p(r.end))])
}

/// The URI and the range of `span` in the sources of `report`; the
/// document is `uri`.
fn location(report: &Report, uri: &str, span: Span) -> Option<(String, Range)> {
    if span.is_dummy() {
        return None;
    }
    let f = report.sm.get(span.file)?;
    let ix = LineIndex::new(&f.text);
    let range = ix.range(&f.text, span.start as usize, span.end as usize);
    let uri = if span.file == report.file {
        uri.to_string()
    } else {
        let path = std::path::absolute(&f.name).unwrap_or_else(|_| f.name.clone().into());
        path_to_uri(&path.display().to_string())
    };
    Some((uri, range))
}

/// The one diagnostic of a text whose analysis stopped an earlier server.
fn crash_diagnostic() -> Value {
    Value::object([
        ("range", range_value(Range::default())),
        ("severity", Value::from(1i64)),
        ("source", Value::from("cirka")),
        (
            "message",
            Value::from(
                "the analysis of this text did not finish last time (the language server \
                 crashed or was stopped), so it is not analyzed now; edit the text to analyze \
                 it again\n\
                 note: if the server crashed, please report it with the file",
            ),
        ),
    ])
}

/// The verification of `report`, to keep: each diagnostic with the end of
/// its labels in the document.
fn kept_diagnostics(report: &Report, uri: &str) -> Vec<Kept> {
    let len = report.sm.get(report.file).map_or(0, |f| f.text.len());
    let values = lsp_diagnostics(report, &report.verification, uri);
    report
        .verification
        .iter()
        .zip(values)
        .map(|(d, value)| Kept {
            end: d
                .labels
                .iter()
                .filter(|l| l.span.file == report.file && !l.span.is_dummy())
                .map(|l| (l.span.end as usize).min(len))
                .max()
                .unwrap_or(0),
            value,
        })
        .collect()
}

/// The diagnostics `diags` of `report` as LSP's `Diagnostic`s of the
/// document `uri`. A diagnostic whose primary label is in another file (an
/// imported module) or that has no label is put at the start of the
/// document, with where it is in its message.
fn lsp_diagnostics(report: &Report, diags: &[Diagnostic], uri: &str) -> Vec<Value> {
    let index = report
        .sm
        .get(report.file)
        .map(|f| (LineIndex::new(&f.text), &f.text));
    diags
        .iter()
        .map(|d| {
            lsp_diagnostic(
                d,
                report,
                uri,
                index.as_ref().map(|(ix, t)| (ix, t.as_str())),
            )
        })
        .collect()
}

fn lsp_diagnostic(
    d: &Diagnostic,
    report: &Report,
    uri: &str,
    doc: Option<(&LineIndex, &str)>,
) -> Value {
    let primary = d
        .labels
        .iter()
        .position(|l| l.primary)
        .or((!d.labels.is_empty()).then_some(0));
    let mut message = d.message.clone();
    let mut range = Range::default();
    if let Some(i) = primary {
        let span = d.labels[i].span;
        if span.file == report.file
            && let Some((ix, text)) = doc
        {
            range = ix.range(text, span.start as usize, span.end as usize);
        } else if let Some(f) = report.sm.get(span.file) {
            let (line, col) = f.line_col(span.start);
            message = format!("{}:{line}:{col}: {message}", f.name);
        }
    }
    for n in &d.notes {
        message.push_str("\nnote: ");
        message.push_str(n);
    }
    for h in &d.help {
        message.push_str("\nhelp: ");
        message.push_str(h);
    }
    let related: Vec<Value> = d
        .labels
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != primary)
        .filter_map(|(_, l)| {
            let (uri, range) = location(report, uri, l.span)?;
            Some(Value::object([
                (
                    "location",
                    Value::object([("uri", Value::from(uri)), ("range", range_value(range))]),
                ),
                ("message", Value::from(l.message.as_str())),
            ]))
        })
        .collect();
    let mut fields = vec![
        ("range", range_value(range)),
        ("severity", Value::from(severity(d.severity))),
    ];
    if let Some(c) = &d.code {
        fields.push(("code", Value::from(c.as_str())));
    }
    fields.push(("source", Value::from("cirka")));
    fields.push(("message", Value::from(message)));
    if !related.is_empty() {
        fields.push(("relatedInformation", Value::Array(related)));
    }
    Value::object(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::tests::{DirHost, TestHost};

    /// Sends `msgs` (each a JSON text) to a server and returns what it
    /// wrote, parsed, and whether it asked to exit (with which code).
    fn session(msgs: &[&[u8]]) -> (Vec<Value>, Option<u8>) {
        session_with(&TestHost, msgs)
    }

    fn session_with(host: &dyn Host, msgs: &[&[u8]]) -> (Vec<Value>, Option<u8>) {
        let mut s = Server::new(host, Vec::new());
        let mut exit = None;
        for m in msgs {
            if let Some(c) = s.handle(m) {
                exit = Some(c);
                break;
            }
        }
        let mut r = std::io::BufReader::new(&s.output()[..]);
        let mut out = Vec::new();
        while let Frame::Message(b) = transport::read_frame(&mut r).unwrap() {
            out.push(json::parse(&b).unwrap());
        }
        (out, exit)
    }

    const INIT: &[u8] =
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}"#;
    const INITIALIZED: &[u8] = br#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
    const SHUTDOWN: &[u8] = br#"{"jsonrpc":"2.0","id":"s","method":"shutdown"}"#;
    const EXIT: &[u8] = br#"{"jsonrpc":"2.0","method":"exit"}"#;

    fn error_code(v: &Value) -> Option<i64> {
        v.get("error")?.get("code")?.as_i64()
    }

    #[test]
    fn the_lifecycle_and_its_exit_codes() {
        let (out, exit) = session(&[INIT, INITIALIZED, SHUTDOWN, EXIT]);
        assert_eq!(exit, Some(0));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].get("id"), Some(&Value::Number("1".into())));
        let caps = out[0]
            .get("result")
            .and_then(|r| r.get("capabilities"))
            .unwrap();
        assert_eq!(
            caps.get("positionEncoding").and_then(Value::as_str),
            Some("utf-16")
        );
        let sync = caps.get("textDocumentSync").unwrap();
        assert_eq!(sync.get("change").and_then(Value::as_i64), Some(1));
        assert_eq!(out[1].get("id").and_then(Value::as_str), Some("s"));
        assert_eq!(out[1].get("result"), Some(&Value::Null));
        // `exit` without `shutdown`: 1.
        let (_, exit) = session(&[INIT, EXIT]);
        assert_eq!(exit, Some(1));
        let (_, exit) = session(&[EXIT]);
        assert_eq!(exit, Some(1));
    }

    #[test]
    fn requests_out_of_order() {
        let open = br#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"untitled:1","languageId":"cirka","version":1,"text":"x"}}}"#;
        let (out, _) = session(&[SHUTDOWN, open, INIT, INIT, SHUTDOWN, INIT]);
        let codes: Vec<Option<i64>> = out.iter().map(error_code).collect();
        assert_eq!(
            codes,
            [
                Some(code::SERVER_NOT_INITIALIZED),
                None,
                Some(code::INVALID_REQUEST),
                None,
                Some(code::INVALID_REQUEST),
            ],
            "{out:?}"
        );
    }

    #[test]
    fn invalid_messages_get_the_standard_errors() {
        let (out, exit) = session(&[
            b"{\"jsonrpc\":",
            b"\"\xff\"",
            b"[1]",
            br#"{"id":2,"method":"shutdown"}"#,
            br#"{"jsonrpc":"2.0","id":3}"#,
            br#"{"jsonrpc":"2.0","id":[4],"method":"shutdown"}"#,
            br#"{"jsonrpc":"2.0","id":5,"method":7}"#,
            INIT,
            br#"{"jsonrpc":"2.0","id":6,"method":"textDocument/unknown","params":{}}"#,
            br#"{"jsonrpc":"2.0","method":"unknown/notification"}"#,
            br#"{"jsonrpc":"2.0","id":9,"result":null}"#,
            SHUTDOWN,
            EXIT,
        ]);
        assert_eq!(exit, Some(0));
        let got: Vec<(Value, Option<i64>)> = out
            .iter()
            .map(|v| (v.get("id").cloned().unwrap_or(Value::Null), error_code(v)))
            .collect();
        let n = |s: &str| Value::Number(s.into());
        assert_eq!(
            got,
            [
                (Value::Null, Some(code::PARSE_ERROR)),
                (Value::Null, Some(code::PARSE_ERROR)),
                (Value::Null, Some(code::INVALID_REQUEST)),
                (n("2"), Some(code::INVALID_REQUEST)),
                (n("3"), Some(code::INVALID_REQUEST)),
                (Value::Null, Some(code::INVALID_REQUEST)),
                (n("5"), Some(code::INVALID_REQUEST)),
                (n("1"), None),
                (n("6"), Some(code::METHOD_NOT_FOUND)),
                (Value::from("s"), None),
            ]
        );
        let (out, _) = session(&[br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":3}"#]);
        assert_eq!(error_code(&out[0]), Some(code::INVALID_PARAMS));
    }

    fn diagnostics_of(v: &Value) -> Vec<(String, Range)> {
        let pos = |p: &Value| {
            Position::new(
                p.get("line").and_then(Value::as_u32).unwrap(),
                p.get("character").and_then(Value::as_u32).unwrap(),
            )
        };
        v.get("params")
            .and_then(|p| p.get("diagnostics"))
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|d| {
                let r = d.get("range").unwrap();
                (
                    d.get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    Range {
                        start: pos(r.get("start").unwrap()),
                        end: pos(r.get("end").unwrap()),
                    },
                )
            })
            .collect()
    }

    fn notification(method: &str, params: Value) -> Vec<u8> {
        Value::object([
            ("jsonrpc", Value::from("2.0")),
            ("method", Value::from(method)),
            ("params", params),
        ])
        .to_string()
        .into_bytes()
    }

    fn doc(uri: &str, version: Option<i64>, text: Option<&str>) -> Value {
        let mut fields = vec![("uri", Value::from(uri))];
        if let Some(v) = version {
            fields.push(("version", Value::from(v)));
        }
        if let Some(t) = text {
            fields.push(("languageId", Value::from("cirka")));
            fields.push(("text", Value::from(t)));
        }
        Value::object(fields)
    }

    const URI: &str = "untitled:Main";

    #[test]
    fn publishes_diagnostics_in_utf16_and_clears_them() {
        let broken = "module Main;\n\nfn main() -> IO () { let _s = \"あ𝄞\"; printInt zzz }\n";
        let fixed = broken.replace("zzz", "1");
        let open = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", doc(URI, Some(1), Some(broken)))]),
        );
        let change = notification(
            "textDocument/didChange",
            Value::object([
                ("textDocument", doc(URI, Some(2), None)),
                (
                    "contentChanges",
                    Value::from(vec![Value::object([("text", Value::from(fixed.as_str()))])]),
                ),
            ]),
        );
        let save = notification(
            "textDocument/didSave",
            Value::object([("textDocument", doc(URI, None, None))]),
        );
        let close = notification(
            "textDocument/didClose",
            Value::object([("textDocument", doc(URI, None, None))]),
        );
        let (out, _) = session(&[
            INIT,
            INITIALIZED,
            open.as_slice(),
            change.as_slice(),
            save.as_slice(),
            close.as_slice(),
        ]);
        assert_eq!(out.len(), 5, "{out:?}");
        let zzz = Range {
            start: Position::new(2, 46),
            end: Position::new(2, 49),
        };
        assert_eq!(diagnostics_of(&out[1]), [("E1101".to_string(), zzz)]);
        assert_eq!(
            out[1]
                .get("params")
                .and_then(|p| p.get("version"))
                .and_then(Value::as_i64),
            Some(1)
        );
        for o in &out[2..] {
            assert!(diagnostics_of(o).is_empty(), "{o}");
        }
        assert_eq!(
            out[2]
                .get("params")
                .and_then(|p| p.get("version"))
                .and_then(Value::as_i64),
            Some(2)
        );
    }

    #[test]
    fn incremental_changes_are_applied_by_range() {
        let open = notification(
            "textDocument/didOpen",
            Value::object([(
                "textDocument",
                doc(
                    URI,
                    Some(1),
                    Some("module Main;\n\nfn main() -> IO () { printInt 1 }\n"),
                ),
            )]),
        );
        let range = Value::object([
            (
                "start",
                Value::object([
                    ("line", Value::from(2u32)),
                    ("character", Value::from(30u32)),
                ]),
            ),
            (
                "end",
                Value::object([
                    ("line", Value::from(2u32)),
                    ("character", Value::from(31u32)),
                ]),
            ),
        ]);
        let change = notification(
            "textDocument/didChange",
            Value::object([
                ("textDocument", doc(URI, Some(2), None)),
                (
                    "contentChanges",
                    Value::from(vec![Value::object([
                        ("range", range),
                        ("text", Value::from("yy")),
                    ])]),
                ),
            ]),
        );
        let (out, _) = session(&[INIT, INITIALIZED, open.as_slice(), change.as_slice()]);
        assert!(diagnostics_of(&out[1]).is_empty(), "{}", out[1]);
        let yy = Range {
            start: Position::new(2, 30),
            end: Position::new(2, 32),
        };
        assert_eq!(diagnostics_of(&out[2]), [("E1101".to_string(), yy)]);
    }

    /// Wrong parameters, unknown documents and a project that cannot be
    /// read are logged or reported, never a panic; the server goes on.
    #[test]
    fn bad_notifications_are_ignored() {
        let change_unopened = notification(
            "textDocument/didChange",
            Value::object([
                ("textDocument", doc("untitled:none", Some(2), None)),
                ("contentChanges", Value::Array(vec![])),
            ]),
        );
        let wrong_types = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", Value::object([("uri", Value::from(3u32))]))]),
        );
        let not_object = notification("textDocument/didOpen", Value::Array(vec![]));
        let close_unopened = notification(
            "textDocument/didClose",
            Value::object([("textDocument", doc("untitled:none", None, None))]),
        );
        let bad_project = notification(
            "textDocument/didOpen",
            Value::object([(
                "textDocument",
                doc("file:///x/bad-project.cirka", Some(1), Some("")),
            )]),
        );
        let (out, exit) = session(&[
            INIT,
            change_unopened.as_slice(),
            wrong_types.as_slice(),
            not_object.as_slice(),
            close_unopened.as_slice(),
            bad_project.as_slice(),
            SHUTDOWN,
            EXIT,
        ]);
        assert_eq!(exit, Some(0));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(diagnostics_of(&out[1]), [(String::new(), Range::default())]);
    }

    fn change_to(uri: &str, version: i64, text: &str) -> Vec<u8> {
        notification(
            "textDocument/didChange",
            Value::object([
                ("textDocument", doc(uri, Some(version), None)),
                (
                    "contentChanges",
                    Value::from(vec![Value::object([("text", Value::from(text))])]),
                ),
            ]),
        )
    }

    /// The codes and the start lines of a publishDiagnostics, sorted.
    fn lines_of(v: &Value) -> Vec<(String, u32)> {
        let mut out: Vec<(String, u32)> = diagnostics_of(v)
            .into_iter()
            .map(|(c, r)| (c, r.start.line))
            .collect();
        out.sort();
        out
    }

    /// The checks without a solver are live; the verification of the last
    /// full check (didOpen, didSave) is kept across edits only where the
    /// text before it has not changed, and a save gives it back.
    #[test]
    fn the_verification_is_kept_where_the_text_is_unchanged() {
        let text = "module Main;\n\n\
                    fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }\n\n\
                    fn bad1() -> Int { clamp 5 1 0 }\n\n\
                    total fn spin(s : String) -> Int { spin s }\n\n\
                    fn bad2() -> Int { clamp 9 0 1 }\n";
        let open = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", doc(URI, Some(1), Some(text)))]),
        );
        // At the end: everything is before it.
        let at_end = format!("{text}-- end\n");
        // A line before `bad2`: `bad1` is before it, `bad2` after it.
        let between = text.replace("}\n\nfn bad2", "}\n\n\nfn bad2");
        let save = notification(
            "textDocument/didSave",
            Value::object([("textDocument", doc(URI, None, None))]),
        );
        let change1 = change_to(URI, 2, &at_end);
        let change2 = change_to(URI, 3, &between);
        let (out, _) = session(&[
            INIT,
            open.as_slice(),
            change1.as_slice(),
            change2.as_slice(),
            save.as_slice(),
        ]);
        assert_eq!(out.len(), 5, "{out:?}");
        let e = |c: &str, l: u32| (c.to_string(), l);
        let all = [e("E0501", 4), e("E0501", 8), e("E0502", 6)];
        assert_eq!(lines_of(&out[1]), all, "{}", out[1]);
        assert_eq!(lines_of(&out[2]), all, "{}", out[2]);
        assert_eq!(
            lines_of(&out[3]),
            [e("E0501", 4), e("E0502", 6)],
            "{}",
            out[3]
        );
        assert_eq!(
            lines_of(&out[4]),
            [e("E0501", 4), e("E0501", 9), e("E0502", 6)],
            "{}",
            out[4]
        );
    }

    fn temp_dir(case: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cirka-lsp-{case}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        // A marker directory must be private to the user.
        std::fs::set_permissions(&d, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        d
    }

    /// A server that finds the marker of a text whose analysis did not
    /// finish in a stopped server does not analyze that text, and analyzes
    /// a changed one; its own marker is gone after a normal analysis. The
    /// marker of a running server is left alone.
    #[test]
    fn a_text_that_stopped_the_server_is_not_analyzed_again() {
        let dir = temp_dir("crash");
        let text = "module Main;\n\nfn main() -> IO () { printInt zzz }\n";
        let other = "module Main;\n\nfn main() -> IO () { printInt qqq }\n";
        // What a server that stopped in the middle of the analysis leaves
        // (no process has the pid u32::MAX), and the marker of a running
        // server (pid 1) in the same workspace.
        Marker::new(URI, text).write(&dir, u32::MAX);
        Marker::new(URI, other).write(&dir, 1);
        let host = DirHost(dir.clone());
        let open = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", doc(URI, Some(1), Some(text)))]),
        );
        let change = change_to(URI, 2, &text.replace("zzz", "yy"));
        let (out, _) = session_with(&host, &[INIT, open.as_slice(), change.as_slice()]);
        assert_eq!(out.len(), 3, "{out:?}");
        let crash = diagnostics_of(&out[1]);
        assert_eq!(crash, [(String::new(), Range::default())]);
        assert!(out[1].to_string().contains("did not finish last time"));
        assert_eq!(diagnostics_of(&out[2])[0].0, "E1101");
        let marker = |pid: u32| dir.join(format!("{}{pid}", crash::PREFIX));
        assert!(!marker(u32::MAX).exists());
        assert!(!marker(std::process::id()).exists());
        assert!(marker(1).exists());
        // Another server analyzes the first text: there is no marker now.
        let (out, _) = session_with(&host, &[INIT, open.as_slice()]);
        assert_eq!(diagnostics_of(&out[1])[0].0, "E1101");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Raw bytes that are not UTF-8 in the text of a document: a parse
    /// error, and the server goes on.
    #[test]
    fn invalid_utf8_in_a_document_is_a_parse_error() {
        let mut open = br#"{"jsonrpc":"2.0","id":5,"method":"textDocument/didOpen","params":{"textDocument":{"uri":"untitled:x","version":1,"text":"module Main; "#.to_vec();
        open.extend_from_slice(b"\xff\xfe\xc3");
        open.extend_from_slice(br#""}}}"#);
        let (out, exit) = session(&[INIT, open.as_slice(), SHUTDOWN, EXIT]);
        assert_eq!(exit, Some(0));
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(error_code(&out[1]), Some(code::PARSE_ERROR));
        assert_eq!(out[1].get("id"), Some(&Value::Null));
    }
}
