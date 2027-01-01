//! The Release workflow's static checks (FEAT-0347, unit R1, 23-distribution.md
//! §10, ADR-428): `scripts/release-plan.py` (the tag, the version, `latest`,
//! the tag's commit in main), `scripts/release-notes.py` and
//! `scripts/check-release-workflow.py` on the real `.github/workflows/
//! release.yml` and on mutated copies of it. Nothing needs Docker, the network
//! or a built `cirka`: the tests run the scripts on files they write (and on a
//! small git repository made in a temporary directory).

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
    let dir = fresh("workflow");
    let path = dir.join("release.yml");
    std::fs::write(&path, text).unwrap();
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

/// `products` with an `env` entry `T: <expr>`.
fn products_env(expr: &str) -> String {
    mutate(PRODUCTS, &format!("{PRODUCTS}    env:\n      T: {expr}\n"))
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
    // The keys of `env` are names the workflow chooses.
    let o = check_text(&mutate(
        PRODUCTS,
        &format!("{PRODUCTS}    env:\n      My_Name: x\n"),
    ));
    assert_eq!(o.code, 0, "{}{}", o.stdout, o.stderr);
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
