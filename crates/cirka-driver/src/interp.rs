//! `run --interp` and `test --interp` (FEAT-0309, 06-ir.md §2.7): the
//! program or the tests run on the bytecode VM (`fast`) or the reference
//! interpreter (`safe`) from the MIR that native code is made from, with
//! no link and no process. The exit status, the report of the tests and
//! the leak report are those of a native run.

use crate::cli::test_failure;
use cirka_diagnostics::json::Emitter;
use cirka_mir::interp::RunResult;
use cirka_mir::{Io, Module, RunError, RunMode, Streams};
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

/// The exit status of a run that ended with the error `e`, as native code
/// ends in the same case: 2 for a stack overflow (`on_segv`), 3 for a
/// memory error the debug runtime found (`io::fatal(msg, 3)`), 1 for what
/// needs a native build and for a library that cannot be loaded (as a
/// failed link is), and 101 when the machine itself failed (an internal
/// error of the compiler). Not getting the thread of the run ends with 2
/// (`cannot create the main thread`), and running out of memory for a C
/// string with 251, as native `cirka_cstring_new` does
/// (`io::fatal(b"out of memory", 251)`).
fn error_status(e: &RunError) -> u8 {
    match e {
        RunError::StackOverflow { .. } | RunError::Thread(_) => 2,
        RunError::OutOfMemory { .. } => 251,
        RunError::Fault { .. } => 3,
        RunError::Unsupported(_) | RunError::Library(_) => 1,
        RunError::Internal(_) => 101,
    }
}

/// What native code writes to stderr when it ends this way (without the
/// output before it): `stack overflow`, or `cirka debug runtime: <what>`
/// for a memory error.
fn error_stderr(e: &RunError) -> Option<String> {
    match e {
        RunError::StackOverflow { .. } => Some("stack overflow\n".to_string()),
        RunError::OutOfMemory { .. } => Some("out of memory\n".to_string()),
        RunError::Fault { what, .. } => Some(format!("cirka debug runtime: {what}\n")),
        RunError::Unsupported(_)
        | RunError::Library(_)
        | RunError::Thread(_)
        | RunError::Internal(_) => None,
    }
}

/// The diagnostic of the tool for an error that native code has no text
/// for. An internal error says so, as the compiler's own do.
pub fn error_message(e: &RunError) -> String {
    match e {
        RunError::Internal(m) => format!("internal compiler error: {m}"),
        _ => e.to_string(),
    }
}

/// Reports the error `e` of a run: what native code writes for a stack
/// overflow and a memory error (the program's output is out already), a
/// diagnostic of the tool for the rest. Returns the exit status.
pub(crate) fn report_error(tool: &str, e: &RunError, em: &mut Emitter) -> u8 {
    match error_stderr(e) {
        Some(text) => {
            let _ = write!(std::io::stderr(), "{text}");
        }
        None => em.tool_error(tool, &error_message(e), &[], &[]),
    }
    error_status(e)
}

/// The leak report of the native debug runtime with `CIRKA_LEAK_CHECK=1`,
/// as `cirka test` shows it (`cirka: N objects leaked`: not one line per
/// object), or `None` when nothing leaked. The native debug runtime also
/// reports the objects alive after `panic` and `exit`, which `cirka test`
/// leaves out of a failure's detail (they are not leaks, 05-runtime.md
/// §6.1): so does this, reporting only when the program exited with 0 or
/// ended in order (`main` returned, or an uncaught exception unwound).
pub fn leak_line(r: &RunResult) -> Option<String> {
    (r.leaked != 0 && (r.exit_code == 0 || r.orderly))
        .then(|| format!("cirka: {} objects leaked\n", r.leaked))
}

/// Whether a plain `run` reports leaks: always in `safe` mode (a mode for
/// checking), in `fast` mode only with `CIRKA_LEAK_CHECK=1`. (Native `run`
/// reports leaks only with the debug runtime and the variable.)
pub(crate) fn leak_check(mode: RunMode) -> bool {
    mode == RunMode::Safe || std::env::var("CIRKA_LEAK_CHECK").is_ok_and(|v| v == "1")
}

/// Runs `main` of `m` with the real standard streams and `args`, as the
/// program `prog` (the name uncaught errors and `getProgName` show: the
/// file name of the executable that `run` would make). The report of `em`
/// ends after the run, so that an error of the tool comes before its
/// summary.
pub fn run_program(
    tool: &str,
    m: &Module,
    mode: RunMode,
    args: &[String],
    prog: &str,
    em: &mut Emitter,
) -> ExitCode {
    let io = Io::Streamed(Streams {
        stdin: Box::new(std::io::stdin()),
        stdout: Box::new(std::io::stdout()),
        stderr: Box::new(std::io::stderr()),
        terminal: [
            std::io::stdin().is_terminal(),
            std::io::stdout().is_terminal(),
            std::io::stderr().is_terminal(),
        ],
    });
    let status = match cirka_mir::execute_with(m, mode, args, io, u64::MAX, Some(prog)) {
        Ok(r) => {
            if leak_check(mode)
                && let Some(l) = leak_line(&r)
            {
                // A reader that is gone is not an error here.
                let _ = write!(std::io::stderr(), "{l}");
            }
            r.exit_code as u8
        }
        Err(e) => report_error(tool, &e, em),
    };
    em.finish();
    ExitCode::from(status)
}

/// Runs the program once with `args`, its input empty, keeping the output
/// in the result. This is the run of [`run_program`] (the same
/// `execute_with`, no limit of fuel, the program's name `prog`) with the
/// output kept instead of written: `run_tests` runs each test with it, and
/// the user guide's doctest runs its programs with it (ADR-223), applying
/// the rules of the run to the result ([`leak_line`], [`error_message`]).
pub fn capture(
    m: &Module,
    mode: RunMode,
    args: &[String],
    prog: &str,
) -> Result<RunResult, RunError> {
    cirka_mir::execute_with(m, mode, args, Io::Captured(&[]), u64::MAX, Some(prog))
}

/// Why a test failed (its output and the end of the run), or `None` when
/// it passed: as `test_failure` does for a test executable, which a stack
/// overflow and a memory error end with their status.
fn test_detail(r: Result<RunResult, RunError>) -> Option<String> {
    match r {
        Ok(r) => {
            let stderr = format!("{}{}", r.stderr, leak_line(&r).unwrap_or_default());
            test_failure(Some(r.exit_code), &r.stdout, &stderr)
        }
        Err(e) => {
            let (stdout, stderr) = match &e {
                RunError::StackOverflow { stdout, stderr }
                | RunError::OutOfMemory { stdout, stderr } => (stdout.clone(), stderr.clone()),
                RunError::Fault { stdout, stderr, .. } => (
                    stdout.clone().unwrap_or_default(),
                    stderr.clone().unwrap_or_default(),
                ),
                RunError::Unsupported(_)
                | RunError::Library(_)
                | RunError::Thread(_)
                | RunError::Internal(_) => return Some(format!("{}\n", error_message(&e))),
            };
            let stderr = format!("{stderr}{}", error_stderr(&e).unwrap_or_default());
            test_failure(Some(error_status(&e).into()), &stdout, &stderr)
        }
    }
}

/// Runs the tests of a test module (`--list`, then the number of each
/// test, like `run_tests` does for a test executable), and prints the
/// results like `cargo test` (on stdout). A leak fails a test as it does
/// natively, in both modes. `prog` is the name of the test executable.
pub fn run_tests(
    tool: &str,
    m: &Module,
    mode: RunMode,
    filter: Option<&str>,
    prog: &str,
    em: &mut Emitter,
) -> ExitCode {
    let list = match capture(m, mode, &["--list".to_string()], prog) {
        Ok(r) if r.exit_code == 0 => r.stdout,
        Ok(r) => {
            em.tool_error(tool, "cannot list the tests", &[&r.stdout, &r.stderr], &[]);
            return ExitCode::from(1);
        }
        Err(e) => {
            em.tool_error(
                tool,
                &format!("cannot list the tests: {}", error_message(&e)),
                &[],
                &[],
            );
            return ExitCode::from(error_status(&e));
        }
    };
    em.finish();
    let tests: Vec<(usize, &str, &str)> = list
        .lines()
        .enumerate()
        .filter_map(|(i, l)| l.split_once('\t').map(|(m, n)| (i, m, n)))
        .filter(|(_, _, n)| filter.is_none_or(|f| n.contains(f)))
        .collect();
    let total = list.lines().count();
    println!("running {} tests", tests.len());
    let mut failed = Vec::new();
    for (i, mname, n) in &tests {
        let detail = test_detail(capture(m, mode, &[i.to_string()], prog));
        println!(
            "test {mname} {n:?} ... {}",
            if detail.is_none() { "ok" } else { "FAILED" }
        );
        if let Some(detail) = detail {
            failed.push((format!("{mname} {n:?}"), detail));
        }
    }
    if !failed.is_empty() {
        println!("\nfailures:");
        for (n, d) in &failed {
            print!("\n---- {n} ----\n{d}");
        }
    }
    let passed = tests.len() - failed.len();
    println!(
        "\ntest result: {}. {passed} passed; {} failed; {} filtered out",
        if failed.is_empty() { "ok" } else { "FAILED" },
        failed.len(),
        total - tests.len()
    );
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirka_diagnostics::FileId;

    fn result(code: i32, leaked: u64, orderly: bool) -> RunResult {
        RunResult {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: code,
            stats: Default::default(),
            leaked,
            orderly,
        }
    }

    #[test]
    fn leaks_are_reported_as_the_native_leak_check_does() {
        assert_eq!(leak_line(&result(0, 0, true)), None);
        assert_eq!(
            leak_line(&result(0, 3, true)).as_deref(),
            Some("cirka: 3 objects leaked\n")
        );
        // After `exit`, `panic` and the like, live objects are not leaks.
        assert_eq!(leak_line(&result(3, 3, false)), None);
        // An uncaught exception unwound: the objects should be gone.
        assert!(leak_line(&result(1, 3, true)).is_some());
    }

    #[test]
    fn a_test_fails_by_its_exit_code_its_leaks_and_the_way_it_ended() {
        assert_eq!(test_detail(Ok(result(0, 0, true))), None);
        // A leak fails a test that exited with 0, and is shown.
        let leak = test_detail(Ok(result(0, 2, true))).unwrap();
        assert_eq!(leak, "cirka: 2 objects leaked\n");
        let mut r = result(1, 0, true);
        r.stdout = "out\n".into();
        assert_eq!(test_detail(Ok(r)).unwrap(), "out\nexit code 1\n");
        // What native code does at a stack overflow and a memory error.
        let e = RunError::StackOverflow {
            stdout: "before\n".into(),
            stderr: String::new(),
        };
        assert_eq!(
            test_detail(Err(e)).unwrap(),
            "before\nstack overflow\nexit code 2\n"
        );
        let e = RunError::Fault {
            what: "double free of object #1".into(),
            stdout: Some("so far\n".into()),
            stderr: Some("a warning\n".into()),
        };
        assert_eq!(
            test_detail(Err(e)).unwrap(),
            "so far\na warning\ncirka debug runtime: double free of object #1\nexit code 3\n"
        );
        // What needs a native build is the diagnostic itself.
        let e = RunError::Unsupported("`f` cannot be called without a native build".into());
        assert_eq!(
            test_detail(Err(e)).unwrap(),
            "`f` cannot be called without a native build\n"
        );
    }

    #[test]
    fn the_errors_of_a_run_have_the_status_native_code_ends_with() {
        let fault = RunError::Fault {
            what: "x".into(),
            stdout: None,
            stderr: None,
        };
        let overflow = RunError::StackOverflow {
            stdout: String::new(),
            stderr: String::new(),
        };
        assert_eq!(error_status(&fault), 3);
        assert_eq!(error_status(&overflow), 2);
        assert_eq!(error_status(&RunError::Unsupported("x".into())), 1);
        // A library that cannot be loaded is the environment's, as a failed
        // link would be.
        assert_eq!(error_status(&RunError::Library("cannot load".into())), 1);
        assert_eq!(error_status(&RunError::Internal("VM panicked".into())), 101);
        // A C string that cannot be allocated ends as native
        // `cirka_cstring_new` does.
        let oom = RunError::OutOfMemory {
            stdout: String::new(),
            stderr: String::new(),
        };
        assert_eq!(error_status(&oom), 251);
        assert_eq!(error_stderr(&oom).as_deref(), Some("out of memory\n"));
        assert_eq!(
            error_stderr(&fault).as_deref(),
            Some("cirka debug runtime: x\n")
        );
        assert_eq!(error_stderr(&overflow).as_deref(), Some("stack overflow\n"));
        assert_eq!(error_stderr(&RunError::Internal("x".into())), None);
        assert_eq!(error_stderr(&RunError::Library("x".into())), None);
    }

    /// A program that frees an object twice: both modes stop with a memory
    /// error, which ends with the debug runtime's status.
    #[test]
    fn a_memory_error_of_the_machine_is_a_fault() {
        let src = "type B { B = 0 { v: i64 } }\n\
                   fn main() -> i64 { entry: let b = alloc B.B(1) drop b drop b ret 0 }";
        let m = cirka_mir::parse(FileId(0), src).unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            let r =
                cirka_mir::execute_with::<&str>(&m, mode, &[], Io::Captured(&[]), u64::MAX, None);
            let Err(e) = r else {
                // The VM reuses freed slots: it need not see the second drop.
                assert_eq!(mode, RunMode::Fast);
                continue;
            };
            let RunError::Fault {
                what,
                stdout,
                stderr,
            } = &e
            else {
                panic!("{mode:?}: {e}");
            };
            assert!(what.contains("double free"), "{mode:?}: {what}");
            assert_eq!(stdout.as_deref(), Some(""), "{mode:?}");
            assert_eq!(stderr.as_deref(), Some(""), "{mode:?}");
            assert_eq!(error_status(&e), 3, "{mode:?}");
        }
    }

    /// A function that calls itself without end: both modes stop with a
    /// stack overflow, with the output before it kept.
    #[test]
    fn unbounded_recursion_is_a_stack_overflow() {
        let src = "fn down(n: i64) -> i64 {\n\
                   entry:\n\
                   let m = prim add(n, 1)\n\
                   let r = call down(m)\n\
                   let s = prim add(r, 1)\n\
                   ret s\n\
                   }\n\
                   fn main() -> i64 { entry: let r = call down(0) ret r }";
        let m = cirka_mir::parse(FileId(0), src).unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            // A small stack ends the run fast and uses little memory.
            let e = cirka_mir::execute_with_stack::<&str>(
                &m,
                mode,
                &[],
                Io::Captured(&[]),
                u64::MAX,
                None,
                16 << 20,
            )
            .unwrap_err();
            assert!(matches!(e, RunError::StackOverflow { .. }), "{mode:?}: {e}");
            assert_eq!(error_status(&e), 2, "{mode:?}");
        }
    }

    /// A module with no `main` is an error of the machine, not a memory
    /// error of the program (the parser rejects the other malformed MIR,
    /// such as a call of a function that is not there, before a run).
    #[test]
    fn malformed_mir_is_an_internal_error() {
        let src = "fn other() -> i64 { entry: ret 0 }";
        let m = cirka_mir::parse(FileId(0), src).unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            let e = cirka_mir::execute_with::<&str>(&m, mode, &[], Io::Captured(&[]), 1000, None)
                .unwrap_err();
            assert!(matches!(e, RunError::Internal(_)), "{mode:?}: {e}");
            assert_eq!(error_status(&e), 101, "{mode:?}");
            assert_eq!(
                error_message(&e),
                "internal compiler error: no `main` function",
                "{mode:?}"
            );
        }
    }

    /// A stack that the host refuses (`CIRKA_STACK_SIZE` is the user's) is
    /// an error of the run, as native code's `cannot create the main
    /// thread`, not a panic.
    #[test]
    fn a_stack_the_host_refuses_is_an_error_not_a_panic() {
        let m = cirka_mir::parse(FileId(0), "fn main() -> i64 { entry: ret 0 }").unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            let e = cirka_mir::execute_with_stack::<&str>(
                &m,
                mode,
                &[],
                Io::Captured(&[]),
                u64::MAX,
                None,
                1 << 60,
            )
            .unwrap_err();
            let RunError::Thread(msg) = &e else {
                panic!("{mode:?}: {e}");
            };
            assert!(msg.contains("cannot create the thread of the run"), "{msg}");
            assert!(msg.contains("CIRKA_STACK_SIZE"), "{msg}");
            assert_eq!(error_status(&e), 2, "{mode:?}");
        }
    }

    /// A test that leaves an object alive fails with the leak report, in
    /// both modes, through the machine (the source version is the CLI test
    /// `test_interp_fails_a_test_that_leaks`).
    #[test]
    fn a_test_that_leaks_fails_in_both_modes() {
        let src = "type B { B = 0 { v: i64 } }\n\
                   fn main() -> i64 { entry: let b = alloc B.B(1) ret 0 }";
        let m = cirka_mir::parse(FileId(0), src).unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            let detail = test_detail(capture(&m, mode, &[], "leaky"));
            assert_eq!(
                detail.as_deref(),
                Some("cirka: 1 objects leaked\n"),
                "{mode:?}"
            );
        }
        let src = "fn main() -> i64 { entry: ret 0 }";
        let m = cirka_mir::parse(FileId(0), src).unwrap();
        for mode in [RunMode::Safe, RunMode::Fast] {
            assert_eq!(
                test_detail(capture(&m, mode, &[], "clean")),
                None,
                "{mode:?}"
            );
        }
    }
}
