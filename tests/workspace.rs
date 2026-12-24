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
    let text =
        std::fs::read_to_string(root().join("crates").join(krate).join("Cargo.toml")).unwrap();
    let mut in_deps = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']').trim();
            in_deps = header.ends_with("dependencies");
            if !in_deps && let Some((_, name)) = header.rsplit_once("dependencies.") {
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
    assert!(v.starts_with("aCHC "), "{v}");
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
/// fenced code blocks is not read: `](x)` in code is not a link.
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
        let prose = markdown::without_fences(&text);
        let mut rest = prose.as_str();
        while let Some(i) = rest.find("](") {
            rest = &rest[i + 2..];
            let Some(j) = rest.find(')') else { break };
            let target = &rest[..j];
            rest = &rest[j..];
            let (path, fragment) = match target.split_once('#') {
                Some((p, a)) => (p, Some(a)),
                None => (target, None),
            };
            if path.contains("://") || path.starts_with("mailto:") || path.contains(' ') {
                continue;
            }
            let linked = if path.is_empty() {
                f.clone()
            } else {
                f.parent().unwrap().join(path)
            };
            if !path.is_empty() && !linked.exists() {
                broken.push(format!(
                    "{}: {target}",
                    f.strip_prefix(root()).unwrap().display()
                ));
                continue;
            }
            // The anchors of a Markdown page; other files have none to check.
            let Some(fragment) = fragment.filter(|a| !a.is_empty()) else {
                continue;
            };
            if !linked.is_file() || linked.extension().is_none_or(|x| x != "md") {
                continue;
            }
            let page = std::fs::read_to_string(&linked).unwrap();
            if !markdown::anchors(&page).contains(&markdown::percent_decode(fragment)) {
                broken.push(format!(
                    "{}: {target} (no such heading)",
                    f.strip_prefix(root()).unwrap().display()
                ));
            }
        }
    }
    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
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
