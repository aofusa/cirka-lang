//! `achc repl` through its standard input (FEAT-0309, ADR-217): Haskell
//! declarations and expressions, evaluated by a generated `main`.

use cirka_testkit::{RunOutput, run_with_stdin, work_dir};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn achc_repl(stdin: &str) -> RunOutput {
    static CASE: AtomicUsize = AtomicUsize::new(0);
    let cwd = work_dir(
        "achc-repl-cli",
        &format!("run-{}", CASE.fetch_add(1, Ordering::Relaxed)),
    );
    std::fs::remove_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&cwd).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_achc"));
    cmd.arg("repl")
        .current_dir(&cwd)
        .env_remove("CIRKA_LEAK_CHECK");
    run_with_stdin(cmd, Some(stdin.as_bytes())).unwrap()
}

#[test]
fn declarations_and_expressions() {
    let out = achc_repl(
        "double x = x * 2
double 21
data T = A | B deriving Show
B
let y = double 5
y + 1
putStrLn \"hi\"
:{
triple :: Int -> Int
triple x = x * 3
:}
triple 3
double x = x * 4
double 1
",
    );
    assert_eq!(out.stdout, "42\nB\n11\nhi\n9\n4\n", "{}", out.stderr);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
}

#[test]
fn type_load_and_errors() {
    let dir = work_dir("achc-repl-cli", "base");
    let file = dir.join("Main.hs");
    std::fs::write(
        &file,
        "module Main where\n\nsquare :: Int -> Int\nsquare x = x * x\n\nmain :: IO ()\nmain = print (square 3)\n",
    )
    .unwrap();
    let out = achc_repl(&format!(
        ":type 'c'\n:load {}\nsquare 4\nundefinedName\n:bogus\n:verify\nsquare 5\n",
        file.display()
    ));
    assert_eq!(out.stdout, "'c' :: Char\n16\n25\n", "{}", out.stderr);
    let err = &out.stderr;
    assert!(err.contains("<repl>:4:"), "{err}");
    assert!(err.contains("achc: unknown command `:bogus`"), "{err}");
    assert!(
        err.contains("achc: `:verify` is not available in `achc repl`"),
        "{err}"
    );
    assert_eq!(out.code, 0);
}
