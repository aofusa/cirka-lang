//! `achc run --interp` as a command (FEAT-0309, 06-ir.md §2.7): a `.hs`
//! or `.chs` program runs on the bytecode VM (`fast`) or the reference
//! interpreter (`safe`) with no build, and ends as the native program does.

use cirka_testkit::{RunOutput, repo_root, run_with_stdin, work_dir};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Both modes: the plain option is `fast`.
const MODES: [&str; 3] = ["--interp", "--interp=fast", "--interp=safe"];

/// A program of tests/achc/run (`rel` with its extension).
fn program(rel: &str) -> PathBuf {
    repo_root().join("tests/achc/run").join(rel)
}

fn expected(rel: &str, ext: &str) -> String {
    std::fs::read_to_string(program(rel).with_extension(ext)).unwrap_or_default()
}

/// Runs `achc` with `args` in a new, empty work directory; `leak_check`
/// sets `CIRKA_LEAK_CHECK=1`, else it is removed from the environment.
/// Nothing may be written there: a native build writes `_build/<name>/`
/// (the executable and the LLVM IR), so a run that built something is no
/// `--interp` run.
fn achc(args: &[&str], stdin: Option<&[u8]>, leak_check: bool) -> RunOutput {
    achc_env(args, stdin, leak_check, &[])
}

/// [`achc`] with environment variables for the run.
fn achc_env(
    args: &[&str],
    stdin: Option<&[u8]>,
    leak_check: bool,
    env: &[(&str, &str)],
) -> RunOutput {
    static CASE: AtomicUsize = AtomicUsize::new(0);
    let cwd = work_dir(
        "achc-interp-cli",
        &format!("run-{}", CASE.fetch_add(1, Ordering::Relaxed)),
    );
    std::fs::remove_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_achc"));
    cmd.args(args).current_dir(&cwd).envs(env.iter().copied());
    if leak_check {
        cmd.env("CIRKA_LEAK_CHECK", "1");
    } else {
        cmd.env_remove("CIRKA_LEAK_CHECK");
    }
    let out = run_with_stdin(cmd, stdin).unwrap();
    let left: Vec<_> = std::fs::read_dir(&cwd)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "{args:?} wrote {left:?}");
    out
}

/// A source file in its own directory: `name.hs` with `text`.
fn source(name: &str, text: &str) -> PathBuf {
    let dir = work_dir("achc-interp-cli", &format!("src-{name}"));
    let file = dir.join(format!("{name}.hs"));
    std::fs::write(&file, text).unwrap();
    file
}

/// `achc run <interp> <file> [-- prog_args]` on a program of tests/achc/run.
fn run(interp: &str, rel: &str, prog_args: &[&str], stdin: Option<&[u8]>) -> RunOutput {
    let path = program(rel);
    let mut args = vec!["run", interp, path.to_str().unwrap()];
    if !prog_args.is_empty() {
        args.push("--");
        args.extend_from_slice(prog_args);
    }
    achc(&args, stdin, false)
}

#[test]
fn run_interp_runs_a_haskell_program() {
    // Arguments and an exit code: `exitWith (ExitFailure 3)`.
    for interp in MODES {
        let out = run(interp, "h2/exit.hs", &["a", "b"], None);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (3, "[\"a\",\"b\"]\nTrue\n1\n2\n3\n", ""),
            "{interp}"
        );
    }
}

#[test]
fn run_interp_reads_stdin_and_writes_stderr() {
    let rel = "h2/io.hs";
    let stdin = std::fs::read(program(rel).with_extension("stdin")).unwrap();
    for interp in MODES {
        let out = run(interp, rel, &[], Some(&stdin));
        assert_eq!(out.stdout, expected(rel, "stdout"), "{interp}");
        assert_eq!(out.stderr, expected(rel, "stderr"), "{interp}");
        assert_eq!(out.code, 0, "{interp}");
    }
}

#[test]
fn run_interp_reports_an_error_call() {
    for interp in MODES {
        let out = run(interp, "h2/error.hs", &[], None);
        assert_eq!(
            (out.code, out.stdout.as_str()),
            (1, "before\n6\n"),
            "{interp}"
        );
        // After the program's name (the file's), as native code does.
        assert!(
            out.stderr.starts_with("error: too big: 6\n"),
            "{interp}: {}",
            out.stderr
        );
    }
}

#[test]
fn run_interp_tells_the_program_its_name() {
    let file = source(
        "whoami",
        "import System.Environment\n\nmain :: IO ()\nmain = getProgName >>= putStrLn\n",
    );
    for interp in MODES {
        let out = achc(&["run", interp, file.to_str().unwrap()], None, false);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (0, "whoami\n", ""),
            "{interp}"
        );
    }
}

/// Recursion without end ends as in native code: the output before it is
/// written, `stack overflow` goes to stderr and the status is 2.
#[test]
fn run_interp_reports_a_stack_overflow_as_native_code_does() {
    let file = source(
        "endless",
        "main :: IO ()\nmain = do\n  putStrLn \"before\"\n  print (down 0)\n\n\
         down :: Int -> Int\ndown n = 1 + down (n + 1)\n",
    );
    for interp in MODES {
        // A small stack ends the run fast and uses little memory
        // (`CIRKA_STACK_SIZE`, as for a native program).
        let out = achc_env(
            &["run", interp, file.to_str().unwrap()],
            None,
            false,
            &[("CIRKA_STACK_SIZE", "16M")],
        );
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (2, "before\n", "stack overflow\n"),
            "{interp}"
        );
    }
}

#[test]
fn run_interp_runs_an_extended_program() {
    // A `.chs` program: the ownership extensions, and C calls.
    for interp in MODES {
        let out = run(interp, "h4/extern_file.chs", &[], None);
        assert_eq!(
            out.stdout,
            expected("h4/extern_file.chs", "stdout"),
            "{interp}"
        );
        assert_eq!((out.code, out.stderr.as_str()), (0, ""), "{interp}");
    }
}

#[test]
fn safe_mode_reports_leaks_as_the_native_leak_check_does() {
    let rel = "h3/cycles_warn.hs";
    let want = expected(rel, "stdout");
    let path = program(rel);
    let file = path.to_str().unwrap();
    // `safe` always checks; `fast` only with CIRKA_LEAK_CHECK=1. The
    // exit code stays 0 (as natively).
    for (interp, leak_check, reported) in [
        ("--interp=safe", false, true),
        ("--interp=fast", false, false),
        ("--interp", true, true),
        ("--interp=safe", true, true),
    ] {
        let out = achc(&["run", interp, file], None, leak_check);
        assert_eq!(
            (out.code, out.stdout.as_str()),
            (0, want.as_str()),
            "{interp}"
        );
        assert!(out.stderr.contains("W0401"), "{interp}: {}", out.stderr);
        assert_eq!(
            out.stderr.contains(" objects leaked\n"),
            reported,
            "{interp} {leak_check}: {}",
            out.stderr
        );
    }
}

#[test]
fn interp_is_a_usage_error_outside_run() {
    let path = program("h2/exit.hs");
    let file = path.to_str().unwrap();
    let cases = vec![
        (
            vec!["build", "--interp", file],
            "option of `run` and `test`",
        ),
        (
            vec!["check", "--interp=fast", file],
            "option of `run` and `test`",
        ),
        (
            vec!["run", "--interp", "-o", "out", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["run", "--interp", "--emit=llvm", file],
            "`-o` or `--emit=llvm|obj|staticlib|cdylib`",
        ),
        (
            vec!["run", "--interp=turbo", file],
            "unknown interpreter mode `turbo`",
        ),
        (
            vec!["run", "--interp", "-lm", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["run", "--interp", "--runtime=tsan", file],
            "`--runtime=` or `--unwind`",
        ),
        (
            vec!["run", "--interp=safe", "--unwind", file],
            "`--runtime=` or `--unwind`",
        ),
    ];
    for (args, message) in cases {
        let out = achc(&args, None, false);
        assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
        assert!(out.stderr.contains(message), "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("usage: achc"),
            "{args:?}: {}",
            out.stderr
        );
    }
}
