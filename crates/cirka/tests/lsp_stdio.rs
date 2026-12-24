//! `cirka lsp` as a process (FEAT-0311, P2A-S1): real framed JSON-RPC
//! messages on stdin, the answers and the diagnostics on stdout, nothing
//! else on stdout, and the exit codes of LSP.

mod support;

use cirka_testkit::{RunOutput, run_with_stdin, work_dir};
use std::path::{Path, PathBuf};
use std::process::Command;
use support::Json;

/// A module with one error: `zzz` is not defined. The string before it has
/// a character of 1 UTF-16 unit and 3 bytes (`あ`) and one of 2 units and
/// 4 bytes (`𝄞`), so that `zzz` is at character 46 of line 2 (0-based) in
/// UTF-16, not at its byte column (50) or its scalar column (45).
const BROKEN: &str = "module Main;\n\nfn main() -> IO () { let _s = \"あ𝄞\"; printInt zzz }\n";

/// [`BROKEN`] fixed: no diagnostic at all (`_s` is not reported).
const FIXED: &str = "module Main;\n\nfn main() -> IO () { let _s = \"あ𝄞\"; printInt 1 }\n";

/// An empty work directory for `case`.
fn dir(case: &str) -> PathBuf {
    let d = work_dir("cirka-lsp-stdio", case);
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The `file:` URI of the absolute path `p`.
fn uri(p: &Path) -> String {
    let mut out = String::from("file://");
    for b in p.display().to_string().bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A JSON string literal.
fn js(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One message with its header.
fn frame(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

fn frames(bodies: &[&[u8]]) -> Vec<u8> {
    bodies.iter().flat_map(|&b| frame(b)).collect()
}

/// Runs `cirka lsp` in `dir` with `input` on stdin, with its crash
/// markers under `dir` (lsp.md section 6). A server that ends normally
/// leaves no marker.
fn lsp(dir: &Path, input: &[u8]) -> RunOutput {
    let run = dir.join(".run");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("lsp")
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("XDG_RUNTIME_DIR", &run);
    let out = run_with_stdin(cmd, Some(input)).unwrap();
    assert_eq!(markers(&run), Vec::<String>::new());
    out
}

/// The files in the marker directories under `run`.
fn markers(run: &Path) -> Vec<String> {
    let Ok(dirs) = std::fs::read_dir(run.join("cirka-lsp")) else {
        return Vec::new();
    };
    dirs.flatten()
        .filter_map(|d| std::fs::read_dir(d.path()).ok())
        .flat_map(|files| files.flatten())
        .map(|f| f.file_name().to_string_lossy().into_owned())
        .collect()
}

/// The messages on stdout. Everything on it must be a framed message.
fn messages(stdout: &str) -> Vec<Json> {
    let mut rest = stdout;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (header, after) = rest
            .split_once("\r\n\r\n")
            .unwrap_or_else(|| panic!("not a framed message on stdout: {rest:?}"));
        let len: usize = header
            .strip_prefix("Content-Length: ")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("bad header {header:?}"));
        let (body, next) = after.split_at(len);
        out.push(Json::parse(body).unwrap_or_else(|e| panic!("{e}: {body}")));
        rest = next;
    }
    out
}

const INIT: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":null,"capabilities":{}}}"#;
const INITIALIZED: &str = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
const SHUTDOWN: &str = r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#;
const EXIT: &str = r#"{"jsonrpc":"2.0","method":"exit"}"#;

fn did_open(uri: &str, version: i64, text: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":{},"languageId":"cirka","version":{version},"text":{}}}}}}}"#,
        js(uri),
        js(text)
    )
}

fn did_change(uri: &str, version: i64, text: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/didChange","params":{{"textDocument":{{"uri":{},"version":{version}}},"contentChanges":[{{"text":{}}}]}}}}"#,
        js(uri),
        js(text)
    )
}

fn method(m: &Json) -> Option<&str> {
    m.get("method").and_then(Json::str)
}

fn error_code(m: &Json) -> Option<f64> {
    match m.get("error")?.get("code")? {
        Json::Num(n) => Some(*n),
        _ => None,
    }
}

/// The diagnostics of a `publishDiagnostics`: code, and range as (start
/// line, start character, end line, end character).
fn diagnostics(m: &Json) -> Vec<(String, [usize; 4])> {
    assert_eq!(method(m), Some("textDocument/publishDiagnostics"), "{m:?}");
    let params = m.get("params").unwrap();
    params
        .get("diagnostics")
        .unwrap()
        .arr()
        .iter()
        .map(|d| {
            let r = d.get("range").unwrap();
            let at = |p: &str, k: &str| {
                r.get(p)
                    .and_then(|p| p.get(k))
                    .and_then(Json::usize)
                    .unwrap()
            };
            (
                d.get("code").and_then(Json::str).unwrap_or("").to_string(),
                [
                    at("start", "line"),
                    at("start", "character"),
                    at("end", "line"),
                    at("end", "character"),
                ],
            )
        })
        .collect()
}

#[test]
fn diagnostics_follow_the_edits() {
    let d = dir("session");
    let main = d.join("Main.cirka");
    std::fs::write(&main, BROKEN).unwrap();
    let u = uri(&main);
    let open = did_open(&u, 1, BROKEN);
    let change = did_change(&u, 2, FIXED);
    let save = text_document_only("textDocument/didSave", &u);
    let close = text_document_only("textDocument/didClose", &u);
    let input = frames(&[
        INIT.as_bytes(),
        INITIALIZED.as_bytes(),
        open.as_bytes(),
        change.as_bytes(),
        save.as_bytes(),
        close.as_bytes(),
        SHUTDOWN.as_bytes(),
        EXIT.as_bytes(),
    ]);
    let out = lsp(&d, &input);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let ms = messages(&out.stdout);
    assert_eq!(ms.len(), 6, "{ms:?}\n{}", out.stderr);
    // initialize: the capabilities.
    assert_eq!(ms[0].get("id").and_then(Json::usize), Some(1));
    let caps = ms[0]
        .get("result")
        .and_then(|r| r.get("capabilities"))
        .unwrap();
    assert_eq!(
        caps.get("positionEncoding").and_then(Json::str),
        Some("utf-16")
    );
    let sync = caps.get("textDocumentSync").unwrap();
    assert_eq!(sync.get("change").and_then(Json::usize), Some(1));
    assert_eq!(sync.get("openClose"), Some(&Json::Bool(true)));
    // didOpen: the error, in UTF-16 units.
    assert_eq!(
        ms[1]
            .get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Json::str),
        Some(u.as_str())
    );
    assert_eq!(
        ms[1]
            .get("params")
            .and_then(|p| p.get("version"))
            .and_then(Json::usize),
        Some(1)
    );
    assert_eq!(diagnostics(&ms[1]), [("E1101".to_string(), [2, 46, 2, 49])]);
    let diag = &ms[1]
        .get("params")
        .unwrap()
        .get("diagnostics")
        .unwrap()
        .arr()[0];
    assert_eq!(diag.get("severity").and_then(Json::usize), Some(1));
    assert!(
        diag.get("message")
            .and_then(Json::str)
            .is_some_and(|m| m.starts_with("`zzz` is not defined")),
        "{diag:?}"
    );
    // didChange fixes it.
    assert!(diagnostics(&ms[2]).is_empty(), "{:?}", ms[2]);
    assert_eq!(
        ms[2]
            .get("params")
            .and_then(|p| p.get("version"))
            .and_then(Json::usize),
        Some(2)
    );
    // didSave runs the full checks (`--contracts=verify`) on the fixed
    // text: nothing; the version is that of the last change.
    assert!(diagnostics(&ms[3]).is_empty(), "{:?}", ms[3]);
    assert_eq!(version(&ms[3]), Some(2));
    // didClose clears the diagnostics; no version.
    assert!(diagnostics(&ms[4]).is_empty(), "{:?}", ms[4]);
    assert_eq!(version(&ms[4]), None);
    assert_eq!(
        ms[4]
            .get("params")
            .and_then(|p| p.get("uri"))
            .and_then(Json::str),
        Some(u.as_str())
    );
    // shutdown.
    assert_eq!(ms[5].get("id").and_then(Json::usize), Some(2));
    assert_eq!(ms[5].get("result"), Some(&Json::Null));
}

/// The `version` of a publishDiagnostics.
fn version(m: &Json) -> Option<usize> {
    m.get("params")
        .and_then(|p| p.get("version"))
        .and_then(Json::usize)
}

/// A notification whose only parameter is the document `uri`.
fn text_document_only(method: &str, uri: &str) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","method":"{method}","params":{{"textDocument":{{"uri":{}}}}}}}"#,
        js(uri)
    )
}

/// Invalid JSON, invalid UTF-8, a header without a length, an unknown
/// method, notifications out of order or with wrong parameters, and
/// truncated sources: answered or logged, and the server goes on.
#[test]
fn never_panics_on_bad_input() {
    let d = dir("bad-input");
    let main = d.join("Main.cirka");
    let u = uri(&main);
    let src = "module Main;\n\n-- あ𝄞\ndata T { A; B Int; }\n\n\
               fn f(t : T) -> Int {\n  match t { A => 0; B n => n + 1; }\n}\n\n\
               fn main() -> IO () { printInt (f (B 2)) }\n";
    let mut bodies: Vec<Vec<u8>> = vec![
        // Before initialize: a request is an error, a notification is
        // dropped.
        br#"{"jsonrpc":"2.0","id":10,"method":"textDocument/hover","params":{}}"#.to_vec(),
        did_open(&u, 1, "x").into_bytes(),
        INIT.as_bytes().to_vec(),
        INITIALIZED.as_bytes().to_vec(),
        b"{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"\xff\xfe\"}".to_vec(),
        b"{\"jsonrpc\":\"2.0\",".to_vec(),
        br#"{"jsonrpc":"2.0","id":12,"method":"no/such/method","params":[]}"#.to_vec(),
        did_change(&u, 2, "y").into_bytes(),
        br#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":5,"text":[]}}}"#.to_vec(),
        br#"{"jsonrpc":"2.0","method":"textDocument/didChange","params":"nothing"}"#.to_vec(),
        br#"{"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":"file:///never/opened.cirka"}}}"#.to_vec(),
    ];
    // Every prefix of a program, cut at each line.
    let mut cuts: Vec<usize> = src.match_indices('\n').map(|(i, _)| i).collect();
    cuts.push(src.len());
    for (k, i) in cuts.iter().enumerate() {
        let text = &src[..*i];
        let msg = if k == 0 {
            did_open(&u, 3, text)
        } else {
            did_change(&u, 3 + k as i64, text)
        };
        bodies.push(msg.into_bytes());
    }
    bodies.push(SHUTDOWN.as_bytes().to_vec());
    bodies.push(EXIT.as_bytes().to_vec());
    let refs: Vec<&[u8]> = bodies.iter().map(Vec::as_slice).collect();
    let mut input = frames(&refs[..4]);
    // A header without Content-Length is skipped.
    input.extend_from_slice(b"Content-Type: x\r\n\r\n");
    input.extend(frames(&refs[4..]));
    let out = lsp(&d, &input);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let ms = messages(&out.stdout);
    let errors: Vec<(Option<usize>, Option<f64>)> = ms
        .iter()
        .filter(|m| m.get("error").is_some())
        .map(|m| (m.get("id").and_then(Json::usize), error_code(m)))
        .collect();
    assert_eq!(
        errors,
        [
            (Some(10), Some(-32002.0)),
            (None, Some(-32700.0)),
            (None, Some(-32700.0)),
            (Some(12), Some(-32601.0)),
        ],
        "{ms:?}"
    );
    // One publishDiagnostics for each cut, the last without diagnostics.
    let published: Vec<&Json> = ms
        .iter()
        .filter(|m| method(m) == Some("textDocument/publishDiagnostics"))
        .collect();
    assert_eq!(published.len(), cuts.len(), "{ms:?}");
    let last = published.last().unwrap();
    assert!(diagnostics(last).is_empty(), "{last:?}");
    assert!(diagnostics(published[0]).iter().all(|(_, r)| r[0] <= 1));
    assert!(out.stderr.contains("not open"), "{}", out.stderr);
    assert!(
        out.stderr.contains("without Content-Length"),
        "{}",
        out.stderr
    );
}

#[test]
fn exit_codes_follow_lsp() {
    let d = dir("exit");
    // `exit` without `shutdown`: 1.
    let out = lsp(&d, &frames(&[INIT.as_bytes(), EXIT.as_bytes()]));
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(messages(&out.stdout).len(), 1);
    // The end of the input without `exit`: 0 after `shutdown`, else 1.
    let out = lsp(&d, &frames(&[INIT.as_bytes(), SHUTDOWN.as_bytes()]));
    assert_eq!(out.code, 0, "{}", out.stderr);
    let out = lsp(&d, b"");
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(out.stdout, "");
    // A header with a length that is not a number: its content runs into
    // the next header, and the next messages are still answered.
    let mut input = b"Content-Length: x\r\n\r\n{}".to_vec();
    input.extend(frames(&[
        INIT.as_bytes(),
        SHUTDOWN.as_bytes(),
        EXIT.as_bytes(),
    ]));
    let out = lsp(&d, &input);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(messages(&out.stdout).len(), 2, "{}", out.stderr);
    // A request after `shutdown` is an error; `exit` still exits.
    let input = frames(&[
        INIT.as_bytes(),
        SHUTDOWN.as_bytes(),
        br#"{"jsonrpc":"2.0","id":3,"method":"shutdown"}"#,
        EXIT.as_bytes(),
    ]);
    let out = lsp(&d, &input);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let ms = messages(&out.stdout);
    assert_eq!(error_code(&ms[2]), Some(-32600.0));
    // Arguments.
    let out = lsp(
        &d,
        &frames(&[INIT.as_bytes(), SHUTDOWN.as_bytes(), EXIT.as_bytes()]),
    );
    assert_eq!(out.code, 0);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.args(["lsp", "--bogus"]).current_dir(&d);
    let out = run_with_stdin(cmd, None).unwrap();
    assert_eq!(out.code, 2);
    assert_eq!(out.stdout, "");
}
