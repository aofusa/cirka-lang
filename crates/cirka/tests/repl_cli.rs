//! `cirka repl` through its standard input (FEAT-0309, 01-architecture.md
//! §5, ADR-217): stdin is a pipe, so there is no banner and no prompt, and
//! stdout has only what the inputs print. Diagnostics go to stderr, and
//! the loop goes on after them.

use cirka_testkit::{RunOutput, exit_code, run_with_stdin_timeout, work_dir};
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
    // A loop that does not end fails the test: the process is killed.
    let out = run_with_stdin_timeout(cmd, Some(stdin.as_bytes()), WAIT).unwrap();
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

/// Only that the modes are accepted and evaluate: the output is the same.
#[test]
fn every_interp_mode_is_accepted() {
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
    // The parse error is at line 1, the type error at line 3.
    assert!(err.contains("<repl>:1:"), "{err}");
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

/// `run_session` is what `cirka repl` runs, with the streams given
/// (ADR-224): the output of the session is the buffer, nothing is written
/// to the process's stdout, and `:quit` ends the session.
#[test]
fn a_session_runs_in_process_on_the_given_streams() {
    use cirka_driver::repl::{self, Out};
    use std::sync::{Arc, Mutex};
    let mut args = repl::parse_args("cirka", &[]).unwrap();
    args.opts.build_dir = fresh_dir("in-process");
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out: Out = buf.clone();
    let input =
        "fn f(x : Int) -> Int { x + 1 }\nf 1\n:{\nfn g() -> Int {\n  f 2\n}\n:}\ng\n:quit\n9\n";
    let status = repl::run_session(
        &cirka::repl::Cirka,
        args,
        input.as_bytes(),
        false,
        out,
        false,
    );
    assert_eq!(status, 0);
    let got = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
    assert_eq!(got, "2\n3\n");
}

/// `run_session_counted` also says how many errors the session reported
/// (the user guide's doctest fails a transcript that reports one): a bad
/// input and an unknown command count, the output does not.
#[test]
fn a_session_counts_the_errors_it_reports() {
    use cirka_driver::repl::{self, Out};
    use std::sync::{Arc, Mutex};
    let count = |name: &str, input: &str| {
        let mut args = repl::parse_args("cirka", &[]).unwrap();
        args.opts.build_dir = fresh_dir(name);
        let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        let out: Out = buf.clone();
        let r = repl::run_session_counted(
            &cirka::repl::Cirka,
            args,
            input.as_bytes(),
            false,
            out,
            false,
        );
        assert_eq!(r.0, 0);
        r.1
    };
    assert_eq!(count("count-ok", "1 + 1\nfn f() -> Int { 1 }\nf\n"), 0);
    assert!(count("count-bad-input", "1 + 1\nnosuchname + 1\n") > 0);
    assert!(count("count-bad-command", ":nosuchcommand\n") > 0);
}

/// A run that overflows the machine's stack counts too: the session writes
/// `stack overflow` to the standard error directly, not through the
/// emitter. The session runs in a child process (this test binary running
/// only `stack_overflow_child`), so that `CIRKA_STACK_SIZE`, which the
/// machine reads from the environment, can make the stack small.
#[test]
fn a_session_counts_a_stack_overflow() {
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(exe)
        .args(["--exact", "stack_overflow_child"])
        .env("CIRKA_REPL_STACK_CHILD", "1")
        .env("CIRKA_STACK_SIZE", "1M")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}{stderr}");
    assert!(stderr.contains("stack overflow"), "{stdout}{stderr}");
}

/// Run by `a_session_counts_a_stack_overflow` in a child process with a
/// stack of 1M: a deep recursion overflows it (one error, nothing printed),
/// and the next input still runs.
#[test]
fn stack_overflow_child() {
    use cirka_driver::repl::{self, Out};
    use std::sync::{Arc, Mutex};
    if std::env::var_os("CIRKA_REPL_STACK_CHILD").is_none() {
        return;
    }
    let mut args = repl::parse_args("cirka", &[]).unwrap();
    args.opts.build_dir = fresh_dir("count-stack-overflow");
    let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out: Out = buf.clone();
    let input = "fn sumTo(n : Int) -> Int { if (n == 0) { 0 } else { n + sumTo (n - 1) } }\n\
                 sumTo 10000\n\
                 1 + 1\n";
    let r = repl::run_session_counted(
        &cirka::repl::Cirka,
        args,
        input.as_bytes(),
        false,
        out,
        false,
    );
    assert_eq!(r, (0, 1));
    assert_eq!(String::from_utf8_lossy(&buf.lock().unwrap()), "2\n");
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
    // Options of `build` and of native runs are not options of `repl`.
    let out = repl(&["--runtime=debug"], "");
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(
        out.stderr
            .contains("`--runtime=debug` is not an option of `repl`"),
        "{}",
        out.stderr
    );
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

/// A test block is checked before it is kept: a broken one is refused with
/// its diagnostic, and the session still checks.
#[test]
fn a_broken_test_block_is_refused() {
    let out = repl(
        &[],
        "test \"bad\" { 1 + True }
fn one() -> Int { 1 }
:check
one
test \"good\" { pure () }
:check
",
    );
    assert_eq!(out.stdout, "ok\n1\nok\n", "{}", out.stderr);
    assert!(out.stderr.starts_with("error"), "{}", out.stderr);
    assert!(out.stderr.contains("<repl>:1:"), "{}", out.stderr);
    assert_eq!(out.code, 0);
}

/// A value of a type without `Show` is evaluated and shown as
/// `<value> : T` (ADR-217).
#[test]
fn a_value_without_show_is_not_printed() {
    let out = repl(
        &[],
        "data Shape { Circle Int; }
Circle 1
fn same(s : Shape) -> Shape { s }
same (Circle 2)
1
",
    );
    assert_eq!(
        out.stdout, "<value> : Shape\n<value> : Shape\n1\n",
        "{}",
        out.stderr
    );
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

/// An input that defines several names is replaced as a whole when one
/// of them is defined again; the rest it defined goes, with a note.
#[test]
fn an_input_of_several_definitions_is_replaced_as_a_whole() {
    let out = repl(
        &[],
        ":{
fn a() -> Int { 1 }
fn b() -> Int { 2 }
:}
fn a() -> Int { 3 }
a
b
",
    );
    assert_eq!(out.stdout, "3\n", "{}", out.stderr);
    assert!(
        out.stderr.contains(
            "note: `a`, `b` (line 2) is replaced: the same input defined `b`, which is removed too"
        ),
        "{}",
        out.stderr
    );
    // `b` is gone: its use is an error at line 7.
    assert!(out.stderr.contains("<repl>:7:"), "{}", out.stderr);
    assert_eq!(out.code, 0);
}

/// A definition of the session named like a function that the generated
/// `main` uses does not capture it: values are still shown by the
/// library's `print`, and actions end with the library's `pure`.
#[test]
fn definitions_named_print_and_pure_do_not_capture_the_probe() {
    let out = repl(
        &[],
        "fn print() -> Int { 5 }
fn pure() -> Int { 6 }
print
pure
7
Prelude.print (8)
",
    );
    assert_eq!(out.stdout, "5\n6\n7\n8\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

/// The names of the generated `main` and probe cannot be defined.
#[test]
fn names_of_the_session_are_refused() {
    let out = repl(&[], "fn it() -> Int { 1 }\nlet main = 2\n1\n");
    assert_eq!(out.stdout, "1\n", "{}", out.stderr);
    assert!(
        out.stderr
            .contains("cirka: `it` cannot be defined in the repl\n"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("cirka: `main` cannot be defined in the repl\n"),
        "{}",
        out.stderr
    );
    assert_eq!(out.code, 0);
}

#[test]
fn verify_and_help() {
    let out = repl(&[], ":verify\n:help\n");
    // `ok`, or what `cirka check` says when Z3 is missing.
    let help = out.stdout.find("commands:\n  EXPR").expect("the help");
    let before = &out.stdout[..help];
    assert!(
        before == "ok\n" || !out.stderr.is_empty(),
        "{}{}",
        out.stdout,
        out.stderr
    );
    assert!(!out.stderr.contains("internal compiler error"));
    assert_eq!(out.code, 0);
}

#[test]
fn reload_needs_a_loaded_file_and_load_drops_definitions() {
    let dir = fresh_dir("drop");
    let file = dir.join("Shapes.cirka");
    std::fs::write(&file, "module Shapes;\n\nfn size() -> Int { 7 }\n").unwrap();
    let out = repl(
        &[],
        &format!(
            ":reload\nfn one() -> Int {{ 1 }}\n:load {}\none\nsize\n",
            file.display()
        ),
    );
    assert_eq!(out.stdout, "7\n", "{}", out.stderr);
    assert!(
        out.stderr.contains("cirka: no file is loaded\n"),
        "{}",
        out.stderr
    );
    // `one` was dropped by `:load`: its use (line 4) is an error.
    assert!(out.stderr.contains("<repl>:4:"), "{}", out.stderr);
    assert_eq!(out.code, 0);
}

/// A file that no longer checks is not read again: the session keeps the
/// text it had.
#[test]
fn reload_keeps_the_old_text_when_the_new_one_is_wrong() {
    let dir = fresh_dir("bad-reload");
    let file = dir.join("Shapes.cirka");
    std::fs::write(&file, "module Shapes;\n\nfn size() -> Int { 1 }\n").unwrap();
    let mut live = Live::start(&["repl", file.to_str().unwrap()]);
    live.send("size\n");
    assert_eq!(live.line(), "1");
    std::fs::write(&file, "module Shapes;\n\nfn size() -> Int { True }\n").unwrap();
    live.send(":reload\nsize\n");
    assert_eq!(live.line(), "1");
    let (code, rest, err) = live.finish();
    assert_eq!((code, rest.as_str()), (0, ""));
    assert!(err.contains("Shapes.cirka:3:"), "{err}");
}

/// A file in the legacy syntax is loaded in its own syntax (ADR-218), and
/// the file is also an argument of the command.
#[test]
fn a_legacy_file_is_loaded_and_the_file_argument_loads() {
    let dir = fresh_dir("legacy");
    let old = dir.join("Old.cirka");
    std::fs::write(&old, "module Old\n\nf : Int\nf = 1\n").unwrap();
    let out = repl(&[], &format!(":load {}\nf\n", old.display()));
    assert_eq!(out.stdout, "1\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    let new = dir.join("New.cirka");
    std::fs::write(&new, "module New;\n\nfn two() -> Int { 2 }\n").unwrap();
    let out = repl(&[new.to_str().unwrap()], "two\n");
    assert_eq!(out.stdout, "2\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

#[test]
fn json_diagnostics_and_an_input_that_is_not_finished() {
    let out = repl(&["--error-format=json"], "1 + True\n2\n");
    assert_eq!(out.stdout, "2\n", "{}", out.stderr);
    assert!(
        out.stderr.starts_with("{\"type\":\"diagnostic\"")
            && out.stderr.contains("\"severity\":\"error\""),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("\"type\":\"summary\""),
        "{}",
        out.stderr
    );
    assert_eq!(out.code, 0);
    // The end of the input in the middle of an input: an error, not a hang.
    let out = repl(&[], "(open");
    assert_eq!((out.code, out.stdout.as_str()), (0, ""));
    assert!(out.stderr.starts_with("error"), "{}", out.stderr);
}
