//! Workspace-level structural tests (FEAT-0001).

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The crates that `krate` depends on, in every table of dependencies:
/// `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`,
/// `[target.….dependencies]` and `[dependencies.name]`.
fn deps_of(krate: &str) -> Vec<String> {
    deps_in(krate, true)
}

/// The crates that `krate` depends on, with or without its
/// `[dev-dependencies]` (those of a dependency are not built for a
/// dependent crate).
fn deps_in(krate: &str, dev: bool) -> Vec<String> {
    let text =
        std::fs::read_to_string(root().join("crates").join(krate).join("Cargo.toml")).unwrap();
    let mut in_deps = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']').trim();
            let wanted = dev || !header.contains("dev-dependencies");
            in_deps = header.ends_with("dependencies") && wanted;
            if !header.ends_with("dependencies")
                && wanted
                && let Some((_, name)) = header.rsplit_once("dependencies.")
            {
                out.push(name.trim().to_string());
            }
            continue;
        }
        if in_deps && let Some((name, _)) = line.split_once(['.', '=']) {
            let name = name.trim();
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// What the formatter of CirkaLang may use: the front end up to
/// elaboration (FEAT-0306, 01-architecture.md §3).
const FMT_DEPS: &[&str] = &[
    "cirka-diagnostics",
    "cirkalang-syntax",
    "cirkalang-resolve",
    "cirkalang-elab",
];

/// What the linter of CirkaLang may use: the front end up to the checker
/// (FEAT-0310, 01-architecture.md §3).
const LINT_DEPS: &[&str] = &[
    "cirka-diagnostics",
    "cirkalang-syntax",
    "cirkalang-resolve",
    "cirkalang-elab",
    "cirkalang-check",
];

/// The crates that may use the linter: the CLI, and a language server.
const LINT_USERS: &[&str] = &["cirka", "cirkalang-lsp"];

/// The crates that may use the formatter: the CLI, and the language server
/// (`textDocument/formatting`, FEAT-0311).
const FMT_USERS: &[&str] = &["cirka", "cirkalang-lsp"];

/// What the language server of CirkaLang may use: the front end, the
/// formatter and the linter (FEAT-0311, 01-architecture.md §3).
const LSP_DEPS: &[&str] = &[
    "cirka-diagnostics",
    "cirkalang-syntax",
    "cirkalang-resolve",
    "cirkalang-elab",
    "cirkalang-check",
    "cirkalang-fmt",
    "cirkalang-lint",
];

/// Shared crates must not depend on either front end, and the two front
/// ends must not depend on each other (01-architecture.md §3). Only the
/// CLI `cirka` and the language server use the formatter, which uses only
/// the front end; only they use the linter, which uses only the front end
/// too. Only the CLI uses the language server, which uses only the front
/// end, the formatter and the linter.
#[test]
fn dependency_direction() {
    for krate in ["cirkalang-lint", "cirkalang-lsp"] {
        let toml = root().join("crates").join(krate).join("Cargo.toml");
        assert!(toml.is_file(), "{} is missing", toml.display());
        assert!(
            !deps_of(krate).is_empty(),
            "no dependencies read from {}",
            toml.display()
        );
    }
    for entry in std::fs::read_dir(root().join("crates")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let deps = deps_of(&name);
        let is_achc = name.starts_with("achc");
        let is_cl = name.starts_with("cirkalang") || name == "cirka";
        for d in &deps {
            if !is_achc {
                assert!(!d.starts_with("achc"), "{name} must not depend on {d}");
            }
            if !is_cl {
                assert!(!d.starts_with("cirkalang"), "{name} must not depend on {d}");
            }
            if d == "cirkalang-fmt" {
                assert!(
                    FMT_USERS.contains(&name.as_str()),
                    "{name} must not depend on {d}"
                );
            }
            if name == "cirkalang-fmt" {
                assert!(
                    FMT_DEPS.contains(&d.as_str()),
                    "{name} must not depend on {d}"
                );
            }
            if d == "cirkalang-lint" {
                assert!(
                    LINT_USERS.contains(&name.as_str()),
                    "{name} must not depend on {d}"
                );
            }
            if name == "cirkalang-lint" {
                assert!(
                    LINT_DEPS.contains(&d.as_str()),
                    "{name} must not depend on {d}"
                );
            }
            if d == "cirkalang-lsp" {
                assert_eq!(name, "cirka", "{name} must not depend on {d}");
            }
            if name == "cirkalang-lsp" {
                assert!(
                    LSP_DEPS.contains(&d.as_str()),
                    "{name} must not depend on {d}"
                );
            }
        }
    }
}

/// The front end of CirkaLang up to the checker, and the tools built on it
/// alone (01-architecture.md §3).
const CL_FRONT_END: &[&str] = &[
    "cirkalang-syntax",
    "cirkalang-resolve",
    "cirkalang-elab",
    "cirkalang-check",
    "cirkalang-fmt",
    "cirkalang-lint",
    "cirkalang-lsp",
];

/// What the front end may not use, directly or through another crate: the
/// back end and the runtime (FEAT-0313: an edit of the code generator must
/// not rebuild the front end).
const CL_FRONT_END_FORBIDDEN: &[&str] = &["cirka-codegen-llvm", "cirka-driver", "cirka-runtime"];

/// The workspace crates that `krate` depends on, directly or transitively,
/// each with the path that reaches it. A crate's own dev-dependencies
/// count; those of the crates it reaches do not, as in Cargo.
fn closure(krate: &str) -> Vec<(String, String)> {
    let crates = root().join("crates");
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut todo: Vec<(String, String)> = deps_in(krate, true)
        .into_iter()
        .map(|d| (d.clone(), format!("{krate} -> {d}")))
        .collect();
    while let Some((d, path)) = todo.pop() {
        if seen.iter().any(|(s, _)| *s == d) || !crates.join(&d).join("Cargo.toml").is_file() {
            continue;
        }
        for next in deps_in(&d, false) {
            todo.push((next.clone(), format!("{path} -> {next}")));
        }
        seen.push((d, path));
    }
    seen
}

/// No crate of the front end of CirkaLang depends on the back end or the
/// runtime, not even through another crate (01-architecture.md §3).
#[test]
fn front_end_does_not_reach_the_back_end() {
    let mut bad = Vec::new();
    for krate in CL_FRONT_END {
        assert!(
            root()
                .join("crates")
                .join(krate)
                .join("Cargo.toml")
                .is_file(),
            "{krate} is missing"
        );
        for (d, path) in closure(krate) {
            if CL_FRONT_END_FORBIDDEN.contains(&d.as_str()) {
                bad.push(path);
            }
        }
    }
    assert!(
        bad.is_empty(),
        "forbidden dependencies:\n{}",
        bad.join("\n")
    );
    // The closure follows more than one step: the checker reaches the
    // syntax only through the resolver.
    let check = closure("cirkalang-check");
    assert!(
        check.iter().any(|(d, _)| d == "cirkalang-syntax"),
        "{check:?}"
    );
}

/// The resolver's copy of the C symbols of a generated module
/// (`cirkalang_resolve::GENERATED_SYMBOLS`, E1274) names every symbol that
/// the code generator declares or defines.
#[test]
fn generated_symbols_match() {
    let known = cirkalang_resolve::GENERATED_SYMBOLS;
    let missing: Vec<&str> = cirka_codegen_llvm::module_symbols()
        .into_iter()
        .filter(|n| known.binary_search(n).is_err())
        .collect();
    assert!(
        missing.is_empty(),
        "add to GENERATED_SYMBOLS in crates/cirkalang-resolve/src/c_names.rs: {missing:?}"
    );
}

fn run_bin(name: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(env!("CARGO"))
        .args(["run", "-q", "-p", name, "--"])
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn versions() {
    let v = run_bin("cirka", &["--version"]);
    assert!(v.starts_with("CirkaLang v0.1."), "{v}");
    let v = run_bin("achc", &["--version"]);
    // The crate's version, then the commit in parentheses (BUG-0351); the
    // commit varies (git's, CIRKA_COMMIT's, or `unknown`).
    let want = format!("aCHC v{} (", env!("CARGO_PKG_VERSION"));
    assert!(v.starts_with(&want) && v.trim_end().ends_with(')'), "{v}");
}

/// The CirkaLang version under development has a language specification
/// (docs/design/cirkalang/spec-v<version>.md, FEAT-0200) that names it and
/// lists what is out of scope.
#[test]
fn cirkalang_spec_for_current_version() {
    let v = env!("CARGO_PKG_VERSION");
    let v = v.split('-').next().unwrap();
    let p = root().join(format!("docs/design/cirkalang/spec-v{v}.md"));
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    assert!(text.contains(&format!("CirkaLang v{v}")));
    // A later version may be written as the differences from an earlier
    // specification, which it links (spec-v0.0.2.md); the chain is followed
    // to the full one, which is checked for the sections.
    let mut full = text.clone();
    let mut cur = p.clone();
    for _ in 0..16 {
        if !full.contains("からの差分") {
            break;
        }
        let base = full
            .split("](spec-v")
            .nth(1)
            .and_then(|r| r.split(".md)").next())
            .unwrap_or_else(|| panic!("{}: no link to the base spec", cur.display()))
            .to_string();
        cur = root().join(format!("docs/design/cirkalang/spec-v{base}.md"));
        full = std::fs::read_to_string(&cur).unwrap_or_else(|e| panic!("{}: {e}", cur.display()));
    }
    for section in [
        "## 3. 構文 (EBNF)",
        "## 4. 型システム",
        "## 6. 共通 Core への変換",
    ] {
        assert!(full.contains(section), "spec lacks `{section}`");
    }
    assert!(text.contains("対象外"), "spec lacks the out-of-scope list");
}

/// Relative links in the documents under docs/ (design, tasks, guide) and
/// the top level point at files that exist (FEAT-0132: the evaluation
/// report and the design documents cite each other and the tickets), and a
/// link to a heading (`page.md#anchor`, `#anchor`) points at a heading that
/// exists, under the anchor that GitHub gives it (FEAT-0308). The text of
/// fenced code blocks and of inline code spans is not read: `](x)` in code
/// is not a link. A page that the reader cannot read right (a fence that is
/// never closed, a fence in a block quote) fails too, so that no text is
/// hidden from the check without a report.
#[test]
fn doc_links_resolve() {
    use cirka_integration::markdown;
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                // docs/artifacts is git-ignored scratch output.
                if !p.ends_with("artifacts") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "md") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root().join("docs"), &mut files);
    files.push(root().join("AGENTS.md"));
    let mut broken = Vec::new();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        broken.extend(markdown::broken_links(f, &text, &root()));
        let shown = f.strip_prefix(root()).unwrap().display().to_string();
        for fence in markdown::fences(&text).iter().filter(|x| !x.closed) {
            broken.push(format!(
                "{shown}:{}: code fence is never closed",
                fence.line
            ));
        }
        for line in markdown::quoted_fences(&text) {
            broken.push(format!("{shown}:{line}: code fence in a block quote"));
        }
    }
    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
}

/// BUG-0336: GitHub cuts a table row at every `|` that is not written `\|`
/// (also inside a code span) and drops the cells beyond the header's. No row
/// of a page may have more cells than its header.
#[test]
fn doc_table_rows_fit_their_headers() {
    use cirka_integration::markdown;
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if !p.ends_with("artifacts") {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "md") {
                out.push(p);
            }
        }
    }
    // The check itself must fail on a planted page, and must see tables.
    let planted = "| a | b |\n| - | - |\n| `x|y` | 2 |\n";
    assert_eq!(markdown::tables(planted).1.len(), 1, "a wide row is missed");
    assert_eq!(markdown::tables("no table\n").0, 0);
    let mut files = Vec::new();
    walk(&root().join("docs"), &mut files);
    files.push(root().join("AGENTS.md"));
    let (mut tables, mut wide) = (0, Vec::new());
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let shown = f.strip_prefix(root()).unwrap().display().to_string();
        let (n, rows) = markdown::tables(&text);
        tables += n;
        for r in rows {
            wide.push(format!(
                "{shown}:{}: {} cells under a header of {}",
                r.line, r.cells, r.header
            ));
        }
    }
    assert!(
        tables > 0,
        "no table found in the docs: the reader is broken"
    );
    assert!(wide.is_empty(), "wide table rows:\n{}", wide.join("\n"));
}

/// BUG-0151: with `--nocapture`, libtest's result word and a harness summary
/// can share a line; scripts/test-counts.py must still count the summary.
#[test]
fn test_counts_reads_summaries_after_a_result_word() {
    let log = "\
     Running tests/harness_selftest.rs (target/debug/deps/harness_selftest-0123456789abcdef)

running 3 tests
test limits_child ... ok[harness-selftest] 2 passed, 0 failed, 0 skipped
test other ... [achc-run] 3 passed, 0 failed, 2 skipped
ok
[core] 4 passed, 0 failed, 0 skipped
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
";
    let path = std::env::temp_dir().join(format!("cirka-test-counts-{}.log", std::process::id()));
    std::fs::write(&path, log).unwrap();
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg(root().join("scripts/test-counts.py"))
        .arg(&path)
        .output()
        .expect("python3 runs scripts/test-counts.py");
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("@harness-cases\t9\t0\t2\n"), "{stdout}");
}

/// Runs scripts/test-counts.py on the logs `files` (name, text) with
/// `args` before them; the exit status, standard output and standard error.
fn run_test_counts(tag: &str, args: &[&str], files: &[(&str, &str)]) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("cirka-test-counts-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut cmd = std::process::Command::new("python3");
    cmd.arg("-I").arg(root().join("scripts/test-counts.py"));
    for a in args {
        // `@name` is the path of the file `name`.
        match a.strip_prefix('@') {
            Some(name) => cmd.arg(dir.join(name)),
            None => cmd.arg(a),
        };
    }
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
        if !name.starts_with("list") {
            cmd.arg(dir.join(name));
        }
    }
    let out = cmd.output().expect("python3 runs scripts/test-counts.py");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The runtime's unit tests under ThreadSanitizer (`scripts/ci.sh
/// runtime-tsan`, BUG-0322) count apart from the debug run (`[tsan]`, from
/// the target directory), and a full run's check against the list of the
/// tests (`--expect`, which lists only tests/ and the crates' integration
/// tests) accepts the binary and its tests filtered out.
#[test]
fn test_counts_names_the_tsan_runtime_tests_apart() {
    let log = "\
     Running unittests src/lib.rs (target/debug/deps/cirka_rt-0123456789abcdef)
test result: ok. 300 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.00s
     Running unittests src/lib.rs (target/release/deps/cirka_rt-0123456789abcdef)
test result: ok. 300 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 1.00s
     Running unittests src/lib.rs (target/rt-tsan-test/x86_64-unknown-linux-gnu/debug/deps/cirka_rt-0123456789abcdef)
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 289 filtered out; finished in 9.00s
     Running tests/core.rs (target/debug/deps/core-0123456789abcdef)
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
";
    let list = "\
     Running tests/core.rs (target/debug/deps/core-0123456789abcdef)
a: test
b: test
";
    let (ok, stdout, stderr) = run_test_counts(
        "tsan",
        &["--expect", "@list.log", "--require-passed", r"\[tsan\]$"],
        &[("list.log", list), ("runtime.log", log)],
    );
    assert!(ok, "{stdout}{stderr}");
    for row in [
        "cirka_rt <src/lib.rs>\t300\t0\t1\n",
        "cirka_rt <src/lib.rs> [release]\t300\t0\t1\n",
        "cirka_rt <src/lib.rs> [tsan]\t12\t0\t0\n",
        "core <tests/core.rs>\t2\t0\t0\n",
    ] {
        assert!(stdout.contains(row), "{row:?} in\n{stdout}");
    }
    // A run of the stage that ran no test (the filter matched nothing)
    // fails.
    let none = log.replace("12 passed", "0 passed");
    let (ok, stdout, stderr) = run_test_counts(
        "tsan-none",
        &["--require-passed", r"\[tsan\]$"],
        &[("runtime.log", &none)],
    );
    assert!(!ok, "{stdout}{stderr}");
    assert!(stderr.contains("no binary matching"), "{stderr}");
}

/// The reader of fenced code blocks that the link check uses skips the
/// blocks: a link in prose is read, the same text in code is not.
#[test]
fn doc_link_check_skips_code_blocks() {
    use cirka_integration::markdown;
    let text =
        "see [a](a.md)\n\n```cirka\ntrait T[C a](a)\n```\n\n~~~\n[x](y.md)\n~~~\n[b](b.md#top)\n";
    let prose = markdown::without_fences(text);
    let links: Vec<&str> = prose
        .match_indices("](")
        .map(|(i, _)| prose[i + 2..].split(')').next().unwrap())
        .collect();
    assert_eq!(links, ["a.md", "b.md#top"]);
}
