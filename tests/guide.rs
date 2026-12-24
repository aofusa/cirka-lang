//! The doctest of the user guide (FEAT-0308, ADR-220 and ADR-223): the code
//! blocks of `docs/guide/**/*.md` are taken out of the pages and checked
//! with the compilers, so that the guide and the implementation do not drift
//! apart (10-testing.md §1.1).
//!
//! The info string of a block names its language (`cirka` is the v2 syntax,
//! `cirka-legacy`, `chs`, `hs`) and, after a comma, what is checked:
//!
//! - no attribute: a full program. It is compiled and run natively like the
//!   run tests do, with the leak check on, and must end with the exit code
//!   0. If the next block is an `output` block, the standard output must
//!   equal it exactly.
//! - `check`: the front end accepts it (`cirka check`, `achc check`).
//! - `fail` / `fail=E1234`: the front end rejects it, with that code.
//! - `ignore`: not checked.
//!
//! Every block of these four languages is one case of the harness (named
//! `docs/guide/<page>:<line of its opening fence>`), so the case counts of
//! the suite `guide` are those of the blocks. `CIRKA_TEST_FILTER=<part of
//! the name>` runs some: a page (`book/03-`), or one block
//! (`book/03-ownership-and-borrowing.md:64`).

use cirka_diagnostics::{Diagnostic, SourceMap, Style, render};
use cirka_driver::pipeline::SourceTests;
use cirka_integration::markdown;
use cirka_testkit::{Case, Header, Outcome, discover, repo_root, run_suite};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The language of a checked block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    /// CirkaLang in the v2 syntax.
    Cirka,
    /// CirkaLang in the legacy syntax.
    CirkaLegacy,
    /// aCHC, `.chs` (Cirka mode).
    Chs,
    /// aCHC, `.hs` (Haskell mode).
    Hs,
}

impl Lang {
    /// The extension of the file that the block is written to.
    fn ext(self) -> &'static str {
        match self {
            Lang::Cirka | Lang::CirkaLegacy => "cirka",
            Lang::Chs => "chs",
            Lang::Hs => "hs",
        }
    }
}

/// What is checked of a block (the attribute after the comma).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Mode {
    Full,
    Check,
    Fail(Option<String>),
    Ignore,
}

/// What an info string says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Info {
    /// Another language (`sh`, `toml`, `text`, …) or none: not checked.
    Other,
    /// The expected output of the program of the block before.
    Output,
    Checked(Lang, Mode),
    /// A misspelt language or an unknown attribute.
    Invalid(String),
}

/// Whether `lang`, which is none of the languages, looks like a misspelling
/// of one of them or of `output`: the same word in other letters (`Cirka`,
/// `cirka_legacy`, `.hs`) or a name that starts with `cirka`.
fn misspelt(lang: &str) -> bool {
    let norm = lang.to_ascii_lowercase().replace(['_', '.'], "-");
    let norm = norm.trim_matches('-');
    norm.starts_with("cirka") || matches!(norm, "chs" | "hs" | "output")
}

/// Whether `code` is a diagnostic code such as `E0302`.
fn is_code(code: &str) -> bool {
    code.len() == 5 && code.starts_with(['E', 'W']) && code[1..].bytes().all(|b| b.is_ascii_digit())
}

fn parse_info(info: &str) -> Info {
    let word = info.split_whitespace().next().unwrap_or("");
    let (lang, attr) = match word.split_once(',') {
        Some((l, a)) => (l, Some(a)),
        None => (word, None),
    };
    let lang = match lang {
        "cirka" => Lang::Cirka,
        "cirka-legacy" => Lang::CirkaLegacy,
        "chs" => Lang::Chs,
        "hs" => Lang::Hs,
        "output" => {
            return match attr {
                None => Info::Output,
                Some(a) => Info::Invalid(format!("`output` takes no attribute (`{a}`)")),
            };
        }
        other if misspelt(other) => {
            return Info::Invalid(format!(
                "unknown language `{other}` (the checked ones are `cirka`, `cirka-legacy`, \
                 `chs` and `hs`)"
            ));
        }
        _ => return Info::Other,
    };
    let mode = match attr {
        None => Mode::Full,
        Some("check") => Mode::Check,
        Some("ignore") => Mode::Ignore,
        Some("fail") => Mode::Fail(None),
        Some(a) => match a.strip_prefix("fail=") {
            Some(code) if is_code(code) => Mode::Fail(Some(code.to_string())),
            _ => {
                return Info::Invalid(format!(
                    "unknown attribute `{a}` (expected `check`, `fail`, `fail=E1234` or `ignore`)"
                ));
            }
        },
    };
    Info::Checked(lang, mode)
}

/// What the doctest does with a block.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// A full program, with the standard output that the `output` block
    /// after it gives, if there is one.
    Run {
        lang: Lang,
        expected: Option<String>,
    },
    Check(Lang),
    Fail(Lang, Option<String>),
    Ignore,
    /// A block that breaks the convention: a case that fails with this.
    Invalid(String),
}

/// A code block that the doctest looks at.
#[derive(Clone, Debug)]
struct Item {
    /// `docs/guide/<page>:<line>`, which names the case.
    name: String,
    /// The info string, for the report.
    info: String,
    /// The text of the block.
    source: String,
    kind: Kind,
}

/// The blocks of the page `page` (relative to `docs/guide`) with `text`
/// that are checked or break the convention. An `output` block belongs to
/// the full program just before it; any other `output` block is a failure.
fn items_of(page: &str, text: &str) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    // The full program of the previous block, which no `output` has claimed.
    let mut full: Option<usize> = None;
    for f in markdown::fences(text) {
        let name = format!("docs/guide/{page}:{}", f.line);
        let prev_full = full.take();
        let kind = if !f.closed {
            Some(Kind::Invalid(
                "the code block is not closed: the page ends before its closing fence".into(),
            ))
        } else {
            match parse_info(&f.info) {
                Info::Other => None,
                Info::Invalid(why) => Some(Kind::Invalid(why)),
                Info::Output => match prev_full {
                    Some(i) => {
                        if let Kind::Run { expected, .. } = &mut items[i].kind {
                            *expected = Some(f.text.clone());
                        }
                        None
                    }
                    None => Some(Kind::Invalid(
                        "an `output` block must follow a full program (a block of `cirka`, \
                         `cirka-legacy`, `chs` or `hs` without an attribute)"
                            .into(),
                    )),
                },
                Info::Checked(lang, mode) => Some(match mode {
                    Mode::Full => Kind::Run {
                        lang,
                        expected: None,
                    },
                    Mode::Check => Kind::Check(lang),
                    Mode::Fail(code) => Kind::Fail(lang, code),
                    Mode::Ignore => Kind::Ignore,
                }),
            }
        };
        if let Some(kind) = kind {
            if matches!(kind, Kind::Run { .. }) {
                full = Some(items.len());
            }
            items.push(Item {
                name,
                info: f.info.clone(),
                source: f.text.clone(),
                kind,
            });
        }
    }
    items
}

/// The blocks of every page under `guide`, the pages in sorted order.
fn guide_items(guide: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    for page in discover(guide, &["md"]) {
        let rel = page
            .path
            .strip_prefix(guide)
            .unwrap_or(&page.path)
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&page.path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", page.path.display()));
        items.extend(items_of(&rel, &text));
    }
    items
}

/// A name for files and directories made from the name of a case: no `/`,
/// `:` or `.` (a `:` would be a separator in a linker option).
fn stem_of(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The block written to a file of its own, as a test program.
struct Source {
    stem: String,
    path: PathBuf,
    header: Header,
}

fn write_source(item: &Item, lang: Lang) -> Result<Source, String> {
    let stem = stem_of(&item.name);
    let dir = cirka_testkit::work_dir("guide-src", &stem);
    let path = dir.join(format!("{stem}.{}", lang.ext()));
    std::fs::write(&path, &item.source)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(Source {
        stem,
        path,
        header: Header::parse(&item.source),
    })
}

/// The front end of `lang` on the block, as `cirka` / `achc` run it: the
/// Core and the rendered warnings, or the rendered diagnostics. A block is
/// read in the syntax that its language says. The leading comments of an
/// aCHC block may give `-- flags:` (`--ownership=…`), as in the run tests.
fn front_end(
    lang: Lang,
    src: &Source,
    tests: SourceTests,
) -> Result<(cirka_core::Program, String), String> {
    match lang {
        Lang::Cirka => cirka_integration::compile_cirka_with(&src.path, tests, &["--syntax=v2"]),
        Lang::CirkaLegacy => {
            cirka_integration::compile_cirka_with(&src.path, tests, &["--syntax=legacy"])
        }
        Lang::Chs | Lang::Hs => {
            let root = format!("{}/", repo_root().display());
            let show = |sm: &SourceMap, ds: &[Diagnostic]| -> String {
                ds.iter()
                    .map(|d| render(d, sm, Style::Plain))
                    .collect::<String>()
                    .replace(&root, "")
            };
            let mut sm = SourceMap::new();
            let mut opts = cirka_driver::pipeline::Options::new(&src.stem);
            opts.tests = tests;
            opts.frontend_flags = src.header.flags();
            opts.build_dir = cirka_testkit::work_dir("guide-compile", &src.stem);
            let roots = vec![src.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
            match achc::compile(&mut sm, &src.path, &roots, &opts, "test") {
                Ok(c) => Ok((c.core, show(&sm, &c.warnings))),
                Err(ds) => Err(show(&sm, &ds)),
            }
        }
    }
}

/// Whether the diagnostics `text` are those of a proof that needs Z3 when
/// Z3 is not installed (it is in the Docker image). The verify tests are
/// skipped then; so is such a block.
fn z3_missing(text: &str) -> bool {
    static NO_Z3: OnceLock<bool> = OnceLock::new();
    *NO_Z3.get_or_init(|| cirka_smt::Solver::from_env().is_none())
        && text.contains("Z3")
        && text.contains("not found")
}

/// The outcome of a block that the front end rejected but should accept.
fn rejected(diagnostics: String) -> Outcome {
    if z3_missing(&diagnostics) {
        Outcome::Skip("z3 not found (CIRKA_Z3)".into())
    } else {
        Outcome::Fail(format!("rejected:\n{diagnostics}"))
    }
}

/// Runs the Core of a full program and checks its result. This is the one
/// place where the guide's programs are run (ADR-223): natively, as the run
/// tests of the compilers run them (`check_native_linked`: the debug and
/// the release runtime, the leak check, the exit code 0). With the
/// `expected` standard output of the `output` block, that is what the
/// output must equal exactly; the MIR interpreter is not used. Without it
/// the output is not fixed: the program is also run in the interpreter, and
/// the native output must equal that. `cirka run --interp` (FEAT-0309)
/// replaces the interpreter here later.
fn run_program(
    cfg: &cirka_driver::Config,
    c: &Case,
    core: cirka_core::Program,
    expected: Option<&str>,
) -> Outcome {
    let mut opts = cirka_driver::pipeline::Options::new(&c.name);
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("guide-run", &c.name);
    let out = match cirka_driver::pipeline::compile_core(core, &c.name, &opts, false) {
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
    let (reference, interp_ok) = match expected {
        Some(want) => {
            let r = cirka_mir::interp::RunResult {
                stdout: want.to_string(),
                stderr: String::new(),
                exit_code: 0,
                stats: Default::default(),
                leaked: 0,
                orderly: true,
            };
            (r, false)
        }
        None => match cirka_mir::interp::run(&out.mir, &[], u64::MAX) {
            Ok(r) if r.exit_code != 0 => {
                return Outcome::Fail(format!("exit code {} (expected 0)", r.exit_code));
            }
            Ok(r) if r.leaked != 0 => {
                return Outcome::Fail(format!("{} objects leaked", r.leaked));
            }
            Ok(r) => (r, true),
            Err(e) => return Outcome::Fail(e.to_string()),
        },
    };
    cirka_integration::check_native_linked(
        cfg,
        c,
        "guide-native",
        &out.mir,
        &[],
        &reference,
        interp_ok,
        true,
        &[],
    )
}

fn check_block(cfg: &cirka_driver::Config, c: &Case, item: &Item) -> Outcome {
    let outcome = match &item.kind {
        Kind::Invalid(why) => Outcome::Fail(why.clone()),
        Kind::Ignore => Outcome::Skip("`ignore`".into()),
        Kind::Check(lang) => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Check) {
                Ok(_) => Outcome::Pass,
                Err(e) => rejected(e),
            },
        },
        Kind::Fail(lang, code) => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Check) {
                Ok(_) => Outcome::Fail("accepted, but `fail` expects an error".into()),
                Err(e) if z3_missing(&e) => Outcome::Skip("z3 not found (CIRKA_Z3)".into()),
                // A block that is read in the other syntax than it is
                // written in fails for that, not for what it shows.
                Err(e)
                    if e.contains(", but it is read in the ")
                        && code.as_deref() != Some("E1011") =>
                {
                    Outcome::Fail(format!(
                        "read in the other syntax than it is written in (the language of \
                         the info string?):\n{e}"
                    ))
                }
                Err(e) => match code {
                    Some(code) if !e.contains(&format!("error[{code}]")) => {
                        Outcome::Fail(format!("expected `error[{code}]`, got:\n{e}"))
                    }
                    _ => Outcome::Pass,
                },
            },
        },
        Kind::Run { lang, expected } => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Strip) {
                Err(e) => rejected(e),
                Ok((core, _warnings)) => {
                    // The work directories are named by the stem: its name
                    // has no `:`.
                    let work = Case {
                        path: c.path.clone(),
                        name: src.stem.clone(),
                        header: c.header.clone(),
                    };
                    run_program(cfg, &work, core, expected.as_deref())
                }
            },
        },
    };
    match outcome {
        Outcome::Fail(why) => Outcome::Fail(format!("```{}\n{why}", item.info)),
        o => o,
    }
}

/// Every checked block of `docs/guide/` is one case.
#[test]
fn guide_code_blocks() {
    cirka_testkit::init();
    let guide = repo_root().join("docs/guide");
    let items = guide_items(&guide);
    assert!(
        items.iter().any(|i| matches!(i.kind, Kind::Run { .. })),
        "no full program found in docs/guide"
    );
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let cases: Vec<Case> = items
        .iter()
        .map(|i| Case {
            path: repo_root().join(i.name.rsplit_once(':').map_or(i.name.as_str(), |p| p.0)),
            name: i.name.clone(),
            header: Header::parse(&i.source),
        })
        .collect();
    let by_name: HashMap<&str, &Item> = items.iter().map(|i| (i.name.as_str(), i)).collect();
    run_suite("guide", &cases, |c| {
        check_block(&cfg, c, by_name[c.name.as_str()])
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_strings_name_a_language_and_a_mode() {
        let full = |l| Info::Checked(l, Mode::Full);
        assert_eq!(parse_info("cirka"), full(Lang::Cirka));
        assert_eq!(parse_info("cirka-legacy"), full(Lang::CirkaLegacy));
        assert_eq!(parse_info("chs"), full(Lang::Chs));
        assert_eq!(parse_info("hs"), full(Lang::Hs));
        assert_eq!(
            parse_info("cirka,check"),
            Info::Checked(Lang::Cirka, Mode::Check)
        );
        assert_eq!(
            parse_info("hs,ignore"),
            Info::Checked(Lang::Hs, Mode::Ignore)
        );
        assert_eq!(
            parse_info("chs,fail"),
            Info::Checked(Lang::Chs, Mode::Fail(None))
        );
        assert_eq!(
            parse_info("cirka-legacy,fail=E0302"),
            Info::Checked(Lang::CirkaLegacy, Mode::Fail(Some("E0302".into())))
        );
        assert_eq!(parse_info("output"), Info::Output);
        for other in [
            "",
            "sh",
            "toml",
            "text",
            "rust",
            "json",
            "haskell",
            "sh,ignore",
        ] {
            assert_eq!(parse_info(other), Info::Other, "{other:?}");
        }
    }

    #[test]
    fn unknown_attributes_and_misspelt_languages_are_invalid() {
        for bad in [
            "cirka,chek",
            "cirka,fail=",
            "cirka,fail=E12",
            "cirka,fail=1200",
            "cirka,check,fail",
            "cirka,",
            "output,check",
            "Cirka",
            "cirka_legacy",
            "cirka-v2",
            "cirkalang",
            "CHS",
            ".hs",
            "Output",
        ] {
            assert!(matches!(parse_info(bad), Info::Invalid(_)), "{bad:?}");
        }
    }

    #[test]
    fn an_output_block_belongs_to_the_program_before_it() {
        let text = "\
```cirka
A
```

```output
B
```

```output
C
```

```sh
x
```
```output
D
```
```cirka,fail=E0301
F
```
```cirka,flop
G
```
```cirkaa
```
```cirka,ignore
H
```
```cirka,check
J
```
```output
K
```
```hs
I
";
        let items = items_of("p.md", text);
        let kinds: Vec<&Kind> = items.iter().map(|i| &i.kind).collect();
        assert_eq!(items.len(), 10, "{kinds:?}");
        assert_eq!(items[0].name, "docs/guide/p.md:1");
        assert_eq!(
            items[0].kind,
            Kind::Run {
                lang: Lang::Cirka,
                expected: Some("B\n".into())
            }
        );
        assert_eq!(items[0].source, "A\n");
        // A second `output`, one after a `sh` block and one after a block
        // that is not run are not expected outputs.
        assert!(matches!(items[1].kind, Kind::Invalid(_)));
        assert!(matches!(items[2].kind, Kind::Invalid(_)));
        assert_eq!(items[3].kind, Kind::Fail(Lang::Cirka, Some("E0301".into())));
        assert!(matches!(items[4].kind, Kind::Invalid(_)));
        assert!(matches!(items[5].kind, Kind::Invalid(_)));
        assert_eq!(items[6].kind, Kind::Ignore);
        assert_eq!(items[7].kind, Kind::Check(Lang::Cirka));
        // An `output` block after a block that is only checked, and a block
        // that the page never closes.
        assert!(matches!(items[8].kind, Kind::Invalid(_)));
        assert!(matches!(items[9].kind, Kind::Invalid(_)));
    }

    #[test]
    fn a_full_program_without_output_has_no_expectation() {
        let items = items_of("q.md", "```chs\nmain\n```\ntext\n```text\nx\n```\n");
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].kind,
            Kind::Run {
                lang: Lang::Chs,
                expected: None
            }
        );
        assert_eq!(items[0].info, "chs");
    }

    #[test]
    fn names_of_files_have_no_separators() {
        assert_eq!(
            stem_of("docs/guide/book/03-ownership-and-borrowing.md:64"),
            "docs_guide_book_03_ownership_and_borrowing_md_64"
        );
    }
}
