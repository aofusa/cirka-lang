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

use std::collections::HashMap;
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

/// A dummy tree, its lists and the kind, for one run of the scan. `new` is a
/// correct tree of the kind `linux`.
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
}

impl Case {
    fn new() -> Case {
        let c = Case {
            tree: fresh("scan-tree"),
            lists: fresh("scan-lists"),
            kind: "linux",
            manifest: manifest_text(&["README.txt", "bin/*", "lib/**", "libexec/**", "share/**"]),
            external: String::new(),
            open_sdk: String::new(),
            symlinks: String::new(),
            licences: "cirka/LICENSE\n".to_string(),
            apple: None,
        };
        c.put("README.txt", b"a dummy tree\n");
        c.put("lib/cirkalang/core/Prelude.cirka", b"module Prelude\n");
        c.put(
            "share/licenses/cirka/LICENSE",
            b"the licence text of the dummy\n",
        );
        c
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
    c.external = format!("{}  libexec/llvm/bin/tool\n", sha256(pinned));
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
        "missing licence" => c.licences = "cirka/LICENSE\ncirka/NOTICE\n".to_string(),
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
    c.external = format!("{}  lib/pinned.lib\n", sha256(&bytes));
    assert_scan_fails(&c.run(), "4d", "lib/pinned.lib");

    let c1 = Case::new();
    c1.elf("lib/pinned.so", &["GLIBC_2.36"]);
    let elf = std::fs::read(c1.path("lib/pinned.so")).unwrap();
    let mut c = Case::new();
    c.put("lib/pinned.so", &elf);
    c.external = format!("{}  lib/pinned.so\n", sha256(&elf));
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
    use std::os::unix::fs::PermissionsExt;
    let path = c.lists.join("fake-readelf");
    std::fs::write(&path, format!("#!/bin/sh\ncat <<'EOF'\n{text}EOF\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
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

#[test]
fn scan_passes_the_open_sdk_tree_and_checks_it_against_the_lists() {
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
    c.external = format!(
        "{h}  lib/cirka/x/pinned.txt\n{h}  {spaced}\n{o}  lib/cirka/x/absent.txt\n",
        h = sha256(body.as_bytes()),
        o = sha256(b"other")
    );
    // With the right hash a home directory path of a CI runner and an
    // IPv4-looking version do not fail; a listed path that is absent does not
    // either (one list covers several archives).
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
    c.external = String::new();
    c.put("lib/cirka/x/pinned.txt", body.as_bytes());
    let out = c.run();
    assert_scan_fails(&out, "3", "lib/cirka/x/pinned.txt");
    assert!(fail_lines(&out).len() >= 2, "{}", out.stdout);
    // A listed path that is not a regular file fails.
    let mut c = Case::new();
    c.symlink("lib/link", "../README.txt");
    c.external = format!("{}  lib/link\n", sha256(b"x"));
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
    c.kind = "light";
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
    c.external = "not a hash\n".to_string();
    bad.push(("an external list that is not sha256sum's", c));
    let mut c = Case::new();
    c.open_sdk = format!("{}  usr/x.h\n", sha256(b"x"));
    bad.push(("an Open SDK list without ./", c));
    let mut c = Case::new();
    c.symlinks = "./a-link without an arrow\n".to_string();
    bad.push(("a symlink list without an arrow", c));
    let mut c = Case::new();
    c.licences = "# nothing\n".to_string();
    bad.push(("an empty licence list", c));
    let mut c = Case::new();
    c.licences = "../outside\n".to_string();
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
    c.external = format!("{}  bin/packed\n", sha256(&packed));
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
        "tests/dist.rs",
        "tests/dist/make_inputs.py",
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
