//! The Release workflow's static checks (FEAT-0347, unit R1, 23-distribution.md
//! §10, ADR-428): `scripts/release-plan.py` (the tag, the version, `latest`,
//! the tag's commit in main), `scripts/release-notes.py` and
//! `scripts/check-release-workflow.py` on the real `.github/workflows/
//! release.yml` and on mutated copies of it. Nothing needs Docker, the network
//! or a built `cirka`: the tests run the scripts on files they write (and on a
//! small git repository made in a temporary directory).
//!
//! Unit R2 adds `scripts/dist-scan.py` (23-distribution.md §10.5): the tests
//! make dummy trees and lists in a temporary directory and run the scan on them
//! (`tests/dist/make_inputs.py` writes the small ELF, PE, `ar` and Open SDK
//! inputs).
//!
//! Unit R5a adds `scripts/dist-archive.sh` (23-distribution.md §8.2, §8.3) and
//! the shared list `dist/llvm-tools.txt`: the tests make fake products and
//! fake llvm-mingw archives (`tests/dist/make_archive_inputs.py`), run the
//! script offline and read the archives back.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// A fresh, empty directory for one use, removed when the guard is dropped.
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh(name: &str) -> Tmp {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("cirka-dist-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

/// The result of one script run.
struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Out {
    /// The `key=value` lines of stdout.
    fn vars(&self) -> HashMap<String, String> {
        self.stdout
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
}

fn python(script: &str, cwd: &Path, args: &[&str]) -> Out {
    let r = Command::new("python3")
        .args(["-I", "-B"])
        .arg(root().join(script))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    Out {
        code: r.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&r.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&r.stderr).into_owned(),
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let r = Command::new("git")
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        r.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&r.stderr)
    );
    String::from_utf8_lossy(&r.stdout).trim().to_string()
}

// ---- scripts/release-plan.py ----

/// A git repository with the files the plan reads: `main` has the commits
/// `on_main` (older) and `main_tip`; `off_main` is on the branch `side`.
struct Fixture {
    dir: Tmp,
    on_main: String,
    main_tip: String,
    off_main: String,
}

impl Fixture {
    /// `cargo` is the version of Cargo.toml; `changelog` the versions that
    /// have a heading in CHANGELOG.md.
    fn new(cargo: &str, changelog: &[&str]) -> Fixture {
        let dir = fresh("plan");
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let on_main = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["checkout", "-q", "-b", "side"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "side"]);
        let off_main = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["checkout", "-q", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "three"]);
        let main_tip = git(&dir, &["rev-parse", "HEAD"]);
        let f = Fixture {
            dir,
            on_main,
            main_tip,
            off_main,
        };
        std::fs::write(
            f.dir.join("Cargo.toml"),
            format!("[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"{cargo}\"\nedition = \"2024\"\n"),
        )
        .unwrap();
        let mut log = String::from("# Changelog\n\n");
        for v in changelog {
            log.push_str(&format!("## CirkaLang v{v}\n\nNotes of {v}.\n\n"));
        }
        std::fs::write(f.dir.join("CHANGELOG.md"), log).unwrap();
        f.lists(&[], &[]);
        f
    }

    /// The existing tags and Releases, one per line.
    fn lists(&self, tags: &[&str], releases: &[&str]) {
        std::fs::write(self.dir.join("tags.txt"), tags.join("\n") + "\n").unwrap();
        std::fs::write(self.dir.join("releases.txt"), releases.join("\n") + "\n").unwrap();
    }

    fn run(&self, tag: &str, commit: &str, main_ref: &str) -> Out {
        // `--key=value`, so that a value that looks like an option (`--all`)
        // reaches the plan's own check instead of argparse's usage error.
        let commit = format!("--commit={commit}");
        let main_ref = format!("--main-ref={main_ref}");
        python(
            "scripts/release-plan.py",
            &self.dir,
            &[
                "--tag",
                tag,
                "--cargo",
                "Cargo.toml",
                "--changelog",
                "CHANGELOG.md",
                "--tags",
                "tags.txt",
                "--releases",
                "releases.txt",
                commit.as_str(),
                main_ref.as_str(),
            ],
        )
    }

    /// The plan of a tag whose commit is on main.
    fn plan(&self, tag: &str) -> Out {
        self.run(tag, &self.main_tip, "main")
    }
}

#[test]
fn plan_accepts_the_tags_that_match_cargo_and_the_changelog() {
    for v in ["0.0.3", "0.1.1", "0.7.12"] {
        let f = Fixture::new(v, &[v, "0.0.1"]);
        let o = f.plan(&format!("cirkalang-v{v}"));
        assert_eq!(o.code, 0, "{v}: {}", o.stderr);
        let vars = o.vars();
        assert_eq!(vars["version"], v);
        assert_eq!(vars["tag"], format!("cirkalang-v{v}"));
        assert_eq!(vars["publish"], "true");
        assert_eq!(o.stdout.lines().count(), 4, "{}", o.stdout);
    }
}

#[test]
fn plan_refuses_the_tags_that_do_not_match() {
    // (tag, Cargo.toml version, versions with a CHANGELOG heading, the check)
    let cases: &[(&str, &str, &[&str], &str)] = &[
        ("cirkalang-v1.0.0", "1.0.0", &["1.0.0"], "tag-pattern"),
        ("cirkalang-v0.0.x", "0.0.1", &["0.0.1"], "tag-pattern"),
        ("cirkalang-v0.01.2", "0.01.2", &["0.01.2"], "tag-pattern"),
        ("cirkalang-v0.1.01", "0.1.01", &["0.1.01"], "tag-pattern"),
        (
            "cirkalang-v0.1.1000.1",
            "0.1.1000.1",
            &["0.1.1000.1"],
            "tag-pattern",
        ),
        ("cirkalang-v0.1", "0.1", &["0.1"], "tag-pattern"),
        (
            "cirkalang-v0.1.1-rc1",
            "0.1.1-rc1",
            &["0.1.1-rc1"],
            "tag-pattern",
        ),
        ("xcirkalang-v0.1.1", "0.1.1", &["0.1.1"], "tag-pattern"),
        ("cirkalang-v0.1.1\n", "0.1.1", &["0.1.1"], "tag-pattern"),
        ("cirkalang-v0.1.1", "0.1.2", &["0.1.1"], "cargo-version"),
        ("cirkalang-v0.1.1", "0.1.1-dev", &["0.1.1"], "cargo-version"),
        ("cirkalang-v0.1.1", "0.1.10", &["0.1.1"], "cargo-version"),
        ("cirkalang-v0.1.1", "0.1.1", &["0.1.0"], "changelog"),
        ("cirkalang-v0.1.1", "0.1.1", &[], "changelog"),
    ];
    for &(tag, cargo, changelog, check) in cases {
        let f = Fixture::new(cargo, changelog);
        let o = f.plan(tag);
        assert_eq!(o.code, 1, "{tag:?} with Cargo.toml {cargo}: {}", o.stdout);
        assert!(
            o.stderr.starts_with(&format!("release-plan: {check}: ")),
            "{tag:?} with Cargo.toml {cargo}: {}",
            o.stderr
        );
        assert_eq!(o.stderr.lines().count(), 1, "one line: {}", o.stderr);
        assert_eq!(o.stdout, "", "a refused plan prints nothing");
    }
}

#[test]
fn plan_refuses_a_changelog_heading_that_is_not_exact() {
    // A heading for a longer version, a different case and a deeper heading
    // are not the heading of 0.1.1.
    for log in [
        "## CirkaLang v0.1.10\n",
        "## Cirkalang v0.1.1\n",
        "### CirkaLang v0.1.1\n",
        "## CirkaLang v0.1.1 (draft)\n",
    ] {
        let f = Fixture::new("0.1.1", &[]);
        std::fs::write(f.dir.join("CHANGELOG.md"), log).unwrap();
        let o = f.plan("cirkalang-v0.1.1");
        assert_eq!(o.code, 1, "{log:?}");
        assert!(
            o.stderr.starts_with("release-plan: changelog: "),
            "{}",
            o.stderr
        );
    }
}

#[test]
fn plan_moves_latest_only_for_a_version_higher_than_every_tag_and_release() {
    // (Cargo.toml and tag version, tags, Releases, latest)
    let cases: &[(&str, &[&str], &[&str], &str)] = &[
        ("0.1.1", &[], &[], "true"),
        (
            "0.1.1",
            &["cirkalang-v0.1.0"],
            &["cirkalang-v0.1.0"],
            "true",
        ),
        (
            "0.1.1",
            &["cirkalang-v0.0.7"],
            &["cirkalang-v0.0.7", "cirkalang-v0.1.0"],
            "true",
        ),
        // Lower than a Release.
        ("0.1.1", &[], &["cirkalang-v0.2.0"], "false"),
        ("0.0.9", &[], &["cirkalang-v0.1.0"], "false"),
        // A tag without a Release counts too.
        (
            "0.1.1",
            &["cirkalang-v0.3.0"],
            &["cirkalang-v0.1.0"],
            "false",
        ),
        // The order is numeric, not the order of the text.
        (
            "0.1.10",
            &[],
            &["cirkalang-v0.1.9", "cirkalang-v0.1.2"],
            "true",
        ),
        ("0.1.9", &[], &["cirkalang-v0.1.10"], "false"),
        ("0.10.0", &["cirkalang-v0.9.9"], &[], "true"),
        ("0.9.9", &["cirkalang-v0.10.0"], &[], "false"),
        // The tag that started the run is in the list of tags: ignored.
        (
            "0.1.1",
            &["cirkalang-v0.1.0", "cirkalang-v0.1.1"],
            &["cirkalang-v0.1.0"],
            "true",
        ),
        ("0.1.1", &["cirkalang-v0.1.1"], &[], "true"),
    ];
    for &(v, tags, releases, latest) in cases {
        let f = Fixture::new(v, &[v]);
        f.lists(tags, releases);
        let o = f.plan(&format!("cirkalang-v{v}"));
        assert_eq!(o.code, 0, "{v} {tags:?} {releases:?}: {}", o.stderr);
        assert_eq!(
            o.vars()["latest"],
            latest,
            "{v} with tags {tags:?} and Releases {releases:?}"
        );
        assert_eq!(o.vars()["publish"], "true");
    }
}

#[test]
fn plan_refuses_a_version_that_has_a_release() {
    let f = Fixture::new("0.1.1", &["0.1.1"]);
    f.lists(
        &["cirkalang-v0.1.1"],
        &["cirkalang-v0.1.0", "cirkalang-v0.1.1"],
    );
    let o = f.plan("cirkalang-v0.1.1");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(
        o.stderr.starts_with("release-plan: already-released: "),
        "{}",
        o.stderr
    );
    assert!(o.stderr.contains("cirkalang-v0.1.1"), "{}", o.stderr);
    assert_eq!(o.stdout, "");
}

#[test]
fn plan_names_and_ignores_a_line_that_is_not_a_tag() {
    let f = Fixture::new("0.1.1", &["0.1.1"]);
    // `cirkalang-v1.0.0` and `cirkalang-v0.05.0` do not match the pattern, so
    // they count for nothing (they do not lower or block anything).
    f.lists(
        &["junk", "cirkalang-v1.0.0", "", "cirkalang-v0.1.0"],
        &["cirkalang-v0.05.0"],
    );
    let o = f.plan("cirkalang-v0.1.1");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.vars()["latest"], "true");
    for named in ["'junk'", "'cirkalang-v1.0.0'", "'cirkalang-v0.05.0'"] {
        assert!(
            o.stderr.contains(named),
            "{named} not named in {}",
            o.stderr
        );
    }
    assert!(!o.stderr.contains("cirkalang-v0.1.0"), "{}", o.stderr);
}

#[test]
fn plan_checks_that_the_commit_of_the_tag_is_in_main() {
    let f = Fixture::new("0.1.1", &["0.1.1"]);
    // An older commit of main and its tip.
    for sha in [&f.on_main, &f.main_tip] {
        let o = f.run("cirkalang-v0.1.1", sha, "main");
        assert_eq!(o.code, 0, "{sha}: {}", o.stderr);
    }
    // A commit of another branch.
    let o = f.run("cirkalang-v0.1.1", &f.off_main, "main");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(
        o.stderr.starts_with("release-plan: ancestor: "),
        "{}",
        o.stderr
    );
    assert!(o.stderr.contains(&f.off_main), "{}", o.stderr);
    assert!(o.stderr.contains("main"), "{}", o.stderr);
    // The object id of an annotated tag (the commit is resolved first): on
    // main it is accepted, off main it is refused and named.
    git(
        &f.dir,
        &[
            "-c",
            "tag.gpgsign=false",
            "tag",
            "-a",
            "-m",
            "on main",
            "t-main",
            &f.on_main,
        ],
    );
    git(
        &f.dir,
        &[
            "-c",
            "tag.gpgsign=false",
            "tag",
            "-a",
            "-m",
            "off main",
            "t-side",
            &f.off_main,
        ],
    );
    let t_main = git(&f.dir, &["rev-parse", "t-main"]);
    let t_side = git(&f.dir, &["rev-parse", "t-side"]);
    assert_ne!(t_main, f.on_main, "t-main must be a tag object");
    let o = f.run("cirkalang-v0.1.1", &t_main, "main");
    assert_eq!(o.code, 0, "{}", o.stderr);
    let o = f.run("cirkalang-v0.1.1", &t_side, "main");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(
        o.stderr.starts_with("release-plan: ancestor: "),
        "{}",
        o.stderr
    );
    assert!(o.stderr.contains(&f.off_main), "{}", o.stderr);
    // An object that is not a commit (a tree) is refused, naming the value.
    let tree = git(&f.dir, &["rev-parse", &format!("{}^{{tree}}", f.main_tip)]);
    let o = f.run("cirkalang-v0.1.1", &tree, "main");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(
        o.stderr.starts_with("release-plan: ancestor: "),
        "{}",
        o.stderr
    );
    assert!(o.stderr.contains(&tree), "{}", o.stderr);
    // A commit that does not exist, a main that does not exist, and ids that
    // are not 40 lower-case hex digits.
    let missing = "1".repeat(40);
    let upper = f.main_tip.to_uppercase();
    for (commit, main_ref) in [
        (missing.as_str(), "main"),
        (f.main_tip.as_str(), "no-such-branch"),
        ("main", "main"),
        (&f.main_tip[..12], "main"),
        (upper.as_str(), "main"),
        (f.main_tip.as_str(), "--all"),
        (f.main_tip.as_str(), ""),
    ] {
        let o = f.run("cirkalang-v0.1.1", commit, main_ref);
        assert_eq!(o.code, 1, "{commit} {main_ref}: {}", o.stdout);
        assert!(
            o.stderr.starts_with("release-plan: ancestor: "),
            "{commit} {main_ref}: {}",
            o.stderr
        );
        assert_eq!(o.stdout, "");
    }
}

#[test]
fn plan_of_a_dispatch_never_publishes_and_never_moves_latest() {
    let f = Fixture::new("0.1.1-dev", &[]);
    // No changelog, no lists and no tag: a dispatch needs only Cargo.toml,
    // and the `-dev` version is the one it names.
    let o = python(
        "scripts/release-plan.py",
        &f.dir,
        &["--dispatch", "--cargo", "Cargo.toml"],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    let v = o.vars();
    assert_eq!(v["version"], "0.1.1-dev");
    assert_eq!(v["tag"], "");
    assert_eq!(v["latest"], "false");
    assert_eq!(v["publish"], "false");
    // The same with the lists of a tag run: the answer does not change.
    f.lists(&[], &[]);
    let o = python(
        "scripts/release-plan.py",
        &f.dir,
        &[
            "--dispatch",
            "--cargo",
            "Cargo.toml",
            "--tags",
            "tags.txt",
            "--releases",
            "releases.txt",
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.vars()["publish"], "false");
    assert_eq!(o.vars()["latest"], "false");
}

#[test]
fn plan_takes_exactly_one_mode_and_all_the_arguments_of_it() {
    let f = Fixture::new("0.1.1", &["0.1.1"]);
    let both = python(
        "scripts/release-plan.py",
        &f.dir,
        &[
            "--dispatch",
            "--tag",
            "cirkalang-v0.1.1",
            "--cargo",
            "Cargo.toml",
        ],
    );
    let neither = python(
        "scripts/release-plan.py",
        &f.dir,
        &["--cargo", "Cargo.toml"],
    );
    // A tag run without the commit to check is a usage error, not a pass.
    let no_commit = python(
        "scripts/release-plan.py",
        &f.dir,
        &[
            "--tag",
            "cirkalang-v0.1.1",
            "--cargo",
            "Cargo.toml",
            "--changelog",
            "CHANGELOG.md",
            "--tags",
            "tags.txt",
            "--releases",
            "releases.txt",
        ],
    );
    for (name, o) in [
        ("both", both),
        ("neither", neither),
        ("no commit", no_commit),
    ] {
        assert_eq!(o.code, 2, "{name}: {}", o.stderr);
        assert_eq!(o.stdout, "", "{name}");
    }
}

#[test]
fn plan_appends_its_lines_to_the_github_output() {
    let f = Fixture::new("0.1.1", &["0.1.1"]);
    let out = f.dir.join("github_output");
    std::fs::write(&out, "earlier=1\n").unwrap();
    let path = out.to_str().unwrap();
    let mut args = vec![
        "--tag",
        "cirkalang-v0.1.1",
        "--cargo",
        "Cargo.toml",
        "--changelog",
        "CHANGELOG.md",
        "--tags",
        "tags.txt",
        "--releases",
        "releases.txt",
        "--commit",
        f.main_tip.as_str(),
        "--main-ref",
        "main",
        "--github-output",
        path,
    ];
    let o = python("scripts/release-plan.py", &f.dir, &args);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let want = format!("earlier=1\n{}", o.stdout);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), want);
    // A refused plan appends nothing.
    args[1] = "cirkalang-v1.0.0";
    let o = python("scripts/release-plan.py", &f.dir, &args);
    assert_eq!(o.code, 1);
    assert_eq!(std::fs::read_to_string(&out).unwrap(), want);
    // A dispatch appends its four lines too.
    let o = python(
        "scripts/release-plan.py",
        &f.dir,
        &[
            "--dispatch",
            "--cargo",
            "Cargo.toml",
            "--github-output",
            path,
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(std::fs::read_to_string(&out).unwrap().ends_with(&o.stdout));
}

// ---- scripts/release-notes.py ----

#[test]
fn release_notes_cut_the_section_of_one_version() {
    let dir = fresh("notes");
    let log = dir.join("CHANGELOG.md");
    std::fs::write(
        &log,
        "# Changelog\n\n## CirkaLang v0.1.1\n\nFixed a thing.\n\n### Details\n\nMore.\n\n## CirkaLang v0.1.0\n\nFirst.\n\n## CirkaLang v0.1.10\n\nTenth.\n",
    )
    .unwrap();
    let notes = dir.join("notes.md");
    let run = |version: &str| {
        python(
            "scripts/release-notes.py",
            &dir,
            &[
                "--changelog",
                log.to_str().unwrap(),
                "--version",
                version,
                "--out",
                notes.to_str().unwrap(),
            ],
        )
    };
    let o = run("0.1.1");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        std::fs::read_to_string(&notes).unwrap(),
        "Fixed a thing.\n\n### Details\n\nMore.\n"
    );
    let o = run("0.1.10");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "Tenth.\n");
    // No heading, and a heading with nothing under it.
    let o = run("0.2.0");
    assert_eq!(o.code, 1);
    std::fs::write(&log, "## CirkaLang v0.2.0\n\n\n## CirkaLang v0.1.0\n\nx\n").unwrap();
    let o = run("0.2.0");
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("empty"), "{}", o.stderr);
}

// ---- scripts/check-release-workflow.py ----

const RELEASE: &str = ".github/workflows/release.yml";
const CHECKER: &str = "scripts/check-release-workflow.py";

/// The checker's run on a text, with ci.yml's pins from the repository.
fn check_text(text: &str) -> Out {
    check_bytes(text.as_bytes())
}

/// The same, on bytes (they need not be UTF-8).
fn check_bytes(bytes: &[u8]) -> Out {
    let dir = fresh("workflow");
    let path = dir.join("release.yml");
    std::fs::write(&path, bytes).unwrap();
    let ci = root().join(".github/workflows/ci.yml");
    python(
        CHECKER,
        &dir,
        &[path.to_str().unwrap(), "--ci", ci.to_str().unwrap()],
    )
}

/// The real workflow with one replacement (which must apply, once).
fn mutate(old: &str, new: &str) -> String {
    let real = read(RELEASE);
    assert_eq!(
        real.matches(old).count(),
        1,
        "the mutation does not apply exactly once: {old:?}"
    );
    real.replacen(old, new, 1)
}

/// The mutated workflow fails with `FAIL <rule>`.
fn assert_fails(name: &str, text: &str, rule: &str) {
    let o = check_text(text);
    assert_eq!(
        o.code, 1,
        "{name}: expected a failure\n{}{}",
        o.stdout, o.stderr
    );
    assert!(
        o.stdout
            .lines()
            .any(|l| l.starts_with(&format!("FAIL {rule}"))),
        "{name}: no `FAIL {rule}` line in\n{}{}",
        o.stdout,
        o.stderr
    );
}

const CHECKOUT: &str = "actions/checkout@d23441a48e516b6c34aea4fa41551a30e30af803 # v6.1.0\n        with:\n          fetch-depth: 0";
const PUBLISH_IF: &str = "    if: github.event_name == 'push'";
const PUBLISH_IF_FULL: &str = "    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/cirkalang-v') && needs.plan.outputs.publish == 'true'";

#[test]
fn the_real_release_workflow_passes_the_checker() {
    let o = check_text(&read(RELEASE));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(o.stdout.starts_with("ok:"), "{}", o.stdout);
    assert!(!o.stdout.contains("FAIL"), "{}", o.stdout);
}

#[test]
fn the_checker_fails_a_workflow_with_a_wrong_permission() {
    let top = mutate(
        "permissions:\n  contents: read\n\nconcurrency",
        "permissions:\n  contents: write\n\nconcurrency",
    );
    assert_fails("top-level write", &top, "a-top-permissions");
    let scan = mutate(
        "  scan:\n    needs: [archives]\n",
        "  scan:\n    needs: [archives]\n    permissions:\n      contents: write\n",
    );
    assert_fails("write in scan", &scan, "b-job-permissions");
    let packages = mutate(
        "    permissions:\n      contents: write\n    env:",
        "    permissions:\n      contents: write\n      packages: write\n    env:",
    );
    assert_fails(
        "packages in publish-release",
        &packages,
        "b-job-permissions",
    );
    let all = mutate(
        "  scan:\n    needs: [archives]\n",
        "  scan:\n    needs: [archives]\n    permissions: write-all\n",
    );
    assert_fails("write-all", &all, "b-job-permissions");
    let other = mutate(
        "  scan:\n    needs: [archives]\n",
        "  scan:\n    needs: [archives]\n    permissions:\n      actions: write\n",
    );
    assert_fails("another write scope", &other, "b-job-permissions");
    let no_write = mutate(
        "    permissions:\n      contents: write\n    env:",
        "    permissions:\n      contents: read\n    env:",
    );
    assert_fails("no job writes", &no_write, "b-job-permissions");
}

#[test]
fn the_checker_fails_an_action_that_is_not_pinned_like_ci() {
    assert_fails(
        "unpinned",
        &mutate(
            CHECKOUT,
            "actions/checkout@v6\n        with:\n          fetch-depth: 0",
        ),
        "c-uses",
    );
    assert_fails(
        "another SHA",
        &mutate(
            CHECKOUT,
            "actions/checkout@0123456789abcdef0123456789abcdef01234567 # v6.1.0\n        with:\n          fetch-depth: 0",
        ),
        "c-uses",
    );
    assert_fails(
        "an upper-case SHA",
        &mutate(
            CHECKOUT,
            "actions/checkout@D23441A48E516B6C34AEAC4FA41551A30E30AF80 # v6.1.0\n        with:\n          fetch-depth: 0",
        ),
        "c-uses",
    );
    assert_fails(
        "another action",
        &mutate(
            CHECKOUT,
            "docker/login-action@d23441a48e516b6c34aea4fa41551a30e30af803 # v3\n        with:\n          fetch-depth: 0",
        ),
        "c-uses",
    );
    assert_fails(
        "a cache",
        &mutate(
            CHECKOUT,
            "actions/cache@27d5ce7f107fe9357f9df03efb73ab90386fccae # v5.0.5\n        with:\n          fetch-depth: 0",
        ),
        "c-uses",
    );
}

#[test]
fn the_checker_fails_a_publishing_job_without_its_gate() {
    assert_fails(
        "needs without scan",
        &mutate("needs: [plan, scan, test]", "needs: [plan, test]"),
        "d-publish-gate",
    );
    assert_fails(
        "needs without test",
        &mutate("needs: [plan, scan, test]", "needs: [plan, scan]"),
        "d-publish-gate",
    );
    assert_fails(
        "no environment",
        &mutate("    environment: release\n", ""),
        "d-publish-gate",
    );
    assert_fails(
        "another environment",
        &mutate("    environment: release\n", "    environment: staging\n"),
        "d-publish-gate",
    );
    assert_fails(
        "an if without the tag",
        &mutate(" && startsWith(github.ref, 'refs/tags/cirkalang-v')", ""),
        "d-publish-gate",
    );
    assert_fails(
        "an if without the push",
        &mutate("github.event_name == 'push' && ", ""),
        "d-publish-gate",
    );
    assert_fails(
        "an if without the plan's publish output",
        &mutate(" && needs.plan.outputs.publish == 'true'", ""),
        "d-publish-gate",
    );
    assert_fails(
        "no if",
        &mutate(
            "    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/cirkalang-v') && needs.plan.outputs.publish == 'true'\n",
            "",
        ),
        "d-publish-gate",
    );
    assert_fails(
        "a dispatch path",
        &mutate(
            "needs.plan.outputs.publish == 'true'\n    runs-on",
            "needs.plan.outputs.publish == 'true' || inputs.dry_run == false\n    runs-on",
        ),
        "d-publish-gate",
    );
    assert_fails(
        "a mention of inputs",
        &mutate(
            "needs.plan.outputs.publish == 'true'\n    runs-on",
            "needs.plan.outputs.publish == 'true' && inputs.dry_run == 'false'\n    runs-on",
        ),
        "d-publish-gate",
    );
    assert_fails(
        "the tag under a negation",
        &mutate(
            " && startsWith(github.ref, 'refs/tags/cirkalang-v')",
            " && !startsWith(github.ref, 'refs/tags/cirkalang-v')",
        ),
        "d-publish-gate",
    );
    assert_fails(
        "the gate in a wrapped expression under ||",
        &mutate(
            PUBLISH_IF_FULL,
            &format!(
                "    if: ${{{{ {} || github.event_name == 'workflow_dispatch' }}}}",
                PUBLISH_IF_FULL.trim_start_matches("    if: ")
            ),
        ),
        "d-publish-gate",
    );
}

#[test]
fn the_checker_fails_other_triggers_concurrency_and_secrets() {
    assert_fails(
        "cancel-in-progress",
        &mutate("cancel-in-progress: false", "cancel-in-progress: true"),
        "f-concurrency",
    );
    assert_fails(
        "a branches trigger",
        &mutate(
            "    tags: [\"cirkalang-v*\"]\n  workflow_dispatch:",
            "    tags: [\"cirkalang-v*\"]\n    branches:\n      - main\n  workflow_dispatch:",
        ),
        "e-triggers",
    );
    assert_fails(
        "a pull_request trigger",
        &mutate(
            "  workflow_dispatch:\n    inputs:",
            "  pull_request:\n    branches:\n      - main\n  workflow_dispatch:\n    inputs:",
        ),
        "e-triggers",
    );
    assert_fails(
        "another tag pattern",
        &mutate("tags: [\"cirkalang-v*\"]", "tags: [\"*\"]"),
        "e-triggers",
    );
    assert_fails(
        "a secret",
        &mutate(
            "          GH_REPO: ${{ github.repository }}\n        run: |\n          set -euo pipefail\n          git fetch",
            "          GH_REPO: ${{ github.repository }}\n          X: ${{ secrets.X }}\n        run: |\n          set -euo pipefail\n          git fetch",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "a secret by index",
        &mutate(
            "          GH_REPO: ${{ github.repository }}\n        run: |\n          set -euo pipefail\n          git fetch",
            "          GH_REPO: ${{ github.repository }}\n          X: ${{ secrets['X'] }}\n        run: |\n          set -euo pipefail\n          git fetch",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "all the secrets",
        &mutate(
            "          GH_REPO: ${{ github.repository }}\n        run: |\n          set -euo pipefail\n          git fetch",
            "          GH_REPO: ${{ github.repository }}\n          X: ${{ toJSON(secrets) }}\n        run: |\n          set -euo pipefail\n          git fetch",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "the token by index in a stub",
        &mutate(
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n",
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n    env:\n      T: ${{ github['token'] }}\n",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "the token with spaces in a stub",
        &mutate(
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n",
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n    env:\n      T: ${{ github . token }}\n",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "the token by index in the products of the workflow",
        &mutate(
            "concurrency:\n  group:",
            "env:\n  T: ${{ github['token'] }}\n\nconcurrency:\n  group:",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "the token in a stub",
        &mutate(
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n",
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n    env:\n      T: ${{ github.token }}\n",
        ),
        "g-secrets-token",
    );
}

#[test]
fn the_checker_fails_a_gate_that_a_failed_job_could_pass() {
    // Rule h: a status function in the `if` would let the job run after a
    // failed or cancelled `scan` or `test`.
    for (name, prefix) in [
        ("always()", "always() && "),
        ("failure()", "failure() || "),
        ("always ( )", "always ( ) && "),
    ] {
        assert_fails(
            name,
            &mutate(
                PUBLISH_IF,
                &format!("    if: {prefix}github.event_name == 'push'"),
            ),
            "h-if-functions",
        );
    }
    // A leading `!` is a YAML tag unless the expression is wrapped.
    assert_fails(
        "!cancelled()",
        &mutate(
            PUBLISH_IF_FULL,
            &format!(
                "    if: ${{{{ !cancelled() && {} }}}}",
                PUBLISH_IF_FULL.trim_start_matches("    if: ")
            ),
        ),
        "h-if-functions",
    );
    assert_fails(
        "a wrapped always()",
        &mutate(
            PUBLISH_IF_FULL,
            &format!(
                "    if: ${{{{ always() && {} }}}}",
                PUBLISH_IF_FULL.trim_start_matches("    if: ")
            ),
        ),
        "h-if-functions",
    );
    assert_fails(
        "a step that always runs",
        &mutate(
            "      - name: Publish the Release\n",
            "      - name: Publish the Release\n        if: always()\n",
        ),
        "h-if-functions",
    );
    assert_fails(
        "a job before the gate",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [scan]\n    if: always()\n",
        ),
        "h-if-functions",
    );
    // continue-on-error (rule i) would turn a failed job green.
    assert_fails(
        "continue-on-error on a step of scan",
        &mutate(
            "      - name: Not built yet\n        run: |\n          echo \"::error::scan:",
            "      - name: Not built yet\n        continue-on-error: true\n        run: |\n          echo \"::error::scan:",
        ),
        "i-continue-on-error",
    );
    assert_fails(
        "continue-on-error on test",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [scan]\n    continue-on-error: true\n",
        ),
        "i-continue-on-error",
    );
    // An expression inside a script (rule j) is an injection.
    assert_fails(
        "an expression in a run",
        &mutate(
            "          set -euo pipefail\n          if [ \"$GITHUB_EVENT_NAME\" = push ]",
            "          set -euo pipefail\n          echo \"${{ github.ref }}\"\n          if [ \"$GITHUB_EVENT_NAME\" = push ]",
        ),
        "j-run-expressions",
    );
}

#[test]
fn the_checker_fails_an_expression_in_shell_or_working_directory() {
    // Rule j covers `run`, `shell` and `working-directory`, on a step, in the
    // `defaults.run` of a job and in the one of the workflow.
    assert_fails(
        "an expression in the shell of the workflow",
        &mutate(
            "defaults:\n  run:\n    shell: bash\n",
            "defaults:\n  run:\n    shell: bash ${{ github.ref_name }} {0}\n",
        ),
        "j-run-expressions",
    );
    assert_fails(
        "an expression in the working-directory of a step",
        &mutate(
            "      - name: Not built yet\n        run: |\n          echo \"::error::scan:",
            "      - name: Not built yet\n        working-directory: ${{ github.ref_name }}\n        run: |\n          echo \"::error::scan:",
        ),
        "j-run-expressions",
    );
    assert_fails(
        "an expression in the defaults.run of a job",
        &mutate(
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n",
            "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n    defaults:\n      run:\n        working-directory: ${{ github.ref_name }}\n",
        ),
        "j-run-expressions",
    );
    assert_fails(
        "an expression in the shell of a step",
        &mutate(
            "      - name: Publish the Release\n",
            "      - name: Publish the Release\n        shell: bash ${{ github.ref_name }}\n",
        ),
        "j-run-expressions",
    );
}

#[test]
fn the_checker_fails_an_if_that_is_a_string_template() {
    // On GitHub an `if` with `${{ }}` and other text around it is a string,
    // and a non-empty string is true.
    assert_fails(
        "the gate with a template inside it",
        &mutate(
            PUBLISH_IF_FULL,
            "    if: github.event_name == 'push' && startsWith(github.ref, 'refs/tags/cirkalang-v') && ${{ needs.plan.outputs.publish == 'true' }}",
        ),
        "k-if-template",
    );
    assert_fails(
        "a step with a template and text",
        &mutate(
            "      - name: Publish the Release\n",
            "      - name: Publish the Release\n        if: ${{ success() }} || true\n",
        ),
        "k-if-template",
    );
    assert_fails(
        "two templates",
        &mutate(
            "      - name: Publish the Release\n",
            "      - name: Publish the Release\n        if: ${{ success() }} && ${{ true }}\n",
        ),
        "k-if-template",
    );
    assert_fails(
        "text before the template",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [scan]\n    if: true && ${{ true }}\n",
        ),
        "k-if-template",
    );
    // The gate as exactly one `${{ }}` is fine.
    let wrapped = format!(
        "    if: ${{{{ {} }}}}",
        PUBLISH_IF_FULL.trim_start_matches("    if: ")
    );
    let o = check_text(&mutate(PUBLISH_IF_FULL, &wrapped));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

const PRODUCTS: &str = "  products:\n    needs: [plan]\n    runs-on: ubuntu-24.04\n";

/// `products` with an `env` entry `TAG: <expr>` (a name rule r allows).
fn products_env(expr: &str) -> String {
    mutate(
        PRODUCTS,
        &format!("{PRODUCTS}    env:\n      TAG: {expr}\n"),
    )
}

#[test]
fn the_checker_fails_the_github_context_in_any_form_but_github_name() {
    // Outside `plan` and the write jobs the context may only be
    // `github.<name>`, with <name> not `token`.
    for (name, expr) in [
        ("toJSON(github)", "${{ toJSON(github) }}"),
        ("TOJSON(GITHUB)", "${{ TOJSON(GITHUB) }}"),
        (
            "an index made by format()",
            "${{ github[format('{0}', 'token')] }}",
        ),
        ("github.*", "${{ join(github.*, ',') }}"),
        ("a bare github", "${{ github }}"),
        ("github.Token", "${{ GITHUB . Token }}"),
        // A `}}` inside a string literal does not end the expression: GitHub
        // ends it at the first `}}` outside one.
        (
            "a `}}` inside a string literal",
            "${{ format('}}', toJSON(github)) }}",
        ),
        (
            "a `}}` inside a literal with an escaped quote",
            "${{ format('it''s }}', toJSON(github)) }}",
        ),
    ] {
        assert_fails(name, &products_env(expr), "g-secrets-token");
    }
    assert_fails(
        "toJSON(github) in the if of a step",
        &mutate(
            "    steps:\n      - name: Not built yet\n        run: |\n          echo \"::error::products",
            "    steps:\n      - name: Not built yet\n        if: toJSON(github) != ''\n        run: |\n          echo \"::error::products",
        ),
        "g-secrets-token",
    );
    assert_fails(
        "an index in the if of a job",
        &mutate(
            PRODUCTS,
            "  products:\n    needs: [plan]\n    if: github['event_name'] == 'push'\n    runs-on: ubuntu-24.04\n",
        ),
        "g-secrets-token",
    );
    // A name that is not the token passes, in any case and with spaces.
    for expr in [
        "${{ github.repository }}",
        "${{ GITHUB . Event_Name }}",
        "${{ format('}}', github.repository) }}",
    ] {
        let o = check_text(&products_env(expr));
        assert_eq!(o.code, 0, "{expr}\n{}{}", o.stdout, o.stderr);
    }
}

#[test]
fn the_checker_fails_a_structural_key_that_is_not_lower_case() {
    // The rule does not depend on how GitHub treats the case of keys.
    assert_fails(
        "Continue-On-Error on test",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [scan]\n    Continue-On-Error: true\n",
        ),
        "m-key-case",
    );
    assert_fails(
        "Permissions on scan",
        &mutate(
            "  scan:\n    needs: [archives]\n",
            "  scan:\n    needs: [archives]\n    Permissions: write-all\n",
        ),
        "m-key-case",
    );
    assert_fails(
        "a capitalised job id",
        &mutate(
            "  products:\n    needs: [plan]\n",
            "  Products:\n    needs: [plan]\n",
        ),
        "m-key-case",
    );
    assert_fails(
        "a capitalised key of a step",
        &mutate(
            "      - name: Not built yet\n        run: |\n          echo \"::error::products",
            "      - name: Not built yet\n        Run: |\n          echo \"::error::products",
        ),
        "m-key-case",
    );
    assert_fails(
        "a capitalised top-level key",
        &mutate("concurrency:\n  group:", "Concurrency:\n  group:"),
        "m-key-case",
    );
    // The keys of `env` are exempt from `m` (the workflow chooses them, in
    // the list of rule r): a name that is not lower case is `r`'s alone.
    assert_only_line(
        "a mixed-case env name",
        &mutate(
            PRODUCTS,
            &format!("{PRODUCTS}    env:\n      Gh_Token: x\n"),
        ),
        &format!(
            "FAIL r-env-names: job products: the env name 'Gh_Token' is not one of {ENV_LIST}"
        ),
    );
}

#[test]
fn the_checker_fails_a_broken_chain_of_scan_and_test() {
    // R8 relies on archives -> scan -> test -> publish-release.
    assert_fails(
        "a scan without needs",
        &mutate(
            "  scan:\n    needs: [archives]\n    runs-on: ubuntu-24.04\n",
            "  scan:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: echo trivial\n  real-scan:\n    needs: [archives]\n    runs-on: ubuntu-24.04\n",
        ),
        "l-job-chain",
    );
    assert_fails(
        "a test that does not need scan",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [archives]\n",
        ),
        "l-job-chain",
    );
    assert_fails(
        "an if on test",
        &mutate(
            "  test:\n    needs: [scan]\n",
            "  test:\n    needs: [scan]\n    if: github.event_name == 'push'\n",
        ),
        "l-job-chain",
    );
    assert_fails(
        "an if on scan",
        &mutate(
            "  scan:\n    needs: [archives]\n",
            "  scan:\n    needs: [archives]\n    if: github.event_name == 'push'\n",
        ),
        "l-job-chain",
    );
    assert_fails(
        "an if: false on products",
        &mutate(
            "  products:\n    needs: [plan]\n",
            "  products:\n    needs: [plan]\n    if: false\n",
        ),
        "l-job-chain",
    );
    assert_fails(
        "an if: false on plan",
        &mutate(PLAN_HEAD, &format!("{PLAN_HEAD}    if: false\n")),
        "l-job-chain",
    );
    assert_fails(
        "no scan job",
        &mutate(
            "  scan:\n    needs: [archives]\n",
            "  scan-renamed:\n    needs: [archives]\n",
        ),
        "l-job-chain",
    );
}

#[test]
fn the_checker_rejects_yaml_it_does_not_read() {
    // Each construct outside the strict subset fails; none is skipped.
    let cases: &[(&str, String)] = &[
        (
            "an anchor",
            mutate(
                "permissions:\n  contents: read\n\nconcurrency",
                "permissions:\n  contents: &a read\n\nconcurrency",
            ),
        ),
        (
            "an alias",
            mutate(
                "  GH_REPO: ${{ github.repository }}\n      TAG:",
                "  GH_REPO: *a\n      TAG:",
            ),
        ),
        (
            "a tag",
            mutate("timeout-minutes: 30", "timeout-minutes: !!int 30"),
        ),
        (
            "a flow mapping",
            mutate(
                "    permissions:\n      contents: write\n    env:",
                "    permissions: {contents: write}\n    env:",
            ),
        ),
        (
            "a flow list of another key",
            mutate(
                "runs-on: ubuntu-24.04\n    timeout-minutes: 30",
                "runs-on: [ubuntu-24.04]\n    timeout-minutes: 30",
            ),
        ),
        (
            "a folded block",
            mutate(
                "        run: |\n          echo \"::error::test:",
                "        run: >\n          echo \"::error::test:",
            ),
        ),
        (
            "a duplicate key",
            mutate(
                "  cancel-in-progress: false\n",
                "  cancel-in-progress: false\n  cancel-in-progress: true\n",
            ),
        ),
        (
            "a tab",
            mutate("    timeout-minutes: 30", "\ttimeout-minutes: 30"),
        ),
        (
            "a multi-line plain scalar",
            mutate(
                "    environment: release\n",
                "    environment: release\n      or more\n",
            ),
        ),
        (
            "a nested sequence",
            mutate(
                "    tags: [\"cirkalang-v*\"]",
                "    tags:\n      - - \"cirkalang-v*\"",
            ),
        ),
        (
            "a quoted key",
            mutate(
                "    environment: release\n",
                "    \"environment\": release\n",
            ),
        ),
    ];
    for (name, text) in cases {
        assert_fails(name, text, "parse");
    }
    // A tab carries its line number, like the other refused characters.
    let tab = mutate("    timeout-minutes: 30", "\ttimeout-minutes: 30");
    let tab_line = tab
        .find('\t')
        .map(|at| tab[..at].matches('\n').count() + 1)
        .unwrap();
    assert_only_line(
        "a tab line",
        &tab,
        &format!("FAIL parse: line {tab_line}: a tab character (only spaces are allowed)"),
    );
    let o = check_text("");
    assert_eq!(o.code, 1, "{}", o.stdout);
    assert!(o.stdout.contains("FAIL parse"), "{}", o.stdout);
}

/// The jobs of release.yml with the text of each (the lines between its
/// `  <name>:` and the next job).
fn jobs(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut in_jobs = false;
    for line in text.lines() {
        if line == "jobs:" {
            in_jobs = true;
            continue;
        }
        if !in_jobs {
            continue;
        }
        let head = line
            .strip_prefix("  ")
            .filter(|r| r.ends_with(':') && !r.starts_with([' ', '#']));
        match head {
            Some(name) => out.push((name.trim_end_matches(':').to_string(), String::new())),
            None => {
                if let Some(last) = out.last_mut() {
                    last.1.push_str(line);
                    last.1.push('\n');
                }
            }
        }
    }
    out
}

#[test]
fn the_unbuilt_jobs_of_the_release_workflow_fail_closed() {
    // R8 removes this test when `products`, `archives`, `scan` and `test`
    // are real jobs.
    let text = read(RELEASE);
    let all = jobs(&text);
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "plan",
            "products",
            "archives",
            "scan",
            "test",
            "publish-release"
        ]
    );
    for stub in ["products", "archives", "scan", "test"] {
        let body = &all.iter().find(|(n, _)| n == stub).unwrap().1;
        assert_eq!(
            body.matches("      - ").count(),
            1,
            "{stub}: one step only\n{body}"
        );
        assert!(body.contains("::error::"), "{stub}\n{body}");
        assert!(body.contains("not built yet"), "{stub}\n{body}");
        assert!(
            body.lines().any(|l| l.trim() == "exit 1"),
            "{stub} does not `exit 1`\n{body}"
        );
        assert!(!body.contains("exit 0"), "{stub}\n{body}");
    }
    // FEAT-0348's jobs are not here.
    assert!(!names.contains(&"image-build"));
    assert!(!names.contains(&"publish-image"));
}

#[test]
fn publish_release_drafts_checks_and_only_then_publishes() {
    let text = read(RELEASE);
    let all = jobs(&text);
    let body = &all.iter().find(|(n, _)| n == "publish-release").unwrap().1;
    let at = |needle: &str| {
        body.find(needle)
            .unwrap_or_else(|| panic!("publish-release lacks {needle}"))
    };
    // The order: refuse an existing Release, download, create a draft,
    // download it again and check, then publish.
    let order = [
        "Refuse an existing Release",
        "actions/download-artifact@",
        "gh release create \"$TAG\" --verify-tag --draft",
        "gh release download \"$TAG\"",
        "sha256sum -c SHA256SUMS",
        "gh release edit \"$TAG\" --draft=false --latest=\"$LATEST\"",
    ];
    let pos: Vec<usize> = order.iter().map(|n| at(n)).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "{pos:?}");
    // The job never deletes or overwrites a Release.
    for bad in ["release delete", "--clobber", "git push", "release upload"] {
        assert!(!text.contains(bad), "{bad}");
    }
}

// ---- the rules n to q of the checker (FEAT-0347, unit R1b) ----

/// The mutated workflow fails with exit 1 and no `FAIL` line but the `rule`
/// one (at least one of them).
fn assert_fails_only(name: &str, text: &str, rule: &str) {
    let o = check_text(text);
    assert_eq!(
        o.code, 1,
        "{name}: expected a failure\n{}{}",
        o.stdout, o.stderr
    );
    let fails: Vec<&str> = o.stdout.lines().filter(|l| l.starts_with("FAIL")).collect();
    assert!(!fails.is_empty(), "{name}: no FAIL line\n{}", o.stdout);
    for l in &fails {
        assert!(
            l.starts_with(&format!("FAIL {rule}:")),
            "{name}: expected only `FAIL {rule}`, got\n{}",
            o.stdout
        );
    }
}

const PLAN_HEAD: &str = "  plan:\n    runs-on: ubuntu-24.04\n";
const SCAN_HEAD: &str = "  scan:\n    needs: [archives]\n    runs-on: ubuntu-24.04\n";
const TEST_HEAD: &str = "  test:\n    needs: [scan]\n    runs-on: ubuntu-24.04\n";
const SCAN_STEP: &str =
    "      - name: Not built yet\n        run: |\n          echo \"::error::scan:";
const TEST_STEP: &str =
    "      - name: Not built yet\n        run: |\n          echo \"::error::test:";
const TOP_DEFAULTS: &str = "defaults:\n  run:\n    shell: bash\n";

#[test]
fn the_checker_fails_a_container_or_services_in_a_job() {
    assert_fails_only(
        "container: ubuntu:24.04 on scan",
        &mutate(
            SCAN_HEAD,
            &format!("{SCAN_HEAD}    container: ubuntu:24.04\n"),
        ),
        "n-container-services",
    );
    assert_fails_only(
        "services on test",
        &mutate(
            TEST_HEAD,
            &format!("{TEST_HEAD}    services:\n      db:\n        image: postgres:16\n"),
        ),
        "n-container-services",
    );
    assert_fails_only(
        "a container mapping on plan",
        &mutate(
            PLAN_HEAD,
            &format!(
                "{PLAN_HEAD}    container:\n      image: ubuntu:24.04\n      options: --user root\n"
            ),
        ),
        "n-container-services",
    );
    assert_fails_only(
        "an empty container on scan",
        &mutate(SCAN_HEAD, &format!("{SCAN_HEAD}    container:\n")),
        "n-container-services",
    );
}

#[test]
fn the_checker_fails_a_runner_outside_its_list() {
    let plan = |runs_on: &str| mutate(PLAN_HEAD, &format!("  plan:\n{runs_on}"));
    assert_fails_only(
        "self-hosted",
        &plan("    runs-on: self-hosted\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "ubuntu-latest",
        &plan("    runs-on: ubuntu-latest\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "a block list",
        &plan("    runs-on:\n      - self-hosted\n      - linux\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "a mapping with group",
        &plan("    runs-on:\n      group: my-runners\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "a mapping with labels",
        &plan("    runs-on:\n      labels: ubuntu-24.04\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "an expression",
        &plan("    runs-on: ${{ matrix.os }}\n"),
        "o-runs-on",
    );
    assert_fails_only(
        "an expression around the right name",
        &plan("    runs-on: ${{ 'ubuntu-24.04' }}\n"),
        "o-runs-on",
    );
    assert_fails_only("an empty runs-on", &plan("    runs-on:\n"), "o-runs-on");
    assert_fails_only(
        "a job with no runs-on",
        &mutate(PLAN_HEAD, "  plan:\n"),
        "o-runs-on",
    );
    // A flow list is outside the YAML subset: the parser refuses it before
    // the rules run.
    assert_fails(
        "a flow list",
        &plan("    runs-on: [self-hosted, linux]\n"),
        "parse",
    );
}

#[test]
fn the_checker_fails_a_shell_that_is_not_exactly_bash() {
    let step = |shell: &str| {
        mutate(
            SCAN_STEP,
            &format!(
                "      - name: Not built yet\n        shell: {shell}\n        run: |\n          echo \"::error::scan:"
            ),
        )
    };
    assert_fails_only("bash -c true {0}", &step("bash -c true {0}"), "p-shell");
    assert_fails_only("bash {0}", &step("bash {0}"), "p-shell");
    assert_fails_only("Bash", &step("Bash"), "p-shell");
    assert_fails_only("sh in a step", &step("sh"), "p-shell");
    assert_fails_only("pwsh in a step", &step("pwsh"), "p-shell");
    assert_fails_only("python in a step", &step("python"), "p-shell");
    assert_fails_only(
        "defaults.run.shell: sh in a job",
        &mutate(
            SCAN_HEAD,
            &format!("{SCAN_HEAD}    defaults:\n      run:\n        shell: sh\n"),
        ),
        "p-shell",
    );
    assert_fails_only(
        "defaults.run.shell: bash -c true {0} in a job",
        &mutate(
            TEST_HEAD,
            &format!("{TEST_HEAD}    defaults:\n      run:\n        shell: bash -c true {{0}}\n"),
        ),
        "p-shell",
    );
    assert_fails_only(
        "defaults.run.shell: pwsh in the workflow",
        &mutate(TOP_DEFAULTS, "defaults:\n  run:\n    shell: pwsh\n"),
        "p-shell",
    );
    assert_fails_only(
        "defaults.run.shell: Bash in the workflow",
        &mutate(TOP_DEFAULTS, "defaults:\n  run:\n    shell: Bash\n"),
        "p-shell",
    );
    assert_fails_only(
        "an empty shell in a step",
        &mutate(
            SCAN_STEP,
            "      - name: Not built yet\n        shell:\n        run: |\n          echo \"::error::scan:",
        ),
        "p-shell",
    );
    // `shell: bash` itself is fine in a step (the workflow's is the real
    // file's, and the test of a job's `defaults.run.shell: bash` is in the
    // fix round below).
    let ok = mutate(
        SCAN_STEP,
        "      - name: Not built yet\n        shell: bash\n        run: |\n          echo \"::error::scan:",
    );
    let o = check_text(&ok);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn the_checker_fails_an_if_on_a_step_of_scan_or_test() {
    // Rule q (q-step-if) refuses a step `if` in every job; the tests here
    // are the two jobs the first version of the rule covered.
    let scan = |cond: &str| {
        mutate(
            SCAN_STEP,
            &format!(
                "      - name: Not built yet\n        if: {cond}\n        run: |\n          echo \"::error::scan:"
            ),
        )
    };
    let test = |cond: &str| {
        mutate(
            TEST_STEP,
            &format!(
                "      - name: Not built yet\n        if: {cond}\n        run: |\n          echo \"::error::test:"
            ),
        )
    };
    assert_fails_only("if: false on scan", &scan("false"), "q-step-if");
    assert_fails_only(
        "if: ${{ false }} on test",
        &test("${{ false }}"),
        "q-step-if",
    );
    assert_fails_only(
        "if: github.event_name == 'push' on test",
        &test("github.event_name == 'push'"),
        "q-step-if",
    );
    // `h` does not look at the steps of scan; whatever it says, the `q`
    // line must be there.
    assert_fails("if: always() on scan", &scan("always()"), "q-step-if");
}

// ---- the fix round 1 of R1b: characters and the rules p to t ----

/// The mutated workflow gives exit 1 and exactly this one `FAIL` line.
fn assert_only_line(name: &str, text: &str, line: &str) {
    let o = check_text(text);
    assert_eq!(
        o.code, 1,
        "{name}: expected a failure\n{}{}",
        o.stdout, o.stderr
    );
    assert_eq!(o.stdout.trim_end(), line, "{name}");
}

/// The text is refused with `FAIL parse` at the line of the first `ch`.
fn assert_char_refused(name: &str, text: &str, ch: char, what: &str) {
    let at = text.find(ch).unwrap();
    let line = text[..at].matches('\n').count() + 1;
    assert_only_line(
        name,
        text,
        &format!(
            "FAIL parse: line {line}: the character U+{:04X} ({what}) is a line break, a space or an invisible character (only the space is allowed)",
            ch as u32
        ),
    );
}

const ENV_LIST: &str = "GH_TOKEN, GH_REPO, TAG, VERSION, LATEST";
const UPLOAD_PIN: &str =
    "actions/upload-artifact@b7c566a772e6b6bfb58ed0dc250532a479d7789f # v6.0.0";

#[test]
fn the_checker_fails_a_character_yaml_reads_as_a_break_a_space_or_nothing() {
    // U+2028, U+2029 and U+0085 are ordinary characters to this parser and a
    // line break to YAML and GitHub: in a comment, a plain scalar and a `|`
    // block.
    for (ch, what) in [
        ('\u{2028}', "LINE SEPARATOR"),
        ('\u{2029}', "PARAGRAPH SEPARATOR"),
        ('\u{85}', "unnamed"),
    ] {
        assert_char_refused(
            "in a comment",
            &mutate(
                "name: release\n",
                &format!("# a{ch}permissions: write-all\nname: release\n"),
            ),
            ch,
            what,
        );
        assert_char_refused(
            "in a plain scalar",
            &mutate(
                "      - name: List the tags and the Releases\n",
                &format!("      - name: List the tags{ch}and the Releases\n"),
            ),
            ch,
            what,
        );
        assert_char_refused(
            "in a block",
            &mutate(
                "            *) echo \"::error::latest is neither",
                &format!("            *) echo \"::error::{ch}latest is neither"),
            ),
            ch,
            what,
        );
    }
    assert_char_refused(
        "a trailing NBSP after the runner",
        &mutate(PLAN_HEAD, "  plan:\n    runs-on: ubuntu-24.04\u{a0}\n"),
        '\u{a0}',
        "NO-BREAK SPACE",
    );
    assert_char_refused(
        "a BOM at the start",
        &format!("\u{feff}{}", read(RELEASE)),
        '\u{feff}',
        "ZERO WIDTH NO-BREAK SPACE",
    );
    assert_char_refused(
        "a bidi override in a comment",
        &mutate("name: release\n", "# a\u{202e}b\nname: release\n"),
        '\u{202e}',
        "RIGHT-TO-LEFT OVERRIDE",
    );
    assert_char_refused(
        "a zero-width space in a key",
        &mutate("  group: release-", "  gro\u{200b}up: release-"),
        '\u{200b}',
        "ZERO WIDTH SPACE",
    );
    assert_only_line(
        "a CRLF file",
        &read(RELEASE).replace('\n', "\r\n"),
        "FAIL parse: line 1: a carriage return",
    );
    // Bytes that are not UTF-8.
    let mut bytes = b"# \xff\n".to_vec();
    bytes.extend_from_slice(read(RELEASE).as_bytes());
    let o = check_bytes(&bytes);
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert_eq!(
        o.stdout.trim_end(),
        "FAIL parse: not UTF-8 (byte 2: invalid start byte)"
    );
    // The real file has `§` in its comments and still passes.
    assert!(read(RELEASE).contains('§'));
    let o = check_text(&read(RELEASE));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn the_checker_fails_an_env_name_outside_its_list() {
    // bash reads BASH_ENV and SHELLOPTS before the script: an `env` entry at
    // any level would make every `shell: bash` step exit 0 without running.
    let top = |entry: &str| {
        mutate(
            "permissions:\n  contents: read\n\nconcurrency",
            &format!("permissions:\n  contents: read\n\nenv:\n  {entry}\n\nconcurrency"),
        )
    };
    let job = |entry: &str| mutate(PLAN_HEAD, &format!("{PLAN_HEAD}    env:\n      {entry}\n"));
    let step = |entry: &str| {
        mutate(
            SCAN_STEP,
            &format!(
                "      - name: Not built yet\n        env:\n          {entry}\n        run: |\n          echo \"::error::scan:"
            ),
        )
    };
    let line = |where_: &str, name: &str| {
        format!("FAIL r-env-names: {where_}: the env name '{name}' is not one of {ENV_LIST}")
    };
    assert_only_line(
        "BASH_ENV in the workflow",
        &top("BASH_ENV: /tmp/e"),
        &line("the workflow", "BASH_ENV"),
    );
    assert_only_line(
        "BASH_ENV in a job",
        &job("BASH_ENV: /tmp/e"),
        &line("job plan", "BASH_ENV"),
    );
    assert_only_line(
        "BASH_ENV in a step",
        &step("BASH_ENV: /tmp/e"),
        &line("job scan, step 0", "BASH_ENV"),
    );
    assert_only_line(
        "SHELLOPTS in the workflow",
        &top("SHELLOPTS: noexec"),
        &line("the workflow", "SHELLOPTS"),
    );
    assert_only_line(
        "SHELLOPTS in a job",
        &job("SHELLOPTS: noexec"),
        &line("job plan", "SHELLOPTS"),
    );
    assert_only_line(
        "SHELLOPTS in a step",
        &step("SHELLOPTS: noexec"),
        &line("job scan, step 0", "SHELLOPTS"),
    );
    assert_only_line(
        "PATH in a step",
        &step("PATH: /tmp/evil"),
        &line("job scan, step 0", "PATH"),
    );
    assert_only_line(
        "bash_env in a job (the comparison is exact)",
        &job("bash_env: /tmp/e"),
        &line("job plan", "bash_env"),
    );
    assert_only_line(
        "an env that is not a mapping",
        &job("x").replace("    env:\n      x\n", "    env: ${{ fromJSON('{}') }}\n"),
        "FAIL r-env-names: job plan: `env` is \"${{ fromJSON('{}') }}\", not a mapping",
    );
    // The names of the list pass at each level.
    let o = check_text(&job("TAG: x"));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let o = check_text(&step("GH_TOKEN: x"));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn the_checker_fails_a_run_that_mentions_the_env_or_path_file() {
    let run = |extra: &str| {
        mutate(
            "          echo \"::error::products: not built yet (FEAT-0347 unit R4)\"\n",
            &format!(
                "          echo \"::error::products: not built yet (FEAT-0347 unit R4)\"\n          {extra}\n"
            ),
        )
    };
    let line = |word: &str| {
        format!(
            "FAIL s-env-files: jobs/products/steps/0: the run text mentions {word}: a write there changes the environment or PATH of later steps"
        )
    };
    assert_only_line(
        "a write to $GITHUB_ENV",
        &run("echo \"BASH_ENV=/tmp/e\" >> \"$GITHUB_ENV\""),
        &line("GITHUB_ENV"),
    );
    assert_only_line(
        "$GITHUB_PATH",
        &run("echo /tmp/evil >> \"$GITHUB_PATH\""),
        &line("GITHUB_PATH"),
    );
    assert_only_line(
        "$github_env in lower case",
        &run("echo x >> \"$github_env\""),
        &line("github_env"),
    );
    // The real `plan` writes `$GITHUB_OUTPUT`, which is another file.
    assert!(read(RELEASE).contains("GITHUB_OUTPUT"));
}

#[test]
fn the_checker_requires_the_shell_of_the_workflow() {
    // Without `defaults.run.shell: bash` GitHub runs `bash -e {0}`, with no
    // pipefail.
    let line = "FAIL p-shell: the workflow has no `defaults.run.shell: bash` (GitHub would run `bash -e {0}`, with no pipefail)";
    assert_only_line("no defaults at all", &mutate(TOP_DEFAULTS, ""), line);
    assert_only_line(
        "defaults without run",
        &mutate(
            TOP_DEFAULTS,
            "defaults:\n  run:\n    working-directory: .\n",
        ),
        line,
    );
    // A job's `defaults.run.shell: bash` is fine (the jobs stay "absent or
    // exactly bash").
    let o = check_text(&mutate(
        SCAN_HEAD,
        &format!("{SCAN_HEAD}    defaults:\n      run:\n        shell: bash\n"),
    ));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

#[test]
fn the_checker_fails_an_if_on_a_step_of_any_job() {
    let step = "      - name: Download the draft and check the sums\n";
    let with_if = |cond: &str| mutate(step, &format!("{step}        if: {cond}\n"));
    let line = "FAIL q-step-if: job publish-release, step 4 has an `if`: a skipped step would not stop the job";
    // A skipped check of the sums is not caught by `h` or `k`.
    assert_only_line("if: false in publish-release", &with_if("false"), line);
    assert_only_line(
        "if: ${{ false }} in publish-release",
        &with_if("${{ false }}"),
        line,
    );
    assert_fails(
        "if: always() in publish-release",
        &with_if("always()"),
        "q-step-if",
    );
    assert_only_line(
        "an if on a step of plan",
        &mutate(
            "      - id: plan\n        run: |",
            "      - id: plan\n        if: github.event_name == 'push'\n        run: |",
        ),
        "FAIL q-step-if: job plan, step 2 has an `if`: a skipped step would not stop the job",
    );
    // The `if` of the publishing job itself is not a step's.
    assert!(read(RELEASE).contains(PUBLISH_IF_FULL));
}

#[test]
fn the_checker_fails_a_with_key_outside_the_list_of_its_action() {
    let line = |where_: &str, key: &str, action: &str, keys: &str| {
        format!(
            "FAIL t-with-keys: {where_}: the `with` key '{key}' is not one of {keys} for {action}"
        )
    };
    let checkout = "fetch-depth, persist-credentials";
    for key in ["repository: evil/x", "ref: refs/heads/evil", "token: x"] {
        assert_only_line(
            key,
            &mutate(CHECKOUT, &format!("{CHECKOUT}\n          {key}")),
            &line(
                "job plan, step 0",
                key.split(':').next().unwrap(),
                "actions/checkout",
                checkout,
            ),
        );
    }
    let artifact = "          name: archives\n          path: archives\n";
    for key in ["run-id: 123", "github-token: x"] {
        assert_only_line(
            key,
            &mutate(artifact, &format!("{artifact}          {key}\n")),
            &line(
                "job publish-release, step 2",
                key.split(':').next().unwrap(),
                "actions/download-artifact",
                "name, path",
            ),
        );
    }
    let upload = |extra: &str| {
        mutate(
            "    steps:\n      - name: Not built yet\n        run: |\n          echo \"::error::scan:",
            &format!(
                "    steps:\n      - uses: {UPLOAD_PIN}\n        with:\n          name: x\n          path: y\n{extra}      - name: Not built yet\n        run: |\n          echo \"::error::scan:"
            ),
        )
    };
    assert_only_line(
        "retention-days on upload-artifact",
        &upload("          retention-days: 1\n"),
        &line(
            "job scan, step 0",
            "retention-days",
            "actions/upload-artifact",
            "name, path, if-no-files-found",
        ),
    );
    // The keys of the lists pass.
    let o = check_text(&upload("          if-no-files-found: error\n"));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
}

// ---- scripts/dist-scan.py (FEAT-0347, unit R2, 23-distribution.md §10.5) ----
//
// The scan reads a tree and five lists. The tests make dummy trees in a
// temporary directory, with dummy "Apple" and "Microsoft" bytes, and run the
// script on them. The forms the scan looks for are built from pieces here too:
// a tracked file never holds one whole (our pre-push scan reads the lines we
// add).

const SDK_DIR: &str = "lib/cirka/sysroot/macos/MacOSX11.3.sdk";

fn home_path() -> String {
    ["", "home", "runner", "work"].join("/")
}

fn mac_path() -> String {
    ["", "Users", "someone", "src"].join("/")
}

fn win_path() -> String {
    ["C:", "Users", "someone"].join("\\")
}

fn ipv4() -> String {
    ["10", "0", "0", "7"].join(".")
}

fn ssh_form() -> String {
    ["deploy", "build-host.example.invalid"].join("@")
}

fn ssh_form_without_a_dot() -> String {
    ["ssh -p 22 ", &["deploy", "build-host"].join("@")].concat()
}

fn scp_form() -> String {
    [&["deploy", "build-host"].join("@"), ":/srv/x"].concat()
}

fn ms_copyright() -> String {
    ["Copyright (C) ", "Micro", "soft Corporation"].concat()
}

/// The five forms of check 5, by name.
fn secrets() -> Vec<(&'static str, String)> {
    vec![
        ("a GitHub token", format!("{}_{}", "ghp", "a".repeat(36))),
        (
            "a fine-grained GitHub token",
            format!("{}_{}", "github_pat", "B1".repeat(20)),
        ),
        (
            "a cloud access key id",
            format!("{}{}", "AKIA", "B".repeat(16)),
        ),
        (
            "a Slack token",
            ["xox", "b-", "1234567890-abcdefghij"].concat(),
        ),
        (
            "a private key header",
            ["-----", "BEGIN ", "RSA ", "PRIVATE KEY", "-----"].concat(),
        ),
    ]
}

/// Everything that a run on the dummy trees must never print.
fn never_printed() -> Vec<String> {
    let mut v = vec![
        home_path(),
        "runner".to_string(),
        mac_path(),
        win_path(),
        ipv4(),
        ssh_form(),
        ms_copyright(),
    ];
    v.extend(secrets().into_iter().map(|(_, s)| s));
    v
}

fn sha256(data: &[u8]) -> String {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap()[..64].to_string()
}

/// `tests/dist/make_inputs.py <cmd> OUT <rest>`.
fn make_input(cmd: &str, out: &Path, rest: &[&str]) {
    let mut args = vec![cmd, out.to_str().unwrap()];
    args.extend_from_slice(rest);
    let r = python("tests/dist/make_inputs.py", &root(), &args);
    assert_eq!(r.code, 0, "make_inputs.py {cmd}: {}", r.stderr);
}

/// `body` (lines, each ending in a newline) in each of the five sections of
/// the lists of R7 (`--manifest`, `--external`, `--licences`): the scan uses
/// the section of its kind only (FEAT-0347 R7b1).
fn in_sections(body: &str) -> String {
    let mut text = String::new();
    for kind in ["linux", "windows", "macos", "light", "full"] {
        text.push_str(&format!("[{kind}]\n{body}"));
    }
    text
}

/// The pinned z3 version that the tests give the scan (`--z3-version`): the
/// `version` of [z3-4.8.16] in dist/pins.toml.
const Z3_VERSION: &str = "4.8.16";

fn manifest_text(patterns: &[&str]) -> String {
    let mut text = String::from("# the manifest of the dummy trees\n");
    for kind in ["linux", "windows", "macos", "light", "full"] {
        text.push_str(&format!("\n[{kind}]\n"));
        for p in patterns {
            text.push_str(p);
            text.push('\n');
        }
    }
    text
}

/// The kinds of the archives, whose check 6 wants texts besides `--licences`.
const SCAN_KINDS: [&str; 3] = ["linux", "windows", "macos"];

/// The texts (paths below the tree) that check 6 of the scan requires of an
/// archive of `kind`, besides the licence list (R7a; 23 sections 5.6, 8.2, 8.4),
/// and the one that needs z3 (`share/licenses/z3/LICENSE.txt`) not among them.
/// Written out here, not read from the script.
fn required_texts(kind: &str) -> Vec<String> {
    let llvm: &[&str] = match kind {
        "linux" => &["llvm", "clang", "lld", "compiler-rt", "libunwind"],
        "windows" => &[
            "llvm",
            "clang",
            "lld",
            "compiler-rt",
            "libunwind",
            "libcxx",
            "libcxxabi",
        ],
        _ => &["llvm", "clang", "lld"],
    };
    let mut v: Vec<String> = [
        "README.txt",
        "share/licenses/cirka/LICENSE-MIT",
        "share/licenses/cirka/LICENSE-APACHE",
        "share/licenses/rust/COPYRIGHT-library.html",
        "share/licenses/rust/licenses/MIT.txt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.extend(
        llvm.iter()
            .map(|p| format!("share/licenses/llvm-project/{p}/LICENSE.TXT")),
    );
    if kind != "macos" {
        for t in [
            "CHANGE-NOTICE-libmingwex.a.txt",
            "COPYING.MinGW-w64-runtime.txt",
            "DISCLAIMER",
            "DISCLAIMER.PD",
            "head-of-stdio-mingw_pformat.c.txt",
            "head-of-stdio-strtok_r.c.txt",
        ] {
            v.push(format!("share/licenses/mingw-w64/{t}"));
        }
    }
    if kind == "macos" {
        // bin/cirka is linked by zig and holds its compiler_rt (23 section 8.4).
        for t in ["LICENSE", "musl-COPYRIGHT"] {
            v.push(format!("share/licenses/zig/{t}"));
        }
    }
    if kind != "windows" {
        for t in [
            "SOURCE-OFFER.txt",
            "README.LICENSE.txt",
            "LICENSE",
            "LICENSES.md",
            "libiconv/COPYING.LIB",
            "libiconv/head-of-iconv.h.txt",
            "libiconv/head-of-libcharset.h.txt",
            "libiconv/head-of-localcharset.h.txt",
            "ncurses/head-of-curses.h.in.txt",
        ] {
            v.push(format!("share/licenses/open-sdk/{t}"));
        }
    }
    v
}

/// A dummy tree, its lists and the kind, for one run of the scan. `new` is a
/// correct tree of the kind `linux` (and it holds the texts of the other two
/// archive kinds as well).
struct Case {
    tree: Tmp,
    lists: Tmp,
    kind: &'static str,
    manifest: String,
    external: String,
    open_sdk: String,
    symlinks: String,
    licences: String,
    apple: Option<String>,
    /// `--z3-version` (required for the archive kinds), or none.
    z3_version: Option<String>,
}

impl Case {
    fn new() -> Case {
        let c = Case {
            tree: fresh("scan-tree"),
            lists: fresh("scan-lists"),
            kind: "linux",
            manifest: manifest_text(&["README.txt", "bin/*", "lib/**", "libexec/**", "share/**"]),
            external: in_sections(""),
            open_sdk: String::new(),
            symlinks: String::new(),
            licences: in_sections("cirka/LICENSE\n"),
            apple: None,
            z3_version: Some(Z3_VERSION.to_string()),
        };
        c.put("README.txt", b"a dummy tree\n");
        c.put("lib/cirkalang/core/Prelude.cirka", b"module Prelude\n");
        c.put(
            "share/licenses/cirka/LICENSE",
            b"the licence text of the dummy\n",
        );
        // Check 6 of the archive kinds also wants the texts of 23 section 8.4
        // (R7a): the tree holds those of all three kinds, so that a test may
        // change its kind; `light` takes the cross ones out again.
        for kind in SCAN_KINDS {
            for rel in required_texts(kind) {
                if rel != "README.txt" {
                    c.put(&rel, format!("the text {rel}\n").as_bytes());
                }
            }
        }
        c
    }

    /// The kind light: no cross part, so no mingw-w64 or Open SDK texts.
    fn light(&mut self) {
        self.kind = "light";
        for d in ["share/licenses/mingw-w64", "share/licenses/open-sdk"] {
            std::fs::remove_dir_all(self.path(d)).unwrap();
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.tree.join(rel)
    }

    fn put(&self, rel: &str, data: &[u8]) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
    }

    fn made(&self, rel: &str, cmd: &str, rest: &[&str]) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        make_input(cmd, &p, rest);
    }

    /// A minimal ELF64 that needs the given versions (`readelf -V` reads it).
    fn elf(&self, rel: &str, versions: &[&str]) {
        self.made(rel, "elf", versions);
    }

    /// A minimal PE32+ that imports the given DLLs.
    fn pe(&self, rel: &str, dlls: &[&str]) {
        self.made(rel, "pe", dlls);
    }

    /// An `ar` archive (a `.lib` or a `.a`) with the given members.
    fn ar(&self, rel: &str, members: &[(&str, &[u8])]) {
        let dir = self.lists.join("members");
        std::fs::create_dir_all(&dir).unwrap();
        let specs: Vec<String> = members
            .iter()
            .enumerate()
            .map(|(i, (name, data))| {
                let file = dir.join(format!("m{i}"));
                std::fs::write(&file, data).unwrap();
                format!("{name}={}", file.display())
            })
            .collect();
        let refs: Vec<&str> = specs.iter().map(String::as_str).collect();
        self.made(rel, "ar", &refs);
    }

    fn symlink(&self, rel: &str, target: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, p).unwrap();
    }

    fn run(&self) -> Out {
        self.run_with(&[], &[])
    }

    /// `replace` gives other values to options (`--tree`, `--external`, ...);
    /// `extra` is appended.
    fn run_with(&self, replace: &[(&str, &str)], extra: &[&str]) -> Out {
        let write = |name: &str, text: &str| -> String {
            let p = self.lists.join(name);
            std::fs::write(&p, text).unwrap();
            p.to_str().unwrap().to_string()
        };
        let mut args: Vec<String> = vec![
            "--tree".into(),
            self.tree.to_str().unwrap().into(),
            "--kind".into(),
            self.kind.into(),
            "--manifest".into(),
            write("manifest", &self.manifest),
            "--external".into(),
            write("external", &self.external),
            "--open-sdk".into(),
            write("open-sdk", &self.open_sdk),
            "--open-sdk-symlinks".into(),
            write("open-sdk-symlinks", &self.symlinks),
            "--licences".into(),
            write("licences", &self.licences),
        ];
        if let Some(a) = &self.apple {
            args.push("--apple-sdk".into());
            args.push(write("apple-sdk", a));
        }
        if let Some(v) = &self.z3_version {
            args.push("--z3-version".into());
            args.push(v.clone());
        }
        for (opt, value) in replace {
            let at = args.iter().position(|a| a.as_str() == *opt).unwrap();
            args[at + 1] = value.to_string();
        }
        args.extend(extra.iter().map(|s| s.to_string()));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        python("scripts/dist-scan.py", &root(), &refs)
    }
}

fn fail_lines(out: &Out) -> Vec<&str> {
    out.stdout
        .lines()
        .filter(|l| l.starts_with("FAIL "))
        .collect()
}

fn assert_scan_passes(out: &Out) {
    assert_eq!(
        out.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    assert!(fail_lines(out).is_empty(), "{}", out.stdout);
    assert!(
        out.stdout.trim_end().ends_with(" 0 failures"),
        "{}",
        out.stdout
    );
}

/// The scan failed, with a line `FAIL <check> <path>: ...`, and printed none
/// of what the dummy trees hold.
fn assert_scan_fails(out: &Out, check: &str, path: &str) {
    assert_eq!(
        out.code, 1,
        "stdout:\n{}\nstderr:\n{}",
        out.stdout, out.stderr
    );
    let prefix = format!("FAIL {check} {path}: ");
    assert!(
        out.stdout.lines().any(|l| l.starts_with(&prefix)),
        "no `{prefix}` in:\n{}",
        out.stdout
    );
    assert_never_printed(out);
}

fn assert_never_printed(out: &Out) {
    for s in never_printed() {
        assert!(!out.stdout.contains(&s), "the scan printed a match");
        assert!(!out.stderr.contains(&s), "the scan printed a match");
    }
}

#[test]
fn readelf_is_in_the_image() {
    // Check 6b reads the ELF files with readelf (binutils). The CI image has
    // it; a missing readelf is a failure here and in the scan, never a skip.
    let r = Command::new("readelf").arg("--version").output();
    assert!(
        r.is_ok_and(|o| o.status.success()),
        "readelf (binutils) is not installed"
    );
}

#[test]
fn scan_passes_a_correct_tree() {
    let mut c = Case::new();
    // A program within the floor, a PE with system imports, an import
    // library of mingw-w64's form (`.o` members: a name like msvcrt must not
    // fail by name alone), a `.lib` with ordinary objects, and a pinned file.
    c.elf(
        "bin/cirka",
        &[
            "GLIBC_2.34",
            "GLIBC_2.2.5",
            "GLIBCXX_3.4.30",
            "GLIBCXX_3.4.2",
        ],
    );
    c.pe(
        "bin/cirka.exe",
        &["KERNEL32.dll", "api-ms-win-crt-stdio-l1-1-0.dll"],
    );
    c.ar(
        "lib/cirka/sysroot/x86_64-w64-mingw32/lib/libmsvcrt.a",
        &[
            ("libmsvcrt_a_s00000.o", b"object"),
            ("d000001.o", b"object"),
        ],
    );
    c.ar(
        "lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib",
        &[
            ("cirka_rt.obj", b"object"),
            ("a long name\\of\\member.obj", b"object"),
        ],
    );
    let pinned = b"pinned bytes\n";
    c.put("libexec/llvm/bin/tool", pinned);
    c.external = in_sections(&format!("{}  libexec/llvm/bin/tool\n", sha256(pinned)));
    c.apple = Some(format!("{}  ./some/apple/file.h\n", sha256(b"apple")));
    let out = c.run();
    assert_scan_passes(&out);
    for check in [
        "1", "2", "3", "4a", "4b", "4c", "4d", "5", "6", "6b", "links",
    ] {
        assert!(
            out.stdout.lines().any(|l| l == format!("ok {check}")),
            "no `ok {check}`:\n{}",
            out.stdout
        );
    }
    assert!(out.stdout.contains("skip 6a"), "{}", out.stdout);
}

/// The failures of check 6 (`FAIL 6 ...`), and nothing else: the check has
/// its own lines.
fn six_lines(out: &Out) -> Vec<&str> {
    fail_lines(out)
        .into_iter()
        .filter(|l| l.starts_with("FAIL 6 "))
        .collect()
}

#[test]
fn scan_passes_the_complete_tree_of_each_archive_kind() {
    for kind in SCAN_KINDS {
        let mut c = Case::new();
        c.kind = kind;
        // z3 with its licence, as the linux and macos archives hold them (the
        // windows one may have a z3.exe too).
        let z3 = if kind == "windows" {
            "libexec/z3.exe"
        } else {
            "libexec/z3"
        };
        c.put(z3, b"a dummy z3\n");
        c.put("share/licenses/z3/LICENSE.txt", b"the licence of z3\n");
        // The Windows z3 is built from source: the note on its replacements
        // (R6c) is beside the licence.
        if kind == "windows" {
            c.put("share/licenses/z3/PATCHES.txt", b"the patch note of z3\n");
        }
        let out = c.run();
        assert_scan_passes(&out);
        assert!(
            out.stdout.lines().any(|l| l == "ok 6"),
            "{kind}: no `ok 6`:\n{}",
            out.stdout
        );
    }
}

#[test]
fn scan_names_each_text_that_an_archive_kind_lacks() {
    for kind in SCAN_KINDS {
        let mut c = Case::new();
        c.kind = kind;
        for rel in required_texts(kind) {
            let path = c.path(&rel);
            let keep = std::fs::read(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            let out = c.run();
            assert_eq!(out.code, 1, "{kind}: {rel}: {}{}", out.stdout, out.stderr);
            let want = if rel == "share/licenses/rust/licenses/MIT.txt" {
                // The only file of the directory: the directory is named.
                "FAIL 6 share/licenses/rust/licenses: holds no licence text (".to_string()
            } else {
                format!("FAIL 6 {rel}: missing (")
            };
            let lines = six_lines(&out);
            assert_eq!(lines.len(), 1, "{kind}: {rel}: {}", out.stdout);
            assert!(lines[0].starts_with(&want), "{kind}: {rel}: {}", lines[0]);
            assert_eq!(fail_lines(&out).len(), 1, "{kind}: {rel}: {}", out.stdout);
            assert!(
                out.stdout.trim_end().ends_with(" 1 failures"),
                "{kind}: {rel}: {}",
                out.stdout
            );
            assert_never_printed(&out);
            std::fs::write(&path, keep).unwrap();
        }
        assert_scan_passes(&c.run());
    }
}

#[test]
fn scan_refuses_the_named_texts_of_r7a_each_with_its_own_path() {
    // The cases of the brief, one tree each, with the exact failing lines.
    let cases: [(&str, &str, &str); 4] = [
        (
            "linux",
            "share/licenses/open-sdk/SOURCE-OFFER.txt",
            "the source offer",
        ),
        (
            "macos",
            "share/licenses/open-sdk/libiconv/COPYING.LIB",
            "the libiconv text",
        ),
        (
            "linux",
            "share/licenses/rust/COPYRIGHT-library.html",
            "the Rust copyright file",
        ),
        (
            "windows",
            "share/licenses/llvm-project/libcxx/LICENSE.TXT",
            "the libc++ text",
        ),
    ];
    for (kind, rel, what) in cases {
        let mut c = Case::new();
        c.kind = kind;
        std::fs::remove_file(c.path(rel)).unwrap();
        let out = c.run();
        assert_scan_fails(&out, "6", rel);
        assert_eq!(six_lines(&out).len(), 1, "{what}: {}", out.stdout);
    }
    // z3 is there (libexec/z3 or z3.exe), its licence is not.
    for (kind, z3) in [
        ("linux", "libexec/z3"),
        ("macos", "libexec/z3"),
        ("windows", "libexec/z3.exe"),
    ] {
        let mut c = Case::new();
        c.kind = kind;
        assert_scan_passes(&c.run());
        c.put(z3, b"a dummy z3\n");
        if kind == "windows" {
            c.put("share/licenses/z3/PATCHES.txt", b"the patch note of z3\n");
        }
        let out = c.run();
        assert_scan_fails(&out, "6", "share/licenses/z3/LICENSE.txt");
        assert_eq!(six_lines(&out).len(), 1, "{kind}: {}", out.stdout);
        assert!(
            six_lines(&out)[0].contains("libexec/ holds z3"),
            "{}",
            out.stdout
        );
    }
    // Every file of libexec/llvm is not z3 (the name must start with z3).
    let c = Case::new();
    c.put("libexec/llvm/bin/z3-like-name-below", b"x");
    assert_scan_passes(&c.run());
}

/// Check 6 and z3's texts (FEAT-0347 R6c): a Windows archive with
/// libexec/z3.exe needs share/licenses/z3/PATCHES.txt (the note on the
/// replacements in z3's source) as well as LICENSE.txt, with the refusals of
/// the other texts; a Windows archive without z3 passes; the texts of z3 in an
/// archive that ships no z3 fail; so does PATCHES.txt beside a z3 that is not
/// z3.exe.
#[test]
fn scan_requires_the_patch_note_with_z3_exe_and_refuses_z3_texts_without_z3() {
    let note = "share/licenses/z3/PATCHES.txt";
    let licence = "share/licenses/z3/LICENSE.txt";
    let mut c = Case::new();
    c.kind = "windows";
    // Without z3, nothing of z3 is asked for.
    assert_scan_passes(&c.run());
    // z3.exe, its licence and the note.
    c.put("libexec/z3.exe", b"a dummy z3\n");
    c.put(licence, b"the licence of z3\n");
    c.put(note, b"the patch note of z3\n");
    let out = c.run();
    assert_scan_passes(&out);
    assert!(out.stdout.lines().any(|l| l == "ok 6"), "{}", out.stdout);
    // Without the note: one failure of check 6, naming it and why.
    std::fs::remove_file(c.path(note)).unwrap();
    let out = c.run();
    assert_scan_fails(&out, "6", note);
    let lines = six_lines(&out);
    assert_eq!(lines.len(), 1, "{}", out.stdout);
    assert!(
        lines[0].contains("missing (libexec/z3.exe is built from z3's source with replacements"),
        "{}",
        lines[0]
    );
    assert_eq!(fail_lines(&out).len(), 1, "{}", out.stdout);
    // Empty, a link, a directory: as the other texts.
    std::fs::write(c.path(note), b"").unwrap();
    let out = c.run();
    assert_scan_fails(&out, "6", note);
    assert!(six_lines(&out)[0].ends_with(": empty"), "{}", out.stdout);
    std::fs::remove_file(c.path(note)).unwrap();
    c.symlink(note, "LICENSE.txt");
    let out = c.run();
    assert_scan_fails(&out, "6", note);
    assert!(
        six_lines(&out)
            .iter()
            .any(|l| l.starts_with(&format!("FAIL 6 {note}: "))
                && l.ends_with(": not a regular file")),
        "{}",
        out.stdout
    );
    std::fs::remove_file(c.path(note)).unwrap();
    std::fs::create_dir(c.path(note)).unwrap();
    std::fs::write(c.path(&format!("{note}/inside")), b"x").unwrap();
    let out = c.run();
    assert_scan_fails(&out, "6", note);
    assert_eq!(six_lines(&out).len(), 1, "{}", out.stdout);
    assert!(
        six_lines(&out)[0].ends_with(": not a regular file"),
        "{}",
        out.stdout
    );
    std::fs::remove_dir_all(c.path(note)).unwrap();
    // The texts of z3 without z3: in each archive kind, the licence alone,
    // the note alone, and both, each one failure that names the directory.
    for kind in SCAN_KINDS {
        for texts in [&[licence][..], &[note], &[licence, note]] {
            let mut c = Case::new();
            c.kind = kind;
            for t in texts {
                c.put(t, b"a text of z3\n");
            }
            let out = c.run();
            assert_scan_fails(&out, "6", "share/licenses/z3");
            let lines = six_lines(&out);
            assert_eq!(lines.len(), 1, "{kind} {texts:?}: {}", out.stdout);
            assert!(
                lines[0].contains(&format!(
                    "holds {} text(s) of z3, but libexec/ has no z3: texts of something the archive does not ship",
                    texts.len()
                )),
                "{kind} {texts:?}: {}",
                lines[0]
            );
            assert_eq!(
                fail_lines(&out).len(),
                1,
                "{kind} {texts:?}: {}",
                out.stdout
            );
        }
    }
    // The note beside the z3 of a zip (libexec/z3, not z3.exe): it fails.
    for kind in ["linux", "macos", "windows"] {
        let mut c = Case::new();
        c.kind = kind;
        c.put("libexec/z3", b"a dummy z3\n");
        c.put(licence, b"the licence of z3\n");
        assert_scan_passes(&c.run());
        c.put(note, b"the patch note of z3\n");
        let out = c.run();
        assert_scan_fails(&out, "6", note);
        let lines = six_lines(&out);
        assert_eq!(lines.len(), 1, "{kind}: {}", out.stdout);
        assert!(
            lines[0].contains("is there, but libexec/ has no z3.exe"),
            "{kind}: {}",
            lines[0]
        );
    }
}

#[test]
fn scan_refuses_a_text_that_is_empty_a_link_or_a_directory() {
    let rel = "share/licenses/cirka/LICENSE-MIT";
    let c = Case::new();
    std::fs::write(c.path(rel), b"").unwrap();
    let out = c.run();
    assert_scan_fails(&out, "6", rel);
    assert!(six_lines(&out)[0].ends_with(": empty"), "{}", out.stdout);
    // A link to a good file is not a regular file.
    std::fs::remove_file(c.path(rel)).unwrap();
    c.symlink(rel, "LICENSE-APACHE");
    let out = c.run();
    assert_scan_fails(&out, "6", rel);
    assert!(
        six_lines(&out)[0].ends_with(": not a regular file"),
        "{}",
        out.stdout
    );
    // A directory where the file goes.
    std::fs::remove_file(c.path(rel)).unwrap();
    std::fs::create_dir(c.path(rel)).unwrap();
    std::fs::write(c.path(&format!("{rel}/inside")), b"x").unwrap();
    assert_scan_fails(&c.run(), "6", rel);
    // A file where a directory of the path goes: missing, not a crash.
    let c = Case::new();
    std::fs::remove_dir_all(c.path("share/licenses/open-sdk/libiconv")).unwrap();
    c.put("share/licenses/open-sdk/libiconv", b"a file\n");
    let out = c.run();
    assert_scan_fails(&out, "6", "share/licenses/open-sdk/libiconv/COPYING.LIB");
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    // A licence file of the Rust directory that is empty does not count.
    let c = Case::new();
    std::fs::write(c.path("share/licenses/rust/licenses/MIT.txt"), b"").unwrap();
    assert_scan_fails(&c.run(), "6", "share/licenses/rust/licenses");
    // A file in a subdirectory of it does not count either.
    std::fs::remove_file(c.path("share/licenses/rust/licenses/MIT.txt")).unwrap();
    c.put("share/licenses/rust/licenses/sub/MIT.txt", b"x\n");
    assert_scan_fails(&c.run(), "6", "share/licenses/rust/licenses");
}

/// A name of zig's compiler_rt as the symbols of the macOS cirka have it.
const ZIG_RT_NAME: &[u8] = b"code compiler_rt.floor_ceil.floor code\n";
const ZIG_TEXTS: [&str; 2] = [
    "share/licenses/zig/LICENSE",
    "share/licenses/zig/musl-COPYRIGHT",
];

#[test]
fn scan_asks_for_zigs_texts_of_the_macos_kind_and_of_any_tree_with_a_compiler_rt_name() {
    // The macos kind needs both, a name of compiler_rt there or not.
    let mut c = Case::new();
    c.kind = "macos";
    assert_scan_passes(&c.run());
    for rel in ZIG_TEXTS {
        let path = c.path(rel);
        let keep = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let out = c.run();
        assert_scan_fails(&out, "6", rel);
        assert_eq!(six_lines(&out).len(), 1, "{rel}: {}", out.stdout);
        std::fs::write(&path, b"").unwrap();
        let out = c.run();
        assert_scan_fails(&out, "6", rel);
        assert!(six_lines(&out)[0].ends_with(": empty"), "{}", out.stdout);
        std::fs::remove_file(&path).unwrap();
        c.symlink(
            rel,
            if rel.ends_with("LICENSE") {
                "musl-COPYRIGHT"
            } else {
                "LICENSE"
            },
        );
        let out = c.run();
        assert_scan_fails(&out, "6", rel);
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, keep).unwrap();
    }
    assert_scan_passes(&c.run());

    // A linux tree (whose tree here has the texts of all kinds) without the
    // texts: it needs none until a file of bin/ or libexec/ has the name.
    let c = Case::new();
    std::fs::remove_dir_all(c.path("share/licenses/zig")).unwrap();
    assert_scan_passes(&c.run());
    c.put("bin/cirka", b"code compiler_rt.cos.cos code\n");
    let out = c.run();
    for rel in ZIG_TEXTS {
        assert_scan_fails(&out, "6", rel);
    }
    assert_eq!(six_lines(&out).len(), 2, "{}", out.stdout);
    assert!(
        six_lines(&out)[0].contains("zig's compiler_rt"),
        "{}",
        out.stdout
    );
    assert_eq!(fail_lines(&out).len(), 2, "{}", out.stdout);
    // What it matched is never printed, nor the path of the file.
    assert!(!out.stdout.contains("compiler_rt."), "{}", out.stdout);
    assert!(!out.stdout.contains("bin/cirka"), "{}", out.stdout);
    // The texts are there again: it passes. The same for the windows kind, and
    // for a file of libexec/ instead of bin/.
    for kind in ["linux", "windows"] {
        for holder in ["bin/cirka", "libexec/llvm/bin/tool"] {
            let mut c = Case::new();
            c.kind = kind;
            c.put(holder, ZIG_RT_NAME);
            assert_scan_passes(&c.run());
            std::fs::remove_dir_all(c.path("share/licenses/zig")).unwrap();
            let out = c.run();
            assert_eq!(six_lines(&out).len(), 2, "{kind} {holder}: {}", out.stdout);
            for rel in ZIG_TEXTS {
                assert_scan_fails(&out, "6", rel);
            }
        }
    }
    // Names that are not zig's compiler_rt, a file outside bin/ and libexec/,
    // and the light kind: no text is asked for.
    let cases: [(&str, &str, &[u8]); 9] = [
        (
            "a driver string",
            "bin/cirka",
            b"libclang compiler_rt.a x\n",
        ),
        ("no function", "bin/cirka", b"compiler_rt.cos\n"),
        ("a digit first", "bin/cirka", b"compiler_rt.cos.1\n"),
        (
            "an upper-case module",
            "bin/cirka",
            b"compiler_rt.Cos.cos\n",
        ),
        ("another case", "bin/cirka", b"Compiler_rt.cos.cos\n"),
        ("an empty module", "bin/cirka", b"compiler_rt..cos\n"),
        ("below lib/", "lib/cirkalang/core/x.bin", ZIG_RT_NAME),
        ("below share/", "share/examples/x.bin", ZIG_RT_NAME),
        ("below a bin/ of a library", "lib/bin/x", ZIG_RT_NAME),
    ];
    for (what, holder, data) in cases {
        let c = Case::new();
        std::fs::remove_dir_all(c.path("share/licenses/zig")).unwrap();
        c.put(holder, data);
        let out = c.run();
        assert!(six_lines(&out).is_empty(), "{what}: {}", out.stdout);
    }
    let mut c = Case::new();
    c.light();
    std::fs::remove_dir_all(c.path("share/licenses/zig")).unwrap();
    c.put("bin/cirka", ZIG_RT_NAME);
    assert!(six_lines(&c.run()).is_empty());
}

#[test]
fn scan_requires_the_open_sdks_licence_tree_again_under_share_licenses_byte_for_byte() {
    let c = macos_case_with_the_sdk();
    let out = c.run();
    assert_scan_passes(&out);
    // Without the SDK in the tree the rule is not asked (the tree of a plain
    // macos case holds the seven texts only).
    let plain = {
        let mut p = Case::new();
        p.kind = "macos";
        p
    };
    assert_scan_passes(&plain.run());
    let tree = c.path(&format!("{SDK_DIR}/{SDK_LICENCE_TREE}"));
    let files = tree_files(&tree);
    assert_eq!(files.len(), 71);
    // Each file: removed, it is named (one failure); one byte changed, it is named.
    // A file that the scan names already (LICENSES.md is one of the seven) is
    // named once.
    let some: Vec<&(String, PathBuf)> = files
        .iter()
        .filter(|(rel, _)| {
            [
                "LICENSES.md",
                "AvailabilityVersions/NOTICE-from-Availability.h.txt",
                "LLVM-libc++/LICENSE.TXT",
            ]
            .contains(&rel.as_str())
                || files.iter().position(|(r, _)| r == rel) == Some(0)
        })
        .collect();
    assert!(some.len() >= 3);
    for (rel, src) in some {
        let copy = format!("share/licenses/open-sdk/{rel}");
        let keep = std::fs::read(c.path(&copy)).unwrap();
        assert_eq!(keep, std::fs::read(src).unwrap(), "{rel}");
        std::fs::remove_file(c.path(&copy)).unwrap();
        let out = c.run();
        assert_scan_fails(&out, "6", &copy);
        assert_eq!(six_lines(&out).len(), 1, "{rel}: {}", out.stdout);
        assert!(six_lines(&out)[0].contains("missing"), "{}", out.stdout);
        let mut changed = keep.clone();
        *changed.last_mut().unwrap() ^= 1;
        std::fs::write(c.path(&copy), &changed).unwrap();
        let out = c.run();
        assert_scan_fails(&out, "6", &copy);
        assert_eq!(six_lines(&out).len(), 1, "{rel}: {}", out.stdout);
        assert!(
            six_lines(&out)[0].ends_with("differs from the Open SDK's own copy"),
            "{}",
            out.stdout
        );
        // A longer copy and a link to the right bytes differ too.
        let mut longer = keep.clone();
        longer.push(b'\n');
        std::fs::write(c.path(&copy), &longer).unwrap();
        assert_scan_fails(&c.run(), "6", &copy);
        std::fs::remove_file(c.path(&copy)).unwrap();
        c.symlink(&copy, "elsewhere");
        let out = c.run();
        assert_scan_fails(&out, "6", &copy);
        std::fs::remove_file(c.path(&copy)).unwrap();
        std::fs::write(c.path(&copy), &keep).unwrap();
        assert_scan_passes(&c.run());
    }
    // Every one of the 71 files is asked for, each once: with all the copies
    // gone there are 71 failures, one for each path.
    let mut kept = Vec::new();
    for (rel, _) in &files {
        let copy = format!("share/licenses/open-sdk/{rel}");
        kept.push((copy.clone(), std::fs::read(c.path(&copy)).unwrap()));
        std::fs::remove_file(c.path(&copy)).unwrap();
    }
    let out = c.run();
    assert_eq!(six_lines(&out).len(), 71, "{}", out.stdout);
    for (copy, _) in &kept {
        assert_scan_fails(&out, "6", copy);
    }
    for (copy, data) in kept {
        std::fs::write(c.path(&copy), data).unwrap();
    }
    assert_scan_passes(&c.run());
}

#[test]
fn scan_asks_the_other_kinds_for_only_what_they_hold() {
    // The windows archive has no Open SDK texts, and the macos archive no
    // mingw-w64 ones (the tree of each holds them only with the sysroot).
    let mut c = Case::new();
    c.kind = "windows";
    std::fs::remove_dir_all(c.path("share/licenses/open-sdk")).unwrap();
    assert_scan_passes(&c.run());
    let mut c = Case::new();
    c.kind = "macos";
    std::fs::remove_dir_all(c.path("share/licenses/mingw-w64")).unwrap();
    assert_scan_passes(&c.run());
    // ... but a macos tree that holds the mingw sysroot needs its texts, and
    // a windows tree that holds the Open SDK needs its texts.
    c.put(
        "lib/cirka/sysroot/x86_64-w64-mingw32/lib/libmingwex.a",
        b"archive",
    );
    assert_scan_fails(
        &c.run(),
        "6",
        "share/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt",
    );
    let mut c = Case::new();
    c.kind = "windows";
    std::fs::remove_dir_all(c.path("share/licenses/open-sdk")).unwrap();
    c.put(&format!("{SDK_DIR}/SDKSettings.json"), b"{}");
    assert_scan_fails(&c.run(), "6", "share/licenses/open-sdk/SOURCE-OFFER.txt");
    // The light and full kinds (the images) have only --licences.
    for kind in ["light", "full"] {
        let mut c = Case::new();
        c.light();
        c.kind = kind;
        for d in [
            "share/licenses/llvm-project",
            "share/licenses/rust",
            "share/licenses/cirka/LICENSE-MIT",
        ] {
            let p = c.path(d);
            if p.is_dir() {
                std::fs::remove_dir_all(p).unwrap();
            } else {
                std::fs::remove_file(p).unwrap();
            }
        }
        let out = c.run();
        assert!(six_lines(&out).is_empty(), "{kind}: {}", out.stdout);
        assert!(out.stdout.lines().any(|l| l == "ok 6"), "{}", out.stdout);
    }
}

/// What each forbidden case of the acceptance list changes in the correct
/// tree: (name, the check it fails, the path of the failure).
const FORBIDDEN: &[(&str, &str, &str)] = &[
    ("env file", "2", ".env"),
    (
        "home path in our file",
        "3",
        "lib/cirkalang/core/Prelude.cirka",
    ),
    ("libcmt.lib", "4a", "lib/libcmt.lib"),
    ("lib with a CRT object", "4d", "lib/user.lib"),
    (
        "apple file not in the list",
        "4b",
        "lib/cirka/sysroot/macos/MacOSX11.3.sdk/usr/include/b.h",
    ),
    (
        "open sdk name with another hash",
        "4b",
        "lib/cirka/sysroot/macos/MacOSX11.3.sdk/usr/include/a.h",
    ),
    (
        "apple bytes outside the list",
        "4c",
        "share/examples/apple.h",
    ),
    ("unlisted file", "1", "other/x.txt"),
    ("missing licence", "6", "share/licenses/cirka/NOTICE"),
    ("glibc 2.36", "6b", "bin/cirka"),
    ("vcruntime import", "4d", "bin/cirka.exe"),
    ("escaping symlink", "links", "lib/bad"),
    ("absolute symlink", "links", "lib/abs"),
    (
        "cross part in a light tree",
        "6a",
        "lib/cirka/sysroot/x86_64-w64-mingw32/lib/libunwind.a",
    ),
];

fn make_forbidden(name: &str, c: &mut Case) {
    let sdk_a = b"header a\n";
    match name {
        "env file" => c.put(".env", b"KEY=1\n"),
        "home path in our file" => c.put(
            "lib/cirkalang/core/Prelude.cirka",
            format!("-- built in {}\n", home_path()).as_bytes(),
        ),
        "libcmt.lib" => c.put("lib/libcmt.lib", b"not a real library"),
        "lib with a CRT object" => c.ar(
            "lib/user.lib",
            &[(
                r"f:\dd\vctools\crt\vcstartup\src\misc\chkstk.obj",
                b"object",
            )],
        ),
        "apple file not in the list" => {
            c.open_sdk = format!("{}  ./usr/include/a.h\n", sha256(sdk_a));
            c.put(&format!("{SDK_DIR}/usr/include/a.h"), sdk_a);
            c.put(&format!("{SDK_DIR}/usr/include/b.h"), b"header b\n");
        }
        "open sdk name with another hash" => {
            c.open_sdk = format!("{}  ./usr/include/a.h\n", sha256(sdk_a));
            c.put(
                &format!("{SDK_DIR}/usr/include/a.h"),
                b"header a, changed\n",
            );
        }
        "apple bytes outside the list" => {
            c.apple = Some(format!(
                "{}  ./usr/include/x.h\n",
                sha256(b"apple header\n")
            ));
            c.put("share/examples/apple.h", b"apple header\n");
        }
        "unlisted file" => c.put("other/x.txt", b"x"),
        "missing licence" => c.licences = in_sections("cirka/LICENSE\ncirka/NOTICE\n"),
        "glibc 2.36" => c.elf("bin/cirka", &["GLIBC_2.36"]),
        "vcruntime import" => c.pe("bin/cirka.exe", &["KERNEL32.dll", "VCRUNTIME140.dll"]),
        "escaping symlink" => c.symlink("lib/bad", "../../outside"),
        "absolute symlink" => c.symlink("lib/abs", "/etc/hostname"),
        "cross part in a light tree" => {
            c.kind = "light";
            c.put(
                "lib/cirka/sysroot/x86_64-w64-mingw32/lib/libunwind.a",
                b"archive",
            );
        }
        other => panic!("no case {other}"),
    }
}

#[test]
fn scan_refuses_each_forbidden_case() {
    for (name, check, path) in FORBIDDEN {
        let mut c = Case::new();
        make_forbidden(name, &mut c);
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with(&format!("FAIL {check} {path}: "))),
            "{name}: no `FAIL {check} {path}` in:\n{}\n{}",
            out.stdout,
            out.stderr
        );
        assert_eq!(out.code, 1, "{name}");
        assert_never_printed(&out);
    }
}

#[test]
fn scan_refuses_the_forbidden_names() {
    // (what to make, the path of the failure)
    let names: &[(&str, &str)] = &[
        (".env", ".env"),
        (".env.sample", ".env.sample"),
        (".env.local", ".env.local"),
        (".git/config", ".git"),
        ("docs/artifacts/x.txt", "docs/artifacts"),
        ("target/debug/x", "target"),
        ("_build/x", "_build"),
        ("key.pem", "key.pem"),
        ("id_rsa", "id_rsa"),
        (".netrc", ".netrc"),
        (".git-credentials", ".git-credentials"),
        (".npmrc", ".npmrc"),
        (".pypirc", ".pypirc"),
        (".ssh/config", ".ssh"),
        (".aws/credentials", ".aws"),
        (".docker/config.json", ".docker/config.json"),
        ("a.key", "a.key"),
        ("a.p12", "a.p12"),
        ("a.pfx", "a.pfx"),
    ];
    for (make, flagged) in names {
        let c = Case::new();
        c.put(make, b"x\n");
        assert_scan_fails(&c.run(), "2", flagged);
    }
}

#[test]
fn scan_refuses_the_forms_of_check_3_and_check_5_in_our_files() {
    let forms: [(&str, String); 6] = [
        ("a home directory path", home_path()),
        ("a macOS user directory", mac_path()),
        ("a Windows user directory", win_path()),
        ("an IPv4 address", ipv4()),
        ("an ssh command", ssh_form_without_a_dot()),
        ("an scp path", scp_form()),
    ];
    for (name, text) in forms {
        let c = Case::new();
        c.put("README.txt", format!("note: {text} end\n").as_bytes());
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 3 README.txt: ")),
            "{name}:\n{}",
            out.stdout
        );
        assert_scan_fails(&out, "3", "README.txt");
    }
    for (name, text) in secrets() {
        let c = Case::new();
        c.put(
            "lib/cirkalang/core/Prelude.cirka",
            format!("-- {text}\n").as_bytes(),
        );
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 5 lib/cirkalang/core/Prelude.cirka: ")),
            "{name}:\n{}",
            out.stdout
        );
        assert_scan_fails(&out, "5", "lib/cirkalang/core/Prelude.cirka");
    }
    // A binary is read as bytes.
    let c = Case::new();
    let mut bytes = vec![0u8, 1, 2, 255];
    bytes.extend_from_slice(home_path().as_bytes());
    c.put("bin/tool", &bytes);
    assert_scan_fails(&c.run(), "3", "bin/tool");
}

#[test]
fn scan_does_not_mistake_versions_and_other_text_for_the_forms() {
    let c = Case::new();
    let text = [
        // Not four parts, or a part above 255, or inside a longer run.
        ["1", "2", "3", "4", "5"].join("."),
        ["256", "1", "1", "1"].join("."),
        ["1", "2", "3"].join("."),
        // A version after an @ is not a host.
        ["z3", "4.8.16"].join("@"),
        // The allowed directories.
        "/app/bin and /work/dir".to_string(),
    ]
    .join("\n");
    c.put("README.txt", text.as_bytes());
    assert_scan_passes(&c.run());
}

#[test]
fn scan_exempts_licence_texts_and_examples_from_the_ssh_form_only() {
    let c = Case::new();
    c.put(
        "share/licenses/cirka/LICENSE",
        format!("by {}\n", scp_form()).as_bytes(),
    );
    c.put(
        "share/examples/hello.txt",
        format!("copy {}\n", scp_form()).as_bytes(),
    );
    assert_scan_passes(&c.run());
    // The same file holds a home directory path: that still fails.
    c.put(
        "share/licenses/cirka/LICENSE",
        format!("by {} in {}\n", scp_form(), home_path()).as_bytes(),
    );
    assert_scan_fails(&c.run(), "3", "share/licenses/cirka/LICENSE");
}

#[test]
fn scan_exempts_only_share_examples_and_share_licenses() {
    // A directory that is merely called examples, anywhere else, is not.
    for rel in [
        "lib/foo/examples/x",
        "examples/x",
        "share/other/examples/x",
        "share/licenses-extra/x",
    ] {
        let c = Case::new();
        c.put(rel, format!("copy {}\n", scp_form()).as_bytes());
        assert_scan_fails(&c.run(), "3", rel);
    }
}

#[test]
fn scan_refuses_microsoft_code_in_a_lib_an_archive_or_a_pe() {
    // A `.lib` member that is a Microsoft CRT object, by the path of its name
    // (a long one, through the `//` name table; a short one, inline).
    for member in [
        r"f:\dd\vctools\crt\vcstartup\src\misc\chkstk.obj",
        r"d:\a\_work\1\s\crts\ucrt\src\stdio\printf.OBJ",
        "libcmt.obj",
        "msvcrt.obj",
    ] {
        let c = Case::new();
        c.ar("lib/user.lib", &[("plain.obj", b"o"), (member, b"o")]);
        assert_scan_fails(&c.run(), "4d", "lib/user.lib");
    }
    // The copyright string in a member, as ASCII or UTF-16LE; in a `.a` too.
    let ascii = ms_copyright().into_bytes();
    let wide: Vec<u8> = ms_copyright()
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    for (rel, bytes) in [("lib/a.lib", &ascii), ("lib/b.a", &wide)] {
        let c = Case::new();
        c.ar(rel, &[("x.o", b"o"), ("y.o", bytes)]);
        assert_scan_fails(&c.run(), "4d", rel);
    }
    // In a PE.
    let c = Case::new();
    c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
    let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
    pe.extend_from_slice(&ascii);
    c.put("bin/cirka.exe", &pe);
    assert_scan_fails(&c.run(), "4d", "bin/cirka.exe");
    // The other DLLs of the rule.
    for dll in ["MSVCP140.dll", "vcruntime140_1.dll", "MSVCRT.DLL"] {
        let c = Case::new();
        c.pe("bin/cirka.exe", &["KERNEL32.dll", dll]);
        assert_scan_fails(&c.run(), "4d", "bin/cirka.exe");
    }
    // A name alone is not enough for a file: a `.a` with `.o` members of
    // mingw-w64's import library passes (scan_passes_a_correct_tree).
    let c = Case::new();
    c.ar("lib/libmsvcrt.a", &[("libmsvcrt_a_s00000.o", b"o")]);
    assert_scan_passes(&c.run());
}

#[test]
fn scan_checks_the_pinned_files_for_microsoft_code_and_elf_floors() {
    // A pinned file is not string-checked, but 4d and 6b look at it.
    let c0 = Case::new();
    c0.ar("lib/pinned.lib", &[(r"f:\x\vctools\y.obj", b"o")]);
    let bytes = std::fs::read(c0.path("lib/pinned.lib")).unwrap();
    let mut c = Case::new();
    c.put("lib/pinned.lib", &bytes);
    c.external = in_sections(&format!("{}  lib/pinned.lib\n", sha256(&bytes)));
    assert_scan_fails(&c.run(), "4d", "lib/pinned.lib");

    let c1 = Case::new();
    c1.elf("lib/pinned.so", &["GLIBC_2.36"]);
    let elf = std::fs::read(c1.path("lib/pinned.so")).unwrap();
    let mut c = Case::new();
    c.put("lib/pinned.so", &elf);
    c.external = in_sections(&format!("{}  lib/pinned.so\n", sha256(&elf)));
    let out = c.run();
    assert_scan_fails(&out, "6b", "lib/pinned.so");
    assert!(
        !out.stdout.lines().any(|l| l.starts_with("FAIL 3 ")),
        "{}",
        out.stdout
    );
}

/// The versions that an ELF needs, and the version that fails 6b (None: the
/// ELF is within the floors 2.34 and 3.4.30).
const FLOORS: &[(&[&str], Option<&str>)] = &[
    // Within the floor: the largest are 2.34 and 3.4.30.
    (
        &["GLIBC_2.2.5", "GLIBC_2.34", "GLIBCXX_3.4", "GLIBCXX_3.4.30"],
        None,
    ),
    // Numeric, not textual: 2.4 is below 2.34.
    (&["GLIBC_2.4", "GLIBC_2.17", "GLIBC_2.34"], None),
    (&["GLIBC_2.36"], Some("GLIBC_2.36")),
    (&["GLIBC_2.35", "GLIBC_2.3"], Some("GLIBC_2.35")),
    (&["GLIBC_2.100"], Some("GLIBC_2.100")),
    (&["GLIBC_2.34.1"], Some("GLIBC_2.34.1")),
    // A fourth number above the ceiling, built from pieces (four
    // dot-separated numbers would trip the pre-push scan).
    (
        &[concat!("GLIBCXX_3.4.30", ".1")],
        Some(concat!("GLIBCXX_3.4.30", ".1")),
    ),
    // A suffix after the numbers is not a numbered version (a search for the
    // numbers would read GLIBC_2.17 and pass it).
    (
        &["GLIBC_2.17a"],
        Some("needs GLIBC_2.17a, a version name that is not numbered"),
    ),
    (&["GLIBCXX_3.4.31"], Some("GLIBCXX_3.4.31")),
    (&["GLIBCXX_3.5"], Some("GLIBCXX_3.5")),
    (
        &["GLIBC_2.34", "GLIBCXX_3.4.30", "GLIBCXX_3.4.31"],
        Some("GLIBCXX_3.4.31"),
    ),
];

#[test]
fn scan_refuses_an_elf_above_the_glibc_and_libstdcxx_floors() {
    for (versions, fails) in FLOORS {
        let c = Case::new();
        c.elf("bin/cirka", versions);
        let out = c.run();
        match *fails {
            None => assert_scan_passes(&out),
            Some(v) => {
                assert_scan_fails(&out, "6b", "bin/cirka");
                assert!(out.stdout.contains(v), "{versions:?}:\n{}", out.stdout);
            }
        }
    }
    // Only a file that is an ELF by its magic is read: a text file is not.
    let c = Case::new();
    c.put("bin/cirka", b"GLIBC_2.36 is only text here\n");
    assert_scan_passes(&c.run());
}

/// A `readelf` that prints `text` whatever it is asked: check 6b's reading of
/// the version needs, with the text of a real `readelf -V --wide`.
fn fake_readelf(c: &Case, text: &str) -> String {
    let path = c.lists.join("fake-readelf");
    cirka_integration::write_executable(
        &path,
        format!("#!/bin/sh\ncat <<'EOF'\n{text}EOF\n"),
        0o755,
    );
    path.to_str().unwrap().to_string()
}

/// The version needs section of `readelf -V --wide` for `names` (all of one
/// file), after a version definition section that defines `defines`.
fn version_sections(defines: &[&str], names: &[&str]) -> String {
    let mut t = String::new();
    if !defines.is_empty() {
        t += &format!(
            "Version definition section '.gnu.version_d' contains {} entries:\n \
             Addr: 0x0000000000000000  Offset: 0x000040  Link: 3 (.dynstr)\n  \
             000000: Rev: 1  Flags: BASE  Index: 1  Cnt: 1  Name: libx.so\n",
            defines.len() + 1
        );
        for (i, d) in defines.iter().enumerate() {
            t += &format!(
                "  0x{:04x}: Rev: 1  Flags: none  Index: {}  Cnt: 1  Name: {d}\n",
                0x1c * (i + 1),
                i + 2
            );
        }
        t += "\n";
    }
    t += &format!(
        "Version needs section '.gnu.version_r' contains 1 entry:\n \
         Addr: 0x0000000000000000  Offset: 0x000058  Link: 1 (.dynstr)\n  \
         000000: Version: 1  File: libc.so.6  Cnt: {}\n",
        names.len()
    );
    for (i, n) in names.iter().enumerate() {
        t += &format!(
            "  0x{:04x}:   Name: {n}  Flags: none  Version: {}\n",
            0x10 * (i + 1),
            i + 2
        );
    }
    t
}

/// Check 6b reads the entries of the version needs and nothing else: the
/// largest GLIBC_, GLIBCXX_ and CXXABI_ versions against 2.34, 3.4.30 and
/// 1.3.13 (numerically), and any other name of those families fails, named
/// (FEAT-0347 R4 fix round 2).
#[test]
fn scan_reads_the_version_needs_and_refuses_names_that_are_not_numbered() {
    // (the names needed, the names defined, the text the failure has: None passes)
    let cases: &[(&[&str], &[&str], Option<&str>)] = &[
        // A numbered name next to an unnumbered one: the name fails, even
        // though the numbered maximum (2.34) is within the floor.
        (
            &["GLIBC_2.34", "GLIBC_ABI_DT_RELR"],
            &[],
            Some("needs GLIBC_ABI_DT_RELR, which needs glibc 2.36 or later"),
        ),
        (
            &["GLIBC_2.17", "GLIBC_PRIVATE"],
            &[],
            Some("needs GLIBC_PRIVATE, a version name that is not numbered"),
        ),
        (
            &["GLIBC_2.34", "GLIBC_ABI_FOO"],
            &[],
            Some("needs GLIBC_ABI_FOO, a version name that is not numbered"),
        ),
        // The CXXABI ceiling: 1.3.13 is GCC 12's libstdc++.
        (&["GLIBC_2.34", "CXXABI_1.3.13"], &[], None),
        (
            &["CXXABI_1.3.13", "CXXABI_1.3.14"],
            &[],
            Some("needs CXXABI_1.3.14 (the floor is 1.3.13)"),
        ),
        (
            &["CXXABI_1.3.9", "CXXABI_1.3.13", "CXXABI_1.3.2"],
            &[],
            None,
        ),
        (
            &["CXXABI_1.4"],
            &[],
            Some("needs CXXABI_1.4 (the floor is 1.3.13)"),
        ),
        (
            &["CXXABI_1.3.13", "CXXABI_TM_1"],
            &[],
            Some("needs CXXABI_TM_1, a version name that is not numbered"),
        ),
        (
            &["CXXABI_FLOAT128"],
            &[],
            Some("needs CXXABI_FLOAT128, a version name that is not numbered"),
        ),
        (
            &["GLIBCXX_3.4.30", "GLIBCXX_DEBUG_MESSAGE_LENGTH"],
            &[],
            Some("needs GLIBCXX_DEBUG_MESSAGE_LENGTH, a version name"),
        ),
        // Numeric order: 2.4 is below 2.34, 3.4.9 below 3.4.30.
        (&["GLIBC_2.4", "GLIBC_2.34"], &[], None),
        (&["GLIBCXX_3.4.9", "GLIBCXX_3.4.30"], &[], None),
        // Names of other libraries are not held to a floor.
        (
            &["GLIBC_2.34", "GCC_3.0", "GCC_4.2.0", "GCC_99.0"],
            &[],
            None,
        ),
        // The versions the file defines do not count.
        (
            &["GLIBC_2.34"],
            &["GLIBC_2.99", "GLIBC_PRIVATE", "CXXABI_1.3.99"],
            None,
        ),
        (
            &["GLIBC_2.35"],
            &["GLIBC_2.2.5"],
            Some("needs GLIBC_2.35 (the floor is 2.34)"),
        ),
    ];
    for (needs, defines, fails) in cases {
        let c = Case::new();
        c.elf("bin/cirka", &["GLIBC_2.2.5"]);
        let readelf = fake_readelf(&c, &version_sections(defines, needs));
        let out = c.run_with(&[], &["--readelf", &readelf]);
        match fails {
            None => assert_scan_passes(&out),
            Some(text) => {
                assert_scan_fails(&out, "6b", "bin/cirka");
                assert!(
                    out.stdout.contains(text),
                    "{needs:?} {defines:?}: no {text:?} in:\n{}",
                    out.stdout
                );
            }
        }
    }
    // The fixtures use the real format: the real readelf reads the helper's ELF
    // the same way (GLIBC_2.34 with an unnumbered name).
    let c = Case::new();
    c.elf("bin/cirka", &["GLIBC_2.34", "GLIBC_ABI_DT_RELR"]);
    let out = c.run();
    assert_scan_fails(&out, "6b", "bin/cirka");
    assert!(
        out.stdout
            .contains("needs GLIBC_ABI_DT_RELR, which needs glibc 2.36 or later"),
        "{}",
        out.stdout
    );
    let c = Case::new();
    c.elf("bin/cirka", &["CXXABI_1.3.14"]);
    let out = c.run();
    assert_scan_fails(&out, "6b", "bin/cirka");
    assert!(
        out.stdout
            .contains("needs CXXABI_1.3.14 (the floor is 1.3.13)"),
        "{}",
        out.stdout
    );
}

/// Check 6b fails closed: an ELF that has a `.gnu.version_r` section must show
/// its version needs in the output of `readelf`, as the recognised header, as
/// many `Name:` lines under each `File:` line as its `Cnt:`, and no `Name
/// index:` line (FEAT-0347 R4 fix round 3).
#[test]
fn scan_fails_when_the_version_needs_are_not_recognised() {
    let good = version_sections(&[], &["GLIBC_2.17", "GLIBC_2.34"]);
    let cases: &[(&str, String, &str)] = &[
        (
            "a translated header",
            good.replace("Version needs section", "Versionsbedarf"),
            "no 'Version needs section' header",
        ),
        (
            "no output at all",
            String::new(),
            "no 'Version needs section' header",
        ),
        (
            "a Cnt above the Name lines",
            good.replace("Cnt: 2", "Cnt: 3"),
            "says Cnt: 3 and has 2 Name lines",
        ),
        (
            "a Cnt below the Name lines",
            good.replace("Cnt: 2", "Cnt: 1"),
            "says Cnt: 1 and has 2 Name lines",
        ),
        (
            "a Name index line",
            format!("{good}  0x0030:   Name index: 99  Flags: none  Version: 4\n"),
            "Name index line",
        ),
        (
            "a header that counts 2 entries and no File line",
            "Version needs section '.gnu.version_r' contains 2 entries:\n \
             Addr: 0x0000000000000000  Offset: 0x000058  Link: 1 (.dynstr)\n"
                .to_string(),
            "the header says 2 entries and the section has 0 File lines",
        ),
        (
            "a header that counts 2 entries and one File line",
            version_sections(&[], &["GLIBC_2.17"])
                .replace("contains 1 entry", "contains 2 entries"),
            "the header says 2 entries and the section has 1 File lines",
        ),
    ];
    for (label, text, want) in cases {
        let c = Case::new();
        c.elf("bin/cirka", &["GLIBC_2.17", "GLIBC_2.34"]);
        let readelf = fake_readelf(&c, text);
        let out = c.run_with(&[], &["--readelf", &readelf]);
        assert_scan_fails(&out, "6b", "bin/cirka");
        assert!(
            out.stdout
                .contains("readelf's version needs are not recognised")
                && out.stdout.contains(want),
            "{label}: no {want:?} in:\n{}",
            out.stdout
        );
    }
    // The good text passes, and a file without the section is not held to any
    // of this (a text that is not the header passes when nothing is needed).
    let c = Case::new();
    c.elf("bin/cirka", &["GLIBC_2.17", "GLIBC_2.34"]);
    let readelf = fake_readelf(&c, &good);
    assert_scan_passes(&c.run_with(&[], &["--readelf", &readelf]));
    let c = Case::new();
    c.made("lib/x.o", "rel", &["f"]);
    let readelf = fake_readelf(&c, "Versionsbedarf\n");
    assert_scan_passes(&c.run_with(&[], &["--readelf", &readelf]));
}

/// The Open SDK's own licence tree, as an archive of the kind macos holds it.
const SDK_LICENCE_TREE: &str = "usr/share/licenses/open-sdk";

/// A correct tree of the kind macos with the whole Open SDK below
/// `lib/cirka/sysroot/macos/` (dummy contents under the real names of the
/// lists, the real list of symlinks), and the SDK's licence tree copied
/// byte for byte to `share/licenses/open-sdk/` as the archive has it.
fn macos_case_with_the_sdk() -> Case {
    let mut c = Case::new();
    c.kind = "macos";
    let files = root().join("dist/open-sdk.files.sha256");
    let links = root().join("dist/open-sdk.symlinks");
    let hashes = c.lists.join("own.sha256");
    let r = python(
        "tests/dist/make_inputs.py",
        &root(),
        &[
            "sdk",
            c.tree.to_str().unwrap(),
            hashes.to_str().unwrap(),
            "--files",
            files.to_str().unwrap(),
            "--symlinks",
            links.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    // The test's own hash list, for the dummy contents, and the real list of
    // symlinks: the real names (.tbd, spaces, MacOSX11.3.sdk) are walked.
    c.open_sdk = std::fs::read_to_string(&hashes).unwrap();
    c.symlinks = read("dist/open-sdk.symlinks");
    assert!(c.open_sdk.lines().count() > 2000);
    assert!(c.symlinks.lines().count() > 100);
    assert!(
        c.open_sdk.contains(" (APSL 2.0, from xnu)"),
        "names with spaces"
    );
    let base = c.path(&format!("{SDK_DIR}/{SDK_LICENCE_TREE}"));
    let mut n = 0;
    for (rel, src) in tree_files(&base) {
        c.put(
            &format!("share/licenses/open-sdk/{rel}"),
            &std::fs::read(src).unwrap(),
        );
        n += 1;
    }
    assert_eq!(n, 71, "the SDK's licence tree");
    c
}

#[test]
fn scan_passes_the_open_sdk_tree_and_checks_it_against_the_lists() {
    let mut c = macos_case_with_the_sdk();
    assert_scan_passes(&c.run());

    // An Apple SDK list that has the hash of a listed file does not fail the
    // tree (the list of the Open SDK is read first), but the same bytes
    // anywhere else fail 4c.
    let (hash, listed) = c.open_sdk.lines().next().unwrap().split_once("  ").unwrap();
    let (hash, listed) = (
        hash.to_string(),
        listed.strip_prefix("./").unwrap().to_string(),
    );
    c.apple = Some(format!("{hash}  ./x\n"));
    assert_scan_passes(&c.run());
    let same = format!("dummy ./{listed}\n");
    c.put("share/same-bytes.h", same.as_bytes());
    assert_scan_fails(&c.run(), "4c", "share/same-bytes.h");
    std::fs::remove_file(c.path("share/same-bytes.h")).unwrap();
    c.apple = None;

    // Another content under a listed name.
    let file = format!("{SDK_DIR}/{listed}");
    c.put(&file, b"changed\n");
    assert_scan_fails(&c.run(), "4b", &file);
    c.put(&file, same.as_bytes());
    assert_scan_passes(&c.run());

    // A file that the list does not have.
    let extra = format!("{SDK_DIR}/usr/include/not-listed.h");
    c.put(&extra, b"x\n");
    assert_scan_fails(&c.run(), "4b", &extra);
    std::fs::remove_file(c.path(&extra)).unwrap();

    // A file beside the SDK.
    c.put("lib/cirka/sysroot/macos/README", b"x\n");
    assert_scan_fails(&c.run(), "4b", "lib/cirka/sysroot/macos/README");
    std::fs::remove_file(c.path("lib/cirka/sysroot/macos/README")).unwrap();

    // A symlink that the list has, with another target; one it does not have.
    let (link, _target) = c
        .symlinks
        .lines()
        .next()
        .unwrap()
        .split_once(" -> ")
        .unwrap();
    let link = format!("{SDK_DIR}/{}", link.strip_prefix("./").unwrap());
    std::fs::remove_file(c.path(&link)).unwrap();
    c.symlink(&link, "elsewhere");
    let out = c.run();
    assert_scan_fails(&out, "4b", &link);
    assert_scan_fails(&out, "links", &link);
    std::fs::remove_file(c.path(&link)).unwrap();
    c.symlink(&format!("{SDK_DIR}/usr/new-link"), "x");
    let out = c.run();
    assert_scan_fails(&out, "4b", &format!("{SDK_DIR}/usr/new-link"));
}

#[test]
fn scan_checks_a_pinned_external_file_by_hash_only() {
    let mut c = Case::new();
    let body = format!("built in {} with version {}\n", home_path(), ipv4());
    let spaced = "lib/cirka/x/a name.txt";
    c.put("lib/cirka/x/pinned.txt", body.as_bytes());
    c.put(spaced, body.as_bytes());
    c.external = in_sections(&format!(
        "{h}  lib/cirka/x/pinned.txt\n{h}  {spaced}\n",
        h = sha256(body.as_bytes()),
    ));
    // With the right hash a home directory path of a CI runner and an
    // IPv4-looking version do not fail.
    assert_scan_passes(&c.run());
    // One byte changed: it fails by the hash and only by the hash.
    let mut changed = body.clone().into_bytes();
    changed[0] = b'c';
    c.put("lib/cirka/x/pinned.txt", &changed);
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/cirka/x/pinned.txt");
    let fails = fail_lines(&out);
    assert_eq!(fails.len(), 1, "{}", out.stdout);
    assert!(fails[0].contains("hash differs"), "{}", fails[0]);
    // Not listed, the same file is string-checked like ours.
    c.external = in_sections("");
    c.put("lib/cirka/x/pinned.txt", body.as_bytes());
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/cirka/x/pinned.txt");
    assert!(fail_lines(&out).len() >= 2, "{}", out.stdout);
    // A listed path that is not a regular file fails.
    let mut c = Case::new();
    c.symlink("lib/link", "../README.txt");
    c.external = in_sections(&format!("{}  lib/link\n", sha256(b"x")));
    assert_scan_fails(&c.run(), "3", "lib/link");
}

#[test]
fn scan_reads_the_patterns_of_the_manifest() {
    let mut c = Case::new();
    c.manifest = [
        "# a comment",
        "",
        "[linux]",
        "README.txt",
        "lib/**",
        "share/**",
        "bin/*",
        "names/a b.txt",
        "star/*.txt",
        "",
        "[light]",
        "README.txt",
        "",
    ]
    .join("\n");
    c.put("names/a b.txt", b"x");
    c.put("star/one.txt", b"x");
    c.put("bin/tool", b"x");
    assert_scan_passes(&c.run());
    // `*` is within one component; a name is the whole line.
    for bad in [
        "bin/deep/tool",
        "star/one.md",
        "names/a  b.txt",
        "star/x/y.txt",
    ] {
        c.put(bad, b"x");
        assert_scan_fails(&c.run(), "1", bad);
        std::fs::remove_file(c.path(bad)).unwrap();
    }
    // Only the section of the kind applies.
    c.kind = "light";
    let out = c.run();
    assert_scan_fails(&out, "1", "lib/cirkalang/core/Prelude.cirka");
    assert_scan_fails(&out, "1", "bin/tool");
    assert!(
        !out.stdout
            .lines()
            .any(|l| l.starts_with("FAIL 1 README.txt")),
        "{}",
        out.stdout
    );
}

#[test]
fn scan_keeps_the_cross_parts_out_of_the_light_kind_only() {
    let parts = [
        "lib/cirka/sysroot/x86_64-w64-mingw32/lib/libunwind.a",
        "lib/cirka/sysroot/macos/MacOSX11.3.sdk/usr/include/a.h",
        "lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib",
        "lib/cirka/rt/aarch64-apple-darwin/libcirka_rt.a",
        "libexec/llvm/bin/ld64.lld",
        "libexec/llvm/bin/lld-link",
        "libexec/llvm/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a",
        "share/licenses/mingw-w64/COPYING",
    ];
    for part in parts {
        let mut c = Case::new();
        c.kind = "light";
        c.put(part, b"x");
        assert_scan_fails(&c.run(), "6a", part);
        // The kinds that ship the cross parts do not fail check 6a.
        c.kind = "full";
        let out = c.run();
        assert!(
            !out.stdout.lines().any(|l| l.starts_with("FAIL 6a ")),
            "{part}:\n{}",
            out.stdout
        );
        assert!(out.stdout.contains("skip 6a"), "{}", out.stdout);
    }
    // A light tree: the Linux runtime and ld.lld.
    let mut c = Case::new();
    c.light();
    c.put("lib/cirka/rt/x86_64-unknown-linux-gnu/libcirka_rt.a", b"x");
    c.put("libexec/llvm/bin/ld.lld", b"x");
    let out = c.run();
    assert_scan_passes(&out);
    assert!(out.stdout.lines().any(|l| l == "ok 6a"), "{}", out.stdout);
}

#[test]
fn scan_refuses_symlinks_that_leave_the_tree_and_the_special_files() {
    // A relative link inside the tree is fine, and its text is checked.
    let c = Case::new();
    c.symlink("lib/ok", "../share/licenses");
    c.symlink("lib/deep/ok", "../cirkalang/core/Prelude.cirka");
    c.symlink("lib/dot", "./cirkalang");
    assert_scan_passes(&c.run());
    for (rel, target) in [
        ("lib/up", "../../x"),
        ("lib/deep/up", "../../../x"),
        ("lib/abs", "/usr/lib"),
        ("lib/dotdot", "a/../../../b"),
    ] {
        let c = Case::new();
        c.symlink(rel, target);
        assert_scan_fails(&c.run(), "links", rel);
    }
    // The text of a target goes through check 3 (it is not printed).
    let c = Case::new();
    c.symlink("lib/text", &format!("x/{}", home_path()));
    assert_scan_fails(&c.run(), "3", "lib/text");
    // Check 1 applies to a symlink as to a file.
    let c = Case::new();
    c.symlink("other-link", "README.txt");
    assert_scan_fails(&c.run(), "1", "other-link");
    // A FIFO.
    let c = Case::new();
    std::fs::create_dir_all(c.path("lib")).unwrap();
    let fifo = c.path("lib/pipe");
    let status = Command::new("mkfifo").arg(fifo).status().unwrap();
    assert!(status.success());
    assert_scan_fails(&c.run(), "links", "lib/pipe");
}

#[test]
fn scan_prints_a_path_without_letting_it_forge_a_line() {
    let c = Case::new();
    let name = "other/a\nFAIL 9 forged";
    std::fs::create_dir_all(c.path("other")).unwrap();
    std::fs::write(c.tree.join(name), b"x").unwrap();
    let out = c.run();
    assert_eq!(out.code, 1, "{}", out.stdout);
    assert!(
        !out.stdout.lines().any(|l| l.starts_with("FAIL 9")),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("other/a\\u000aFAIL 9 forged"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.is_ascii());
}

#[test]
fn scan_limits_the_failure_lines_of_a_check() {
    let c = Case::new();
    for i in 0..130 {
        c.put(&format!("other/f{i:03}"), b"x");
    }
    let out = c.run();
    assert_eq!(out.code, 1);
    let ones: Vec<&str> = out
        .stdout
        .lines()
        .filter(|l| l.starts_with("FAIL 1 "))
        .collect();
    assert_eq!(ones.len(), 101, "{}", out.stdout);
    assert_eq!(ones[100], "FAIL 1 -: 30 more not listed");
    assert!(
        out.stdout.trim_end().ends_with(" 130 failures"),
        "{}",
        out.stdout
    );
}

#[test]
fn scan_exits_2_for_usage_and_input_errors() {
    let c = Case::new();
    let tmp = c.lists.join("a-file");
    std::fs::write(&tmp, "x").unwrap();
    let tmp = tmp.to_str().unwrap().to_string();
    let missing = c.lists.join("missing").to_str().unwrap().to_string();
    let runs: [(&str, Out); 5] = [
        (
            "a missing list",
            c.run_with(&[("--external", missing.as_str())], &[]),
        ),
        (
            "a missing manifest",
            c.run_with(&[("--manifest", missing.as_str())], &[]),
        ),
        (
            "a tree that is a file",
            c.run_with(&[("--tree", tmp.as_str())], &[]),
        ),
        (
            "a tree that is missing",
            c.run_with(&[("--tree", missing.as_str())], &[]),
        ),
        (
            "a kind that is unknown",
            c.run_with(&[("--kind", "bogus")], &[]),
        ),
    ];
    for (name, out) in &runs {
        assert_eq!(out.code, 2, "{name}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{name}: {}", out.stdout);
    }
    // Malformed lists.
    let mut bad = Vec::new();
    let mut c = Case::new();
    c.external = in_sections("not a hash\n");
    bad.push(("an external list that is not sha256sum's", c));
    let mut c = Case::new();
    c.external = "[windows]\n".to_string();
    bad.push(("an external list without the section of the kind", c));
    let mut c = Case::new();
    c.open_sdk = format!("{}  usr/x.h\n", sha256(b"x"));
    bad.push(("an Open SDK list without ./", c));
    let mut c = Case::new();
    c.symlinks = "./a-link without an arrow\n".to_string();
    bad.push(("a symlink list without an arrow", c));
    let mut c = Case::new();
    c.licences = in_sections("# nothing\n");
    bad.push(("an empty licence list", c));
    let mut c = Case::new();
    c.licences = "cirka/LICENSE\n".to_string();
    bad.push(("a licence list without sections", c));
    let mut c = Case::new();
    c.licences = in_sections("../outside\n");
    bad.push(("a licence path that leaves share/licenses", c));
    let mut c = Case::new();
    c.manifest = "[windows]\nbin/*\n".to_string();
    bad.push(("a manifest without the section of the kind", c));
    let mut c = Case::new();
    c.manifest = "[linux]\na/**/b\n".to_string();
    bad.push(("a manifest with ** in the middle", c));
    let mut c = Case::new();
    c.manifest = "[nothing]\nbin/*\n".to_string();
    bad.push(("a manifest with an unknown section", c));
    let mut c = Case::new();
    c.manifest = "bin/*\n[linux]\n".to_string();
    bad.push(("a pattern before the first section", c));
    let mut c = Case::new();
    c.apple = Some("nonsense\n".to_string());
    bad.push(("an Apple list that is not sha256sum's", c));
    for (name, c) in &bad {
        let out = c.run();
        assert_eq!(out.code, 2, "{name}: {}{}", out.stdout, out.stderr);
        assert!(
            out.stderr.starts_with("dist-scan: "),
            "{name}: {}",
            out.stderr
        );
        assert!(out.stdout.is_empty(), "{name}: {}", out.stdout);
    }
}

#[test]
fn scan_without_readelf_is_an_error_only_when_an_elf_is_there() {
    let c = Case::new();
    assert_scan_passes(&c.run_with(&[], &["--readelf", "/nonexistent/readelf"]));
    c.elf("bin/cirka", &["GLIBC_2.34"]);
    let out = c.run_with(&[], &["--readelf", "/nonexistent/readelf"]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(out.stderr.contains("readelf"), "{}", out.stderr);
    // The readelf of the PATH gives the answer: pass.
    assert_scan_passes(&c.run());
}

// ---- the fixes of the review of dist-scan.py (FEAT-0347, R2 fix round 1) ----

/// The bytes as UTF-16LE.
fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

fn gzip(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(data).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    out.stdout
}

/// An `ar` member written by hand: `name` is the 16-byte name field.
fn ar_member(name: &str, payload: &[u8]) -> Vec<u8> {
    let mut v = format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        0,
        0,
        0,
        "100644",
        payload.len()
    )
    .into_bytes();
    assert_eq!(v.len(), 60);
    v.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        v.push(b'\n');
    }
    v
}

fn ar_raw(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut v = b"!<arch>\n".to_vec();
    for (name, payload) in members {
        v.extend(ar_member(name, payload));
    }
    v
}

/// The path of a Microsoft CRT object, as a long name of an archive.
const CRT_OBJ: &str = r"f:\dd\vctools\crt\vcstartup\src\misc\chkstk.obj";

/// The file offset of the section header table of the helper's ELF64.
fn elf_shoff(elf: &[u8]) -> usize {
    u64::from_le_bytes(elf[40..48].try_into().unwrap()) as usize
}

#[test]
fn scan_refuses_an_elf_with_a_broken_section_header_table() {
    // The helper's ELF that needs GLIBC_2.34 passes; the same cut short by
    // 100 bytes (the table is at the end) fails 6b, whatever readelf says.
    let c = Case::new();
    c.elf("bin/ok", &["GLIBC_2.34"]);
    assert_scan_passes(&c.run());
    let elf = std::fs::read(c.path("bin/ok")).unwrap();
    let c = Case::new();
    c.put("bin/cut", &elf[..elf.len() - 100]);
    assert_scan_fails(&c.run(), "6b", "bin/cut");
    // e_shoff = e_shnum = 0: an executable or shared object without sections.
    let mut none = elf.clone();
    none[40..48].fill(0);
    none[60..62].fill(0);
    let c = Case::new();
    c.put("bin/none", &none);
    assert_scan_fails(&c.run(), "6b", "bin/none");
    // A header that is itself cut short.
    let c = Case::new();
    c.put("bin/stub", &elf[..30]);
    assert_scan_fails(&c.run(), "6b", "bin/stub");
}

#[test]
fn scan_resolves_symlinks_component_by_component() {
    // `lib/d` points at the root: itself allowed; `d/../etc` from lib/e goes
    // through it and leaves the tree (lexically it would stay in lib/).
    let c = Case::new();
    c.symlink("lib/d", "..");
    c.symlink("lib/e", "d/../etc");
    let out = c.run();
    assert_scan_fails(&out, "links", "lib/e");
    assert!(
        !out.stdout
            .lines()
            .any(|l| l.starts_with("FAIL links lib/d:")),
        "{}",
        out.stdout
    );
    // A loop.
    let c = Case::new();
    c.symlink("lib/a", "b");
    c.symlink("lib/b", "a");
    let out = c.run();
    assert_scan_fails(&out, "links", "lib/a");
    assert_scan_fails(&out, "links", "lib/b");
    // A link to itself.
    let c = Case::new();
    c.symlink("lib/self", "self");
    assert_scan_fails(&c.run(), "links", "lib/self");
    // A dangling link, and a link through a component that is not there.
    let c = Case::new();
    c.symlink("lib/dangling", "nothing");
    c.symlink("lib/half", "cirkalang/missing/x");
    let out = c.run();
    assert_scan_fails(&out, "links", "lib/dangling");
    assert_scan_fails(&out, "links", "lib/half");
    // A chain that stays inside passes.
    let c = Case::new();
    c.symlink("lib/c1", "c2");
    c.symlink("lib/c2", "cirkalang/core/Prelude.cirka");
    c.symlink("lib/c3", "c1");
    c.symlink("lib/deep/c4", "../c3");
    assert_scan_passes(&c.run());
    // A chain that ends at an absolute link fails at each link of it.
    let c = Case::new();
    c.symlink("lib/abs", "/usr");
    c.symlink("lib/via", "abs/x");
    let out = c.run();
    assert_scan_fails(&out, "links", "lib/abs");
    assert_scan_fails(&out, "links", "lib/via");
    // Something that is not a directory on the way.
    let c = Case::new();
    c.symlink("lib/notdir", "cirkalang/core/Prelude.cirka/x");
    assert_scan_fails(&c.run(), "links", "lib/notdir");
}

#[test]
fn scan_compares_names_as_windows_unpacks_them() {
    // Case and trailing dots and spaces do not hide a forbidden name.
    let names: &[(&str, &str)] = &[
        (".ENV", ".ENV"),
        ("Id_rsa", "Id_rsa"),
        (".env ", ".env "),
        ("k.PEM.", "k.PEM."),
        (".Git/x", ".Git"),
        ("lib/Target./x", "lib/Target."),
    ];
    for (make, flagged) in names {
        let c = Case::new();
        c.put(make, b"x\n");
        assert_scan_fails(&c.run(), "2", flagged);
    }
    // Check 4a: a Microsoft name with a trailing dot.
    let c = Case::new();
    c.put("lib/libcmt.lib.", b"x\n");
    assert_scan_fails(&c.run(), "4a", "lib/libcmt.lib.");
    let c = Case::new();
    c.put("lib/KERNEL32.LIB ", b"x\n");
    assert_scan_fails(&c.run(), "4a", "lib/KERNEL32.LIB ");
}

#[test]
fn scan_refuses_compressed_files_whose_content_it_cannot_read() {
    // A gzip file that holds a home directory path.
    let c = Case::new();
    c.put("lib/a.txt.gz", &gzip(home_path().as_bytes()));
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/a.txt.gz");
    assert!(
        out.stdout
            .contains("compressed; its content cannot be checked"),
        "{}",
        out.stdout
    );
    // The other magics, each with some filler.
    let magics: &[(&str, &[u8])] = &[
        ("zip", b"PK\x03\x04"),
        ("empty zip", b"PK\x05\x06"),
        ("spanned zip", b"PK\x07\x08"),
        ("xz", b"\xfd7zXZ\x00"),
        ("bzip2", b"BZh9"),
        ("zstd", b"\x28\xb5\x2f\xfd"),
        ("7z", b"7z\xbc\xaf\x27\x1c"),
        ("lz4", b"\x04\x22\x4d\x18"),
        ("rar", b"Rar!\x1a\x07\x00"),
        ("compress", b"\x1f\x9d\x90"),
        ("lzip", b"LZIP\x01"),
    ];
    for (name, magic) in magics {
        let c = Case::new();
        let mut bytes = magic.to_vec();
        bytes.extend_from_slice(&[7u8; 40]);
        c.put("lib/packed.bin", &bytes);
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 3 lib/packed.bin: compressed; ")),
            "{name}:\n{}",
            out.stdout
        );
    }
    // Text that only starts like a magic word is not compressed.
    let c = Case::new();
    c.put("lib/plain.txt", b"BZh is only text here\n");
    assert_scan_passes(&c.run());
    // An ELF with a SHF_COMPRESSED section (.shstrtab, the fourth header).
    let c0 = Case::new();
    c0.elf("bin/ok", &["GLIBC_2.34"]);
    let elf = std::fs::read(c0.path("bin/ok")).unwrap();
    let mut packed = elf.clone();
    let at = elf_shoff(&packed) + 3 * 64 + 8;
    packed[at..at + 8].copy_from_slice(&0x800u64.to_le_bytes());
    let c = Case::new();
    c.put("bin/packed", &packed);
    assert_scan_fails(&c.run(), "3", "bin/packed");
    // A section called .zdebug* (the name of .dynstr, seven characters).
    let mut z = elf.clone();
    let name = z.windows(7).position(|w| w == b".dynstr").unwrap();
    z[name..name + 7].copy_from_slice(b".zdebug");
    let c = Case::new();
    c.put("bin/zdebug", &z);
    assert_scan_fails(&c.run(), "3", "bin/zdebug");
    // A pinned file is checked by hash only: the ELF passes check 3.
    let mut c = Case::new();
    c.put("bin/packed", &packed);
    c.external = in_sections(&format!("{}  bin/packed\n", sha256(&packed)));
    assert!(!c.run().stdout.lines().any(|l| l.starts_with("FAIL 3 ")),);
}

#[test]
fn scan_reads_escaped_separators_and_the_utf16_strings_of_a_pe() {
    // A Windows user directory in an escaped literal (doubled backslashes).
    let c = Case::new();
    let escaped = ["C:", "Users", "someone"].join("\\\\");
    c.put("README.txt", format!("path = \"{escaped}\"\n").as_bytes());
    assert_scan_fails(&c.run(), "3", "README.txt");
    // A home directory path in JSON, with escaped slashes.
    let c = Case::new();
    let json = ["", "home", "runner"].join("\\/");
    c.put("README.txt", format!("{{\"p\": \"{json}\"}}\n").as_bytes());
    assert_scan_fails(&c.run(), "3", "README.txt");
    // A macOS user directory with doubled slashes.
    let c = Case::new();
    let doubled = ["", "Users", "someone"].join("//");
    c.put("README.txt", format!("p {doubled}\n").as_bytes());
    assert_scan_fails(&c.run(), "3", "README.txt");
    // UTF-16LE in a PE from the helper, at an odd offset: check 3 ...
    let c = Case::new();
    c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
    let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
    assert_scan_passes(&c.run());
    pe.push(1);
    let at = pe.len();
    pe.extend(utf16le(&home_path()));
    c.put("bin/cirka.exe", &pe);
    let out = c.run();
    assert_scan_fails(&out, "3", "bin/cirka.exe");
    assert!(
        out.stdout.contains(&format!("(UTF-16LE) at offset {at}")),
        "{}",
        out.stdout
    );
    // ... and check 5.
    for (name, secret) in secrets() {
        let c = Case::new();
        c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
        let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
        pe.extend(utf16le(&secret));
        c.put("bin/cirka.exe", &pe);
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 5 bin/cirka.exe: ")),
            "{name}:\n{}",
            out.stdout
        );
        assert_never_printed(&out);
    }
    // Short runs (fewer than 4 characters) are not strings.
    let c = Case::new();
    c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
    let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
    pe.extend(utf16le("/ho"));
    c.put("bin/cirka.exe", &pe);
    assert_scan_passes(&c.run());
}

#[test]
fn scan_applies_the_three_cases_of_the_ssh_form() {
    let at = |login: &str, host: &str| [login, host].join("@");
    let refused = [
        // (a) followed by : and a character (scp, rsync, git).
        ("scp", format!("scp f {}:dir/x\n", at("deploy", "mac"))),
        (
            "git",
            format!("{}:org/repo.git\n", at("git", "example.com")),
        ),
        // (b) later on the same line than ssh, sftp, rsync, ssh://.
        ("ssh", format!("ssh -p 22 {}\n", at("deploy", "build1"))),
        (
            "sftp",
            format!("sftp {}\n", at("deploy", "files.example.com")),
        ),
        ("rsync", format!("rsync -a x {}\n", at("deploy", "build1"))),
        ("url", format!("ssh://{}/x\n", at("deploy", "build1"))),
        // (c) a standalone login@host without a dot.
        ("token", format!("go to {}\n", at("deploy", "mac"))),
        ("quoted", format!("host = \"{}\"\n", at("deploy", "mac"))),
        ("call", format!("({}, x)\n", at("deploy", "mac"))),
    ];
    for (name, text) in &refused {
        let c = Case::new();
        c.put("README.txt", text.as_bytes());
        let out = c.run();
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 3 README.txt: ssh user@host form at offset ")),
            "{name}:\n{}",
            out.stdout
        );
        assert_scan_fails(&out, "3", "README.txt");
    }
    let passed = [
        // An email with a dotted domain, outside (a) and (b).
        ("email", format!("write to {}.\n", at("me", "example.com"))),
        (
            "email line",
            format!("{} wrote it\n", at("me", "example.com")),
        ),
        // Not lower-case: a code pattern.
        ("pattern", format!("f ({} x) = x\n", at("t", "Leaf"))),
        ("pattern token", format!("{} x\n", at("t", "Leaf"))),
        // ssh is on another line; the word is part of another word.
        ("other line", format!("ssh\n{}\n", at("me", "example.com"))),
        ("other word", format!("sshd {}\n", at("me", "example.com"))),
        // A version after the @.
        ("version", format!("{}\n", at("z3", "4.8.16"))),
    ];
    for (name, text) in &passed {
        let c = Case::new();
        c.put("README.txt", text.as_bytes());
        let out = c.run();
        assert!(
            !out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 3 README.txt")),
            "{name}:\n{}",
            out.stdout
        );
    }
    // More than 200 bytes after the word: (b) does not reach it.
    let c = Case::new();
    let far = format!("ssh {} {}\n", "x".repeat(250), at("me", "example.com"));
    c.put("README.txt", far.as_bytes());
    assert_scan_passes(&c.run());
}

#[test]
fn scan_reads_an_ipv4_address_with_leading_zeros() {
    let c = Case::new();
    let zeros = ["010", "0", "0", "007"].join(".");
    c.put("README.txt", format!("host {zeros} up\n").as_bytes());
    assert_scan_fails(&c.run(), "3", "README.txt");
    // Not inside a longer run of digits and dots, and not above 255.
    let c = Case::new();
    let longer = ["010", "0", "0", "007", "5"].join(".");
    let big = ["0256", "1", "1", "1"].join(".");
    c.put("README.txt", format!("v {longer} {big}\n").as_bytes());
    assert_scan_passes(&c.run());
}

#[test]
fn scan_reads_the_long_names_of_an_archive() {
    // A GNU `/N` name without a `//` table, and an offset past the table.
    let c = Case::new();
    c.put("lib/u.lib", &ar_raw(&[("/0", b"o")]));
    let out = c.run();
    assert_scan_fails(&out, "4d", "lib/u.lib");
    assert!(
        out.stdout.contains("unreadable member name"),
        "{}",
        out.stdout
    );
    let c = Case::new();
    let table = format!("{CRT_OBJ}/\n");
    c.put(
        "lib/u.lib",
        &ar_raw(&[("//", table.as_bytes()), ("/999", b"o")]),
    );
    let out = c.run();
    assert_scan_fails(&out, "4d", "lib/u.lib");
    assert!(
        out.stdout.contains("unreadable member name"),
        "{}",
        out.stdout
    );
    // llvm-lib writes NUL-ended names: the CRT object is found.
    let c = Case::new();
    let table = format!("{CRT_OBJ}\0plain.obj\0");
    let second = format!("/{}", CRT_OBJ.len() + 1);
    c.put(
        "lib/u.lib",
        &ar_raw(&[("//", table.as_bytes()), (second.as_str(), b"o")]),
    );
    assert_scan_passes(&c.run());
    c.put(
        "lib/u.lib",
        &ar_raw(&[("//", table.as_bytes()), ("/0", b"o")]),
    );
    assert_scan_fails(&c.run(), "4d", "lib/u.lib");
    // The same, with the GNU `/` and a newline as the end.
    let c = Case::new();
    let table = format!("plain.obj/\n{CRT_OBJ}/\n");
    c.put(
        "lib/u.lib",
        &ar_raw(&[("//", table.as_bytes()), ("/11", b"o")]),
    );
    assert_scan_fails(&c.run(), "4d", "lib/u.lib");
    // A name that starts with `/` is a special member or `/<offset>`; any
    // other is unreadable. The special members pass.
    let c = Case::new();
    c.put("lib/u.lib", &ar_raw(&[("/foo", b"o")]));
    let out = c.run();
    assert_scan_fails(&out, "4d", "lib/u.lib");
    assert!(
        out.stdout.contains("unreadable member name"),
        "{}",
        out.stdout
    );
    let c = Case::new();
    c.put(
        "lib/u.lib",
        &ar_raw(&[
            ("/", b"s"),
            ("/SYM64/", b"s"),
            ("/<ECSYMBOLS>/", b"s"),
            ("/<HYBRIDMAP>/", b"s"),
            ("plain.o/", b"o"),
        ]),
    );
    assert_scan_passes(&c.run());
}

#[test]
fn scan_reads_an_archive_by_its_magic_and_refuses_a_thin_one() {
    // Whatever the name: a Rust `.rlib`, a file without an extension.
    let table = format!("{CRT_OBJ}/\n");
    let crt = ar_raw(&[("//", table.as_bytes()), ("/0", b"o")]);
    for rel in ["lib/libx.rlib", "lib/libx", "bin/tool"] {
        let c = Case::new();
        c.put(rel, &crt);
        assert_scan_fails(&c.run(), "4d", rel);
    }
    // The copyright string in a member of such a file.
    let c = Case::new();
    c.put(
        "lib/libx.rlib",
        &ar_raw(&[("x.o", ms_copyright().as_bytes())]),
    );
    assert_scan_fails(&c.run(), "4d", "lib/libx.rlib");
    // A thin archive: its members are not in the file.
    for rel in ["lib/t.a", "lib/t.lib", "lib/t.bin"] {
        let c = Case::new();
        c.put(
            rel,
            b"!<thin>\n/               0           0     0     644     0         `\n",
        );
        let out = c.run();
        assert_scan_fails(&out, "4d", rel);
        assert!(
            out.stdout
                .contains("thin archive: its members are not in the file"),
            "{}",
            out.stdout
        );
    }
}

#[test]
fn scan_finds_the_short_forms_of_the_microsoft_copyright_in_a_pe() {
    let name = ["Micro", "soft"].concat();
    let forms = [
        format!("(c) {name}"),
        format!("(C) {}", name.to_uppercase()),
        format!("\u{a9} {name}"),
        format!("\u{a9}{}", name.to_lowercase()),
    ];
    for form in &forms {
        for (enc, bytes) in [
            ("utf-8", form.as_bytes().to_vec()),
            ("utf-16le", utf16le(form)),
        ] {
            let c = Case::new();
            c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
            let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
            pe.extend_from_slice(&bytes);
            c.put("bin/cirka.exe", &pe);
            let out = c.run();
            assert!(
                out.stdout
                    .lines()
                    .any(|l| l.starts_with("FAIL 4d bin/cirka.exe: PE: Microsoft copyright")),
                "{enc}:\n{}",
                out.stdout
            );
        }
    }
    // The name alone is not a copyright string.
    let c = Case::new();
    c.pe("bin/cirka.exe", &["KERNEL32.dll"]);
    let mut pe = std::fs::read(c.path("bin/cirka.exe")).unwrap();
    pe.extend_from_slice(format!("built for {name} systems").as_bytes());
    c.put("bin/cirka.exe", &pe);
    assert_scan_passes(&c.run());
}

// ---- FEAT-0347 R7b1: binaries, the sections of the lists and the z3 allowances ----

/// The line of the report that names the rule for binaries (check 3).
const BINARY_NOTE: &str =
    "note 3: binaries (ELF, Mach-O, PE, ar) are searched for the ssh form's case (b) only";

/// A case-(a) shape of the ssh form as our binaries hold it (an Objective-C type
/// encoding) and a case-(c) shape, between zero bytes, built from pieces.
fn binary_ssh_shapes() -> Vec<u8> {
    let a = ["v24", "0:8", "16"].join("@");
    let c = ["deploy", "mac"].join("@");
    format!("\0{a}\0 {c} \0").into_bytes()
}

/// The words of the ssh form's label in the report, joined by the sign that
/// a line of ours may not hold whole.
fn ssh_label_parts() -> String {
    ["user", "host"].join("@")
}

/// A thin Mach-O with a plausible header (`big`: big-endian numbers, `wide`: 64
/// bit): one load command of 8 bytes that fits in the file, then `tail`.
fn macho_thin(big: bool, wide: bool, tail: &[u8]) -> Vec<u8> {
    let magic: [u8; 4] = match (big, wide) {
        (true, false) => [0xfe, 0xed, 0xfa, 0xce],
        (true, true) => [0xfe, 0xed, 0xfa, 0xcf],
        (false, false) => [0xce, 0xfa, 0xed, 0xfe],
        (false, true) => [0xcf, 0xfa, 0xed, 0xfe],
    };
    let word = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut v = magic.to_vec();
    // cputype, cpusubtype, filetype, ncmds, sizeofcmds, flags, (reserved)
    for n in [7u32, 3, 2, 1, 8, 0] {
        v.extend(word(n));
    }
    if wide {
        v.extend(word(0));
    }
    v.extend([0u8; 8]);
    v.extend_from_slice(tail);
    v
}

/// A fat Mach-O (32 bit, big-endian) that says it has `n_arch` slices; with
/// one, its slice is `tail`, inside the file.
fn macho_fat(n_arch: u32, tail: &[u8]) -> Vec<u8> {
    let mut v = vec![0xca, 0xfe, 0xba, 0xbe];
    v.extend(n_arch.to_be_bytes());
    // cputype, cpusubtype, offset (8 + 20), size, align
    for n in [7u32, 3, 28, tail.len() as u32, 0] {
        v.extend(n.to_be_bytes());
    }
    v.extend_from_slice(tail);
    v
}

/// A binary of one kind that check 3 knows by its first bytes at `rel`, with
/// `tail` at its end: `elf` and `pe` from the helper, the Mach-O kinds (thin, in
/// both byte orders and both widths, and fat, each with a plausible header),
/// and an `ar` archive whose one member is an ELF file with `tail` at its end.
fn put_binary(c: &Case, kind: &str, rel: &str, tail: &[u8]) {
    let mut bytes: Vec<u8> = match kind {
        "elf" => {
            c.elf(rel, &["GLIBC_2.2.5"]);
            std::fs::read(c.path(rel)).unwrap()
        }
        "pe" => {
            c.pe(rel, &["KERNEL32.dll"]);
            std::fs::read(c.path(rel)).unwrap()
        }
        "macho-be" => macho_thin(true, true, &[]),
        "macho-le" => macho_thin(false, true, &[]),
        "macho-be32" => macho_thin(true, false, &[]),
        "macho-le32" => macho_thin(false, false, &[]),
        "macho-fat" => macho_fat(1, b"slice of the fat file"),
        "ar" => {
            c.elf(rel, &["GLIBC_2.2.5"]);
            let elf = [std::fs::read(c.path(rel)).unwrap(), tail.to_vec()].concat();
            c.put(rel, &ar_raw(&[("x.o", elf.as_slice())]));
            return;
        }
        other => panic!("no binary kind {other}"),
    };
    bytes.extend_from_slice(tail);
    c.put(rel, &bytes);
}

/// A PE from the helper that imports `dlls`, with `tail` at its end.
fn put_pe(c: &Case, rel: &str, dlls: &[&str], tail: &[u8]) {
    c.pe(rel, dlls);
    let mut pe = std::fs::read(c.path(rel)).unwrap();
    pe.extend_from_slice(tail);
    c.put(rel, &pe);
}

/// `text` as UTF-16LE between two zero code units.
fn wide_between_zeros(text: &str) -> Vec<u8> {
    [vec![0u8, 0], utf16le(text), vec![0u8, 0]].concat()
}

#[test]
fn scan_searches_binaries_for_the_ssh_forms_case_b_only() {
    for kind in [
        "elf",
        "macho-be",
        "macho-le",
        "macho-be32",
        "macho-le32",
        "macho-fat",
        "pe",
        "ar",
    ] {
        // Cases (a) and (c) in a binary pass, and the report names the rule.
        let c = Case::new();
        put_binary(&c, kind, "bin/tool", &binary_ssh_shapes());
        let out = c.run();
        assert_scan_passes(&out);
        assert!(
            out.stdout.lines().any(|l| l == BINARY_NOTE),
            "{kind}:\n{}",
            out.stdout
        );
        // Case (b) fails, with the label of the ssh form.
        let c = Case::new();
        let b = format!("\0{}\0", ssh_form_without_a_dot());
        put_binary(&c, kind, "bin/tool", b.as_bytes());
        let out = c.run();
        assert_scan_fails(&out, "3", "bin/tool");
        assert!(
            out.stdout
                .lines()
                .any(|l| l.starts_with("FAIL 3 bin/tool: ssh user@host form at offset ")),
            "{kind}:\n{}",
            out.stdout
        );
        assert!(
            out.stdout.lines().any(|l| l == BINARY_NOTE),
            "{kind}:\n{}",
            out.stdout
        );
        // The other forms still apply: a home directory path fails.
        let c = Case::new();
        let h = format!("\0{}\0", home_path());
        put_binary(&c, kind, "bin/tool", h.as_bytes());
        assert_scan_fails(&c.run(), "3", "bin/tool");
    }
    // The same shapes in a text file fail: it keeps all three cases.
    let c = Case::new();
    c.put("lib/notes.txt", &binary_ssh_shapes());
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/notes.txt");
    assert!(
        out.stdout
            .contains("FAIL 3 lib/notes.txt: ssh user@host form at offset "),
        "{}",
        out.stdout
    );
    // The UTF-16LE strings of a PE: case (a) passes, case (b) fails.
    let c = Case::new();
    let a = ["v24", "0:8", "16"].join("@");
    put_binary(&c, "pe", "bin/tool.exe", &wide_between_zeros(&a));
    assert_scan_passes(&c.run());
    let c = Case::new();
    put_binary(
        &c,
        "pe",
        "bin/tool.exe",
        &wide_between_zeros(&ssh_form_without_a_dot()),
    );
    let out = c.run();
    assert_scan_fails(&out, "3", "bin/tool.exe");
    assert!(
        out.stdout
            .contains("FAIL 3 bin/tool.exe: ssh user@host form (UTF-16LE) at offset "),
        "{}",
        out.stdout
    );
}

#[test]
fn scan_takes_a_file_with_a_mach_o_magic_and_no_plausible_header_for_text() {
    let shapes = binary_ssh_shapes();
    let fails_as_text = |name: &str, bytes: &[u8]| {
        let c = Case::new();
        c.put("bin/tool", bytes);
        let out = c.run();
        assert_scan_fails(&out, "3", "bin/tool");
        let want = format!("FAIL 3 bin/tool: ssh {} form at offset ", ssh_label_parts());
        assert!(out.stdout.contains(&want), "{name}:\n{}", out.stdout);
    };
    // A file that starts with any of the eight magics and holds a case (a) line
    // is a text file: all three cases apply.
    let magics: [[u8; 4]; 8] = [
        [0xfe, 0xed, 0xfa, 0xce],
        [0xfe, 0xed, 0xfa, 0xcf],
        [0xce, 0xfa, 0xed, 0xfe],
        [0xcf, 0xfa, 0xed, 0xfe],
        [0xca, 0xfe, 0xba, 0xbe],
        [0xca, 0xfe, 0xba, 0xbf],
        [0xbe, 0xba, 0xfe, 0xca],
        [0xbf, 0xba, 0xfe, 0xca],
    ];
    for magic in magics {
        fails_as_text(
            "a magic and nothing else",
            &[magic.to_vec(), b"\n".to_vec(), shapes.clone()].concat(),
        );
    }
    // A Java class file starts with the fat magic; its version (52) stands where
    // a fat file has its number of slices.
    let java = [vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52], shapes.clone()].concat();
    fails_as_text("a class file", &java);
    // A fat header that says 52 slices, or none.
    fails_as_text("52 slices", &macho_fat(52, &shapes));
    fails_as_text("no slice", &macho_fat(0, &shapes));
    // A thin header without a load command, or with commands that do not fit.
    let mut none = macho_thin(false, true, &shapes);
    none[16..20].copy_from_slice(&0u32.to_le_bytes());
    fails_as_text("no load command", &none);
    let mut cmds = macho_thin(false, true, &shapes);
    cmds[20..24].copy_from_slice(&1_000_000u32.to_le_bytes());
    fails_as_text("commands that do not fit", &cmds);
    // A fat file whose slice runs past the end of the file.
    let mut past = macho_fat(1, &shapes);
    past[16..20].copy_from_slice(&1_000_000u32.to_be_bytes());
    fails_as_text("a slice past the end", &past);
    // A plausible thin Mach-O and a plausible fat one holding case (a) pass.
    for bytes in [
        macho_thin(true, true, &shapes),
        macho_thin(false, false, &shapes),
        macho_fat(1, &shapes),
    ] {
        let c = Case::new();
        c.put("bin/tool", &bytes);
        assert_scan_passes(&c.run());
    }
}

#[test]
fn scan_gives_each_text_member_of_an_ar_the_full_ssh_form() {
    let shapes = binary_ssh_shapes();
    let with = |head: &[u8]| [head.to_vec(), vec![0u8; 16], shapes.clone()].concat();
    // A member that is an ELF file, a COFF object (x86-64, x86, ARM64, ARM64EC
    // and ARM), a short import object or LLVM bitcode (plain and wrapped) is a
    // binary: cases (a) and (c) pass in it.
    let binaries = [
        with(b"\x7fELF"),
        with(&[0x64, 0x86]),
        with(&[0x4c, 0x01]),
        with(&[0x64, 0xaa]),
        with(&[0x41, 0xa6]),
        with(&[0xc4, 0x01]),
        with(&[0, 0, 0xff, 0xff]),
        with(b"BC\xc0\xde"),
        with(&[0xde, 0xc0, 0x17, 0x0b]),
        macho_thin(false, true, &shapes),
    ];
    for member in &binaries {
        let c = Case::new();
        c.put("lib/libx.a", &ar_raw(&[("x.o", member.as_slice())]));
        assert_scan_passes(&c.run());
    }
    // The symbol tables and the long-name table are binary members too, in the
    // GNU form and in the BSD form (a long name in the payload).
    let bsd = [b"__.SYMDEF\0\0\0".to_vec(), shapes.clone()].concat();
    let c = Case::new();
    c.put(
        "lib/libx.a",
        &ar_raw(&[
            ("/", shapes.as_slice()),
            ("#1/12", bsd.as_slice()),
            ("x.o", binaries[0].as_slice()),
        ]),
    );
    assert_scan_passes(&c.run());
    // The other symbol tables are binary members too: the GNU `/SYM64/`, and
    // the BSD `__.SYMDEF SORTED`, `__.SYMDEF_64` and `__.SYMDEF_64 SORTED`
    // (each alone, with its name padded with zero bytes to a multiple of 4).
    let bsd_tables: Vec<(String, Vec<u8>)> =
        ["__.SYMDEF SORTED", "__.SYMDEF_64", "__.SYMDEF_64 SORTED"]
            .iter()
            .map(|name| {
                let width = name.len().div_ceil(4) * 4;
                let mut payload = name.as_bytes().to_vec();
                payload.resize(width, 0);
                payload.extend_from_slice(&shapes);
                (format!("#1/{width}"), payload)
            })
            .collect();
    let mut tables: Vec<(&str, &[u8])> = vec![("/SYM64/", shapes.as_slice())];
    tables.extend(bsd_tables.iter().map(|(n, p)| (n.as_str(), p.as_slice())));
    for table in &tables {
        let c = Case::new();
        c.put(
            "lib/libx.a",
            &ar_raw(&[*table, ("x.o", binaries[0].as_slice())]),
        );
        assert_scan_passes(&c.run());
    }
    // A name that is none of the tables is a text member.
    let c = Case::new();
    c.put(
        "lib/libx.a",
        &ar_raw(&[("__.SYMDEF_32", shapes.as_slice())]),
    );
    assert_scan_fails(&c.run(), "3", "lib/libx.a");
    // Any other member is text: the same bytes fail once, naming the member by
    // its number and never printing the text.
    let text = [b"a text member\n".to_vec(), shapes.clone()].concat();
    let c = Case::new();
    c.put(
        "lib/libx.a",
        &ar_raw(&[("x.o", binaries[0].as_slice()), ("y.o", text.as_slice())]),
    );
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/libx.a");
    let fails = fail_lines(&out);
    assert_eq!(fails.len(), 1, "{}", out.stdout);
    let want = format!(
        "FAIL 3 lib/libx.a: archive member 2: ssh {} form at offset ",
        ssh_label_parts()
    );
    assert!(fails[0].starts_with(&want), "{}", fails[0]);
    assert!(!out.stdout.contains("deploy"), "{}", out.stdout);
    // A case (b) shape in a text member fails too.
    let b = format!("a text member\n{}\n", ssh_form_without_a_dot());
    let c = Case::new();
    c.put("lib/libx.a", &ar_raw(&[("y.o", b.as_bytes())]));
    assert_scan_fails(&c.run(), "3", "lib/libx.a");
    // An examples file is exempt from the ssh form, members included.
    let c = Case::new();
    c.put(
        "share/examples/libx.a",
        &ar_raw(&[("y.o", text.as_slice())]),
    );
    assert_scan_passes(&c.run());
}

#[test]
fn scan_uses_only_the_section_of_its_kind_in_the_external_list() {
    let body = format!("built in {}\n", home_path());
    let h = sha256(body.as_bytes());
    // A section of another kind is not used: linux reads the file as ours.
    let mut c = Case::new();
    c.put("libexec/llvm/bin/clang", body.as_bytes());
    c.external = format!("[linux]\n[windows]\n{h}  libexec/llvm/bin/clang\n[macos]\n");
    assert_scan_fails(&c.run(), "3", "libexec/llvm/bin/clang");
    c.kind = "windows";
    assert_scan_passes(&c.run());
    // One path with two hashes in two sections: each kind with its own file.
    let other = format!("built for macOS in {}\n", home_path());
    let mut c = Case::new();
    c.external = format!(
        "[linux]\n{h}  libexec/llvm/bin/clang\n[windows]\n[macos]\n{}  libexec/llvm/bin/clang\n",
        sha256(other.as_bytes())
    );
    c.put("libexec/llvm/bin/clang", body.as_bytes());
    assert_scan_passes(&c.run());
    c.kind = "macos";
    let out = c.run();
    assert_scan_fails(&out, "3", "libexec/llvm/bin/clang");
    assert!(
        out.stdout
            .lines()
            .any(|l| l == "FAIL 3 libexec/llvm/bin/clang: the hash differs from the external list"),
        "{}",
        out.stdout
    );
    c.put("libexec/llvm/bin/clang", other.as_bytes());
    assert_scan_passes(&c.run());
    // A listed path that is missing, a link or a directory fails, named.
    let mut c = Case::new();
    c.external = in_sections(&format!("{h}  lib/absent.so\n"));
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/absent.so");
    assert!(
        out.stdout
            .lines()
            .any(|l| l == "FAIL 3 lib/absent.so: listed in the external list but not in the tree"),
        "{}",
        out.stdout
    );
    let mut c = Case::new();
    c.symlink("lib/link.so", "../README.txt");
    c.external = in_sections(&format!("{h}  lib/link.so\n"));
    let out = c.run();
    assert!(
        out.stdout
            .lines()
            .any(|l| l == "FAIL 3 lib/link.so: listed in the external list but not a regular file"),
        "{}",
        out.stdout
    );
    assert_scan_fails(&out, "3", "lib/link.so");
    let mut c = Case::new();
    c.put("lib/adir/x.txt", b"x\n");
    c.external = in_sections(&format!("{h}  lib/adir\n"));
    let out = c.run();
    assert!(
        out.stdout
            .lines()
            .any(|l| l == "FAIL 3 lib/adir: listed in the external list but not a regular file"),
        "{}",
        out.stdout
    );
    assert_scan_fails(&out, "3", "lib/adir");
    // Usage errors (exit 2): no section for the kind, a line before the first
    // section, an unknown section, a section given twice, a path listed twice
    // in one section.
    for (name, text) in [
        (
            "no section for the kind",
            "[windows]\n[macos]\n".to_string(),
        ),
        (
            "a line before the first section",
            format!("{h}  lib/x\n[linux]\n"),
        ),
        ("an unknown section", "[linux]\n[bsd]\n".to_string()),
        ("a section given twice", "[linux]\n[linux]\n".to_string()),
        (
            "a path listed twice",
            format!("[linux]\n{h}  lib/x\n{h}  lib/x\n"),
        ),
    ] {
        let mut c = Case::new();
        c.external = text;
        let out = c.run();
        assert_eq!(out.code, 2, "{name}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{name}: {}", out.stdout);
        assert!(
            out.stderr.starts_with("dist-scan: --external"),
            "{name}: {}",
            out.stderr
        );
    }
}

#[test]
fn scan_uses_only_the_section_of_its_kind_in_the_licence_list() {
    let mut c = Case::new();
    c.licences =
        "[linux]\ncirka/LICENSE\n[windows]\ncirka/NOTICE\n[macos]\ncirka/LICENSE\n".to_string();
    assert_scan_passes(&c.run());
    c.kind = "windows";
    let out = c.run();
    assert_scan_fails(&out, "6", "share/licenses/cirka/NOTICE");
    assert_eq!(six_lines(&out).len(), 1, "{}", out.stdout);
    c.kind = "macos";
    assert_scan_passes(&c.run());
    // No section for the kind, and an empty section of an archive kind, are
    // exit 2; a section of light (or full) may be empty.
    let mut c = Case::new();
    c.light();
    c.licences = "[linux]\ncirka/LICENSE\n".to_string();
    let out = c.run();
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("--licences has no section for --kind light"),
        "{}",
        out.stderr
    );
    c.licences = "[linux]\ncirka/LICENSE\n[light]\n".to_string();
    assert_scan_passes(&c.run());
    let mut c = Case::new();
    c.licences = "[linux]\ncirka/LICENSE\n[windows]\n".to_string();
    let out = c.run();
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("the section [windows] lists no licence text"),
        "{}",
        out.stderr
    );
}

/// The pinned z3 version followed by `.0` (z3's version text) or by another
/// last number, built at run time: our pre-push scan stops on four
/// dot-separated numbers in the lines we add.
fn z3_version_text(version: &str, last: &str) -> String {
    [version, last].join(".")
}

/// z3's texts, which check 6 asks for when libexec/ holds a z3 (and the patch
/// note with libexec/z3.exe only).
fn z3_texts(c: &Case, exe: bool) {
    c.put("share/licenses/z3/LICENSE.txt", b"z3's licence\n");
    if exe {
        c.put("share/licenses/z3/PATCHES.txt", b"the replacements\n");
    }
}

fn assert_note(out: &Out, line: &str) {
    assert!(
        out.stdout.lines().any(|l| l == line),
        "no `{line}` in:\n{}",
        out.stdout
    );
}

#[test]
fn scan_allows_the_pinned_z3_version_text_in_the_z3_binaries_only() {
    let text = z3_version_text(Z3_VERSION, "0");
    let twice = format!("\0Z3 version {text}\0{text}\0");
    // libexec/z3 with the text twice (the two slices of the universal z3) passes;
    // the note counts the matches and never holds the text.
    let c = Case::new();
    z3_texts(&c, false);
    put_binary(&c, "elf", "libexec/z3", twice.as_bytes());
    let out = c.run();
    assert_scan_passes(&out);
    assert_note(
        &out,
        "note 3 libexec/z3: 2 IPv4-form matches are z3's pinned version text (allowed)",
    );
    assert!(!out.stdout.contains(&text), "{}", out.stdout);
    // Another IPv4-form text beside it fails, once, naming the file.
    let c = Case::new();
    z3_texts(&c, false);
    put_binary(
        &c,
        "elf",
        "libexec/z3",
        format!("{twice}{}\0", ipv4()).as_bytes(),
    );
    let out = c.run();
    assert_scan_fails(&out, "3", "libexec/z3");
    let fails = fail_lines(&out);
    assert_eq!(fails.len(), 1, "{}", out.stdout);
    assert!(
        fails[0].starts_with("FAIL 3 libexec/z3: IPv4 address at offset "),
        "{}",
        fails[0]
    );
    // The same text in another file fails.
    let c = Case::new();
    put_binary(&c, "elf", "bin/tool", twice.as_bytes());
    assert_scan_fails(&c.run(), "3", "bin/tool");
    // With another pinned version (--z3-version), the text fails.
    let mut c = Case::new();
    z3_texts(&c, false);
    put_binary(&c, "elf", "libexec/z3", twice.as_bytes());
    c.z3_version = Some("4.8.17".to_string());
    assert_scan_fails(&c.run(), "3", "libexec/z3");
    // A text that differs in one number fails.
    let c = Case::new();
    z3_texts(&c, false);
    let near = format!("\0{}\0", z3_version_text(Z3_VERSION, "1"));
    put_binary(&c, "elf", "libexec/z3", near.as_bytes());
    assert_scan_fails(&c.run(), "3", "libexec/z3");
    // libexec/z3.exe: the text as UTF-16LE in a PE passes.
    let mut c = Case::new();
    c.kind = "windows";
    z3_texts(&c, true);
    put_binary(&c, "pe", "libexec/z3.exe", &wide_between_zeros(&text));
    let out = c.run();
    assert_scan_passes(&out);
    assert_note(
        &out,
        "note 3 libexec/z3.exe: 1 IPv4-form match is z3's pinned version text (allowed)",
    );
    // A missing or malformed --z3-version is exit 2 for an archive kind ...
    for v in [None, Some("4.8"), Some(text.as_str()), Some("a.b.c")] {
        let mut c = Case::new();
        c.z3_version = v.map(str::to_string);
        let out = c.run();
        assert_eq!(out.code, 2, "{v:?}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{v:?}: {}", out.stdout);
        assert!(
            out.stderr.starts_with("dist-scan: --z3-version "),
            "{v:?}: {}",
            out.stderr
        );
    }
    // ... and not needed for an image kind.
    let mut c = Case::new();
    c.light();
    c.z3_version = None;
    assert_scan_passes(&c.run());
}

/// z3's shell banner (src/shell/main.cpp line 78 of the pinned source) with the
/// given second year and opening, built from pieces as the scan builds it.
fn z3_banner(year: &str, open: &str) -> String {
    [
        open,
        " Copyright 2006-",
        year,
        " ",
        "Micro",
        "soft",
        " Corp.",
    ]
    .concat()
}

#[test]
fn scan_allows_z3s_own_banner_in_libexec_z3_exe_only() {
    let banner = z3_banner("2016", "(C)");
    let with = |text: &str| format!("\0]. {text}\n\0").into_bytes();
    // The banner in libexec/z3.exe passes check 4d, and the note says so.
    let mut c = Case::new();
    c.kind = "windows";
    z3_texts(&c, true);
    put_pe(&c, "libexec/z3.exe", &["KERNEL32.dll"], &with(&banner));
    let out = c.run();
    assert_scan_passes(&out);
    assert_note(
        &out,
        "note 4d libexec/z3.exe: 1 Microsoft copyright match is z3's own banner (allowed)",
    );
    assert!(!out.stdout.contains("Copyright"), "{}", out.stdout);
    // A second, different copyright string fails, once.
    let mut c = Case::new();
    c.kind = "windows";
    z3_texts(&c, true);
    let tail = [with(&banner), with(&ms_copyright())].concat();
    put_pe(&c, "libexec/z3.exe", &["KERNEL32.dll"], &tail);
    let out = c.run();
    assert_scan_fails(&out, "4d", "libexec/z3.exe");
    assert_eq!(fail_lines(&out).len(), 1, "{}", out.stdout);
    // The banner in another PE fails.
    let mut c = Case::new();
    c.kind = "windows";
    put_pe(&c, "bin/tool.exe", &["KERNEL32.dll"], &with(&banner));
    assert_scan_fails(&c.run(), "4d", "bin/tool.exe");
    // The banner is one string: a zero byte, a newline or the end of the file
    // after it passes.
    for tail in [
        format!("\0]. {banner}\0").into_bytes(),
        format!("\0]. {banner}").into_bytes(),
    ] {
        let mut c = Case::new();
        c.kind = "windows";
        z3_texts(&c, true);
        put_pe(&c, "libexec/z3.exe", &["KERNEL32.dll"], &tail);
        assert_scan_passes(&c.run());
    }
    // A banner that differs in one character fails, and so does one that is
    // followed by anything else (`x`, a space); so does the banner as UTF-16LE
    // (the allowance is for the exact ASCII bytes).
    for tail in [
        with(&z3_banner("2017", "(C)")),
        with(&z3_banner("2016", "(c)")),
        format!("\0]. {banner}x\0").into_bytes(),
        format!("\0]. {banner} \0").into_bytes(),
        wide_between_zeros(&banner),
    ] {
        let mut c = Case::new();
        c.kind = "windows";
        z3_texts(&c, true);
        put_pe(&c, "libexec/z3.exe", &["KERNEL32.dll"], &tail);
        let out = c.run();
        assert_scan_fails(&out, "4d", "libexec/z3.exe");
        assert!(!out.stdout.contains("Copyright"), "{}", out.stdout);
    }
    // The rest of 4d still applies: an import of VCRUNTIME140.dll fails.
    let mut c = Case::new();
    c.kind = "windows";
    z3_texts(&c, true);
    put_pe(
        &c,
        "libexec/z3.exe",
        &["KERNEL32.dll", "VCRUNTIME140.dll"],
        &with(&banner),
    );
    let out = c.run();
    assert_scan_fails(&out, "4d", "libexec/z3.exe");
    assert!(
        out.stdout
            .lines()
            .any(|l| l == "FAIL 4d libexec/z3.exe: PE imports VCRUNTIME*"),
        "{}",
        out.stdout
    );
}

/// The directory of the assertion strings of llvm-mingw's static libc++abi (the
/// upstream CI's work directory under the home of `user`), built from pieces.
fn llvm_mingw_src(user: &str) -> String {
    [
        "",
        "home",
        user,
        "work",
        "llvm-mingw",
        "llvm-mingw",
        "llvm-project",
        "libcxxabi",
        "src",
        "",
    ]
    .join("/")
}

/// C strings `<dir><name>` between zero bytes.
fn c_strings(dir: &str, names: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in names {
        out.extend_from_slice(format!("\0{dir}{n}\0").as_bytes());
    }
    out
}

/// A Windows tree with z3's texts and libexec/z3.exe holding `tail`.
fn z3_exe_case(tail: &[u8]) -> Case {
    let mut c = Case::new();
    c.kind = "windows";
    z3_texts(&c, true);
    put_pe(&c, "libexec/z3.exe", &["KERNEL32.dll"], tail);
    c
}

#[test]
fn scan_allows_file_names_in_llvm_mingws_build_directory_in_libexec_z3_exe_only() {
    let src = llvm_mingw_src("runner");
    let two = c_strings(&src, &["cxa_demangle.cpp", "private_typeinfo.cpp"]);
    // Two such strings in libexec/z3.exe pass, and the note counts them.
    let out = z3_exe_case(&two).run();
    assert_scan_passes(&out);
    assert_never_printed(&out);
    assert_note(
        &out,
        "note 3 libexec/z3.exe: 2 home-directory-path matches are file names in llvm-mingw's build directory (allowed)",
    );
    // A third string under another user's home directory fails, once, naming
    // the file.
    let other = ["", "home", "otheruser", "work"].join("/");
    let third = [two.clone(), format!("\0{other}\0").into_bytes()].concat();
    let out = z3_exe_case(&third).run();
    assert_scan_fails(&out, "3", "libexec/z3.exe");
    let fails = fail_lines(&out);
    assert_eq!(fails.len(), 1, "{}", out.stdout);
    assert!(
        fails[0].starts_with("FAIL 3 libexec/z3.exe: home directory path at offset "),
        "{}",
        fails[0]
    );
    // The same strings in another PE fail.
    let mut c = Case::new();
    c.kind = "windows";
    put_pe(&c, "bin/tool.exe", &["KERNEL32.dll"], &two);
    assert_scan_fails(&c.run(), "3", "bin/tool.exe");
    // Another user name, a deeper path after either directory, a name with
    // `..`, a name that is followed by a space or by anything but the zero byte
    // that ends the string, and a string that does not start right after a zero
    // byte (`/opt` in front) fail.
    let demangle = format!("{src}demangle/");
    for tail in [
        format!("\0{src}cxa_demangle.cpp x\0").into_bytes(),
        format!("\0{src}cxa_demangle.cpp\n\0").into_bytes(),
        format!("\0/opt{src}cxa_demangle.cpp\0").into_bytes(),
        format!("\0x{src}cxa_demangle.cpp\0").into_bytes(),
        format!(" {src}cxa_demangle.cpp\0").into_bytes(),
        c_strings(&llvm_mingw_src("runnerx"), &["cxa_demangle.cpp"]),
        c_strings(&src, &["x/y.cpp"]),
        c_strings(&demangle, &["sub/x.h"]),
        c_strings(&src, &["../x.cpp"]),
        c_strings(&src, &["a..b.cpp"]),
        c_strings(&src, &[".."]),
    ] {
        let out = z3_exe_case(&tail).run();
        assert_scan_fails(&out, "3", "libexec/z3.exe");
    }
    // A name that ends at the end of the file passes, for each of the two
    // directories.
    for tail in [
        format!("\0{src}cxa_demangle.cpp").into_bytes(),
        format!("\0{demangle}Utility.h").into_bytes(),
    ] {
        let out = z3_exe_case(&tail).run();
        assert_scan_passes(&out);
        assert_never_printed(&out);
    }
    // Both directories, with one name each, pass in the same file.
    let both = c_strings(&src, &["cxa_demangle.cpp", "demangle/Utility.h"]);
    let out = z3_exe_case(&both).run();
    assert_scan_passes(&out);
    assert_never_printed(&out);
    // The directory as UTF-16LE gets no allowance.
    let wide = wide_between_zeros(&format!("{src}cxa_demangle.cpp"));
    let out = z3_exe_case(&wide).run();
    assert_scan_fails(&out, "3", "libexec/z3.exe");
    assert!(
        out.stdout
            .contains("FAIL 3 libexec/z3.exe: home directory path (UTF-16LE) at offset "),
        "{}",
        out.stdout
    );
}

#[test]
fn the_cross_artifact_checker_still_passes_its_self_test() {
    // scripts/dist-scan.py loads scripts/check-cross-artifacts.py by path for
    // its PE and archive parsing, so the checker must stay importable.
    let out = python(
        "scripts/check-cross-artifacts.py",
        &root(),
        &["--self-test"],
    );
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
}

#[test]
fn the_scan_sources_hold_none_of_the_forms_they_look_for() {
    // Our pre-push scan rejects an added line that holds a home directory
    // path, a macOS or Windows user directory or four dot-separated numbers;
    // the scan and its tests build them from pieces.
    let home = ["", "home", ""].join("/");
    let mac = ["", "Users", ""].join("/");
    let win = [":", "Users", ""].join("\\");
    for rel in [
        "scripts/dist-scan.py",
        "scripts/dist-archive.py",
        "scripts/dist-archive.sh",
        "scripts/dist-scan-archives.sh",
        "scripts/dist-local-check.py",
        "dist/llvm-tools.txt",
        "tests/dist.rs",
        "tests/dist/make_inputs.py",
        "tests/dist/make_archive_inputs.py",
    ] {
        let text = read(rel);
        for (at, _) in text.match_indices(&home) {
            let next = text[at + home.len()..].chars().next();
            assert!(
                !next.is_some_and(|c| c.is_ascii_alphabetic()),
                "{rel} holds a home directory path"
            );
        }
        assert!(!text.contains(&mac), "{rel} holds a macOS user directory");
        assert!(!text.contains(&win), "{rel} holds a Windows user directory");
        for line in text.lines() {
            let runs = line.split(|c: char| !(c.is_ascii_digit() || c == '.'));
            for run in runs {
                let parts: Vec<&str> = run.split('.').collect();
                assert!(
                    !parts
                        .windows(4)
                        .any(|w| w.iter().all(|p| (1..=3).contains(&p.len()))),
                    "{rel} holds four dot-separated numbers: {line}"
                );
            }
        }
    }
}

// ---- scripts/dist-archive.sh (FEAT-0347, unit R5a) ----

const ARCHIVE_HELPER: &str = "tests/dist/make_archive_inputs.py";
const ARCHIVE_EPOCH: u64 = 1_700_000_000;
const ARCHIVE_VERSION: &str = "0.0.9";
const LINUX_PIN_FILE: &str = "llvm-mingw-20261215-ucrt-ubuntu-22.04-x86_64.tar.xz";
const WINDOWS_PIN_FILE: &str = "llvm-mingw-20261215-ucrt-x86_64.zip";
const MACOS_PIN_FILE: &str = "llvm-mingw-20261215-ucrt-macos-universal.tar.xz";
const SYSROOT_LIB: &str = "lib/cirka/sysroot/x86_64-w64-mingw32/lib";
const LLVM_BUILTINS: &str = "libexec/llvm/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a";
/// Where the Open SDK goes in the Linux and macOS archives (23 §8.2).
const SDK_BASE: &str = "lib/cirka/sysroot/macos/MacOSX11.3.sdk";
const SDK_PIN_FILE: &str = "MacOSX11.3-open-sdk-c5f472a.tar.xz";
const Z3_LINUX_ZIP: &str = "z3-4.8.16-x64-glibc-2.31.zip";
const Z3_X86_ZIP: &str = "z3-4.8.16-x64-osx-10.16.zip";
const Z3_ARM_ZIP: &str = "z3-4.8.16-arm64-osx-10.16.zip";

/// The 13 files of the sysroot's `lib/` (23 §4.5), typed here on purpose: the
/// layout script checks its own list, and the test compares the archives.
const SYSROOT_FILES: [&str; 13] = [
    "crt2.o",
    "crtbegin.o",
    "crtend.o",
    "libmingw32.a",
    "libmingwex.a",
    "libucrt.a",
    "libmoldname.a",
    "libkernel32.a",
    "libbcrypt.a",
    "libadvapi32.a",
    "libshell32.a",
    "libuser32.a",
    "libunwind.a",
];

/// (OS, the end of the archive's name, its extension), 23 §8.3.
const ARCHIVES: [(&str, &str, &str); 3] = [
    ("linux", "linux-x86_64", "tar.xz"),
    ("windows", "windows-x86_64", "zip"),
    ("macos", "macos-universal", "tar.xz"),
];

/// The names of the directories that `lib_roots()` of the driver returns.
fn lib_root_names() -> Vec<String> {
    let mut v: Vec<String> = cirka::lib_roots()
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

/// One part of `dist/llvm-tools.txt`.
#[derive(Default)]
struct ToolPart {
    tools: Vec<String>,
    libs: Vec<String>,
    links: Vec<(String, String)>,
    made_links: Vec<(String, String)>,
    builtins: Vec<String>,
}

/// `dist/llvm-tools.txt`, read by the rule of its header: one part per
/// `[host]`, one entry per line, comments and blank lines skipped.
fn tool_list() -> HashMap<String, ToolPart> {
    let mut parts: HashMap<String, ToolPart> = HashMap::new();
    let mut cur: Option<String> = None;
    for line in read("dist/llvm-tools.txt").lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        if w.is_empty() || w[0].starts_with('#') {
            continue;
        }
        if w[0].starts_with('[') {
            let name = w[0]
                .trim_start_matches('[')
                .trim_end_matches(']')
                .to_string();
            parts.insert(name.clone(), ToolPart::default());
            cur = Some(name);
            continue;
        }
        let part = parts.get_mut(cur.as_ref().expect("a part")).unwrap();
        match w[0] {
            "tool" => part.tools.push(w[1].to_string()),
            "lib" => part.libs.push(w[1].to_string()),
            "builtins" => part.builtins.push(w[1].to_string()),
            "link" => part.links.push((w[1].to_string(), w[2].to_string())),
            "made-link" => part.made_links.push((w[1].to_string(), w[2].to_string())),
            other => panic!("dist/llvm-tools.txt: unknown kind {other}"),
        }
    }
    parts
}

/// The strings of a list, as `&str` (a function, not a closure: the result
/// borrows from the argument).
fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn out_of(r: std::process::Output) -> Out {
    Out {
        code: r.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&r.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&r.stderr).into_owned(),
    }
}

fn archive_input(args: &[&str]) {
    let r = python(ARCHIVE_HELPER, &root(), args);
    assert_eq!(r.code, 0, "make_archive_inputs.py {args:?}: {}", r.stderr);
}

/// Fake products of the three OSes, three fake llvm-mingw archives in
/// `cache/` and the pins that describe them, in one temporary directory.
struct ArchiveCase {
    dir: Tmp,
}

impl ArchiveCase {
    fn new(name: &str) -> ArchiveCase {
        ArchiveCase::with_bad(name, None)
    }

    /// `bad` adds one unsafe member to the macOS archive (a tar kind) or to
    /// the Windows one (a `zip-` kind).
    fn with_bad(name: &str, bad: Option<&str>) -> ArchiveCase {
        let dir = fresh(name);
        let roots = lib_root_names().join(",");
        let products = dir.join("products");
        archive_input(&["products", products.to_str().unwrap(), &roots]);
        let list = root().join("dist/llvm-tools.txt");
        let removed = root().join("dist/mingw-w64-removed-members.txt");
        let mut args = vec![
            "llvm-mingw",
            dir.to_str().unwrap(),
            list.to_str().unwrap(),
            removed.to_str().unwrap(),
        ];
        if let Some(kind) = bad {
            args.push(kind);
        }
        archive_input(&args);
        ArchiveCase { dir }
    }

    fn products(&self) -> PathBuf {
        self.dir.join("products")
    }

    fn pin_path(&self, file: &str) -> PathBuf {
        self.dir.join("cache").join(file)
    }

    /// The script with the case's inputs, and the case's fake lipo when
    /// `lipo` is true.
    fn base(&self, out: &str, lipo: bool) -> Command {
        self.base_of(&root(), out, lipo)
    }

    /// The same with the script of another checkout (`repo_copy`).
    fn base_of(&self, repo: &Path, out: &str, lipo: bool) -> Command {
        let mut cmd = Command::new("bash");
        cmd.arg(repo.join("scripts/dist-archive.sh"))
            .arg("--products")
            .arg(self.products())
            .arg("--version")
            .arg(ARCHIVE_VERSION)
            .arg("--out")
            .arg(self.dir.join(out))
            .arg("--pins")
            .arg(self.dir.join("pins.toml"))
            .arg("--cache")
            .arg(self.dir.join("cache"))
            .arg("--open-sdk-files")
            .arg(self.dir.join("open-sdk.files.sha256"))
            .arg("--open-sdk-symlinks")
            .arg(self.dir.join("open-sdk.symlinks"));
        if lipo {
            cmd.arg("--lipo").arg(self.dir.join("lipo"));
        }
        cmd
    }

    /// Runs the script with the case's inputs; `extra` comes last, so that
    /// it overrides an option (the script takes the last one).
    fn command(&self, out: &str, offline: bool, epoch: bool, extra: &[&str]) -> Out {
        let mut cmd = self.base(out, true);
        if offline {
            cmd.arg("--offline");
        }
        if epoch {
            cmd.arg("--epoch").arg(ARCHIVE_EPOCH.to_string());
        }
        out_of(cmd.args(extra).current_dir(&*self.dir).output().unwrap())
    }

    fn run(&self, out: &str, extra: &[&str]) -> Out {
        self.command(out, true, true, extra)
    }

    /// A copy of what the script reads of this checkout (scripts/, dist/ and the
    /// two licence files), to change a text of it: the script reads its own
    /// checkout.
    fn repo_copy(&self) -> PathBuf {
        let repo = self.dir.join("repo");
        std::fs::create_dir(&repo).unwrap();
        for d in ["scripts", "dist", "LICENSE-MIT", "LICENSE-APACHE"] {
            let r = Command::new("cp")
                .arg("-r")
                .arg(root().join(d))
                .arg(&repo)
                .output()
                .unwrap();
            assert!(r.status.success(), "cp {d}");
        }
        // The copy never holds a cache of the interpreter.
        let _ = Command::new("find")
            .arg(&repo)
            .args([
                "-name",
                "__pycache__",
                "-prune",
                "-exec",
                "rm",
                "-r",
                "{}",
                "+",
            ])
            .output();
        repo
    }

    /// Runs the script of `repo` for the Linux archive and returns the
    /// stderr of a run that must fail with exit 1 and leave no output.
    fn fails_in(&self, repo: &Path) -> String {
        self.fails_in_os(repo, "linux")
    }

    /// The same for the archive of `os`.
    fn fails_in_os(&self, repo: &Path, os: &str) -> String {
        let mut cmd = self.base_of(repo, "out", true);
        cmd.arg("--offline")
            .arg("--epoch")
            .arg(ARCHIVE_EPOCH.to_string())
            .args(["--os", os]);
        let r = out_of(cmd.current_dir(&*self.dir).output().unwrap());
        assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
        assert!(
            !self.dir.join("out").exists(),
            "a failed run left its output"
        );
        r.stderr
    }

    fn run_ok(&self, out: &str, extra: &[&str]) -> PathBuf {
        let r = self.run(out, extra);
        assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
        self.dir.join(out)
    }

    fn pins_text(&self) -> String {
        std::fs::read_to_string(self.dir.join("pins.toml")).unwrap()
    }

    /// The stderr of a run that must fail with `code`, and the output
    /// directory that such a run does not leave.
    fn fails(&self, code: i32, extra: &[&str]) -> String {
        let r = self.run("out", extra);
        assert_eq!(code, r.code, "{extra:?}: {}{}", r.stdout, r.stderr);
        assert!(
            !self.dir.join("out").exists(),
            "{extra:?}: a failed run left its output directory"
        );
        r.stderr
    }
}

/// The relative paths that a product's `SHA256SUMS` lists.
fn product_rels(case: &ArchiveCase, os: &str) -> Vec<String> {
    let text = std::fs::read_to_string(case.products().join(os).join("SHA256SUMS")).unwrap();
    text.lines()
        .map(|l| l.split_once("  ").unwrap().1.to_string())
        .collect()
}

/// What an archive holds, by path below its top directory.
struct Listing {
    files: BTreeMap<String, (u32, String)>,
    links: BTreeMap<String, String>,
    dirs: BTreeSet<String>,
}

/// Reads an archive with the helper and checks what holds for every entry:
/// one top directory, entries sorted by name, owner and group 0, the epoch as
/// time, 0755 for directories and links, and every directory is the parent
/// of something.
fn read_archive(out: &Path, suffix: &str, ext: &str) -> Listing {
    let top = format!("cirka-{ARCHIVE_VERSION}-{suffix}");
    let path = out.join(format!("{top}.{ext}"));
    let r = python(ARCHIVE_HELPER, &root(), &["list", path.to_str().unwrap()]);
    assert_eq!(r.code, 0, "list {top}: {}", r.stderr);
    let prefix = format!("{top}/");
    let mut names: Vec<String> = Vec::new();
    let mut l = Listing {
        files: BTreeMap::new(),
        links: BTreeMap::new(),
        dirs: BTreeSet::new(),
    };
    for line in r.stdout.lines() {
        // TYPE MODE UID GID MTIME NAME LAST: a name may hold a space (the
        // licence texts of the Open SDK), the last field does not.
        let head: Vec<&str> = line.splitn(6, ' ').collect();
        assert_eq!(head.len(), 6, "{line}");
        let (name, last) = head[5].rsplit_once(' ').unwrap();
        let w = [head[0], head[1], head[2], head[3], head[4], name, last];
        let mode = u32::from_str_radix(w[1], 8).unwrap();
        let (uid, gid, mtime): (u32, u32, u64) = (
            w[2].parse().unwrap(),
            w[3].parse().unwrap(),
            w[4].parse().unwrap(),
        );
        assert_eq!((uid, gid, mtime), (0, 0, ARCHIVE_EPOCH), "{line}");
        names.push(w[5].to_string());
        let rel = if w[5] == top {
            ""
        } else {
            w[5].strip_prefix(prefix.as_str())
                .unwrap_or_else(|| panic!("{} is not below {top}", w[5]))
        };
        match w[0] {
            "d" => {
                assert_eq!(mode, 0o755, "{line}");
                l.dirs.insert(rel.to_string());
            }
            "l" => {
                assert_eq!(mode, 0o755, "{line}");
                l.links.insert(rel.to_string(), w[6].to_string());
            }
            "f" => {
                l.files.insert(rel.to_string(), (mode, w[6].to_string()));
            }
            k => panic!("unknown kind {k}"),
        }
    }
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "{top}: the entries are sorted by name");
    let mut want_dirs: BTreeSet<String> = BTreeSet::new();
    want_dirs.insert(String::new());
    for rel in l.files.keys().chain(l.links.keys()) {
        let parts: Vec<&str> = rel.split('/').collect();
        for i in 1..parts.len() {
            want_dirs.insert(parts[..i].join("/"));
        }
    }
    assert_eq!(l.dirs, want_dirs, "{top}: the directories");
    l
}

/// The regular files below `dir`, as (path below it, path on disk), sorted.
fn tree_files(dir: &Path) -> Vec<(String, PathBuf)> {
    fn go(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                go(base, &p, out);
            } else {
                assert!(p.is_file(), "{p:?}");
                let rel = p.strip_prefix(base).unwrap().to_str().unwrap().to_string();
                out.push((rel, p));
            }
        }
    }
    let mut out = Vec::new();
    go(dir, dir, &mut out);
    out.sort();
    out
}

/// The parts of LLVM whose LICENSE.TXT the archive of `os` holds (23 §8.4).
fn llvm_licence_parts(os: &str) -> &'static [&'static str] {
    match os {
        "linux" => &["llvm", "clang", "lld", "compiler-rt", "libunwind"],
        "windows" => &[
            "llvm",
            "clang",
            "lld",
            "compiler-rt",
            "libunwind",
            "libcxx",
            "libcxxabi",
        ],
        _ => &["llvm", "clang", "lld"],
    }
}

/// What the archive of `os` must hold (23 §8.2, §8.3): every file with its mode
/// and, for a file taken from a product or the repository, the file it
/// is a copy of; the links.
struct Expect {
    files: BTreeMap<String, (u32, Option<PathBuf>)>,
    links: BTreeMap<String, String>,
}

fn expected_tree(case: &ArchiveCase, os: &str) -> Expect {
    let parts = tool_list();
    let mut files: BTreeMap<String, (u32, Option<PathBuf>)> = BTreeMap::new();
    let mut links: BTreeMap<String, String> = BTreeMap::new();
    let exe = if os == "windows" {
        "bin/cirka.exe"
    } else {
        "bin/cirka"
    };
    for rel in product_rels(case, os) {
        let mode = if rel == exe { 0o755 } else { 0o644 };
        let src = case.products().join(os).join(&rel);
        files.insert(rel, (mode, Some(src)));
    }
    // The runtimes of the other OSes that the Linux archive holds.
    let foreign: &[(&str, &str)] = if os == "linux" {
        &[
            ("windows", "lib/cirka/rt/x86_64-pc-windows-msvc/"),
            ("macos", "lib/cirka/rt/"),
        ]
    } else {
        &[]
    };
    for &(other, prefix) in foreign {
        for rel in product_rels(case, other) {
            if rel.starts_with(prefix) {
                let src = case.products().join(other).join(&rel);
                files.insert(rel, (0o644, Some(src)));
            }
        }
    }
    let host = match os {
        "linux" => "linux-x86_64",
        "windows" => "windows-x86_64",
        _ => "macos-universal",
    };
    let part = &parts[host];
    for p in part.tools.iter().chain(part.libs.iter()) {
        files.insert(format!("libexec/llvm/{p}"), (0o755, None));
    }
    for p in &part.builtins {
        files.insert(format!("libexec/llvm/{p}"), (0o644, None));
    }
    for (p, t) in part.links.iter().chain(part.made_links.iter()) {
        links.insert(format!("libexec/llvm/{p}"), t.clone());
    }
    // z3 and the Open SDK (R5b1): not in the Windows archive when the
    // product has no z3.exe (the helper's products have none).
    if os != "windows" {
        files.insert("libexec/z3".to_string(), (0o755, None));
        files.insert("share/licenses/z3/LICENSE.txt".to_string(), (0o644, None));
        let (sdk_files, sdk_links) = sdk_lists(case);
        for rel in sdk_files.keys() {
            files.insert(format!("{SDK_BASE}/{rel}"), (0o644, None));
        }
        for (rel, target) in sdk_links {
            links.insert(format!("{SDK_BASE}/{rel}"), target);
        }
        // share/licenses/open-sdk/ (R7a): the SDK's own licence tree and its
        // README.LICENSE.txt as they are, and the files of dist/licenses/open-sdk/.
        for rel in sdk_files.keys() {
            if let Some(r) = rel.strip_prefix("usr/share/licenses/open-sdk/") {
                files.insert(format!("share/licenses/open-sdk/{r}"), (0o644, None));
            }
        }
        files.insert(
            "share/licenses/open-sdk/README.LICENSE.txt".to_string(),
            (0o644, None),
        );
        for (rel, src) in tree_files(&root().join("dist/licenses/open-sdk")) {
            files.insert(format!("share/licenses/open-sdk/{rel}"), (0o644, Some(src)));
        }
    }
    if os != "macos" {
        for f in SYSROOT_FILES {
            files.insert(format!("{SYSROOT_LIB}/{f}"), (0o644, None));
        }
        let mut n = 0;
        for e in std::fs::read_dir(root().join("dist/licenses/mingw-w64")).unwrap() {
            let e = e.unwrap();
            assert!(e.path().is_file(), "{:?}", e.path());
            let name = e.file_name().to_str().unwrap().to_string();
            files.insert(
                format!("share/licenses/mingw-w64/{name}"),
                (0o644, Some(e.path())),
            );
            n += 1;
        }
        assert!(n >= 6, "dist/licenses/mingw-w64 holds {n} files");
    }
    // README.txt (its content is another test's), the examples, and the
    // licence texts of cirka and of LLVM (R7a).
    files.insert("README.txt".to_string(), (0o644, None));
    for (rel, src) in tree_files(&root().join("dist/examples")) {
        files.insert(format!("share/examples/{rel}"), (0o644, Some(src)));
    }
    for f in ["LICENSE-MIT", "LICENSE-APACHE"] {
        files.insert(
            format!("share/licenses/cirka/{f}"),
            (0o644, Some(root().join(f))),
        );
    }
    // zig's texts: the macOS archive only (its bin/cirka is linked by zig).
    if os == "macos" {
        for f in ["LICENSE", "musl-COPYRIGHT"] {
            files.insert(
                format!("share/licenses/zig/{f}"),
                (0o644, Some(root().join("dist/licenses/zig").join(f))),
            );
        }
    }
    for part in llvm_licence_parts(os) {
        let rel = format!("{part}/LICENSE.TXT");
        files.insert(
            format!("share/licenses/llvm-project/{rel}"),
            (
                0o644,
                Some(root().join("dist/licenses/llvm-project").join(&rel)),
            ),
        );
    }
    Expect { files, links }
}

/// The two lists of the case's Open SDK (the helper writes them in the form
/// of `dist/open-sdk.*`): {path: sha256} and {path: target}, without `./`.
fn sdk_lists(case: &ArchiveCase) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let files = std::fs::read_to_string(case.dir.join("open-sdk.files.sha256")).unwrap();
    let links = std::fs::read_to_string(case.dir.join("open-sdk.symlinks")).unwrap();
    let files = files
        .lines()
        .map(|l| {
            let (sha, rel) = l.split_once("  ./").unwrap();
            (rel.to_string(), sha.to_string())
        })
        .collect();
    let links = links
        .lines()
        .map(|l| {
            let (rel, target) = l.strip_prefix("./").unwrap().split_once(" -> ").unwrap();
            (rel.to_string(), target.to_string())
        })
        .collect();
    (files, links)
}

fn archive_text(out: &Path, suffix: &str, ext: &str, member: &str) -> String {
    let path = out.join(format!("cirka-{ARCHIVE_VERSION}-{suffix}.{ext}"));
    let top = format!("cirka-{ARCHIVE_VERSION}-{suffix}");
    let m = format!("{top}/{member}");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["cat", path.to_str().unwrap(), &m],
    );
    assert_eq!(r.code, 0, "cat {m}: {}", r.stderr);
    r.stdout
}

fn dir_names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_str().unwrap().to_string())
        .collect();
    v.sort();
    v
}

fn runtime_files(triples: &[&str]) -> BTreeSet<String> {
    let mut v = BTreeSet::new();
    for t in triples {
        let flavours: &[&str] = match *t {
            "x86_64-unknown-linux-gnu" => &[
                "libcirka_rt.a",
                "debug/libcirka_rt.a",
                "pic/libcirka_rt.a",
                "pic-debug/libcirka_rt.a",
            ],
            "x86_64-pc-windows-msvc" => &["cirka_rt.lib", "debug/cirka_rt.lib"],
            _ => &["libcirka_rt.a", "debug/libcirka_rt.a"],
        };
        for f in flavours {
            v.insert(format!("lib/cirka/rt/{t}/{f}"));
        }
    }
    v
}

#[test]
fn archives_have_the_names_and_the_tree_of_section_8_2() {
    let case = ArchiveCase::new("arch-tree");
    let out = case.run_ok("out", &[]);
    let mut want = vec!["SHA256SUMS".to_string()];
    for (_, suffix, ext) in ARCHIVES {
        let name = format!("cirka-{ARCHIVE_VERSION}-{suffix}.{ext}");
        want.push(format!("{name}.sha256"));
        want.push(name);
    }
    want.sort();
    assert_eq!(dir_names(&out), want);
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        let e = expected_tree(&case, os);
        let got: Vec<&String> = l.files.keys().collect();
        let exp: Vec<&String> = e.files.keys().collect();
        assert_eq!(got, exp, "{os}: the files");
        assert_eq!(l.links, e.links, "{os}: the links");
        for (rel, (mode, src)) in &e.files {
            let (got_mode, got_sha) = &l.files[rel];
            assert_eq!(got_mode, mode, "{os}: the mode of {rel}");
            if let Some(src) = src {
                assert_eq!(
                    *got_sha,
                    sha256(&std::fs::read(src).unwrap()),
                    "{os}: {rel} is not a copy of {src:?}"
                );
            }
        }
        // Not here: in the Windows archive, z3 (the products have no z3.exe)
        // and the Open SDK with its texts.
        for rel in l.files.keys().chain(l.links.keys()) {
            if os == "windows" {
                for no in [
                    "libexec/z3",
                    "lib/cirka/sysroot/macos",
                    "share/licenses/z3",
                    "share/licenses/open-sdk",
                ] {
                    assert!(!rel.starts_with(no), "{os}: {rel}");
                }
            }
            if os != "macos" {
                assert!(!rel.starts_with("share/licenses/zig"), "{os}: {rel}");
            }
            assert!(!rel.contains("tsan"), "{os}: {rel}");
        }
    }
    // The content of one file of the Linux release, and that the files of
    // the macOS release were not mixed with the Linux ones.
    let text = archive_text(&out, "linux-x86_64", "tar.xz", "libexec/llvm/bin/clang-23");
    assert_eq!(text, "linux-x86_64:bin/clang-23\n");
    let text = archive_text(
        &out,
        "macos-universal",
        "tar.xz",
        "libexec/llvm/bin/clang-23",
    );
    assert_eq!(text, "macos-universal:bin/clang-23\n");
}

#[test]
fn archives_hold_the_library_roots_and_exactly_the_runtimes_of_section_8_3() {
    let case = ArchiveCase::new("arch-rt");
    let out = case.run_ok("out", &[]);
    let roots: BTreeSet<String> = lib_root_names().into_iter().collect();
    assert!(roots.len() >= 6, "{roots:?}");
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        let got: BTreeSet<String> = l
            .files
            .keys()
            .filter_map(|f| f.strip_prefix("lib/cirkalang/"))
            .map(|r| r.split('/').next().unwrap().to_string())
            .collect();
        assert_eq!(got, roots, "{os}: the directories of lib/cirkalang");
        let rt: BTreeSet<String> = l
            .files
            .keys()
            .filter(|f| f.starts_with("lib/cirka/rt/"))
            .cloned()
            .collect();
        let triples: &[&str] = match os {
            "linux" => &[
                "x86_64-unknown-linux-gnu",
                "x86_64-pc-windows-msvc",
                "aarch64-apple-darwin",
                "x86_64-apple-darwin",
            ],
            "windows" => &["x86_64-pc-windows-msvc"],
            _ => &["aarch64-apple-darwin", "x86_64-apple-darwin"],
        };
        assert_eq!(rt, runtime_files(triples), "{os}: the runtimes");
        assert!(
            l.files.contains_key("lib/cirka/include/cirka_lib.h"),
            "{os}"
        );
    }
}

#[test]
fn archives_link_ld64_lld_to_lld_on_linux_and_macos_and_copy_everything_for_windows() {
    let case = ArchiveCase::new("arch-links");
    let out = case.run_ok("out", &[]);
    // The Linux and macOS archives also hold the Open SDK's links (R5b1), as its
    // list says.
    let (_, sdk_links) = sdk_lists(&case);
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        if os == "windows" {
            assert!(l.links.is_empty(), "a zip has no links: {:?}", l.links);
            assert!(!l.files.keys().any(|f| f.contains("ld64")));
            let bin: BTreeSet<String> = l
                .files
                .keys()
                .filter_map(|f| f.strip_prefix("libexec/llvm/bin/"))
                .map(String::from)
                .collect();
            let want: BTreeSet<String> = [
                "clang.exe",
                "clang-23.exe",
                "ld.lld.exe",
                "llvm-ar.exe",
                "llvm-nm.exe",
                "llvm-objcopy.exe",
                "libLLVM-23.dll",
                "libclang-cpp.dll",
                "libc++.dll",
                "libunwind.dll",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            assert_eq!(bin, want, "the 10 files of D1a");
        } else {
            let mut want: BTreeMap<String, String> = [
                ("libexec/llvm/bin/clang", "clang-23"),
                ("libexec/llvm/bin/ld.lld", "lld"),
                ("libexec/llvm/bin/ld64.lld", "lld"),
            ]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
            for (rel, target) in &sdk_links {
                want.insert(format!("{SDK_BASE}/{rel}"), target.clone());
            }
            assert_eq!(l.links, want, "{os}");
            assert!(l.files.contains_key("libexec/llvm/bin/lld"), "{os}");
            // lld-link is in the releases, and is not ours.
            assert!(!l.links.contains_key("libexec/llvm/bin/lld-link"), "{os}");
        }
        if os == "macos" {
            assert!(!l.files.contains_key(LLVM_BUILTINS), "no builtins on macOS");
        } else {
            assert!(l.files.contains_key(LLVM_BUILTINS), "{os}: the builtins");
            // Both archives hold the Linux release's builtins, as they hold its
            // sysroot (the bytes that the mingw form was tested with).
            let text = archive_text(&out, suffix, ext, LLVM_BUILTINS);
            let want = format!("linux-x86_64:{}\n", &LLVM_BUILTINS["libexec/llvm/".len()..]);
            assert_eq!(text, want, "{os}: the builtins are the Linux release's");
        }
    }
}

#[test]
fn the_windows_archive_says_whether_its_zips_builtins_are_those_of_the_linux_release() {
    let case = ArchiveCase::new("arch-builtins-differ");
    let r = case.run("out", &["--os", "windows"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stdout.contains("Linux release copy: differs"),
        "{}",
        r.stdout
    );
    let case = ArchiveCase::with_bad("arch-builtins-same", Some("same-builtins"));
    let r = case.run("out", &["--os", "windows"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stdout.contains("Linux release copy: identical"),
        "{}",
        r.stdout
    );
    // Information only: the archive holds the Linux release's copy either way.
    let out = case.dir.join("out");
    let text = archive_text(&out, "windows-x86_64", "zip", LLVM_BUILTINS);
    assert!(text.starts_with("linux-x86_64:"), "{text}");
    // The macOS archive has no builtins, and says nothing of them (the
    // lipo's line names the case's directory, whose name holds the word).
    let r = case.run("out-mac", &["--os", "macos"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(!r.stdout.contains("Linux release copy"), "{}", r.stdout);
    assert!(!r.stdout.contains("builtins-x86_64"), "{}", r.stdout);
}

#[test]
fn archives_hold_the_mingw_sysroot_of_the_layout_script_and_its_licences() {
    let case = ArchiveCase::new("arch-sysroot");
    let out = case.run_ok("out", &[]);
    let removed: Vec<String> = read("dist/mingw-w64-removed-members.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();
    assert_eq!(removed.len(), 10);
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        // The mingw sysroot (the Open SDK below sysroot/macos is another test's).
        let sys: BTreeSet<String> = l
            .files
            .keys()
            .filter_map(|f| f.strip_prefix("lib/cirka/sysroot/"))
            .filter(|f| !f.starts_with("macos/"))
            .map(String::from)
            .collect();
        if os == "macos" {
            assert!(sys.is_empty(), "{sys:?}");
            // No mingw-w64 texts either: the macOS archive has no mingw sysroot.
            assert!(
                !l.files
                    .keys()
                    .any(|f| f.starts_with("share/licenses/mingw-w64"))
            );
            continue;
        }
        let want: BTreeSet<String> = SYSROOT_FILES
            .iter()
            .map(|f| format!("x86_64-w64-mingw32/lib/{f}"))
            .collect();
        assert_eq!(sys, want, "{os}: the 13 files and nothing else");
        // libmingwex.a was made by build-mingw-layout.sh: the 10 Cephes
        // members are gone and the others are there.
        let mex = archive_text(&out, suffix, ext, &format!("{SYSROOT_LIB}/libmingwex.a"));
        for m in &removed {
            assert!(!mex.contains(m.as_str()), "{os}: {m} is in libmingwex.a");
        }
        for m in ["cabsl", "ctanl", "fabs", "floor"] {
            assert!(
                mex.contains(&format!("lib64_libmingwex_a-{m}.o")),
                "{os}: {m}"
            );
        }
        // Both archives take the sysroot from the Linux release.
        let crt2 = archive_text(&out, suffix, ext, &format!("{SYSROOT_LIB}/crt2.o"));
        assert_eq!(crt2, "linux-x86_64:sysroot:crt2.o\n", "{os}");
        let notice = "share/licenses/mingw-w64/CHANGE-NOTICE-libmingwex.a.txt";
        assert!(l.files.contains_key(notice), "{os}");
    }
}

#[test]
fn archives_hold_the_readme_the_examples_and_the_licence_texts_of_section_8_2() {
    let case = ArchiveCase::new("arch-texts");
    let out = case.run_ok("out", &[]);
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        // README.txt is the template with the version, and nothing else changed.
        let template = read(&format!("dist/README.{os}.txt"));
        let readme = archive_text(&out, suffix, ext, "README.txt");
        assert_eq!(
            readme,
            template.replace("@VERSION@", ARCHIVE_VERSION),
            "{os}"
        );
        assert!(
            readme.contains(ARCHIVE_VERSION) && !readme.contains('@'),
            "{os}"
        );
        assert!(
            readme.contains(&format!("cirka-{ARCHIVE_VERSION}-{suffix}")),
            "{os}: the README names its directory"
        );
        // share/examples/ holds the files of dist/examples/ and only those.
        let examples: Vec<String> = l
            .files
            .keys()
            .filter_map(|f| f.strip_prefix("share/examples/"))
            .map(String::from)
            .collect();
        let want: Vec<String> = tree_files(&root().join("dist/examples"))
            .into_iter()
            .map(|(rel, _)| rel)
            .collect();
        assert_eq!(examples, want, "{os}: the examples");
        assert_eq!(examples.len(), 6, "{os}");
        // The directories below share/licenses/.
        let dirs: BTreeSet<&str> = l
            .files
            .keys()
            .filter_map(|f| f.strip_prefix("share/licenses/"))
            .map(|f| f.split('/').next().unwrap())
            .collect();
        let want_dirs: &[&str] = match os {
            "linux" => &[
                "cirka",
                "llvm-project",
                "mingw-w64",
                "open-sdk",
                "rust",
                "z3",
            ],
            "windows" => &["cirka", "llvm-project", "mingw-w64", "rust"],
            _ => &["cirka", "llvm-project", "open-sdk", "rust", "z3", "zig"],
        };
        assert_eq!(
            dirs.iter().copied().collect::<Vec<_>>(),
            want_dirs,
            "{os}: share/licenses/"
        );
        // The Rust texts are the products' (the scan wants them in every kind).
        for rel in [
            "share/licenses/rust/COPYRIGHT-library.html",
            "share/licenses/rust/licenses/Apache-2.0.txt",
            "share/licenses/rust/licenses/MIT.txt",
        ] {
            assert!(l.files.contains_key(rel), "{os}: {rel}");
        }
        if os == "windows" {
            continue;
        }
        // The SDK's own licence tree and README.LICENSE.txt are copied as they
        // are, and the SDK below lib/cirka/sysroot/macos/ keeps its own.
        for (copy, own) in [
            (
                "share/licenses/open-sdk/LICENSES.md",
                "usr/share/licenses/open-sdk/LICENSES.md",
            ),
            (
                "share/licenses/open-sdk/A licence.txt",
                "usr/share/licenses/open-sdk/A licence.txt",
            ),
            (
                "share/licenses/open-sdk/README.LICENSE.txt",
                "README.LICENSE.txt",
            ),
        ] {
            let inside = format!("{SDK_BASE}/{own}");
            assert_eq!(l.files[copy].1, l.files[&inside].1, "{os}: {copy}");
        }
        // The one of the repository's own texts that names the archive's
        // files: the source offer (its content is the script's, tested apart).
        let offer = archive_text(
            &out,
            suffix,
            ext,
            "share/licenses/open-sdk/SOURCE-OFFER.txt",
        );
        assert_eq!(
            offer,
            read("dist/licenses/open-sdk/SOURCE-OFFER.txt"),
            "{os}"
        );
    }
}

#[test]
fn archive_refuses_a_readme_template_without_the_version_or_with_another_placeholder() {
    let case = ArchiveCase::new("arch-readme");
    let repo = case.repo_copy();
    let template = std::fs::read_to_string(repo.join("dist/README.linux.txt")).unwrap();
    assert!(template.contains("@VERSION@"));
    // No @VERSION@ at all.
    std::fs::write(
        repo.join("dist/README.linux.txt"),
        template.replace("@VERSION@", "a version"),
    )
    .unwrap();
    let err = case.fails_in(&repo);
    assert!(
        err.contains("dist/README.linux.txt has no @VERSION@"),
        "{err}"
    );
    // A placeholder that is not the version is left after the replacement.
    std::fs::write(
        repo.join("dist/README.linux.txt"),
        format!("{template}\nbuilt on @BUILD_HOST@\n"),
    )
    .unwrap();
    let err = case.fails_in(&repo);
    assert!(
        err.contains(
            "dist/README.linux.txt keeps a placeholder '@BUILD_HOST@' (only @VERSION@ is replaced)"
        ),
        "{err}"
    );
    // A template that is not UTF-8.
    std::fs::write(repo.join("dist/README.linux.txt"), b"@VERSION@ \xff\n").unwrap();
    let err = case.fails_in(&repo);
    assert!(err.contains("dist/README.linux.txt is not UTF-8"), "{err}");
    // A missing template, and an empty one.
    std::fs::remove_file(repo.join("dist/README.linux.txt")).unwrap();
    let err = case.fails_in(&repo);
    assert!(err.contains("dist/README.linux.txt is missing"), "{err}");
    std::fs::write(repo.join("dist/README.linux.txt"), b"").unwrap();
    let err = case.fails_in(&repo);
    assert!(err.contains("dist/README.linux.txt is empty"), "{err}");
    // The copy with the good template passes (the refusals were the template's).
    std::fs::write(repo.join("dist/README.linux.txt"), &template).unwrap();
    let mut cmd = case.base_of(&repo, "out", true);
    cmd.arg("--offline")
        .arg("--epoch")
        .arg(ARCHIVE_EPOCH.to_string())
        .args(["--os", "linux"]);
    let r = out_of(cmd.current_dir(&*case.dir).output().unwrap());
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
}

#[test]
fn archive_refuses_an_added_text_that_clashes_with_the_open_sdks_and_a_missing_text() {
    // (the file added to dist/licenses/open-sdk/, the SDK's file it would replace)
    let clashes: [(&str, &str); 4] = [
        ("LICENSES.md", "usr/share/licenses/open-sdk/LICENSES.md"),
        ("licenses.MD", "usr/share/licenses/open-sdk/LICENSES.md"),
        ("a licence.TXT", "usr/share/licenses/open-sdk/A licence.txt"),
        ("README.LICENSE.txt", "README.LICENSE.txt"),
    ];
    for (i, (added, sdk)) in clashes.iter().enumerate() {
        let case = ArchiveCase::new(&format!("arch-clash{i}"));
        let repo = case.repo_copy();
        std::fs::write(
            repo.join("dist/licenses/open-sdk").join(added),
            b"a text that would replace the SDK's\n",
        )
        .unwrap();
        let err = case.fails_in(&repo);
        let want = format!(
            "dist/licenses/open-sdk/{added} would replace the Open SDK's {sdk} in share/licenses/open-sdk/"
        );
        assert!(err.contains(&want), "{added}: {err}");
        assert!(!err.contains("Traceback"), "{err}");
    }
    // A text that the archives must add is missing.
    for (i, rel) in [
        "dist/licenses/open-sdk/SOURCE-OFFER.txt",
        "dist/licenses/open-sdk/libiconv/COPYING.LIB",
    ]
    .iter()
    .enumerate()
    {
        let case = ArchiveCase::new(&format!("arch-lost{i}"));
        let repo = case.repo_copy();
        std::fs::remove_file(repo.join(rel)).unwrap();
        let err = case.fails_in(&repo);
        assert!(
            err.contains(&format!("{rel} is missing (23 5.6)")),
            "{rel}: {err}"
        );
    }
    // A licence text of LLVM, and one of cirka's, are missing or empty.
    let case = ArchiveCase::new("arch-lost-llvm");
    let repo = case.repo_copy();
    std::fs::remove_file(repo.join("dist/licenses/llvm-project/lld/LICENSE.TXT")).unwrap();
    let err = case.fails_in(&repo);
    assert!(
        err.contains("dist/licenses/llvm-project/lld/LICENSE.TXT is missing"),
        "{err}"
    );
    let case = ArchiveCase::new("arch-empty-mit");
    let repo = case.repo_copy();
    std::fs::write(repo.join("LICENSE-MIT"), b"").unwrap();
    let err = case.fails_in(&repo);
    assert!(err.contains("LICENSE-MIT is empty"), "{err}");
    // zig's texts (the macOS archive, whose bin/cirka is linked by zig): missing
    // or empty, named; the Linux archive has no use for them.
    for (i, f) in ["LICENSE", "musl-COPYRIGHT"].iter().enumerate() {
        let case = ArchiveCase::new(&format!("arch-zig{i}"));
        let repo = case.repo_copy();
        let rel = format!("dist/licenses/zig/{f}");
        std::fs::write(repo.join(&rel), b"").unwrap();
        let err = case.fails_in_os(&repo, "macos");
        assert!(err.contains(&format!("{rel} is empty")), "{f}: {err}");
        std::fs::remove_file(repo.join(&rel)).unwrap();
        let err = case.fails_in_os(&repo, "macos");
        assert!(err.contains(&format!("{rel} is missing")), "{f}: {err}");
        assert!(!err.contains("Traceback"), "{err}");
    }
}

#[test]
fn archive_refuses_a_product_without_the_rust_texts() {
    for (name, remove, want) in [
        (
            "arch-no-copyright",
            &["share/licenses/rust/COPYRIGHT-library.html"][..],
            "products/linux: there is no share/licenses/rust/COPYRIGHT-library.html",
        ),
        (
            "arch-no-rust-licences",
            &[
                "share/licenses/rust/licenses/Apache-2.0.txt",
                "share/licenses/rust/licenses/MIT.txt",
            ][..],
            "products/linux: there is no file below share/licenses/rust/licenses/",
        ),
    ] {
        let case = ArchiveCase::new(name);
        for rel in remove {
            std::fs::remove_file(case.products().join("linux").join(rel)).unwrap();
        }
        archive_input(&["sums", case.products().join("linux").to_str().unwrap()]);
        let err = case.fails(1, &["--os", "linux"]);
        assert!(err.contains(want), "{name}: {err}");
    }
    // An empty text is not a text.
    let case = ArchiveCase::new("arch-empty-rust");
    let empty = "share/licenses/rust/licenses/MIT.txt";
    std::fs::write(case.products().join("macos").join(empty), b"").unwrap();
    archive_input(&["sums", case.products().join("macos").to_str().unwrap()]);
    let err = case.fails(1, &["--os", "macos"]);
    assert!(
        err.contains(&format!("products/macos: {empty} is empty")),
        "{err}"
    );
    // Each product needs its own: the Windows archive refuses a Windows
    // product without them, whatever the others hold.
    let case = ArchiveCase::new("arch-no-rust-win");
    std::fs::remove_file(
        case.products()
            .join("windows/share/licenses/rust/COPYRIGHT-library.html"),
    )
    .unwrap();
    archive_input(&["sums", case.products().join("windows").to_str().unwrap()]);
    let err = case.fails(1, &["--os", "windows"]);
    assert!(err.contains("products/windows: there is no"), "{err}");
}

#[test]
fn archives_come_with_checked_sha256_files_and_a_sums_file() {
    let case = ArchiveCase::new("arch-sums");
    let out = case.run_ok("out", &[]);
    let mut sums = String::new();
    let mut lines: Vec<(String, String)> = Vec::new();
    for (_, suffix, ext) in ARCHIVES {
        let name = format!("cirka-{ARCHIVE_VERSION}-{suffix}.{ext}");
        let sha = sha256(&std::fs::read(out.join(&name)).unwrap());
        let one = std::fs::read_to_string(out.join(format!("{name}.sha256"))).unwrap();
        assert_eq!(one, format!("{sha}  {name}\n"));
        let one_name = format!("{name}.sha256");
        let r = Command::new("sha256sum")
            .args(["-c", one_name.as_str()])
            .current_dir(&out)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        lines.push((name, sha));
    }
    lines.sort();
    for (name, sha) in &lines {
        sums.push_str(&format!("{sha}  {name}\n"));
    }
    assert_eq!(
        std::fs::read_to_string(out.join("SHA256SUMS")).unwrap(),
        sums
    );
    let r = Command::new("sha256sum")
        .args(["-c", "SHA256SUMS"])
        .current_dir(&out)
        .output()
        .unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
}

#[test]
fn archives_are_the_same_bytes_for_the_same_inputs_and_epoch() {
    let case = ArchiveCase::new("arch-det");
    let a = case.run_ok("out1", &[]);
    // A later time on a product and another run: the bytes do not change.
    let f = case.products().join("linux/bin/cirka");
    let later = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_100_000_000);
    std::fs::OpenOptions::new()
        .write(true)
        .open(f)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let b = case.run_ok("out2", &[]);
    assert_eq!(dir_names(&a), dir_names(&b));
    for name in dir_names(&a) {
        assert_eq!(
            std::fs::read(a.join(&name)).unwrap(),
            std::fs::read(b.join(&name)).unwrap(),
            "{name} differs between two runs"
        );
    }
    // Another epoch is another time in the archives.
    let c = case.run_ok("out3", &["--epoch", "1700000002"]);
    for (_, suffix, ext) in ARCHIVES {
        let name = format!("cirka-{ARCHIVE_VERSION}-{suffix}.{ext}");
        assert_ne!(
            std::fs::read(a.join(&name)).unwrap(),
            std::fs::read(c.join(&name)).unwrap(),
            "{name}: the epoch is in the archive"
        );
    }
}

#[test]
fn an_archive_of_one_os_needs_only_its_own_products() {
    let case = ArchiveCase::new("arch-one-mac");
    std::fs::remove_dir_all(case.products().join("linux")).unwrap();
    std::fs::remove_dir_all(case.products().join("windows")).unwrap();
    let out = case.run_ok("out", &["--os", "macos"]);
    let name = format!("cirka-{ARCHIVE_VERSION}-macos-universal.tar.xz");
    assert_eq!(
        dir_names(&out),
        vec![
            "SHA256SUMS".to_string(),
            name.clone(),
            format!("{name}.sha256")
        ]
    );
    let sums = std::fs::read_to_string(out.join("SHA256SUMS")).unwrap();
    assert_eq!(sums.lines().count(), 1);
    assert!(sums.trim_end().ends_with(&name), "{sums}");
    // The Windows archive needs its own products, and the Linux llvm-mingw
    // for the sysroot.
    let case = ArchiveCase::new("arch-one-win");
    std::fs::remove_dir_all(case.products().join("linux")).unwrap();
    std::fs::remove_dir_all(case.products().join("macos")).unwrap();
    let out = case.run_ok("out", &["--os", "windows"]);
    let l = read_archive(&out, "windows-x86_64", "zip");
    assert!(l.files.contains_key("bin/cirka.exe"));
    // The Linux archive takes runtimes of the other two: all three are needed.
    let case = ArchiveCase::new("arch-one-lin");
    std::fs::remove_dir_all(case.products().join("macos")).unwrap();
    let err = case.fails(1, &["--os", "linux"]);
    assert!(err.contains("products/macos"), "{err}");
}

#[test]
fn the_default_epoch_is_the_commit_time_of_head() {
    let head = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root())
        .output();
    if !head.is_ok_and(|o| o.status.success()) {
        return; // not a git checkout: --epoch is then required (and refused without it)
    }
    let time = git(&root(), &["log", "-1", "--format=%ct", "HEAD"]);
    let case = ArchiveCase::new("arch-epoch");
    let r = case.command("out", true, false, &["--os", "macos"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let path = case
        .dir
        .join("out")
        .join(format!("cirka-{ARCHIVE_VERSION}-macos-universal.tar.xz"));
    let list = python(ARCHIVE_HELPER, &root(), &["list", path.to_str().unwrap()]);
    assert_eq!(list.code, 0, "{}", list.stderr);
    for line in list.stdout.lines() {
        assert_eq!(line.split(' ').nth(4), Some(time.as_str()), "{line}");
    }
}

#[test]
fn archive_refuses_a_pinned_file_of_another_hash_or_size_or_one_that_is_missing() {
    let case = ArchiveCase::new("arch-pins");
    let pins = case.pins_text();
    // The first sha256 and size of the pins file are the Linux archive's.
    let sha_line = pins.lines().find(|l| l.starts_with("sha256 = ")).unwrap();
    let good = sha_line
        .trim_start_matches("sha256 = \"")
        .trim_end_matches('"')
        .to_string();
    let wrong = "0".repeat(64);
    let bad = case.dir.join("pins-sha.toml");
    std::fs::write(&bad, pins.replacen(&good, &wrong, 1)).unwrap();
    let err = case.fails(1, &["--pins", bad.to_str().unwrap()]);
    for want in [LINUX_PIN_FILE, good.as_str(), wrong.as_str(), "sha256 is"] {
        assert!(err.contains(want), "{want}: {err}");
    }
    let size_line = pins.lines().find(|l| l.starts_with("size = ")).unwrap();
    let size: u64 = size_line.trim_start_matches("size = ").parse().unwrap();
    let bad = case.dir.join("pins-size.toml");
    std::fs::write(
        &bad,
        pins.replacen(size_line, &format!("size = {}", size + 1), 1),
    )
    .unwrap();
    let err = case.fails(1, &["--pins", bad.to_str().unwrap()]);
    for want in [
        LINUX_PIN_FILE,
        format!("size is {size}").as_str(),
        format!("the pin says {}", size + 1).as_str(),
    ] {
        assert!(err.contains(want), "{want}: {err}");
    }
    // A file of the pins that is not in the cache, with --offline.
    std::fs::remove_file(case.pin_path(MACOS_PIN_FILE)).unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains(MACOS_PIN_FILE) && err.contains("--offline"),
        "{err}"
    );
    // Not offline, and not https: nothing is fetched.
    let http = case.dir.join("pins-http.toml");
    std::fs::write(&http, pins.replace("https://", "http://")).unwrap();
    let r = case.command("out", false, true, &["--pins", http.to_str().unwrap()]);
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stderr.contains(MACOS_PIN_FILE) && r.stderr.contains("not https"),
        "{}",
        r.stderr
    );
    assert!(!case.dir.join("out").exists());
    // The three files are used only after the check: a wrong Windows file
    // is named, and not the others.
    let case = ArchiveCase::new("arch-pins2");
    let mut data = std::fs::read(case.pin_path(WINDOWS_PIN_FILE)).unwrap();
    let last = data.len() - 1;
    data[last] ^= 1;
    std::fs::write(case.pin_path(WINDOWS_PIN_FILE), data).unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains(WINDOWS_PIN_FILE) && err.contains("sha256 is"),
        "{err}"
    );
    assert!(!err.contains(LINUX_PIN_FILE), "{err}");
}

#[test]
fn archive_refuses_products_that_differ_from_their_sums_or_are_not_listed() {
    // A file that differs from its line of SHA256SUMS.
    let case = ArchiveCase::new("arch-sums-bad");
    let f = case.products().join("macos/bin/cirka");
    let mut text = std::fs::read(&f).unwrap();
    text.push(b'x');
    std::fs::write(f, text).unwrap();
    let err = case.fails(1, &[]);
    for want in ["products/macos", "sha256sum -c failed", "bin/cirka"] {
        assert!(err.contains(want), "{want}: {err}");
    }
    // A file that SHA256SUMS lists and the directory lacks.
    let case = ArchiveCase::new("arch-sums-missing");
    std::fs::remove_file(
        case.products()
            .join("windows/lib/cirka/include/cirka_lib.h"),
    )
    .unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains("products/windows") && err.contains("cirka_lib.h"),
        "{err}"
    );
    // A file that the directory has and SHA256SUMS does not list.
    let case = ArchiveCase::new("arch-unlisted");
    std::fs::write(case.products().join("linux/bin/extra"), "x").unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains("products/linux") && err.contains("bin/extra") && err.contains("not listed"),
        "{err}"
    );
    // No SHA256SUMS at all.
    let case = ArchiveCase::new("arch-nosums");
    std::fs::remove_file(case.products().join("linux/SHA256SUMS")).unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains("products/linux") && err.contains("SHA256SUMS"),
        "{err}"
    );
    // A symbolic link is not a file of the products.
    let case = ArchiveCase::new("arch-symlink");
    std::os::unix::fs::symlink("cirka", case.products().join("macos/bin/alias")).unwrap();
    let err = case.fails(1, &[]);
    assert!(
        err.contains("bin/alias") && err.contains("not a regular file"),
        "{err}"
    );
    // A runtime that 8.3 does not list (tsan), with a SHA256SUMS that lists it.
    let case = ArchiveCase::new("arch-tsan");
    let tsan = case
        .products()
        .join("linux/lib/cirka/rt/x86_64-unknown-linux-gnu/tsan");
    std::fs::create_dir_all(&tsan).unwrap();
    std::fs::write(tsan.join("libcirka_rt.a"), "tsan").unwrap();
    archive_input(&["sums", case.products().join("linux").to_str().unwrap()]);
    let err = case.fails(1, &[]);
    assert!(
        err.contains("products/linux") && err.contains("tsan"),
        "{err}"
    );
    assert!(err.contains("23 8.3"), "{err}");
}

/// (kind of the helper, the archive that holds the member, a piece of the
/// member's name, the reason the script gives).
const UNSAFE_MEMBERS: [(&str, &str, &str, &str); 31] = [
    (
        "abs-name",
        MACOS_PIN_FILE,
        "/tmp-evil/x",
        "is an absolute name",
    ),
    ("dotdot", MACOS_PIN_FILE, "/../evil", "has a .. component"),
    ("link-out", MACOS_PIN_FILE, "lib/evil", "leaves the tree"),
    ("link-abs", MACOS_PIN_FILE, "lib/evil", "empty or absolute"),
    ("hardlink", MACOS_PIN_FILE, "bin/hard", "is a hard link"),
    ("device", MACOS_PIN_FILE, "dev/null", "special member"),
    ("fifo", MACOS_PIN_FILE, "dev/pipe", "special member"),
    (
        "duplicate",
        MACOS_PIN_FILE,
        "bin/lld",
        "is a duplicate name",
    ),
    (
        "below-link",
        MACOS_PIN_FILE,
        "bin2/evil",
        "which is not a directory",
    ),
    (
        "zip-abs-name",
        WINDOWS_PIN_FILE,
        "/tmp-evil/x",
        "is an absolute name",
    ),
    (
        "zip-dotdot",
        WINDOWS_PIN_FILE,
        "/../evil",
        "has a .. component",
    ),
    (
        "zip-link-out",
        WINDOWS_PIN_FILE,
        "lib/evil",
        "leaves the tree",
    ),
    (
        "zip-duplicate",
        WINDOWS_PIN_FILE,
        "bin/ld.lld.exe",
        "is a duplicate name",
    ),
    ("zip-device", WINDOWS_PIN_FILE, "dev/null", "special member"),
    // Names that differ only in case or Unicode normalisation (NFC, case-folded).
    (
        "case-dup",
        MACOS_PIN_FILE,
        "Bin/lld",
        "only in case or Unicode normalisation",
    ),
    (
        "nfc-dup",
        MACOS_PIN_FILE,
        "cafe\\u0301",
        "only in case or Unicode normalisation",
    ),
    (
        "zip-case-dup",
        WINDOWS_PIN_FILE,
        "BIN/ld.lld.exe",
        "only in case or Unicode normalisation",
    ),
    // Chains of links, followed through the members (23 section 8.3): a link
    // that goes through another and leaves the tree, a loop, a link through a
    // file, a wanted link whose target is not in the archive, a chain of 41
    // links (the kernel follows 40), and a zip member whose data is corrupt.
    (
        "chain-out",
        LINUX_PIN_FILE,
        "x86_64-w64-mingw32/lib/crt2.o",
        "above the root of the tree",
    ),
    (
        "chain-loop",
        LINUX_PIN_FILE,
        "bin/llvm-objcopy",
        "in a loop",
    ),
    (
        "chain-file",
        LINUX_PIN_FILE,
        "bin/llvm-objcopy",
        "through the file 'bin/lld'",
    ),
    (
        "chain-missing",
        LINUX_PIN_FILE,
        "bin/llvm-objcopy",
        "whose target is not in the archive",
    ),
    (
        "zip-chain-out",
        WINDOWS_PIN_FILE,
        "bin/llvm-nm.exe",
        "above the root of the tree",
    ),
    (
        "chain-41",
        LINUX_PIN_FILE,
        "x86_64-w64-mingw32/lib/crt2.o",
        "follows more than 40 links",
    ),
    (
        "zip-corrupt",
        WINDOWS_PIN_FILE,
        "bin/ld.lld.exe",
        "the archive is corrupt",
    ),
    // A `..` after a component that is not a directory of the archive (the
    // kernel gives ENOTDIR or ENOENT), and the members of a zip that Python
    // cannot read: an LZMA link that is corrupt, a method it does not know
    // and an encrypted member (named, no traceback).
    (
        "chain-dotfile",
        LINUX_PIN_FILE,
        "x86_64-w64-mingw32/lib/crt2.o",
        "goes through .. after 'x86_64-w64-mingw32/lib/out', which is not a directory",
    ),
    (
        "chain-dotmissing",
        LINUX_PIN_FILE,
        "x86_64-w64-mingw32/lib/crt2.o",
        "goes through .. after 'x86_64-w64-mingw32/lib/nothing', which is not a directory",
    ),
    (
        "zip-lzma-link",
        WINDOWS_PIN_FILE,
        "lib/lzlink",
        "cannot be read",
    ),
    (
        "zip-method",
        WINDOWS_PIN_FILE,
        "bin/ld.lld.exe",
        "unsupported compression method",
    ),
    (
        "zip-encrypted",
        WINDOWS_PIN_FILE,
        "bin/ld.lld.exe",
        "encrypted",
    ),
    // A corrupt bzip2 stream raises OSError ("Invalid data stream"), not
    // BadZipFile: the link member is named in the first pass, and the regular
    // member in the second is "cannot be read", not "cannot be written".
    (
        "zip-bz2-link",
        WINDOWS_PIN_FILE,
        "lib/bzlink",
        "cannot be read",
    ),
    (
        "zip-bz2-file",
        WINDOWS_PIN_FILE,
        "bin/ld.lld.exe",
        "cannot be read (the archive is corrupt): Invalid data stream",
    ),
];

#[test]
fn archive_refuses_each_unsafe_member_of_a_pinned_archive_naming_both() {
    for (kind, file, member, reason) in UNSAFE_MEMBERS {
        let case = ArchiveCase::with_bad(&format!("arch-{kind}"), Some(kind));
        let os = match file {
            WINDOWS_PIN_FILE => "windows",
            LINUX_PIN_FILE => "linux",
            _ => "macos",
        };
        let err = case.fails(1, &["--os", os]);
        for want in [file, member, reason] {
            assert!(err.contains(want), "{kind}: {want}: {err}");
        }
        assert!(!err.contains("Traceback"), "{kind}: {err}");
        assert!(!err.contains("cannot be written"), "{kind}: {err}");
    }
    // Links that stay inside the tree are kept: the good archives have them
    // (ld.lld, clang), and the run passes.
    let case = ArchiveCase::new("arch-inside-links");
    case.run_ok("out", &["--os", "macos"]);
}

#[test]
fn archive_writes_the_links_that_a_wanted_link_goes_through_and_the_file_behind() {
    // The release's crt2.o is a link to `alias/crt2.real`, alias is a link to
    // `store`: all inside the tree. The archive holds the bytes behind them
    // (the layout script follows the links), and the unpacking wrote the two
    // links and the file, and not the release's other sysroot files.
    let case = ArchiveCase::with_bad("arch-chain-ok", Some("chain-ok"));
    let out = case.run_ok("out", &["--os", "linux"]);
    let crt2 = archive_text(
        &out,
        "linux-x86_64",
        "tar.xz",
        &format!("{SYSROOT_LIB}/crt2.o"),
    );
    assert_eq!(crt2, "behind two links\n");
    let r = case.run("out2", &["--os", "linux"]);
    assert!(
        r.stdout.contains("unpacked 21 files and 4 links"),
        "{}",
        r.stdout
    );
    // Only the named sysroot files are written (the 13 of them, one of which
    // is the link, and the file behind it): the release also has libc++.a,
    // libunwind.dll.a and libwinpthread.a in the same directory.
    let l = read_archive(&out, "linux-x86_64", "tar.xz");
    assert!(!l.files.keys().any(|f| f.contains("libc++")));
    assert!(
        !l.files
            .keys()
            .any(|f| f.contains("alias") || f.contains("store"))
    );
}

#[test]
fn archive_follows_a_chain_of_40_links_and_the_dotdot_after_a_directory_link() {
    // (kind, the text that crt2.o must have in the archive).
    // chain-40: crt2.o and 39 more links, the most that the kernel follows.
    // chain-dotdot, chain-subdir: `d -> store/sub`, `crt2.o -> d/../crt.real`
    // is store/crt.real, not the lib/crt.real that the text of the target
    // names; store/sub holds a file that is not written (dotdot) or nothing
    // (subdir), so the unpacking creates the directory, and the strict check
    // after writing finds the file through `d` on the disk.
    for (kind, want) in [
        ("chain-40", "behind a long chain\n"),
        ("chain-dotdot", "the right one\n"),
        ("chain-subdir", "the right one\n"),
    ] {
        let case = ArchiveCase::with_bad(&format!("arch-{kind}"), Some(kind));
        let out = case.run_ok("out", &["--os", "linux"]);
        let crt2 = archive_text(
            &out,
            "linux-x86_64",
            "tar.xz",
            &format!("{SYSROOT_LIB}/crt2.o"),
        );
        assert_eq!(crt2, want, "{kind}");
    }
}

#[test]
fn archive_refuses_a_farm_of_directory_links_by_counting_the_links_followed() {
    // d0 -> ., d_n -> d_(n-1)/d_(n-1), n = 20, and crt2.o -> d20/crt2.real:
    // a lookup that counts only the nesting needs 2^20 steps (about 8 s on
    // the machine that wrote this, and then fails later with a message from
    // the layout script). Counting the links followed, it is refused at the
    // 41st. (No time bound is asserted: the text is what tells the two apart.)
    let case = ArchiveCase::with_bad("arch-chain-farm", Some("chain-farm"));
    let err = case.fails(1, &["--os", "linux"]);
    for want in [
        LINUX_PIN_FILE,
        "x86_64-w64-mingw32/lib/crt2.o",
        "follows more than 40 links",
    ] {
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn a_good_chain_in_a_zip_is_unpacked_through_its_links() {
    // No wanted member of the Windows zip is a link, so the script itself
    // cannot be made to resolve one: the helper calls `unpack` on a zip.
    let dir = fresh("zip-chain");
    let script = root().join("scripts/dist-archive.py");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["zip-chain", script.to_str().unwrap(), dir.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(
        r.stdout,
        "files: lib/store/w.real\nlinks: bin/alias,bin/w.exe\ntext: behind two links in a zip\n"
    );
}

#[test]
fn archive_refuses_names_that_differ_only_in_case_or_normalisation_in_a_tree() {
    for (os, _, _) in ARCHIVES {
        for (a, b) in [("Bin/x", "bin/x"), ("lib/caf\u{e9}", "lib/cafe\u{301}")] {
            let case = ArchiveCase::new(&format!("arch-tree-fold-{os}"));
            let dir = case.products().join(os);
            for f in [a, b] {
                let path = dir.join(f);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, f).unwrap();
            }
            archive_input(&["sums", dir.to_str().unwrap()]);
            let err = case.fails(1, &["--os", os]);
            assert!(
                err.contains("differ only in case or Unicode normalisation"),
                "{os}: {a}: {err}"
            );
        }
    }
}

#[test]
fn a_member_that_cannot_be_written_is_refused_naming_the_archive_and_the_member() {
    // A wanted name of 300 characters: no file system takes it.
    let dir = fresh("long-name");
    let script = root().join("scripts/dist-archive.py");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["long-name", script.to_str().unwrap(), dir.to_str().unwrap()],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    let long = "a".repeat(300);
    assert!(
        r.stdout
            .starts_with(&format!("refused: long.tar.xz: member 'top/bin/{long}'")),
        "{}",
        r.stdout
    );
    assert!(r.stdout.contains("cannot be written"), "{}", r.stdout);
}

#[test]
fn a_download_is_followed_only_to_https() {
    let script = root().join("scripts/dist-archive.py");
    let script = script.to_str().unwrap();
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["redirect", script, "https://example.invalid/x"],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, "followed: https://example.invalid/x\n");
    for url in [
        "http://example.invalid/x",
        "HTTP://example.invalid/x",
        "ftp://example.invalid/x",
        "file:///etc/passwd",
    ] {
        let r = python(ARCHIVE_HELPER, &root(), &["redirect", script, url]);
        assert_eq!(r.code, 0, "{url}: {}", r.stderr);
        assert!(
            r.stdout.starts_with("refused: the-pinned-file.tar.xz: "),
            "{url}: {}",
            r.stdout
        );
        assert!(
            r.stdout.contains("which is not https"),
            "{url}: {}",
            r.stdout
        );
    }
}

#[test]
fn the_layout_script_copies_only_what_resolves_inside_the_release() {
    let list = root().join("dist/llvm-tools.txt");
    let removed = root().join("dist/mingw-w64-removed-members.txt");
    // (kind of the release, the text that crt2.o must have, or the piece of
    // the refusal).
    for (kind, ok, want) in [
        ("plain", true, "linux-x86_64:sysroot:crt2.o\n"),
        ("inside", true, "inside the release\n"),
        ("escape", false, "crt2.o"),
        ("escape-ar", false, "llvm-ar"),
    ] {
        let dir = fresh(&format!("layout-{kind}"));
        archive_input(&[
            "release-tree",
            dir.to_str().unwrap(),
            list.to_str().unwrap(),
            removed.to_str().unwrap(),
            kind,
        ]);
        let prefix = dir.join("prefix");
        let r = out_of(
            Command::new("bash")
                .arg(root().join("scripts/build-mingw-layout.sh"))
                .arg("--sysroot-only")
                .arg(&prefix)
                .env("LLVM_MINGW", dir.join("release"))
                .current_dir(root())
                .output()
                .unwrap(),
        );
        if ok {
            assert_eq!(r.code, 0, "{kind}: {}{}", r.stdout, r.stderr);
            let crt2 = prefix.join(SYSROOT_LIB).join("crt2.o");
            // A copy of the bytes, not a link.
            assert!(!crt2.is_symlink(), "{kind}");
            assert_eq!(std::fs::read_to_string(crt2).unwrap(), want, "{kind}");
        } else {
            assert_eq!(r.code, 1, "{kind}: {}{}", r.stdout, r.stderr);
            assert!(
                r.stderr.contains("which is outside"),
                "{kind}: {}",
                r.stderr
            );
            assert!(r.stderr.contains(want), "{kind}: {}", r.stderr);
            assert!(!prefix.exists(), "{kind}: the refusal came after writing");
        }
    }
}

#[test]
fn archive_refuses_a_bad_version_a_busy_out_and_other_bad_arguments() {
    let case = ArchiveCase::new("arch-args");
    let four = ["1", "2", "3", "4"].join(".");
    for v in [
        "1.2",
        "v1.2.3",
        "1.2.3-rc",
        "",
        "1.2.3 ",
        "1.2.3-dev-x",
        "-1.2.3",
        four.as_str(),
    ] {
        let err = case.fails(2, &["--version", v]);
        assert!(err.contains("--version"), "{v:?}: {err}");
    }
    for v in ["0.0.9", "10.20.30", "0.0.9-dev"] {
        let out = case.run_ok("out-ver", &["--version", v, "--os", "macos"]);
        assert!(
            out.join(format!("cirka-{v}-macos-universal.tar.xz"))
                .is_file()
        );
        std::fs::remove_dir_all(out).unwrap();
    }
    // --out: not empty, a file, inside or around the products, the root.
    let busy = case.dir.join("busy");
    std::fs::create_dir(&busy).unwrap();
    std::fs::write(busy.join("f"), "x").unwrap();
    let r = case.run("busy", &[]);
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("is not empty"), "{}", r.stderr);
    assert!(busy.join("f").is_file());
    std::fs::write(case.dir.join("afile"), "x").unwrap();
    let r = case.run("afile", &[]);
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    let inside = case.products().join("x");
    let err = case.fails(2, &["--out", inside.to_str().unwrap()]);
    assert!(err.contains("inside the other"), "{err}");
    let around = case.dir.to_str().unwrap().to_string();
    let err = case.fails(2, &["--out", around.as_str()]);
    assert!(err.contains("inside the other"), "{err}");
    let err = case.fails(2, &["--out", "/"]);
    assert!(err.contains("root directory"), "{err}");
    let err = case.fails(2, &["--out", ""]);
    assert!(err.contains("--out"), "{err}");
    // Only the last component of --out is created: a missing parent is refused.
    let deep = case.dir.join("no/such/out");
    let err = case.fails(2, &["--out", deep.to_str().unwrap()]);
    assert!(err.contains("its parent"), "{err}");
    assert!(!case.dir.join("no").exists());
    let one = case.dir.join("one");
    case.run_ok("one", &["--os", "macos"]);
    assert!(one.join("SHA256SUMS").is_file());
    // An empty existing --out is fine.
    let empty = case.dir.join("empty");
    std::fs::create_dir(empty).unwrap();
    case.run_ok("empty", &["--os", "macos"]);
    // The others.
    let err = case.fails(2, &["--os", "plan9"]);
    assert!(err.contains("--os"), "{err}");
    let err = case.fails(2, &["--epoch", "soon"]);
    assert!(err.contains("--epoch"), "{err}");
    let err = case.fails(2, &["--epoch", "0", "--os", "windows"]);
    assert!(err.contains("--epoch"), "{err}");
    let err = case.fails(2, &["--bogus"]);
    assert!(err.contains("--bogus"), "{err}");
    let gone = case.dir.join("no-such-products");
    let err = case.fails(2, &["--products", gone.to_str().unwrap()]);
    assert!(err.contains("--products"), "{err}");
    // The required options.
    let r = out_of(
        Command::new("bash")
            .arg(root().join("scripts/dist-archive.sh"))
            .output()
            .unwrap(),
    );
    assert_eq!(r.code, 2, "{}", r.stderr);
}

#[test]
fn the_shared_tool_list_holds_the_closures_of_d1a() {
    let parts = tool_list();
    let mut names: Vec<&String> = parts.keys().collect();
    names.sort();
    assert_eq!(names, ["linux-x86_64", "macos-universal", "windows-x86_64"]);
    for host in ["linux-x86_64", "macos-universal"] {
        let p = &parts[host];
        assert_eq!(
            strs(&p.tools),
            [
                "bin/clang-23",
                "bin/lld",
                "bin/llvm-ar",
                "bin/llvm-nm",
                "bin/llvm-objcopy"
            ],
            "{host}"
        );
        assert_eq!(
            p.links,
            [
                ("bin/clang".to_string(), "clang-23".to_string()),
                ("bin/ld.lld".to_string(), "lld".to_string())
            ],
            "{host}"
        );
        assert_eq!(
            p.made_links,
            [("bin/ld64.lld".to_string(), "lld".to_string())],
            "{host}"
        );
        assert_eq!(p.libs.len(), 2, "{host}");
    }
    let linux = &parts["linux-x86_64"];
    assert_eq!(
        strs(&linux.libs),
        ["lib/libLLVM.so.23.1", "lib/libclang-cpp.so.23.1"]
    );
    assert_eq!(
        strs(&linux.builtins),
        [&LLVM_BUILTINS["libexec/llvm/".len()..]]
    );
    let mac = &parts["macos-universal"];
    assert_eq!(
        strs(&mac.libs),
        ["lib/libLLVM.23.1.dylib", "lib/libclang-cpp.23.1.dylib"]
    );
    assert!(mac.builtins.is_empty(), "macOS links no Windows program");
    let win = &parts["windows-x86_64"];
    assert_eq!(win.tools.len() + win.libs.len(), 10, "the 10 files of D1a");
    assert!(
        win.links.is_empty() && win.made_links.is_empty(),
        "a zip has no links"
    );
    assert!(
        win.tools
            .iter()
            .chain(&win.libs)
            .all(|p| p.starts_with("bin/"))
    );
    assert_eq!(strs(&win.builtins), strs(&linux.builtins));
}

#[test]
fn the_layout_script_reads_the_linux_part_of_the_shared_list() {
    let sh = read("scripts/build-mingw-layout.sh");
    assert!(sh.contains("tool_list=dist/llvm-tools.txt"));
    for own in ["tools=(clang", "libs=(libLLVM", "links=(clang:"] {
        assert!(!sh.contains(own), "the script has its own list: {own}");
    }
    let r = Command::new("bash")
        .args(["scripts/build-mingw-layout.sh", "--print-lists"])
        .current_dir(root())
        .output()
        .unwrap();
    let r = out_of(r);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let parts = tool_list();
    let p = &parts["linux-x86_64"];
    let names = |v: &[String], dir: &str| {
        v.iter()
            .map(|x| x.strip_prefix(dir).unwrap().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    // `made-link` is not the layout script's: its output does not change.
    let links: Vec<String> = p
        .links
        .iter()
        .map(|(a, b)| format!("{}:{b}", a.strip_prefix("bin/").unwrap()))
        .collect();
    // The sysroot's files are the script's own list (typed here in
    // SYSROOT_FILES), as paths below the release's top directory.
    let sysroot: Vec<String> = SYSROOT_FILES
        .iter()
        .map(|f| format!("x86_64-w64-mingw32/lib/{f}"))
        .collect();
    let want = format!(
        "tools={}\nlibs={}\nlinks={}\nbuiltins={}\nsysroot={}\n",
        names(&p.tools, "bin/"),
        names(&p.libs, "lib/"),
        links.join(" "),
        p.builtins.join(" "),
        sysroot.join(" ")
    );
    assert_eq!(r.stdout, want);
    assert!(!r.stdout.contains("ld64"));
    // The archive script does not have a list of its own either.
    let py = read("scripts/dist-archive.py");
    assert!(py.contains("LIST_FILE = \"dist/llvm-tools.txt\""));
    assert!(!py.contains("clang-23"));
    assert!(!py.contains("libLLVM"));
    // Nor has it a list of the sysroot's files: it reads `--print-lists`.
    assert!(py.contains("--print-lists"));
    assert!(!py.contains("crt2.o"));
    assert!(!py.contains("libmingwex"));
}

#[test]
fn the_archive_scripts_are_executable_and_parse() {
    use std::os::unix::fs::PermissionsExt;
    for rel in ["scripts/dist-archive.sh", "scripts/build-mingw-layout.sh"] {
        let mode = std::fs::metadata(root().join(rel))
            .unwrap()
            .permissions()
            .mode();
        assert!(mode & 0o111 != 0, "{rel} is not executable");
        let r = Command::new("bash")
            .arg("-n")
            .arg(root().join(rel))
            .output()
            .unwrap();
        assert!(
            r.status.success(),
            "{rel}: {}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
    let r = python("scripts/dist-archive.py", &root(), &["--bogus"]);
    assert_eq!(r.code, 2, "{}", r.stderr);
}

// ---- FEAT-0347 R7b1: the external list of the archives (--external-out) ----

/// The sections of an external list in their order: the name and its files
/// (path -> SHA-256). Comment and empty lines are skipped.
fn external_sections(text: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let mut v: Vec<(String, BTreeMap<String, String>)> = Vec::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            v.push((name.to_string(), BTreeMap::new()));
            continue;
        }
        let (hash, rel) = line.split_once("  ").expect("a line of sha256sum");
        let (_, files) = v.last_mut().expect("a line inside a section");
        assert!(
            files.insert(rel.to_string(), hash.to_string()).is_none(),
            "{rel} twice in one section"
        );
    }
    v
}

/// Whether `rel` of an archive comes from the pinned llvm-mingw release: the
/// LLVM files (dist/llvm-tools.txt) and the mingw sysroot.
fn from_llvm_mingw(rel: &str) -> bool {
    rel.starts_with("libexec/llvm/") || rel.starts_with("lib/cirka/sysroot/x86_64-w64-mingw32/")
}

/// Unpacks the archive of `os` of `out` below `dir` and returns its tree.
fn unpack_archive(out: &Path, dir: &Path, suffix: &str, ext: &str) -> PathBuf {
    let top = format!("cirka-{ARCHIVE_VERSION}-{suffix}");
    let archive = out.join(format!("{top}.{ext}"));
    archive_input(&["unpack", archive.to_str().unwrap(), dir.to_str().unwrap()]);
    dir.join(top)
}

/// The real scan of an unpacked archive with the external list `external`,
/// a manifest that takes every file, the one licence text the fake products
/// carry, and the case's Open SDK lists.
fn scan_unpacked(case: &ArchiveCase, tree: &Path, os: &str, external: &Path) -> Out {
    let manifest = case.dir.join(format!("manifest-{os}"));
    std::fs::write(
        &manifest,
        format!("[{os}]\nREADME.txt\nbin/**\nlib/**\nlibexec/**\nshare/**\n"),
    )
    .unwrap();
    let licences = case.dir.join(format!("licences-{os}"));
    std::fs::write(&licences, format!("[{os}]\ncirka/LICENSE-MIT\n")).unwrap();
    let sdk = case.dir.join("open-sdk.files.sha256");
    let links = case.dir.join("open-sdk.symlinks");
    python(
        "scripts/dist-scan.py",
        &root(),
        &[
            "--tree",
            tree.to_str().unwrap(),
            "--kind",
            os,
            "--manifest",
            manifest.to_str().unwrap(),
            "--external",
            external.to_str().unwrap(),
            "--open-sdk",
            sdk.to_str().unwrap(),
            "--open-sdk-symlinks",
            links.to_str().unwrap(),
            "--licences",
            licences.to_str().unwrap(),
            "--z3-version",
            Z3_VERSION,
        ],
    )
}

#[test]
fn archives_write_the_external_list_of_the_files_of_the_pinned_llvm_mingw() {
    let case = ArchiveCase::new("arch-external");
    let list = case.dir.join("external.files.sha256");
    let out = case.run_ok("out", &["--external-out", list.to_str().unwrap()]);
    let text = std::fs::read_to_string(&list).unwrap();
    assert!(text.starts_with("# "), "{text}");
    let sections = external_sections(&text);
    let names: Vec<&str> = sections.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["linux", "windows", "macos"]);
    for ((name, files), (os, suffix, ext)) in sections.iter().zip(ARCHIVES) {
        assert_eq!(name.as_str(), os);
        // Exactly the files of llvm-mingw in the archive, with the hashes of
        // the members.
        let l = read_archive(&out, suffix, ext);
        let want: BTreeMap<String, String> = l
            .files
            .iter()
            .filter(|(rel, _)| from_llvm_mingw(rel))
            .map(|(rel, (_, sha))| (rel.clone(), sha.clone()))
            .collect();
        assert!(!want.is_empty(), "{os}");
        assert_eq!(files, &want, "{os}: the pinned files and their hashes");
        // Nothing of the products, the texts, z3 or the Open SDK; no link.
        for rel in files.keys() {
            for no in [
                "bin/",
                "share/",
                "README.txt",
                "libexec/z3",
                "lib/cirka/sysroot/macos",
                "lib/cirkalang/",
            ] {
                assert!(!rel.starts_with(no), "{os}: {rel}");
            }
            assert!(!l.links.contains_key(rel), "{os}: {rel}");
        }
    }
    // Two runs write the same bytes.
    let again = case.dir.join("external-again.files.sha256");
    case.run_ok("out2", &["--external-out", again.to_str().unwrap()]);
    assert_eq!(
        std::fs::read(&again).unwrap(),
        std::fs::read(&list).unwrap()
    );
    // The scan of each unpacked archive passes with the list (check 3 reads the
    // pinned files by their hash) ...
    let mut trees = Vec::new();
    for (os, suffix, ext) in ARCHIVES {
        let dir = case.dir.join(format!("unpacked-{os}"));
        let tree = unpack_archive(&out, &dir, suffix, ext);
        assert_scan_passes(&scan_unpacked(&case, &tree, os, &list));
        trees.push((os, tree));
    }
    // ... and one byte changed in a listed file is a hash mismatch.
    let (os, tree) = &trees[0];
    let rel = "libexec/llvm/bin/llvm-nm";
    let mut bytes = std::fs::read(tree.join(rel)).unwrap();
    bytes[0] ^= 1;
    std::fs::write(tree.join(rel), bytes).unwrap();
    let scan = scan_unpacked(&case, tree, os, &list);
    assert_scan_fails(&scan, "3", rel);
    assert!(
        scan.stdout.lines().any(
            |l| l == "FAIL 3 libexec/llvm/bin/llvm-nm: the hash differs from the external list"
        ),
        "{}",
        scan.stdout
    );
}

#[test]
fn archives_write_the_external_list_to_a_new_file_outside_the_output() {
    let case = ArchiveCase::new("arch-external-where");
    let taken = case.dir.join("taken.sha256");
    std::fs::write(&taken, "").unwrap();
    let inside = case.products().join("external.files.sha256");
    let nowhere = case.dir.join("no-such-dir").join("external.files.sha256");
    for (path, why) in [
        (&taken, "exists (the list is written to a new file)"),
        (&inside, "is inside --products "),
        (&nowhere, "is not a directory"),
    ] {
        let err = case.fails(2, &["--external-out", path.to_str().unwrap()]);
        assert!(err.contains("--external-out "), "{err}");
        assert!(err.contains(why), "{why}: {err}");
    }
    assert!(
        std::fs::read(&taken).unwrap().is_empty(),
        "the file was written"
    );
}

#[test]
fn archives_refuse_an_unclear_external_list_and_a_list_inside_the_output() {
    // A products tree that also holds a path of the pinned llvm-mingw release is
    // refused with the named line, exit 1, and neither the archives nor the
    // list are left.
    let case = ArchiveCase::new("arch-external-clash");
    let list = case.dir.join("external.files.sha256");
    let clash = "libexec/llvm/bin/llvm-nm";
    let product = case.products().join("linux").join(clash);
    std::fs::create_dir_all(product.parent().unwrap()).unwrap();
    std::fs::write(&product, b"a product\n").unwrap();
    archive_input(&["sums", case.products().join("linux").to_str().unwrap()]);
    let err = case.fails(
        1,
        &["--os", "linux", "--external-out", list.to_str().unwrap()],
    );
    assert!(
        err.contains(&format!(
            "{clash} comes from the pinned llvm-mingw release and from the products"
        )),
        "{err}"
    );
    assert!(
        err.contains("the external list (--external-out) cannot tell which"),
        "{err}"
    );
    assert!(!list.exists(), "the list was left");
    // --external-out below --out is a usage error (exit 2), and nothing is
    // written.
    let case = ArchiveCase::new("arch-external-in-out");
    std::fs::create_dir(case.dir.join("out")).unwrap();
    let inside = case.dir.join("out").join("external.files.sha256");
    let r = case.run("out", &["--external-out", inside.to_str().unwrap()]);
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("is inside --out "), "{}", r.stderr);
    assert!(!inside.exists(), "the list was written");
    assert_eq!(std::fs::read_dir(case.dir.join("out")).unwrap().count(), 0);
}

// ---- z3 and the Open SDK in the archives (FEAT-0347, unit R5b1) ----

/// The SHA-256 of `member` (below the top directory) of one of the case's
/// pinned zips, as the helper computes it (the macOS bin/z3 are real Mach-O
/// files, not text).
fn pinned_zip_sha(case: &ArchiveCase, file: &str, member: &str) -> String {
    let top = file.trim_end_matches(".zip");
    let zip = case.pin_path(file);
    let m = format!("{top}/{member}");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["sha256", zip.to_str().unwrap(), m.as_str()],
    );
    assert_eq!(r.code, 0, "sha256 {m}: {}", r.stderr);
    r.stdout.trim().to_string()
}

/// The slices of the fake lipo's fat file `member` of an archive, as
/// (architecture, SHA-256) in their order.
fn archive_fat_slices(out: &Path, suffix: &str, ext: &str, member: &str) -> Vec<(String, String)> {
    let path = out.join(format!("cirka-{ARCHIVE_VERSION}-{suffix}.{ext}"));
    let m = format!("cirka-{ARCHIVE_VERSION}-{suffix}/{member}");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["fat-sha256", path.to_str().unwrap(), m.as_str()],
    );
    assert_eq!(r.code, 0, "fat-sha256 {m}: {}", r.stderr);
    r.stdout
        .lines()
        .map(|l| {
            let (arch, sha) = l.split_once(' ').unwrap();
            (arch.to_string(), sha.to_string())
        })
        .collect()
}

/// The text of `member` (below the top directory) of one of the case's
/// pinned zips.
fn pinned_zip_text(case: &ArchiveCase, file: &str, member: &str) -> String {
    let top = file.trim_end_matches(".zip");
    let zip = case.pin_path(file);
    let m = format!("{top}/{member}");
    let r = python(
        ARCHIVE_HELPER,
        &root(),
        &["cat", zip.to_str().unwrap(), m.as_str()],
    );
    assert_eq!(r.code, 0, "cat {m}: {}", r.stderr);
    r.stdout
}

#[test]
fn archives_hold_z3_and_the_open_sdk_as_section_8_3_says() {
    let case = ArchiveCase::new("arch-z3-sdk");
    let r = case.run("out", &[]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let out = case.dir.join("out");
    let (sdk_files, sdk_links) = sdk_lists(&case);
    let sdk_prefix = format!("{SDK_BASE}/");
    let licence = pinned_zip_text(&case, Z3_LINUX_ZIP, "LICENSE.txt");
    for (os, suffix, ext) in ARCHIVES {
        let l = read_archive(&out, suffix, ext);
        if os == "windows" {
            // No z3.exe in the products: no z3, and never the Open SDK (8.3).
            for rel in l.files.keys() {
                assert!(!rel.contains("z3"), "{os}: {rel}");
                assert!(!rel.starts_with("lib/cirka/sysroot/macos"), "{os}: {rel}");
            }
            continue;
        }
        assert_eq!(l.files["libexec/z3"].0, 0o755, "{os}: libexec/z3");
        assert_eq!(
            archive_text(&out, suffix, ext, "share/licenses/z3/LICENSE.txt"),
            licence,
            "{os}: the licence of z3"
        );
        // The Open SDK is exactly the tree of the two lists, with its links
        // kept (one of them to a directory, one through it).
        let files: BTreeMap<String, String> = l
            .files
            .iter()
            .filter_map(|(f, (_, sha))| {
                f.strip_prefix(sdk_prefix.as_str())
                    .map(|r| (r.to_string(), sha.clone()))
            })
            .collect();
        assert_eq!(files, sdk_files, "{os}: the files of the Open SDK");
        let links: BTreeMap<String, String> = l
            .links
            .iter()
            .filter_map(|(f, t)| {
                f.strip_prefix(sdk_prefix.as_str())
                    .map(|r| (r.to_string(), t.clone()))
            })
            .collect();
        assert_eq!(links, sdk_links, "{os}: the links of the Open SDK");
        assert!(
            links.values().any(|t| t == "A"),
            "{os}: the link to a directory"
        );
        // Its empty directory is not kept (an archive holds the directories
        // above its files and links only; read_archive checks that).
        assert!(
            !l.dirs
                .contains(&format!("{SDK_BASE}/usr/share/licenses/open-sdk/libiconv")),
            "{os}"
        );
    }
    // The Linux archive holds the Linux zip's bin/z3 as it is.
    assert_eq!(
        archive_text(&out, "linux-x86_64", "tar.xz", "libexec/z3"),
        pinned_zip_text(&case, Z3_LINUX_ZIP, "bin/z3")
    );
    for want in [
        "windows: no z3.exe in the products",
        format!("{SDK_PIN_FILE}: 8 files and 4 links, the tree of").as_str(),
        format!("{Z3_LINUX_ZIP}: size and sha256 are the pin's").as_str(),
        format!("{SDK_PIN_FILE}: size and sha256 are the pin's").as_str(),
    ] {
        assert!(r.stdout.contains(want), "{want}: {}", r.stdout);
    }
}

#[test]
fn the_macos_z3_is_the_universal_of_the_two_zips_checked_slice_by_slice() {
    let case = ArchiveCase::new("arch-z3-universal");
    let r = case.run("out", &["--os", "macos"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let out = case.dir.join("out");
    assert_eq!(
        archive_fat_slices(&out, "macos-universal", "tar.xz", "libexec/z3"),
        vec![
            (
                "x86_64".to_string(),
                pinned_zip_sha(&case, Z3_X86_ZIP, "bin/z3")
            ),
            (
                "arm64".to_string(),
                pinned_zip_sha(&case, Z3_ARM_ZIP, "bin/z3")
            ),
        ]
    );
    // The two licences are the same text, copied once.
    let licence = pinned_zip_text(&case, Z3_X86_ZIP, "LICENSE.txt");
    assert_eq!(licence, pinned_zip_text(&case, Z3_ARM_ZIP, "LICENSE.txt"));
    assert_eq!(
        archive_text(
            &out,
            "macos-universal",
            "tar.xz",
            "share/licenses/z3/LICENSE.txt"
        ),
        licence
    );
    // The lipo's version (its first line that holds "version", as the real
    // one prints its name alone on line 1: plan risk 10), the checks of the
    // two slices before the lipo runs, and the check after it.
    let lipo = case.dir.join("lipo");
    for want in [
        format!(
            "llvm-lipo: {}: fake llvm-lipo version 23, mode good",
            lipo.display()
        ),
        format!("{Z3_X86_ZIP}: bin/z3: one thin x86_64 slice"),
        format!("{Z3_ARM_ZIP}: bin/z3: arm64 signature: SHA-256, 4096-byte pages, 2 pages match"),
        "the universal libexec/z3 holds x86_64 and arm64, each slice the bin/z3 of its zip"
            .to_string(),
    ] {
        assert!(r.stdout.contains(&want), "{want}: {}", r.stdout);
    }
    for not in ["lipo: fake-lipo", "a third line"] {
        assert!(!r.stdout.contains(not), "{not}: {}", r.stdout);
    }
}

#[test]
fn the_lipo_version_line_is_the_first_one_with_version_or_else_the_first_line() {
    // A lipo whose --version has no line with "version": its first line.
    let case = ArchiveCase::new("arch-lipo-no-version");
    let lipo = case.dir.join("lipo-no-version");
    let r = case.run("out", &["--os", "macos", "--lipo", lipo.to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let want = format!("llvm-lipo: {}: fake-lipo\n", lipo.display());
    assert!(r.stdout.contains(&want), "{}", r.stdout);
    assert!(!r.stdout.contains("nothing else"), "{}", r.stdout);
}

#[test]
fn the_default_lipo_is_llvm_lipo_23_when_it_is_on_path() {
    let case = ArchiveCase::new("arch-lipo-default");
    let bin = case.dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    // A copy made here would be open for writing in this process for a
    // moment, and the script runs it (BUG-0355).
    cirka_integration::write_executable(
        &bin.join("llvm-lipo-23"),
        std::fs::read(case.dir.join("lipo")).unwrap(),
        0o755,
    );
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = case.base("out", false);
    cmd.args(["--offline", "--epoch", "1700000000", "--os", "macos"])
        .env("PATH", path)
        .current_dir(&*case.dir);
    let r = out_of(cmd.output().unwrap());
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let want = format!(
        "llvm-lipo: {}: fake llvm-lipo version 23",
        bin.join("llvm-lipo-23").display()
    );
    assert!(r.stdout.contains(&want), "{}", r.stdout);
}

#[test]
fn the_windows_archive_takes_z3_exe_from_the_products_when_they_have_it() {
    let case = ArchiveCase::new("arch-win-z3");
    let r = case.run("out-none", &["--os", "windows"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stdout.contains("windows: no z3.exe in the products"),
        "{}",
        r.stdout
    );
    let l = read_archive(&case.dir.join("out-none"), "windows-x86_64", "zip");
    assert!(!l.files.contains_key("libexec/z3.exe"));
    // R6 puts it in the products (not executable here: the archive makes it
    // 0755), with z3's licence and the patch note (R6c) that
    // dist-products.sh arranges beside it.
    let dir = case.products().join("windows");
    std::fs::create_dir_all(dir.join("libexec")).unwrap();
    std::fs::write(dir.join("libexec/z3.exe"), "a z3.exe of R6\n").unwrap();
    std::fs::create_dir_all(dir.join("share/licenses/z3")).unwrap();
    std::fs::write(
        dir.join("share/licenses/z3/LICENSE.txt"),
        "z3: MIT License\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("share/licenses/z3/PATCHES.txt"),
        "exactly 1 replacements\n\n  src/a.h: x -> y\n",
    )
    .unwrap();
    archive_input(&["sums", dir.to_str().unwrap()]);
    let r = case.run("out", &["--os", "windows"]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stdout
            .contains("windows: libexec/z3.exe from the products"),
        "{}",
        r.stdout
    );
    assert!(
        r.stdout.contains(
            "windows: share/licenses/z3/LICENSE.txt, share/licenses/z3/PATCHES.txt from the products"
        ),
        "{}",
        r.stdout
    );
    let out = case.dir.join("out");
    let l = read_archive(&out, "windows-x86_64", "zip");
    assert_eq!(l.files["libexec/z3.exe"].0, 0o755);
    assert_eq!(
        archive_text(&out, "windows-x86_64", "zip", "libexec/z3.exe"),
        "a z3.exe of R6\n"
    );
    for (rel, text) in [
        ("share/licenses/z3/LICENSE.txt", "z3: MIT License\n"),
        (
            "share/licenses/z3/PATCHES.txt",
            "exactly 1 replacements\n\n  src/a.h: x -> y\n",
        ),
    ] {
        assert_eq!(l.files[rel].0, 0o644, "{rel}");
        assert_eq!(archive_text(&out, "windows-x86_64", "zip", rel), text);
    }
    // Nothing else changed: the same files as without it, and z3.exe with
    // its two texts.
    let mut want: BTreeSet<String> =
        read_archive(&case.dir.join("out-none"), "windows-x86_64", "zip")
            .files
            .into_keys()
            .collect();
    for rel in [
        "libexec/z3.exe",
        "share/licenses/z3/LICENSE.txt",
        "share/licenses/z3/PATCHES.txt",
    ] {
        want.insert(rel.to_string());
    }
    let got: BTreeSet<String> = l.files.keys().cloned().collect();
    assert_eq!(got, want);
}

#[test]
fn the_windows_archive_needs_no_z3_zip_no_open_sdk_and_no_lipo() {
    // The z3 zips and the Open SDK go into the Linux and macOS archives only
    // (8.3), and only the macOS archive runs the lipo.
    let case = ArchiveCase::new("arch-win-alone");
    for f in [Z3_LINUX_ZIP, Z3_X86_ZIP, Z3_ARM_ZIP, SDK_PIN_FILE] {
        std::fs::remove_file(case.pin_path(f)).unwrap();
    }
    let nowhere = case.dir.join("no-such-lipo");
    let nowhere = nowhere.to_str().unwrap();
    case.run_ok("out", &["--os", "windows", "--lipo", nowhere]);
    let case = ArchiveCase::new("arch-lin-nolipo");
    let r = case.run("out", &["--os", "linux", "--lipo", nowhere]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert!(!r.stdout.contains("llvm-lipo"), "{}", r.stdout);
    // The macOS archive needs it: a lipo that cannot be run is an error of
    // the arguments (exit 2), before anything is read.
    std::fs::remove_dir_all(case.dir.join("out")).unwrap();
    let err = case.fails(2, &["--os", "macos", "--lipo", nowhere]);
    assert!(
        err.contains("--lipo") && err.contains("cannot be run"),
        "{err}"
    );
}

#[test]
fn archive_refuses_a_wrong_z3_or_open_sdk_pin() {
    let case = ArchiveCase::new("arch-z3-pins");
    let pins = case.pins_text();
    let wrong = "0".repeat(64);
    for (file, header) in [
        (Z3_LINUX_ZIP, "[z3-4.8.16.linux-x86_64]"),
        (Z3_ARM_ZIP, "[z3-4.8.16.macos-arm64]"),
        (SDK_PIN_FILE, "[open-sdk.macos-universal]"),
    ] {
        let at = pins.find(header).unwrap();
        let key = "sha256 = \"";
        let sha_at = at + pins[at..].find(key).unwrap() + key.len();
        let good = &pins[sha_at..sha_at + 64];
        let text = format!("{}{wrong}{}", &pins[..sha_at], &pins[sha_at + 64..]);
        let bad = case.dir.join("pins-bad.toml");
        std::fs::write(&bad, text).unwrap();
        let err = case.fails(1, &["--pins", bad.to_str().unwrap()]);
        for want in [file, good, wrong.as_str(), "sha256 is"] {
            assert!(err.contains(want), "{file}: {want}: {err}");
        }
        // The size too.
        let size_at = at + pins[at..].find("size = ").unwrap();
        let end = size_at + pins[size_at..].find('\n').unwrap();
        let size: u64 = pins[size_at + "size = ".len()..end].parse().unwrap();
        let text = format!("{}size = {}{}", &pins[..size_at], size + 1, &pins[end..]);
        std::fs::write(&bad, text).unwrap();
        let err = case.fails(1, &["--pins", bad.to_str().unwrap()]);
        for want in [
            file.to_string(),
            format!("size is {size}"),
            format!("the pin says {}", size + 1),
        ] {
            assert!(err.contains(&want), "{file}: {want}: {err}");
        }
    }
    // A pin that is not there at all.
    let bad = case.dir.join("pins-missing.toml");
    std::fs::write(
        &bad,
        pins.replacen("[z3-4.8.16.macos-arm64]", "[z3-4.8.16.macos-other]", 1),
    )
    .unwrap();
    let err = case.fails(2, &["--pins", bad.to_str().unwrap()]);
    assert!(err.contains("no [z3-4.8.16.macos-arm64]"), "{err}");
}

#[test]
fn archive_refuses_a_z3_zip_without_one_bin_z3_and_one_licence() {
    // (kind, --os, the zip, what the refusal says).
    for (kind, os, file, reason) in [
        (
            "z3-no-bin",
            "linux",
            Z3_LINUX_ZIP,
            "0 members are bin/z3 below the top directory; a z3 zip has exactly one",
        ),
        (
            "z3-two-bin",
            "linux",
            Z3_LINUX_ZIP,
            "2 members are bin/z3 below the top directory; a z3 zip has exactly one",
        ),
        (
            "z3-bin-link",
            "linux",
            Z3_LINUX_ZIP,
            "bin/z3 is a link, not a regular file",
        ),
        (
            "z3-no-licence",
            "macos",
            Z3_X86_ZIP,
            "0 members are LICENSE.txt in the top directory",
        ),
        ("z3-licence-differs", "macos", Z3_ARM_ZIP, "differ"),
        // The bin/z3 of a macOS zip: one thin slice of its architecture, the
        // arm64 one with a signature that matches (checked before the lipo).
        (
            "z3-arm-unsigned",
            "macos",
            Z3_ARM_ZIP,
            "bin/z3: the arm64 slice has no code signature",
        ),
        (
            "z3-arm-bad-page",
            "macos",
            Z3_ARM_ZIP,
            "bin/z3: the arm64 slice's code signature does not match its contents: 1 of 2 pages differ",
        ),
        (
            "z3-arm-is-x86",
            "macos",
            Z3_ARM_ZIP,
            "bin/z3: is for cpu x86_64, not arm64",
        ),
        (
            "z3-arm-fat",
            "macos",
            Z3_ARM_ZIP,
            "bin/z3: holds 2 slices (arm64, x86_64), not one thin arm64 slice",
        ),
        (
            "z3-x86-is-arm",
            "macos",
            Z3_X86_ZIP,
            "bin/z3: is for cpu arm64, not x86_64",
        ),
        (
            "z3-x86-fat",
            "macos",
            Z3_X86_ZIP,
            "bin/z3: holds 2 slices (arm64, x86_64), not one thin x86_64 slice",
        ),
    ] {
        let case = ArchiveCase::with_bad(&format!("arch-{kind}"), Some(kind));
        let err = case.fails(1, &["--os", os]);
        for want in [file, reason] {
            assert!(err.contains(want), "{kind}: {want}: {err}");
        }
        assert!(!err.contains("Traceback"), "{kind}: {err}");
        if kind == "z3-licence-differs" {
            assert!(err.contains(Z3_X86_ZIP), "{kind}: {err}");
        }
    }
}

#[test]
fn archive_refuses_a_lipo_whose_slice_or_architectures_differ() {
    let case = ArchiveCase::new("arch-lipo-bad");
    let bad_slice = case.dir.join("lipo-bad-slice");
    let err = case.fails(1, &["--os", "macos", "--lipo", bad_slice.to_str().unwrap()]);
    for want in [
        "the universal z3: the arm64 slice",
        format!("is not bin/z3 of {Z3_ARM_ZIP}").as_str(),
    ] {
        assert!(err.contains(want), "{want}: {err}");
    }
    let bad_archs = case.dir.join("lipo-bad-archs");
    let err = case.fails(1, &["--os", "macos", "--lipo", bad_archs.to_str().unwrap()]);
    for want in ["-archs says 'x86_64'", "not exactly x86_64 and arm64"] {
        assert!(err.contains(want), "{want}: {err}");
    }
}

#[test]
fn archive_refuses_an_open_sdk_that_is_not_the_tree_of_the_lists() {
    // (kind, what the refusal says), with the pinned archive named.
    for (kind, reason) in [
        (
            "sdk-changed-file",
            "(1 difference: files: 0 missing, 0 extra, 1 changed; links: 0 missing, 0 extra, 0 changed); \
             the first 1: changed file './usr/include/stdio.h' (sha256 ",
        ),
        (
            "sdk-missing-file",
            "files: 1 missing, 0 extra, 0 changed; links: 0 missing, 0 extra, 0 changed); \
             the first 1: missing file './usr/include/stdio.h'",
        ),
        (
            "sdk-extra-file",
            "files: 0 missing, 1 extra, 0 changed; links: 0 missing, 0 extra, 0 changed); \
             the first 1: extra file './usr/include/extra.h'",
        ),
        (
            "sdk-link-target",
            "links: 0 missing, 0 extra, 1 changed); the first 1: changed link './usr/lib/libc.tbd' \
             (to '../include/stdio.h', the list says 'libSystem.B.tbd')",
        ),
        (
            "sdk-extra-link",
            "links: 0 missing, 1 extra, 0 changed); the first 1: extra link './usr/lib/libm.tbd'",
        ),
        (
            "sdk-hardlink",
            "member 'MacOSX11.3.sdk/bin/hard': is a hard link",
        ),
        (
            "sdk-top",
            "the top directory is 'Other.sdk', not MacOSX11.3.sdk",
        ),
        (
            "sdk-link-empty-dir",
            "member 'usr/lib/empty': is a symbolic link to '../share/licenses/open-sdk/libiconv', \
             a directory with no member below it",
        ),
    ] {
        let case = ArchiveCase::with_bad(&format!("arch-{kind}"), Some(kind));
        let err = case.fails(1, &["--os", "macos"]);
        for want in [SDK_PIN_FILE, reason] {
            assert!(err.contains(want), "{kind}: {want}: {err}");
        }
        assert!(!err.contains("Traceback"), "{kind}: {err}");
        // The Linux archive checks the same tree.
        if kind == "sdk-extra-file" {
            let err = case.fails(1, &["--os", "linux"]);
            assert!(err.contains("extra file './usr/include/extra.h'"), "{err}");
        }
    }
}

#[test]
fn an_open_sdk_refusal_gives_the_counts_and_the_first_10_differences() {
    let case = ArchiveCase::new("arch-sdk-many");
    let mut list = std::fs::read_to_string(case.dir.join("open-sdk.files.sha256")).unwrap();
    for i in 1..=12 {
        list.push_str(&format!("{}  ./usr/include/more{i:02}.h\n", "0".repeat(64)));
    }
    let path = case.dir.join("many.files.sha256");
    std::fs::write(&path, list).unwrap();
    let err = case.fails(
        1,
        &["--os", "macos", "--open-sdk-files", path.to_str().unwrap()],
    );
    assert!(
        err.contains("(12 differences: files: 12 missing, 0 extra, 0 changed; links: 0 missing, 0 extra, 0 changed); the first 10: "),
        "{err}"
    );
    for i in 1..=10 {
        assert!(
            err.contains(&format!("missing file './usr/include/more{i:02}.h'")),
            "{i}: {err}"
        );
    }
    for i in [11, 12] {
        assert!(!err.contains(&format!("more{i}.h")), "{i}: {err}");
    }
    // A list that is not in the form of dist/open-sdk.* is an error of the input.
    std::fs::write(&path, "not a line of sha256sum\n").unwrap();
    let err = case.fails(
        2,
        &["--os", "macos", "--open-sdk-files", path.to_str().unwrap()],
    );
    assert!(err.contains("line 1: not a line of the list"), "{err}");
    // A line of the links list with two arrows is unclear: which is the target?
    let links = case.dir.join("two-arrows.symlinks");
    std::fs::write(&links, "./usr/lib/libc.tbd -> libSystem.B.tbd -> more\n").unwrap();
    let err = case.fails(
        2,
        &[
            "--os",
            "macos",
            "--open-sdk-symlinks",
            links.to_str().unwrap(),
        ],
    );
    assert!(err.contains("line 1: more than one ' -> '"), "{err}");
}

// ---- scripts/dist-scan-archives.sh (FEAT-0347, R5c, fix round 1) ----
//
// The script is run as a workflow step runs it: a file with the call in it, under
// `bash --noprofile --norc -eo pipefail`. It scans the three archives with a fake
// `dist-scan.py` (`DIST_SCAN_PY_FOR_TESTS`, written by tests/dist/make_scan_inputs.py)
// that says, kind by kind, what the real scan would.

const SCAN_HELPER: &str = "tests/dist/make_scan_inputs.py";
const SCAN_VERSION: &str = "0.0.9";
const R7_LISTS: [&str; 3] = ["manifest.txt", "external.files.sha256", "licences.txt"];

struct ScanCase {
    dir: Tmp,
}

impl ScanCase {
    /// Three archives, a fake scan, and a lists directory holding `lists` (of
    /// R7's three) and the two lists of the Open SDK.
    fn new(name: &str, lists: &[&str]) -> ScanCase {
        let dir = fresh(name);
        for d in ["arch", "lists", "tmp"] {
            std::fs::create_dir(dir.join(d)).unwrap();
        }
        let arch = dir.join("arch");
        let r = python(
            SCAN_HELPER,
            &root(),
            &["archives", arch.to_str().unwrap(), SCAN_VERSION],
        );
        assert_eq!(r.code, 0, "{}", r.stderr);
        let r = python(SCAN_HELPER, &root(), &["fake", dir.to_str().unwrap()]);
        assert_eq!(r.code, 0, "{}", r.stderr);
        for f in ["open-sdk.files.sha256", "open-sdk.symlinks"] {
            std::fs::write(dir.join("lists").join(f), "").unwrap();
        }
        for f in lists {
            std::fs::write(dir.join("lists").join(f), "").unwrap();
        }
        ScanCase { dir }
    }

    /// The script under the shell of a workflow step; `plan` is what the fake
    /// scan does by kind (`linux:pass,windows:fail,macos:crash`).
    fn run(&self, plan: &str, options: &[&str]) -> Out {
        self.run_env(plan, options, &[])
    }

    /// The same with more environment variables (the workflow's GITHUB_REF and the
    /// like; GITHUB_REF and GITHUB_WORKFLOW_REF are removed unless given: the
    /// script no longer reads them, and the tests show that it does not).
    fn run_env(&self, plan: &str, options: &[&str], envs: &[(&str, &str)]) -> Out {
        let d = &self.dir;
        let mut call = format!(
            "'{}'",
            root().join("scripts/dist-scan-archives.sh").display()
        );
        for o in options {
            call.push_str(&format!(" {o}"));
        }
        call.push_str(&format!(
            " --lists '{}' '{}' '{}' {SCAN_VERSION}\n",
            d.join("lists").display(),
            d.join("arch").display(),
            d.join("logs").display()
        ));
        std::fs::write(d.join("step.sh"), call).unwrap();
        let _ = std::fs::remove_file(d.join("calls"));
        let r = Command::new("bash")
            .args(["--noprofile", "--norc", "-eo", "pipefail"])
            .arg(d.join("step.sh"))
            .current_dir(d.as_os_str())
            .env("TMPDIR", d.join("tmp"))
            .env_remove("GITHUB_REF")
            .env_remove("GITHUB_WORKFLOW_REF")
            .envs(envs.iter().copied())
            .env("DIST_SCAN_PY_FOR_TESTS", d.join("fake-dist-scan.py"))
            .env("FAKE_SCAN_CALLS", d.join("calls"))
            .env("FAKE_SCAN", plan)
            .output()
            .unwrap();
        out_of(r)
    }

    /// The kinds that the fake scan was called for, in order.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.join("calls"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.split(' ').next().unwrap().to_string())
            .collect()
    }

    fn call_lines(&self) -> String {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default()
    }

    fn log_file(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join("logs").join(name)).ok()
    }

    fn verdicts(&self) -> Vec<String> {
        self.log_file("verdicts")
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// The last line of the summary file: the verdict of the job.
    fn verdict_line(&self) -> String {
        let s = self.log_file("scan-summary.txt").expect("a summary file");
        s.lines().last().unwrap().to_string()
    }

    fn scan_logs(&self) -> Vec<String> {
        SCAN_KINDS
            .iter()
            .filter(|k| self.log_file(&format!("scan-{k}.log")).is_some())
            .map(|k| k.to_string())
            .collect()
    }
}

#[test]
fn scan_archives_in_strict_mode_passes_when_all_three_pass() {
    let c = ScanCase::new("scan-strict-pass", &R7_LISTS);
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(c.calls(), ["linux", "windows", "macos"]);
    assert_eq!(c.verdicts(), ["linux pass", "windows pass", "macos pass"]);
    assert_eq!(c.verdict_line(), "scan pass");
    assert_eq!(c.scan_logs(), ["linux", "windows", "macos"]);
    // The lists that the scan got are the real ones; the tree is the unpacked archive.
    let calls = c.call_lines();
    assert!(calls.contains("--manifest "), "{calls}");
    assert!(calls.contains("/lists/manifest.txt"), "{calls}");
    assert!(
        calls.contains(&format!("cirka-{SCAN_VERSION}-linux-x86_64 ")),
        "{calls}"
    );
    assert!(
        calls.contains(&format!("cirka-{SCAN_VERSION}-windows-x86_64 ")),
        "{calls}"
    );
    for (opt, list) in [
        ("--external", "external.files.sha256"),
        ("--licences", "licences.txt"),
        ("--open-sdk", "open-sdk.files.sha256"),
        ("--open-sdk-symlinks", "open-sdk.symlinks"),
    ] {
        let given = format!("{opt} {}", c.dir.join("lists").join(list).display());
        assert_eq!(calls.matches(&format!("{given} ")).count(), 3, "{calls}");
    }
    let lists = c.log_file("scan-lists.log").unwrap();
    assert!(lists.contains("strict scan with the lists of "), "{lists}");
    assert!(
        o.stdout.contains("strict scan with the lists of "),
        "{}",
        o.stdout
    );
}

#[test]
fn scan_archives_in_strict_mode_scans_all_three_kinds_and_then_fails_on_a_finding() {
    // A finding in the first kind does not stop the others (the step's shell has -e).
    for (plan, want) in [
        (
            "linux:fail,windows:pass,macos:pass",
            ["linux FAIL", "windows pass", "macos pass"],
        ),
        (
            "linux:pass,windows:fail,macos:pass",
            ["linux pass", "windows FAIL", "macos pass"],
        ),
        (
            "linux:fail,windows:fail,macos:fail",
            ["linux FAIL", "windows FAIL", "macos FAIL"],
        ),
    ] {
        let c = ScanCase::new("scan-strict-fail", &R7_LISTS);
        let o = c.run(plan, &[]);
        assert_eq!(o.code, 1, "{plan}: {}{}", o.stdout, o.stderr);
        assert_eq!(c.calls(), ["linux", "windows", "macos"], "{plan}");
        assert_eq!(c.scan_logs(), ["linux", "windows", "macos"], "{plan}");
        assert_eq!(c.verdicts(), want, "{plan}");
        assert_eq!(c.verdict_line(), "scan FAIL: the job fails", "{plan}");
        // The output of the failing scan is in its log and on stdout.
        let kind = want
            .iter()
            .find(|v| v.ends_with("FAIL"))
            .unwrap()
            .split(' ')
            .next()
            .unwrap();
        let log = c.log_file(&format!("scan-{kind}.log")).unwrap();
        assert!(log.contains("FAIL 1 a/b"), "{log}");
        assert!(o.stdout.contains("FAIL 1 a/b"), "{}", o.stdout);
    }
}

#[test]
fn scan_archives_reports_a_traceback_and_an_exit_of_2_as_errors() {
    for (plan, want) in [
        // A traceback exits 1 but ends with no summary line: not a finding.
        (
            "linux:crash,windows:pass,macos:pass",
            ["linux error", "windows pass", "macos pass"],
        ),
        (
            "linux:pass,windows:two,macos:pass",
            ["linux pass", "windows error", "macos pass"],
        ),
        // A finding and an error: the error decides.
        (
            "linux:fail,windows:pass,macos:crash",
            ["linux FAIL", "windows pass", "macos error"],
        ),
        // Exit 0 with no summary line, exit 1 with a summary of no failure.
        (
            "linux:nosummary,windows:badsummary,macos:pass",
            ["linux error", "windows error", "macos pass"],
        ),
    ] {
        let c = ScanCase::new("scan-strict-error", &R7_LISTS);
        let o = c.run(plan, &[]);
        assert_eq!(o.code, 2, "{plan}: {}{}", o.stdout, o.stderr);
        assert_eq!(c.calls(), ["linux", "windows", "macos"], "{plan}");
        assert_eq!(c.verdicts(), want, "{plan}");
        assert_eq!(c.verdict_line(), "scan error: the job fails", "{plan}");
    }
}

#[test]
fn scan_archives_refuses_any_missing_list_before_any_scan_and_names_each() {
    // None of R7's three lists, each one alone, and each two: exit 2 before any
    // scan, naming every missing list and no present one.
    let sets: [&[&str]; 7] = [
        &[],
        &["manifest.txt"],
        &["external.files.sha256"],
        &["licences.txt"],
        &["manifest.txt", "external.files.sha256"],
        &["manifest.txt", "licences.txt"],
        &["external.files.sha256", "licences.txt"],
    ];
    for present in sets {
        let c = ScanCase::new("scan-some-lists", present);
        let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
        assert_eq!(o.code, 2, "{present:?}: {}{}", o.stdout, o.stderr);
        let (_, named) = o
            .stderr
            .split_once("dist-scan-archives: missing from ")
            .unwrap_or_else(|| panic!("{present:?}: {}", o.stderr));
        for f in R7_LISTS {
            assert_eq!(
                named.contains(f),
                !present.contains(&f),
                "{present:?}: {f} in {named}"
            );
        }
        assert!(c.calls().is_empty(), "{present:?}: a scan ran");
        assert!(c.scan_logs().is_empty(), "{present:?}: a scan log");
        assert!(
            c.verdict_line().starts_with("scan error: missing from "),
            "{present:?}"
        );
    }
    // A missing list of the Open SDK is an error too, and is named.
    for gone in ["open-sdk.files.sha256", "open-sdk.symlinks"] {
        let c = ScanCase::new("scan-no-sdk-list", &R7_LISTS);
        std::fs::remove_file(c.dir.join("lists").join(gone)).unwrap();
        let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
        assert_eq!(o.code, 2, "{gone}: {}{}", o.stdout, o.stderr);
        assert!(o.stderr.contains(gone), "{gone}: {}", o.stderr);
        assert!(c.calls().is_empty(), "{gone}");
    }
}

/// With all three lists, a `FAIL` of any archive kind fails the job (exit 1,
/// after all three are scanned), and an error of any sort in any kind is
/// exit 2 (FEAT-0347 R7b2: there is no mode in which a finding passes).
#[test]
fn scan_archives_fails_on_a_finding_in_any_kind_and_errs_on_any_error_in_any_kind() {
    let plan_with = |kind: &str, what: &str| {
        SCAN_KINDS
            .iter()
            .map(|k| format!("{k}:{}", if *k == kind { what } else { "pass" }))
            .collect::<Vec<_>>()
            .join(",")
    };
    for kind in SCAN_KINDS {
        let c = ScanCase::new("scan-any-fail", &R7_LISTS);
        let plan = plan_with(kind, "fail");
        let o = c.run(&plan, &[]);
        assert_eq!(o.code, 1, "{plan}: {}{}", o.stdout, o.stderr);
        assert_eq!(c.calls(), ["linux", "windows", "macos"], "{plan}");
        assert_eq!(c.verdict_line(), "scan FAIL: the job fails", "{plan}");
        assert!(
            c.verdicts().contains(&format!("{kind} FAIL")),
            "{plan}: {:?}",
            c.verdicts()
        );
        for what in ["crash", "two", "nosummary", "badsummary"] {
            let c = ScanCase::new("scan-any-error", &R7_LISTS);
            let plan = plan_with(kind, what);
            let o = c.run(&plan, &[]);
            assert_eq!(o.code, 2, "{plan}: {}{}", o.stdout, o.stderr);
            assert_eq!(c.calls(), ["linux", "windows", "macos"], "{plan}");
            assert_eq!(c.verdict_line(), "scan error: the job fails", "{plan}");
            assert!(
                c.verdicts().contains(&format!("{kind} error")),
                "{plan}: {:?}",
                c.verdicts()
            );
        }
    }
    // A finding beside an error of another kind: the error decides.
    let c = ScanCase::new("scan-fail-and-error", &R7_LISTS);
    let o = c.run("linux:fail,windows:nosummary,macos:fail", &[]);
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert_eq!(c.verdict_line(), "scan error: the job fails");
}

/// `--allow-stand-ins` (the stand-in mode that R7b2 removed) is now an unknown
/// option: exit 2 with the usage line, before any scan, wherever it runs. The
/// script no longer looks at GITHUB_REF or GITHUB_WORKFLOW_REF: a tag and
/// release.yml get the same strict scan as a branch.
#[test]
fn scan_archives_refuses_the_removed_stand_in_option_as_an_unknown_one() {
    let usage = "usage: dist-scan-archives.sh [--lists DIR] [--pins FILE] ARCHIVES LOGS VERSION";
    let places: [(&str, Vec<(&str, &str)>); 4] = [
        ("a branch", vec![]),
        ("a tag", vec![("GITHUB_REF", "refs/tags/cirkalang-v0.1.1")]),
        (
            "release.yml",
            vec![(
                "GITHUB_WORKFLOW_REF",
                "owner/repo/.github/workflows/release.yml@refs/heads/main",
            )],
        ),
        (
            "ci.yml",
            vec![
                ("GITHUB_REF", "refs/heads/main"),
                (
                    "GITHUB_WORKFLOW_REF",
                    "owner/repo/.github/workflows/ci.yml@refs/heads/main",
                ),
            ],
        ),
    ];
    for (what, envs) in &places {
        for lists in [&[][..], &R7_LISTS[..]] {
            let c = ScanCase::new("scan-no-stand-ins", lists);
            let o = c.run_env(
                "linux:pass,windows:pass,macos:pass",
                &["--allow-stand-ins"],
                envs,
            );
            assert_eq!(o.code, 2, "{what}: {}{}", o.stdout, o.stderr);
            assert!(
                o.stderr
                    .contains("dist-scan-archives: unknown option --allow-stand-ins\n"),
                "{what}: {}",
                o.stderr
            );
            assert!(o.stderr.lines().any(|l| l == usage), "{what}: {}", o.stderr);
            assert!(c.calls().is_empty(), "{what}: a scan ran");
            assert!(c.scan_logs().is_empty(), "{what}: a scan log");
            assert!(c.log_file("scan-summary.txt").is_none(), "{what}");
        }
        // Without the option, the same place gets the strict scan with the lists.
        let c = ScanCase::new("scan-strict-anywhere", &R7_LISTS);
        let o = c.run_env("linux:pass,windows:fail,macos:pass", &[], envs);
        assert_eq!(o.code, 1, "{what}: {}{}", o.stdout, o.stderr);
        assert_eq!(c.calls(), ["linux", "windows", "macos"], "{what}");
        assert_eq!(c.verdict_line(), "scan FAIL: the job fails", "{what}");
    }
    // The script has no trace of the mode.
    let sh = read("scripts/dist-scan-archives.sh");
    for gone in [
        "allow_stand_ins",
        "--allow-stand-ins)",
        "standin",
        "GITHUB_REF",
    ] {
        assert!(!sh.contains(gone), "scripts/dist-scan-archives.sh: {gone}");
    }
}

#[test]
fn scan_archives_reports_an_archive_that_cannot_be_unpacked_and_scans_the_rest() {
    let c = ScanCase::new("scan-no-archive", &R7_LISTS);
    std::fs::remove_file(
        c.dir
            .join(format!("arch/cirka-{SCAN_VERSION}-windows-x86_64.zip")),
    )
    .unwrap();
    std::fs::write(
        c.dir
            .join(format!("arch/cirka-{SCAN_VERSION}-macos-universal.tar.xz")),
        b"not an archive",
    )
    .unwrap();
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert_eq!(c.calls(), ["linux"]);
    assert_eq!(c.verdicts(), ["linux pass", "windows error", "macos error"]);
    let log = c.log_file("scan-windows.log").unwrap();
    assert!(log.contains("cannot unpack"), "{log}");
    assert_eq!(c.verdict_line(), "scan error: the job fails");
}

#[test]
fn scan_archives_refuses_bad_arguments_and_is_an_executable_script() {
    use std::os::unix::fs::PermissionsExt;
    let rel = "scripts/dist-scan-archives.sh";
    let mode = std::fs::metadata(root().join(rel))
        .unwrap()
        .permissions()
        .mode();
    assert!(mode & 0o111 != 0, "{rel} is not executable");
    let script = root().join(rel);
    let c = ScanCase::new("scan-usage", &R7_LISTS);
    let arch = c.dir.join("arch");
    let logs = c.dir.join("logs");
    let run = |args: &[&str]| {
        out_of(
            Command::new("bash")
                .arg(&script)
                .args(args)
                .env("TMPDIR", c.dir.join("tmp"))
                .env_remove("DIST_SCAN_PY_FOR_TESTS")
                .output()
                .unwrap(),
        )
    };
    let bad: [&[&str]; 5] = [
        &[],
        &[arch.to_str().unwrap(), logs.to_str().unwrap()],
        &[
            "--bogus",
            arch.to_str().unwrap(),
            logs.to_str().unwrap(),
            "0.0.9",
        ],
        &[arch.to_str().unwrap(), logs.to_str().unwrap(), "0.0"],
        &["/no/such/dir", logs.to_str().unwrap(), "0.0.9"],
    ];
    for args in bad {
        let o = run(args);
        assert_eq!(o.code, 2, "{args:?}: {}{}", o.stdout, o.stderr);
    }
    // The real scan is the default: it reads the empty lists and exits 2 (no manifest
    // section for the kind), which is an error and not a finding.
    let o = run(&[
        "--lists",
        c.dir.join("lists").to_str().unwrap(),
        arch.to_str().unwrap(),
        logs.to_str().unwrap(),
        SCAN_VERSION,
    ]);
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert_eq!(
        c.verdicts(),
        ["linux error", "windows error", "macos error"]
    );
}

/// Replace the archive of `kind` by an odd one (tests/dist/make_scan_inputs.py `odd`).
fn odd_archive(c: &ScanCase, kind: &str, what: &str) {
    let r = python(
        SCAN_HELPER,
        &root(),
        &[
            "odd",
            c.dir.join("arch").to_str().unwrap(),
            SCAN_VERSION,
            kind,
            what,
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
}

#[test]
fn scan_archives_refuses_a_member_outside_the_top_directory() {
    for (kind, what, say) in [
        ("linux", "extra", "entries other than"),
        ("windows", "extra", "entries other than"),
        ("macos", "toplink", "is a link"),
    ] {
        let c = ScanCase::new("scan-odd-archive", &R7_LISTS);
        odd_archive(&c, kind, what);
        let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
        assert_eq!(o.code, 2, "{kind} {what}: {}{}", o.stdout, o.stderr);
        // The odd kind is an error and is not scanned; the others still are.
        let want: Vec<String> = SCAN_KINDS
            .iter()
            .map(|k| format!("{k} {}", if *k == kind { "error" } else { "pass" }))
            .collect();
        assert_eq!(c.verdicts(), want, "{kind} {what}");
        let expect_calls: Vec<&str> = SCAN_KINDS.iter().copied().filter(|k| *k != kind).collect();
        assert_eq!(c.calls(), expect_calls, "{kind} {what}");
        let log = c.log_file(&format!("scan-{kind}.log")).unwrap();
        assert!(log.contains(say), "{kind} {what}: {log}");
        assert_eq!(c.verdict_line(), "scan error: the job fails");
    }
}

#[test]
fn scan_archives_accepts_a_top_directory_entry_or_none() {
    // The helper's default zip has no entry of its own for the top directory.
    let c = ScanCase::new("scan-top-none", &R7_LISTS);
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 0, "no top entry: {}{}", o.stdout, o.stderr);
    // A tar.xz whose first member is the top directory itself.
    let c = ScanCase::new("scan-top-first", &R7_LISTS);
    odd_archive(&c, "linux", "topdir");
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 0, "top first: {}{}", o.stdout, o.stderr);
    assert!(
        c.verdicts().iter().all(|v| !v.contains("error")),
        "{:?}",
        c.verdicts()
    );
    assert_eq!(c.calls(), ["linux", "windows", "macos"]);
}

#[test]
fn scan_archives_logs_the_scanner_path_when_it_is_not_dist_scan_py() {
    let c = ScanCase::new("scan-path-log", &R7_LISTS);
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let fake = c.dir.join("fake-dist-scan.py");
    let lists = c.log_file("scan-lists.log").unwrap();
    assert!(
        lists.contains(fake.to_str().unwrap()) && lists.contains("DIST_SCAN_PY_FOR_TESTS"),
        "{lists}"
    );
    assert!(lists.contains("strict scan"), "{lists}");
    assert!(o.stdout.contains(fake.to_str().unwrap()), "{}", o.stdout);
}

/// The release workflow never scans with stand-ins, or with another scan than
/// dist-scan.py (rule u-no-stand-ins).
#[test]
fn the_checker_fails_a_release_workflow_that_scans_with_stand_ins() {
    for (what, text) in [
        ("the option", "--allow-stand-ins"),
        ("a spelling of it", "--allow-Stand_Ins"),
        ("a stand in", "stand in"),
        ("the variable", "DIST_SCAN_PY_FOR_TESTS"),
        ("the option in a value, last", "ARGS=--allow-stand-ins"),
    ] {
        assert_fails(
            what,
            &mutate(
                "scan: not built yet (FEAT-0347 unit R2 and R7)",
                &format!("scan: not built yet {text}"),
            ),
            "u-no-stand-ins",
        );
    }
    // `stand-in` is a word: these are not one, and the four spellings above still are.
    for (what, text) in [
        ("outstanding", "echo outstanding"),
        ("long-standing", "echo long-standing"),
        ("a longer word", "standings instandin"),
    ] {
        let o = check_text(&mutate(
            "scan: not built yet (FEAT-0347 unit R2 and R7)",
            &format!("scan: not built yet {text}"),
        ));
        assert_eq!(o.code, 0, "{what}: {}{}", o.stdout, o.stderr);
    }
    // The failure says which line matched.
    let o = check_text(&mutate(
        "scan: not built yet (FEAT-0347 unit R2 and R7)",
        "scan: not built yet --allow-stand-ins",
    ));
    assert!(
        o.stdout.contains("in the line") && o.stdout.contains("not built yet --allow-stand-ins"),
        "{}",
        o.stdout
    );
    // The real workflow has neither. The option no longer exists (FEAT-0347
    // R7b2): ci.yml does not pass it either, and the rule stays as a guard.
    let o = check_text(&read(RELEASE));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert!(!read(".github/workflows/ci.yml").contains("--allow-stand-ins"));
}

// ---- FEAT-0347 R7b1: the pinned z3 version of the scan ----

/// dist/pins.toml with the `version` of [z3-4.8.16-source] set to `version`.
fn pins_with_source_version(version: &str) -> String {
    let pins = read("dist/pins.toml");
    let from = format!("[z3-4.8.16-source]\nversion = \"{Z3_VERSION}\"");
    assert_eq!(pins.matches(&from).count(), 1, "dist/pins.toml: {from}");
    pins.replace(
        &from,
        &format!("[z3-4.8.16-source]\nversion = \"{version}\""),
    )
}

#[test]
fn scan_archives_gives_each_scan_the_pinned_z3_version() {
    let c = ScanCase::new("scan-z3-version", &R7_LISTS);
    let o = c.run("linux:pass,windows:pass,macos:pass", &[]);
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    let calls = c.call_lines();
    assert_eq!(
        calls
            .matches(&format!(" --z3-version {Z3_VERSION}\n"))
            .count(),
        3,
        "{calls}"
    );
    let lists = c.log_file("scan-lists.log").unwrap();
    assert!(
        lists.contains(&format!("the pinned z3 version is {Z3_VERSION} ")),
        "{lists}"
    );
    // Two groups that differ, a version that is not N.N.N, and a missing pins
    // file: exit 2 before any scan, with the reason.
    for (why, version, reason) in [
        (
            "the groups differ",
            Some("4.8.17"),
            "the versions of [z3-4.8.16] and [z3-4.8.16-source] differ",
        ),
        (
            "not three numbers",
            Some("4.8"),
            "[z3-4.8.16-source] has no version of three numbers",
        ),
        (
            "no pins file",
            None,
            "the pins file cannot be read: FileNotFoundError",
        ),
    ] {
        let c = ScanCase::new("scan-z3-pins", &R7_LISTS);
        let pins = c.dir.join("pins.toml");
        if let Some(v) = version {
            std::fs::write(&pins, pins_with_source_version(v)).unwrap();
        }
        let opt = format!("--pins '{}'", pins.display());
        let o = c.run("linux:pass,windows:pass,macos:pass", &[opt.as_str()]);
        assert_eq!(o.code, 2, "{why}: {}{}", o.stdout, o.stderr);
        assert!(c.calls().is_empty(), "{why}");
        assert!(o.stderr.contains(reason), "{why}: {}", o.stderr);
        assert!(
            o.stderr
                .contains("dist-scan-archives: the pinned z3 version cannot be read from "),
            "{why}: {}",
            o.stderr
        );
    }
}

#[test]
fn scan_archives_reads_the_z3_version_of_the_two_pinned_z3_groups() {
    // The groups that the script reads are those of the z3 zips (Z3_GROUP of
    // dist-archive.py) and of the Windows z3's source; both are in the pins,
    // with the version the tests give the scan.
    let sh = read("scripts/dist-scan-archives.sh");
    assert!(
        sh.contains("GROUPS = (\"z3-4.8.16\", \"z3-4.8.16-source\")"),
        "scripts/dist-scan-archives.sh: the groups"
    );
    assert!(
        sh.contains("--licences \"$licences\" --z3-version \"$z3_version\""),
        "scripts/dist-scan-archives.sh: the scan's --z3-version"
    );
    assert!(read("scripts/dist-archive.py").contains("\nZ3_GROUP = \"z3-4.8.16\"\n"));
    let pins = read("dist/pins.toml");
    for group in ["z3-4.8.16", "z3-4.8.16-source"] {
        let head = format!("[{group}]");
        assert_eq!(
            pins.lines().filter(|l| *l == head).count(),
            1,
            "dist/pins.toml: {head}"
        );
        let with = format!("{head}\nversion = \"{Z3_VERSION}\"\n");
        assert!(pins.contains(&with), "dist/pins.toml: {with}");
    }
}

// ---- FEAT-0347 R7b2: the three real lists of R7 ----
//
// dist/manifest.txt, dist/external.files.sha256 and dist/licences.txt, read as
// they are: no archive is needed.

const LISTS_HELPER: &str = "tests/dist/check_lists.py";

/// tests/dist/check_lists.py on the lists of `dir`, with the roots of lib_roots().
fn check_lists(dir: &Path) -> Out {
    let roots = lib_root_names();
    let mut args = vec![dir.to_str().unwrap()];
    args.extend(roots.iter().map(String::as_str));
    python(LISTS_HELPER, &root(), &args)
}

/// The lines of the section `[kind]` of a list of R7 (no comment, no blank line).
fn section_lines(text: &str, kind: &str) -> Vec<String> {
    let head = format!("[{kind}]");
    text.lines()
        .skip_while(|l| *l != head)
        .skip(1)
        .take_while(|l| !(l.starts_with('[') && l.ends_with(']')))
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// `text` with `from` replaced by `to` in the section `[kind]` of a list of R7,
/// where `from` is exactly once.
fn in_section(text: &str, kind: &str, from: &str, to: &str) -> String {
    let head = format!("\n[{kind}]\n");
    let start = text
        .find(&head)
        .unwrap_or_else(|| panic!("no section [{kind}]"))
        + head.len();
    let end = text[start..]
        .find("\n[")
        .map_or(text.len(), |i| start + i + 1);
    let section = &text[start..end];
    assert_eq!(section.matches(from).count(), 1, "[{kind}]: {from:?}");
    format!(
        "{}{}{}",
        &text[..start],
        section.replacen(from, to, 1),
        &text[end..]
    )
}

/// The lists agree with each other and with lib_roots() (check_lists.py, which
/// reads them with the scan's own readers); a copy with one defect fails with
/// the line of that defect and no other.
#[test]
fn the_lists_of_r7_agree_with_each_other_and_with_lib_roots() {
    let o = check_lists(&root().join("dist"));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
    assert_eq!(o.stderr, "");
    assert!(o.stdout.starts_with("ok "), "{}", o.stdout);
    let manifest = read("dist/manifest.txt");
    let licences = read("dist/licences.txt");
    let external = read("dist/external.files.sha256");
    let gone = format!("lib/cirkalang/{}/**", lib_root_names()[0]);
    let example = section_lines(&manifest, "linux")
        .into_iter()
        .find(|l| l.starts_with("share/examples/"))
        .expect("an example in the manifest's [linux]");
    let last_windows = section_lines(&licences, "windows")
        .pop()
        .expect("the licence list's [windows]");
    let cases: [(&str, String, String, String); 4] = [
        (
            "a licence path that the manifest does not allow",
            manifest.clone(),
            in_section(
                &licences,
                "linux",
                "z3/LICENSE.txt\n",
                "z3/LICENSE.txt\nzz-extra/LICENSE.txt\n",
            ),
            "linux: licence path share/licenses/zz-extra/LICENSE.txt is not allowed by the manifest"
                .to_string(),
        ),
        (
            "a missing lib/cirkalang root",
            in_section(&manifest, "linux", &format!("{gone}\n"), ""),
            licences.clone(),
            format!("linux: the manifest has no line {gone}"),
        ),
        (
            "an extra *",
            in_section(
                &manifest,
                "linux",
                &format!("{example}\n"),
                "share/examples/*\n",
            ),
            licences.clone(),
            "linux: manifest line share/examples/* has a * (only lib/cirkalang/<root>/** and the Open SDK line may)"
                .to_string(),
        ),
        (
            "a windows z3 licence path",
            manifest.clone(),
            in_section(
                &licences,
                "windows",
                &format!("{last_windows}\n"),
                &format!("{last_windows}\nz3/LICENSE.txt\n"),
            ),
            "windows: the licence list has z3/LICENSE.txt (the Windows archive may lack z3)"
                .to_string(),
        ),
    ];
    for (what, m, l, want) in cases {
        let d = fresh("lists-defect");
        std::fs::write(d.join("manifest.txt"), m).unwrap();
        std::fs::write(d.join("licences.txt"), l).unwrap();
        std::fs::write(d.join("external.files.sha256"), external.as_bytes()).unwrap();
        let o = check_lists(&d);
        assert_eq!(o.code, 1, "{what}: {}{}", o.stdout, o.stderr);
        assert_eq!(
            o.stdout.lines().collect::<Vec<_>>(),
            [want.as_str()],
            "{what}"
        );
        assert_eq!(o.stderr, "", "{what}");
    }
}

/// The `version` of [z3-4.8.16] and of [z3-4.8.16-source] in dist/pins.toml,
/// which must be the same: the `--z3-version` that scripts/dist-scan-archives.sh
/// reads there for the scan.
fn pinned_z3_version() -> String {
    let pins = read("dist/pins.toml");
    let version_of = |group: &str| -> String {
        let head = format!("[{group}]");
        let mut lines = pins.lines().skip_while(|l| *l != head);
        assert_eq!(lines.next(), Some(head.as_str()), "dist/pins.toml: {head}");
        lines
            .take_while(|l| !l.starts_with('['))
            .find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"'))
            .unwrap_or_else(|| panic!("dist/pins.toml: no version in {head}"))
            .to_string()
    };
    let version = version_of("z3-4.8.16");
    assert_eq!(version, version_of("z3-4.8.16-source"), "the two z3 groups");
    version
}

/// The real lists pass the Windows archive of the skip path (no z3.exe, no z3
/// texts), made of text files, and fail an extra file (check 1) and a missing
/// licence text (check 6), each on that path only. The pinned files of the
/// external list cannot be made of text: the tree has a text file at each path
/// of its [windows] section, and the scan gets a copy of the real list in which
/// those lines have the hashes of the text files (the same paths; the header
/// and the other sections unchanged). Without them, check 3 would fail each
/// listed path that the tree lacks.
#[test]
fn the_real_lists_pass_a_windows_tree_without_z3_and_fail_an_extra_file() {
    let d = fresh("real-lists-windows");
    let tree = d.join("tree");
    let put = |rel: &str, body: &str| {
        let p = tree.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    };
    let manifest = read("dist/manifest.txt");
    let licences = section_lines(&read("dist/licences.txt"), "windows");
    put(
        "README.txt",
        "CirkaLang for Windows: the README of a test tree\n",
    );
    for p in &licences {
        put(
            &format!("share/licenses/{p}"),
            &format!("a licence text of the test: {p}\n"),
        );
    }
    let examples: Vec<String> = section_lines(&manifest, "windows")
        .into_iter()
        .filter(|l| l.starts_with("share/examples/"))
        .collect();
    assert!(
        !examples.is_empty(),
        "the manifest's [windows] has no example"
    );
    for e in &examples {
        put(e, "an example of the test\n");
    }
    put("lib/cirkalang/std/Test.cirka", "a module of the test\n");
    let mut external = String::new();
    let mut section = String::new();
    let mut pinned = 0;
    for line in read("dist/external.files.sha256").lines() {
        if line.starts_with('[') {
            section = line.to_string();
        }
        match line.split_once("  ") {
            Some((hash, rel)) if section == "[windows]" && !line.starts_with('#') => {
                assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()), "{line}");
                let body = format!("a text in place of the pinned file {rel}\n");
                put(rel, &body);
                external.push_str(&format!("{}  {rel}\n", sha256(body.as_bytes())));
                pinned += 1;
            }
            _ => {
                external.push_str(line);
                external.push('\n');
            }
        }
    }
    assert!(pinned > 0, "the external list's [windows] is empty");
    let external_copy = d.join("external.files.sha256");
    std::fs::write(&external_copy, external).unwrap();
    let dist = |f: &str| root().join("dist").join(f).to_str().unwrap().to_string();
    let args: Vec<String> = vec![
        "--tree".into(),
        tree.to_str().unwrap().into(),
        "--kind".into(),
        "windows".into(),
        "--manifest".into(),
        dist("manifest.txt"),
        "--external".into(),
        external_copy.to_str().unwrap().into(),
        "--open-sdk".into(),
        dist("open-sdk.files.sha256"),
        "--open-sdk-symlinks".into(),
        dist("open-sdk.symlinks"),
        "--licences".into(),
        dist("licences.txt"),
        "--z3-version".into(),
        pinned_z3_version(),
    ];
    let scan = || {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        python("scripts/dist-scan.py", &root(), &refs)
    };
    // The skip path: no z3.exe and no z3 texts. It passes, and every check but
    // those that do not apply (4c, 6a) says ok.
    assert!(!tree.join("libexec/z3.exe").exists());
    assert!(!tree.join("share/licenses/z3").exists());
    let o = scan();
    assert_scan_passes(&o);
    for check in ["1", "2", "3", "4a", "4b", "4d", "5", "6", "6b", "links"] {
        let ok = format!("ok {check}");
        assert!(o.stdout.lines().any(|l| l == ok), "{ok}: {}", o.stdout);
    }
    // An extra file: check 1 on that path only.
    put("share/examples/extra.txt", "not in the manifest\n");
    let o = scan();
    assert_eq!(o.code, 1, "{}{}", o.stdout, o.stderr);
    assert_eq!(
        fail_lines(&o),
        ["FAIL 1 share/examples/extra.txt: not in the manifest section of this kind"],
        "{}",
        o.stdout
    );
    std::fs::remove_file(tree.join("share/examples/extra.txt")).unwrap();
    // Each licence text of the list, removed alone: check 6 on that path only.
    for p in &licences {
        let rel = format!("share/licenses/{p}");
        let file = tree.join(&rel);
        let body = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let o = scan();
        assert_eq!(o.code, 1, "{rel}: {}{}", o.stdout, o.stderr);
        let lines = fail_lines(&o);
        assert_eq!(lines.len(), 1, "{rel}: {}", o.stdout);
        assert!(
            lines[0].starts_with(&format!("FAIL 6 {rel}: missing")),
            "{rel}: {}",
            o.stdout
        );
        std::fs::write(file, body).unwrap();
    }
    assert_scan_passes(&scan());
}

// ---- FEAT-0347 R7b1: scripts/dist-local-check.py, the count-only check of the remote values ----
//
// The env file is a fake of the tests (never the real .env): fake values (one
// that fills a string by itself, and one that does not), one with backslashes, an
// empty one, and keys that the check ignores.

const LOCAL_ENV: &str = r#"# a fake env file of the tests: no real value
CIRKA_UID=1000
export CIRKA_REMOTE_MAC_HOST=qzxw
CIRKA_REMOTE_MAC_WORKDIR="fakeworkdirname"
CIRKA_REMOTE_WIN_HOST=
  CIRKA_REMOTE_WIN_WORKDIR='D:\fake\cwork'
OTHER_REMOTE_HOST=zzkq
"#;

/// The fake values (and the slash form of the one with backslashes), which no
/// line of the output or of the errors may hold, in any case.
const LOCAL_VALUES: [&str; 5] = [
    "qzxw",
    "fakeworkdirname",
    r"D:\fake\cwork",
    "D:/fake/cwork",
    "zzkq",
];

/// The top directory of the fake tree (as the archive's top directory).
const LOCAL_TOP: &str = "cirka-0.0.9-linux-x86_64";

/// The names of the files and directories of the tests, which no line of the
/// output or of the errors may hold either.
const LOCAL_NAMES: [&str; 10] = [
    LOCAL_TOP,
    "notes.txt",
    "ours.exe",
    "pinned.so",
    "libexec",
    "notes-qzxw.txt",
    "link",
    "tree",
    "fake.env",
    "pinned.sha256",
];

struct LocalCase {
    dir: Tmp,
}

impl LocalCase {
    fn new(name: &str) -> LocalCase {
        let dir = fresh(name);
        std::fs::create_dir_all(dir.join("tree").join(LOCAL_TOP)).unwrap();
        std::fs::write(dir.join("fake.env"), LOCAL_ENV).unwrap();
        LocalCase { dir }
    }

    /// Gives the check another fake env file.
    fn set_env(&self, text: &str) {
        std::fs::write(self.dir.join("fake.env"), text).unwrap();
    }

    /// The argument: the directory that the archive was unpacked into.
    fn tree(&self) -> PathBuf {
        self.dir.join("tree")
    }

    fn put(&self, rel: &str, data: &[u8]) {
        let p = self.tree().join(LOCAL_TOP).join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
    }

    fn symlink(&self, rel: &str, target: &str) {
        let p = self.tree().join(LOCAL_TOP).join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, p).unwrap();
    }

    /// The bytes of a minimal ELF (`elf`) or PE (`pe`) of the helper, with
    /// `tail` at its end.
    fn binary(&self, kind: &str, tail: &[u8]) -> Vec<u8> {
        let p = self.dir.join(format!("base-{kind}"));
        let arg: &str = if kind == "pe" {
            "KERNEL32.dll"
        } else {
            "GLIBC_2.34"
        };
        make_input(kind, &p, &[arg]);
        let mut bytes = std::fs::read(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        bytes.extend_from_slice(tail);
        bytes
    }

    /// A --pinned list that holds the hash of `data` at `rel`.
    fn pinned(&self, rel: &str, data: &[u8]) -> PathBuf {
        let p = self.dir.join("pinned.sha256");
        std::fs::write(&p, format!("# pinned\n[linux]\n{}  {rel}\n", sha256(data))).unwrap();
        p
    }

    /// The check on the tree, with `extra` before it.
    fn run(&self, extra: &[&str]) -> Out {
        let env = self.dir.join("fake.env");
        let tree = self.tree();
        let mut args = vec!["--env", env.to_str().unwrap()];
        args.extend_from_slice(extra);
        args.push(tree.to_str().unwrap());
        local_check(&args)
    }
}

fn local_check(args: &[&str]) -> Out {
    let out = python("scripts/dist-local-check.py", &root(), args);
    assert_local_quiet(&out);
    out
}

/// No line of the output or of the errors holds a value, a path or a file name.
fn assert_local_quiet(out: &Out) {
    for text in [&out.stdout, &out.stderr] {
        let low = text.to_lowercase();
        for v in LOCAL_VALUES {
            assert!(!low.contains(&v.to_lowercase()), "a value was printed");
        }
        for name in LOCAL_NAMES {
            assert!(!text.contains(name), "a file name was printed: {name}");
        }
        assert!(
            !text.contains('/') && !text.contains('\\'),
            "a path was printed"
        );
        assert!(!text.contains("Traceback"), "a traceback was printed");
    }
}

/// The output of a run: the counts of the three searched keys (in the order of
/// the env file, the empty one between them), the binary-data line, and one
/// `checked:` line; the exit status follows from the counts.
fn assert_local_counts(out: &Out, counts: [usize; 3], binary: usize) {
    let want = format!(
        "CIRKA_REMOTE_MAC_HOST: {} files\n\
         CIRKA_REMOTE_MAC_WORKDIR: {} files\n\
         CIRKA_REMOTE_WIN_HOST: empty, not searched\n\
         CIRKA_REMOTE_WIN_WORKDIR: {} files\n\
         binary data outside strings in pinned files and z3: {binary} files\n",
        counts[0], counts[1], counts[2]
    );
    assert!(
        out.stdout.starts_with(&want),
        "want:\n{want}got:\n{}{}",
        out.stdout,
        out.stderr
    );
    let rest = &out.stdout[want.len()..];
    assert!(
        rest.starts_with("checked: ") && rest.lines().count() == 1,
        "{}",
        out.stdout
    );
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let code = i32::from(counts.iter().any(|n| *n > 0));
    assert_eq!(out.code, code, "{}", out.stdout);
}

/// `text` as UTF-16LE between two zero code units.
fn local_wide(text: &str) -> Vec<u8> {
    [vec![0u8, 0], utf16le(text), vec![0u8, 0]].concat()
}

/// `inner` between two zero bytes.
fn local_nul(inner: &[u8]) -> Vec<u8> {
    [&[0u8][..], inner, &[0u8][..]].concat()
}

/// The UTF-16LE bytes of code units (lone surrogates included), between two
/// zero code units.
fn local_wide_units(units: &[u16]) -> Vec<u8> {
    let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
    [vec![0u8, 0], bytes, vec![0u8, 0]].concat()
}

/// The fake value `qzxw` as UTF-16 code units, with `before` and `after` around it.
fn local_units_around(before: &[u16], after: &[u16]) -> Vec<u16> {
    let mut units = before.to_vec();
    units.extend("qzxw".encode_utf16());
    units.extend_from_slice(after);
    units
}

/// The check on one binary of the fake tree that holds `tail` after its
/// header (`kind` is "elf" or "pe"): a tolerant binary when `pinned` (its hash
/// is in a `--pinned` list), else one of ours.
fn local_binary_run(name: &str, kind: &str, tail: &[u8], pinned: bool) -> Out {
    let c = LocalCase::new(name);
    let data = c.binary(kind, tail);
    c.put("lib/file.bin", &data);
    let list = c.pinned("lib/file.bin", &data);
    if pinned {
        c.run(&["--pinned", list.to_str().unwrap()])
    } else {
        c.run(&[])
    }
}

/// Each tail in a tolerant binary and in one of ours: `inside` says whether
/// the match is inside a string. Inside, it counts in both; outside, it counts
/// in ours only and is binary data in the tolerant one.
fn assert_local_strings(kind: &str, cases: &[(&str, Vec<u8>, bool)]) {
    for (i, (what, tail, inside)) in cases.iter().enumerate() {
        eprintln!("{kind} case {i}: {what}");
        let tolerant = local_binary_run(&format!("local-{kind}-tol-{i}"), kind, tail, true);
        if *inside {
            assert_local_counts(&tolerant, [1, 0, 0], 0);
        } else {
            assert_local_counts(&tolerant, [0, 0, 0], 1);
        }
        let ours = local_binary_run(&format!("local-{kind}-our-{i}"), kind, tail, false);
        assert_local_counts(&ours, [1, 0, 0], 0);
    }
}

#[test]
fn local_check_counts_every_match_in_text_files_names_and_link_targets() {
    // In a text file: on a line with other words, and alone on its line.
    let c = LocalCase::new("local-text");
    c.put("share/notes.txt", b"ssh to qzxw now\n");
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    let c = LocalCase::new("local-text-alone");
    c.put("share/notes.txt", b"a\nfakeworkdirname\nb\n");
    assert_local_counts(&c.run(&[]), [0, 1, 0], 0);
    // Part of a longer word is not a match; a digit touches too.
    let c = LocalCase::new("local-word");
    c.put(
        "share/notes.txt",
        b"xqzxwy qzxw2 fakeworkdirnames D:/fake/cworkx\n",
    );
    assert_local_counts(&c.run(&[]), [0, 0, 0], 0);
    // In any case.
    let c = LocalCase::new("local-case");
    c.put("share/notes.txt", b"QZXW\n");
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    // In a file name, and in a link's target.
    let c = LocalCase::new("local-name");
    c.put("share/notes-qzxw.txt", b"nothing\n");
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    let c = LocalCase::new("local-link");
    c.symlink("lib/link", "../fakeworkdirname/x");
    assert_local_counts(&c.run(&[]), [0, 1, 0], 0);
    // The value with backslashes: as given, with slashes, and with each backslash
    // doubled (an escaped string).
    for (i, text) in [
        r"cd D:\fake\cwork\x",
        "cd D:/fake/cwork/x",
        r#"p = "D:\\fake\\cwork""#,
    ]
    .iter()
    .enumerate()
    {
        let c = LocalCase::new(&format!("local-win-{i}"));
        c.put("share/notes.txt", text.as_bytes());
        assert_local_counts(&c.run(&[]), [0, 0, 1], 0);
    }
    // Keys that are not CIRKA_REMOTE_* are not read: no line, no count.
    let c = LocalCase::new("local-other");
    c.put("share/notes.txt", b"zzkq 1000\n");
    assert_local_counts(&c.run(&[]), [0, 0, 0], 0);
}

#[test]
fn local_check_counts_every_match_in_our_binaries() {
    // Our PE, UTF-16LE: inside a string, and between zero code units.
    let c = LocalCase::new("local-pe-string");
    let mut tail = vec![0u8, 0];
    tail.extend(utf16le("ssh to qzxw now"));
    c.put("bin/ours.exe", &c.binary("pe", &tail));
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    let c = LocalCase::new("local-pe-zeros");
    c.put("bin/ours.exe", &c.binary("pe", &local_wide("qzxw")));
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    // Our ELF, between zero bytes.
    let c = LocalCase::new("local-elf-zeros");
    c.put("bin/ours", &c.binary("elf", b"\0qzxw\0"));
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
}

#[test]
fn local_check_tolerates_a_match_outside_strings_in_pinned_files_and_z3_only() {
    // A pinned ELF: inside a string counts; between zero bytes it is binary data.
    let c = LocalCase::new("local-pinned-string");
    let elf = c.binary("elf", b"\0ssh to qzxw now\0");
    c.put("lib/pinned.so", &elf);
    let list = c.pinned("lib/pinned.so", &elf);
    assert_local_counts(&c.run(&["--pinned", list.to_str().unwrap()]), [1, 0, 0], 0);
    let c = LocalCase::new("local-pinned-zeros");
    let elf = c.binary("elf", b"\0qzxw\0");
    c.put("lib/pinned.so", &elf);
    let list = c.pinned("lib/pinned.so", &elf);
    assert_local_counts(&c.run(&["--pinned", list.to_str().unwrap()]), [0, 0, 0], 1);
    // Without the list the same file is our binary.
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    // One byte of the header changed: the hash is not pinned, and the path
    // does not count.
    let mut changed = elf.clone();
    changed[9] ^= 1;
    c.put("lib/pinned.so", &changed);
    assert_local_counts(&c.run(&["--pinned", list.to_str().unwrap()]), [1, 0, 0], 0);
    // A value that fills a string by itself counts in a pinned file too.
    let c = LocalCase::new("local-pinned-fills-a-string");
    let elf = c.binary("elf", b"\0fakeworkdirname\0");
    c.put("lib/pinned.so", &elf);
    let list = c.pinned("lib/pinned.so", &elf);
    assert_local_counts(&c.run(&["--pinned", list.to_str().unwrap()]), [0, 1, 0], 0);
    // libexec/z3 below the top directory: the same as a pinned file.
    let c = LocalCase::new("local-z3-zeros");
    c.put("libexec/z3", &c.binary("elf", b"\0qzxw\0"));
    assert_local_counts(&c.run(&[]), [0, 0, 0], 1);
    let c = LocalCase::new("local-z3-string");
    c.put("libexec/z3", &c.binary("elf", b"\0ssh to qzxw now\0"));
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    let c = LocalCase::new("local-z3-exe");
    c.put("libexec/z3.exe", &c.binary("pe", &local_wide("qzxw")));
    assert_local_counts(&c.run(&[]), [0, 0, 0], 1);
    // Not at <top>/libexec/z3, or not a binary: not tolerated.
    let c = LocalCase::new("local-z3-deeper");
    c.put("lib/libexec/z3", &c.binary("elf", b"\0qzxw\0"));
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
    let c = LocalCase::new("local-z3-text");
    c.put("libexec/z3", b"\0qzxw\0");
    assert_local_counts(&c.run(&[]), [1, 0, 0], 0);
}

#[test]
fn local_check_counts_the_characters_of_a_utf8_string_not_its_bytes() {
    // A run of 8 characters, the match included, is a string. Only well-formed
    // UTF-8 makes characters: a non-ASCII character counts once, and what is
    // not well-formed text ends the run, as do C1 controls and noncharacters.
    let cjk2 = "\u{4e2d}\u{6587}qzxw\u{65e5}\u{672c}"; // two characters on each side
    let astral2 = "\u{1F600}\u{1F600}qzxw\u{1F600}\u{1F600}"; // 4-byte characters
    let astral1 = "\u{1F600}qzxw\u{1F600}"; // one on each side: too few characters
    let c1 = "\u{85}\u{85}\u{85}\u{85}qzxw\u{85}\u{85}\u{85}\u{85}";
    let nonchars = "\u{fdd0}\u{fdd1}\u{fdd2}\u{fdd3}qzxw\u{ffff}\u{fffe}\u{1fffe}\u{1ffff}";
    let overlong = [&[0xc0u8, 0xaf][..]; 4].concat();
    let surrogates = [&[0xedu8, 0xa0, 0x80][..]; 4].concat();
    let cases = [
        (
            "high bytes that are not well-formed, with a C0 byte further out",
            local_nul(b"\xc0\x8b\xc3H/qzxw/\x8b\xc3H\xc0"),
            false,
        ),
        (
            "two well-formed CJK characters on each side",
            local_nul(cjk2.as_bytes()),
            true,
        ),
        ("printable ASCII text", local_nul(b"ssh to qzxw now"), true),
        (
            "two well-formed 4-byte characters on each side",
            local_nul(astral2.as_bytes()),
            true,
        ),
        (
            "one 4-byte character on each side",
            local_nul(astral1.as_bytes()),
            false,
        ),
        ("C1 controls around it", local_nul(c1.as_bytes()), false),
        (
            "noncharacters around it",
            local_nul(nonchars.as_bytes()),
            false,
        ),
        (
            "overlong forms around it",
            local_nul(&[overlong.as_slice(), &b"qzxw"[..], overlong.as_slice()].concat()),
            false,
        ),
        (
            "encoded surrogates around it",
            local_nul(&[surrogates.as_slice(), &b"qzxw"[..], surrogates.as_slice()].concat()),
            false,
        ),
    ];
    assert_local_strings("elf", &cases);
}

#[test]
fn local_check_counts_the_characters_of_a_utf16le_string_not_its_code_units() {
    // The same in UTF-16LE: a lone surrogate ends the run, and a valid
    // surrogate pair is one character.
    let lone_low = [0xdc00u16; 4];
    let lone_high = [0xd800u16; 4];
    let cjk2_before = [0x4e2du16, 0x6587];
    let cjk2_after = [0x65e5u16, 0x672c];
    let pair = [0xd83du16, 0xde00];
    let pairs2 = [0xd83du16, 0xde00, 0xd83d, 0xde00];
    let ascii_before: Vec<u16> = "ssh to ".encode_utf16().collect();
    let ascii_after: Vec<u16> = " now".encode_utf16().collect();
    let cases = [
        (
            "lone surrogates around it",
            local_wide_units(&local_units_around(&lone_low, &lone_high)),
            false,
        ),
        (
            "two valid CJK code units on each side",
            local_wide_units(&local_units_around(&cjk2_before, &cjk2_after)),
            true,
        ),
        (
            "a surrogate pair on each side: a pair is one character, too few",
            local_wide_units(&local_units_around(&pair, &pair)),
            false,
        ),
        (
            "two surrogate pairs on each side",
            local_wide_units(&local_units_around(&pairs2, &pairs2)),
            true,
        ),
        (
            "printable ASCII text",
            local_wide_units(&local_units_around(&ascii_before, &ascii_after)),
            true,
        ),
    ];
    assert_local_strings("pe", &cases);
}

/// Writes `<dir>/<top>` as a .tar.xz and as a .zip (links as links), with
/// Python's tarfile and zipfile.
const LOCAL_PACK: &str = r#"
import os, sys, tarfile, zipfile
src, top, out_tar, out_zip = sys.argv[1:5]
with tarfile.open(out_tar, "w:xz") as t:
    t.add(os.path.join(src, top), arcname=top)
with zipfile.ZipFile(out_zip, "w") as z:
    for dp, dn, fn in os.walk(os.path.join(src, top)):
        rel = os.path.relpath(dp, src)
        z.write(dp, rel)
        for f in sorted(fn + [d for d in dn if os.path.islink(os.path.join(dp, d))]):
            p = os.path.join(dp, f)
            if os.path.islink(p):
                zi = zipfile.ZipInfo(rel + "/" + f)
                zi.external_attr = 0o120777 << 16
                z.writestr(zi, os.readlink(p))
            else:
                z.write(p, rel + "/" + f)
"#;

#[test]
fn local_check_gives_an_archive_and_its_unpacked_directory_the_same_counts() {
    let c = LocalCase::new("local-archive");
    c.put("share/notes.txt", b"qzxw\n");
    c.put("share/notes-qzxw.txt", b"x\n");
    c.symlink("lib/link", "../fakeworkdirname");
    c.put("libexec/z3", &c.binary("elf", b"\0qzxw\0"));
    c.put(
        "bin/ours.exe",
        &c.binary("pe", &local_wide(r"D:\fake\cwork")),
    );
    let tar = c.dir.join("a.tar.xz");
    let zip = c.dir.join("a.zip");
    let tree = c.tree();
    let r = py_check(
        LOCAL_PACK,
        &[
            tree.to_str().unwrap(),
            LOCAL_TOP,
            tar.to_str().unwrap(),
            zip.to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    let env = c.dir.join("fake.env");
    let dir_out = c.run(&[]);
    assert_local_counts(&dir_out, [2, 1, 1], 1);
    for archive in [&tar, &zip] {
        let out = local_check(&["--env", env.to_str().unwrap(), archive.to_str().unwrap()]);
        assert_eq!(out.stdout, dir_out.stdout);
        assert_eq!(out.code, 1);
    }
    // Three arguments: three times the counts.
    let out = local_check(&[
        "--env",
        env.to_str().unwrap(),
        tar.to_str().unwrap(),
        zip.to_str().unwrap(),
        tree.to_str().unwrap(),
    ]);
    assert_local_counts(&out, [6, 3, 3], 3);
    assert!(
        out.stdout.trim_end().ends_with(" in 3 arguments"),
        "{}",
        out.stdout
    );
}

#[test]
fn local_check_searches_every_value_given_for_a_key() {
    let c = LocalCase::new("local-every-value");
    // A key given with a value and then empty keeps the value; a key given with
    // two values finds a file that holds either; an inline comment is cut off
    // (after the quotes too); a key that is empty on every line is not searched.
    c.set_env(
        "CIRKA_REMOTE_A_HOST=firstvalx\n\
         CIRKA_REMOTE_A_HOST=\n\
         CIRKA_REMOTE_B_HOST=alphavalx\n\
         CIRKA_REMOTE_B_HOST=betavalx\n\
         CIRKA_REMOTE_C_HOST=notevalx # a note\n\
         CIRKA_REMOTE_D_HOST=\"quotvalx\" # a note\n\
         CIRKA_REMOTE_E_HOST=\n\
         CIRKA_REMOTE_E_HOST=\n",
    );
    c.put("share/a.txt", b"firstvalx\n");
    c.put("share/b1.txt", b"alphavalx\n");
    c.put("share/b2.txt", b"betavalx\n");
    c.put("share/c.txt", b"notevalx\n");
    c.put("share/d.txt", b"quotvalx\n");
    c.put("share/e.txt", b"nothing\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: 1 files\n\
         CIRKA_REMOTE_B_HOST: 2 files\n\
         CIRKA_REMOTE_C_HOST: 1 files\n\
         CIRKA_REMOTE_D_HOST: 1 files\n\
         CIRKA_REMOTE_E_HOST: empty, not searched\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 6 files, 8 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

#[test]
fn local_check_finds_a_value_with_slashes_written_with_backslashes() {
    let c = LocalCase::new("local-slashes");
    c.set_env("CIRKA_REMOTE_MAC_WORKDIR=/srv/fakework/dir\n");
    // As given, with each slash turned into a backslash, and into two.
    c.put("share/s1.txt", b"cd /srv/fakework/dir\n");
    c.put("share/s2.txt", br"cd \srv\fakework\dir");
    c.put("share/s3.txt", br#"p = "\\srv\\fakework\\dir""#);
    // A mix of the two kinds of separator is none of the forms.
    c.put("share/s4.txt", br"cd \srv/fakework\dir");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_MAC_WORKDIR: 3 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 4 files, 6 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
}

#[test]
fn local_check_finds_a_value_with_mixed_separators_in_every_one_form() {
    let c = LocalCase::new("local-mixed");
    c.set_env("CIRKA_REMOTE_A_HOST=C:\\aa/bb\n");
    // A file that holds the value as given, with every separator a slash, with
    // every separator a backslash, and with every separator two backslashes.
    c.put("share/m1.txt", b"cd C:\\aa/bb\n");
    c.put("share/m2.txt", b"cd C:/aa/bb\n");
    c.put("share/m3.txt", b"cd C:\\aa\\bb\n");
    c.put("share/m4.txt", b"p = \"C:\\\\aa\\\\bb\"");
    // The other mix (a slash, then a backslash) is none of the forms.
    c.put("share/m5.txt", b"cd C:/aa\\bb\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: 4 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 5 files, 7 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

#[test]
fn local_check_cuts_the_comment_from_the_raw_value() {
    let c = LocalCase::new("local-comment");
    c.put("share/a.txt", b"# set me\n");
    c.put("share/b.txt", b"notevalx\n");
    // A line whose value is only a comment is empty: nothing is searched, not
    // even the comment's text.
    c.set_env("CIRKA_REMOTE_A_HOST=   # set me\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: empty, not searched\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 2 files, 4 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 0);
    // A value with a comment after it is still found.
    c.set_env("CIRKA_REMOTE_A_HOST=   # set me\nCIRKA_REMOTE_B_HOST=notevalx # a note\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: empty, not searched\n\
         CIRKA_REMOTE_B_HOST: 1 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 2 files, 4 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
}

#[test]
fn local_check_reads_spaced_and_exported_lines_and_refuses_unreadable_ones() {
    let c = LocalCase::new("local-lines");
    c.put("share/x.txt", b"xvalue9\n");
    c.put("share/y.txt", b"yvalue8\n");
    // White space around the `=`, and an `export ` in front.
    c.set_env("CIRKA_REMOTE_X_HOST = xvalue9\nexport CIRKA_REMOTE_Y_HOST=yvalue8\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_X_HOST: 1 files\n\
         CIRKA_REMOTE_Y_HOST: 1 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 2 files, 4 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
    // A CIRKA_REMOTE_ line that is not `KEY=VALUE` is a usage error that names
    // its line number only: neither the line nor its value is printed.
    for text in [
        "OTHER=1\nCIRKA_REMOTE_X v\n",
        "OTHER=1\nexport CIRKA_REMOTE_X v\n",
    ] {
        c.set_env(text);
        let out = c.run(&[]);
        assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{}", out.stdout);
        assert_eq!(
            out.stderr,
            "dist-local-check: --env: line 2 cannot be read as KEY=VALUE\n"
        );
        assert!(!out.stderr.contains("CIRKA_REMOTE_X v"), "{}", out.stderr);
        assert!(
            out.stderr
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .all(|word| word != "v"),
            "{}",
            out.stderr
        );
    }
}

#[test]
fn local_check_reads_a_bom_bare_cr_line_ends_and_comment_lines() {
    let c = LocalCase::new("local-bom-cr");
    c.put("share/a.txt", b"avalue1x\n");
    c.put("share/b.txt", b"bvalue2x\n");
    c.put("share/c.txt", b"cvalue3x\n");
    // A BOM before the first key line; lines that end in a bare CR, in CR LF
    // and in LF; a comment line, with leading white space, that holds the
    // prefix and is ignored.
    c.set_env(
        "\u{feff}CIRKA_REMOTE_A_HOST=avalue1x\rCIRKA_REMOTE_B_HOST=bvalue2x\r\n\
         \x20 # CIRKA_REMOTE_Z_HOST=zvalue9x\rCIRKA_REMOTE_C_HOST=cvalue3x\n",
    );
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: 1 files\n\
         CIRKA_REMOTE_B_HOST: 1 files\n\
         CIRKA_REMOTE_C_HOST: 1 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 3 files, 5 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

#[test]
fn local_check_refuses_a_line_that_holds_the_prefix_but_is_not_a_key_line() {
    let c = LocalCase::new("local-prefix-lines");
    // Each is a usage error that names the line number and nothing of the line.
    for (text, line) in [
        ("\u{200b}CIRKA_REMOTE_X=v\n", 1),
        ("OTHER=1\n\"CIRKA_REMOTE_X=v\"\n", 2),
        ("readonly CIRKA_REMOTE_X=v\n", 1),
        ("# a comment\nexportCIRKA_REMOTE_X=v\n", 2),
        ("OTHER=$CIRKA_REMOTE_X\n", 1),
        ("CIRKA_REMOTE_A_HOST=avalue1x\nOTHER=x CIRKA_REMOTE_X\n", 2),
    ] {
        c.set_env(text);
        let out = c.run(&[]);
        assert_eq!(out.code, 2, "{line}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{}", out.stdout);
        assert_eq!(
            out.stderr,
            format!("dist-local-check: --env: line {line} cannot be read as KEY=VALUE\n")
        );
        assert!(!out.stderr.contains("CIRKA_REMOTE_X"), "{}", out.stderr);
    }
}

#[test]
fn local_check_refuses_an_env_file_with_no_remote_key() {
    let c = LocalCase::new("local-no-key");
    for text in [
        "",
        "# CIRKA_REMOTE_X=v\nOTHER=1\n\n",
        "CIRKA_UID=1000\nexport OTHER_HOST=zzkq\n",
    ] {
        c.set_env(text);
        let out = c.run(&[]);
        assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{}", out.stdout);
        assert_eq!(
            out.stderr,
            "dist-local-check: --env: no CIRKA_REMOTE_ key\n"
        );
    }
}

#[test]
fn local_check_does_not_search_a_cut_that_leaves_an_open_quote() {
    let c = LocalCase::new("local-open-quote");
    // `KEY="  #abc"` and `KEY=" #"` are cut at the `#`, which leaves a lone
    // quote: that lone-quote form is not searched, the uncut value is.
    c.set_env("CIRKA_REMOTE_A_HOST=\"  #abc\"\nCIRKA_REMOTE_B_HOST=\" #\"\n");
    c.put("share/q.txt", b"\"\n");
    c.put("share/a.txt", b"(\"  #abc\")\n");
    c.put("share/b.txt", b"( #)\n");
    let out = c.run(&[]);
    assert_eq!(
        out.stdout,
        "CIRKA_REMOTE_A_HOST: 1 files\n\
         CIRKA_REMOTE_B_HOST: 1 files\n\
         binary data outside strings in pinned files and z3: 0 files\n\
         checked: 3 files, 5 entries in 1 arguments\n"
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
}

/// Writes a tar.gz, a tar.xz (by the extension of argv[2]) or a zip with the
/// fake value (argv[3]) in the metadata that `argv[1]` names, and nowhere
/// else: each of the three members is `x`.
///   tar: `tar-uname`, `tar-gname`, `tar-pax` (a PAX `comment` of one member),
///        `tar-global` (a global PAX header), `tar-all` (each of the first
///        three in another member), `tar-clean`, `tar-gzname` (the gzip
///        header's file name), `tar-gzmembers` (two gzip members, the value in
///        the file name of the second only), `tar-gzpad` (clean, with zero
///        bytes after the last gzip member), `tar-gzjunk` (clean, with other
///        bytes after it), `tar-end` (after the end marker), `tar-tail` (right
///        after the last member's data, with no end marker), `tar-block` (in
///        a block of text after the last member's data, which is not a header);
///   zip: `zip-comment` (the archive comment), `zip-entry` (an entry's comment),
///        `zip-extra` (an entry's central extra field), `zip-local` (one
///        entry's local-header extra field only), `zip-all`, `zip-clean`,
///        `zip-prefix` (before the first local header), `zip-gap` (between two
///        entries), `zip-after` (after the end record), `zip-overlap` (two
///        entries at one offset, clean), and `zip-stored`, `zip-deflated` and
///        `zip-stream` (made by `zipfile`, clean; the last is written to an
///        unseekable stream, so its entries have data descriptors).
const LOCAL_META: &str = r#"
import gzip, io, lzma, struct, sys, tarfile, zipfile, zlib
mode, out, value = sys.argv[1:4]
note = "see " + value + " here"
names = ["top/a", "top/b", "top/c"]


def compress(data):
    with (lzma.open(out, "wb") if out.endswith(".xz") else gzip.open(out, "wb")) as f:
        f.write(data)


def members(t, kinds):
    for i, name in enumerate(names):
        ti = tarfile.TarInfo(name)
        ti.size = 2
        kind = kinds[i] if i < len(kinds) else None
        if kind == "uname":
            ti.uname = note
        if kind == "gname":
            ti.gname = note
        if kind == "pax":
            ti.pax_headers = {"comment": note}
        t.addfile(ti, io.BytesIO(b"x\n"))


def plain_tar():
    """The tar without its end marker: it stops where the last member's data ends."""
    bio = io.BytesIO()
    with tarfile.open(fileobj=bio, mode="w", format=tarfile.PAX_FORMAT) as t:
        members(t, [])
    raw = bio.getvalue()
    return raw[: (len(raw.rstrip(bytes(1))) + 511) // 512 * 512]


if mode.startswith("tar"):
    kinds = {
        "tar-uname": ["uname"], "tar-gname": ["gname"], "tar-pax": ["pax"],
        "tar-all": ["uname", "gname", "pax"],
    }.get(mode, [])
    glob = {"comment": note} if mode == "tar-global" else None
    if mode == "tar-gzname":
        with open(out, "wb") as f, gzip.GzipFile(filename=note, fileobj=f, mode="wb") as g:
            with tarfile.open(fileobj=g, mode="w", format=tarfile.PAX_FORMAT) as t:
                members(t, [])
    elif mode in ("tar-gzmembers", "tar-gzpad", "tar-gzjunk"):
        raw = plain_tar() + bytes(1024)
        with open(out, "wb") as f:
            for part, fname in ((raw[:1024], "first"), (raw[1024:], note if mode == "tar-gzmembers" else "second")):
                with gzip.GzipFile(filename=fname, fileobj=f, mode="wb") as g:
                    g.write(part)
            f.write({"tar-gzpad": bytes(5), "tar-gzjunk": b"junk"}.get(mode, b""))
    elif mode == "tar-end":
        compress(plain_tar() + bytes(1024) + note.encode())
    elif mode == "tar-tail":
        compress(plain_tar() + note.encode())
    elif mode == "tar-block":
        compress(plain_tar() + (note + "\n").encode().ljust(512, b" "))
    else:
        with tarfile.open(out, "w:gz", format=tarfile.PAX_FORMAT, pax_headers=glob) as t:
            members(t, kinds)
elif mode in ("zip-local", "zip-prefix", "zip-gap", "zip-after", "zip-overlap"):
    # A zip written by hand, with the value in one place only: the local
    # header's extra field of the second entry (zipfile would write it to the
    # central one too), the bytes before the first entry, between two entries
    # or after the end record.
    body = io.BytesIO()
    central = []
    for i, name in enumerate(names):
        nb, data = name.encode(), b"x\n"
        extra = b"\x99\x99" + struct.pack("<H", len(note)) + note.encode() if mode == "zip-local" and i == 1 else b""
        crc = zlib.crc32(data)
        if mode == "zip-gap" and i == 1:
            body.write(note.encode())
        offset = body.tell()
        body.write(struct.pack("<4sHHHHHIIIHH", b"PK\3\4", 20, 0, 0, 0, 33, crc, 2, 2, len(nb), len(extra)))
        body.write(nb + extra + data)
        if mode == "zip-overlap" and i == 2:
            offset = 0  # the third entry is the first one's local header again
        central.append(struct.pack("<4sHHHHHHIIIHHHHHII", b"PK\1\2", 20, 20, 0, 0, 0, 33, crc, 2, 2, len(nb), 0, 0, 0, 0, 0, offset) + nb)
    start = body.tell()
    for record in central:
        body.write(record)
    body.write(struct.pack("<4sHHHHIIH", b"PK\5\6", 0, 0, 3, 3, body.tell() - start, start, 0))
    with open(out, "wb") as f:
        f.write((note.encode() if mode == "zip-prefix" else b"") + body.getvalue() + (note.encode() if mode == "zip-after" else b""))
elif mode == "zip-stream":
    class Unseekable:
        def __init__(self, f):
            self.f = f

        def write(self, data):
            return self.f.write(data)

        def flush(self):
            pass

    with open(out, "wb") as f, zipfile.ZipFile(Unseekable(f), "w") as z:
        for name in names:
            z.writestr(name, b"x\n")
else:
    kind = zipfile.ZIP_DEFLATED if mode == "zip-deflated" else zipfile.ZIP_STORED
    with zipfile.ZipFile(out, "w", kind) as z:
        if mode in ("zip-comment", "zip-all"):
            z.comment = note.encode()
        for i, name in enumerate(names):
            zi = zipfile.ZipInfo(name)
            if mode in ("zip-entry", "zip-all") and i == 0:
                zi.comment = note.encode()
            if mode in ("zip-extra", "zip-all") and i == 1:
                zi.extra = b"\x99\x99" + struct.pack("<H", len(note)) + note.encode()
            z.writestr(zi, b"x\n")
"#;

#[test]
fn local_check_searches_the_metadata_of_archives() {
    let c = LocalCase::new("local-meta");
    let env = c.dir.join("fake.env");
    for (mode, file, count) in [
        ("tar-uname", "m.tar.gz", 1),
        ("tar-gname", "m.tar.gz", 1),
        ("tar-pax", "m.tar.gz", 1),
        ("tar-all", "m.tar.gz", 3),
        // A global PAX header counts one file for the archive, not one per member.
        ("tar-global", "m.tar.gz", 1),
        ("tar-clean", "m.tar.gz", 0),
        // The gzip header's file name, and what follows the tar's end marker,
        // count one file for the archive.
        ("tar-gzname", "m.tar.gz", 1),
        ("tar-end", "m.tar.gz", 1),
        // The header of every gzip member: the second one's file name counts;
        // zero bytes after the last member are allowed.
        ("tar-gzmembers", "m.tar.gz", 1),
        ("tar-gzpad", "m.tar.gz", 0),
        // Right after the last member's data, with no end marker and not
        // filling a block, and in a block of text that is not a header: in
        // both kinds of compressed tar.
        ("tar-tail", "m.tar.gz", 1),
        ("tar-tail", "m.tar.xz", 1),
        ("tar-block", "m.tar.gz", 1),
        ("tar-block", "m.tar.xz", 1),
        ("zip-comment", "m.zip", 1),
        ("zip-entry", "m.zip", 1),
        ("zip-extra", "m.zip", 1),
        // The local header's extra field of one entry counts that entry.
        ("zip-local", "m.zip", 1),
        ("zip-all", "m.zip", 3),
        ("zip-clean", "m.zip", 0),
        // Bytes that no part of the zip's structure covers count one file for
        // the archive: before the first entry, between two, after the end record.
        ("zip-prefix", "m.zip", 1),
        ("zip-gap", "m.zip", 1),
        ("zip-after", "m.zip", 1),
        // Zips of Python's zipfile (the last one with data descriptors) are
        // covered by their structure: nothing is left over, nothing counts.
        ("zip-stored", "m.zip", 0),
        ("zip-deflated", "m.zip", 0),
        ("zip-stream", "m.zip", 0),
    ] {
        let archive = c.dir.join(file);
        let r = py_check(LOCAL_META, &[mode, archive.to_str().unwrap(), "qzxw"]);
        assert_eq!(r.code, 0, "{mode}: {}", r.stderr);
        let out = local_check(&["--env", env.to_str().unwrap(), archive.to_str().unwrap()]);
        assert_local_counts(&out, [count, 0, 0], 0);
        assert!(
            out.stdout
                .trim_end()
                .ends_with("checked: 3 files, 3 entries in 1 arguments"),
            "{mode}: {}",
            out.stdout
        );
        std::fs::remove_file(&archive).unwrap();
    }
}

#[test]
fn local_check_refuses_a_gzip_with_stray_bytes_and_a_zip_that_overlaps_itself() {
    let c = LocalCase::new("local-meta-refused");
    let env = c.dir.join("fake.env");
    // Bytes after the last gzip member that are not zero bytes, and two zip
    // entries at one offset: exit 2, as an archive that cannot be read.
    for (mode, file) in [("tar-gzjunk", "m.tar.gz"), ("zip-overlap", "m.zip")] {
        let archive = c.dir.join(file);
        let r = py_check(LOCAL_META, &[mode, archive.to_str().unwrap(), "qzxw"]);
        assert_eq!(r.code, 0, "{mode}: {}", r.stderr);
        let out = local_check(&["--env", env.to_str().unwrap(), archive.to_str().unwrap()]);
        assert_eq!(out.code, 2, "{mode}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{mode}: {}", out.stdout);
        assert_eq!(
            out.stderr, "dist-local-check: argument 1: the archive cannot be read\n",
            "{mode}"
        );
        std::fs::remove_file(&archive).unwrap();
    }
}

#[test]
fn local_check_exits_0_when_clean_and_2_on_a_usage_error() {
    let c = LocalCase::new("local-exit");
    c.put("share/notes.txt", b"nothing here\n");
    c.put("bin/ours", &c.binary("elf", b"\0nothing\0"));
    let out = c.run(&[]);
    assert_local_counts(&out, [0, 0, 0], 0);
    assert!(
        out.stdout
            .trim_end()
            .ends_with("checked: 2 files, 5 entries in 1 arguments"),
        "{}",
        out.stdout
    );
    let env = c.dir.join("fake.env");
    let tree = c.tree();
    let bad_archive = c.dir.join("bad.tar.xz");
    std::fs::write(&bad_archive, b"not an archive").unwrap();
    let plain = c.dir.join("notes.txt");
    std::fs::write(&plain, b"x").unwrap();
    let missing = c.dir.join("fake-missing.env");
    let bad_list = c.dir.join("pinned.sha256");
    std::fs::write(&bad_list, "not a line\n").unwrap();
    for (args, why) in [
        (vec![tree.to_str().unwrap()], "no --env file"),
        (
            vec!["--env", env.to_str().unwrap()],
            "no archive or directory to check",
        ),
        (
            vec!["--env", missing.to_str().unwrap(), tree.to_str().unwrap()],
            "--env: the file cannot be read as UTF-8 text",
        ),
        (
            vec![
                "--env",
                env.to_str().unwrap(),
                bad_archive.to_str().unwrap(),
            ],
            "argument 1: the archive cannot be read",
        ),
        (
            vec!["--env", env.to_str().unwrap(), plain.to_str().unwrap()],
            "argument 1: not an archive (.tar.xz, .tar.gz, .zip) or a directory",
        ),
        (
            vec![
                "--env",
                env.to_str().unwrap(),
                "--pinned",
                bad_list.to_str().unwrap(),
                tree.to_str().unwrap(),
            ],
            "--pinned list 1, line 1: not a sha256sum line",
        ),
        (
            vec![
                "--env",
                env.to_str().unwrap(),
                "--frob",
                tree.to_str().unwrap(),
            ],
            "argument 3: an unknown option",
        ),
    ] {
        let out = local_check(&args);
        assert_eq!(out.code, 2, "{why}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{why}: {}", out.stdout);
        assert_eq!(out.stderr, format!("dist-local-check: {why}\n"));
    }
}

// ---- scripts/ci-z3.py (FEAT-0347, unit R6b) ----
//
// The pinned Linux z3 of the control line `ci-z3`, with fake pins and fake
// zips (tests/dist/make_z3_inputs.py). Nothing is downloaded: `--zip` gives a
// local file that goes through the same checks.

const Z3_SCRIPT: &str = "scripts/ci-z3.py";
const Z3_HELPER: &str = "tests/dist/make_z3_inputs.py";

struct Z3Case {
    dir: Tmp,
}

impl Z3Case {
    fn new(name: &str) -> Z3Case {
        let dir = fresh(name);
        let r = python(Z3_HELPER, &root(), &[dir.join("in").to_str().unwrap()]);
        assert_eq!(r.code, 0, "make_z3_inputs.py: {}", r.stderr);
        Z3Case { dir }
    }

    fn input(&self, name: &str) -> PathBuf {
        self.dir.join("in").join(name)
    }

    fn dest(&self) -> PathBuf {
        self.dir.join("dest")
    }

    /// `ci-z3.py 4.8.16 DEST --pins <zip>.<why>pins.toml --zip <zip>.zip`.
    fn run(&self, zip: &str, why: &str) -> Out {
        let pins = if why.is_empty() {
            format!("{zip}.pins.toml")
        } else {
            format!("{zip}.{why}.pins.toml")
        };
        self.run_with(
            "4.8.16",
            &self.input(&pins),
            &self.input(&format!("{zip}.zip")),
        )
    }

    fn run_with(&self, version: &str, pins: &Path, zip: &Path) -> Out {
        python(
            Z3_SCRIPT,
            &self.dir,
            &[
                version,
                self.dest().to_str().unwrap(),
                "--pins",
                pins.to_str().unwrap(),
                "--zip",
                zip.to_str().unwrap(),
            ],
        )
    }

    /// The names in the destination directory.
    fn left(&self) -> Vec<String> {
        let mut v: Vec<String> = match std::fs::read_dir(self.dest()) {
            Ok(d) => d
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => vec![],
        };
        v.sort();
        v
    }
}

#[test]
fn ci_z3_writes_only_the_solver_with_mode_0755_and_says_so() {
    use std::os::unix::fs::PermissionsExt;
    let c = Z3Case::new("z3-good");
    let zip = std::fs::read(c.input("good.zip")).unwrap();
    // A stale z3 of an earlier run is replaced; the directory is made with
    // its parents.
    let dest = c.dir.join("a/b/dest");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("z3"), b"old").unwrap();
    std::fs::set_permissions(dest.join("z3"), std::fs::Permissions::from_mode(0o600)).unwrap();
    let r = python(
        Z3_SCRIPT,
        &c.dir,
        &[
            "4.8.16",
            dest.to_str().unwrap(),
            "--pins",
            c.input("good.pins.toml").to_str().unwrap(),
            "--zip",
            c.input("good.zip").to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    assert_eq!(
        r.stdout,
        format!(
            "ci-z3: z3 4.8.16 ({} bytes, sha256 {}) at {}/z3\n",
            zip.len(),
            sha256(&zip),
            dest.display()
        ),
        "{}",
        r.stdout
    );
    let z3 = dest.join("z3");
    assert_eq!(
        std::fs::read(&z3).unwrap(),
        std::fs::read(c.input("solver.bin")).unwrap()
    );
    let meta = std::fs::symlink_metadata(&z3).unwrap();
    assert!(meta.is_file());
    assert_eq!(meta.permissions().mode() & 0o7777, 0o755);
    // Nothing else: not the library, the licence or a temporary file.
    let names: Vec<String> = std::fs::read_dir(&dest)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["z3"], "{names:?}");
}

#[test]
fn ci_z3_refuses_a_wrong_size_or_sha256_before_it_opens_the_zip() {
    // The bytes that are no zip have the right size and sha256 in "garbage":
    // the refusals below come from the pin, so they are not "not a zip".
    for zip in ["good", "garbage"] {
        let c = Z3Case::new("z3-size");
        let r = c.run(zip, "size");
        assert_eq!(r.code, 1, "{zip}: {}{}", r.stdout, r.stderr);
        assert!(
            r.stderr.contains("bytes, the pin says") && !r.stderr.contains("zip:"),
            "{zip}: {}",
            r.stderr
        );
        assert!(r.stdout.is_empty(), "{}", r.stdout);
        assert!(c.left().is_empty(), "{zip}: {:?}", c.left());
        let r = c.run(zip, "sha");
        assert_eq!(r.code, 1, "{zip}: {}{}", r.stdout, r.stderr);
        assert!(
            r.stderr.contains("sha256")
                && r.stderr.contains("the pin says")
                && !r.stderr.contains("zip:"),
            "{zip}: {}",
            r.stderr
        );
        assert!(c.left().is_empty(), "{zip}: {:?}", c.left());
    }
    // With the right size and sha256, the zip is opened and is not one.
    let c = Z3Case::new("z3-garbage");
    let r = c.run("garbage", "");
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("not a readable zip"), "{}", r.stderr);
    assert!(c.left().is_empty(), "{:?}", c.left());
    // The size is checked first: a file that is wrong in both says the size.
    let r = c.run_with(
        "4.8.16",
        &c.input("good.size.pins.toml"),
        &c.input("garbage.zip"),
    );
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("bytes, the pin says"), "{}", r.stderr);
    // A file that is not there.
    let r = c.run_with("4.8.16", &c.input("good.pins.toml"), &c.input("absent.zip"));
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("not a file"), "{}", r.stderr);
}

#[test]
fn ci_z3_refuses_a_zip_without_exactly_one_regular_bin_z3_under_one_top() {
    for (zip, want) in [
        ("two-tops", "2 members named bin/z3"),
        // One bin/z3, but the zip has a second top directory (the real zip
        // has one).
        ("other-top", "2 top directories ('a', 'b')"),
        ("twice", "2 members named bin/z3"),
        ("link", "not a regular file"),
        ("none", "no member TOP/bin/z3"),
        ("deep", "not of the form TOP/bin/z3"),
        ("no-top", "not of the form TOP/bin/z3"),
        ("dir", "no member TOP/bin/z3"),
        ("empty-member", "0 bytes"),
    ] {
        let c = Z3Case::new("z3-members");
        // A z3 of an earlier run does not survive a refusal.
        std::fs::create_dir_all(c.dest()).unwrap();
        std::fs::write(c.dest().join("z3"), b"old").unwrap();
        let r = c.run(zip, "");
        assert_eq!(r.code, 1, "{zip}: {}{}", r.stdout, r.stderr);
        assert!(r.stderr.contains(want), "{zip}: {}", r.stderr);
        assert!(r.stdout.is_empty(), "{zip}: {}", r.stdout);
        assert!(c.left().is_empty(), "{zip}: {:?}", c.left());
    }
}

#[test]
fn ci_z3_refuses_a_damaged_member_by_name_without_a_traceback() {
    // The zips fit their pins (size and SHA-256), so the damage is found only
    // when the member is read: zlib.error, lzma.LZMAError and a name flagged
    // UTF-8 that is not UTF-8.
    for (zip, want) in [
        ("corrupt-deflate", "invalid block type"),
        ("corrupt-lzma", "LZMAError"),
        ("bad-utf8-name", "UnicodeDecodeError"),
    ] {
        let c = Z3Case::new("z3-damaged");
        // A z3 of an earlier run does not survive the refusal.
        std::fs::create_dir_all(c.dest()).unwrap();
        std::fs::write(c.dest().join("z3"), b"old").unwrap();
        let r = c.run(zip, "");
        assert_eq!(r.code, 1, "{zip}: {}{}", r.stdout, r.stderr);
        assert!(
            r.stderr.starts_with("ci-z3: refused: ")
                && r.stderr.contains(&format!("{zip}.zip"))
                && r.stderr.contains(want)
                && !r.stderr.contains("Traceback"),
            "{zip}: {}",
            r.stderr
        );
        if zip != "bad-utf8-name" {
            // The member is named; the bad name cannot be.
            assert!(r.stderr.contains("bin/z3"), "{zip}: {}", r.stderr);
        }
        assert!(r.stdout.is_empty(), "{zip}: {}", r.stdout);
        assert!(c.left().is_empty(), "{zip}: {:?}", c.left());
    }
}

#[test]
fn ci_z3_removes_an_older_solver_before_any_other_check_even_on_exit_2() {
    let c = Z3Case::new("z3-old");
    for (version, pins) in [
        // A version that is malformed, one without a pin, and pins that
        // cannot be read: all usage errors.
        ("x.y", c.input("good.pins.toml")),
        ("4.8.99", c.input("good.pins.toml")),
        ("4.8.16", c.dir.join("absent.pins.toml")),
        ("4.8.16", c.input("good.http.pins.toml")),
    ] {
        std::fs::create_dir_all(c.dest()).unwrap();
        std::fs::write(c.dest().join("z3"), b"old").unwrap();
        let r = c.run_with(version, &pins, &c.input("good.zip"));
        assert_eq!(r.code, 2, "{version}: {}{}", r.stdout, r.stderr);
        assert!(c.left().is_empty(), "{version}: {:?}", c.left());
    }
    // A directory named z3 is not removed: usage error, nothing deleted.
    std::fs::create_dir_all(c.dest().join("z3")).unwrap();
    let r = c.run("good", "");
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    assert!(c.dest().join("z3").is_dir());
}

/// `make_z3_inputs.py download SCRIPT MODE DIR`: `run` of ci-z3.py with a fake
/// opener, no network. Returns the lines (the solver's own `ci-z3:` line left
/// out).
fn z3_download(mode: &str) -> Vec<String> {
    let dir = fresh(&format!("z3-dl-{mode}"));
    let r = python(
        Z3_HELPER,
        &root(),
        &[
            "download",
            root().join(Z3_SCRIPT).to_str().unwrap(),
            mode,
            dir.join("w").to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 0, "{mode}: {}{}", r.stdout, r.stderr);
    r.stdout
        .lines()
        .filter(|l| !l.starts_with("ci-z3: z3 "))
        .map(str::to_string)
        .collect()
}

#[test]
fn ci_z3_download_stops_at_the_size_plus_one_byte_and_leaves_nothing() {
    // The pin says 10 bytes and the server never stops: 11 bytes are read,
    // the size check refuses, and no temporary file is left.
    assert_eq!(
        z3_download("cap"),
        [
            "result: Refuse: the zip is 11 bytes, the pin says 10",
            "opens: 1",
            "served: 11",
            "left: []",
        ]
    );
}

#[test]
fn ci_z3_download_retries_three_times_from_the_start_and_cleans_up() {
    // An error, then a reset after 5 bytes, then the whole zip: the third
    // attempt wins, its file is the whole zip (the second one did not leave
    // its 5 bytes in front).
    assert_eq!(
        z3_download("retry"),
        ["result: ok", "opens: 3", "served: 5+zip", "left: ['z3']"]
    );
    // Three errors: refused, naming the url, and nothing is left.
    let fail = z3_download("fail");
    assert_eq!(fail.len(), 4, "{fail:?}");
    assert!(
        fail[0].starts_with("result: Refuse: the download of https://")
            && fail[0].contains("failed"),
        "{fail:?}"
    );
    assert_eq!(fail[1..], ["opens: 3", "served: 0", "left: []"]);
    // Three resets in the middle of a body: the same, the partial file gone.
    let mid = z3_download("midread");
    assert!(
        mid[0].starts_with("result: Refuse: the download of")
            && mid[0].contains("connection reset"),
        "{mid:?}"
    );
    assert_eq!(mid[1..], ["opens: 3", "served: 15", "left: []"]);
}

#[test]
fn ci_z3_download_does_not_write_through_a_link_planted_at_the_temporary_name() {
    // `.z3-download.part` is a link to a file of the tree: the link is
    // removed and a new file made (O_EXCL, O_NOFOLLOW); the target is intact.
    assert_eq!(
        z3_download("symlink"),
        [
            "result: ok",
            "opens: 1",
            "served: 0+zip",
            "left: ['z3']",
            "victim: precious"
        ]
    );
}

#[test]
fn ci_z3_refuses_a_directory_at_a_temporary_name_by_name_and_keeps_it() {
    // `.z3-download.part` is a directory: a named refusal before anything is
    // read (no traceback, no retries), and the directory is kept.
    let d = z3_download("partdir");
    assert_eq!(d.len(), 4, "{d:?}");
    assert!(
        d[0].starts_with("result: Refuse: ")
            && d[0].ends_with(
                ".z3-download.part is a directory, not a file this script writes: remove it"
            ),
        "{d:?}"
    );
    assert_eq!(
        d[1..],
        ["opens: 1", "served: 0", "left: ['.z3-download.part']"]
    );
    // `.z3.part`, where the solver is written, is a directory: the same, and
    // no solver is left.
    let c = Z3Case::new("z3-partdir");
    std::fs::create_dir_all(c.dest().join(".z3.part")).unwrap();
    let r = c.run("good", "");
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stderr
            .contains(".z3.part is a directory, not a file this script writes"),
        "{}",
        r.stderr
    );
    assert!(!r.stderr.contains("Traceback"), "{}", r.stderr);
    assert_eq!(c.left(), [".z3.part"]);
    assert!(c.dest().join(".z3.part").is_dir());
}

#[test]
fn ci_z3_refuses_a_pin_that_is_not_https_or_is_malformed_with_exit_2() {
    let c = Z3Case::new("z3-pins");
    let table = "[z3-4.8.16.linux-x86_64]";
    let r = c.run("good", "http");
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    assert!(
        r.stderr.contains(table) && r.stderr.contains("https"),
        "{}",
        r.stderr
    );
    assert!(c.left().is_empty(), "{:?}", c.left());
    let good = std::fs::read_to_string(c.input("good.pins.toml")).unwrap();
    let sha = sha256(&std::fs::read(c.input("good.zip")).unwrap());
    let size = std::fs::metadata(c.input("good.zip")).unwrap().len();
    for (what, text) in [
        (
            "size as a string",
            good.replace(&format!("size = {size}"), &format!("size = \"{size}\"")),
        ),
        (
            "size zero",
            good.replace(&format!("size = {size}"), "size = 0"),
        ),
        (
            "size negative",
            good.replace(&format!("size = {size}"), "size = -5"),
        ),
        (
            "size a float",
            good.replace(&format!("size = {size}"), &format!("size = {size}.0")),
        ),
        ("no size", good.replace(&format!("size = {size}\n"), "")),
        (
            "sha256 in capitals",
            good.replace(&sha, &sha.to_uppercase()),
        ),
        ("sha256 short", good.replace(&sha, &sha[..63])),
        (
            "no sha256",
            good.replace(&format!("sha256 = \"{sha}\"\n"), ""),
        ),
        (
            "no url",
            good.replace("url = \"https://example.invalid/z3-4.8.16.zip\"\n", ""),
        ),
        (
            "url with a space",
            good.replace("z3-4.8.16.zip", "z3 4.8.16.zip"),
        ),
        (
            "another version",
            good.replace("version = \"4.8.16\"", "version = \"4.8.15\""),
        ),
        (
            "no linux archive",
            good.replace("linux-x86_64", "windows-x86_64"),
        ),
        ("not toml", "[z3-4.8.16\nsize=".to_string()),
    ] {
        assert_ne!(text, good, "{what}: the replacement did nothing");
        let p = c.dir.join("bad.pins.toml");
        std::fs::write(&p, text).unwrap();
        let r = c.run_with("4.8.16", &p, &c.input("good.zip"));
        assert_eq!(r.code, 2, "{what}: {}{}", r.stdout, r.stderr);
        // The message names the pins file and, but for a file that is not
        // TOML, the table.
        assert!(r.stderr.contains("bad.pins.toml"), "{what}: {}", r.stderr);
        assert!(
            what == "not toml" || r.stderr.contains("z3-4.8.16"),
            "{what}: {}",
            r.stderr
        );
        assert!(c.left().is_empty(), "{what}: {:?}", c.left());
    }
    // A pins file that is not there.
    let r = c.run_with("4.8.16", &c.input("absent.toml"), &c.input("good.zip"));
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
    // A version that the pins do not have, or that only another table has.
    for v in ["4.8.99", "4.8.15", "5.0.0"] {
        let r = c.run_with(v, &c.input("good.pins.toml"), &c.input("good.zip"));
        assert_eq!(r.code, 2, "{v}: {}{}", r.stdout, r.stderr);
        assert!(
            r.stderr.contains(&format!("[z3-{v}.linux-x86_64]")),
            "{v}: {}",
            r.stderr
        );
    }
}

#[test]
fn ci_z3_takes_only_three_dot_separated_numbers_as_a_version() {
    let c = Z3Case::new("z3-version");
    // Four numbers are one too many (built here, so that no line of the file
    // holds a dotted quad).
    let four = ["4", "8", "16", "1"].join(".");
    for v in [
        four.as_str(),
        "4.8",
        "4",
        "v4.8.16",
        "4.8.x",
        "04.8.16",
        "4.08.16",
        "4,8,16",
        "4.8.16 ",
        " 4.8.16",
        "4.8.16\n",
        "4.8.16-1",
        "latest",
        "",
        "..",
    ] {
        let r = c.run_with(v, &c.input("good.pins.toml"), &c.input("good.zip"));
        assert_eq!(r.code, 2, "{v:?}: {}{}", r.stdout, r.stderr);
        assert!(r.stderr.contains("is not a version"), "{v:?}: {}", r.stderr);
        assert!(c.left().is_empty(), "{v:?}: {:?}", c.left());
    }
    // A missing argument is a usage error too.
    let r = python(Z3_SCRIPT, &c.dir, &["4.8.16"]);
    assert_eq!(r.code, 2, "{}{}", r.stdout, r.stderr);
}

#[test]
fn ci_z3_reads_the_real_pins_of_the_repository() {
    // The default pins file is dist/pins.toml: a zip that is not the pinned
    // one is refused by the pin's size, after the table was found.
    let c = Z3Case::new("z3-real");
    let r = python(
        Z3_SCRIPT,
        &c.dir,
        &[
            "4.8.16",
            c.dest().to_str().unwrap(),
            "--zip",
            c.input("good.zip").to_str().unwrap(),
        ],
    );
    assert_eq!(r.code, 1, "{}{}", r.stdout, r.stderr);
    assert!(r.stderr.contains("bytes, the pin says"), "{}", r.stderr);
    let pins = read("dist/pins.toml");
    let at = pins.find("[z3-4.8.16.linux-x86_64]").expect("the pin");
    let size_line = pins[at..]
        .lines()
        .find(|l| l.starts_with("size = "))
        .unwrap();
    let size = size_line.trim_start_matches("size = ").trim();
    assert!(
        r.stderr.contains(&format!("the pin says {size}")),
        "{size}: {}",
        r.stderr
    );
    assert!(c.left().is_empty(), "{:?}", c.left());
}

#[test]
fn ci_z3_follows_a_redirect_only_to_https() {
    for (url, want) in [
        (
            "http://example.invalid/z3.zip",
            "refused: the download is redirected to 'http://example.invalid/z3.zip', which is not https",
        ),
        (
            "ftp://example.invalid/z3.zip",
            "refused: the download is redirected to 'ftp://example.invalid/z3.zip', which is not https",
        ),
        (
            "HTTP://example.invalid/z3.zip",
            "refused: the download is redirected to 'HTTP://example.invalid/z3.zip', which is not https",
        ),
        (
            "file:///etc/passwd",
            "refused: the download is redirected to 'file:///etc/passwd', which is not https",
        ),
        (
            "https://example.invalid/z3.zip",
            "followed: https://example.invalid/z3.zip",
        ),
    ] {
        let r = python(
            Z3_HELPER,
            &root(),
            &["redirect", root().join(Z3_SCRIPT).to_str().unwrap(), url],
        );
        assert_eq!(r.code, 0, "{url}: {}", r.stderr);
        assert_eq!(r.stdout.trim_end(), want, "{url}");
    }
}

// ---- FEAT-0347 R7a: the vendored licence texts and their record ----

/// Runs the Python `code` (`python3 -I -B -c`) with `args`, in the checkout.
fn py_check(code: &str, args: &[&str]) -> Out {
    let r = Command::new("python3")
        .args(["-I", "-B", "-c", code])
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    out_of(r)
}

/// Checks `dist/licenses/SOURCES.toml` against the files (argv[1] is the
/// checkout): one entry per file under dist/licenses/ (but the record), no
/// entry for a missing file, the sizes and SHA-256, the entries sorted by
/// `file`, the fields, the extracts, and the zig entries (the member of the
/// release tarball, and the digest of the base image of `tool-builder` in
/// docker/Dockerfile.macos).
const SOURCES_CHECK: &str = r#"
import hashlib, os, re, sys, tomllib
root = sys.argv[1]
def whole(rx, text):
    return re.search(r"\A(?:" + rx + r")\Z", text)
# The base image of the `tool-builder` stage, which brings zig (the linker of the macOS cirka).
with open(os.path.join(root, "docker/Dockerfile.macos"), encoding="utf-8") as f:
    froms = [l for l in f.read().split("\n") if whole(r"FROM .* AS tool-builder", l)]
assert len(froms) == 1, f"{len(froms)} FROM lines of the stage tool-builder"
m = whole(r"FROM \S+@(sha256:[0-9a-f]{64}) AS tool-builder", froms[0])
assert m, "the base image of tool-builder is not pinned by a digest"
image_digest = m.group(1)
with open(os.path.join(root, "dist/licenses/SOURCES.toml"), "rb") as f:
    entries = tomllib.load(f)["file"]
names = [e["file"] for e in entries]
assert names == sorted(names, key=lambda n: n.encode()), "the entries are not sorted by `file`"
dups = sorted({n for n in names if names.count(n) > 1})
assert not dups, f"files with more than one entry: {dups}"
on_disk = []
for d, _, files in os.walk(os.path.join(root, "dist/licenses")):
    for f in files:
        rel = os.path.relpath(os.path.join(d, f), root).replace(os.sep, "/")
        if rel != "dist/licenses/SOURCES.toml":
            on_disk.append(rel)
missing = sorted(set(on_disk) - set(names))
assert not missing, f"files with no entry: {missing}"
extra = sorted(set(names) - set(on_disk))
assert not extra, f"entries that name no file: {extra}"
plain = {"file", "size", "sha256", "source"}
extract = plain | {"upstream_sha256", "lines"}
zig = plain | {"archive_sha256", "archive_size", "member", "zig_version", "image_digest"}
n_extracts = 0
n_zig = 0
for e in entries:
    name = e["file"]
    assert set(e) in (plain, extract, zig), f"{name}: the fields are {sorted(e)}"
    assert (set(e) == zig) == name.startswith("dist/licenses/zig/"), f"{name}: the zig fields go with the zig texts"
    data = open(os.path.join(root, name), "rb").read()
    assert e["size"] == len(data), f"{name}: size {e['size']}, the file has {len(data)}"
    assert whole("[0-9a-f]{64}", e["sha256"]), f"{name}: sha256 is not 64 lower-case hex digits"
    assert e["sha256"] == hashlib.sha256(data).hexdigest(), f"{name}: the sha256 differs"
    assert isinstance(e["source"], str) and e["source"].strip(), f"{name}: no source"
    if e["source"].startswith("https://github.com/"):
        assert "/blob/" in e["source"], f"{name}: the source is not pinned"
    if set(e) == zig:
        n_zig += 1
        v = e["zig_version"]
        assert whole(r"[0-9]+\.[0-9]+\.[0-9]+", v), f"{name}: zig_version"
        assert e["source"] == f"https://ziglang.org/download/{v}/zig-{v}.tar.xz", f"{name}: the source is not the tarball of zig {v}"
        assert whole("[0-9a-f]{64}", e["archive_sha256"]), f"{name}: archive_sha256"
        assert isinstance(e["archive_size"], int) and e["archive_size"] > 0, f"{name}: archive_size"
        assert e["member"].startswith(f"zig-{v}/") and ".." not in e["member"].split("/"), f"{name}: member"
        assert e["image_digest"] == image_digest, (
            f"{name}: image_digest {e['image_digest']} is not the digest of the tool-builder base image "
            f"of docker/Dockerfile.macos ({image_digest}): read zig's version and texts again"
        )
    if set(e) == extract:
        n_extracts += 1
        assert whole("[0-9a-f]{64}", e["upstream_sha256"]), f"{name}: upstream_sha256"
        m = whole("1-([0-9]+)", e["lines"])
        assert m, f"{name}: lines is not 1-N"
        assert data.endswith(b"\n") and data.count(b"\n") == int(m.group(1)), f"{name}: not lines {e['lines']}"
        # R7a's extracts (the Open SDK's): no address and no URL. The two of D2
        # (mingw-w64) keep the authors' addresses of their notices, byte for byte.
        if name.startswith("dist/licenses/open-sdk/"):
            assert b"@" not in data and b"http" not in data.lower(), f"{name}: an address or a URL"
print(len(entries), n_extracts, n_zig)
"#;

/// The record of the vendored texts (FEAT-0347 R7a, 23-distribution.md §8.4):
/// every file under `dist/licenses/` has exactly one entry; no entry names a
/// missing file; each size and SHA-256 is the file's; the entries are sorted;
/// an extract names the lines it holds and the SHA-256 of the whole upstream
/// file, and R7a's extracts hold no `@` and no `http`; the two zig texts name
/// the tarball member and record the digest of the macOS image's base image.
#[test]
fn the_licence_record_lists_every_vendored_text_with_its_hash() {
    let r = py_check(SOURCES_CHECK, &[root().to_str().unwrap()]);
    assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
    let counts: Vec<usize> = r
        .stdout
        .split_whitespace()
        .map(|w| w.parse().unwrap())
        .collect();
    assert!(counts[0] >= 20 && counts[1] >= 6, "{}", r.stdout);
    assert_eq!(counts[2], 2, "the two zig texts: {}", r.stdout);
    // The texts that 23 §4.5 and §8.4 name, with the hashes they record.
    let text = read("dist/licenses/SOURCES.toml");
    for (file, sha) in [
        (
            "dist/licenses/llvm-project/libunwind/LICENSE.TXT",
            "b5efebcaca80879234098e52d1725e6d9eb8fb96a19fce625d39184b705f7b6d",
        ),
        (
            "dist/licenses/llvm-project/compiler-rt/LICENSE.TXT",
            "1a8f1058753f1ba890de984e48f0242a3a5c29a6a8f2ed9fd813f36985387e8d",
        ),
        (
            "dist/licenses/open-sdk/LICENSE",
            "2ac8213fd5d9926209b297dd8da99f9d782c9eced8611a360fe9a7b2b0b316ce",
        ),
        (
            "dist/licenses/open-sdk/libiconv/COPYING.LIB",
            "56bdea73b6145ef6ac5259b3da390b981d840c24cb03b8e1cbc678de7ecfa18d",
        ),
        (
            "dist/licenses/zig/LICENSE",
            "5c537d6853e005298a285d508cff9ac7192cea23576c840d485b2b586a7ff177",
        ),
        (
            "dist/licenses/zig/musl-COPYRIGHT",
            "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af",
        ),
    ] {
        let entry = format!("file = \"{file}\"\n");
        let at = text
            .find(&entry)
            .unwrap_or_else(|| panic!("no entry {file}"));
        let rest = &text[at..];
        let end = rest[1..].find("[[file]]").map_or(rest.len(), |i| i + 1);
        assert!(
            rest[..end].contains(&format!("sha256 = \"{sha}\"")),
            "{file}"
        );
    }
    // The repository does not carry the Open SDK generator's manifest (GPL-2.0-only):
    // the source offer reads our own table of facts, and nothing else of the
    // Open SDK is in dist/ besides its two lists and the table.
    let mut open_sdk: Vec<String> = std::fs::read_dir(root().join("dist"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("open-sdk."))
        .collect();
    open_sdk.sort();
    assert_eq!(
        open_sdk,
        [
            "open-sdk.files.sha256",
            "open-sdk.projects.toml",
            "open-sdk.symlinks"
        ]
    );
    // A broken copy of the record fails: a changed byte, a missing entry, a
    // base image of another digest than the record's.
    let tmp = fresh("sources-broken");
    for (what, edit) in [
        ("hash", "sha256 = \"b5efebca"),
        ("missing", "file = \"dist/licenses/open-sdk/LICENSE\""),
        ("image", "@sha256:eb5578cf"),
    ] {
        let copy = tmp.join(what);
        std::fs::create_dir_all(&copy).unwrap();
        for rel in ["dist/licenses", "docker/Dockerfile.macos"] {
            let r = Command::new("cp")
                .args(["-R", "--parents", rel])
                .arg(&copy)
                .current_dir(root())
                .status()
                .unwrap();
            assert!(r.success(), "{what}: cp {rel}");
        }
        let (path, text, broken) = if what == "image" {
            // The record is the real one; the Dockerfile's base image is renewed.
            let path = copy.join("docker/Dockerfile.macos");
            let text = std::fs::read_to_string(&path).unwrap();
            let broken = text.replacen(edit, "@sha256:fb5578cf", 1);
            (path, text, broken)
        } else {
            let path = copy.join("dist/licenses/SOURCES.toml");
            let text = std::fs::read_to_string(&path).unwrap();
            let broken = if what == "hash" {
                text.replacen(edit, "sha256 = \"c5efebca", 1)
            } else {
                text.replacen(edit, "file = \"dist/licenses/open-sdk/LICENSE-gone\"", 1)
            };
            (path, text, broken)
        };
        assert_ne!(broken, text, "{what}");
        std::fs::write(&path, broken).unwrap();
        let r = py_check(SOURCES_CHECK, &[copy.to_str().unwrap()]);
        assert_ne!(r.code, 0, "{what}: {}", r.stdout);
        if what == "image" {
            // It is the tie that fails, not something else.
            assert!(
                r.stderr
                    .contains("is not the digest of the tool-builder base image"),
                "{}",
                r.stderr
            );
        }
    }
    // The same tie, read here in Rust from the real files: the digest on the
    // FROM line of `tool-builder` is the one both zig entries record.
    let dockerfile = read("docker/Dockerfile.macos");
    let from: Vec<&str> = dockerfile
        .lines()
        .filter(|l| l.starts_with("FROM ") && l.ends_with(" AS tool-builder"))
        .collect();
    assert_eq!(from.len(), 1, "{from:?}");
    let digest = from[0]
        .split('@')
        .nth(1)
        .and_then(|d| d.split(' ').next())
        .unwrap();
    assert!(
        digest.starts_with("sha256:") && digest.len() == 71,
        "{digest}"
    );
    let record = read("dist/licenses/SOURCES.toml");
    assert_eq!(
        record
            .matches(&format!("image_digest = \"{digest}\""))
            .count(),
        2,
        "both zig entries record the digest of the tool-builder base image"
    );
    assert_eq!(record.matches("zig_version = \"0.16.0\"").count(), 2);
}

// ---- FEAT-0347 R7a: SOURCE-OFFER.txt, the README templates and the examples ----

#[test]
fn the_source_offer_is_the_output_of_its_script() {
    let out = python("scripts/dist-source-offer.py", &root(), &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let committed =
        std::fs::read_to_string(root().join("dist/licenses/open-sdk/SOURCE-OFFER.txt")).unwrap();
    assert!(
        out.stdout == committed,
        "dist/licenses/open-sdk/SOURCE-OFFER.txt is not the output of scripts/dist-source-offer.py: \
         run it with --out on that file and update the file's entry in dist/licenses/SOURCES.toml"
    );
    // What the offer must say (23 section 5.6).
    for want in [
        "https://github.com/apple-oss-distributions/",
        "https://github.com/tpoechtrager/osxcross-open-sdk/tree/",
        "https://github.com/llvm/llvm-project/tree/llvmorg-16.0.6",
        "swift-corelibs-foundation/tree/swift-6.4.3-RELEASE",
        "at least 12 months after",
        "/issues",
        "unmodified",
        "not legal",
        // The commits of LLVM and swift-corelibs-foundation (OpenSDK.json of the SDK).
        "commit 7cbf1a2591520c2491aa35339f227775f4d3adf6:",
        "commit 8ddfb630bbb581f71fba5960a821dbbd9215a70e:",
        // The list is the SDK's own record, and each commit is what its tag points to.
        "(OpenSDK.json in the SDK, under 0BSD); each commit is the one that the tag\npoints to in the project's repository:",
        // The OpenGL Registry: row 65 of the SDK's LICENSES.md, no tag or commit recorded.
        "The OpenGL Registry (Khronos, Apache-2.0), the file xml/gl.xml: row 65 of\nLICENSES.md",
        "gl.h, gl3.h, glext.h, gl3ext.h and gltypes.h, and of the names in\nOpenGL.tbd",
        "records no tag and no commit of it:\n  https://github.com/KhronosGroup/OpenGL-Registry\n",
        // xz and sqlite, from the table.
        "xz (liblzma), the tag v5.0.8, commit 265e5ffb70d9c175b424621576294d28807efd9b:\n  https://github.com/tukaani-project/xz/tree/v5.0.8\n",
        "sqlite, the version 3.43.2 (the amalgamation):\n  https://www.sqlite.org/2023/sqlite-amalgamation-3430200.zip\n  (SHA-256 a17ac8792f57266847d57651c5259001d1e4e4b46be96ec0d985c953925b2a1c)\n",
    ] {
        assert!(
            committed.contains(want),
            "SOURCE-OFFER.txt does not say {want:?}"
        );
    }
    // The issue tracker's line is wrapped like the others (no long line of
    // two URLs), and the offer does not name the generator's manifest (it is not
    // in the repository).
    assert!(
        committed.contains("at\n  https://github.com/aofusa/cirka-lang/issues\nand the source"),
        "the issue tracker line"
    );
    assert!(!committed.contains("), and the source will be provided"));
    assert!(!committed.to_lowercase().contains("manifest"));
    // 53 projects of Apple's (the table's `[[git]]` entries in
    // apple-oss-distributions), each with its tree URL; the two projects that
    // the SDK's own record does not name as the source of a file are not there.
    assert_eq!(
        committed
            .matches("\n    https://github.com/apple-oss-distributions/")
            .count(),
        53
    );
    for gone in ["developer_cmds", "Librpcsvc"] {
        assert!(!committed.contains(gone), "{gone}");
    }
}

/// Copies the inputs of the offer script (`dist/pins.toml`,
/// `dist/open-sdk.projects.toml`, `Cargo.toml`) into a fresh checkout-like
/// directory and returns it.
fn offer_root(name: &str) -> Tmp {
    let tmp = fresh(name);
    std::fs::create_dir_all(tmp.join("dist")).unwrap();
    for rel in [
        "dist/pins.toml",
        "dist/open-sdk.projects.toml",
        "Cargo.toml",
    ] {
        std::fs::copy(root().join(rel), tmp.join(rel)).unwrap();
    }
    tmp
}

fn offer_in(tmp: &Path) -> Out {
    python(
        "scripts/dist-source-offer.py",
        &root(),
        &["--root", tmp.to_str().unwrap()],
    )
}

/// The generator's repository comes from `dist/pins.toml`, and the table's
/// `sdk_release` is checked against the pins: a table of another release is
/// refused, naming the table; another SDK version in the pins is the
/// directory's name in the offer. None of it is a traceback.
#[test]
fn the_source_offer_takes_the_generator_from_the_pins_and_checks_the_table() {
    let tmp = offer_root("offer-pins");
    let same = offer_in(&tmp);
    assert_eq!(same.code, 0, "{}", same.stderr);
    assert_eq!(
        same.stdout,
        read("dist/licenses/open-sdk/SOURCE-OFFER.txt"),
        "the copy of the inputs gives the committed offer"
    );
    let pins = std::fs::read_to_string(tmp.join("dist/pins.toml")).unwrap();
    let table = std::fs::read_to_string(tmp.join("dist/open-sdk.projects.toml")).unwrap();
    // Another repository in the pins (both URLs): the offer follows.
    let moved = pins.replace(
        "github.com/tpoechtrager/osxcross-open-sdk/",
        "github.com/example-org/other-sdk/",
    );
    assert_ne!(moved, pins);
    std::fs::write(tmp.join("dist/pins.toml"), &moved).unwrap();
    let o = offer_in(&tmp);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(
        o.stdout.contains(
            "https://github.com/example-org/other-sdk/tree/c5f472a028b79d4e581631e7e65318e825786183"
        ),
        "{}",
        o.stdout
    );
    assert!(!o.stdout.contains("tpoechtrager"), "{}", o.stdout);
    // The release URL and the archive URL in different repositories: refused.
    let split = pins.replacen(
        "github.com/tpoechtrager/osxcross-open-sdk/releases/download",
        "github.com/example-org/other-sdk/releases/download",
        1,
    );
    assert_ne!(split, pins);
    std::fs::write(tmp.join("dist/pins.toml"), &split).unwrap();
    let o = offer_in(&tmp);
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert!(
        o.stderr.contains("dist-source-offer: ") && o.stderr.contains("pins.toml"),
        "{}",
        o.stderr
    );
    std::fs::write(tmp.join("dist/pins.toml"), &pins).unwrap();
    // A table of another release than the pins' `release`: exit 2, the table
    // and `sdk_release` named.
    assert!(table.contains("\nsdk_release = \"c5f472a\"\n"));
    let other = table.replace("sdk_release = \"c5f472a\"", "sdk_release = \"c5f472b\"");
    assert_ne!(other, table);
    std::fs::write(tmp.join("dist/open-sdk.projects.toml"), &other).unwrap();
    let o = offer_in(&tmp);
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert!(
        o.stderr.starts_with("dist-source-offer: ")
            && o.stderr.contains("open-sdk.projects.toml")
            && o.stderr.contains("sdk_release")
            && o.stderr.contains("dist/pins.toml"),
        "{}",
        o.stderr
    );
    assert!(!o.stderr.contains("Traceback"), "{}", o.stderr);
    // Another SDK version in the pins is the SDK directory of the offer; the
    // table does not name it.
    std::fs::write(tmp.join("dist/open-sdk.projects.toml"), &table).unwrap();
    let newer = pins.replace("sdk_version = \"11.3\"", "sdk_version = \"14.3\"");
    assert_ne!(newer, pins);
    std::fs::write(tmp.join("dist/pins.toml"), newer).unwrap();
    let o = offer_in(&tmp);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("MacOSX14.3.sdk"), "{}", o.stdout);
    assert!(!o.stdout.contains("MacOSX11.3.sdk"), "{}", o.stdout);
}

/// A table that is not in its form is refused by name, never with a
/// traceback: a name listed twice, a list that is not sorted, a short or an
/// uppercase commit, a missing or an extra key, a repository that is not on
/// github.com, a bad SHA-256, a missing [[git]] entry that the offer needs, an
/// entry that the offer would drop or a repository or file with a `..`
/// component, and a missing table.
#[test]
fn the_offer_refuses_a_table_that_is_not_in_its_form() {
    let tmp = offer_root("offer-table");
    let table = std::fs::read_to_string(tmp.join("dist/open-sdk.projects.toml")).unwrap();
    // The table is sorted by name, ignoring the case (`architecture` comes
    // before `AvailabilityVersions`).
    let names: Vec<&str> = table
        .lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .map(|l| l.trim_end_matches('"'))
        .collect();
    assert_eq!(names.len(), 56);
    assert!(
        names
            .windows(2)
            .all(|w| w[0].to_lowercase() < w[1].to_lowercase()),
        "the table is sorted, ignoring the case"
    );
    let block = "[[git]]\nname = \"architecture\"\ntag = \"architecture-279\"\n\
                 commit = \"cb36ef911c3fd569c1926338b35c8a14ac0d9106\"\n\
                 repository = \"https://github.com/apple-oss-distributions/architecture\"\n\n";
    assert!(table.contains(block), "the first entry");
    // The table without the whole [[git]] block of `name`. Renaming a named
    // entry would not do: the renamed entry is refused first, as an entry
    // outside apple-oss-distributions that is not one of the three named.
    let without = |name: &str| -> String {
        let start = table
            .find(&format!("[[git]]\nname = \"{name}\"\n"))
            .unwrap_or_else(|| panic!("the entry {name}"));
        let end = start + table[start..].find("\n\n").unwrap() + 2;
        format!("{}{}", &table[..start], &table[end..])
    };
    for (what, broken, says) in [
        (
            "twice",
            table.replacen(block, &format!("{block}{block}"), 1),
            "listed twice",
        ),
        // The first entry renamed, with its repository, so that only the
        // order is wrong.
        (
            "unsorted",
            table
                .replacen("name = \"architecture\"", "name = \"zzz\"", 1)
                .replacen(
                    "apple-oss-distributions/architecture\"",
                    "apple-oss-distributions/zzz\"",
                    1,
                ),
            "not sorted",
        ),
        (
            "short commit",
            table.replacen("cb36ef911c3fd569c1926338b35c8a14ac0d9106", "cb36ef9", 1),
            "`commit`",
        ),
        (
            "uppercase commit",
            table.replacen(
                "cb36ef911c3fd569c1926338b35c8a14ac0d9106",
                "CB36EF911C3FD569C1926338B35C8A14AC0D9106",
                1,
            ),
            "`commit`",
        ),
        (
            "missing tag",
            table.replacen("tag = \"architecture-279\"\n", "", 1),
            "exactly name, tag, commit and repository",
        ),
        (
            "another key",
            table.replacen(
                "tag = \"architecture-279\"\n",
                "tag = \"architecture-279\"\norigin = \"x\"\n",
                1,
            ),
            "exactly name, tag, commit and repository",
        ),
        (
            "repository",
            table.replacen(
                "https://github.com/apple-oss-distributions/architecture",
                "https://example.org/architecture",
                1,
            ),
            "`repository`",
        ),
        ("no xz", without("xz"), "named xz"),
        ("no llvm", without("llvm-project"), "named llvm-project"),
        (
            "no swift",
            without("swift-corelibs-foundation"),
            "named swift-corelibs-foundation",
        ),
        (
            "sqlite hash",
            table.replacen("sha256 = \"a17ac879", "sha256 = \"A17ac879", 1),
            "`sha256`",
        ),
        (
            "sqlite version",
            table.replacen("version = \"3.43.2\"\n", "", 1),
            "[sqlite]",
        ),
        (
            "no opengl",
            table.replacen("\n[opengl-registry]\n", "\n[opengl]\n", 1),
            "[opengl-registry]",
        ),
        ("no git", table.replace("[[git]]", "[[gitt]]"), "[[git]]"),
        // Every entry is rendered or refused, never dropped: one that is not
        // Apple's and is not one of the three named is refused.
        (
            "unknown entry outside apple-oss-distributions",
            table.replacen(
                "\n[sqlite]\n",
                "\n[[git]]\nname = \"zzz\"\ntag = \"zzz-1\"\n\
                 commit = \"cb36ef911c3fd569c1926338b35c8a14ac0d9106\"\n\
                 repository = \"https://github.com/example-org/zzz\"\n\n[sqlite]\n",
                1,
            ),
            "only llvm-project, swift-corelibs-foundation, xz may be outside",
        ),
        (
            "apple entry whose repository is not its name",
            table.replacen(
                "https://github.com/apple-oss-distributions/architecture",
                "https://github.com/apple-oss-distributions/architecturf",
                1,
            ),
            "is not https://github.com/apple-oss-distributions/architecture",
        ),
        (
            "dot dot as a repository component",
            table.replacen(
                "https://github.com/apple-oss-distributions/architecture",
                "https://github.com/apple-oss-distributions/..",
                1,
            ),
            "`repository`",
        ),
        (
            "llvm-project under apple-oss-distributions",
            table.replacen(
                "https://github.com/llvm/llvm-project",
                "https://github.com/apple-oss-distributions/llvm-project",
                1,
            ),
            "is not one of Apple's",
        ),
        (
            "named entry whose repository is not its name",
            table.replacen(
                "https://github.com/tukaani-project/xz\"",
                "https://github.com/tukaani-project/xz-fork\"",
                1,
            ),
            "its last component must be the name",
        ),
        (
            "opengl file outside the repository",
            table.replacen("file = \"xml/gl.xml\"", "file = \"../x\"", 1),
            "`file`",
        ),
    ] {
        assert_ne!(broken, table, "{what}");
        std::fs::write(tmp.join("dist/open-sdk.projects.toml"), &broken).unwrap();
        let o = offer_in(&tmp);
        assert_eq!(o.code, 2, "{what}: {}{}", o.stdout, o.stderr);
        assert!(
            o.stderr.starts_with("dist-source-offer: ")
                && o.stderr.contains("open-sdk.projects.toml")
                && o.stderr.contains(says),
            "{what}: {}",
            o.stderr
        );
        assert!(!o.stderr.contains("Traceback"), "{what}: {}", o.stderr);
    }
}

/// An error writing `--out` is a named refusal with exit 2, not a traceback;
/// the file of a good run is the offer.
#[test]
fn the_offer_refuses_an_out_file_that_cannot_be_written() {
    let tmp = offer_root("offer-out");
    let missing = tmp.join("no-such-directory").join("offer.txt");
    let o = python(
        "scripts/dist-source-offer.py",
        &root(),
        &[
            "--root",
            tmp.to_str().unwrap(),
            "--out",
            missing.to_str().unwrap(),
        ],
    );
    assert_eq!(o.code, 2, "{}{}", o.stdout, o.stderr);
    assert!(
        o.stderr.starts_with("dist-source-offer: ")
            && o.stderr.contains("offer.txt")
            && o.stderr.contains("cannot be written"),
        "{}",
        o.stderr
    );
    assert!(!o.stderr.contains("Traceback"), "{}", o.stderr);
    assert!(o.stdout.is_empty(), "{}", o.stdout);
    let good = tmp.join("offer.txt");
    let o = python(
        "scripts/dist-source-offer.py",
        &root(),
        &[
            "--root",
            tmp.to_str().unwrap(),
            "--out",
            good.to_str().unwrap(),
        ],
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        std::fs::read_to_string(&good).unwrap(),
        read("dist/licenses/open-sdk/SOURCE-OFFER.txt")
    );
}

#[test]
fn the_readme_templates_say_what_section_8_2_asks() {
    let cases: [(&str, &[&str]); 3] = [
        (
            "linux",
            &[
                "bin/cirka --version",
                "share/examples/hello.cirka",
                "share/licenses/",
                "SOURCE-OFFER.txt",
                "glibc 2.34",
                "GLIBCXX_3.4.30",
                "libz.so.1",
                "libzstd.so.1",
            ],
        ),
        (
            "windows",
            &[
                "bin\\cirka.exe --version",
                "share\\examples\\hello.cirka",
                "share\\licenses\\",
                "SmartScreen",
            ],
        ),
        (
            "macos",
            &[
                "bin/cirka --version",
                "share/examples/hello.cirka",
                "share/licenses/",
                "SOURCE-OFFER.txt",
                "zig/ (the compiler runtime of zig",
                "xattr -dr com.apple.quarantine",
            ],
        ),
    ];
    for (os, wants) in cases {
        let rel = format!("dist/README.{os}.txt");
        let text = std::fs::read_to_string(root().join(&rel)).unwrap();
        assert!(text.contains("@VERSION@"), "{rel} has no @VERSION@");
        // The archive replaces @VERSION@ only, and refuses any other @...@.
        assert!(
            !text.replace("@VERSION@", "").contains('@'),
            "{rel} has an @ that is not @VERSION@"
        );
        for w in wants {
            assert!(text.contains(w), "{rel} does not say {w:?}");
        }
    }
}

#[test]
fn the_examples_have_their_outputs() {
    let dir = root().join("dist/examples");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "hello.cirka",
            "hello.stdout",
            "proof.cirka",
            "proof.stdout",
            "words.cirka",
            "words.stdout",
        ]
    );
    let proof = std::fs::read_to_string(dir.join("proof.cirka")).unwrap();
    assert!(proof.starts_with("-- requires: z3\n"), "{proof}");
    for want in ["requires (", "ensures (", "decreasing ("] {
        assert!(proof.contains(want), "proof.cirka has no {want:?}");
    }
    let words = std::fs::read_to_string(dir.join("words.cirka")).unwrap();
    assert!(words.contains("import Data.String"), "{words}");
}

/// The programs of `dist/examples/` run as the run tests of
/// `tests/cirkalang/run/` do (`cirkalang_run` of tests/cirkalang.rs): Core,
/// MIR and Perceus at -O0 and -O2, the interpreter and the VM print the
/// `.stdout` of the program without a leak, and native code with the debug and
/// the release runtime agrees. `proof.cirka` says `-- requires: z3`, which the
/// harness ([`cirka_integration::missing_requirement`]) skips without a z3, as
/// for every test that proves something. The README of each archive runs these
/// three programs, so what is printed here is what a user sees.
#[test]
fn the_examples_run_as_the_run_tests_do_and_print_their_outputs() {
    use cirka_testkit::{Outcome, check_expect, discover, repo_root, run_suite};
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let cases = discover(&repo_root().join("dist/examples"), &["cirka"]);
    let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["hello", "proof", "words"]);
    assert_eq!(
        cases[1].header.get("requires"),
        Some("z3"),
        "proof.cirka needs z3"
    );
    run_suite("dist-examples", &cases, |c| {
        if let Some(why) = cirka_integration::missing_requirement(c) {
            return Outcome::Skip(why);
        }
        let (core, warnings) = match cirka_integration::compile_cirka_with(
            &c.path,
            cirka_driver::pipeline::SourceTests::Strip,
            &[],
        ) {
            Ok(x) => x,
            Err(e) => return Outcome::Fail(e),
        };
        if !warnings.is_empty() {
            return Outcome::Fail(format!("unexpected warnings:\n{warnings}"));
        }
        let stdin: Vec<u8> = Vec::new();
        let mut reference = None;
        for level in [0u8, 2] {
            let mut opts = cirka_driver::pipeline::Options::new(&c.name);
            opts.opt_level = level;
            opts.build_dir = cirka_testkit::work_dir("dist-examples", &c.name);
            let out =
                match cirka_driver::pipeline::compile_core(core.clone(), &c.name, &opts, false) {
                    Ok(o) => o,
                    Err(ds) => {
                        return Outcome::Fail(
                            ds.iter()
                                .map(|d| d.message.clone())
                                .collect::<Vec<_>>()
                                .join("\n"),
                        );
                    }
                };
            let r =
                match cirka_integration::run_watching_validation(c, &format!("-O{level}"), || {
                    cirka_mir::interp::run_linked(&out.mir, &[], &stdin, u64::MAX)
                }) {
                    Ok(Ok(r)) => r,
                    Ok(Err(e)) => return Outcome::Fail(format!("-O{level}: {e}")),
                    Err(e) => return Outcome::Fail(e),
                };
            if let Err(e) = check_expect(&c.expect_file("stdout"), &r.stdout) {
                return Outcome::Fail(format!("-O{level}: {e}"));
            }
            if r.exit_code != 0 {
                return Outcome::Fail(format!("-O{level}: exit code {}", r.exit_code));
            }
            if r.leaked != 0 {
                return Outcome::Fail(format!("-O{level}: {} objects leaked", r.leaked));
            }
            // `cirka run --interp`: the VM does the same.
            match cirka_integration::check_vm_agrees(&out.mir, &[], &stdin, &r) {
                Ok(()) => {}
                Err(e) => return Outcome::Fail(format!("-O{level}: {e}")),
            }
            reference = Some((out.mir, r));
        }
        let (m, r) = reference.unwrap();
        cirka_integration::check_native_linked(
            &cfg,
            c,
            "dist-examples-native",
            &m,
            &stdin,
            &r,
            true,
            true,
            &[],
        )
    });
}
