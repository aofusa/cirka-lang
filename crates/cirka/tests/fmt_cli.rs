//! `cirka fmt` as a command (FEAT-0306, ADR-165): what it writes, prints
//! and exits with.

use cirka_testkit::{RunOutput, run_with_stdin, work_dir};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// A module of the v2 syntax and its canonical form.
const UGLY: &str = "module Main;\n\nfn   main() -> IO () {   putStrLn \"hi\"   }\n";
const PRETTY: &str = "module Main;\n\nfn main() -> IO () { putStrLn \"hi\" }\n";
/// The same module in the legacy syntax.
const LEGACY: &str = "module Main\n\nmain : IO ()\nmain = putStrLn \"hi\"\n";

/// An empty work directory for `case`.
fn dir(case: &str) -> PathBuf {
    let d = work_dir("cirka-fmt-cli", case);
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

fn fmt_in(dir: &Path, args: &[&str], stdin: Option<&str>) -> RunOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("fmt").args(args).current_dir(dir);
    run_with_stdin(cmd, stdin.map(str::as_bytes)).unwrap()
}

fn fmt(dir: &Path, args: &[&str]) -> RunOutput {
    fmt_in(dir, args, None)
}

#[test]
fn fmt_rewrites_in_place_only_when_changed() {
    let d = dir("in-place");
    let ugly = write(&d, "a.cirka", UGLY);
    let pretty = write(&d, "b.cirka", PRETTY);
    let old = SystemTime::now() - Duration::from_secs(3600);
    for p in [&ugly, &pretty] {
        std::fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    let out = fmt(&d, &["--syntax=v2", "a.cirka", "b.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
    assert_eq!(read(&ugly), PRETTY);
    assert_eq!(read(&pretty), PRETTY);
    let modified = |p: &Path| std::fs::metadata(p).unwrap().modified().unwrap();
    assert!(modified(&ugly) > old, "a.cirka was rewritten");
    assert_eq!(modified(&pretty), old, "b.cirka was not rewritten");
    // Formatting is idempotent.
    let out = fmt(&d, &["--syntax=v2", "--check", "a.cirka"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn fmt_check_exit_codes() {
    let d = dir("check");
    write(&d, "pretty.cirka", PRETTY);
    let ugly = write(&d, "ugly.cirka", UGLY);
    let broken = write(
        &d,
        "broken.cirka",
        "module Main;\n\nfn main( -> IO () { }\n",
    );
    let out = fmt(&d, &["--syntax=v2", "--check", "pretty.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
    let out = fmt(
        &d,
        &["--syntax=v2", "--check", "pretty.cirka", "ugly.cirka"],
    );
    assert_eq!(out.code, 1);
    assert_eq!(out.stdout, "would reformat: ugly.cirka\n");
    assert_eq!(read(&ugly), UGLY, "--check writes nothing");
    // A file that does not parse is an error, and is not changed.
    let out = fmt(&d, &["--syntax=v2", "--check", "broken.cirka"]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
    assert!(out.stderr.contains("error"), "{}", out.stderr);
    let out = fmt(&d, &["--syntax=v2", "broken.cirka"]);
    assert_eq!(out.code, 1);
    assert_eq!(read(&broken), "module Main;\n\nfn main( -> IO () { }\n");
}

#[test]
fn fmt_stdout_and_stdin() {
    let d = dir("stdout");
    let ugly = write(&d, "a.cirka", UGLY);
    let out = fmt(&d, &["--syntax=v2", "--stdout", "a.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, PRETTY, "")
    );
    assert_eq!(read(&ugly), UGLY, "--stdout writes no file");
    // Without files: from stdin to stdout.
    let out = fmt_in(&d, &["--syntax=v2"], Some(UGLY));
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, PRETTY, "")
    );
    let out = fmt_in(&d, &["--syntax=v2", "--check"], Some(UGLY));
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (1, "would reformat: <stdin>\n")
    );
    let out = fmt_in(&d, &["--syntax=v2", "--check"], Some(PRETTY));
    assert_eq!((out.code, out.stdout.as_str()), (0, ""));
    // The syntax of stdin is that of the current directory's package.
    write(
        &d,
        "cirka.toml",
        "[package]\nname = \"app\"\nedition = \"0.1.0\"\nsyntax = \"v2\"\n",
    );
    let out = fmt_in(&d, &[], Some(UGLY));
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, PRETTY, "")
    );
}

#[test]
fn fmt_rejects_legacy_without_to_v2() {
    let d = dir("legacy");
    let legacy = write(&d, "legacy.cirka", LEGACY);
    // The default syntax is v2 (FEAT-0307): a legacy file with no flag and
    // no `cirka.toml` is a file in the other syntax, E1011 as the compiler
    // reports it, and how to convert it.
    let out = fmt(&d, &["legacy.cirka"]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
    for want in [
        "error[E1011]: this file is in the legacy syntax, but it is read in the v2 syntax",
        "convert it to the v2 syntax with `cirka fmt --to-v2`",
    ] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    // The compiler's help (compile it with `--syntax=legacy`) is not for a
    // formatter.
    assert!(!out.stderr.contains("compile it with"), "{}", out.stderr);
    assert!(!out.stderr.contains("--syntax=legacy"), "{}", out.stderr);
    assert_eq!(read(&legacy), LEGACY);
    // `--syntax=legacy` chooses the legacy syntax on purpose: `cirka fmt`
    // formats only the v2 syntax (E1013).
    let out = fmt(&d, &["--syntax=legacy", "legacy.cirka"]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
    for want in [
        "error[E1013]: `cirka fmt` formats the v2 syntax, and `legacy.cirka` is read in the legacy syntax",
        "read in the legacy syntax: `--syntax=legacy`",
        "convert it to the v2 syntax with `cirka fmt --to-v2 legacy.cirka`",
    ] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    assert_eq!(read(&legacy), LEGACY);
    // A file in the v2 syntax read in the legacy syntax: E1011, as the
    // compiler reports it, and how to format it.
    let v2 = write(&d, "v2.cirka", UGLY);
    let out = fmt(&d, &["--syntax=legacy", "v2.cirka"]);
    assert_eq!(out.code, 1);
    for want in [
        "error[E1011]: this file is in the v2 syntax, but it is read in the legacy syntax",
        "format it with `cirka fmt --syntax=v2`",
    ] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    assert_eq!(read(&v2), UGLY);
    // Without a flag the same file is read in the default syntax, and
    // formatted.
    let out = fmt(&d, &["v2.cirka"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(read(&v2), PRETTY);
}

#[test]
fn fmt_reads_syntax_from_cirka_toml() {
    let d = dir("toml");
    let toml = |syntax: &str| {
        format!("[package]\nname = \"app\"\nedition = \"0.1.0\"\nsyntax = \"{syntax}\"\n")
    };
    write(&d, "v2/cirka.toml", &toml("v2"));
    let a = write(&d, "v2/src/Main.cirka", UGLY);
    write(&d, "old/cirka.toml", &toml("legacy"));
    let b = write(&d, "old/src/Main.cirka", LEGACY);
    let out = fmt(&d, &["v2/src/Main.cirka"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert_eq!(read(&a), PRETTY);
    let out = fmt(&d, &["old/src/Main.cirka"]);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr
            .contains("read in the legacy syntax: `syntax = \"legacy\"` in"),
        "{}",
        out.stderr
    );
    assert_eq!(read(&b), LEGACY);
    // `--syntax=` is over the package's syntax.
    let out = fmt(&d, &["--syntax=legacy", "v2/src/Main.cirka"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("E1011"), "{}", out.stderr);
    // A `cirka.toml` that does not load is an error for its files.
    write(&d, "bad/cirka.toml", "[package]\nname = \"bad\"\n");
    let c = write(&d, "bad/src/Main.cirka", UGLY);
    let out = fmt(&d, &["bad/src/Main.cirka"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("missing `edition`"), "{}", out.stderr);
    assert_eq!(read(&c), UGLY);
}

#[test]
fn fmt_walks_directories() {
    let d = dir("walk");
    let files = [
        ("pkg/b.cirka", true),
        ("pkg/a/c.cirka", true),
        ("pkg/a/notes.txt", false),
        ("pkg/.hidden/d.cirka", false),
        ("pkg/_build/e.cirka", false),
        ("pkg/target/f.cirka", false),
    ];
    for (f, _) in files {
        write(&d, f, UGLY);
    }
    let out = fmt(&d, &["--syntax=v2", "--check", "pkg"]);
    assert_eq!(out.code, 1);
    assert_eq!(
        out.stdout,
        "would reformat: pkg/a/c.cirka\nwould reformat: pkg/b.cirka\n"
    );
    // A file named twice is formatted once.
    let out = fmt(&d, &["--syntax=v2", "pkg", "pkg/b.cirka"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    for (f, walked) in files {
        let want = if walked { PRETTY } else { UGLY };
        assert_eq!(read(&d.join(f)), want, "{f}");
    }
    // A directory without modules: nothing to do.
    std::fs::create_dir_all(d.join("empty")).unwrap();
    let out = fmt(&d, &["--syntax=v2", "empty"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
    let out = fmt(&d, &["--syntax=v2", "missing"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("cannot read missing"), "{}", out.stderr);
}

#[test]
fn fmt_usage_errors_exit_2() {
    let d = dir("usage");
    write(&d, "a.cirka", PRETTY);
    write(&d, "b.cirka", PRETTY);
    for (args, why) in [
        (
            &["--stdout", "a.cirka", "b.cirka"][..],
            "`--stdout` writes the result for one file",
        ),
        (
            &["--check", "--stdout", "a.cirka"],
            "cannot be used together",
        ),
        (&["--stdout", "."], "and there are 2"),
        (&["--syntax=v3", "a.cirka"], "unknown syntax mode"),
        (&["--error-format=xml", "a.cirka"], "unknown error format"),
        (
            &["--frobnicate", "a.cirka"],
            "unknown option `--frobnicate`",
        ),
    ] {
        let out = fmt(&d, args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.starts_with("cirka fmt: "),
            "{args:?}: {}",
            out.stderr
        );
        assert!(out.stderr.contains(why), "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("usage: cirka fmt"),
            "{args:?}: {}",
            out.stderr
        );
    }
    let out = fmt(&d, &["--help"]);
    assert_eq!(out.code, 0);
    assert!(out.stdout.starts_with("usage: cirka fmt"), "{}", out.stdout);
}

#[test]
fn fmt_reports_in_json() {
    let d = dir("json");
    write(&d, "legacy.cirka", LEGACY);
    // Read in the legacy syntax, which it is written in, whatever the
    // default syntax is (FEAT-0307): E1013, not E1011.
    let out = fmt(
        &d,
        &["--error-format=json", "--syntax=legacy", "legacy.cirka"],
    );
    assert_eq!(out.code, 1);
    let lines: Vec<&str> = out.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{}", out.stderr);
    assert!(
        lines[0].starts_with("{\"type\":\"diagnostic\",\"code\":\"E1013\""),
        "{}",
        lines[0]
    );
    assert_eq!(
        lines[1],
        "{\"type\":\"summary\",\"errors\":1,\"warnings\":0}"
    );
    let out = fmt(&d, &["--error-format=json", "--bad"]);
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.starts_with("{\"type\":\"diagnostic\""),
        "{}",
        out.stderr
    );
}

/// Two legacy modules, `Main` importing `Lib`, and their conversions.
const LIB: &str = "module Lib\n\nsame : a -> a\nsame x = x\n";
const LIB_V2: &str = "module Lib;\n\nfn same[implicit a : Type](x : a) -> a { x }\n";
const MAIN: &str = "module Main\n\nimport Lib\n\nmain : IO ()\nmain = printInt (same 42)\n";
const MAIN_V2: &str = "module Main;\n\nimport Lib;\n\nfn main() -> IO () { printInt (same 42) }\n";
const TO_V2_HINT: &str = "hint: the converted files are read in the v2 syntax unless the cirka.toml of their package sets `syntax = \"legacy\"` under `[package]` (change it to \"v2\", or pass `--syntax=v2`)
";

#[test]
fn fmt_to_v2_is_two_phase() {
    let d = dir("to-v2");
    let bad_text = "module Bad\n\nmatch : Int\nmatch = 1\n";
    let bad = write(&d, "Bad.cirka", bad_text);
    let lib = write(&d, "Lib.cirka", LIB);
    let main = write(&d, "Main.cirka", MAIN);
    // One file cannot be converted: none is written, so that the same
    // command converts them all once it is fixed.
    let out = fmt(&d, &["--to-v2", "."]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{}", out.stderr);
    for want in [
        "error[E1012]: `match` is a keyword of the v2 syntax",
        "note: no file was written: 1 of 3 files cannot be converted",
        "fix the errors above, then run the command again",
    ] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    assert_eq!(read(&bad), bad_text);
    assert_eq!(read(&lib), LIB);
    assert_eq!(read(&main), MAIN);
    std::fs::write(&bad, "module Bad\n\nmatched : Int\nmatched = 1\n").unwrap();
    // `Main` is converted with `Lib` as it is on disk, in the legacy
    // syntax, though `Lib` comes first and is converted by the same run.
    let out = fmt(&d, &["--to-v2", "."]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        out.stdout,
        format!(
            "converted: ./Bad.cirka\nconverted: ./Lib.cirka\nconverted: ./Main.cirka\n{TO_V2_HINT}"
        )
    );
    assert_eq!(read(&lib), LIB_V2);
    assert_eq!(read(&main), MAIN_V2);
    // The converted files are in their canonical form.
    let out = fmt(&d, &["--syntax=v2", "--check", "Lib.cirka", "Main.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
    // A file of the v2 syntax is not converted again.
    let out = fmt(&d, &["--to-v2", "Lib.cirka"]);
    assert_eq!(out.code, 1);
    for want in [
        "error[E1011]: this file is in the v2 syntax, but it is read in the legacy syntax",
        "format it with `cirka fmt --syntax=v2`",
    ] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    assert_eq!(read(&lib), LIB_V2);
}

#[cfg(unix)]
#[test]
fn fmt_to_v2_writes_all_or_none_when_a_file_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("to-v2-read-only");
    let lib = write(&d, "Lib.cirka", LIB);
    let main = write(&d, "Main.cirka", MAIN);
    std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o444)).unwrap();
    let out = fmt(&d, &["--to-v2", "."]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""), "{}", out.stderr);
    for want in ["cannot write ./Main.cirka", "no file was written"] {
        assert!(out.stderr.contains(want), "{want}\n{}", out.stderr);
    }
    assert_eq!(read(&lib), LIB, "Lib.cirka is not written either");
    assert_eq!(read(&main), MAIN);
    // Once the file can be written, the same command converts both.
    std::fs::set_permissions(&main, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = fmt(&d, &["--to-v2", "."]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(read(&lib), LIB_V2);
    assert_eq!(read(&main), MAIN_V2);
}

#[test]
fn fmt_to_v2_reads_the_imports_converted_before() {
    // A program converted one file at a time: `Main` imports `Lib`, which
    // is in the v2 syntax once it is converted. In a directory, and in a
    // package whose `cirka.toml` still says the legacy syntax.
    let d = dir("to-v2-one-by-one");
    write(
        &d,
        "pkg/cirka.toml",
        "[package]\nname = \"app\"\nedition = \"0.1.0\"\nsyntax = \"legacy\"\n",
    );
    let bad_text = "module Main\n\nimport Lib\n\nmatch : Int\nmatch = same 1\n\nmain : IO ()\nmain = printInt match\n";
    for src in ["dir", "pkg/src"] {
        let lib = write(&d, &format!("{src}/Lib.cirka"), LIB);
        let main = write(&d, &format!("{src}/Main.cirka"), bad_text);
        let src = d.join(src);
        let out = fmt(&src, &["--to-v2", "Lib.cirka"]);
        assert_eq!(
            (out.code, out.stdout.as_str(), out.stderr.as_str()),
            (
                0,
                format!("converted: Lib.cirka\n{TO_V2_HINT}").as_str(),
                ""
            ),
            "{}",
            src.display()
        );
        assert_eq!(read(&lib), LIB_V2);
        // The errors of `Main` are its own, not those of reading `Lib`.
        let out = fmt(&src, &["--to-v2", "Main.cirka"]);
        assert_eq!(out.code, 1);
        assert!(
            out.stderr
                .contains("error[E1012]: `match` is a keyword of the v2 syntax")
                && !out.stderr.contains("E1011"),
            "{}: {}",
            src.display(),
            out.stderr
        );
        assert_eq!(read(&main), bad_text);
        std::fs::write(&main, MAIN).unwrap();
        let out = fmt(&src, &["--to-v2", "Main.cirka"]);
        assert_eq!(
            (out.code, out.stderr.as_str()),
            (0, ""),
            "{}: {}",
            src.display(),
            out.stdout
        );
        assert_eq!(read(&main), MAIN_V2);
    }
}

#[test]
fn fmt_to_v2_check_is_a_dry_run() {
    let d = dir("to-v2-check");
    let lib = write(&d, "Lib.cirka", LIB);
    write(&d, "Bad.cirka", "module Bad\n\nmatch : Int\nmatch = 1\n");
    let out = fmt(&d, &["--to-v2", "--check", "Lib.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, "", "")
    );
    let out = fmt(&d, &["--to-v2", "--check", "Bad.cirka"]);
    assert_eq!((out.code, out.stdout.as_str()), (1, ""));
    assert!(out.stderr.contains("E1012"), "{}", out.stderr);
    assert_eq!(read(&lib), LIB);
    // `--stdout` and stdin print the result; `--no-sorts` writes `_`.
    let out = fmt(&d, &["--to-v2", "--stdout", "Lib.cirka"]);
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, LIB_V2, "")
    );
    let out = fmt(&d, &["--to-v2", "--no-sorts", "--stdout", "Lib.cirka"]);
    assert_eq!(out.stdout, LIB_V2.replace("a : Type", "a : _"));
    let out = fmt_in(&d, &["--to-v2"], Some(MAIN));
    assert_eq!(
        (out.code, out.stdout.as_str(), out.stderr.as_str()),
        (0, MAIN_V2, "")
    );
    assert_eq!(read(&lib), LIB);
    // Options that do not go with `--to-v2`.
    for (args, why) in [
        (
            &["--to-v2", "--syntax=v2"][..],
            "cannot be used with `--syntax=v2`",
        ),
        (&["--no-sorts"], "`--no-sorts` is an option of `--to-v2`"),
    ] {
        let out = fmt(&d, args);
        assert_eq!(out.code, 2, "{args:?}");
        assert!(out.stderr.contains(why), "{args:?}: {}", out.stderr);
    }
}
