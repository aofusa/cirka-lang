//! The server: JSON-RPC 2.0 messages, the lifecycle of LSP, the open
//! documents and their diagnostics. One thread reads a message, handles
//! it and writes what it answers, in order.

use crate::analysis::{self, Depth, Host, Report};
use crate::crash::{self, Marker};
use crate::features;
use crate::json::{self, Value};
use crate::position::{LineIndex, Position, Range, path_to_uri, uri_to_path};
use crate::transport::{self, Frame};
use cirka_diagnostics::{Diagnostic, Severity, Span};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::rc::Rc;

/// The error codes of JSON-RPC 2.0 and of LSP.
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// A request before `initialize` (LSP).
    pub const SERVER_NOT_INITIALIZED: i64 = -32002;
    /// A request that the server understood but cannot do for this
    /// document, with the reason in its message (LSP): formatting a text
    /// with a syntax error.
    pub const REQUEST_FAILED: i64 = -32803;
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
    /// The analysis of `text`, for the requests of the editor. `None`
    /// until the text is analyzed, and after an analysis that the crash
    /// marker skipped. Set by [`Server::publish`], cleared when the text
    /// changes.
    analysis: Option<Rc<Report>>,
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

    fn failed(message: impl Into<String>) -> RpcError {
        RpcError::new(code::REQUEST_FAILED, message)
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
            "textDocument/hover" => self.hover(params),
            "textDocument/definition" => self.definition(params),
            "textDocument/documentSymbol" => self.document_symbol(params),
            "textDocument/formatting" => self.formatting(params),
            "textDocument/codeAction" => self.code_action(params),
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
                analysis: None,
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
            open.analysis = None;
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
            open.analysis = None;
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
        let (mut diags, kept, report) = if crashed {
            (vec![crash_diagnostic()], None, None)
        } else {
            let report = self.analyze_marked(uri, &doc.text, depth);
            let kept = (depth == Depth::Save).then(|| kept_diagnostics(&report, uri));
            let diags = lsp_diagnostics(&report, &report.diags, uri);
            (diags, kept, Some(Rc::new(report)))
        };
        if let Some(doc) = self.docs.get_mut(uri) {
            doc.analysis = report;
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

impl<W: Write> Server<'_, W> {
    /// Analyzes `text`, the text of the document `uri`, with the crash
    /// marker around the analysis (lsp.md section 6).
    fn analyze_marked(&self, uri: &str, text: &str, depth: Depth) -> Report {
        let marker = Marker::new(uri, text);
        if let Some(dir) = &self.state_dir {
            marker.write(dir, self.pid);
        }
        let path = uri_to_path(uri);
        let name = match &path {
            Some(p) => p.display().to_string(),
            None => uri.to_string(),
        };
        let report = analysis::analyze(self.host, &name, path.as_deref(), text, depth);
        if let Some(dir) = &self.state_dir {
            Marker::clear(dir, self.pid);
        }
        report
    }

    /// The open document of a request, and its URI.
    fn open_document<'a>(&'a self, params: &'a Value) -> Result<(&'a str, &'a Document), RpcError> {
        let uri = string(text_document(params)?, "uri")?;
        match self.docs.get(uri) {
            Some(d) => Ok((uri, d)),
            None => Err(RpcError::params(format!("`{uri}` is not open"))),
        }
    }

    /// `textDocument/hover` (lsp.md section 8).
    fn hover(&self, params: &Value) -> Result<Value, RpcError> {
        let (_, doc) = self.open_document(params)?;
        let pos = position(params.get("position"), "position")?;
        let Some(report) = current(doc) else {
            return Ok(Value::Null);
        };
        let off = LineIndex::new(&doc.text).offset(&doc.text, pos);
        Ok(features::hover(report, off))
    }

    /// `textDocument/definition` (lsp.md section 8).
    fn definition(&self, params: &Value) -> Result<Value, RpcError> {
        let (uri, doc) = self.open_document(params)?;
        let pos = position(params.get("position"), "position")?;
        let Some(report) = current(doc) else {
            return Ok(Value::Null);
        };
        let off = LineIndex::new(&doc.text).offset(&doc.text, pos);
        Ok(features::definition(report, uri, off))
    }

    /// `textDocument/documentSymbol` (lsp.md section 9).
    fn document_symbol(&self, params: &Value) -> Result<Value, RpcError> {
        let (_, doc) = self.open_document(params)?;
        Ok(match current(doc) {
            Some(report) => features::document_symbols(report),
            None => Value::Null,
        })
    }

    /// `textDocument/formatting` (lsp.md section 10).
    fn formatting(&self, params: &Value) -> Result<Value, RpcError> {
        let (uri, doc) = self.open_document(params)?;
        let marker = Marker::new(uri, &doc.text);
        if self.crashed.contains(&marker) {
            return Err(RpcError::failed(
                "cannot format: the analysis of this text did not finish last time",
            ));
        }
        let path = uri_to_path(uri);
        let syntax = match self.host.project(path.as_deref()) {
            Ok(p) => p.syntax(),
            Err(d) => return Err(RpcError::failed(format!("cannot format: {}", d.message))),
        };
        if let Some(dir) = &self.state_dir {
            marker.write(dir, self.pid);
        }
        let result = features::format(syntax, &doc.text);
        if let Some(dir) = &self.state_dir {
            Marker::clear(dir, self.pid);
        }
        result.map_err(RpcError::failed)
    }

    /// `textDocument/codeAction` (lsp.md section 11).
    fn code_action(&self, params: &Value) -> Result<Value, RpcError> {
        let (uri, doc) = self.open_document(params)?;
        let range = params
            .get("range")
            .ok_or_else(|| RpcError::params("`range` must be an object"))?;
        let start = position(range.get("start"), "start")?;
        let end = position(range.get("end"), "end")?;
        let only: Option<Vec<&str>> = params
            .get("context")
            .and_then(|c| c.get("only"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect());
        let Some(report) = current(doc) else {
            return Ok(Value::Array(Vec::new()));
        };
        let lx = LineIndex::new(&doc.text);
        let from = lx.offset(&doc.text, start);
        let to = lx.offset(&doc.text, end).max(from);
        let mut actions = Vec::new();
        if wants(only.as_deref(), "quickfix") {
            actions.extend(features::quick_fixes(report, uri, from, to));
        }
        // `source.fixAll` analyzes the text again for each round of fixes:
        // only when it is asked for (an editor asks for the actions of
        // every cursor move, with no `only`, and does not show it then).
        let invoked = params
            .get("context")
            .and_then(|c| c.get("triggerKind"))
            .and_then(Value::as_i64)
            == Some(1);
        let filtered = only.as_deref().is_some_and(|k| !k.is_empty());
        if (filtered || invoked)
            && wants(only.as_deref(), "source.fixAll")
            && let Some(fixed) = self.fix_all(uri, &doc.text, report)
        {
            actions.push(features::fix_all_action(uri, &doc.text, &fixed));
        }
        Ok(Value::Array(actions))
    }

    /// `text` with every safe fix of the linter applied, as `cirka lint
    /// --fix` does: round after round, each analyzed again, until nothing
    /// is left to fix. `None` when there is nothing to fix, or when a round
    /// leaves an error (nothing is offered then, as the command writes
    /// nothing).
    fn fix_all(&self, uri: &str, text: &str, first: &Report) -> Option<String> {
        const ROUNDS: usize = 8;
        let mut text = text.to_string();
        let original = text.clone();
        let mut later: Option<Report> = None;
        for _ in 0..ROUNDS {
            let report: &Report = later.as_ref().unwrap_or(first);
            if report.diags.iter().any(Diagnostic::is_error) {
                return None;
            }
            let fixed =
                cirkalang_lint::apply_fixes(report.syntax, report.file, &text, &report.diags);
            if fixed.text == text {
                break;
            }
            text = fixed.text;
            if self.crashed.contains(&Marker::new(uri, &text)) {
                return None;
            }
            later = Some(self.analyze_marked(uri, &text, Depth::Edit));
        }
        let last: &Report = later.as_ref().unwrap_or(first);
        if text == original || last.diags.iter().any(Diagnostic::is_error) {
            return None;
        }
        Some(text)
    }
}

/// The analysis of the text of `doc`, when it is of the text it holds now:
/// a request never uses places of an older text against a newer one.
fn current(doc: &Document) -> Option<&Report> {
    let report = doc.analysis.as_deref()?;
    let same = report
        .sm
        .get(report.file)
        .is_some_and(|f| f.text == doc.text);
    same.then_some(report)
}

/// Whether the client wants the action kind `kind`: it filters with the
/// kinds `only` (a kind matches itself and the kinds under it, `source`
/// matches `source.fixAll`).
fn wants(only: Option<&[&str]>, kind: &str) -> bool {
    match only {
        None => true,
        Some([]) => true,
        Some(kinds) => kinds.iter().any(|k| {
            kind == *k
                || kind
                    .strip_prefix(*k)
                    .is_some_and(|rest| rest.starts_with('.'))
        }),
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
                ("hoverProvider", Value::from(true)),
                ("definitionProvider", Value::from(true)),
                ("documentSymbolProvider", Value::from(true)),
                ("documentFormattingProvider", Value::from(true)),
                (
                    "codeActionProvider",
                    Value::object([(
                        "codeActionKinds",
                        Value::Array(vec![Value::from("quickfix"), Value::from("source.fixAll")]),
                    )]),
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

fn position(v: Option<&Value>, what: &str) -> Result<Position, RpcError> {
    let v = v.ok_or_else(|| RpcError::params(format!("`{what}` must be a position")))?;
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
            let start = position(r.get("start"), "start")?;
            let end = position(r.get("end"), "end")?;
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

pub(crate) fn range_value(r: Range) -> Value {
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
pub(crate) fn lsp_diagnostics(report: &Report, diags: &[Diagnostic], uri: &str) -> Vec<Value> {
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
        #[cfg(unix)]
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

    fn request(id: i64, method: &str, params: Value) -> Vec<u8> {
        Value::object([
            ("jsonrpc", Value::from("2.0")),
            ("id", Value::from(id)),
            ("method", Value::from(method)),
            ("params", params),
        ])
        .to_string()
        .into_bytes()
    }

    fn pos_value(p: Position) -> Value {
        Value::object([
            ("line", Value::from(p.line)),
            ("character", Value::from(p.character)),
        ])
    }

    /// The position of the first `needle` in `text`, `plus` UTF-16 units
    /// further.
    fn at(text: &str, needle: &str, plus: u32) -> Value {
        let off = text.find(needle).unwrap();
        let p = LineIndex::new(text).position(text, off);
        pos_value(Position::new(p.line, p.character + plus))
    }

    /// The range of `needle` in `text`.
    fn range_of(text: &str, needle: &str) -> Value {
        let a = text.find(needle).unwrap();
        let lx = LineIndex::new(text);
        range_value(lx.range(text, a, a + needle.len()))
    }

    /// Opens `text` as the document `uri` and sends one request about it
    /// to a server reading documents as `host` does: the response.
    fn ask_with(
        host: &dyn Host,
        uri: &str,
        text: &str,
        method: &str,
        extra: Vec<(&str, Value)>,
    ) -> Value {
        let open = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", doc(uri, Some(1), Some(text)))]),
        );
        let mut params = vec![("textDocument", doc(uri, None, None))];
        params.extend(extra);
        let req = request(7, method, Value::object(params));
        let (out, _) = session_with(host, &[INIT, open.as_slice(), req.as_slice()]);
        out.into_iter()
            .find(|m| m.get("id") == Some(&Value::Number("7".into())))
            .expect("a response")
    }

    fn ask(text: &str, method: &str, extra: Vec<(&str, Value)>) -> Value {
        ask_with(&TestHost, URI, text, method, extra)
    }

    fn result(v: &Value) -> &Value {
        v.get("result")
            .unwrap_or_else(|| panic!("an error answer: {v:?}"))
    }

    fn hover_text(v: &Value) -> String {
        result(v)
            .get("contents")
            .and_then(|c| c.get("value"))
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("no hover: {v:?}"))
            .to_string()
    }

    const EDIT_SRC: &str = "module Main;\n\n\
        data Buf -> LType {\n  MkBuf : Int -> Buf;\n}\n\n\
        fn consume(lin b : Buf) -> Int { match b { MkBuf n => n; } }\n\n\
        fn pick(erased n : Int, k : Int) -> Int { k }\n\n\
        fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) { x }\n\n\
        fn main() -> IO () { printInt (clamp 1 5 (pick 0 3)) }\n";

    #[test]
    fn hover_shows_the_signature_and_the_type_of_a_local() {
        let hover = |needle: &str, plus: u32| {
            let params = vec![("position", at(EDIT_SRC, needle, plus))];
            ask(EDIT_SRC, "textDocument/hover", params)
        };
        // A use of a function with a precondition, and its definition.
        let at_use = hover_text(&hover("clamp 1", 1));
        assert!(at_use.starts_with("```cirka\nclamp : "), "{at_use}");
        assert!(at_use.contains("requires"), "{at_use}");
        assert!(at_use.contains("*function* in `Main`"), "{at_use}");
        let at_def = hover_text(&hover("clamp(", 0));
        assert_eq!(at_def, at_use);
        // `lin` and `erased` as the v2 syntax writes them.
        assert!(hover_text(&hover("consume(", 2)).contains("lin b : Buf"));
        assert!(hover_text(&hover("pick(", 2)).contains("erased n : Int"));
        // The data type, and a constructor.
        let data = hover_text(&hover("Buf -> LType", 1));
        assert!(data.contains("Buf : LType"), "{data}");
        assert!(data.contains("*data type*"), "{data}");
        let con = hover_text(&hover("MkBuf n", 1));
        assert!(con.contains("MkBuf : Int -> Buf"), "{con}");
        assert!(con.contains("*constructor*"), "{con}");
        // A parameter at its use: its type, and the range of the name.
        let r = hover("{ x }", 2);
        assert!(hover_text(&r).contains("x : Int"), "{r:?}");
        assert!(hover_text(&r).contains("*local variable*"), "{r:?}");
        let name = result(&r).get("range").unwrap();
        assert_eq!(name, &range_of_use(EDIT_SRC, "{ x }", 2, 1));
        // Not a name; past the end of a line; past the end of the text.
        assert_eq!(result(&hover("fn pick", 2)), &Value::Null);
        let far = vec![("position", pos_value(Position::new(2, 500)))];
        assert_eq!(
            result(&ask(EDIT_SRC, "textDocument/hover", far)),
            &Value::Null
        );
        let far = vec![("position", pos_value(Position::new(999, 0)))];
        assert_eq!(
            result(&ask(EDIT_SRC, "textDocument/hover", far)),
            &Value::Null
        );
    }

    /// The range of `len` units from `needle` plus `plus`.
    fn range_of_use(text: &str, needle: &str, plus: usize, len: usize) -> Value {
        let a = text.find(needle).unwrap() + plus;
        range_value(LineIndex::new(text).range(text, a, a + len))
    }

    #[test]
    fn requests_with_positions_inside_a_surrogate_pair_do_not_panic() {
        let text = "module Main;\n\nfn main() -> IO () { let _s = \"あ𝄞\"; printInt 1 }\n";
        let start = text.find('𝄞').unwrap();
        let p = LineIndex::new(text).position(text, start);
        let inside = pos_value(Position::new(p.line, p.character + 1));
        for method in ["textDocument/hover", "textDocument/definition"] {
            let r = ask(text, method, vec![("position", inside.clone())]);
            assert_eq!(result(&r), &Value::Null, "{method}");
        }
        let range = Value::object([("start", inside.clone()), ("end", inside)]);
        let ctx = Value::object([("diagnostics", Value::Array(Vec::new()))]);
        let r = ask(
            text,
            "textDocument/codeAction",
            vec![("range", range), ("context", ctx)],
        );
        assert_eq!(result(&r), &Value::Array(Vec::new()));
    }

    #[test]
    fn definition_goes_to_the_binder_or_the_definition() {
        let at_def = |needle: &str, plus: u32| {
            let params = vec![("position", at(EDIT_SRC, needle, plus))];
            let r = ask(EDIT_SRC, "textDocument/definition", params);
            result(&r).clone()
        };
        let loc = |range: Value| Value::object([("uri", Value::from(URI)), ("range", range)]);
        // A function: the name in its declaration.
        let want = range_of_use(EDIT_SRC, "fn clamp(", 3, "clamp".len());
        assert_eq!(at_def("clamp 1", 0), loc(want.clone()));
        assert_eq!(at_def("clamp(", 1), loc(want));
        // A constructor in a pattern: the constructor in its type.
        let want = range_of_use(EDIT_SRC, "MkBuf : Int", 0, "MkBuf".len());
        assert_eq!(at_def("MkBuf n", 2), loc(want));
        // A parameter at its use: its binder.
        let want = range_of_use(EDIT_SRC, "x : Int) -> Int requires", 0, 1);
        assert_eq!(at_def("{ x }", 2), loc(want));
        // A pattern variable at its use.
        let want = range_of_use(EDIT_SRC, "MkBuf n =>", 6, 1);
        assert_eq!(at_def("n; }", 0), loc(want));
        // Not on a name.
        assert_eq!(at_def("fn pick", 2), Value::Null);
    }

    #[test]
    fn definition_goes_into_an_imported_module() {
        let dir = temp_dir("definition");
        let lib = dir.join("Lib.cirka");
        let main = dir.join("Main.cirka");
        let lib_text = "module Lib;\n\nfn helper(n : Int) -> Int { n }\n";
        let main_text =
            "module Main;\n\nimport Lib;\n\nfn main() -> IO () { printInt (helper 1) }\n";
        std::fs::write(&lib, lib_text).unwrap();
        std::fs::write(&main, main_text).unwrap();
        let uri = path_to_uri(&main.display().to_string());
        let params = vec![("position", at(main_text, "helper 1", 2))];
        let r = ask_with(
            &TestHost,
            &uri,
            main_text,
            "textDocument/definition",
            params,
        );
        let loc = result(&r);
        let found = loc
            .get("uri")
            .and_then(Value::as_str)
            .and_then(uri_to_path)
            .and_then(|p| std::fs::canonicalize(p).ok());
        assert_eq!(found, std::fs::canonicalize(&lib).ok(), "{r:?}");
        assert_eq!(
            loc.get("range"),
            Some(&range_of_use(lib_text, "fn helper", 3, "helper".len()))
        );
        // The hover on the use shows the signature of the other module.
        let params = vec![("position", at(main_text, "helper 1", 2))];
        let r = ask_with(&TestHost, &uri, main_text, "textDocument/hover", params);
        assert!(hover_text(&r).contains("helper : Int -> Int"), "{r:?}");
        assert!(hover_text(&r).contains("in `Lib`"), "{r:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn symbols_are_the_declarations_in_a_tree() {
        let text = "module Main;\n\n\
            data Color { Red; Green; }\n\n\
            data Shape { Circle Int; Square Int; }\n\n\
            trait Area(a : Type) { fn area(a) -> Int; }\n\n\
            impl Area Shape { fn area(s) { match s { Circle r => r; Square w => w; } } }\n\n\
            fn double(n : Int) -> Int { n + n }\n\n\
            fn main() -> IO () { printInt (double 2) }\n";
        let r = ask(text, "textDocument/documentSymbol", Vec::new());
        let syms = result(&r).as_array().unwrap();
        let name = |s: &Value| s.get("name").and_then(Value::as_str).unwrap().to_string();
        let kind = |s: &Value| s.get("kind").and_then(Value::as_i64).unwrap();
        let kids = |s: &Value| -> Vec<(String, i64)> {
            s.get("children")
                .and_then(Value::as_array)
                .map(|c| c.iter().map(|k| (name(k), kind(k))).collect())
                .unwrap_or_default()
        };
        let top: Vec<(String, i64)> = syms.iter().map(|s| (name(s), kind(s))).collect();
        assert_eq!(
            top,
            [
                ("Color".to_string(), 10),
                ("Shape".to_string(), 23),
                ("Area".to_string(), 11),
                ("impl Area Shape".to_string(), 19),
                ("double".to_string(), 12),
                ("main".to_string(), 12),
            ]
        );
        assert_eq!(
            kids(&syms[0]),
            [("Red".to_string(), 22), ("Green".to_string(), 22)]
        );
        assert_eq!(
            kids(&syms[1]),
            [("Circle".to_string(), 9), ("Square".to_string(), 9)]
        );
        assert_eq!(kids(&syms[2]), [("area".to_string(), 6)]);
        assert_eq!(kids(&syms[3]), [("area".to_string(), 6)]);
        // The range is the whole declaration, the selection its name.
        let double = &syms[4];
        let name_range = range_of_use(text, "fn double", 3, "double".len());
        assert_eq!(double.get("selectionRange"), Some(&name_range));
        let whole = range_of(text, "fn double(n : Int) -> Int { n + n }");
        assert_eq!(double.get("range"), Some(&whole));
        // Every selection is inside its range.
        fn inside(s: &Value) -> bool {
            let at = |v: &Value, k: &str| {
                let q = v.get(k).unwrap();
                (
                    q.get("line").and_then(Value::as_u32).unwrap(),
                    q.get("character").and_then(Value::as_u32).unwrap(),
                )
            };
            let (r, sel) = (s.get("range").unwrap(), s.get("selectionRange").unwrap());
            at(r, "start") <= at(sel, "start")
                && at(sel, "end") <= at(r, "end")
                && s.get("children")
                    .and_then(Value::as_array)
                    .is_none_or(|c| c.iter().all(inside))
        }
        assert!(syms.iter().all(inside), "{r:?}");
        // A document with an error still has its symbols.
        let broken = text.replace("n + n", "n + zzz");
        let r = ask(&broken, "textDocument/documentSymbol", Vec::new());
        assert_eq!(result(&r).as_array().map(<[Value]>::len), Some(6));
    }

    #[test]
    fn formatting_replaces_the_text_or_fails_whole() {
        let messy = "module Main;\n\n\n\nfn main() -> IO ()   { printInt   1 }\n";
        let r = ask(messy, "textDocument/formatting", Vec::new());
        let edits = result(&r).as_array().unwrap();
        assert_eq!(edits.len(), 1, "{r:?}");
        // One edit over the whole text.
        let whole = range_of(messy, messy);
        assert_eq!(edits[0].get("range"), Some(&whole));
        let formatted = edits[0].get("newText").and_then(Value::as_str).unwrap();
        assert_ne!(formatted, messy);
        // Formatted text is left alone.
        let r = ask(formatted, "textDocument/formatting", Vec::new());
        assert_eq!(result(&r), &Value::Array(Vec::new()));
        // A syntax error: an error answer, no edit.
        let r = ask(
            "module Main;\n\nfn f( {\n",
            "textDocument/formatting",
            Vec::new(),
        );
        assert_eq!(error_code(&r), Some(code::REQUEST_FAILED), "{r:?}");
        assert!(r.get("result").is_none());
        let msg = r
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str);
        assert!(
            msg.is_some_and(|m| m.starts_with("cannot format: ")),
            "{r:?}"
        );
        // The legacy syntax is not formatted.
        let legacy = "module Main\n\nmain : IO ()\nmain = printInt 1\n";
        let r = ask_with(
            &TestHost,
            "file:///nowhere/legacy/Main.cirka",
            legacy,
            "textDocument/formatting",
            Vec::new(),
        );
        assert_eq!(error_code(&r), Some(code::REQUEST_FAILED), "{r:?}");
    }

    const UNUSED: &str = "module Main;\n\nfn f(x : Int, y : Int) -> Int { x }\n\nfn main() -> IO () { printInt (f 1 2) }\n";

    fn code_action_params(
        text: &str,
        needle: &str,
        only: Option<&str>,
    ) -> Vec<(&'static str, Value)> {
        let a = at(text, needle, 0);
        let b = at(text, needle, needle.chars().count() as u32);
        let mut ctx = vec![("diagnostics", Value::Array(Vec::new()))];
        if let Some(k) = only {
            ctx.push(("only", Value::Array(vec![Value::from(k)])));
        }
        vec![
            ("range", Value::object([("start", a), ("end", b)])),
            ("context", Value::object(ctx)),
        ]
    }

    #[test]
    fn code_actions_apply_the_suggestions() {
        let actions = |needle: &str, only: Option<&str>| {
            let r = ask(
                UNUSED,
                "textDocument/codeAction",
                code_action_params(UNUSED, needle, only),
            );
            result(&r).as_array().unwrap().to_vec()
        };
        // The unused parameter: a preferred quick fix (a safe fix of the
        // linter) that renames it.
        let got = actions("y :", None);
        let fix = got
            .iter()
            .find(|a| a.get("kind").and_then(Value::as_str) == Some("quickfix"))
            .unwrap_or_else(|| panic!("no quick fix: {got:?}"));
        assert_eq!(fix.get("isPreferred"), Some(&Value::Bool(true)));
        assert!(
            fix.get("diagnostics")
                .and_then(Value::as_array)
                .is_some_and(|d| d.len() == 1)
        );
        let fixed = crate::features::tests::apply(UNUSED, fix);
        assert_eq!(fixed, UNUSED.replace("y : Int", "_y : Int"));
        // `source.fixAll` gives the same text as `cirka lint --fix`.
        let all = actions("main", Some("source.fixAll"));
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!(
            all[0].get("kind").and_then(Value::as_str),
            Some("source.fixAll")
        );
        assert_eq!(
            crate::features::tests::apply(UNUSED, &all[0]),
            UNUSED.replace("y : Int", "_y : Int")
        );
        // Only the kinds asked for; a range that touches no diagnostic.
        assert!(actions("y :", Some("refactor")).is_empty());
        assert!(
            actions("fn main", Some("quickfix")).is_empty(),
            "no diagnostic there"
        );
        // A text without anything to fix has no `source.fixAll`.
        let clean = UNUSED.replace("y : Int", "_y : Int");
        let r = ask(
            &clean,
            "textDocument/codeAction",
            code_action_params(&clean, "main", Some("source.fixAll")),
        );
        assert_eq!(result(&r), &Value::Array(Vec::new()));
    }

    #[test]
    fn the_editor_requests_need_an_open_document_and_their_parameters() {
        let none = Value::object([("uri", Value::from("untitled:none"))]);
        let p = pos_value(Position::new(0, 0));
        let range = Value::object([("start", p.clone()), ("end", p.clone())]);
        let cases = [
            ("textDocument/hover", vec![("position", p.clone())]),
            ("textDocument/definition", vec![("position", p.clone())]),
            ("textDocument/documentSymbol", vec![]),
            ("textDocument/formatting", vec![]),
            ("textDocument/codeAction", vec![("range", range)]),
        ];
        for (method, extra) in cases {
            let mut params = vec![("textDocument", none.clone())];
            params.extend(extra);
            let req = request(7, method, Value::object(params));
            let (out, _) = session(&[INIT, req.as_slice()]);
            assert_eq!(
                error_code(&out[1]),
                Some(code::INVALID_PARAMS),
                "{method}: {out:?}"
            );
        }
        // An open document, but no position.
        let r = ask(EDIT_SRC, "textDocument/hover", Vec::new());
        assert_eq!(error_code(&r), Some(code::INVALID_PARAMS), "{r:?}");
        let r = ask(EDIT_SRC, "textDocument/codeAction", Vec::new());
        assert_eq!(error_code(&r), Some(code::INVALID_PARAMS), "{r:?}");
    }

    #[test]
    fn the_capabilities_name_the_requests_that_work() {
        let (out, _) = session(&[INIT]);
        let caps = out[0]
            .get("result")
            .and_then(|r| r.get("capabilities"))
            .unwrap();
        for k in [
            "hoverProvider",
            "definitionProvider",
            "documentSymbolProvider",
            "documentFormattingProvider",
        ] {
            assert_eq!(caps.get(k), Some(&Value::Bool(true)), "{k}");
        }
        let kinds = caps
            .get("codeActionProvider")
            .and_then(|c| c.get("codeActionKinds"))
            .and_then(Value::as_array)
            .unwrap();
        assert_eq!(kinds.len(), 2);
    }

    /// A text whose analysis stopped a server has no analysis: the
    /// requests that need one answer `null`, and formatting fails.
    #[test]
    fn a_text_that_was_not_analyzed_has_no_answers() {
        let dir = temp_dir("editor-crash");
        let text = EDIT_SRC;
        let host = DirHost(dir.clone());
        // A server reads the markers it finds, and removes them: one for
        // each server.
        let stopped = || Marker::new(URI, text).write(&dir, u32::MAX);
        stopped();
        let hover = vec![("position", at(text, "clamp 1", 1))];
        let r = ask_with(&host, URI, text, "textDocument/hover", hover);
        assert_eq!(result(&r), &Value::Null);
        stopped();
        let r = ask_with(&host, URI, text, "textDocument/documentSymbol", Vec::new());
        assert_eq!(result(&r), &Value::Null);
        stopped();
        let r = ask_with(&host, URI, text, "textDocument/formatting", Vec::new());
        assert_eq!(error_code(&r), Some(code::REQUEST_FAILED), "{r:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hover_on_a_let_needs_the_type_the_elaborator_inferred() {
        let text = "module Main;\n\nfn f(x : Int) -> Int { let y = x + 1; y }\n\n\
                    fn main() -> IO () { printInt (f 1) }\n";
        for (needle, plus) in [("y = x", 0), ("; y }", 2)] {
            let r = ask(
                text,
                "textDocument/hover",
                vec![("position", at(text, needle, plus))],
            );
            let h = hover_text(&r);
            assert!(h.contains("y : Int"), "{needle}: {h}");
        }
    }

    #[test]
    fn hover_falls_back_to_the_source_when_the_program_does_not_elaborate() {
        let text = format!("{EDIT_SRC}\nfn bad() -> Int {{ \"s\" }}\n");
        let hover = |needle: &str, plus: u32| {
            let params = vec![("position", at(&text, needle, plus))];
            hover_text(&ask(&text, "textDocument/hover", params))
        };
        let f = hover("clamp 1", 1);
        assert!(f.starts_with("```cirka\nclamp : "), "{f}");
        assert!(f.contains("lo : Int"), "{f}");
        // A constructor shows its type, not its whole declaration.
        let con = hover("MkBuf n", 1);
        assert!(con.contains("MkBuf : Int -> Buf"), "{con}");
        assert!(!con.contains("MkBuf : MkBuf"), "{con}");
        // A parameter, from its written type.
        assert!(hover("{ x }", 2).contains("x : Int"));
    }

    #[test]
    fn definition_goes_into_the_libraries() {
        let params = vec![("position", at(EDIT_SRC, "printInt", 2))];
        let r = ask(EDIT_SRC, "textDocument/definition", params);
        let uri = result(&r)
            .get("uri")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("no location: {r:?}"));
        assert!(uri.starts_with("file://"), "{uri}");
        assert!(uri.contains("/lib/cirkalang/"), "{uri}");
        assert!(uri.ends_with(".cirka"), "{uri}");
    }

    /// A request after a change is about the new text.
    #[test]
    fn requests_after_a_change_use_the_new_text() {
        let moved = format!("-- a comment\n\n{EDIT_SRC}");
        let open = notification(
            "textDocument/didOpen",
            Value::object([("textDocument", doc(URI, Some(1), Some(EDIT_SRC)))]),
        );
        let change = change_to(URI, 2, &moved);
        let hover = |id: i64, text: &str| {
            let p = Value::object([
                ("textDocument", doc(URI, None, None)),
                ("position", at(text, "clamp 1", 1)),
            ]);
            request(id, "textDocument/hover", p)
        };
        let new_pos = hover(7, &moved);
        let old_pos = hover(8, EDIT_SRC);
        let (out, _) = session(&[
            INIT,
            open.as_slice(),
            change.as_slice(),
            new_pos.as_slice(),
            old_pos.as_slice(),
        ]);
        let answer = |id: &str| {
            out.iter()
                .find(|m| m.get("id") == Some(&Value::Number(id.into())))
                .unwrap()
        };
        assert!(hover_text(answer("7")).starts_with("```cirka\nclamp : "));
        // The old position is two lines up in the new text: not `clamp`.
        let old = answer("8").get("result").unwrap();
        let text = old
            .get("contents")
            .and_then(|c| c.get("value"))
            .and_then(Value::as_str)
            .unwrap_or("");
        assert!(!text.contains("clamp"), "{old:?}");
    }

    #[test]
    fn a_compiler_suggestion_is_a_quick_fix_that_is_not_preferred() {
        let text = "module Main;\n\n\
                    fn main() -> IO () { if (true) { printInt 1 } else { printInt 2 } }\n";
        let a = at(text, "true", 0);
        let b = at(text, "true", 4);
        let params = vec![
            ("range", Value::object([("start", a), ("end", b)])),
            (
                "context",
                Value::object([("diagnostics", Value::Array(Vec::new()))]),
            ),
        ];
        let r = ask(text, "textDocument/codeAction", params);
        let actions = result(&r).as_array().unwrap();
        let fix = actions
            .iter()
            .find(|a| a.get("kind").and_then(Value::as_str) == Some("quickfix"))
            .unwrap_or_else(|| panic!("no quick fix: {actions:?}"));
        assert_eq!(fix.get("isPreferred"), None, "{fix:?}");
        let fixed = crate::features::tests::apply(text, fix);
        assert_eq!(fixed, text.replace("(true)", "(True)"));
        // No `source.fixAll` for a request that does not ask for it, nor
        // for one of a text with an error.
        assert!(
            actions
                .iter()
                .all(|a| a.get("kind") != Some(&Value::from("source.fixAll")))
        );
    }

    #[test]
    fn code_actions_in_the_legacy_syntax() {
        let text = "module Main\n\nf : Int -> Int -> Int\nf x y = x\n\nmain : IO ()\nmain = printInt (f 1 2)\n";
        let params = code_action_params(text, "y = x", None);
        let r = ask_with(
            &TestHost,
            "file:///nowhere/legacy/Main.cirka",
            text,
            "textDocument/codeAction",
            params,
        );
        let actions = result(&r).as_array().unwrap();
        let fix = actions
            .iter()
            .find(|a| a.get("kind").and_then(Value::as_str) == Some("quickfix"))
            .unwrap_or_else(|| panic!("no quick fix: {actions:?}"));
        assert_eq!(fix.get("isPreferred"), Some(&Value::Bool(true)));
        assert_eq!(
            crate::features::tests::apply(text, fix),
            text.replace("f x y = x", "f x _y = x")
        );
    }

    /// `source.fixAll` is computed when asked for: by its kind, or when the
    /// editor invoked the actions (`triggerKind` 1).
    #[test]
    fn fix_all_is_computed_only_when_it_is_asked_for() {
        let with = |ctx: Vec<(&'static str, Value)>| {
            let mut params = code_action_params(UNUSED, "main", None);
            params.pop();
            params.push(("context", Value::object(ctx)));
            let r = ask(UNUSED, "textDocument/codeAction", params);
            result(&r)
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|a| a.get("kind").and_then(Value::as_str).map(str::to_string))
                .collect::<Vec<String>>()
        };
        let none = Value::Array(Vec::new());
        let automatic = with(vec![
            ("diagnostics", none.clone()),
            ("triggerKind", Value::from(2i64)),
        ]);
        assert!(automatic.is_empty(), "{automatic:?}");
        let invoked = with(vec![
            ("diagnostics", none.clone()),
            ("triggerKind", Value::from(1i64)),
        ]);
        assert_eq!(invoked, ["source.fixAll"]);
        let kind = with(vec![
            ("diagnostics", none),
            ("only", Value::Array(vec![Value::from("source")])),
        ]);
        assert_eq!(kind, ["source.fixAll"]);
    }

    #[test]
    fn symbols_of_an_extern_record_have_their_fields() {
        let text = "module Main\n\nimport Foreign\n\nextern \"C\" where\n  struct Pt where\n    x : CInt\n    y : CInt\n";
        let r = ask_with(
            &TestHost,
            "file:///nowhere/legacy/Main.cirka",
            text,
            "textDocument/documentSymbol",
            Vec::new(),
        );
        let syms = result(&r).as_array().unwrap();
        let name = |s: &Value| s.get("name").and_then(Value::as_str).unwrap().to_string();
        let block = syms
            .iter()
            .find(|s| name(s) == "extern \"C\"")
            .unwrap_or_else(|| panic!("no extern block: {r:?}"));
        let pt = &block.get("children").unwrap().as_array().unwrap()[0];
        assert_eq!(
            (name(pt), pt.get("kind").and_then(Value::as_i64)),
            ("Pt".to_string(), Some(23))
        );
        let fields: Vec<(String, i64)> = pt
            .get("children")
            .and_then(Value::as_array)
            .unwrap()
            .iter()
            .map(|f| (name(f), f.get("kind").and_then(Value::as_i64).unwrap()))
            .collect();
        assert_eq!(fields, [("x".to_string(), 8), ("y".to_string(), 8)]);
    }

    #[test]
    fn a_missing_position_is_named() {
        let r = ask(EDIT_SRC, "textDocument/hover", Vec::new());
        let msg = r
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(Value::as_str);
        assert_eq!(msg, Some("`position` must be a position"));
    }

    #[test]
    fn the_source_fallback_gives_each_constructor_its_type() {
        let text = "module Main;\n\n\
            data Color { Red; Green; }\n\n\
            data Pair2(a : Type, b : Type) { MkPair2 a b; }\n\n\
            data Two(a : Type) -> Type { MkTwo : a -> a -> Two a; }\n\n\
            data Endo(a : Type) -> Type { MkEndo (a -> a); }\n\n\
            fn bad() -> Int { \"s\" }\n";
        let hover = |needle: &str| {
            let params = vec![("position", at(text, needle, 1))];
            hover_text(&ask(text, "textDocument/hover", params))
        };
        // No fields: the data type. Two fields: them, then the data type.
        let red = hover("Red;");
        assert!(red.contains("Red : Color"), "{red}");
        let pair = hover("MkPair2 a b");
        assert!(pair.contains("MkPair2 : a -> b -> Pair2 a b"), "{pair}");
        // A written type is printed as written.
        let two = hover("MkTwo :");
        assert!(two.contains("MkTwo : a -> a -> Two a"), "{two}");
        // A field of a function type is in parentheses.
        let endo = hover("MkEndo (");
        assert!(endo.contains("MkEndo : (a -> a) -> Endo a"), "{endo}");
    }

    #[test]
    fn the_source_fallback_reads_a_legacy_constructor() {
        let text = "module Main\n\ndata Handler = MkHandler String (Int -> Int)\n\nbad : Int\nbad = \"s\"\n";
        let uri = "file:///nowhere/legacy/Main.cirka";
        let params = vec![("position", at(text, "MkHandler", 1))];
        let r = ask_with(&TestHost, uri, text, "textDocument/hover", params);
        let h = hover_text(&r);
        assert!(
            h.contains("MkHandler : String -> (Int -> Int) -> Handler"),
            "{h}"
        );
    }

    #[test]
    fn a_clause_head_is_a_name_in_the_legacy_syntax() {
        let text = "module Main\n\ntwice : Int -> Int\ntwice n = n + n\n\nmain : IO ()\nmain = printInt (twice 2)\n";
        let uri = "file:///nowhere/legacy/Main.cirka";
        let at_head = || vec![("position", at(text, "twice n", 1))];
        let r = ask_with(&TestHost, uri, text, "textDocument/hover", at_head());
        assert!(hover_text(&r).contains("twice : Int -> Int"), "{r:?}");
        let r = ask_with(&TestHost, uri, text, "textDocument/definition", at_head());
        let line = result(&r)
            .get("range")
            .and_then(|r| r.get("start"))
            .and_then(|p| p.get("line"))
            .and_then(Value::as_u32);
        assert!(matches!(line, Some(2) | Some(3)), "{r:?}");
    }

    /// The clause of an operator is written `x <+> y = …`, which starts
    /// with an argument: its head is not a place of the name (lsp.md
    /// section 8). The signature and the uses are.
    #[test]
    fn a_legacy_operator_has_no_clause_head() {
        let text = "module Main\n\ninfixl 6 <+>\n\n(<+>) : Int -> Int -> Int\nx <+> y = x + y\n\nmain : IO ()\nmain = printInt (1 <+> 2)\n";
        let uri = "file:///nowhere/legacy/Main.cirka";
        let on = |needle: &str, method: &str| {
            let params = vec![("position", at(text, needle, 1))];
            ask_with(&TestHost, uri, text, method, params)
        };
        let r = on("<+> 2", "textDocument/hover");
        assert!(
            hover_text(&r).contains("(<+>) : Int -> Int -> Int"),
            "{r:?}"
        );
        let r = on("<+> 2", "textDocument/definition");
        assert!(result(&r).get("range").is_some(), "{r:?}");
        let r = on("<+> y =", "textDocument/hover");
        assert_eq!(result(&r), &Value::Null, "the head of the clause");
    }

    #[test]
    fn a_document_that_cannot_be_read_as_a_project_has_no_symbols() {
        let r = ask_with(
            &TestHost,
            "file:///nowhere/bad-project.cirka",
            EDIT_SRC,
            "textDocument/documentSymbol",
            Vec::new(),
        );
        assert_eq!(result(&r), &Value::Null, "{r:?}");
    }

    /// An empty `only` is no filter.
    #[test]
    fn an_empty_only_asks_for_nothing_in_particular() {
        let params = vec![
            (
                "range",
                Value::object([
                    ("start", at(UNUSED, "y :", 0)),
                    ("end", at(UNUSED, "y :", 1)),
                ]),
            ),
            (
                "context",
                Value::object([
                    ("diagnostics", Value::Array(Vec::new())),
                    ("only", Value::Array(Vec::new())),
                ]),
            ),
        ];
        let r = ask(UNUSED, "textDocument/codeAction", params);
        let kinds: Vec<&str> = result(&r)
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a.get("kind").and_then(Value::as_str))
            .collect();
        assert_eq!(kinds, ["quickfix"]);
    }
}
