//! `run --interp` and `test --interp` (FEAT-0309, 06-ir.md §2.7): the
//! program or the tests run on the bytecode VM (`fast`) or the reference
//! interpreter (`safe`) from the MIR that native code is made from, with
//! no link and no process. The exit status, the report of the tests and
//! the leak report are those of a native run.

use crate::cli::test_failure;
use cirka_diagnostics::json::Emitter;
use cirka_mir::interp::RunResult;
use cirka_mir::{Io, Module, RunMode, Streams};
use std::io::IsTerminal;
use std::process::ExitCode;

/// The exit status for an `Err` of [`cirka_mir::execute`]: 101 for a
/// memory error (or a panic) of the machine, 1 for the rest: what needs a
/// native build, a library that cannot be loaded.
fn error_status(e: &str) -> u8 {
    if e.starts_with("memory fault") || e.ends_with("panicked") {
        101
    } else {
        1
    }
}

/// The leak report of the native runtime with `CIRKA_LEAK_CHECK=1`
/// (`cirka: N objects leaked`), or `None` when nothing leaked. Objects
/// still alive when `panic` or `exit` ended the program where it was are
/// not leaks (05-runtime.md §6.1): they are reported only when the program
/// exited with 0 or ended in order (`main` returned, or an uncaught
/// exception unwound).
pub(crate) fn leak_line(r: &RunResult) -> Option<String> {
    (r.leaked != 0 && (r.exit_code == 0 || r.orderly))
        .then(|| format!("cirka: {} objects leaked\n", r.leaked))
}

/// Whether a plain `run` reports leaks: always in `safe` mode, in `fast`
/// mode only with `CIRKA_LEAK_CHECK=1` as native code does.
fn leak_check(mode: RunMode) -> bool {
    mode == RunMode::Safe || std::env::var("CIRKA_LEAK_CHECK").is_ok_and(|v| v == "1")
}

/// Runs `main` of `m` with the real standard streams and `args`. The
/// report of `em` ends before the program runs.
pub fn run_program(
    tool: &str,
    m: &Module,
    mode: RunMode,
    args: &[String],
    em: &mut Emitter,
) -> ExitCode {
    // The report ends before the program writes to stderr.
    em.finish();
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
    match cirka_mir::execute(m, mode, args, io, u64::MAX) {
        Ok(r) => {
            if leak_check(mode)
                && let Some(l) = leak_line(&r)
            {
                eprint!("{l}");
            }
            ExitCode::from(r.exit_code as u8)
        }
        Err(e) => {
            em.tool_error(tool, &e, &[], &[]);
            ExitCode::from(error_status(&e))
        }
    }
}

/// Runs the program once with `args`, its input empty, keeping the output.
fn capture(m: &Module, mode: RunMode, args: &[String]) -> Result<RunResult, String> {
    cirka_mir::execute(m, mode, args, Io::Captured(&[]), u64::MAX)
}

/// Runs the tests of a test module (`--list`, then the number of each
/// test, like `run_tests` does for a test executable), and prints the
/// results like `cargo test` (on stdout). A leak fails a test as it does
/// natively, in both modes.
pub fn run_tests(
    tool: &str,
    m: &Module,
    mode: RunMode,
    filter: Option<&str>,
    em: &mut Emitter,
) -> ExitCode {
    let list = match capture(m, mode, &["--list".to_string()]) {
        Ok(r) if r.exit_code == 0 => r.stdout,
        Ok(r) => {
            em.tool_error(tool, "cannot list the tests", &[&r.stdout, &r.stderr], &[]);
            return ExitCode::from(1);
        }
        Err(e) => {
            em.tool_error(tool, &format!("cannot list the tests: {e}"), &[], &[]);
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
        let detail = match capture(m, mode, &[i.to_string()]) {
            Ok(r) => {
                let stderr = format!("{}{}", r.stderr, leak_line(&r).unwrap_or_default());
                test_failure(Some(r.exit_code), &r.stdout, &stderr)
            }
            Err(e) => Some(format!("{e}\n")),
        };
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
    fn leaks_are_reported_as_the_native_runtime_reports_them() {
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
    fn errors_of_the_machine_have_their_own_status() {
        assert_eq!(
            error_status("memory fault: use after free\nstdout so far:\n"),
            101
        );
        assert_eq!(error_status("VM panicked"), 101);
        assert_eq!(
            error_status("`cirka_thread_spawn` cannot be called without a native build: x"),
            1
        );
    }
}
