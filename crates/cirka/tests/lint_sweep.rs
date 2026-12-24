//! `cirka lint` over the libraries, the benchmarks and the test programs
//! (FEAT-0310, P2A-L2): the libraries and the benchmarks are clean (no
//! false positive), and the linter never panics.

mod support;

use cirka_testkit::{RunOutput, jobs, repo_root, run_with_stdin};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use support::{Report, lint_in};

/// The warnings that are true positives and are kept: the end of the
/// file's path, the code, the text of the warning's primary label, and
/// why it stays. Each entry must still occur (a stale one fails).
///
/// A library's true positive is fixed in its source when the fix is a
/// pure cleanup. A benchmark's is kept here: benchmark sources are
/// compared with earlier reports, so they change as little as possible.
const KEPT: &[(&str, &str, &str, &str)] = &[];

/// Every `*.cirka` file under `dir`, sorted.
fn cirka_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "cirka") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

/// The libraries (`lib/cirkalang`) and the CirkaLang benchmarks (`bench`)
/// have no warning, except the kept true positives, and no error.
#[test]
fn the_libraries_and_benchmarks_have_no_warnings() {
    let root = repo_root();
    let libs = cirka_files(&root.join("lib/cirkalang")).len();
    let benches = cirka_files(&root.join("bench")).len();
    assert!(libs >= 28, "{libs} library files");
    assert!(benches >= 14, "{benches} benchmark files");
    let out = lint_in(&root, &["--error-format=json", "lib/cirkalang", "bench"]);
    let r = Report::parse(&out.stderr);
    let mut problems: Vec<String> = Vec::new();
    for e in r.errors() {
        let at = e.primary.as_ref().map_or(String::new(), |(f, _, _)| {
            format!("{f}:{}:{} ", e.line, e.col)
        });
        problems.push(format!("error: {at}{}", e.message));
    }
    let mut used = vec![false; KEPT.len()];
    for w in r.warnings() {
        let Some((file, start, end)) = w.primary.clone() else {
            problems.push(format!("warning without a position: {}", w.message));
            continue;
        };
        let text = std::fs::read_to_string(root.join(&file))
            .ok()
            .and_then(|t| t.get(start..end).map(str::to_string))
            .unwrap_or_default();
        let code = w.code.clone().unwrap_or_default();
        let kept = KEPT
            .iter()
            .position(|(f, c, t, _)| file.ends_with(f) && *c == code && *t == text);
        match kept {
            Some(i) => used[i] = true,
            None => problems.push(format!(
                "{code} {file}:{}:{} `{text}`: {}",
                w.line, w.col, w.message
            )),
        }
    }
    for (i, (f, c, t, _)) in KEPT.iter().enumerate() {
        if !used[i] {
            problems.push(format!("kept warning no longer occurs: {c} {f} `{t}`"));
        }
    }
    assert!(
        problems.is_empty() && out.code == 0,
        "exit code {}; {} problems:\n{}",
        out.code,
        problems.len(),
        problems.join("\n")
    );
    assert_eq!(r.summary, Some((0, KEPT.len())), "{}", out.stderr);
}

fn run(root: &Path, syntax: Option<&str>, files: &[&Path]) -> RunOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("lint").current_dir(root);
    if let Some(s) = syntax {
        cmd.arg(format!("--syntax={s}"));
    }
    cmd.arg("--").args(files);
    run_with_stdin(cmd, None).unwrap()
}

/// A run that panicked or crashed: not 0 (warnings) or 1 (errors).
fn crashed(out: &RunOutput) -> bool {
    !matches!(out.code, 0 | 1)
        || out.stderr.contains("panicked")
        || out.stderr.contains("internal compiler error")
}

/// `cirka lint` over every test program: errors and warnings are fine
/// there, a panic is not. One run for each directory (and each syntax
/// the headers ask for), so that a crash names its directory; then each
/// file of a directory that crashed, to name the file.
#[test]
fn lint_never_panics_on_the_test_programs() {
    let root = repo_root();
    let all = cirka_files(&root.join("tests/cirkalang"));
    assert!(all.len() > 100, "{} test programs", all.len());
    let mut groups: BTreeMap<(PathBuf, Option<String>), Vec<PathBuf>> = BTreeMap::new();
    for f in all {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
        let syntax = cirka_testkit::Header::parse(&text)
            .get("syntax")
            .filter(|s| matches!(*s, "legacy" | "v2"))
            .map(str::to_string);
        let rel = f.strip_prefix(&root).unwrap().to_path_buf();
        groups
            .entry((rel.parent().unwrap().to_path_buf(), syntax))
            .or_default()
            .push(rel);
    }
    let groups: Vec<_> = groups.into_iter().collect();
    let next = AtomicUsize::new(0);
    let failures: Mutex<Vec<String>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs().min(groups.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(((dir, syntax), files)) = groups.get(i) else {
                        return;
                    };
                    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
                    let out = run(&root, syntax.as_deref(), &refs);
                    if !crashed(&out) {
                        continue;
                    }
                    let mut found = Vec::new();
                    for f in refs.iter().copied() {
                        let one = run(&root, syntax.as_deref(), &[f]);
                        if crashed(&one) {
                            let err: String = one.stderr.chars().take(600).collect();
                            found.push(format!("{} (exit code {}): {err}", f.display(), one.code));
                        }
                    }
                    if found.is_empty() {
                        let err: String = out.stderr.chars().take(600).collect();
                        found.push(format!(
                            "{} (exit code {}; no single file reproduces it): {err}",
                            dir.display(),
                            out.code
                        ));
                    }
                    failures.lock().unwrap().extend(found);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "cirka lint crashed on {} programs:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
