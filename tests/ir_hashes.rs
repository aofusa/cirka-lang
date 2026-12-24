//! The LLVM IR identity gate (FEAT-1042, ADR-257).
//!
//! `ir_hashes` compiles every program of the CirkaLang run suite
//! (`tests/cirkalang/run/**`) and of the aCHC run suite (`tests/achc/run/**`)
//! the way those suites compile the program they build natively, and prints
//! one line with the hash of the LLVM IR text that the executable build
//! passes to `clang`. Run on two builds of the compiler (before and after a
//! merge), the lines differ exactly where the generated code changed:
//!
//! ```text
//! IRHASH <repo-relative path>[#O<level>][#debug|#tsan] <bytes> <fnv-1a 64>
//! IRHASH-SKIP <label> <reason>
//! IRHASH-TOTAL <programs> <skipped> <hash of all the lines above>
//! ```
//!
//! The test is `#[ignore]` (it is a measuring tool, not a check). CI runs it
//! with `ci-shards: misc` and `ci-filter: --release -- --ignored
//! --test-threads=1 ir_hashes` (10-testing.md §6.2).
//!
//! The options are the run suites' own (`tests/cirkalang.rs`,
//! `tests/achc.rs`): the syntax header, the `-- flags:` of an aCHC program,
//! `-- opt-levels:`, `-- skip-backend: interp` (every level is built
//! natively then), `-- tsan: 1` (the ThreadSanitizer variant too). Each
//! variant is the IR of `compile_core`, which is what `build_mir` and
//! `cirka build` hand to `clang`: the optimized program of the last level
//! with the release and the debug runtime (the label has no suffix for the
//! release runtime at the last level, `#debug` for the debug runtime,
//! `#O<n>` for an earlier level, `#tsan` for ThreadSanitizer).
//!
//! Normalisation: the repository's absolute path (`<root>/`) is removed from
//! the text, so that two checkouts in different directories agree. Nothing
//! else is changed; the hash is FNV-1a 64 over the exact bytes.
//!
//! Determinism: the first programs of each suite (`DETERMINISM_CHECKED`) are
//! compiled twice, and the test fails if the two IR texts differ.

use cirka_diagnostics::{SourceMap, Style, render};
use cirka_driver::native::RuntimeKind;
use cirka_driver::pipeline::{Options, SourceTests, compile_core};
use cirka_testkit::{Case, Outcome, discover, fnv64, repo_root, run_cases, work_dir};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

/// How many programs of each suite are compiled twice.
const DETERMINISM_CHECKED: usize = 20;

/// One IR to hash: a label (the path and the variant), the optimization
/// level and the runtime it is built for.
struct Variant {
    label: String,
    level: u8,
    runtime: RuntimeKind,
}

/// The repository-relative path of `p`, with `/`.
fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// The programs of both run suites, named by their repository-relative path
/// and sorted by it. The CirkaLang programs are every `.cirka` file of every
/// version directory; the aCHC ones are the files of tests/achc/run, where a
/// directory with a `Main.hs` (or `Main.chs`) is one program (`run_programs`
/// of tests/achc.rs).
fn programs() -> Vec<Case> {
    let root = repo_root();
    let mut out = Vec::new();
    let mut versions: Vec<_> = std::fs::read_dir(root.join("tests/cirkalang/run"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    versions.sort();
    for v in versions {
        for mut c in discover(&v, &["cirka"]) {
            c.name = rel(&root, &c.path);
            out.push(c);
        }
    }
    let is_main = |p: &Path| {
        p.file_name()
            .is_some_and(|n| n == "Main.hs" || n == "Main.chs")
    };
    for mut c in discover(&root.join("tests/achc/run"), &["hs", "chs"]) {
        let own_program = is_main(&c.path)
            || !c
                .path
                .ancestors()
                .skip(1)
                .take_while(|d| !d.ends_with("run"))
                .any(|d| d.join("Main.hs").exists() || d.join("Main.chs").exists());
        if own_program {
            c.name = rel(&root, &c.path);
            out.push(c);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Whether `c` is a program of the aCHC suite.
fn is_achc(c: &Case) -> bool {
    c.name.starts_with("tests/achc/")
}

/// The IR texts that the run suite builds natively for `c`: the last level
/// of the suite's levels (every level when the interpreter cannot run the
/// program), with the debug and the release runtime, and ThreadSanitizer
/// with `-- tsan: 1`.
fn variants(c: &Case) -> Result<Vec<Variant>, String> {
    let (levels, every_level) = if is_achc(c) {
        let levels: Vec<u8> = match c.header.get("opt-levels") {
            Some(l) => l
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect(),
            None => vec![0, 2],
        };
        (levels, c.header.get("skip-backend") == Some("interp"))
    } else {
        (vec![2], false)
    };
    let Some(&last) = levels.last() else {
        return Err("`opt-levels` names no level".into());
    };
    let native: Vec<u8> = if every_level { levels } else { vec![last] };
    let mut runtimes = vec![("", RuntimeKind::Release), ("#debug", RuntimeKind::Debug)];
    if c.header.get("tsan") == Some("1") {
        runtimes.push(("#tsan", RuntimeKind::Tsan));
    }
    let mut out = Vec::new();
    for level in native {
        for (suffix, runtime) in &runtimes {
            let at = if level == last {
                String::new()
            } else {
                format!("#O{level}")
            };
            out.push(Variant {
                label: format!("{}{at}{suffix}", c.name),
                level,
                runtime: *runtime,
            });
        }
    }
    Ok(out)
}

/// The Core of a program, compiled by its front end like the run suite does.
fn core_of(c: &Case) -> Result<cirka_core::Program, String> {
    if !is_achc(c) {
        return cirka_integration::compile_cirka_with(&c.path, SourceTests::Strip, &[])
            .map(|(core, _warnings)| core);
    }
    let mut sm = SourceMap::new();
    let mut opts = Options::new(&c.name);
    // `-- flags: --ownership=…` are front end options.
    opts.frontend_flags = c.header.flags();
    let roots = vec![c.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
    match achc::compile(&mut sm, &c.path, &roots, &opts, "test") {
        Ok(compiled) => Ok(compiled.core),
        Err(ds) => Err(ds
            .iter()
            .map(|d| render(d, &sm, Style::Plain))
            .collect::<String>()),
    }
}

/// The normalised LLVM IR of `core` for a variant.
fn ir_of(c: &Case, core: &cirka_core::Program, v: &Variant, root: &str) -> Result<String, String> {
    let mut opts = Options::new(&c.name);
    opts.opt_level = v.level;
    opts.runtime = v.runtime;
    opts.build_dir = work_dir("ir-hashes", &c.name);
    compile_core(core.clone(), &c.name, &opts, false)
        .map(|out| out.llvm.replace(root, ""))
        .map_err(|ds| {
            ds.iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
                .join("; ")
        })
}

/// Compiles the program once: the label and the IR (or the reason it has
/// none) of each variant. A program that does not compile has one entry.
fn compile_all(c: &Case, root: &str) -> Vec<(String, Result<String, String>)> {
    let vs = match variants(c) {
        Ok(vs) => vs,
        Err(e) => return vec![(c.name.clone(), Err(e))],
    };
    let core = match core_of(c) {
        Ok(core) => core,
        Err(e) => return vec![(c.name.clone(), Err(e.replace(root, "")))],
    };
    vs.iter()
        .map(|v| (v.label.clone(), ir_of(c, &core, v, root)))
        .collect()
}

/// The offset of the first byte in which `a` and `b` differ (the length of
/// the shorter when one is a prefix of the other).
fn first_difference(a: &str, b: &str) -> usize {
    a.bytes()
        .zip(b.bytes())
        .position(|(x, y)| x != y)
        .unwrap_or_else(|| a.len().min(b.len()))
}

/// A reason on one line, not too long.
fn one_line(reason: &str) -> String {
    let flat: String = reason
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    if flat.is_empty() {
        "no reason".into()
    } else {
        flat
    }
}

/// The hash lines of the programs of the two run suites (see the module
/// documentation). `-- --ignored` runs it; CIRKA_TEST_FILTER=<part of a
/// path> limits it to some programs (and then the TOTAL is of those).
#[test]
#[ignore = "prints the IR hashes; run by `ci-filter: ... --ignored ... ir_hashes` (10-testing.md)"]
fn ir_hashes() {
    cirka_testkit::init();
    let cases = programs();
    assert!(
        cases.iter().any(|c| !is_achc(c)) && cases.iter().any(is_achc),
        "both run suites must have programs"
    );
    let root = format!("{}/", repo_root().display());
    // The first programs of each suite, in the sorted order.
    let checked: HashSet<String> = [false, true]
        .into_iter()
        .flat_map(|achc| {
            cases
                .iter()
                .filter(move |c| is_achc(c) == achc)
                .take(DETERMINISM_CHECKED)
                .map(|c| c.name.clone())
        })
        .collect();
    // (label, line)
    let lines: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    let filter = std::env::var("CIRKA_TEST_FILTER").ok();
    let count = cases
        .iter()
        .filter(|c| filter.as_deref().is_none_or(|p| c.name.contains(p)))
        .count();
    let rep = run_cases(&cases, |c| {
        let first = compile_all(c, &root);
        if checked.contains(&c.name) {
            let second = compile_all(c, &root);
            if first != second {
                let at = first
                    .iter()
                    .zip(&second)
                    .find(|(a, b)| a != b)
                    .map(|(a, b)| match (&a.1, &b.1) {
                        (Ok(x), Ok(y)) => format!(
                            "{}: IR differs between two compilations ({} and {} bytes, first \
                             difference at byte {})",
                            a.0,
                            x.len(),
                            y.len(),
                            first_difference(x, y)
                        ),
                        _ => format!("{}: the two compilations differ in the result", a.0),
                    })
                    .unwrap_or_else(|| "a different number of variants".into());
                return Outcome::Fail(format!("not deterministic: {at}"));
            }
        }
        let mut mine = Vec::new();
        let mut skipped = false;
        for (label, ir) in first {
            let line = match ir {
                Ok(ir) => format!("IRHASH {label} {} {:016x}", ir.len(), fnv64(ir.as_bytes())),
                Err(e) => {
                    skipped = true;
                    format!("IRHASH-SKIP {label} {}", one_line(&e))
                }
            };
            mine.push((label, line));
        }
        lines.lock().unwrap().extend(mine);
        if skipped {
            Outcome::Skip("no IR".into())
        } else {
            Outcome::Pass
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    let skipped = lines
        .iter()
        .filter(|(_, l)| l.starts_with("IRHASH-SKIP "))
        .count();
    let all: String = lines.iter().map(|(_, l)| format!("{l}\n")).collect();
    // One write: the lines are read from a log.
    println!(
        "{all}IRHASH-TOTAL {count} {skipped} {:016x}",
        fnv64(all.as_bytes())
    );
    assert!(
        rep.failed.is_empty(),
        "{}",
        rep.failed
            .iter()
            .map(|(n, m)| format!("{n}: {m}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_difference_finds_the_byte() {
        assert_eq!(first_difference("abcd", "abxd"), 2);
        assert_eq!(first_difference("abc", "abcd"), 3);
        assert_eq!(first_difference("", ""), 0);
    }

    #[test]
    fn reasons_are_one_short_line() {
        assert_eq!(one_line("a\n  b\tc"), "a b c");
        assert_eq!(one_line(""), "no reason");
        assert_eq!(one_line(&"x".repeat(500)).len(), 200);
    }

    #[test]
    fn variants_follow_the_headers() {
        let case = |name: &str, header: &str| Case {
            path: std::path::PathBuf::from(name),
            name: name.to_string(),
            header: cirka_testkit::Header::parse(header),
        };
        let labels = |c: &Case| -> Vec<String> {
            variants(c).unwrap().into_iter().map(|v| v.label).collect()
        };
        let plain = case("tests/cirkalang/run/v001/a.cirka", "");
        assert_eq!(
            labels(&plain),
            [plain.name.clone(), format!("{}#debug", plain.name)]
        );
        let tsan = case("tests/cirkalang/run/v005/a.cirka", "-- tsan: 1\n");
        assert_eq!(labels(&tsan).len(), 3);
        let c = case("tests/achc/run/h1/a.hs", "-- skip-backend: interp\n");
        assert_eq!(
            labels(&c),
            [
                "tests/achc/run/h1/a.hs#O0",
                "tests/achc/run/h1/a.hs#O0#debug",
                "tests/achc/run/h1/a.hs",
                "tests/achc/run/h1/a.hs#debug",
            ]
        );
        let two = case("tests/achc/run/h1/b.hs", "-- opt-levels: 2\n");
        assert_eq!(labels(&two).len(), 2);
        let none = case("tests/achc/run/h1/c.hs", "-- opt-levels: x\n");
        assert!(variants(&none).is_err());
    }
}
