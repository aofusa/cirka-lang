//! `achc repl` through its standard input (FEAT-0309, ADR-217): Haskell
//! declarations and expressions, evaluated by a generated `main`.

use cirka_testkit::{RunOutput, run_with_stdin_timeout, work_dir};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// The longest wait: a loop that does not end fails the test.
const WAIT: Duration = Duration::from_secs(60);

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
    run_with_stdin_timeout(cmd, Some(stdin.as_bytes()), WAIT).unwrap()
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

#[test]
fn check_stats_reload_and_errors() {
    let out = achc_repl(
        "double x = x * 2
:check
:stats
double 4
:stats
f x = = 1

let z = undefinedName
:reload
1 + 1
",
    );
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(
        lines[..3],
        ["ok", "no evaluation yet", "8"],
        "{}",
        out.stderr
    );
    let names: Vec<&str> = lines[3..8]
        .iter()
        .map(|l| l.split(':').next().unwrap())
        .collect();
    assert_eq!(
        names,
        ["allocations", "frees", "most live", "leaked", "steps"]
    );
    assert_eq!(lines[8..], ["2"], "{}", out.stderr);
    let err = &out.stderr;
    // The parse error (line 6) and the unknown name (line 8).
    assert!(err.contains("<repl>:6:"), "{err}");
    assert!(err.contains("<repl>:8:"), "{err}");
    assert!(err.contains("achc: no file is loaded\n"), "{err}");
    assert!(!err.contains("internal compiler error"), "{err}");
    assert_eq!(out.code, 0);
}

/// An annotated expression is an expression, an infix definition is named
/// by its operator, a value without `Show` is evaluated, and the session's
/// definitions hide what the Prelude and the loaded module export.
#[test]
fn names_annotations_and_hiding() {
    let dir = work_dir("achc-repl-cli", "shapes");
    let file = dir.join("Shapes.hs");
    std::fs::write(
        &file,
        "module Shapes where\n\nsquare :: Int -> Int\nsquare x = x * x\n",
    )
    .unwrap();
    let out = achc_repl(&format!(
        "read \"5\" :: Int
length [1, 2, 3] :: Int
x <+> y = x + y
3 <+> 4
a <+> b = a * b
3 <+> 4
data T = A
A
lookup n = n + 1
lookup 41
:load {}
square 3
square x = x + 1000
square 3
it = 5
",
        file.display()
    ));
    assert_eq!(
        out.stdout, "5\n3\n7\n12\n<value> : T\n42\n9\n1003\n",
        "{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("achc: `it` cannot be defined in the repl\n"),
        "{}",
        out.stderr
    );
    assert_eq!(out.code, 0);
}

/// The constructors, fields and methods of a declaration are session
/// names too: they win over the Prelude's without an ambiguity error, and
/// the generated `main` still uses the library's `print` and `seq` when
/// the session defines names like them.
#[test]
fn constructors_fields_and_library_names_of_the_session() {
    let out = achc_repl(
        "data O = Nothing | Just2 { print :: Int }
Nothing
print (Just2 7)
seq a b = 99
42
data U = U
U
class Sized a where { return :: a -> Int }
instance Sized Bool where { return _ = 5 }
return True
putStrLn \"done\"
data R = R { it :: Int }
",
    );
    assert_eq!(
        out.stdout, "<value> : O\n7\n42\n<value> : U\n5\ndone\n",
        "{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("achc: `it` cannot be defined in the repl\n"),
        "{}",
        out.stderr
    );
    assert_eq!(out.code, 0);
}
