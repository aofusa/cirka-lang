//! `cirka repl` through its standard input (FEAT-0309, 01-architecture.md
//! §5, ADR-217): stdin is a pipe, so there is no banner and no prompt, and
//! stdout has only what the inputs print. Diagnostics go to stderr, and
//! the loop goes on after them.

use cirka_testkit::{RunOutput, exit_code, run_with_stdin, work_dir};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// The longest wait for an output: a broken loop fails the test instead
/// of hanging.
const WAIT: Duration = Duration::from_secs(60);

/// A new, empty work directory.
fn fresh_dir(what: &str) -> PathBuf {
    static CASE: AtomicUsize = AtomicUsize::new(0);
    let dir = work_dir(
        "cirka-repl-cli",
        &format!("{what}-{}", CASE.fetch_add(1, Ordering::Relaxed)),
    );
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `cirka repl args` on `stdin` in an empty work directory, where it
/// writes nothing.
fn repl(args: &[&str], stdin: &str) -> RunOutput {
    let cwd = fresh_dir("run");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("repl")
        .args(args)
        .current_dir(&cwd)
        .env_remove("CIRKA_LEAK_CHECK");
    let out = run_with_stdin(cmd, Some(stdin.as_bytes())).unwrap();
    let left: Vec<_> = std::fs::read_dir(&cwd)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "the repl wrote {left:?}");
    out
}

/// A `cirka` process whose input is written while it runs.
struct Live {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Live {
    fn start(args: &[&str]) -> Live {
        let cwd = fresh_dir("live");
        let mut child = Command::new(env!("CARGO_BIN_EXE_cirka"))
            .args(args)
            .current_dir(&cwd)
            .env_remove("CIRKA_LEAK_CHECK")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        let stdin = child.stdin.take();
        Live {
            child,
            stdin,
            lines,
        }
    }

    fn send(&mut self, text: &str) {
        let si = self.stdin.as_mut().unwrap();
        si.write_all(text.as_bytes()).unwrap();
        si.flush().unwrap();
    }

    fn line(&self) -> String {
        self.lines
            .recv_timeout(WAIT)
            .expect("a line of output in time")
    }

    /// Closes the input and waits for the end: the exit code, the rest of
    /// stdout and stderr.
    fn finish(mut self) -> (i32, String, String) {
        drop(self.stdin.take());
        let deadline = Instant::now() + WAIT;
        let status = loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                break s;
            }
            assert!(Instant::now() < deadline, "the process did not end in time");
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut err = String::new();
        if let Some(mut e) = self.child.stderr.take() {
            e.read_to_string(&mut err).unwrap();
        }
        let mut rest = String::new();
        while let Ok(l) = self.lines.recv_timeout(WAIT) {
            rest.push_str(&l);
            rest.push('\n');
        }
        (exit_code(status), rest, err)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn definitions_and_expressions() {
    let out = repl(
        &[],
        "fn double(x : Int) -> Int { x * 2 }
data Shape { Circle Int; Rect Int Int; }
fn area(s : Shape) -> Int {
  match s {
    Circle r => 3 * r * r;
    Rect w h => w * h;
  }
}
let n = double 21
n
area (Rect 2 3)
double n
putStrLn \"hello\"
let m : Int = n + 1;
m
",
    );
    assert_eq!(out.stdout, "42\n6\n84\nhello\n43\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

#[test]
fn every_mode_evaluates() {
    for mode in ["--interp", "--interp=fast", "--interp=safe"] {
        let out = repl(&[mode], "fn f(x : Int) -> Int { x + 1 }\nf 1\n");
        assert_eq!(out.stdout, "2\n", "{mode}: {}", out.stderr);
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{mode}");
    }
}

/// A new definition replaces the old one of the same name; a definition
/// that no longer checks with it is removed, with a note (ADR-217).
#[test]
fn redefinitions_replace() {
    let out = repl(
        &[],
        "fn f(x : Int) -> Int { x + 1 }
fn g(x : Int) -> Int { f x * 10 }
g 1
fn f(x : Int) -> Int { x + 2 }
g 1
fn f(b : Bool) -> Bool { b }
g 1
f True
",
    );
    assert_eq!(out.stdout, "20\n30\nTrue\n", "{}", out.stderr);
    assert!(
        out.stderr
            .contains("note: `g` (line 2) is removed: it does not check with the new definition"),
        "{}",
        out.stderr
    );
    // `g` is gone: its use is an error at line 7.
    assert!(out.stderr.contains("<repl>:7:"), "{}", out.stderr);
    assert_eq!(out.code, 0);
}

#[test]
fn type_command() {
    let out = repl(
        &[],
        ":type 1 + 2
fn double(x : Int) -> Int { x * 2 }
:type double 3
:t [True]
:type double
",
    );
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{}{}", out.stdout, out.stderr);
    assert_eq!(lines[0], "1 + 2 : Int");
    assert_eq!(lines[1], "double 3 : Int");
    assert_eq!(lines[2], "[True] : List Bool");
    assert!(
        lines[3].starts_with("double : ") && lines[3].contains("Int"),
        "{}",
        lines[3]
    );
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

/// `:load` makes a file the base; `:reload` reads it again after it
/// changed. The definitions of the session hide the base's.
#[test]
fn load_and_reload() {
    let dir = fresh_dir("base");
    let file = dir.join("Shapes.cirka");
    std::fs::write(&file, "module Shapes;\n\nfn size() -> Int { 1 }\n").unwrap();
    let mut live = Live::start(&["repl"]);
    live.send(&format!(":load {}\nsize\n", file.display()));
    assert_eq!(live.line(), "1");
    std::fs::write(
        &file,
        "module Shapes;\n\nfn size() -> Int { 2 }\nfn twice(x : Int) -> Int { x * 2 }\n",
    )
    .unwrap();
    live.send("size\n:reload\nsize\ntwice size\nfn size() -> Int { 5 }\ntwice size\n");
    // Until `:reload`, the session keeps the text it read.
    assert_eq!(live.line(), "1");
    assert_eq!(live.line(), "2");
    assert_eq!(live.line(), "4");
    assert_eq!(live.line(), "10");
    let (code, rest, err) = live.finish();
    assert_eq!((code, rest.as_str(), err.as_str()), (0, "", ""));
}

/// A file that does not check is not loaded: the session stays as it was.
#[test]
fn a_file_with_errors_is_not_loaded() {
    let dir = fresh_dir("bad-base");
    let file = dir.join("Bad.cirka");
    std::fs::write(&file, "module Bad;\n\nfn size() -> Int { True }\n").unwrap();
    let out = repl(
        &[],
        &format!("fn one() -> Int {{ 1 }}\n:load {}\none\n", file.display()),
    );
    assert_eq!(out.stdout, "1\n", "{}", out.stderr);
    assert!(out.stderr.contains("Bad.cirka:3:"), "{}", out.stderr);
    assert_eq!(out.code, 0);
}

#[test]
fn stats_after_an_evaluation() {
    let out = repl(
        &[],
        ":stats
data Box { MkBox Int; }
fn unbox(b : Box) -> Int { match b { MkBox x => x; } }
unbox (MkBox 7)
:stats
",
    );
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines[..2], ["no evaluation yet", "7"], "{}", out.stderr);
    let names: Vec<&str> = lines[2..]
        .iter()
        .map(|l| l.split(':').next().unwrap())
        .collect();
    assert_eq!(
        names,
        ["allocations", "frees", "most live", "leaked", "steps"]
    );
    assert!(lines.contains(&"leaked: 0"), "{}", out.stdout);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

/// Each invalid input gives a diagnostic, and a later input still works.
#[test]
fn invalid_inputs_do_not_stop_the_loop() {
    let out = repl(
        &[],
        "fn broken( -> Int

1 + True
:bogus
:load /nonexistent/Missing.cirka

:type
1 + 1
",
    );
    assert_eq!(out.stdout, "2\n", "{}", out.stderr);
    let err = &out.stderr;
    assert!(err.starts_with("error"), "{err}");
    assert!(err.contains("<repl>:3:"), "{err}");
    assert!(
        err.contains("cirka: unknown command `:bogus`\n`:help` lists the commands\n"),
        "{err}"
    );
    assert!(
        err.contains("cirka: cannot read /nonexistent/Missing.cirka: "),
        "{err}"
    );
    assert!(err.contains("cirka: `:type` needs an argument\n"), "{err}");
    assert!(!err.contains("internal compiler error"), "{err}");
    assert_eq!(out.code, 0);
}

#[test]
fn quit_and_the_end_of_the_input_leave_with_zero() {
    let out = repl(&[], "1\n:quit\n2\n");
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "1\n", "")
    );
    let out = repl(&[], "3");
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "3\n", "")
    );
    let out = repl(&[], "");
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
}

#[test]
fn blocks_and_check() {
    let out = repl(
        &[],
        ":{
fn sumTo(n : Int) -> Int {

  if (n == 0) { 0 } else { n + sumTo (n - 1) }
}
:}
sumTo 4
:check
",
    );
    assert_eq!(out.stdout, "10\nok\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

#[test]
fn usage_errors() {
    let out = repl(&["--bogus"], "");
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains("unknown option `--bogus`"),
        "{}",
        out.stderr
    );
    // A front end option is checked when the session starts.
    let out = repl(&["--contracts=maybe"], "1\n");
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
    assert!(
        out.stderr.contains("unknown contracts mode"),
        "{}",
        out.stderr
    );
}
