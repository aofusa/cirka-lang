//! `cirka run --interp` and `cirka test --interp` as commands (FEAT-0309,
//! 06-ir.md §2.7): the program runs on the bytecode VM (`fast`) or the
//! reference interpreter (`safe`) with no build, and ends as the native
//! program does.

use cirka_testkit::{Header, RunOutput, repo_root, run_with_stdin, work_dir};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Both modes: the plain option is `fast`.
const MODES: [&str; 3] = ["--interp", "--interp=fast", "--interp=safe"];

/// A program of tests/cirkalang, `rel` without the extension.
fn program(rel: &str) -> PathBuf {
    repo_root()
        .join("tests/cirkalang")
        .join(format!("{rel}.cirka"))
}

fn expected(rel: &str, ext: &str) -> String {
    std::fs::read_to_string(program(rel).with_extension(ext)).unwrap_or_default()
}

/// The flag of the header `-- syntax: legacy|v2`: `cirka` reads no headers.
fn syntax_flag(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    Header::parse(&text)
        .get("syntax")
        .map(|s| format!("--syntax={s}"))
}

/// Runs `cirka` with `args` in a new, empty work directory, without the
/// leak check of the environment. Nothing may be written there: a native
/// build writes `_build/<name>/` (the executable and the LLVM IR), so a
/// run that built something is no `--interp` run.
fn cirka(args: &[&str], stdin: Option<&[u8]>) -> RunOutput {
    cirka_env(args, stdin, &[])
}

/// [`cirka`] with environment variables for the run.
fn cirka_env(args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> RunOutput {
    static CASE: AtomicUsize = AtomicUsize::new(0);
    let cwd = work_dir(
        "cirka-interp-cli",
        &format!("run-{}", CASE.fetch_add(1, Ordering::Relaxed)),
    );
    std::fs::remove_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.args(args)
        .current_dir(&cwd)
        .env_remove("CIRKA_LEAK_CHECK")
        .envs(env.iter().copied());
    let out = run_with_stdin(cmd, stdin).unwrap();
    let left: Vec<_> = std::fs::read_dir(&cwd)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{args:?} wrote {left:?}");
    out
}

/// A source file in its own directory: `name.cirka` with `text`.
fn source(name: &str, text: &str) -> PathBuf {
    let dir = work_dir("cirka-interp-cli", &format!("src-{name}"));
    let file = dir.join(format!("{name}.cirka"));
    std::fs::write(&file, text).unwrap();
    file
}

/// `cirka <cmd> <interp> [--syntax=..] <file> [-- prog_args]` on a program
/// of tests/cirkalang.
fn run_program(
    cmd: &str,
    interp: &str,
    rel: &str,
    prog_args: &[&str],
    stdin: Option<&[u8]>,
) -> RunOutput {
    let path = program(rel);
    let file = path.to_str().unwrap();
    let syntax = syntax_flag(&path);
    let mut args = vec![cmd, interp];
    if let Some(s) = &syntax {
        args.push(s);
    }
    args.push(file);
    if !prog_args.is_empty() {
        args.push("--");
        args.extend_from_slice(prog_args);
    }
    cirka(&args, stdin)
}

fn run(interp: &str, rel: &str, prog_args: &[&str], stdin: Option<&[u8]>) -> RunOutput {
    run_program("run", interp, rel, prog_args, stdin)
}

#[test]
fn run_interp_prints_what_the_program_prints() {
    for interp in MODES {
        for rel in [
            "run/v001/adt",
            "run/v001/map",
            "run/v003/borrow_loop",
            "run/v004/proofs",
        ] {
            let out = run(interp, rel, &[], None);
            assert_eq!(out.stdout, expected(rel, "stdout"), "{interp} {rel}");
            assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{interp} {rel}");
        }
    }
}

#[test]
fn run_interp_ends_with_the_exit_code_of_the_program() {
    for interp in MODES {
        let out = run(interp, "run/v001/exit", &[], None);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (3, "before\n", ""),
            "{interp}"
        );
    }
}

#[test]
fn run_interp_reads_the_standard_input() {
    let rel = "run/v001/io";
    let stdin = std::fs::read(program(rel).with_extension("stdin")).unwrap();
    for interp in MODES {
        let out = run(interp, rel, &[], Some(&stdin));
        assert_eq!(out.stdout, expected(rel, "stdout"), "{interp}");
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{interp}");
    }
}

#[test]
fn run_interp_passes_the_arguments_after_two_dashes() {
    let rel = "run/v002/std_env";
    // The first line of the output is the number of arguments.
    let want = expected(rel, "stdout");
    assert_eq!(want.lines().next(), Some("0"));
    let want = format!("2{}", &want[1..]);
    for interp in MODES {
        // `--interp` after the dashes is the program's, not `cirka`'s.
        let out = run(interp, rel, &["a", "--interp=safe"], None);
        assert_eq!(out.stdout, want, "{interp}");
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{interp}");
    }
}

#[test]
fn run_interp_reports_a_runtime_error_as_the_program_does() {
    // Uncaught errors are written after the program's name, as native
    // code does: here the file's.
    let file = source(
        "named_prog",
        "module Main;\n\nfn main() -> IO () { panic \"boom\" }\n",
    );
    for interp in MODES {
        let out = cirka(&["run", interp, file.to_str().unwrap()], None);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (1, "", "named_prog: boom\n"),
            "{interp}"
        );
        let out = run(interp, "run/v001/panic", &[], None);
        assert_eq!((out.code, out.stdout.as_str()), (1, "1\n"), "{interp}");
        assert_eq!(out.stderr, "panic: too big\n", "{interp}");
    }
}

#[test]
fn run_interp_uses_the_file_system() {
    for interp in MODES {
        let out = run(interp, "run/v002/std_fs", &[], None);
        assert_eq!(
            out.stdout,
            expected("run/v002/std_fs", "stdout"),
            "{interp}"
        );
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{interp}");
    }
}

/// A program that starts a process and reports how it ended.
const PROCESS: &str = "module Main;

import Std.Process (command, output, Output, MkOutput);

fn main(proc : Cap Process) -> IO () do {
  r <- output proc (command \"sh\" [\"-c\", \"echo out; echo err >&2; exit 3\"]) \"\";
  match r {
    Err _ => putStrLn \"failed to start\";
    Ok (MkOutput st out err) => putStrLn (show st ++ \" \" ++ show out ++ \" \" ++ show err);
  }
}
";

#[test]
fn run_interp_starts_processes() {
    let dir = work_dir("cirka-interp-cli", "process");
    let file = dir.join("process.cirka");
    std::fs::write(&file, PROCESS).unwrap();
    for interp in MODES {
        let out = cirka(&["run", interp, file.to_str().unwrap()], None);
        assert_eq!(out.code, 0, "{interp}: {}", out.stderr);
        assert!(
            out.stdout.starts_with("Exited 3 "),
            "{interp}: {}",
            out.stdout
        );
        assert!(out.stdout.contains("out"), "{interp}: {}", out.stdout);
    }
}

#[test]
fn run_interp_says_what_needs_a_native_build() {
    // Threads: the interpreter's machine runs one thread (06-ir.md §2.7).
    for interp in MODES {
        let out = run(interp, "run/v005/threads", &[], None);
        assert_eq!(out.code, 1, "{interp}: {}{}", out.stdout, out.stderr);
        assert!(
            out.stderr
                .contains("cannot be called without a native build")
                && out.stderr.contains("`cirka build`"),
            "{interp}: {}",
            out.stderr
        );
    }
}

#[test]
fn run_interp_stops_at_front_end_errors_as_run_does() {
    let dir = work_dir("cirka-interp-cli", "broken");
    let file = dir.join("broken.cirka");
    std::fs::write(&file, "module Main;\n\nfn main() -> IO () { zzz }\n").unwrap();
    for interp in MODES {
        let out = cirka(&["run", interp, file.to_str().unwrap()], None);
        assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{interp}");
        assert!(out.stderr.contains("zzz"), "{interp}: {}", out.stderr);
    }
}

#[test]
fn test_interp_runs_the_tests_of_a_file() {
    let rel = "test/digits";
    // The report of a native `cirka test`, failures and the program's name
    // in them included.
    let want = expected(rel, "stdout");
    for interp in MODES {
        let out = run_program("test", interp, rel, &[], None);
        assert_eq!(out.code, 1, "{interp}: {}", out.stderr);
        assert_eq!(out.stdout, want, "{interp}");
        assert_eq!(out.stderr, "", "{interp}");
    }
}

/// A test that never ends its recursion: native code reports `stack
/// overflow` and the status 2 for it, and the other tests still run.
#[test]
fn test_interp_reports_a_stack_overflow_as_a_native_test_does() {
    let file = source(
        "deep_tests",
        "module Main;

fn down(n : Int) -> Int { 1 + down (n + 1) }

fn main() -> IO () { putStrLn \"unused\" }

test \"recursion without end\" { assertEqInt (down 0) 0 }

test \"a test that passes\" { assert (1 == 1) \"one\" }
",
    );
    for interp in MODES {
        let out = cirka_env(
            &["test", interp, file.to_str().unwrap()],
            None,
            &[("CIRKA_STACK_SIZE", "16M")],
        );
        assert_eq!(out.code, 1, "{interp}: {}", out.stderr);
        assert_eq!(
            out.stdout,
            "running 2 tests
test Main \"recursion without end\" ... FAILED
test Main \"a test that passes\" ... ok

failures:

---- Main \"recursion without end\" ----
stack overflow
exit code 2

test result: FAILED. 1 passed; 1 failed; 0 filtered out
",
            "{interp}"
        );
    }
}

/// What cannot run without a native build fails the test with the
/// diagnostic, in both modes (the callbacks of leak.cirka).
#[test]
fn test_interp_fails_a_test_that_needs_a_native_build() {
    for interp in MODES {
        let out = run_program("test", interp, "test/leak", &[], None);
        assert_eq!(out.code, 1, "{interp}: {}", out.stderr);
        assert!(
            out.stdout
                .contains("test Main \"a freed callback leaks nothing\" ... FAILED"),
            "{interp}: {}",
            out.stdout
        );
        assert!(
            out.stdout
                .contains("cannot be called without a native build"),
            "{interp}: {}",
            out.stdout
        );
    }
}

#[test]
fn test_interp_filter_selects_tests_by_name() {
    for interp in MODES {
        let flag = "--filter=private";
        let path = program("test/digits");
        let out = cirka(
            &[
                "test",
                interp,
                "--syntax=legacy",
                flag,
                path.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(
            out.stdout,
            "running 1 tests\n\
             test Main \"private functions can be tested\" ... ok\n\
             \n\
             test result: ok. 1 passed; 0 failed; 5 filtered out\n",
            "{interp}"
        );
        assert_eq!(out.code, 0, "{interp}: {}", out.stderr);
    }
}

#[test]
fn interp_is_a_usage_error_outside_run_and_test() {
    let path = program("run/v001/adt");
    let file = path.to_str().unwrap();
    let cases = vec![
        (
            vec!["build", "--interp", file],
            "option of `run` and `test`",
        ),
        (
            vec!["check", "--interp=safe", file],
            "option of `run` and `test`",
        ),
        (
            vec!["run", "--interp", "-o", "out", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["run", "--interp=fast", "--emit=llvm", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["run", "--interp=slow", file],
            "unknown interpreter mode `slow`",
        ),
        (
            vec!["test", "--interp", "-o", "out", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["test", "--interp=safe", "--emit=llvm", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["run", "--interp", "-lm", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["run", "--interp", "-L/usr/lib", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["run", "--interp", "-Wl,-z,now", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["run", "--interp", "--runtime=debug", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["test", "--interp=safe", "--unwind", file],
            "`--runtime=` or `--unwind`",
        ),
    ];
    for (args, message) in cases {
        let out = cirka(&args, None);
        assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
        assert!(out.stderr.contains(message), "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("usage: cirka"),
            "{args:?}: {}",
            out.stderr
        );
    }
}

/// Recursion without end ends as in native code: the output before it is
/// written, `stack overflow` goes to stderr and the status is 2 (not the
/// abort of the compiler's process, 134).
#[test]
fn run_interp_reports_a_stack_overflow_as_native_code_does() {
    let file = source(
        "endless",
        "module Main;

fn down(n : Int) -> Int { 1 + down (n + 1) }

fn main() -> IO () do {
  putStrLn \"before\";
  printInt (down 0)
}
",
    );
    for interp in MODES {
        // A small stack ends the run fast and uses little memory
        // (`CIRKA_STACK_SIZE`, as for a native program).
        let out = cirka_env(
            &["run", interp, file.to_str().unwrap()],
            None,
            &[("CIRKA_STACK_SIZE", "16M")],
        );
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (2, "before\n", "stack overflow\n"),
            "{interp}"
        );
    }
}

/// A deep recursion that ends is no overflow.
#[test]
fn run_interp_runs_a_deep_recursion_that_ends() {
    let file = source(
        "deep",
        "module Main;

fn sumTo(n : Int) -> Int { if (n == 0) { 0 } else { n + sumTo (n - 1) } }

fn main() -> IO () { printInt (sumTo 10000) }
",
    );
    for interp in MODES {
        let out = cirka(&["run", interp, file.to_str().unwrap()], None);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (0, "50005000\n", ""),
            "{interp}"
        );
    }
}

/// With `--error-format=json` the summary is the last record, after the
/// error of a program that needs a native build (it counts it).
#[test]
fn run_interp_ends_the_json_report_after_the_run() {
    let path = program("run/v005/threads");
    let out = cirka(
        &[
            "run",
            "--interp",
            "--error-format=json",
            path.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    let last = out.stderr.lines().last().unwrap_or_default();
    assert!(last.contains("\"type\":\"summary\""), "{}", out.stderr);
    assert!(last.contains("\"errors\":1"), "{}", out.stderr);
    assert!(
        out.stderr.contains("without a native build"),
        "{}",
        out.stderr
    );
}

/// `CIRKA_STACK_SIZE` is the stack of the run: the deep recursion that
/// ends with the default size overflows a stack of 1M.
#[test]
fn run_interp_reads_the_stack_size_from_the_environment() {
    let file = source(
        "deep_small_stack",
        "module Main;

fn sumTo(n : Int) -> Int { if (n == 0) { 0 } else { n + sumTo (n - 1) } }

fn main() -> IO () { printInt (sumTo 10000) }
",
    );
    for interp in MODES {
        let out = cirka_env(
            &["run", interp, file.to_str().unwrap()],
            None,
            &[("CIRKA_STACK_SIZE", "1M")],
        );
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (2, "", "stack overflow\n"),
            "{interp}"
        );
    }
}

/// A stack that the host refuses ends the run with a diagnostic (exit
/// 2, as native code's `cannot create the main thread`), not a panic.
#[test]
fn run_interp_reports_a_stack_the_host_refuses() {
    let file = source(
        "refused_stack",
        "module Main;\n\nfn main() -> IO () { putStrLn \"hi\" }\n",
    );
    for interp in MODES {
        let out = cirka_env(
            &["run", interp, file.to_str().unwrap()],
            None,
            &[("CIRKA_STACK_SIZE", "1000000G")],
        );
        assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{interp}");
        assert!(
            out.stderr
                .starts_with("cirka: cannot create the thread of the run")
                && !out.stderr.contains("panicked"),
            "{interp}: {}",
            out.stderr
        );
    }
}

/// A library that the program links and the host does not have is an
/// error of the environment: exit 1 and a diagnostic naming the library.
#[test]
fn run_interp_names_a_library_it_cannot_load() {
    let file = source(
        "no_library",
        "module Main;

extern \"C\" link \"cirka_nosuch\" {
  fn cirka_nosuch_add(Int, Int) -> Int;
}

fn main() -> IO () { printInt (cirka_nosuch_add 1 2) }
",
    );
    for interp in MODES {
        let out = cirka(&["run", interp, file.to_str().unwrap()], None);
        assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{interp}");
        assert!(
            out.stderr.starts_with("cirka: ") && out.stderr.contains("cirka_nosuch"),
            "{interp}: {}",
            out.stderr
        );
    }
}

/// A test that leaves a cycle of reference counts alive (a value in the
/// `MVar` that holds it) fails with the leak report, in both modes.
#[test]
fn test_interp_fails_a_test_that_leaks() {
    let file = source(
        "leaky_tests",
        "module Main;

import Std.Thread;

data Node { MkNode (MVar Node); }

fn main() -> IO () { putStrLn \"unused\" }

test \"a cycle through an MVar leaks\" do {
  m <- newEmptyMVar;
  putMVar m (MkNode m)
}

test \"a test that does not leak\" { assert (1 == 1) \"one\" }
",
    );
    for interp in MODES {
        let out = cirka(&["test", interp, file.to_str().unwrap()], None);
        assert_eq!(out.code, 1, "{interp}: {}{}", out.stdout, out.stderr);
        assert!(
            out.stdout
                .contains("test Main \"a cycle through an MVar leaks\" ... FAILED"),
            "{interp}: {}",
            out.stdout
        );
        assert!(
            out.stdout.contains("objects leaked"),
            "{interp}: {}",
            out.stdout
        );
        assert!(
            out.stdout
                .contains("test Main \"a test that does not leak\" ... ok"),
            "{interp}: {}",
            out.stdout
        );
    }
}
