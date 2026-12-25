//! `cirka lint` as a command (FEAT-0310, ADR-193..195): `--fix`,
//! directories, and the edits in the JSON output.

mod support;

use cirka_testkit::work_dir;
use std::path::{Path, PathBuf};
use support::{Report, apply_all, lint_in};

/// A module with three fixable warnings: an unused import (a module that
/// declares nothing the program needs), an unused parameter and an unused
/// local variable. `main` uses `f` and `g`, so that nothing else is
/// reported.
const FIXABLE: &str = "module Main;\n\
\n\
import Util;\n\
\n\
fn f(x : Int, y : Int) -> Int { x }\n\
\n\
fn g(n : Int) -> Int { let k = n + 1; n }\n\
\n\
fn main() -> IO () { printInt (f 1 2 + g 3) }\n";

/// What `--fix` makes of [`FIXABLE`].
const FIXED: &str = "module Main;\n\
\n\
\n\
fn f(x : Int, _y : Int) -> Int { x }\n\
\n\
fn g(n : Int) -> Int { let _k = n + 1; n }\n\
\n\
fn main() -> IO () { printInt (f 1 2 + g 3) }\n";

const UTIL: &str = "module Util;\n\nfn one() -> Int { 1 }\n";

/// A module with an error (an unknown name) and a warning.
const BROKEN: &str = "module Broken;\n\nfn f(x : Int, y : Int) -> Int { zzz }\n";

/// A warning that has no fix (an unused private definition).
const PRIVATE: &str = "module Main;\n\
\n\
private fn helper() -> Int { 1 }\n\
\n\
fn f(x : Int, y : Int) -> Int { x }\n";

/// An empty work directory for `case`.
fn dir(case: &str) -> PathBuf {
    let d = work_dir("cirka-lint-cli", case);
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(dir: &Path, file: &str, text: &str) -> PathBuf {
    let p = dir.join(file);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, text).unwrap();
    p
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn warnings_of(stderr: &str) -> Vec<(String, String)> {
    let r = Report::parse(stderr);
    r.warnings()
        .iter()
        .map(|d| (d.code.clone().unwrap_or_default(), d.message.clone()))
        .collect()
}

#[test]
fn reports_the_warnings_and_exits_with_zero() {
    let d = dir("report");
    write(&d, "Util.cirka", UTIL);
    write(&d, "Main.cirka", FIXABLE);
    let out = lint_in(&d, &["--error-format=json", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let r = Report::parse(&out.stderr);
    let codes: Vec<_> = r
        .warnings()
        .iter()
        .map(|w| w.code.clone().unwrap())
        .collect();
    assert_eq!(codes, ["W1401", "W1402", "W1402"], "{}", out.stderr);
    assert_eq!(r.summary, Some((0, 3)));
    assert_eq!(
        read(&d.join("Main.cirka")),
        FIXABLE,
        "no --fix: not written"
    );
}

#[test]
fn fix_writes_the_safe_fixes_and_is_idempotent() {
    let d = dir("fix");
    write(&d, "Util.cirka", UTIL);
    let main = write(&d, "Main.cirka", FIXABLE);
    let out = lint_in(&d, &["--fix", "--error-format=json", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(read(&main), FIXED);
    assert!(
        out.stdout.contains("fixed: Main.cirka (3 fixes)"),
        "{}",
        out.stdout
    );
    // Nothing is left to report.
    assert_eq!(
        Report::parse(&out.stderr).summary,
        Some((0, 0)),
        "{}",
        out.stderr
    );
    // A second run changes nothing, and does not touch the file.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&main)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let again = lint_in(&d, &["--fix", "--error-format=json", "Main.cirka"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(read(&main), FIXED);
    assert_eq!(again.stdout, "");
    let modified = std::fs::metadata(&main).unwrap().modified().unwrap();
    assert_eq!(modified, old, "an unchanged file is not rewritten");
    // No temporary file is left.
    let mut names: Vec<String> = std::fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["Main.cirka", "Util.cirka"]);
}

#[test]
fn fix_reports_the_warnings_that_are_left() {
    let d = dir("left");
    let main = write(&d, "Main.cirka", PRIVATE);
    let out = lint_in(&d, &["--fix", "--error-format=json", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        read(&main),
        "module Main;\n\nprivate fn helper() -> Int { 1 }\n\nfn f(x : Int, _y : Int) -> Int { x }\n"
    );
    let left = warnings_of(&out.stderr);
    assert_eq!(left.len(), 1, "{}", out.stderr);
    assert_eq!(left[0].0, "W1403");
    // In the human format too.
    let human = lint_in(&d, &["--fix", "Main.cirka"]);
    assert_eq!(human.code, 0, "{}", human.stderr);
    assert!(human.stderr.contains("W1403"), "{}", human.stderr);
    assert_eq!(human.stdout, "");
}

#[test]
fn fix_leaves_a_file_with_errors_alone() {
    let d = dir("errors");
    write(&d, "Util.cirka", UTIL);
    let broken = write(&d, "Broken.cirka", BROKEN);
    let good = write(&d, "Main.cirka", FIXABLE);
    let out = lint_in(
        &d,
        &["--fix", "--error-format=json", "Broken.cirka", "Main.cirka"],
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(read(&broken), BROKEN);
    // The other file is still fixed.
    assert_eq!(read(&good), FIXED);
    let r = Report::parse(&out.stderr);
    assert!(!r.errors().is_empty(), "{}", out.stderr);
    assert!(
        r.warnings().is_empty(),
        "a file with errors is not linted: {}",
        out.stderr
    );
}

#[cfg(unix)]
#[test]
fn fix_keeps_the_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("mode");
    write(&d, "Util.cirka", UTIL);
    let main = write(&d, "Main.cirka", FIXABLE);
    std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o640)).unwrap();
    let out = lint_in(&d, &["--fix", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(read(&main), FIXED);
    let mode = std::fs::metadata(&main).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn a_directory_means_every_cirka_file_under_it_in_order() {
    let d = dir("dir");
    write(
        &d,
        "pkg/b.cirka",
        "module B;\n\nfn f(x : Int, y : Int) -> Int { x }\n",
    );
    write(
        &d,
        "pkg/a.cirka",
        "module A;\n\nfn f(x : Int, y : Int) -> Int { x }\n",
    );
    write(
        &d,
        "pkg/sub/c.cirka",
        "module C;\n\nfn f(x : Int, y : Int) -> Int { x }\n",
    );
    write(&d, "pkg/notes.txt", "not a module");
    write(
        &d,
        "pkg/_build/z.cirka",
        "module Z;\n\nfn f(x : Int, y : Int) -> Int { x }\n",
    );
    let out = lint_in(&d, &["--error-format=json", "pkg"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let r = Report::parse(&out.stderr);
    let files: Vec<String> = r
        .warnings()
        .iter()
        .map(|w| w.primary.clone().unwrap().0)
        .collect();
    assert_eq!(files, ["pkg/a.cirka", "pkg/b.cirka", "pkg/sub/c.cirka"]);
    // `--fix` over the directory, and a file named twice is linted once.
    let out = lint_in(&d, &["--fix", "pkg", "pkg/a.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    for f in ["a", "b", "sub/c"] {
        let text = read(&d.join(format!("pkg/{f}.cirka")));
        assert!(text.contains("_y : Int"), "{f}: {text}");
    }
    assert_eq!(
        out.stdout.matches("fixed: pkg/a.cirka").count(),
        1,
        "{}",
        out.stdout
    );
    assert!(
        read(&d.join("pkg/_build/z.cirka")).contains("(x : Int, y : Int)"),
        "_build is not walked"
    );
}

#[test]
fn a_missing_file_and_a_usage_error() {
    let d = dir("usage");
    let out = lint_in(&d, &["nothing.cirka"]);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("cannot read nothing.cirka"),
        "{}",
        out.stderr
    );
    let out = lint_in(&d, &["--fix"]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("no file to lint"), "{}", out.stderr);
    let out = lint_in(&d, &["--unfix", "a.cirka"]);
    assert_eq!(out.code, 2);
    // An empty directory is not an error.
    std::fs::create_dir_all(d.join("empty")).unwrap();
    let out = lint_in(&d, &["empty"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
}

/// An agent applies every edit of one `--error-format=json` output in
/// one step, and gets the text that `--fix` writes (lint.md section 7).
#[test]
fn the_json_edits_apply_in_one_step_like_fix() {
    let d = dir("json");
    write(&d, "Util.cirka", UTIL);
    // Several fixable warnings, with a multi-byte character before them.
    let src = FIXABLE.replace(
        "fn main()",
        "-- \u{3042}\u{3044}\u{3046} (multi-byte text)\nfn h(a : Int, b : Int, c : Int) -> Int { a }\n\nfn main()",
    );
    let main = write(&d, "Main.cirka", &src);
    let out = lint_in(&d, &["--error-format=json", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let r = Report::parse(&out.stderr);
    let ws = r.warnings();
    assert_eq!(ws.len(), 5, "{}", out.stderr);
    for w in &ws {
        // The rule (its code), the level and the span of each warning.
        assert!(w.code.as_deref().is_some_and(|c| c.starts_with("W14")));
        assert_eq!(w.severity, "warning");
        let (file, start, end) = w.primary.clone().unwrap();
        assert_eq!(file, "Main.cirka");
        assert!(start <= end && end <= src.len());
        // The note names the rule.
        assert!(w.notes.iter().any(|n| n.contains("is on by default")));
        // Each fix is its edits, in the file, on the bytes they replace.
        assert!(!w.edits.is_empty());
        for e in &w.edits {
            assert_eq!(e.file, "Main.cirka");
            assert!(src.is_char_boundary(e.start) && src.is_char_boundary(e.end));
        }
    }
    let one_step = apply_all(&src, "Main.cirka", &ws);
    assert_ne!(one_step, src);
    // The same text as `--fix` on a copy.
    let copy = write(&d, "copy/Main.cirka", &src);
    write(&d, "copy/Util.cirka", UTIL);
    let fixed = lint_in(&d.join("copy"), &["--fix", "Main.cirka"]);
    assert_eq!(fixed.code, 0, "{}", fixed.stderr);
    assert_eq!(read(&copy), one_step);
    assert!(one_step.contains("_b : Int, _c : Int"), "{one_step}");
    // And what it wrote is clean.
    let again = lint_in(&d.join("copy"), &["--error-format=json", "Main.cirka"]);
    assert_eq!(Report::parse(&again.stderr).summary, Some((0, 0)));
    assert_eq!(read(&main), src);
}

/// A module of the libraries lints like any other: in the library syntax,
/// with the libraries as its roots (`cirka lint lib/cirkalang` works).
#[test]
fn a_library_module_lints_like_any_other() {
    let lib = cirka_testkit::repo_root().join("lib/cirkalang");
    let d = dir("lib");
    let out = lint_in(
        &d,
        &[
            "--error-format=json",
            lib.join("core/Prelude.cirka").to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        Report::parse(&out.stderr).errors().is_empty(),
        "{}",
        out.stderr
    );
    // The flag does not change how a library module is read.
    let out = lint_in(
        &d,
        &[
            "--syntax=legacy",
            "--error-format=json",
            lib.join("std/Std/Time.cirka").to_str().unwrap(),
        ],
    );
    assert!(
        Report::parse(&out.stderr).errors().is_empty(),
        "{}",
        out.stderr
    );
}

/// A module with the redundant forms of P2A-L1b in the v2 syntax: a
/// literal condition (only reported), a `requires (True)`, a repeated
/// `requires`, parentheses around an atom and around parentheses, and a
/// `do` around one expression.
const SYNTAX_RULES: &str = "module Main;\n\
\n\
fn pick(a : Int, b : Int) -> Int { if (True) { a } else { b } }\n\
\n\
fn twice(x : Int) -> Int requires (True) { x + x }\n\
\n\
fn twice_same(x : Int) -> Int\n  requires (x > 0)\n  requires (x > 0)\n{\n  ((x + 1))\n}\n\
\n\
fn plus_one(x : Int) -> Int { twice (x) + (1) }\n\
\n\
fn main() -> IO () do { printInt (pick 1 2 + twice 3 + plus_one 5) }\n";

/// What `--fix` makes of [`SYNTAX_RULES`]: everything but the literal
/// condition, which stays as a warning.
const SYNTAX_RULES_FIXED: &str = "module Main;\n\
\n\
fn pick(a : Int, b : Int) -> Int { if (True) { a } else { b } }\n\
\n\
fn twice(x : Int) -> Int { x + x }\n\
\n\
fn twice_same(x : Int) -> Int\n  requires (x > 0)\n{\n  (x + 1)\n}\n\
\n\
fn plus_one(x : Int) -> Int { twice x + 1 }\n\
\n\
fn main() -> IO () { printInt (pick 1 2 + twice 3 + plus_one 5) }\n";

#[test]
fn fix_removes_the_redundant_forms_and_keeps_the_program_valid() {
    let d = dir("syntax-rules");
    let main = write(&d, "Main.cirka", SYNTAX_RULES);
    let report = lint_in(&d, &["--error-format=json", "Main.cirka"]);
    assert_eq!(report.code, 0, "{}", report.stderr);
    let mut codes: Vec<String> = warnings_of(&report.stderr)
        .into_iter()
        .map(|(c, _)| c)
        .collect();
    codes.sort();
    assert_eq!(
        codes,
        [
            "W1405", "W1406", "W1406", "W1407", "W1407", "W1407", "W1408"
        ],
        "{}",
        report.stderr
    );
    // `--fix` re-reads the text it writes (name resolution and
    // elaboration): an error would be an internal error and no write.
    let out = lint_in(&d, &["--fix", "--error-format=json", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(read(&main), SYNTAX_RULES_FIXED);
    assert!(out.stdout.contains("fixed: Main.cirka"), "{}", out.stdout);
    let left = warnings_of(&out.stderr);
    assert_eq!(left.len(), 1, "{}", out.stderr);
    assert_eq!(left[0].0, "W1405");
    // A second run changes nothing.
    let again = lint_in(&d, &["--fix", "--error-format=json", "Main.cirka"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(again.stdout, "");
    assert_eq!(read(&main), SYNTAX_RULES_FIXED);
}

#[test]
fn fix_removes_the_redundant_forms_of_the_legacy_syntax() {
    let d = dir("syntax-rules-legacy");
    let src = "module Main\n\
\n\
id1 : Int -> Int\n\
id1 x = x\n\
\n\
twice : Int -> Int\n  requires True\n\
twice x = id1 (x) + (1)\n\
\n\
main : IO ()\n\
main = do\n  printInt (twice 3)\n";
    let main = write(&d, "Main.cirka", src);
    let out = lint_in(&d, &["--fix", "--syntax=legacy", "Main.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        read(&main),
        "module Main\n\
\n\
id1 : Int -> Int\n\
id1 x = x\n\
\n\
twice : Int -> Int\n\
twice x = id1 x + 1\n\
\n\
main : IO ()\n\
main =\n  printInt (twice 3)\n"
    );
    let again = lint_in(
        &d,
        &["--syntax=legacy", "--error-format=json", "Main.cirka"],
    );
    assert_eq!(
        Report::parse(&again.stderr).summary,
        Some((0, 0)),
        "{}",
        again.stderr
    );
}
