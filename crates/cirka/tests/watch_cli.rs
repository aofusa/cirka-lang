//! `cirka run --interp --watch` and `cirka test --interp --watch`
//! (FEAT-0309, 01-architecture.md §5, ADR-219): after a run, a change of
//! the source runs it again. `CIRKA_WATCH_RUNS=2` stops the watch after
//! the second run, so the tests end by themselves; every wait is bounded.

use cirka_testkit::{exit_code, run_with_stdin_timeout, work_dir};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(60);

fn fresh_dir(what: &str) -> PathBuf {
    let dir = work_dir("cirka-watch-cli", what);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A `cirka … --watch` process and the lines of its stdout.
struct Watch {
    child: Child,
    lines: Receiver<String>,
}

impl Watch {
    fn start(args: &[&str], cwd: &Path) -> Watch {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cirka"))
            .args(args)
            .current_dir(cwd)
            .env_remove("CIRKA_LEAK_CHECK")
            .env("CIRKA_WATCH_RUNS", "2")
            .stdin(Stdio::null())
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
        Watch { child, lines }
    }

    fn line(&self) -> String {
        self.lines
            .recv_timeout(WAIT)
            .expect("a line of output in time")
    }

    /// Waits for the end: the exit code, the rest of stdout and stderr.
    fn finish(mut self) -> (i32, String, String) {
        let deadline = Instant::now() + WAIT;
        let status = loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                break s;
            }
            assert!(Instant::now() < deadline, "the watch did not stop in time");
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

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const SEPARATOR: &str = "--- cirka: a source file changed, running again ---\n";

#[test]
fn run_watch_runs_again_after_a_change() {
    let dir = fresh_dir("run-src");
    let file = dir.join("Main.cirka");
    std::fs::write(&file, "fn main() -> IO () { putStrLn \"one\" }\n").unwrap();
    let cwd = fresh_dir("run-cwd");
    let w = Watch::start(
        &["run", "--interp", "--watch", file.to_str().unwrap()],
        &cwd,
    );
    assert_eq!(w.line(), "one");
    // Another length: a change even within the same modification time.
    std::fs::write(&file, "fn main() -> IO () { putStrLn \"second\" }\n").unwrap();
    assert_eq!(w.line(), "second");
    let (code, rest, err) = w.finish();
    assert_eq!((code, rest.as_str(), err.as_str()), (0, "", SEPARATOR));
}

/// An error does not stop the watch; the status is the last run's.
#[test]
fn run_watch_goes_on_after_an_error() {
    let dir = fresh_dir("error-src");
    let file = dir.join("Main.cirka");
    std::fs::write(&file, "fn main() -> IO () { putStrLn \"before\" }\n").unwrap();
    let cwd = fresh_dir("error-cwd");
    let w = Watch::start(
        &["run", "--interp=safe", "--watch", file.to_str().unwrap()],
        &cwd,
    );
    assert_eq!(w.line(), "before");
    std::fs::write(&file, "fn main() -> IO () { putStrLn 42 }\n").unwrap();
    let (code, rest, err) = w.finish();
    assert_eq!((code, rest.as_str()), (1, ""));
    assert!(err.starts_with(SEPARATOR), "{err}");
    assert!(err.contains("Main.cirka:1:"), "{err}");
}

#[test]
fn test_watch_runs_the_tests_again() {
    let dir = fresh_dir("test-src");
    let file = dir.join("Main.cirka");
    let one = "fn main() -> IO () { pure () }\n\ntest \"first\" { pure () }\n";
    std::fs::write(&file, one).unwrap();
    let cwd = fresh_dir("test-cwd");
    let w = Watch::start(
        &["test", "--interp", "--watch", file.to_str().unwrap()],
        &cwd,
    );
    assert_eq!(w.line(), "running 1 tests");
    std::fs::write(&file, format!("{one}\ntest \"second\" {{ pure () }}\n")).unwrap();
    // The rest of the first report, then the second.
    let mut seen = Vec::new();
    loop {
        let l = w.line();
        if l == "running 2 tests" {
            break;
        }
        seen.push(l);
    }
    assert!(
        seen.iter()
            .any(|l| l.starts_with("test result: ok. 1 passed")),
        "{seen:?}"
    );
    let (code, rest, _) = w.finish();
    assert_eq!(code, 0);
    assert!(rest.contains("test result: ok. 2 passed"), "{rest}");
}

#[test]
fn watch_needs_interp() {
    let dir = fresh_dir("usage");
    let file = dir.join("Main.cirka");
    std::fs::write(&file, "fn main() -> IO () { pure () }\n").unwrap();
    for args in [
        vec!["run", "--watch"],
        vec!["check", "--watch"],
        vec!["build", "--watch"],
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
        cmd.args(&args).arg(&file).current_dir(&dir);
        let out = run_with_stdin_timeout(cmd, None, WAIT).unwrap();
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(
            out.stderr
                .contains("`--watch` is an option of `run --interp` and `test --interp`"),
            "{args:?}: {}",
            out.stderr
        );
    }
}

/// A module that the front end read is watched too: a change of it alone
/// runs the program again.
#[test]
fn a_change_of_an_imported_module_runs_again() {
    let dir = fresh_dir("module-src");
    let main = dir.join("Main.cirka");
    let helper = dir.join("Helper.cirka");
    std::fs::write(
        &helper,
        "module Helper;\n\nfn word() -> String { \"one\" }\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "import Helper;\n\nfn main() -> IO () { putStrLn word }\n",
    )
    .unwrap();
    let cwd = fresh_dir("module-cwd");
    let w = Watch::start(
        &["run", "--interp", "--watch", main.to_str().unwrap()],
        &cwd,
    );
    assert_eq!(w.line(), "one");
    std::fs::write(
        &helper,
        "module Helper;\n\nfn word() -> String { \"second\" }\n",
    )
    .unwrap();
    assert_eq!(w.line(), "second");
    let (code, rest, err) = w.finish();
    assert_eq!((code, rest.as_str(), err.as_str()), (0, "", SEPARATOR));
}

/// With `--error-format=json` the separator is a record, and each run has
/// its summary.
#[test]
fn the_json_separator_is_a_record() {
    let dir = fresh_dir("json-src");
    let file = dir.join("Main.cirka");
    std::fs::write(&file, "fn main() -> IO () { putStrLn \"one\" }\n").unwrap();
    let cwd = fresh_dir("json-cwd");
    let w = Watch::start(
        &[
            "run",
            "--interp",
            "--watch",
            "--error-format=json",
            file.to_str().unwrap(),
        ],
        &cwd,
    );
    assert_eq!(w.line(), "one");
    std::fs::write(&file, "fn main() -> IO () { putStrLn \"second\" }\n").unwrap();
    assert_eq!(w.line(), "second");
    let (code, rest, err) = w.finish();
    assert_eq!((code, rest.as_str()), (0, ""));
    assert!(
        err.contains("{\"type\":\"watch\",\"event\":\"rerun\"}\n"),
        "{err}"
    );
    assert_eq!(err.matches("\"type\":\"summary\"").count(), 2, "{err}");
}

/// The manifest of a package directory is watched (and the sources in it).
#[test]
fn a_package_directory_is_watched() {
    let dir = fresh_dir("package-src");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("cirka.toml"),
        "[package]\nname = \"watched\"\nedition = \"0.1.0\"\nsyntax = \"v2\"\n",
    )
    .unwrap();
    let main = dir.join("src").join("Main.cirka");
    std::fs::write(&main, "fn main() -> IO () { putStrLn \"one\" }\n").unwrap();
    let cwd = fresh_dir("package-cwd");
    let w = Watch::start(&["run", "--interp", "--watch", dir.to_str().unwrap()], &cwd);
    assert_eq!(w.line(), "one");
    std::fs::write(&main, "fn main() -> IO () { putStrLn \"second\" }\n").unwrap();
    assert_eq!(w.line(), "second");
    let (code, rest, err) = w.finish();
    assert_eq!((code, rest.as_str(), err.as_str()), (0, "", SEPARATOR));
}
