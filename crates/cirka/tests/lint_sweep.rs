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

/// Every `*.cirka` file under `dir`, sorted, as `cirka lint` walks a
/// directory: without `_build`, `target`, hidden directories and files,
/// and symbolic links.
fn cirka_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let t = e.file_type().unwrap();
            if t.is_dir() {
                if !(name.starts_with('.') || name == "_build" || name == "target") {
                    walk(&e.path(), out);
                }
            } else if t.is_file() && name.ends_with(".cirka") && !name.starts_with('.') {
                out.push(e.path());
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
    let libs = cirka_files(&root.join("lib/cirkalang"));
    let benches = cirka_files(&root.join("bench"));
    assert!(libs.len() >= 28, "{} library files", libs.len());
    assert!(benches.len() >= 14, "{} benchmark files", benches.len());
    // The files are named one by one (so that a run that lints nothing
    // cannot pass), relative to the repository.
    let files: Vec<String> = libs
        .iter()
        .chain(&benches)
        .map(|f| f.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    let mut args = vec!["--error-format=json"];
    args.extend(files.iter().map(String::as_str));
    let out = lint_in(&root, &args);
    // A directory gives the same files (as `lint_cli` checks for a small
    // one): it is linted too, so that `cirka lint lib/cirkalang` is run.
    let dirs = lint_in(&root, &["--error-format=json", "lib/cirkalang", "bench"]);
    assert_eq!(
        Report::parse(&dirs.stderr).summary,
        Report::parse(&out.stderr).summary,
        "a directory and its files are linted alike"
    );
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

fn run(cwd: &Path, args: &[&str], syntax: Option<&str>, files: &[&Path]) -> RunOutput {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cirka"));
    cmd.arg("lint").args(args).current_dir(cwd);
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
        || out.stderr.contains("internal error: the fixes for")
}

/// The directory and the syntax (of the `-- syntax:` header) of a group,
/// and its files relative to the base.
type Group = ((PathBuf, Option<String>), Vec<PathBuf>);

/// The `*.cirka` files under `base`, grouped by directory and by the
/// syntax their headers ask for, so that a run is one command line.
fn groups(base: &Path) -> Vec<Group> {
    let mut groups: BTreeMap<(PathBuf, Option<String>), Vec<PathBuf>> = BTreeMap::new();
    for f in cirka_files(base) {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
        let syntax = cirka_testkit::Header::parse(&text)
            .get("syntax")
            .filter(|s| matches!(*s, "legacy" | "v2"))
            .map(str::to_string);
        let rel = f.strip_prefix(base).unwrap().to_path_buf();
        groups
            .entry((rel.parent().unwrap().to_path_buf(), syntax))
            .or_default()
            .push(rel);
    }
    groups.into_iter().collect()
}

/// Runs `work` on every group, in parallel.
fn for_each_group(groups: &[Group], work: impl Fn(&Group) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..jobs().min(groups.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(g) = groups.get(i) else {
                        return;
                    };
                    work(g);
                }
            });
        }
    });
}

/// Runs `args` over the files of a group; if it crashes, over each file
/// of it, and returns what crashed.
fn crashes(cwd: &Path, args: &[&str], group: &Group) -> Vec<String> {
    let ((dir, syntax), files) = group;
    let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let out = run(cwd, args, syntax.as_deref(), &refs);
    if !crashed(&out) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for f in refs.iter().copied() {
        let one = run(cwd, args, syntax.as_deref(), &[f]);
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
    found
}

/// `cirka lint` over every test program: errors and warnings are fine
/// there, a panic is not. One run for each directory (and each syntax
/// the headers ask for), so that a crash names its directory; then each
/// file of a directory that crashed, to name the file.
#[test]
fn lint_never_panics_on_the_test_programs() {
    let root = repo_root();
    let base = root.join("tests/cirkalang");
    let groups = groups(&base);
    assert!(groups.iter().map(|g| g.1.len()).sum::<usize>() > 100);
    let failures: Mutex<Vec<String>> = Mutex::new(Vec::new());
    for_each_group(&groups, |g| {
        let found = crashes(&base, &[], g);
        failures.lock().unwrap().extend(found);
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "cirka lint crashed on {} programs:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// A directory removed when it goes out of scope.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the directory `from` to `to`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = e.file_type().unwrap();
        let dest = to.join(e.file_name());
        if t.is_dir() {
            copy_tree(&e.path(), &dest);
        } else if t.is_file() {
            std::fs::copy(e.path(), &dest).unwrap();
        }
    }
}

/// The text of every `*.cirka` file under `base`.
fn snapshot(base: &Path) -> BTreeMap<PathBuf, String> {
    cirka_files(base)
        .into_iter()
        .map(|f| {
            let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).into_owned();
            (f, text)
        })
        .collect()
}

/// `cirka lint --fix` on a copy of the test programs: it never reports an
/// internal error (a fix that left an error in a file, which the safety
/// net would catch), and a second run changes nothing, on the real
/// corpus.
#[test]
fn fix_is_safe_and_idempotent_on_the_test_programs() {
    // A copy in a temporary directory, removed at the end even when the
    // test fails.
    let scratch = TempDir(std::env::temp_dir().join(format!(
        "cirka-lint-fix-corpus-{}",
        std::process::id()
    )));
    let copy = scratch.0.clone();
    let _ = std::fs::remove_dir_all(&copy);
    copy_tree(&repo_root().join("tests/cirkalang"), &copy);
    // A program that is sure to have a fix, so that the run writes at
    // least one file.
    let seed = copy.join("zz-seed/Seed.cirka");
    std::fs::create_dir_all(seed.parent().unwrap()).unwrap();
    std::fs::write(&seed, "module Seed;\n\nfn f(x : Int, y : Int) -> Int { x }\n").unwrap();
    let groups = groups(&copy);
    let before = snapshot(&copy);
    let problems: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let pass = |again: bool| {
        for_each_group(&groups, |g| {
            let ((dir, syntax), files) = g;
            let refs: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
            let out = run(&copy, &["--fix"], syntax.as_deref(), &refs);
            let mut found = Vec::new();
            if crashed(&out) {
                let err: String = out.stderr.chars().take(600).collect();
                found.push(format!(
                    "--fix in {} (exit code {}): {err}",
                    dir.display(),
                    out.code
                ));
            }
            if again && out.stdout.contains("fixed:") {
                found.push(format!(
                    "a second --fix changed files in {}: {}",
                    dir.display(),
                    out.stdout
                ));
            }
            problems.lock().unwrap().extend(found);
        });
    };
    pass(false);
    let first = snapshot(&copy);
    pass(true);
    let second = snapshot(&copy);
    let mut problems = problems.into_inner().unwrap();
    for (f, text) in &second {
        if first.get(f) != Some(text) {
            problems.push(format!("a second --fix changed {}", f.display()));
        }
    }
    problems.sort();
    problems.dedup();
    let fixed = first
        .iter()
        .filter(|(f, t)| before.get(*f) != Some(*t))
        .count();
    if !std::fs::read_to_string(&seed)
        .unwrap()
        .contains("_y : Int")
    {
        problems.push("--fix did not write the seed program".to_string());
    }
    if fixed == 0 {
        problems.push("--fix wrote no file at all".to_string());
    }
    assert!(
        problems.is_empty(),
        "{} problems ({fixed} files fixed by the first run):\n{}",
        problems.len(),
        problems.join("\n")
    );
}
