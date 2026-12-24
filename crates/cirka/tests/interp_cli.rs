//! `cirka run --interp` and `cirka test --interp` as commands (FEAT-0309,
//! 06-ir.md §2.7): the program runs on the bytecode VM (`fast`) or the
//! reference interpreter (`safe`) with no build, and ends as the native
//! program does.

use cirka_testkit::{Header, RunOutput, repo_root, run_with_stdin, work_dir};
use std::path::PathBuf;
use std::process::Command;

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

/// Runs `cirka` with `args`, in a work directory, without the leak check
/// of the environment.
fn cirka(args: &[&str], stdin: Option<&[u8]>) -> RunOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.args(args)
        .current_dir(work_dir("cirka-interp-cli", "cwd"))
        .env_remove("CIRKA_LEAK_CHECK");
    run_with_stdin(cmd, stdin).unwrap()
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
    for interp in MODES {
        let out = run(interp, "run/v001/panic", &[], None);
        assert_eq!(out.stdout, "1\n", "{interp}");
        assert_eq!(out.code, 1, "{interp}");
        assert!(out.stderr.contains("too big"), "{interp}: {}", out.stderr);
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
    let want = expected(rel, "stdout");
    // The report up to the failures is what a native run prints; the text
    // of a failure differs in its first word (the program's name).
    let head = |s: &str| s.split("\nfailures:").next().unwrap().to_string();
    for interp in MODES {
        let out = run_program("test", interp, rel, &[], None);
        assert_eq!(out.code, 1, "{interp}: {}", out.stderr);
        assert_eq!(head(&out.stdout), head(&want), "{interp}");
        assert!(
            out.stdout
                .ends_with("test result: FAILED. 3 passed; 3 failed; 0 filtered out\n"),
            "{interp}: {}",
            out.stdout
        );
        for failure in [
            "---- Main \"a failed assertion fails the test\" ----\n",
            "---- Main \"a panic fails the test\" ----\n",
            "---- Main \"a non-zero exit fails the test\" ----\n",
        ] {
            assert!(out.stdout.contains(failure), "{interp}: {}", out.stdout);
        }
        assert!(
            out.stdout.contains("exit code 3\n"),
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
            "`-o` or `--emit=llvm`",
        ),
        (
            vec!["run", "--interp=fast", "--emit=llvm", file],
            "`-o` or `--emit=llvm`",
        ),
        (
            vec!["run", "--interp=slow", file],
            "unknown interpreter mode `slow`",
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
