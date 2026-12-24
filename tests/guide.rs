//! The doctest of the user guide (FEAT-0308, ADR-220 and ADR-223): the code
//! blocks of `docs/guide/**/*.md` are taken out of the pages and checked
//! with the compilers, so that the guide and the implementation do not drift
//! apart (10-testing.md §1.1).
//!
//! The info string of a block is one word: its language (`cirka` is the v2
//! syntax, `cirka-legacy`, `chs`, `hs`) and, after commas, what is checked:
//!
//! - no attribute: a full program. It is compiled and run natively like the
//!   run tests do, with the leak check on, and must end with the exit code
//!   0. If the next block is an `output` block, the standard output must
//!   equal it exactly.
//! - `check`: the front end accepts it (`cirka check`, `achc check`). An
//!   aCHC module needs a `main` even here (E0606).
//! - `fail=E1234`: the front end rejects it, with that code (the code is
//!   required: a block that only fails can fail for a reason that is not
//!   the one shown).
//! - `ignore`: not checked.
//! - `flags=--contracts=check`: a compiler flag, as the `-- flags:` header
//!   of a test gives it. It goes with a program, `check` or `fail=…`, and
//!   may be repeated. Only the flags that the front end of the language
//!   takes are allowed ([`flag_allowed`]); the syntax is the language's.
//!
//! Every fence has a language. Besides the four languages and `output`,
//! the unchecked ones in [`UNCHECKED`] are allowed; any other tag, an
//! empty one and an info string of more than one word are failures, so a
//! misspelling cannot hide a block.
//!
//! Every block of these four languages is one case of the harness (named
//! `docs/guide/<page>:<line of its opening fence>`), so the case counts of
//! the suite `guide` are those of the blocks. `CIRKA_TEST_FILTER=<part of
//! the name>` runs some: a page (`book/03-`), or one block
//! (`book/03-ownership-and-borrowing.md:64`; the filter is a substring, so
//! `:64` is also found in `:640`).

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
    /// The code that the diagnostics must have.
    Fail(String),
    Ignore,
}

/// What an info string says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Info {
    /// An unchecked language ([`UNCHECKED`]): not checked.
    Other,
    /// The expected output of the program of the block before.
    Output,
    /// A language, what is checked, and the compiler flags.
    Checked(Lang, Mode, Vec<String>),
    /// An info string that breaks the convention.
    Invalid(String),
}

/// The languages of the blocks that are not checked (`text` is a plain
/// listing, a tree or a diagnostic). Any other tag is a failure.
const UNCHECKED: [&str; 9] = [
    "sh", "text", "toml", "json", "rust", "c", "diff", "yaml", "markdown",
];

/// Whether a block of `lang` may pass `flag`: the flags that the front end
/// takes through the check and the run paths (`cirka` and `achc`), with the
/// values that do not weaken the check (`--contracts=off` and
/// `--ownership=off` would let a block pass without showing what it says).
/// The syntax is not one of them, the language of the block decides it.
fn flag_allowed(lang: Lang, flag: &str) -> bool {
    let allowed: &[&str] = match lang {
        Lang::Cirka | Lang::CirkaLegacy => &[
            "--contracts=check",
            "--contracts=verify",
            "--libraries=verify",
            "--libraries=trust",
            "--extern-items=all",
            "--extern-items=used",
        ],
        Lang::Chs | Lang::Hs => &[
            "--ownership=warn",
            "--ownership=strict",
            "--cycles=warn",
            "--cycles=error",
            "--cycles=collect",
        ],
    };
    allowed.contains(&flag)
}

/// The `-- flags:` of the leading comments of an aCHC block, which the
/// front end reads like the flags of a run test. They follow the same
/// allowlist as `flags=` ([`flag_allowed`]); else the block fails, so that a
/// comment cannot switch a check off (`-- flags: --ownership=off`).
fn header_flags(lang: Lang, header: &Header) -> Result<Vec<String>, String> {
    let flags = header.flags();
    match flags.iter().find(|f| !flag_allowed(lang, f)) {
        Some(f) => Err(format!(
            "the header flag `{f}` is not one that a block of this language may pass \
             (the same flags as `flags=`)"
        )),
        None => Ok(flags),
    }
}

/// Whether `code` is the code of an error such as `E0302` (the check looks
/// for `error[E0302]`, so a warning code cannot be expected).
fn is_code(code: &str) -> bool {
    code.len() == 5 && code.starts_with('E') && code[1..].bytes().all(|b| b.is_ascii_digit())
}

fn parse_info(info: &str) -> Info {
    if info.split_whitespace().count() > 1 {
        return Info::Invalid(format!(
            "the info string `{info}` has more than one word (write the attributes after \
             commas, without spaces: `cirka,check`)"
        ));
    }
    let (lang, attrs) = match info.split_once(',') {
        Some((l, a)) => (l, Some(a)),
        None => (info, None),
    };
    let lang = match lang {
        "cirka" => Lang::Cirka,
        "cirka-legacy" => Lang::CirkaLegacy,
        "chs" => Lang::Chs,
        "hs" => Lang::Hs,
        "output" => {
            return match attrs {
                None => Info::Output,
                Some(a) => Info::Invalid(format!("`output` takes no attribute (`{a}`)")),
            };
        }
        "" => {
            return Info::Invalid(format!(
                "the code block has no language (use one of the checked ones, `output` or an \
                 unchecked one: {})",
                UNCHECKED.join(", ")
            ));
        }
        other if UNCHECKED.contains(&other) => {
            return match attrs {
                None => Info::Other,
                Some(a) => Info::Invalid(format!(
                    "`{other}` is not checked and takes no attribute (`{a}`)"
                )),
            };
        }
        other => {
            return Info::Invalid(format!(
                "unknown language `{other}` (the checked ones are `cirka`, `cirka-legacy`, \
                 `chs` and `hs`, then `output`; the unchecked ones are {})",
                UNCHECKED.join(", ")
            ));
        }
    };
    let mut mode = None;
    let mut flags = Vec::new();
    for a in attrs.into_iter().flat_map(|a| a.split(',')) {
        if let Some(flag) = a.strip_prefix("flags=") {
            if !flag_allowed(lang, flag) {
                return Info::Invalid(format!(
                    "the flag `{flag}` is not one that a block of this language may pass"
                ));
            }
            flags.push(flag.to_string());
            continue;
        }
        let one = match a {
            "check" => Mode::Check,
            "ignore" => Mode::Ignore,
            "fail" => {
                return Info::Invalid("`fail` must name the code: `fail=E1234`".to_string());
            }
            _ => match a.strip_prefix("fail=") {
                Some(code) if is_code(code) => Mode::Fail(code.to_string()),
                _ => {
                    return Info::Invalid(format!(
                        "unknown attribute `{a}` (expected `check`, `fail=E1234`, `ignore` or \
                         `flags=--option=value`)"
                    ));
                }
            },
        };
        if mode.replace(one).is_some() {
            return Info::Invalid(
                "a block has one of `check`, `fail=…` and `ignore`, not two".to_string(),
            );
        }
    }
    if mode == Some(Mode::Ignore) && !flags.is_empty() {
        return Info::Invalid("`ignore` is not checked, so `flags=` has no effect".to_string());
    }
    Info::Checked(lang, mode.unwrap_or(Mode::Full), flags)
}

/// What the doctest does with a block.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    /// A full program, with the standard output that the `output` block
    /// after it gives, if there is one.
    Run {
        lang: Lang,
        flags: Vec<String>,
        expected: Option<String>,
    },
    Check {
        lang: Lang,
        flags: Vec<String>,
    },
    Fail {
        lang: Lang,
        code: String,
        flags: Vec<String>,
    },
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
                Info::Checked(lang, mode, flags) => Some(match mode {
                    Mode::Full => Kind::Run {
                        lang,
                        flags,
                        expected: None,
                    },
                    Mode::Check => Kind::Check { lang, flags },
                    Mode::Fail(code) => Kind::Fail { lang, code, flags },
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
    // The reader does not see a fence in a block quote: say so, instead of
    // leaving the block unchecked.
    for line in markdown::quoted_fences(text) {
        items.push(Item {
            name: format!("docs/guide/{page}:{line}"),
            info: String::new(),
            source: String::new(),
            kind: Kind::Invalid(
                "a code fence in a block quote is not read (write the block outside of the quote)"
                    .into(),
            ),
        });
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
/// `:` or `.` (a `:` would be a separator in a linker option). The hash of
/// the whole name ends it, so that two names that differ only in case or
/// in punctuation (`Foo-1.md`, `foo_1.md`) get two names.
fn stem_of(name: &str) -> String {
    let readable: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    // FNV-1a, 32 bits.
    let hash = name.bytes().fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    format!("{readable}_{hash:08x}")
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
/// aCHC block may give `-- flags:` (`--ownership=…`), as in the run tests;
/// the `flags=` of the block come after them.
fn front_end(
    lang: Lang,
    src: &Source,
    tests: SourceTests,
    flags: &[String],
) -> Result<(cirka_core::Program, String), String> {
    // The syntax of the language, then the flags of the block.
    let cirka = |syntax: &'static str| {
        let all: Vec<&str> = std::iter::once(syntax)
            .chain(flags.iter().map(String::as_str))
            .collect();
        cirka_integration::compile_cirka_with(&src.path, tests, &all)
    };
    match lang {
        Lang::Cirka => cirka("--syntax=v2"),
        Lang::CirkaLegacy => cirka("--syntax=legacy"),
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
            opts.frontend_flags = header_flags(lang, &src.header)?;
            opts.frontend_flags.extend(flags.iter().cloned());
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
        Kind::Check { lang, flags } => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Check, flags) {
                Ok(_) => Outcome::Pass,
                Err(e) => rejected(e),
            },
        },
        Kind::Fail { lang, code, flags } => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Check, flags) {
                Ok(_) => Outcome::Fail("accepted, but `fail=…` expects an error".into()),
                Err(e) if z3_missing(&e) => Outcome::Skip("z3 not found (CIRKA_Z3)".into()),
                // A block that is read in the other syntax than it is
                // written in fails for that, not for what it shows.
                Err(e) if e.contains(", but it is read in the ") && code.as_str() != "E1011" => {
                    Outcome::Fail(format!(
                        "read in the other syntax than it is written in (the language of \
                         the info string?):\n{e}"
                    ))
                }
                Err(e) if !e.contains(&format!("error[{code}]")) => {
                    Outcome::Fail(format!("expected `error[{code}]`, got:\n{e}"))
                }
                Err(_) => Outcome::Pass,
            },
        },
        Kind::Run {
            lang,
            flags,
            expected,
        } => match write_source(item, *lang) {
            Err(e) => Outcome::Fail(e),
            Ok(src) => match front_end(*lang, &src, SourceTests::Strip, flags) {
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

    fn checked(lang: Lang, mode: Mode, flags: &[&str]) -> Info {
        Info::Checked(lang, mode, flags.iter().map(|f| f.to_string()).collect())
    }

    #[test]
    fn info_strings_name_a_language_and_a_mode() {
        let full = |l| checked(l, Mode::Full, &[]);
        assert_eq!(parse_info("cirka"), full(Lang::Cirka));
        assert_eq!(parse_info("cirka-legacy"), full(Lang::CirkaLegacy));
        assert_eq!(parse_info("chs"), full(Lang::Chs));
        assert_eq!(parse_info("hs"), full(Lang::Hs));
        assert_eq!(
            parse_info("cirka,check"),
            checked(Lang::Cirka, Mode::Check, &[])
        );
        assert_eq!(
            parse_info("hs,ignore"),
            checked(Lang::Hs, Mode::Ignore, &[])
        );
        assert_eq!(
            parse_info("cirka-legacy,fail=E0302"),
            checked(Lang::CirkaLegacy, Mode::Fail("E0302".into()), &[])
        );
        assert_eq!(parse_info("output"), Info::Output);
        for other in UNCHECKED {
            assert_eq!(parse_info(other), Info::Other, "{other:?}");
        }
    }

    #[test]
    fn flags_are_part_of_the_info_string() {
        assert_eq!(
            parse_info("cirka,check,flags=--contracts=check"),
            checked(Lang::Cirka, Mode::Check, &["--contracts=check"])
        );
        // The order of the attributes is free, a flag may be repeated, and
        // a full program may have flags.
        assert_eq!(
            parse_info("cirka,flags=--contracts=verify,fail=E0501,flags=--libraries=verify"),
            checked(
                Lang::Cirka,
                Mode::Fail("E0501".into()),
                &["--contracts=verify", "--libraries=verify"]
            )
        );
        assert_eq!(
            parse_info("chs,flags=--ownership=strict"),
            checked(Lang::Chs, Mode::Full, &["--ownership=strict"])
        );
        // The flags are those of the front end of the language.
        assert!(flag_allowed(Lang::CirkaLegacy, "--contracts=check"));
        assert!(flag_allowed(Lang::Hs, "--cycles=collect"));
        for bad in [
            "cirka,flags=--ownership=strict",
            "chs,flags=--contracts=check",
            "cirka,flags=--syntax=legacy",
            "cirka,flags=-O2",
            "cirka,flags=",
            "cirka,flags=--contracts=",
            "cirka,flags=--contracts=off",
            "cirka,flags=--contracts=other",
            "chs,flags=--ownership=off",
            "cirka,fail=W0308",
            "cirka,flags=--contracts=check,ignore",
            "cirka,flags",
            "sh,flags=--contracts=check",
        ] {
            assert!(matches!(parse_info(bad), Info::Invalid(_)), "{bad:?}");
        }
    }

    #[test]
    fn header_flags_follow_the_same_allowlist() {
        let ok = Header::parse("-- flags: --ownership=strict --cycles=collect\nmain = 1\n");
        assert_eq!(
            header_flags(Lang::Hs, &ok),
            Ok(vec![
                "--ownership=strict".to_string(),
                "--cycles=collect".to_string()
            ])
        );
        for bad in [
            "-- flags: --ownership=off\n",
            "-- flags: --ownership=strict --ownership=off\n",
            "-- flags: -O2\n",
            "-- flags: --contracts=check\n",
        ] {
            let h = Header::parse(bad);
            assert!(header_flags(Lang::Chs, &h).is_err(), "{bad:?}");
        }
        assert_eq!(
            header_flags(Lang::Hs, &Header::parse("main = 1\n")),
            Ok(vec![])
        );
    }

    #[test]
    fn unknown_attributes_and_other_tags_are_invalid() {
        for bad in [
            // Attributes.
            "cirka,chek",
            "cirka,fail",
            "chs,fail",
            "cirka,fail=",
            "cirka,fail=E12",
            "cirka,fail=1200",
            "cirka,check,fail=E1200",
            "cirka,check,check",
            "cirka,",
            "cirka,check,",
            "output,check",
            // Misspelt languages.
            "Cirka",
            "cirka_legacy",
            "cirka-v2",
            "cirkalang",
            "CHS",
            ".hs",
            "Output",
            "crika",
            "hss",
            // A language that is not on the list, and no language.
            "haskell",
            "sh,ignore",
            "",
            // More than one word.
            "cirka check",
            "cirka fail=E0501",
            "cirka ,check",
            "text extra",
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
```cirka,check,flags=--contracts=check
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
                flags: vec![],
                expected: Some("B\n".into())
            }
        );
        assert_eq!(items[0].source, "A\n");
        // A second `output`, one after a `sh` block and one after a block
        // that is not run are not expected outputs.
        assert!(matches!(items[1].kind, Kind::Invalid(_)));
        assert!(matches!(items[2].kind, Kind::Invalid(_)));
        assert_eq!(
            items[3].kind,
            Kind::Fail {
                lang: Lang::Cirka,
                code: "E0301".into(),
                flags: vec![]
            }
        );
        assert!(matches!(items[4].kind, Kind::Invalid(_)));
        assert!(matches!(items[5].kind, Kind::Invalid(_)));
        assert_eq!(items[6].kind, Kind::Ignore);
        assert_eq!(
            items[7].kind,
            Kind::Check {
                lang: Lang::Cirka,
                flags: vec!["--contracts=check".into()]
            }
        );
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
                flags: vec![],
                expected: None
            }
        );
        assert_eq!(items[0].info, "chs");
    }

    #[test]
    fn untagged_blocks_and_blocks_in_quotes_fail() {
        let items = items_of(
            "r.md",
            "```\nx\n```\n```sh\ny\n```\n> ```cirka\n> z\n> ```\n",
        );
        // The untagged block (line 1) and the opening and the closing fence
        // of the quoted block (lines 7 and 9).
        let lines: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(
            lines,
            [
                "docs/guide/r.md:1",
                "docs/guide/r.md:7",
                "docs/guide/r.md:9"
            ]
        );
        assert!(items.iter().all(|i| matches!(i.kind, Kind::Invalid(_))));
    }

    #[test]
    fn names_of_files_have_no_separators_and_do_not_collide() {
        let stem = stem_of("docs/guide/book/03-ownership-and-borrowing.md:64");
        assert!(stem.starts_with("docs_guide_book_03_ownership_and_borrowing_md_64_"));
        assert!(stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
        assert_ne!(
            stem_of("docs/guide/Foo-1.md:3"),
            stem_of("docs/guide/foo_1.md:3")
        );
        assert_eq!(stem_of("a:1"), stem_of("a:1"));
    }
}
