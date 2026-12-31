//! CirkaLang front end tests: parse snapshots and syntax errors
//! (FEAT-0201; the v2 syntax: FEAT-0304).

use cirka_diagnostics::{SourceMap, Style, render};
use cirka_driver::pipeline::MAX_STACK;
use cirka_integration::compile_cirka_with;
use cirka_integration::diag_json::check_in_process;
use cirka_testkit::{Outcome, check_expect, discover, repo_root, run_suite};

/// The human output of `errs`, after checking their JSON
/// ([`check_in_process`]): a failure is added to the output.
fn render_all(name: &str, src: &str, errs: &[cirka_diagnostics::Diagnostic]) -> String {
    let mut sm = SourceMap::new();
    sm.add(name, src);
    let human: String = errs.iter().map(|d| render(d, &sm, Style::Plain)).collect();
    match check_in_process(errs, &sm) {
        Ok(()) => human,
        Err(e) => format!("{human}\nJSON: {e}"),
    }
}

/// tests/cirkalang/parse/*.cirka parse without errors; the AST dump
/// matches `.ast`.
#[test]
fn cirkalang_parse_snapshots() {
    let cases = discover(&repo_root().join("tests/cirkalang/parse"), &["cirka"]);
    assert!(!cases.is_empty());
    run_suite("cirkalang-parse", &cases, |c| {
        let src = c.source();
        let (m, errs) = cirkalang_syntax::parse(cirka_diagnostics::FileId(0), &src);
        if !errs.is_empty() {
            return Outcome::Fail(render_all(&c.name, &src, &errs));
        }
        match check_expect(
            &c.sibling("ast"),
            &cirkalang_syntax::print::print_module(&m),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// tests/cirkalang/fail/syntax/*.cirka report the errors in `.stderr`.
#[test]
fn cirkalang_syntax_errors() {
    let cases = discover(&repo_root().join("tests/cirkalang/fail/syntax"), &["cirka"]);
    assert!(!cases.is_empty());
    run_suite("cirkalang-syntax-fail", &cases, |c| {
        let src = c.source();
        let (_, errs) = cirkalang_syntax::parse(cirka_diagnostics::FileId(0), &src);
        if errs.is_empty() {
            return Outcome::Fail("no syntax error reported".into());
        }
        match check_expect(
            &c.sibling("stderr"),
            &render_all(&format!("{}.cirka", c.name), &src, &errs),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// The program in the legacy syntax that a v2 test names with the header
/// `-- same-ast-as: parse/<name>.cirka`, if it has one. A leading comment
/// that mentions the header without its form (`-- same-ast-as parse/a`),
/// or a value that is not one such file, is an error: the comparison
/// would silently not happen.
fn same_ast_as(c: &cirka_testkit::Case, src: &str) -> Result<Option<String>, String> {
    const KEY: &str = "same-ast-as";
    let Some(v) = c.header.get(KEY) else {
        let leading = src
            .lines()
            .map(str::trim)
            .take_while(|l| l.is_empty() || l.starts_with("--"));
        if let Some(l) = leading.into_iter().find(|l| l.contains(KEY)) {
            return Err(format!(
                "malformed header `{l}`: write `-- {KEY}: parse/<name>.cirka`"
            ));
        }
        return Ok(None);
    };
    let well_formed = v.starts_with("parse/")
        && v.ends_with(".cirka")
        && !v.contains(char::is_whitespace)
        && !v.contains("..");
    if !well_formed {
        return Err(format!(
            "malformed header `-- {KEY}: {v}`: write `-- {KEY}: parse/<name>.cirka`"
        ));
    }
    let path = repo_root().join("tests/cirkalang").join(v);
    std::fs::read_to_string(&path)
        .map(Some)
        .map_err(|e| format!("`-- {KEY}: {v}`: cannot read tests/cirkalang/{v}: {e}"))
}

/// The header `-- same-ast-as:` is read, or the test fails: a malformed
/// one, a value that is not a legacy program and a file that cannot be
/// read are errors, not a comparison silently skipped.
#[test]
fn same_ast_as_rejects_malformed_headers() {
    let case = |src: &str| cirka_testkit::Case {
        path: repo_root().join("tests/cirkalang/parse-v2/x.cirka"),
        name: "x".into(),
        header: cirka_testkit::Header::parse(src),
    };
    let check = |src: &str| same_ast_as(&case(src), src);
    assert_eq!(check("module M;\n"), Ok(None));
    let found = check("-- same-ast-as: parse/imports.cirka\nmodule M;\n");
    assert!(found.is_ok_and(|s| s.is_some_and(|s| s.contains("module Imports"))));
    for (src, why) in [
        (
            "-- same-ast-as parse/imports.cirka\nmodule M;\n",
            "malformed header",
        ),
        ("-- same-ast-as:\nmodule M;\n", "malformed header"),
        ("-- same-ast-as: imports.cirka\n", "malformed header"),
        (
            "-- same-ast-as: parse/../parse/imports.cirka\n",
            "malformed header",
        ),
        ("-- same-ast-as: parse/missing.cirka\n", "cannot read"),
    ] {
        let e = check(src).expect_err(src);
        assert!(e.contains(why), "{src:?}: {e}");
    }
}

/// The first line where `a` and `b` differ, with a few lines around it.
fn first_difference(a: &str, b: &str) -> String {
    let (al, bl): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let i = al
        .iter()
        .zip(&bl)
        .position(|(x, y)| x != y)
        .unwrap_or(al.len().min(bl.len()));
    let around =
        |ls: &[&str]| -> String { ls[i.saturating_sub(8)..(i + 4).min(ls.len())].join("\n") };
    format!(
        "at line {}:\n--- legacy\n{}\n--- v2\n{}",
        i + 1,
        around(&al),
        around(&bl)
    )
}

/// tests/cirkalang/parse-v2/*.cirka parse in the v2 syntax (FEAT-0304)
/// without errors; the AST dump matches `.ast` and, with the header
/// `-- same-ast-as: parse/<name>.cirka`, the AST of that program in the
/// legacy syntax: the whole AST but the source positions
/// ([`cirkalang_syntax::print::structure`]), not only what the dump shows.
#[test]
fn cirkalang_parse_v2_snapshots() {
    let cases = discover(&repo_root().join("tests/cirkalang/parse-v2"), &["cirka"]);
    assert!(!cases.is_empty());
    run_suite("cirkalang-parse-v2", &cases, |c| {
        let src = c.source();
        let (m, errs) = cirkalang_syntax::parse_v2(cirka_diagnostics::FileId(0), &src);
        if !errs.is_empty() {
            return Outcome::Fail(render_all(&c.name, &src, &errs));
        }
        let old = match same_ast_as(c, &src) {
            Ok(old) => old,
            Err(e) => return Outcome::Fail(e),
        };
        if let Some(old_src) = old {
            let old = c.header.get("same-ast-as").unwrap_or_default();
            let (om, errs) = cirkalang_syntax::parse(cirka_diagnostics::FileId(0), &old_src);
            if !errs.is_empty() {
                return Outcome::Fail(render_all(old, &old_src, &errs));
            }
            let (want, got) = (
                cirkalang_syntax::print::structure(&om),
                cirkalang_syntax::print::structure(&m),
            );
            if want != got {
                return Outcome::Fail(format!(
                    "the AST differs from that of {old} (legacy) {}",
                    first_difference(&want, &got)
                ));
            }
        }
        match check_expect(
            &c.sibling("ast"),
            &cirkalang_syntax::print::print_module(&m),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// tests/cirkalang/fail/syntax-v2/*.cirka report the errors in `.stderr`
/// in the v2 syntax (FEAT-0304).
#[test]
fn cirkalang_syntax_v2_errors() {
    let cases = discover(
        &repo_root().join("tests/cirkalang/fail/syntax-v2"),
        &["cirka"],
    );
    assert!(!cases.is_empty());
    run_suite("cirkalang-syntax-v2-fail", &cases, |c| {
        let src = c.source();
        let (_, errs) = cirkalang_syntax::parse_v2(cirka_diagnostics::FileId(0), &src);
        if errs.is_empty() {
            return Outcome::Fail("no syntax error reported".into());
        }
        match check_expect(
            &c.sibling("stderr"),
            &render_all(&format!("{}.cirka", c.name), &src, &errs),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// `src` (the file `name`) in the canonical form of the v2 syntax, which
/// is formatted to itself (FEAT-0306). The formatter checks each result:
/// the same AST, comments and function headers.
fn formatted(name: &str, src: &str) -> Result<String, String> {
    let fmt = |name: &str, src: &str| {
        cirkalang_fmt::format_v2(cirka_diagnostics::FileId(0), src)
            .map_err(|e| render_all(name, src, &e.into_diagnostics()))
    };
    let out = fmt(name, src)?;
    let again = fmt(&format!("{name} (formatted)"), &out)?;
    if again != out {
        return Err(format!(
            "formatting the result changes it:\n{}",
            cirka_testkit::line_diff(&out, &again)
        ));
    }
    Ok(out)
}

/// tests/cirkalang/fmt/*.cirka, in the v2 syntax, are formatted to `.fmt`
/// (FEAT-0306, ADR-165): every kind of declaration, comments, line breaks,
/// expressions and contracts.
#[test]
fn cirkalang_fmt_snapshots() {
    let cases = discover(&repo_root().join("tests/cirkalang/fmt"), &["cirka"]);
    assert!(!cases.is_empty());
    run_suite("cirkalang-fmt", &cases, |c| {
        let out = match formatted(&c.name, &c.source()) {
            Ok(out) => out,
            Err(e) => return Outcome::Fail(e),
        };
        match check_expect(&c.sibling("fmt"), &out) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// Whether the test source `c` under `tests` is in the v2 syntax: its
/// header `-- syntax:`, else its name, else the `syntax` of the nearest
/// `cirka.toml`, else the default syntax, in which `cirka` reads it
/// (FEAT-0307). By name, `.v2.cirka`, `parse-v2/` and `fail/syntax-v2/`
/// are in the v2 syntax, and two kinds of files that cannot have a header
/// are in the legacy syntax: the legacy goldens of bindgen
/// (`bindgen/gen/<case>.cirka`, the output of `cirka bindgen
/// --syntax=legacy`) and the inputs of `cirka fmt --to-v2` (`fmt-to-v2/`,
/// whose comments the conversion copies to the expected output).
fn in_v2(tests: &std::path::Path, c: &cirka_testkit::Case) -> bool {
    use cirkalang_resolve::Syntax;
    if let Some(s) = c.header.get("syntax") {
        return s == "v2";
    }
    if c.name.ends_with(".v2")
        || c.name.starts_with("cirkalang/parse-v2/")
        || c.name.starts_with("cirkalang/fail/syntax-v2/")
    {
        return true;
    }
    if c.name.starts_with("bindgen/gen/") || c.name.starts_with("cirkalang/fmt-to-v2/") {
        return false;
    }
    let mut dir = c.path.parent();
    while let Some(d) = dir.filter(|d| d.starts_with(tests)) {
        if d.join("cirka.toml").is_file() {
            return cirka::package::Package::load(d)
                .is_ok_and(|p| p.syntax.unwrap_or(Syntax::DEFAULT) == Syntax::V2);
        }
        dir = d.parent();
    }
    Syntax::DEFAULT == Syntax::V2
}

/// Every source of the v2 syntax under tests/ ([`in_v2`], FEAT-0306) that
/// parses is formatted, to text that is formatted to itself; the sources
/// are not changed. Those that do not parse are failure tests, or read in
/// the other syntax on purpose ([`READ_IN_THE_OTHER_SYNTAX`]). The tests
/// of `test/v2/` are formatted already (`cirka fmt --check` passes).
#[test]
fn cirkalang_fmt_v2_sources() {
    let tests = repo_root().join("tests");
    let cases: Vec<cirka_testkit::Case> = discover(&tests, &["cirka"])
        .into_iter()
        .filter(|c| in_v2(&tests, c))
        .collect();
    assert!(cases.len() >= 60, "only {} sources", cases.len());
    run_suite("cirkalang-fmt-v2-sources", &cases, |c| {
        let src = c.source();
        let (_, errs) = cirkalang_syntax::parse_v2(cirka_diagnostics::FileId(0), &src);
        if !errs.is_empty() {
            if c.name.contains("/fail/") || read_in_the_other_syntax(c) {
                return Outcome::Pass;
            }
            return Outcome::Fail(render_all(&c.name, &src, &errs));
        }
        let out = match formatted(&c.name, &src) {
            Ok(out) => out,
            Err(e) => return Outcome::Fail(e),
        };
        if c.name.starts_with("cirkalang/test/v2/") && out != src {
            return Outcome::Fail(format!(
                "not formatted: run `cirka fmt --syntax=v2 tests/{}.cirka`\n{}",
                c.name,
                cirka_testkit::line_diff(&src, &out)
            ));
        }
        Outcome::Pass
    });
}

/// The sources of `bench/` are in the v2 syntax and formatted already
/// (`cirka fmt --check` passes): the release claim of FEAT-0307.
#[test]
fn cirkalang_fmt_v2_bench_sources() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("read bench/")
            .map(|e| e.expect("entry").path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "cirka") {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(&repo_root().join("bench"), &mut files);
    assert!(files.len() >= 10, "only {} sources", files.len());
    let mut bad = Vec::new();
    for p in &files {
        let name = p.display().to_string();
        let src = std::fs::read_to_string(p).expect("read source");
        match formatted(&name, &src) {
            Ok(out) if out == src => {}
            Ok(out) => bad.push(format!(
                "{name}: not formatted\n{}",
                cirka_testkit::line_diff(&src, &out)
            )),
            Err(e) => bad.push(format!("{name}: {e}")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The v2 sources of [`cirkalang_fmt_v2_sources`] with a comment at the
/// end of every line (FEAT-0306): each is formatted, to text that is
/// formatted to itself, and keeps every comment (the formatter checks
/// that: two comments on one line would be one).
#[test]
fn cirkalang_fmt_keeps_a_comment_at_the_end_of_every_line() {
    let tests = repo_root().join("tests");
    let cases: Vec<cirka_testkit::Case> = discover(&tests, &["cirka"])
        .into_iter()
        .filter(|c| in_v2(&tests, c))
        .collect();
    assert!(cases.len() >= 60, "only {} sources", cases.len());
    run_suite("cirkalang-fmt-v2-comments", &cases, |c| {
        let src: String = c
            .source()
            .lines()
            .enumerate()
            .map(|(k, l)| format!("{l} -- c{k}\n"))
            .collect();
        let (_, errs) = cirkalang_syntax::parse_v2(cirka_diagnostics::FileId(0), &src);
        if !errs.is_empty() {
            if c.name.contains("/fail/") || read_in_the_other_syntax(c) {
                return Outcome::Pass;
            }
            return Outcome::Fail(render_all(&c.name, &src, &errs));
        }
        match formatted(&c.name, &src) {
            Ok(_) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// `cirka fmt --to-v2` on the legacy module at `path`, in the process
/// ([`cirka::fmt::to_v2_module`], with the sorts of its type variables):
/// the v2 text, or the rendered errors (whose JSON is checked too).
fn to_v2_file(path: &std::path::Path) -> Result<String, String> {
    let root = repo_root();
    let name = path
        .strip_prefix(&root)
        .unwrap_or(path)
        .display()
        .to_string();
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    let mut sm = SourceMap::new();
    let id = sm.add(name.clone(), text.clone());
    cirka::fmt::to_v2_module(&mut sm, id, &name, &text, Some(path), true).map_err(|ds| {
        let human = ds
            .iter()
            .map(|d| render(d, &sm, Style::Plain))
            .collect::<String>()
            .replace(&format!("{}/", root.display()), "");
        match check_in_process(&ds, &sm) {
            Ok(()) => human,
            Err(e) => format!("{human}\nJSON: {e}"),
        }
    })
}

/// Whether `cirka fmt` leaves `out`, the conversion of `path`, as it is
/// (and formats it to itself: [`formatted`]).
fn formatted_already(path: &std::path::Path, out: &str) -> Result<(), String> {
    let name = format!("{} (converted)", path.display());
    let formatted = formatted(&name, out)?;
    if formatted != out {
        return Err(format!(
            "`cirka fmt` changes the converted text:\n{}",
            cirka_testkit::line_diff(out, &formatted)
        ));
    }
    Ok(())
}

/// [`to_v2_file`], whose result `cirka fmt` leaves as it is
/// ([`formatted_already`]) and which a second conversion gives again.
fn to_v2_settled(path: &std::path::Path) -> Result<String, String> {
    let out = to_v2_file(path)?;
    formatted_already(path, &out)?;
    let again = to_v2_file(path)?;
    if again != out {
        return Err(format!(
            "a second conversion differs:\n{}",
            cirka_testkit::line_diff(&out, &again)
        ));
    }
    Ok(out)
}

/// tests/cirkalang/fmt-to-v2/*.cirka, in the legacy syntax, are converted
/// by `cirka fmt --to-v2` to `.v2` (FEAT-0306, ADR-167): text that resolves
/// in the v2 syntax, that `cirka fmt` leaves as it is and that a second
/// conversion gives again. Those of fail/ report the errors of `.stderr`
/// (E1011: a file of the v2 syntax; E1012: what the v2 syntax cannot
/// write). Of the legacy library of lib/, only the modules of
/// [`TO_V2_LIBRARY`] have a `.v2`; the legacy corpus converts all of them
/// ([`cirkalang_fmt_to_v2_legacy_corpus`]).
#[test]
fn cirkalang_fmt_to_v2_snapshots() {
    let cases: Vec<cirka_testkit::Case> =
        discover(&repo_root().join("tests/cirkalang/fmt-to-v2"), &["cirka"])
            .into_iter()
            .filter(|c| {
                c.name
                    .strip_prefix("lib/")
                    .is_none_or(|m| TO_V2_LIBRARY.contains(&m))
            })
            .collect();
    assert!(cases.len() >= 8, "only {} cases", cases.len());
    run_suite("cirkalang-fmt-to-v2", &cases, |c| {
        let fail = c.name.starts_with("fail/");
        let r = match (to_v2_settled(&c.path), fail) {
            (Ok(out), false) => check_expect(&c.sibling("v2"), &out),
            (Err(e), true) => check_expect(&c.sibling("stderr"), &e),
            (Ok(out), true) => Err(format!("converted:\n{out}")),
            (Err(e), false) => Err(e),
        };
        r.map_or_else(Outcome::Fail, |()| Outcome::Pass)
    });
}

/// `--to-v2` changes nothing that the v2 syntax writes (ADR-167): the
/// legacy programs of the pairs `-- same-ast-as:` of parse-v2/ (parse
/// tests, converted without what their resolution would tell) give the
/// AST of their v2 twin.
#[test]
fn cirkalang_fmt_to_v2_same_ast_pairs() {
    let cases: Vec<cirka_testkit::Case> =
        discover(&repo_root().join("tests/cirkalang/parse-v2"), &["cirka"])
            .into_iter()
            .filter(|c| c.header.get("same-ast-as").is_some())
            .collect();
    assert_eq!(cases.len(), 5);
    run_suite("cirkalang-fmt-to-v2-same-ast", &cases, |c| {
        let file = cirka_diagnostics::FileId(0);
        let old = c.header.get("same-ast-as").unwrap_or_default();
        let legacy = match same_ast_as(c, &c.source()) {
            Ok(Some(s)) => s,
            Ok(None) => return Outcome::Fail("no `-- same-ast-as:`".into()),
            Err(e) => return Outcome::Fail(e),
        };
        let info = cirkalang_fmt::LegacyInfo::default();
        let out = match cirkalang_fmt::to_v2(file, &legacy, &info) {
            Ok(out) => out,
            Err(e) => return Outcome::Fail(render_all(old, &legacy, &e.into_diagnostics())),
        };
        let (got, errs) = cirkalang_syntax::parse_v2(file, &out);
        if !errs.is_empty() {
            return Outcome::Fail(render_all(&format!("{old} (converted)"), &out, &errs));
        }
        let (want, _) = cirkalang_syntax::parse_v2(file, &c.source());
        let (want, got) = (
            cirkalang_syntax::print::structure(&want),
            cirkalang_syntax::print::structure(&got),
        );
        if want != got {
            return Outcome::Fail(format!(
                "the conversion of {old} differs from its v2 twin {}",
                first_difference(&want, &got)
            ));
        }
        Outcome::Pass
    });
}

/// The library modules that [`cirkalang_fmt_to_v2_conversions`] converts:
/// tests/cirkalang/fmt-to-v2/lib/<module>.cirka. That directory keeps the
/// legacy library as it was when `cirka fmt --to-v2` converted it to the
/// library of the v2 syntax (FEAT-0307): the 27 modules of lib/cirkalang
/// other than `Vulkan/Sys.cirka`, the directories of the roots left out
/// (`core/Prelude.cirka` is `Prelude.cirka`, `std/Std/Fs.cirka` is
/// `Std/Fs.cirka`), so that they import each other. These five are
/// conversion snapshots too ([`cirkalang_fmt_to_v2_snapshots`]: their
/// `.v2`); the legacy corpus converts all of them
/// ([`cirkalang_fmt_to_v2_legacy_corpus`]).
const TO_V2_LIBRARY: [&str; 5] = [
    "Data/Nat",
    "Data/Fin",
    "Data/Vect",
    "Data/Borrow",
    "Foreign",
];

/// The run programs that [`cirkalang_fmt_to_v2_conversions`] converts: the
/// users of [`TO_V2_LIBRARY`] and the forms of each version.
const TO_V2_PROGRAMS: [&str; 17] = [
    "run/v001/adt",
    "run/v002/derive",
    "run/v002/trait_context",
    "run/v002/result_try",
    "run/v003/borrow_array",
    "run/v003/region_graph",
    "run/v003/do_patterns",
    "run/v004/proofs",
    "run/v004/refine",
    "run/v004/totality",
    "run/v005/send",
    "run/v006/extern_records",
    "run/v006/impl_value",
    "run/v006/storable",
    "run/v007/effects",
    "run/v010/impl_wildcard_sort",
    "run/v010/settled_forms_legacy",
];

/// Runs the command `cirka` in `dir` with `args` and `stdin`.
fn run_cirka(dir: &std::path::Path, args: &[&str], stdin: &[u8]) -> cirka_testkit::RunOutput {
    let (_, cirka) = cirka_integration::cli_bins();
    let mut cmd = std::process::Command::new(cirka);
    cmd.args(args).current_dir(dir).env("NO_COLOR", "1");
    cirka_testkit::run_with_stdin(cmd, Some(stdin)).unwrap()
}

/// `cirka fmt --to-v2` keeps the meaning of what it converts (FEAT-0306,
/// ADR-167). In a work directory, the library modules [`TO_V2_LIBRARY`]
/// and the programs [`TO_V2_PROGRAMS`] are converted ([`to_v2_settled`]).
/// Each converted program
///
/// - is checked (`cirka check --syntax=v2`) and run (`cirka run
///   --syntax=v2`: its `.stdout` and `.exitcode`) by the command, with the
///   libraries of the compiler (a program with a C helper, which
///   `cirkalang_run` links, is only checked);
/// - is built in the process with the converted library modules instead of
///   those of the libraries ([`cirka::compile_with_library_dirs`], which
///   reads them in the v2 syntax as library modules: `prim` and `trusted`
///   are E1009 outside the libraries), its tests checked, and run at -O0
///   by the MIR interpreter without leaks (but a program with a C helper,
///   or one that says `-- skip-backend: interp` because the interpreter
///   cannot run it, as one that starts threads would: `run/v005/send`
///   puts values in `MVar`s without starting a thread, and is run).
#[test]
fn cirkalang_fmt_to_v2_conversions() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let work = cirka_testkit::work_dir("cirkalang-fmt-to-v2", "conversions");
    let _ = std::fs::remove_dir_all(&work);
    let lib = work.join("lib");
    for m in TO_V2_LIBRARY {
        let path = repo_root().join(format!("tests/cirkalang/fmt-to-v2/lib/{m}.cirka"));
        let out = to_v2_settled(&path).unwrap_or_else(|e| panic!("{m}:\n{e}"));
        let dest = lib.join(format!("{m}.cirka"));
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, out).unwrap();
    }
    let cases: Vec<cirka_testkit::Case> = TO_V2_PROGRAMS
        .iter()
        .map(|p| {
            let path = repo_root().join(format!("tests/cirkalang/{p}.cirka"));
            let src = std::fs::read_to_string(&path).unwrap();
            cirka_testkit::Case {
                path,
                name: p.to_string(),
                header: cirka_testkit::Header::parse(&src),
            }
        })
        .collect();
    run_suite("cirkalang-fmt-to-v2-conversions", &cases, |c| {
        if let Some(why) = cirka_integration::missing_requirement(c) {
            return Outcome::Skip(why);
        }
        let out = match to_v2_settled(&c.path) {
            Ok(out) => out,
            Err(e) => return Outcome::Fail(e),
        };
        let stem = c.path.file_stem().unwrap().to_string_lossy().to_string();
        let dir = work.join(&stem);
        std::fs::create_dir_all(&dir).unwrap();
        let main = dir.join(format!("{stem}.cirka"));
        std::fs::write(&main, &out).unwrap();
        let file = format!("{stem}.cirka");
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let want = std::fs::read_to_string(c.expect_file("stdout")).unwrap_or_default();
        let want_code: i32 = std::fs::read_to_string(c.expect_file("exitcode"))
            .map(|s| s.trim().parse().unwrap())
            .unwrap_or(0);
        // With the libraries of the compiler, by the command.
        let r = run_cirka(&dir, &["check", "--syntax=v2", &file], &[]);
        if r.code != 0 {
            return Outcome::Fail(format!("cirka check --syntax=v2:\n{}", r.stderr));
        }
        let helper = c.sibling("c").exists();
        if !helper {
            let r = run_cirka(&dir, &["run", "--syntax=v2", &file], &stdin);
            if r.stdout != want || r.code != want_code {
                return Outcome::Fail(format!(
                    "cirka run --syntax=v2: exit {} (expected {want_code})\n{}\n{}",
                    r.code,
                    cirka_testkit::line_diff(&want, &r.stdout),
                    r.stderr
                ));
            }
        }
        // With the converted library modules, in the process.
        let build = |tests| {
            let mut sm = SourceMap::new();
            let mut opts = cirka_driver::pipeline::Options::new(&stem);
            opts.tests = tests;
            opts.frontend_flags = vec!["--syntax=v2".into()];
            opts.build_dir = dir.join("_build");
            let libs = std::slice::from_ref(&lib);
            cirka::compile_with_library_dirs(&mut sm, &main, libs, &opts, &stem).map_err(|ds| {
                ds.iter()
                    .map(|d| render(d, &sm, Style::Plain))
                    .collect::<String>()
            })
        };
        if let Err(e) = build(cirka_driver::pipeline::SourceTests::Check) {
            return Outcome::Fail(format!("with the converted library modules:\n{e}"));
        }
        let core = match build(cirka_driver::pipeline::SourceTests::Strip) {
            Ok(c) if c.warnings.is_empty() => c.core,
            Ok(_) => return Outcome::Fail("warnings with the converted library modules".into()),
            Err(e) => return Outcome::Fail(format!("with the converted library modules:\n{e}")),
        };
        if helper || c.header.get("skip-backend") == Some("interp") {
            return Outcome::Pass;
        }
        let mut opts = cirka_driver::pipeline::Options::new(&stem);
        opts.build_dir = dir.join("_build");
        let mir = match cirka_driver::pipeline::compile_core(core, &stem, &opts, false) {
            Ok(o) => o.mir,
            Err(ds) => {
                let ms: Vec<String> = ds.into_iter().map(|d| d.message).collect();
                return Outcome::Fail(ms.join("\n"));
            }
        };
        match cirka_mir::interp::run(&mir, &stdin, u64::MAX) {
            Ok(r) if r.stdout == want && r.exit_code == want_code && r.leaked == 0 => Outcome::Pass,
            Ok(r) => Outcome::Fail(format!(
                "with the converted library modules: exit {} (expected {want_code}), {} \
                 objects leaked\n{}",
                r.exit_code,
                r.leaked,
                cirka_testkit::line_diff(&want, &r.stdout)
            )),
            Err(e) => Outcome::Fail(e.to_string()),
        }
    });
}

/// A variable that a legacy `impl` declares with the type of a value is
/// passed at run time (spec-v0.0.6.md §1.2): `--to-v2` writes it `many`,
/// since `implicit` erases it in the v2 syntax (open item 19 of
/// 12-cirkalang.md §9.1). The arrays of C of `Foreign` keep their sizes
/// at run time ([`cirkalang_fmt_to_v2_conversions`] runs
/// `run/v006/storable` with the converted module): in the conversion of
/// its legacy copy ([`TO_V2_LIBRARY`]) and in the library, which is that
/// conversion (FEAT-0307).
#[test]
fn cirkalang_fmt_to_v2_passes_impl_values() {
    let path = repo_root().join("tests/cirkalang/fmt-to-v2/lib/Foreign.cirka");
    let out = to_v2_settled(&path).unwrap_or_else(|e| panic!("{e}"));
    let lib =
        std::fs::read_to_string(repo_root().join("lib/cirkalang/core/Foreign.cirka")).unwrap();
    for text in [&out, &lib] {
        for head in ["Eq (CArray n a)", "Storable (CArray n a)"] {
            let line = text
                .lines()
                .find(|l| l.starts_with("impl[") && l.contains(head))
                .unwrap_or_else(|| panic!("no `impl` of {head}:\n{text}"));
            assert!(line.starts_with("impl[many n : Int, "), "{line}");
        }
    }
}

/// A function with a legacy `requires`, used as a value of a function
/// without it (BUG-0074), is checked at run time after `--to-v2` as before
/// (`--contracts=check`): the precondition is the refinement of its
/// parameter (ADR-167), and the violations are those of
/// `cirkalang_refined_values_checked_at_run_time`.
#[test]
fn cirkalang_fmt_to_v2_keeps_preconditions_of_function_values() {
    cirka_driver::native::ensure_runtime_built().unwrap();
    let path = repo_root().join("tests/cirkalang/contracts/refined_values_check.cirka");
    let out = to_v2_settled(&path).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        out.contains("fn safeDiv(n : Int, refined(d : Int | d /= 0)) -> Int { n + d }"),
        "{out}"
    );
    let dir = cirka_testkit::work_dir("cirkalang-fmt-to-v2", "refined_values_check");
    std::fs::write(dir.join("Main.cirka"), &out).unwrap();
    let args = ["run", "--syntax=v2", "--contracts=check", "Main.cirka"];
    let r = run_cirka(&dir, &args, b"21\n");
    assert_eq!(
        (r.code, r.stdout.as_str()),
        (0, "109\n2\n9\n"),
        "{}",
        r.stderr
    );
    for (stdin, violation) in [
        (
            "10\n",
            "contract violated in `Main.divAll`: parameter `d` of `Prelude.divNZ`: d /= 0",
        ),
        (
            "25\n",
            "contract violated in `Main.indexAll`: parameter `i` of `Data.Array.index`: ",
        ),
        (
            "22\n",
            "contract violated in `Main.safeAll`: parameter `d` of `Main.safeDiv`: d /= 0",
        ),
    ] {
        let r = run_cirka(&dir, &args, stdin.as_bytes());
        assert_eq!(r.code, 1, "{stdin:?}: {}", r.stderr);
        assert!(r.stderr.contains(violation), "{stdin:?}: {}", r.stderr);
    }
}

/// The legacy sources that `--to-v2` does not convert, and the error of
/// each: they are valid only with what the conversion does not have, or
/// name something with a keyword of the v2 syntax.
const TO_V2_CORPUS_UNCONVERTED: [(&str, &str); 4] = [
    // Valid only without the Prelude (`cirkalang_modules`): `Num` is also
    // the trait of the Prelude.
    ("cirkalang/modules/shapes/Geo/Shape", "E1102"),
    ("cirkalang/modules/shapes/Main", "E1102"),
    // A test that does not resolve: the program is built only without its
    // tests, and `--to-v2` converts the tests too.
    ("cirkalang/run/v002/tests_stripped", "E1101"),
    // A function named with a keyword of the v2 syntax (`effect`): the
    // legacy parse snapshot deliberately tests that it is a function in the
    // legacy syntax, so it is not renamed.
    ("cirkalang/parse/effect", "E1012"),
];

/// Every legacy source under tests/ ([`in_v2`]: not in the v2 syntax) is
/// converted by `--to-v2` (FEAT-0306): text that re-parses to the AST of
/// the conversion and resolves in the v2 syntax
/// ([`cirka::fmt::to_v2_module`] checks both) and that `cirka fmt` leaves
/// as it is ([`formatted_already`]), or fails as [`TO_V2_CORPUS_UNCONVERTED`]
/// says. The sources of the failure tests (fail/ and parse/, and the
/// modules and packages with a `<case>.stderr`) that do not convert fail
/// with errors of theirs: neither E1012, nor an internal error, nor one
/// that says that the source is in the v2 syntax ([`read_in_its_syntax`]:
/// a source converted already whose header still says `-- syntax:
/// legacy`, FEAT-0307). No source makes the converter panic. The sources
/// of the other directories are those that stay in the legacy syntax
/// (FEAT-0307): those that test it, those with a twin in the v2 syntax and
/// those that the conversion does not read (each has the header `--
/// syntax: legacy`, or is in a package with `syntax = "legacy"`). The
/// libraries are in the v2 syntax ([`cirkalang_library_is_formatted`]);
/// the corpus converts the legacy library as it was before
/// (fmt-to-v2/lib/, [`TO_V2_LIBRARY`]), the largest and most varied
/// legacy sources, which the tests of the other directories do not
/// replace once they are in the v2 syntax.
#[test]
fn cirkalang_fmt_to_v2_legacy_corpus() {
    let tests = repo_root().join("tests");
    let dirs = [
        "run",
        "contracts",
        "extern",
        "modules",
        "packages",
        "test",
        "verify",
        "fail",
        "parse",
        "fmt-to-v2/lib",
    ];
    let cases: Vec<cirka_testkit::Case> = discover(&tests, &["cirka"])
        .into_iter()
        .filter(|c| {
            dirs.iter()
                .any(|d| c.name.starts_with(&format!("cirkalang/{d}/")))
        })
        .filter(|c| !in_v2(&tests, c))
        .collect();
    let lib = cases
        .iter()
        .filter(|c| c.name.starts_with("cirkalang/fmt-to-v2/lib/"))
        .count();
    assert!(
        lib == 27 && cases.len() >= 165,
        "{lib} library modules, {} sources",
        cases.len()
    );
    run_suite("cirkalang-fmt-to-v2-corpus", &cases, |c| {
        let expected = TO_V2_CORPUS_UNCONVERTED
            .iter()
            .find(|(n, _)| *n == c.name)
            .map(|(_, code)| *code);
        let failure_test = c.name.starts_with("cirkalang/fail/")
            || c.name.starts_with("cirkalang/parse/")
            || ["modules", "packages"].iter().any(|d| {
                c.name
                    .strip_prefix(&format!("cirkalang/{d}/"))
                    .and_then(|rest| rest.split('/').next())
                    .is_some_and(|case| {
                        let dir = tests.join("cirkalang").join(d);
                        dir.join(format!("{case}.stderr")).is_file()
                    })
            });
        match (to_v2_file(&c.path), expected) {
            (Ok(out), None) => match formatted_already(&c.path, &out) {
                Ok(()) => Outcome::Pass,
                Err(e) => Outcome::Fail(e),
            },
            (Err(e), Some(code)) if e.contains(&format!("error[{code}]")) => Outcome::Pass,
            (Err(e), None)
                if failure_test
                    && !e.contains("E1012")
                    && !e.contains("internal compiler error") =>
            {
                read_in_its_syntax(&c.path, &e).map_or_else(Outcome::Fail, |()| Outcome::Pass)
            }
            (Ok(_), Some(code)) => Outcome::Fail(format!(
                "converted, but {code} was expected: remove it from TO_V2_CORPUS_UNCONVERTED"
            )),
            (Err(e), _) => Outcome::Fail(e),
        }
    });
}

/// The libraries are written in the v2 syntax (FEAT-0307,
/// `cirkalang_resolve::LIBRARY_SYNTAX`), in the canonical form of
/// `cirka fmt`: `cirka fmt --check --syntax=v2` passes on every module of
/// lib/cirkalang. `Vulkan/Sys.cirka` too: it is the output of
/// `cirka bindgen --syntax=v2` for vulkan_core.h, which writes that form
/// (`bindgen_system_headers` in tests/bindgen.rs regenerates it).
#[test]
fn cirkalang_library_is_formatted() {
    assert_eq!(
        cirkalang_resolve::LIBRARY_SYNTAX,
        cirkalang_resolve::Syntax::V2
    );
    let lib = repo_root().join("lib/cirkalang");
    let modules = discover(&lib, &["cirka"]).len();
    assert!(modules >= 28, "only {modules} modules");
    // With CIRKA_BLESS=1 the modules are formatted first, so that a change
    // of the canonical form (BUG-0212) shows in the bless patch.
    if cirka_testkit::bless() {
        let w = run_cirka(&lib, &["fmt", "--syntax=v2", "."], &[]);
        assert_eq!(
            w.code, 0,
            "`cirka fmt --syntax=v2` in lib/cirkalang failed: {}",
            w.stderr
        );
    }
    let r = run_cirka(&lib, &["fmt", "--check", "--syntax=v2", "."], &[]);
    assert_eq!(
        (r.code, r.stdout.as_str(), r.stderr.as_str()),
        (0, "", ""),
        "`cirka fmt --check --syntax=v2` in lib/cirkalang: format the modules it lists with \
         `cirka fmt --syntax=v2`"
    );
}

/// Multi-module programs under tests/cirkalang/modules/<name>/Main.cirka
/// (FEAT-0202): the resolved program matches `<name>.rn`, or the
/// diagnostics match `<name>.stderr` when that file exists. The modules
/// are read in the syntax that the header `-- syntax:` of `Main.cirka`
/// names, else in the default syntax (FEAT-0307).
#[test]
fn cirkalang_modules() {
    let dir = repo_root().join("tests/cirkalang/modules");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let mut failed = Vec::new();
    for n in names {
        let main = dir.join(&n).join("Main.cirka");
        let header = cirka_testkit::Header::parse(&std::fs::read_to_string(&main).unwrap());
        let syntax = match header.get("syntax") {
            Some(s) => cirkalang_resolve::Syntax::from_name(s)
                .unwrap_or_else(|| panic!("{n}: unknown syntax in `-- syntax: {s}`")),
            None => cirkalang_resolve::Syntax::DEFAULT,
        };
        let mut sm = SourceMap::new();
        let opts = cirkalang_resolve::Options {
            prelude: false,
            syntax,
            ..Default::default()
        };
        let r = cirkalang_resolve::resolve_file(&mut sm, &main, &[], &opts);
        let root = format!("{}/", repo_root().display());
        let (path, text) = match r {
            Ok(p) => (
                dir.join(format!("{n}.rn")),
                cirkalang_resolve::print::print_program(&p),
            ),
            Err(errs) => {
                let text = errs
                    .iter()
                    .map(|d| render(d, &sm, Style::Plain))
                    .collect::<String>()
                    .replace(&root, "");
                if let Err(e) = read_in_its_syntax(&main, &text) {
                    failed.push(format!("{n}: {e}"));
                    continue;
                }
                (dir.join(format!("{n}.stderr")), text)
            }
        };
        if let Err(e) = check_expect(&path, &text) {
            failed.push(format!("{n}: {e}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Compiles a CirkaLang program to Core with the frontend of `cirka`.
fn compile_cirka(path: &std::path::Path) -> Result<(cirka_core::Program, String), String> {
    compile_cirka_with(path, cirka_driver::pipeline::SourceTests::Strip, &[])
}

/// Compiles the program of a test case in the syntax that its header
/// names: `-- syntax: v2` is `--syntax=v2` (FEAT-0304) and `-- syntax:
/// legacy` is `--syntax=legacy`; without the header, the default syntax
/// ([`compile_cirka_with`]).
fn compile_case(
    c: &cirka_testkit::Case,
    tests: cirka_driver::pipeline::SourceTests,
) -> Result<(cirka_core::Program, String), String> {
    compile_cirka_with(&c.path, tests, &[])
}

/// The failure tests that are read in the other syntax than the one they
/// are written in on purpose (FEAT-0306): only their diagnostics may say
/// so ([`read_in_its_syntax`]).
const READ_IN_THE_OTHER_SYNTAX: [&str; 2] = [
    "tests/cirkalang/fail/syntax-mode",
    "tests/cirkalang/packages/wrong_syntax",
];

/// Whether the test source `c` is one of [`READ_IN_THE_OTHER_SYNTAX`]:
/// like a failure test, it need not parse in the syntax it is read in.
fn read_in_the_other_syntax(c: &cirka_testkit::Case) -> bool {
    let root = repo_root();
    let rel = c.path.strip_prefix(&root).unwrap_or(c.path.as_path());
    READ_IN_THE_OTHER_SYNTAX.iter().any(|d| rel.starts_with(d))
}

/// An error when `out`, the diagnostics of the test source or package at
/// `path`, say that it is read in the other syntax than the one it is
/// written in (E1011, or the note on a file that looks like the other
/// syntax), unless it is one of [`READ_IN_THE_OTHER_SYNTAX`]. Then its
/// header `-- syntax:` (or its `cirka.toml`) names the wrong syntax, and
/// blessing would record that one error as the expected output of a test
/// that then checks nothing else: a source that `cirka fmt --to-v2`
/// converted keeps the header `-- syntax: legacy` of the legacy source
/// (FEAT-0307).
fn read_in_its_syntax(path: &std::path::Path, out: &str) -> Result<(), String> {
    let root = repo_root();
    let rel = path.strip_prefix(&root).unwrap_or(path);
    if !out.contains(", but it is read in the ")
        || READ_IN_THE_OTHER_SYNTAX.iter().any(|d| rel.starts_with(d))
    {
        return Ok(());
    }
    Err(format!(
        "{} is read in the other syntax than the one it is written in: correct \
         its header `-- syntax:` or the `syntax` of its `cirka.toml` (a source \
         converted by `cirka fmt --to-v2` keeps the `-- syntax: legacy` of the \
         legacy source)\n{out}",
        rel.display()
    ))
}

/// A failure test compiled as `cirka` compiles it (fail/ and verify/fail/):
/// the program is rejected, in its own syntax ([`read_in_its_syntax`]),
/// with the diagnostics of `.stderr`.
fn rejected_as_expected(
    c: &cirka_testkit::Case,
    tests: cirka_driver::pipeline::SourceTests,
) -> Outcome {
    let out = match compile_case(c, tests) {
        Ok(_) => return Outcome::Fail("the program was accepted".into()),
        Err(e) => e,
    };
    if let Err(e) = read_in_its_syntax(&c.path, &out) {
        return Outcome::Fail(e);
    }
    match check_expect(&c.sibling("stderr"), &out) {
        Ok(()) => Outcome::Pass,
        Err(e) => Outcome::Fail(e),
    }
}

/// A failure test that `cirka fmt --to-v2` converted but whose header
/// still says `-- syntax: legacy` fails ([`read_in_its_syntax`],
/// FEAT-0307), also when its expected output is its E1011 (as blessing
/// would record it), and the conversion corpus does not take that E1011
/// for the error of a failure test. Without the header, the source is
/// read in the default syntax.
#[test]
fn cirkalang_failure_tests_are_read_in_their_syntax() {
    use cirka_driver::pipeline::SourceTests;
    use cirkalang_resolve::Syntax;
    let dir = cirka_testkit::work_dir("cirkalang-misread", "converted");
    let path = dir.join("header_says_legacy.cirka");
    let header = "-- syntax: legacy\n";
    let v2 = "module Main;\n\nfn main() -> IO () { printInt (1 + 2) }\n";
    std::fs::write(&path, format!("{header}{v2}")).unwrap();
    let out = compile_cirka_with(&path, SourceTests::Strip, &[]).unwrap_err();
    assert!(
        out.contains("error[E1011]: this file is in the v2 syntax"),
        "{out}"
    );
    std::fs::write(path.with_extension("stderr"), &out).unwrap();
    let case = cirka_testkit::Case {
        path: path.clone(),
        name: "header_says_legacy".into(),
        header: cirka_testkit::Header::parse(header),
    };
    match rejected_as_expected(&case, SourceTests::Strip) {
        Outcome::Fail(e) => assert!(
            e.contains("is read in the other syntax than the one it is written in"),
            "{e}"
        ),
        _ => panic!("a failure test read in the other syntax passed"),
    }
    let conversion = to_v2_file(&path).unwrap_err();
    assert!(
        conversion.contains("error[E1011]") && read_in_its_syntax(&path, &conversion).is_err(),
        "{conversion}"
    );
    // The tests that are read in the other syntax on purpose pass.
    let mode = repo_root().join("tests/cirkalang/fail/syntax-mode/v2_file_in_legacy.cirka");
    assert_eq!(read_in_its_syntax(&mode, &out), Ok(()));
    // Without the header, the source is read in the default syntax.
    std::fs::write(&path, v2).unwrap();
    let r = compile_cirka_with(&path, SourceTests::Strip, &[]);
    assert_eq!(r.is_ok(), Syntax::DEFAULT == Syntax::V2, "{:?}", r.err());
}

/// CirkaLang programs under tests/cirkalang/run/v<version>/ (FEAT-0205):
/// Core → MIR → Perceus at -O0 and -O2, the interpreter prints `.stdout`
/// (exit code `.exitcode`, default 0) without leaks, and native code with
/// the debug and release runtimes agrees. Programs with threads, which the
/// interpreter does not run, say `-- skip-backend: interp` (spec-v0.0.5.md
/// §1.5): native code alone prints `.stdout`. A `.c` file next to a
/// program is its C helper (spec-v0.0.6.md §1), loaded by the interpreter
/// and linked with native code. A program with `-- requires:` is skipped
/// without what it names (`vulkan`: glslc and a Vulkan device, spec-v0.0.6.md
/// §3; `lib:<name>`: a C library, §4); the shaders `<name>.<shader>.comp`
/// of a program are compiled for its C helper. The header `-- syntax:
/// legacy|v2` chooses the syntax of a program (`--syntax=`, FEAT-0304),
/// else it is read in the default syntax ([`compile_cirka_with`]). On
/// macOS and Windows, `<name>.<os>.stdout` (and `.exitcode`) replaces
/// `<name>.stdout` when it exists ([`cirka_testkit::Case::expect_file`]).
#[test]
fn cirkalang_run() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let mut cases = Vec::new();
    for v in std::fs::read_dir(repo_root().join("tests/cirkalang/run")).unwrap() {
        cases.extend(discover(&v.unwrap().path(), &["cirka"]));
    }
    assert!(!cases.is_empty());
    run_suite("cirkalang-run", &cases, |c| {
        if let Some(why) = cirka_integration::missing_requirement(c) {
            return Outcome::Skip(why);
        }
        let (core, warnings) = match compile_case(c, cirka_driver::pipeline::SourceTests::Strip) {
            Ok(x) => x,
            Err(e) => return Outcome::Fail(e),
        };
        if !warnings.is_empty() {
            return Outcome::Fail(format!("unexpected warnings:\n{warnings}"));
        }
        // Normal builds contain no tests (FEAT-0216).
        if let Some(b) = core.binds.iter().find(|b| b.name.contains("test$")) {
            return Outcome::Fail(format!("test `{}` left in a normal build", b.name));
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let want_code: i32 = std::fs::read_to_string(c.expect_file("exitcode"))
            .map(|s| s.trim().parse().unwrap())
            .unwrap_or(0);
        let interp_ok = c.header.get("skip-backend") != Some("interp");
        let link_args = match cirka_integration::c_helper(&cfg, c, "cirkalang-run") {
            Ok(a) => a,
            Err(e) => return Outcome::Fail(e),
        };
        let libs = cirka_integration::helper_libraries(c, "cirkalang-run");
        let mut reference = None;
        for level in [0u8, 2] {
            let mut opts = cirka_driver::pipeline::Options::new(&c.name);
            opts.opt_level = level;
            opts.build_dir = cirka_testkit::work_dir("cirkalang-run", &c.name);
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
            if !interp_ok {
                let r = cirka_mir::interp::RunResult {
                    stdout: std::fs::read_to_string(c.expect_file("stdout")).unwrap_or_default(),
                    stderr: String::new(),
                    exit_code: want_code,
                    stats: Default::default(),
                    leaked: 0,
                    orderly: want_code == 0,
                };
                reference = Some((out.mir, r));
                continue;
            }
            // The Vulkan validation layer writes to this process's fd 1
            // (BUG-0287): watched in this stage and in the VM's.
            let r =
                match cirka_integration::run_watching_validation(c, &format!("-O{level}"), || {
                    cirka_mir::interp::run_linked(&out.mir, &libs, &stdin, u64::MAX)
                }) {
                    Ok(Ok(r)) => r,
                    Ok(Err(e)) => return Outcome::Fail(format!("-O{level}: {e}")),
                    Err(e) => return Outcome::Fail(e),
                };
            if let Err(e) = check_expect(&c.expect_file("stdout"), &r.stdout) {
                return Outcome::Fail(format!("-O{level}: {e}"));
            }
            if r.exit_code != want_code {
                return Outcome::Fail(format!(
                    "-O{level}: exit code {} (expected {want_code})",
                    r.exit_code
                ));
            }
            // `panic` and `exit` end the process without unwinding: objects
            // alive at that point are not leaks (05-runtime.md §6.1), unless
            // an uncaught exception unwound (FEAT-0040).
            if r.leaked != 0 && (want_code == 0 || r.orderly) {
                return Outcome::Fail(format!("-O{level}: {} objects leaked", r.leaked));
            }
            // `cirka run --interp` (FEAT-0309): the VM does the same.
            match cirka_integration::run_watching_validation(c, &format!("-O{level} VM"), || {
                cirka_integration::check_vm_agrees(&out.mir, &libs, &stdin, &r)
            }) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Outcome::Fail(format!("-O{level}: {e}")),
                Err(e) => return Outcome::Fail(e),
            }
            reference = Some((out.mir, r));
        }
        let (m, r) = reference.unwrap();
        if interp_ok && let Err(e) = cirka_integration::check_max_rc_ops(c, &r) {
            return Outcome::Fail(format!("-O2: {e}"));
        }
        // `-- same-cost-as: hand.cirka` (FEAT-0061), compared at -O2.
        let hand = |p: &std::path::Path| {
            let (core, _) = compile_cirka(p)?;
            cirka_integration::cost_at_o2(core, &c.name, &stdin)
        };
        if interp_ok
            && let Err(e) =
                cirka_integration::check_same_cost(c, cirka_integration::Cost::of(&m, &r), hand)
        {
            return Outcome::Fail(e);
        }
        cirka_integration::check_native_linked(
            &cfg,
            c,
            "cirkalang-native",
            &m,
            &stdin,
            &r,
            interp_ok,
            want_code == 0 || r.orderly,
            &link_args,
        )
    });
}

/// The interpreter and VM stages of [`cirkalang_run`] fail on the Vulkan
/// validation layer's output (BUG-0287): tests/cirkalang/harness/
/// vulkan_validation_error.cirka, a program with one deliberate error (not a
/// run test, which would fail the suite), run as the suite runs a case, makes
/// the guard report its `VUID-` line, in the interpreter and in the VM. Skipped
/// without Vulkan, as the run suite is.
#[test]
fn cirkalang_run_fails_on_vulkan_validation_errors() {
    cirka_testkit::init();
    let path = repo_root().join("tests/cirkalang/harness/vulkan_validation_error.cirka");
    let src = std::fs::read_to_string(&path).unwrap();
    let c = cirka_testkit::Case {
        path,
        name: "vulkan_validation_error".into(),
        header: cirka_testkit::Header::parse(&src),
    };
    const VUID: &str = "VUID-vkGetPhysicalDeviceImageFormatProperties-usage-requiredbitmask";
    assert!(cirka_integration::uses_vulkan(&c));
    if let Some(why) = cirka_integration::missing_requirement(&c) {
        let line = format!("[cirkalang-harness] skipped {}: {why}\n", c.name);
        eprint!("{line}");
        return;
    }
    let (core, _) = compile_case(&c, cirka_driver::pipeline::SourceTests::Strip)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name));
    let mut opts = cirka_driver::pipeline::Options::new(&c.name);
    opts.build_dir = cirka_testkit::work_dir("cirkalang-harness", &c.name);
    let out =
        cirka_driver::pipeline::compile_core(core, &c.name, &opts, false).unwrap_or_else(|ds| {
            let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
            panic!("{}: {}", c.name, msgs.join("\n"))
        });
    let libs = cirka_integration::helper_libraries(&c, "cirkalang-harness");
    // The interpreter stage: the program runs, and the guard fails the case.
    let msg = cirka_integration::run_watching_validation(&c, "-O0", || {
        cirka_mir::interp::run_linked(&out.mir, &libs, b"", u64::MAX)
    })
    .expect_err("the interpreter stage must fail on the validation error");
    assert!(msg.starts_with("-O0:") && msg.contains(VUID), "{msg}");
    // The VM stage.
    let msg = cirka_integration::run_watching_validation(&c, "-O0 VM", || {
        cirka_mir::vm::run_linked(&out.mir, &libs, b"", u64::MAX)
    })
    .expect_err("the VM stage must fail on the validation error");
    assert!(msg.starts_with("-O0 VM:") && msg.contains(VUID), "{msg}");
}

// ---- dense arrays: the scalar kernels pinned, and every element kind
// (FEAT-0328, 19-dense-simd.md §9.5) ----

/// The FMA kernels of 19-dense-simd.md §7.2 and the labels of the lines
/// that tests/cirkalang/harness/dense_kernels_bits.cirka prints for each:
/// their results are the ones that may differ between the scalar and the
/// SIMD path. Each result has a `<label>-bound` line, `ok` when it is within
/// gamma_m of its exact value (§7.3), so that two paths differ by at most
/// 2 gamma_m.
const DENSE_FMA_KERNELS: [(&str, &[&str]); 4] = [
    ("dot", &["dot", "dot-long"]),
    ("gemv", &["gemv", "gemv-t"]),
    ("gemm", &["gemm", "gemm-t"]),
    ("quantized dot", &["dotq8", "dotq4", "gemvq8", "gemvq4"]),
];

/// Runs the program at `path` on the MIR interpreter at -O0 and -O2, each
/// time also on the VM (`cirka run --interp`), as `cirkalang_run` does: exit
/// code 0, no leaked object, and the VM printing, leaking and exiting as the
/// interpreter. Returns what each stage printed and the -O2 MIR, which the
/// native runs build.
fn dense_interpreted(
    path: &std::path::Path,
    suite: &str,
    name: &str,
) -> Result<(Vec<(String, String)>, cirka_mir::Module), String> {
    let (core, warnings) = compile_cirka(path).map_err(|e| format!("{name}: {e}"))?;
    if !warnings.is_empty() {
        return Err(format!("{name}: unexpected warnings:\n{warnings}"));
    }
    let mut stages = Vec::new();
    let mut last = None;
    for level in [0u8, 2] {
        let mut opts = cirka_driver::pipeline::Options::new(name);
        opts.opt_level = level;
        opts.build_dir = cirka_testkit::work_dir(suite, &format!("{name}-o{level}"));
        let out = cirka_driver::pipeline::compile_core(core.clone(), name, &opts, false).map_err(
            |ds| {
                let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
                format!("{name} -O{level}: {}", msgs.join("\n"))
            },
        )?;
        let r = cirka_mir::interp::run_linked(&out.mir, &[], b"", u64::MAX)
            .map_err(|e| format!("{name} -O{level}: {e}"))?;
        if r.exit_code != 0 {
            return Err(format!(
                "{name} -O{level}: exit code {}\n{}",
                r.exit_code, r.stderr
            ));
        }
        if r.leaked != 0 {
            return Err(format!("{name} -O{level}: {} objects leaked", r.leaked));
        }
        cirka_integration::check_vm_agrees(&out.mir, &[], b"", &r)
            .map_err(|e| format!("{name} -O{level}: {e}"))?;
        stages.push((format!("-O{level} interpreter and VM"), r.stdout));
        last = Some(out.mir);
    }
    let mir = last.ok_or_else(|| format!("{name}: no stage ran"))?;
    Ok((stages, mir))
}

/// Builds `mir` natively with the runtime `rt` into `work` (its IR must
/// verify) and returns the executable.
fn dense_build_native(
    cfg: &cirka_driver::Config,
    mir: &cirka_mir::Module,
    work: &std::path::Path,
    rt: cirka_driver::native::RuntimeKind,
    name: &str,
) -> Result<std::path::PathBuf, String> {
    let exe = work.join(format!("prog-{name}"));
    let opts = cirka_driver::native::NativeOptions {
        runtime: rt,
        ..Default::default()
    };
    cirka_driver::native::build_mir(cfg, mir, work, &exe, &opts)?;
    cirka_driver::native::verify_ir(cfg, &work.join("out.ll"))
        .map_err(|e| format!("opt -passes=verify failed:\n{e}"))?;
    Ok(exe)
}

/// Runs a native program with the leak check on (`CIRKA_LEAK_CHECK=1`) and
/// `CIRKA_DENSE_KERNELS` set to `pin` in the child's environment only, or
/// removed from it without `pin`. Under valgrind (`CIRKA_VALGRIND=1`, the
/// memcheck CI run) the program runs under `valgrind_command`, which fails
/// the run on a valgrind error, and `memcheck_runs` counts the run. The run
/// must exit with 0 and report no leak.
fn dense_run_native(
    exe: &std::path::Path,
    pin: Option<&str>,
    memcheck_runs: &mut usize,
) -> Result<cirka_testkit::RunOutput, String> {
    let memcheck = cirka_testkit::under_valgrind();
    let mut cmd = if memcheck {
        *memcheck_runs += 1;
        cirka_testkit::valgrind_command(exe)
    } else {
        std::process::Command::new(exe)
    };
    cmd.env("CIRKA_LEAK_CHECK", "1");
    if let Some(v) = pin {
        cmd.env("CIRKA_DENSE_KERNELS", v);
    } else {
        cmd.env_remove("CIRKA_DENSE_KERNELS");
    }
    let stdin: &[u8] = b"";
    let out = cirka_testkit::run_with_stdin(cmd, Some(stdin)).map_err(|e| e.to_string())?;
    if memcheck && let Some(report) = cirka_testkit::valgrind_errors(&out) {
        return Err(format!("valgrind reported errors:\n{report}"));
    }
    if out.code != 0 {
        return Err(format!("exit code {}\n{}", out.code, out.stderr));
    }
    if out.stderr.contains("objects leaked")
        || out.stderr.contains("debug runtime")
        || out.stderr.contains("leak check skipped")
        || out.stderr.contains("caf_held mismatch")
    {
        return Err(format!("runtime report:\n{}", out.stderr));
    }
    Ok(out)
}

/// Splits the first line `kernel: <path>` (what `Std.Dense.kernelPath`
/// says) off the output of a dense program: the path, and the other lines.
fn dense_split_kernel(stdout: &str) -> Result<(&str, &str), String> {
    let (first, rest) = stdout
        .split_once('\n')
        .ok_or_else(|| format!("no line in the output: {stdout:?}"))?;
    match first.strip_prefix("kernel: ") {
        Some(path) => Ok((path, rest)),
        None => Err(format!("the first line is not `kernel: <path>`: {first:?}")),
    }
}

/// The value of the line `<label>: <value>` of a dense program's output.
fn dense_value<'a>(text: &'a str, label: &str) -> Result<&'a str, String> {
    let prefix = format!("{label}: ");
    text.lines()
        .find_map(|l| l.strip_prefix(prefix.as_str()))
        .ok_or_else(|| format!("no `{label}` line in:\n{text}"))
}

/// Every FMA result of `dense_kernels_bits` is within its bound of its exact
/// value (§7.3; its `-bound` line is `ok`).
fn dense_bounds_hold(rest: &str) -> Result<(), String> {
    for (_, labels) in DENSE_FMA_KERNELS {
        for label in labels {
            let name = format!("{label}-bound");
            let v = dense_value(rest, &name)?;
            if v != "ok" {
                return Err(format!(
                    "`{name}` is `{v}`: a result is outside the bound of §7.3"
                ));
            }
        }
    }
    Ok(())
}

/// The default path's lines (`default`) against the scalar ones (`scalar`),
/// from `dense_kernels_bits`: only the lines of the FMA kernels may differ
/// (§7.2), and each kernel must differ in at least one line, or the inputs
/// do not tell the paths apart. Returns the labels that differ.
fn dense_paths_differ_as_designed(scalar: &str, default: &str) -> Result<Vec<String>, String> {
    let fma: Vec<&str> = DENSE_FMA_KERNELS
        .iter()
        .flat_map(|(_, labels)| labels.iter().copied())
        .collect();
    let (s_lines, d_lines): (Vec<&str>, Vec<&str>) =
        (scalar.lines().collect(), default.lines().collect());
    if s_lines.len() != d_lines.len() {
        return Err(format!(
            "the default path printed {} lines, the scalar one {}",
            d_lines.len(),
            s_lines.len()
        ));
    }
    let mut differing: Vec<&str> = Vec::new();
    for (s, d) in s_lines.iter().copied().zip(d_lines.iter().copied()) {
        if s == d {
            continue;
        }
        let label = s.split(": ").next().unwrap_or(s);
        if !fma.contains(&label) {
            return Err(format!(
                "`{label}` differs between the default and the scalar path, \
                 but only the FMA kernels may (§7.2):\n- {s}\n+ {d}"
            ));
        }
        differing.push(label);
    }
    for (kernel, labels) in DENSE_FMA_KERNELS {
        if !labels.iter().any(|l| differing.contains(l)) {
            return Err(format!(
                "no line of the {kernel} ({labels:?}) differs between the default (FMA) and the \
                 scalar path: the inputs of dense_kernels_bits do not tell the paths apart"
            ));
        }
    }
    Ok(differing.into_iter().map(String::from).collect())
}

/// The scalar kernels pinned (`CIRKA_DENSE_KERNELS=scalar`, 19-dense-simd.md
/// §8.4, §9.5; FEAT-0328): native code with the pin gives the interpreter's
/// bits, which `cirkalang_run` cannot check because native code runs the
/// default path there (AVX2 with FMA on CI). The test checks:
///
/// - (a) tests/cirkalang/harness/dense_kernels_bits.cirka, whose FMA kernels
///   (`dot`, `gemv`, `gemm`, the quantized dot) run on inputs with inexact
///   sums, prints the same bits on the MIR interpreter (-O0, -O2), the VM and
///   native debug and release with the pin. Its first line, `kernel: <path>`,
///   is split off: it must be `scalar` in each run, so a pin that stopped
///   working fails the test. On the default path of a machine with AVX2,
///   the program must also print different bits in at least one line of each
///   FMA kernel (else its inputs do not tell the paths apart) and `ok` in
///   every `-bound` line (§7.3), the other lines being the same;
/// - (b) run/v010/dense_scalar_matches_interp, whose `.stdout` has the exact
///   sums, prints that `.stdout` natively with the pin. The program is run
///   with two more lines at its start, which print `kernel: <path>`, split
///   off as in (a).
///
/// Each native run has the leak check on and runs under valgrind when
/// `CIRKA_VALGRIND=1`. The environment variable is set in the children only.
#[test]
fn dense_scalar_pinned_matches_interp() {
    // The compiler and the interpreters recurse over the program's long
    // lists: run on a stack as large as the suites' threads have (the
    // test thread's own overflowed in CI run 52185065014).
    on_stack(
        cirka_testkit::COMPILER_STACK,
        dense_scalar_pinned_matches_interp_on_stack,
    );
}

fn dense_scalar_pinned_matches_interp_on_stack() {
    use cirka_driver::native::RuntimeKind;
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let suite = "cirkalang-dense-scalar";
    let runtimes = [
        (RuntimeKind::Debug, "debug"),
        (RuntimeKind::Release, "release"),
    ];
    let mut memcheck_runs = 0usize;

    // (a) the inexact inputs.
    let bits = repo_root().join("tests/cirkalang/harness/dense_kernels_bits.cirka");
    let (stages, mir) = dense_interpreted(&bits, suite, "bits").unwrap_or_else(|e| panic!("{e}"));
    let (_, reference) = dense_split_kernel(&stages[0].1).unwrap_or_else(|e| panic!("{e}"));
    for (stage, text) in &stages {
        let (path, rest) = dense_split_kernel(text).unwrap_or_else(|e| panic!("{stage}: {e}"));
        assert_eq!(path, "scalar", "{stage}: the kernel path");
        assert!(
            rest == reference,
            "{stage} differs from the -O0 interpreter:\n{}",
            cirka_testkit::line_diff(reference, rest)
        );
    }
    dense_bounds_hold(reference).unwrap_or_else(|e| panic!("interpreter: {e}"));
    eprintln!(
        "[dense-scalar] dense_kernels_bits: {} lines, equal on the interpreter at -O0 and -O2 and \
         on the VM, kernel path scalar, every FMA result within its bound of 19-dense-simd.md §7.3",
        reference.lines().count()
    );
    let work = cirka_testkit::work_dir(suite, "bits");
    for (rt, rt_name) in runtimes {
        let exe = dense_build_native(&cfg, &mir, &work, rt, rt_name)
            .unwrap_or_else(|e| panic!("[{rt_name}] {e}"));
        let pinned = dense_run_native(&exe, Some("scalar"), &mut memcheck_runs)
            .unwrap_or_else(|e| panic!("[{rt_name}, CIRKA_DENSE_KERNELS=scalar] {e}"));
        let (path, rest) = dense_split_kernel(&pinned.stdout)
            .unwrap_or_else(|e| panic!("[{rt_name}, CIRKA_DENSE_KERNELS=scalar] {e}"));
        assert_eq!(
            path, "scalar",
            "[{rt_name}] CIRKA_DENSE_KERNELS=scalar did not pin the scalar kernels"
        );
        assert!(
            rest == reference,
            "[{rt_name}, CIRKA_DENSE_KERNELS=scalar] native stdout differs from the interpreter:\n{}",
            cirka_testkit::line_diff(reference, rest)
        );
        eprintln!(
            "[dense-scalar] dense_kernels_bits native {rt_name} with CIRKA_DENSE_KERNELS=scalar: \
             kernel path scalar, {} lines equal to the interpreter's",
            rest.lines().count()
        );
        let default = dense_run_native(&exe, None, &mut memcheck_runs)
            .unwrap_or_else(|e| panic!("[{rt_name}, default path] {e}"));
        let (dpath, drest) = dense_split_kernel(&default.stdout)
            .unwrap_or_else(|e| panic!("[{rt_name}, default path] {e}"));
        dense_bounds_hold(drest)
            .unwrap_or_else(|e| panic!("[{rt_name}, default path ({dpath})] {e}"));
        if dpath == "avx2" {
            let differing = dense_paths_differ_as_designed(reference, drest)
                .unwrap_or_else(|e| panic!("[{rt_name}, default path (avx2)] {e}"));
            eprintln!(
                "[dense-scalar] dense_kernels_bits native {rt_name}, default path avx2: every FMA \
                 result within its bound; {} lines differ from the scalar path, all of FMA \
                 kernels, at least one for each of dot, gemv, gemm and the quantized dot ({})",
                differing.len(),
                differing.join(", ")
            );
        } else {
            eprintln!(
                "[dense-scalar] dense_kernels_bits native {rt_name}, default path {dpath}: \
                 the comparison with the scalar path skipped: the kernel path is not avx2 \
                 (every FMA result is within its bound)"
            );
        }
    }

    // (b) the program of the run suite, natively with the pin.
    let case = repo_root().join("tests/cirkalang/run/v010/dense_scalar_matches_interp.cirka");
    let src = std::fs::read_to_string(&case).unwrap();
    let head = "fn main() -> IO () do {\n";
    assert_eq!(
        src.matches(head).count(),
        1,
        "dense_scalar_matches_interp has no single `{head}`"
    );
    let probe_src = src.replace(
        head,
        &format!("{head}  kp <- D.kernelPath;\n  putStrLn (\"kernel: \" ++ kp);\n"),
    );
    let probe_dir = cirka_testkit::work_dir(suite, "run-case");
    let probe = probe_dir.join("dense_scalar_matches_interp.cirka");
    std::fs::write(&probe, probe_src).unwrap();
    let want = std::fs::read_to_string(case.with_extension("stdout")).unwrap();
    let (stages, mir) =
        dense_interpreted(&probe, suite, "run-case").unwrap_or_else(|e| panic!("{e}"));
    for (stage, text) in &stages {
        let (path, rest) = dense_split_kernel(text).unwrap_or_else(|e| panic!("{stage}: {e}"));
        assert_eq!(path, "scalar", "{stage}: the kernel path");
        assert!(
            rest == want,
            "{stage} differs from the .stdout:\n{}",
            cirka_testkit::line_diff(&want, rest)
        );
    }
    for (rt, rt_name) in runtimes {
        let exe = dense_build_native(&cfg, &mir, &probe_dir, rt, rt_name)
            .unwrap_or_else(|e| panic!("[{rt_name}] {e}"));
        let pinned = dense_run_native(&exe, Some("scalar"), &mut memcheck_runs)
            .unwrap_or_else(|e| panic!("[{rt_name}, CIRKA_DENSE_KERNELS=scalar] {e}"));
        let (path, rest) = dense_split_kernel(&pinned.stdout)
            .unwrap_or_else(|e| panic!("[{rt_name}, CIRKA_DENSE_KERNELS=scalar] {e}"));
        assert_eq!(
            path, "scalar",
            "[{rt_name}] CIRKA_DENSE_KERNELS=scalar did not pin the scalar kernels"
        );
        assert!(
            rest == want,
            "[{rt_name}, CIRKA_DENSE_KERNELS=scalar] native stdout differs from the .stdout:\n{}",
            cirka_testkit::line_diff(&want, rest)
        );
        eprintln!(
            "[dense-scalar] dense_scalar_matches_interp native {rt_name} with \
             CIRKA_DENSE_KERNELS=scalar: kernel path scalar, stdout equals its .stdout"
        );
    }
    eprintln!(
        "[dense-scalar] memcheck: {memcheck_runs} native runs under valgrind \
         (dense_scalar_pinned_matches_interp)"
    );
}

/// Every element kind that a program writes through `Std.Dense` (FEAT-0328,
/// 19-dense-simd.md §4.1, §6.1, §6.2): tests/cirkalang/harness/
/// dense_write_kinds.cirka makes an array of each of F16, BF16, I8 and U8,
/// writes elements with `write` and `writeI`, and prints them back (`Float`
/// for F16 and BF16, `Int` for I8 and U8) and the stored bytes of some. Run
/// on the MIR interpreter (-O0, -O2), the VM and native debug and release
/// with the leak check, all outputs equal the text below, which is derived
/// by hand from the rules of those sections (checked with Python's
/// `struct.pack('<e', x)` for f16 and by rounding the bits by hand for
/// bf16), not taken from a run. Run under valgrind when `CIRKA_VALGRIND=1`.
#[test]
fn dense_writes_every_element_kind() {
    // The compiler and the interpreters recurse over the program's long
    // lists: run on a stack as large as the suites' threads have (the
    // test thread's own overflowed in CI run 52185065014).
    on_stack(
        cirka_testkit::COMPILER_STACK,
        dense_writes_every_element_kind_on_stack,
    );
}

fn dense_writes_every_element_kind_on_stack() {
    use cirka_driver::native::RuntimeKind;
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let suite = "cirkalang-dense-write";
    let mut memcheck_runs = 0usize;
    // Each line of the output with the rule it follows (`Float` to f16 and
    // bf16: one rounding to nearest, ties to even; `Int` to I8 and U8: the
    // low 8 bits).
    let lines: [&str; 6] = [
        // f16 of 1 + 2^-11 (tie between 0x3C00 and 0x3C01: even, down) -> 1;
        // 1 + 3 * 2^-11 (tie between 0x3C01 and 0x3C02: even, up) ->
        // 1 + 2^-9; 65504 (largest finite) stays; 65520 (tie between 65504
        // and 65536) and 70000 are infinity, -70000 is -infinity (§6.1); the
        // sign of -0 stays; 2^-25 (tie between 0 and 2^-24: even) -> 0;
        // 1.5 * 2^-24 (tie between 2^-24 and 2^-23: even, up) -> 2^-23;
        // 0.5 is exact; the last element is not written.
        "[1, 1.001953125, 65504, inf, inf, -inf, -0, 0.5, 0, 0.00000011920928955078125, 0]",
        // The stored bytes (little-endian) of the f16 elements 1, 2, 3 and 6:
        // 0x3C02, 0x7BFF, 0x7C00, 0x8000.
        "[2, 60, 255, 123, 0, 124, 0, 128]",
        // bf16 (7 stored bits) of 1 + 2^-8 (tie between 0x3F80 and 0x3F81:
        // even, down) -> 1; 1 + 3 * 2^-8 (tie between 0x3F81 and 0x3F82:
        // even, up) -> 1 + 2^-6; 3.4e38 is above the largest finite value
        // (3.3895e38; the tie to infinity is 3.3961e38), so infinity, and
        // -3.4e38 is -infinity; -0 stays; 1/3 -> 0x3EAB = 0.333984375; 2.5
        // and -1 are exact; 65504 (11 significant bits) -> 65536; the last
        // element is not written.
        "[1, 1.015625, inf, -inf, -0, 0.333984375, 2.5, -1, 65536, 0]",
        // The stored bytes of the bf16 elements 1, 2 and 4: 0x3F82, 0x7F80,
        // 0x8000.
        "[130, 63, 128, 127, 0, 128]",
        // I8 keeps the low 8 bits as a signed byte: 127 stays; 128 -> -128;
        // 300 = 256 + 44 -> 44; -129 = -256 + 127 -> 127; -128 stays;
        // 255 -> -1; 256 -> 0; -1 stays; 2^40 + 1 -> 1; the last element is
        // not written.
        "[127, -128, 44, 127, -128, -1, 0, -1, 1, 0]",
        // U8 keeps them as an unsigned byte: 255 stays; 256 -> 0;
        // 263 = 256 + 7 -> 7; -1 -> 255; -256 -> 0; 511 -> 255; 0 stays;
        // 2^40 - 1 -> 255; -129 -> 127; the last element is not written.
        "[255, 0, 7, 255, 0, 255, 0, 255, 127, 0]",
    ];
    let want: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let prog = repo_root().join("tests/cirkalang/harness/dense_write_kinds.cirka");
    let (stages, mir) = dense_interpreted(&prog, suite, "write").unwrap_or_else(|e| panic!("{e}"));
    for (stage, text) in &stages {
        assert!(
            *text == want,
            "{stage} differs from the expected text:\n{}",
            cirka_testkit::line_diff(&want, text)
        );
    }
    let work = cirka_testkit::work_dir(suite, "write");
    for (rt, rt_name) in [
        (RuntimeKind::Debug, "debug"),
        (RuntimeKind::Release, "release"),
    ] {
        let exe = dense_build_native(&cfg, &mir, &work, rt, rt_name)
            .unwrap_or_else(|e| panic!("[{rt_name}] {e}"));
        let out = dense_run_native(&exe, None, &mut memcheck_runs)
            .unwrap_or_else(|e| panic!("[{rt_name}] {e}"));
        assert!(
            out.stdout == want,
            "[{rt_name}] native stdout differs from the expected text:\n{}",
            cirka_testkit::line_diff(&want, &out.stdout)
        );
    }
    eprintln!(
        "[dense-write] F16, BF16, I8 and U8 written and read back: {} lines equal the expected \
         text on the interpreter at -O0 and -O2, the VM and native debug and release",
        want.lines().count()
    );
    eprintln!(
        "[dense-scalar] memcheck: {memcheck_runs} native runs under valgrind \
         (dense_writes_every_element_kind)"
    );
}

/// The C helpers of two programs define a function and a data symbol of
/// the same names (tests/cirkalang/run/v010/c_helper_same_names_{a,b},
/// BUG-0290). Run in one process, one after the other and on two threads
/// at once, on the interpreter and the VM, each program reads the values of
/// its own helper. The helpers are built here into their own directories,
/// apart from the ones of [`cirkalang_run`].
#[test]
fn cirkalang_c_helpers_stay_with_their_programs() {
    cirka_testkit::init();
    let cfg = cirka_driver::Config::from_env();
    let suite = "cirkalang-c-symbols";
    let cases: Vec<_> = discover(&repo_root().join("tests/cirkalang/run/v010"), &["cirka"])
        .into_iter()
        .filter(|c| c.name.starts_with("c_helper_same_names_"))
        .collect();
    assert_eq!(cases.len(), 2);
    let mut programs = Vec::new();
    for c in &cases {
        cirka_integration::c_helper(&cfg, c, suite).unwrap_or_else(|e| panic!("{e}"));
        let (core, _) = compile_case(c, cirka_driver::pipeline::SourceTests::Strip)
            .unwrap_or_else(|e| panic!("{}: {e}", c.name));
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        opts.build_dir = cirka_testkit::work_dir(suite, &c.name);
        let out = cirka_driver::pipeline::compile_core(core, &c.name, &opts, false).unwrap_or_else(
            |ds| {
                let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
                panic!("{}: {}", c.name, msgs.join("\n"))
            },
        );
        let want = std::fs::read_to_string(c.sibling("stdout")).unwrap();
        let libs = cirka_integration::helper_libraries(c, suite);
        assert_eq!(libs.len(), 1);
        programs.push((c, out.mir, libs, want));
    }
    let check = |c: &cirka_testkit::Case,
                 m: &cirka_mir::Module,
                 libs: &[std::path::PathBuf],
                 want: &str| {
        for (what, r) in [
            (
                "interpreter",
                cirka_mir::interp::run_linked(m, libs, b"", u64::MAX),
            ),
            ("VM", cirka_mir::vm::run_linked(m, libs, b"", u64::MAX)),
        ] {
            let r = r.unwrap_or_else(|e| panic!("{} ({what}): {e}", c.name));
            assert_eq!(r.stdout, want, "{} ({what})", c.name);
            assert_eq!(r.exit_code, 0, "{} ({what})", c.name);
            assert_eq!(r.leaked, 0, "{} ({what})", c.name);
        }
    };
    // One after the other, in both orders.
    for (c, m, libs, want) in programs.iter().chain(programs.iter().rev()) {
        check(c, m, libs, want.as_str());
    }
    // On two threads at once.
    std::thread::scope(|s| {
        let threads: Vec<_> = programs
            .iter()
            .map(|(c, m, libs, want)| s.spawn(move || check(c, m, libs, want.as_str())))
            .collect();
        for t in threads {
            t.join().unwrap();
        }
    });
}

/// A program that does not use `Dense` links none of its code
/// (19-dense-simd.md §8.8, §9.5): a v2 program without `Dense`, built
/// natively with the release runtime (`cirka build`), has no symbol
/// containing `dense` (`cirka_dense_*`, the Rust symbols of the runtime's
/// `dense` module) or `cirka_kernels`, and no reference to `powf`, `cosf`
/// or `sinf`, which only the dense code of the runtime uses. The program
/// uses `Float` arithmetic and printing. A program that uses `Dense`
/// (run/v010/dense_basic) has `cirka_dense_new` (the test's own check).
#[test]
fn dense_not_linked_when_unused() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let work = cirka_testkit::work_dir("cirkalang-dense-link", "plain");
    let plain = work.join("plain.cirka");
    std::fs::write(
        &plain,
        "module Main;\n\nfn main() -> IO () do {\n  printFloat (toFloat 3 * 1.5);\n  \
         putStrLn \"plain\"\n}\n",
    )
    .unwrap();
    let symbols = |src: &std::path::Path, name: &str| -> Vec<String> {
        let exe = work.join(name);
        let bd = format!(
            "--build-dir={}",
            work.join(format!("_build_{name}")).display()
        );
        let args = [
            "build",
            "-O2",
            "--syntax=v2",
            &bd,
            "-o",
            exe.to_str().unwrap(),
            src.to_str().unwrap(),
        ];
        let r = run_cirka(&work, &args, b"");
        assert_eq!(r.code, 0, "{}{}", r.stdout, r.stderr);
        let out = std::process::Command::new("nm").arg(&exe).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| l.split_whitespace().last())
            .map(|n| n.split('@').next().unwrap_or(n).to_string())
            .collect()
    };
    let syms = symbols(&plain, "plain");
    let linked: Vec<&String> = syms
        .iter()
        .filter(|n| {
            let l = n.to_ascii_lowercase();
            l.contains("dense")
                || l.contains("cirka_kernels")
                || ["powf", "cosf", "sinf"].contains(&n.as_str())
        })
        .collect();
    assert!(linked.is_empty(), "linked without `Dense`: {linked:?}");
    let dense = repo_root().join("tests/cirkalang/run/v010/dense_basic.cirka");
    let syms = symbols(&dense, "dense_basic");
    assert!(syms.iter().any(|n| n == "cirka_dense_new"), "{syms:?}");
}

/// A raw write out of range through `thaw` of a shared dense array stops
/// with the runtime's message (FEAT-0328, 19-dense-simd.md §4.5, §8.3).
/// `cirkalang_run` checks the output, the exit code and the leaks of
/// run/v010/dense_thaw_out_of_range; this checks the text of the error,
/// with the interpreter at -O0 and -O2 and natively (`cirka run`).
/// CirkaLang has no `catch` until FEAT-0302: tests/core/run/dense_unwind_*
/// catch the same errors in Core.
#[test]
fn dense_raw_write_reports_out_of_bounds() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let path = repo_root().join("tests/cirkalang/run/v010/dense_thaw_out_of_range.cirka");
    let (core, _) = compile_cirka(&path).unwrap_or_else(|e| panic!("{e}"));
    for level in [0u8, 2] {
        let mut opts = cirka_driver::pipeline::Options::new("raw");
        opts.opt_level = level;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-dense-raw", &format!("o{level}"));
        let mir = cirka_driver::pipeline::compile_core(core.clone(), "raw", &opts, false)
            .unwrap_or_else(|_| panic!("-O{level}: does not compile"))
            .mir;
        let r = cirka_mir::interp::run(&mir, b"", u64::MAX).unwrap();
        assert_eq!(
            (r.exit_code, r.stdout.as_str()),
            (1, "[1, 2]\n"),
            "-O{level}: {}",
            r.stderr
        );
        assert!(
            r.stderr.contains("dense: out of bounds"),
            "-O{level}: {}",
            r.stderr
        );
    }
    let dir = cirka_testkit::work_dir("cirkalang-dense-raw", "native");
    std::fs::copy(&path, dir.join("Main.cirka")).unwrap();
    let r = run_cirka(&dir, &["run", "--syntax=v2", "Main.cirka"], b"");
    assert_eq!((r.code, r.stdout.as_str()), (1, "[1, 2]\n"), "{}", r.stderr);
    assert!(r.stderr.contains("dense: out of bounds"), "{}", r.stderr);
}

/// The directories of tests/cirkalang/fail whose programs are compiled
/// and fail ([`cirkalang_type_errors`]).
const COMPILED_FAIL_DIRS: [&str; 17] = [
    "type",
    "own",
    "test",
    "total",
    "proof",
    "refine",
    "thread",
    "net",
    "vulkan",
    "linalg",
    "cap",
    "effect",
    "session",
    "resolve-v2",
    "syntax-mode",
    "fixable",
    "dense",
];

/// Ill-typed programs under the [`COMPILED_FAIL_DIRS`] of tests/cirkalang/fail
/// report the diagnostics in `.stderr` (`test/` is checked with its tests
/// kept, as by `cirka check`). The header `-- syntax: legacy|v2` chooses
/// the syntax of a program, else it is read in the default syntax
/// ([`compile_cirka_with`]); only `syntax-mode/` may be read in the other
/// syntax ([`read_in_its_syntax`]). `resolve-v2/` has the name errors of
/// the v2 syntax (FEAT-0305), `fixable/` the errors whose edits fix them
/// (FEAT-0306).
#[test]
fn cirkalang_type_errors() {
    let mut cases = Vec::new();
    for d in COMPILED_FAIL_DIRS {
        cases.extend(discover(
            &repo_root().join("tests/cirkalang/fail").join(d),
            &["cirka"],
        ));
    }
    assert!(!cases.is_empty());
    run_suite("cirkalang-type-fail", &cases, |c| {
        let tests = if c.path.parent().is_some_and(|d| d.ends_with("test")) {
            cirka_driver::pipeline::SourceTests::Check
        } else {
            cirka_driver::pipeline::SourceTests::Strip
        };
        rejected_as_expected(c, tests)
    });
}

/// Proofs cost nothing (FEAT-0231): a program with proofs (an erased
/// `So` argument, a `rewrite`) compiles to the same MIR at -O2 as the same
/// program without them.
#[test]
fn cirkalang_proofs_are_erased() {
    let root = repo_root().join("tests/cirkalang/run/v004");
    let mir = |name: &str| {
        let (core, _) = compile_cirka(&root.join(format!("{name}.cirka"))).unwrap();
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-erased", name);
        let out = cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"));
        cirka_mir::print::print_module(&out.mir)
    };
    let with = mir("proof_erased");
    let without = mir("proof_none");
    assert!(
        with == without,
        "the proofs left code behind:\n{with}\n----\n{without}"
    );
}

/// A match on a tuple of variables is matched like clauses (FEAT-0305,
/// 12-cirkalang.md §9.1), so no pair is built, even at -O0 where the
/// optimizer would not remove it: run/v010/match_tuple.cirka (v2,
/// `match (xs, ys)`) compiles to the same MIR and LLVM IR as
/// match_tuple_clauses.cirka (the same functions with clauses) at -O0 and
/// -O2.
#[test]
fn cirkalang_tuple_matches_are_clauses() {
    let root = repo_root().join("tests/cirkalang/run/v010");
    let compile = |name: &str, flags: &[&str], level: u8| {
        let (core, _) = compile_cirka_with(
            &root.join(format!("{name}.cirka")),
            cirka_driver::pipeline::SourceTests::Strip,
            flags,
        )
        .unwrap_or_else(|e| panic!("{name}:\n{e}"));
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = level;
        opts.build_dir =
            cirka_testkit::work_dir("cirkalang-tuple-match", &format!("{name}-O{level}"));
        let out = cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile at -O{level}"));
        (cirka_mir::print::print_module(&out.mir), out.llvm)
    };
    for level in [0, 2] {
        let (mir, llvm) = compile("match_tuple", &["--syntax=v2"], level);
        let (clauses_mir, clauses_llvm) = compile("match_tuple_clauses", &[], level);
        assert!(
            mir == clauses_mir,
            "-O{level}: the match on a tuple left code behind:\n{mir}\n----\n{clauses_mir}"
        );
        assert!(
            llvm == clauses_llvm,
            "-O{level}: the LLVM IR differs from that of the clauses"
        );
    }
}

/// The mutual tail calls of `tick7` and `tock7` in
/// run/v010/wide_results_tail.cirka (seven results, more than the return
/// registers hold) stay calls between two functions at -O2 (BUG-0213): the
/// optimizer inlines neither into the other, and each calls the other with
/// `musttail`, passing its own `sret` pointer on.
#[test]
fn cirkalang_wide_result_cycles_forward_sret() {
    let path = repo_root().join("tests/cirkalang/run/v010/wide_results_tail.cirka");
    let (core, _) = compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &[])
        .unwrap_or_else(|e| panic!("wide_results_tail:\n{e}"));
    let mut opts = cirka_driver::pipeline::Options::new("wide");
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("cirkalang-wide-results", "wide_results_tail");
    let out = cirka_driver::pipeline::compile_core(core, "wide", &opts, false)
        .unwrap_or_else(|_| panic!("wide_results_tail does not compile at -O2"));
    // (the definition line of the caller, the call line)
    let mut current = "";
    let mut forwards: Vec<(&str, &str)> = Vec::new();
    for l in out.llvm.lines() {
        if let Some(rest) = l.strip_prefix("define internal tailcc ") {
            current = rest;
        } else if l.contains("musttail call tailcc void ")
            && l.contains("(ptr sret(")
            && (l.contains(") %sret, ") || l.contains(") %sret)"))
        {
            forwards.push((current, l.trim()));
        }
    }
    let calls = |caller: &str, callee: &str| {
        forwards.iter().any(|(def, call)| {
            def.starts_with("void ")
                && def.contains(caller)
                && call.contains(callee)
                && !call.contains(caller)
        })
    };
    assert!(
        calls("tick7", "tock7") && calls("tock7", "tick7"),
        "no musttail call between tick7 and tock7 that passes the sret pointer on:\n{}",
        forwards
            .iter()
            .map(|(def, call)| format!("{def}\n    {call}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// Capabilities cost nothing (FEAT-0260, spec-v0.0.7.md §1.6): a program
/// that passes an erased capability compiles to the same MIR at -O2 as the
/// same program without it.
#[test]
fn cirkalang_capabilities_are_erased() {
    let root = repo_root().join("tests/cirkalang/run/v007");
    let mir = |name: &str| {
        let (core, _) = compile_cirka(&root.join(format!("{name}.cirka"))).unwrap();
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-caps-erased", name);
        let out = cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"));
        cirka_mir::print::print_module(&out.mir)
    };
    let with = mir("cap_erased");
    let without = mir("cap_none");
    assert!(
        with == without,
        "the capabilities left code behind:\n{with}\n----\n{without}"
    );
}

/// The items of extern blocks that a program does not use are neither
/// elaborated (struct and union code) nor lowered (FEAT-0255,
/// spec-v0.0.6.md §1.10); `--extern-items=all` keeps all of them.
#[test]
fn cirkalang_extern_items_on_demand() {
    let path = repo_root().join("tests/cirkalang/extern/OnDemand.cirka");
    let names = |flags: &[&str]| {
        let (core, warnings) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, flags)
                .unwrap_or_else(|e| panic!("OnDemand.cirka does not compile:\n{e}"));
        assert_eq!(warnings, "");
        core.binds
            .iter()
            .map(|b| b.name.clone())
            .collect::<std::collections::HashSet<_>>()
    };
    let used = names(&[]);
    let all = names(&["--extern-items=all"]);
    // `Storable P` (with `P.$peek`) is used with `P`.
    for n in ["Main.P.x", "Main.P.$peek", "Main.main"] {
        assert!(used.contains(n), "`{n}` is used but missing");
    }
    for n in [
        "Main.P.y",
        "Main.P.set_x",
        "Main.Q.a",
        "Main.Q.$poke",
        "Main.K",
        "Main.A",
    ] {
        assert!(!used.contains(n), "`{n}` is not used but lowered");
        assert!(all.contains(n), "`{n}` is missing with --extern-items=all");
    }
}

/// `--contracts` (FEAT-0233): `off` generates the same code as the
/// program without contracts; `check` turns what is not proved into run
/// time checks that panic with the contract (without Z3, all of them).
/// BUG-0017: a run-time checked invariant that compares with a trait
/// method and `&&` compiles (no ICE) and has no coverage warning.
#[test]
fn cirkalang_invariant_with_trait_methods() {
    let path = repo_root().join("tests/cirkalang/contracts/invariant_ord.cirka");
    for mode in ["--contracts=off", "--contracts=check"] {
        let (core, warnings) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &[mode])
                .unwrap_or_else(|e| panic!("{mode}: {e}"));
        assert!(!warnings.contains("W1231"), "{mode}: {warnings}");
        let mut opts = cirka_driver::pipeline::Options::new("inv");
        opts.build_dir = cirka_testkit::work_dir("cirkalang-invariant", mode);
        let mir = cirka_driver::pipeline::compile_core(core, "inv", &opts, false)
            .unwrap_or_else(|_| panic!("{mode}: does not compile"))
            .mir;
        let ok = cirka_mir::interp::run(&mir, b"2\n", u64::MAX).unwrap();
        assert_eq!(ok.stdout, "6\n", "{mode}");
        if mode == "--contracts=check" {
            let bad = cirka_mir::interp::run(&mir, b"5\n", u64::MAX).unwrap();
            assert_ne!(bad.exit_code, 0, "{}", bad.stdout);
            assert!(bad.stderr.contains("contract violated"), "{}", bad.stderr);
        }
    }
}

#[test]
fn cirkalang_contracts_modes() {
    let root = repo_root().join("tests/cirkalang/contracts");
    let mir = |name: &str, flags: &[&str]| {
        let (core, _) = compile_cirka_with(
            &root.join(format!("{name}.cirka")),
            cirka_driver::pipeline::SourceTests::Strip,
            flags,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-contracts", name);
        cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
            .mir
    };
    let print = cirka_mir::print::print_module;
    let off = print(&mir("modes", &["--contracts=off"]));
    let none = print(&mir("modes_none", &[]));
    assert!(
        off == none,
        "--contracts=off left code behind:\n{off}\n----\n{none}"
    );
    let checked = mir("modes", &["--contracts=check"]);
    let ok = cirka_mir::interp::run(&checked, b"30\n", u64::MAX).unwrap();
    assert_eq!(ok.stdout, "10\n20\n");
    let bad = cirka_mir::interp::run(&checked, b"3\n", u64::MAX).unwrap();
    assert_ne!(bad.exit_code, 0);
    assert!(
        bad.stderr
            .contains("contract violated in `Main.main`: 10 <= n"),
        "{}",
        bad.stderr
    );
    let err = compile_cirka_with(
        &root.join("modes.cirka"),
        cirka_driver::pipeline::SourceTests::Strip,
        &["--contracts=maybe"],
    )
    .unwrap_err();
    assert!(err.contains("unknown contracts mode"), "{err}");
}

/// The flag `--syntax=` for the header `-- syntax:` of the test source at
/// `path`, as [`compile_case`] passes it (none without the header: the
/// default syntax).
fn syntax_flag(path: &std::path::Path) -> Option<String> {
    let src = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    cirka_testkit::Header::parse(&src)
        .get("syntax")
        .map(|s| format!("--syntax={s}"))
}

/// The diagnostics of the program `tests/cirkalang/fail/refine/<name>.cirka`
/// compiled with `flags` (and the syntax of its header): `Err` when it is
/// rejected.
fn refine_fail_with(name: &str, flags: &[&str]) -> Result<String, String> {
    let path = repo_root()
        .join("tests/cirkalang/fail/refine")
        .join(format!("{name}.cirka"));
    let syntax = syntax_flag(&path);
    let mut flags = flags.to_vec();
    flags.extend(syntax.as_deref());
    compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &flags).map(|(_, w)| w)
}

/// The fail test `name` of `tests/cirkalang/fail/refine` reports its
/// `.stderr` with each of `modes`, as with the default `verify`.
fn refine_fails_alike(name: &str, modes: &[&str]) {
    let expected = repo_root()
        .join("tests/cirkalang/fail/refine")
        .join(format!("{name}.stderr"));
    for mode in modes {
        let out = refine_fail_with(name, &[mode])
            .err()
            .unwrap_or_else(|| panic!("{name} is accepted with {mode}"));
        cirka_testkit::check_expect_with(&expected, &out, false)
            .unwrap_or_else(|e| panic!("{name} with {mode}: {e}"));
    }
}

/// Refinements written through type aliases in every contract mode
/// (BUG-0082): with `--contracts=check`, the values refuted by evaluation
/// are the same errors as with `verify`, and a function type whose
/// refinement differs from the alias's is E1200 with `off` too. With `off`,
/// refinements are not checked (spec-v0.0.4.md §4.3).
#[test]
fn cirkalang_refinement_aliases_in_every_mode() {
    for name in ["refinement_aliases", "refinement_aliases_v2"] {
        refine_fails_alike(name, &["--contracts=check"]);
        if let Err(e) = refine_fail_with(name, &["--contracts=off"]) {
            panic!("{name} with --contracts=off: {e}");
        }
    }
    for name in ["refined_function_alias", "refined_function_alias_v2"] {
        refine_fails_alike(name, &["--contracts=check", "--contracts=off"]);
    }
}

/// Refinements never choose instances (BUG-0114): a refinement in the
/// head or a constraint of an `impl`, in a constraint written in a type
/// (also of `Has`), in a supertrait, or in a constraint that a refined type
/// reaches after an explicit argument is E1263 in every contract mode, as
/// the error that elaboration finds. Before, the instances for the base
/// type were chosen, and the reproductions of the ticket divided by zero
/// with `verify` and `check`. So are a refinement in the body of a function
/// on types given as an argument (`Wrap nzOf`, review of BUG-0114: before,
/// a division by zero) and in the type of a literal, and the type that a
/// trait constraint is about inside an invariant type (BUG-0081; E1200). So
/// is a refinement in the type of a variable of an `impl`, whose value is
/// matched from the type that the instance is chosen for (BUG-0121: before,
/// the reproductions of the ticket divided by zero with `verify` and
/// `check`).
#[test]
fn cirkalang_refined_instances_in_every_mode() {
    for name in [
        "refined_impl_vars",
        "refined_impl_vars_v2",
        "refined_implicit_types",
        "refined_implicit_types_v2",
        "refined_instances",
        "refined_instances_v2",
        "refined_type_functions",
        "refined_type_functions_v2",
        "refined_literal_types",
        "refined_literal_types_v2",
        "base_only_invariant",
        "base_only_invariant_v2",
    ] {
        refine_fails_alike(name, &["--contracts=check", "--contracts=off"]);
    }
}

/// A type alias of another module in the type of a variable of an `impl`
/// is E1121 too, not E1263 (BUG-0121, review of Unit S3): the phases of
/// elaboration are those of the whole program, so the types of functions,
/// also of imported modules, are not known when the heads of
/// implementations are checked. So `Ev::refined_anywhere` never unfolds an
/// alias there (the review guessed that an imported one would reach it); a
/// refinement written directly is E1263 (`refined_impl_vars`). In every
/// contract mode and both syntaxes.
#[test]
fn cirkalang_impl_variable_kinds_cannot_use_imported_aliases() {
    let legacy = [
        (
            "RefinedAlias.cirka",
            "-- syntax: legacy\nmodule RefinedAlias\n\n\
             pos : Type\npos = {x : Int | x > 0}\n",
        ),
        (
            "Main.cirka",
            "-- syntax: legacy\nmodule Main\n\nimport RefinedAlias\n\n\
             data Sized (n : Int) = MkSized\n\n\
             trait Width a where\n  width : a -> Int\n\n\
             impl {n : pos} -> Width (Sized n) where\n  width _ = 1\n\n\
             main : IO ()\nmain = printInt 1\n",
        ),
    ];
    let v2 = [
        (
            "RefinedAlias.cirka",
            "-- syntax: v2\nmodule RefinedAlias;\n\n\
             fn pos() -> Type { refined(x : Int | x > 0) }\n",
        ),
        (
            "Main.cirka",
            "-- syntax: v2\nmodule Main;\n\nimport RefinedAlias;\n\n\
             data Sized(n : Int) { MkSized; }\n\n\
             trait Width(a : Type) { fn width(a) -> Int; }\n\n\
             impl[many n : pos] Width (Sized n) {\n  fn width(_) { 1 }\n}\n\n\
             fn main() -> IO () { printInt 1 }\n",
        ),
    ];
    for (syntax, files) in [("--syntax=legacy", legacy), ("--syntax=v2", v2)] {
        let dir = cirka_testkit::work_dir("cirkalang-refined-impl-alias", &syntax[9..]);
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        for mode in ["", "--contracts=check", "--contracts=off"] {
            let flags: Vec<&str> = [syntax, mode]
                .into_iter()
                .filter(|f| !f.is_empty())
                .collect();
            let err = compile_cirka_with(
                &dir.join("Main.cirka"),
                cirka_driver::pipeline::SourceTests::Strip,
                &flags,
            )
            .err()
            .unwrap_or_else(|| panic!("{syntax} {mode}: an imported alias is accepted"));
            assert!(
                err.contains("error[E1121]: `pos` cannot be used in this type")
                    && err.contains("the type of `pos` is not known here"),
                "{syntax} {mode}: {err}"
            );
            assert!(!err.contains("E1263"), "{syntax} {mode}: {err}");
        }
    }
}

/// Refinements inside the arguments of data types and `IO` in every
/// contract mode (BUG-0080): one added where the variance does not allow
/// it is E1200 with `check` and `off` too, and the values checked one by
/// one that evaluation refutes are the same errors with `check` as with
/// `verify`. With `off`, refinements are not checked. The value given to
/// `pure` in `readPos x = pure x` (verify/fail/data_argument_results),
/// which Z3 refutes, is checked at run time with `check`: the program
/// stops there instead of dividing by zero.
#[test]
fn cirkalang_data_argument_refinements_in_every_mode() {
    for name in ["data_argument_refinements", "data_argument_refinements_v2"] {
        refine_fails_alike(name, &["--contracts=check", "--contracts=off"]);
    }
    for name in ["data_argument_marks", "data_argument_marks_v2"] {
        refine_fails_alike(name, &["--contracts=check"]);
        if let Err(e) = refine_fail_with(name, &["--contracts=off"]) {
            panic!("{name} with --contracts=off: {e}");
        }
    }
    for name in ["data_argument_results", "data_argument_results_v2"] {
        let path = repo_root()
            .join("tests/cirkalang/verify/fail")
            .join(format!("{name}.cirka"));
        let syntax = syntax_flag(&path);
        let mut flags = vec!["--contracts=check"];
        flags.extend(syntax.as_deref());
        let (core, warnings) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &flags)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            warnings.contains("warning[W0507]: checked at run time") && warnings.contains("x > 0"),
            "{name}: {warnings}"
        );
        let mut opts = cirka_driver::pipeline::Options::new(name);
        opts.build_dir = cirka_testkit::work_dir("cirkalang-data-arguments", name);
        let mir = cirka_driver::pipeline::compile_core(core, name, &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
            .mir;
        let r = cirka_mir::interp::run(&mir, b"", u64::MAX).unwrap();
        assert_ne!(r.exit_code, 0, "{name}: {}", r.stdout);
        assert!(
            r.stderr.contains("contract violated in `Main.readPos`"),
            "{name}: {}",
            r.stderr
        );
    }
}

/// Preconditions cost nothing (FEAT-0305, 12-cirkalang.md §9.1): a v2
/// program with `requires` compiles to the MIR and the LLVM IR (at -O0
/// and -O2) of the same program without them, with `--contracts=off`
/// and, once Z3 proves them, with `verify`: the proof is an erased
/// argument, which leaves nothing behind.
#[test]
fn cirkalang_preconditions_cost_nothing() {
    let root = repo_root().join("tests/cirkalang/contracts");
    let out = |name: &str, mode: &str, level: u8| {
        let mut flags = vec!["--syntax=v2"];
        if !mode.is_empty() {
            flags.push(mode);
        }
        let (core, _) = compile_cirka_with(
            &root.join(format!("{name}.cirka")),
            cirka_driver::pipeline::SourceTests::Strip,
            &flags,
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = level;
        opts.build_dir =
            cirka_testkit::work_dir("cirkalang-preconditions", &format!("{name}{mode}{level}"));
        cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
    };
    let mut modes = vec!["--contracts=off"];
    if cirka_smt::Solver::from_env().is_some() {
        modes.push("");
    } else {
        eprintln!("z3 not found (CIRKA_Z3): `verify` skipped");
    }
    let print = cirka_mir::print::print_module;
    for mode in modes {
        for level in [0, 2] {
            let (with, without) = (
                out("requires_v2", mode, level),
                out("requires_v2_none", mode, level),
            );
            let (a, b) = (print(&with.mir), print(&without.mir));
            assert!(
                a == b,
                "{mode} -O{level}: the preconditions left code behind {}",
                first_difference(&b, &a)
            );
            assert!(
                with.llvm == without.llvm,
                "{mode} -O{level}: the LLVM IR differs {}",
                first_difference(&without.llvm, &with.llvm)
            );
            if level == 2 {
                let r = cirka_mir::interp::run(&with.mir, b"30\n", u64::MAX).unwrap();
                assert_eq!(r.stdout, "10\n20\n96\n3\nkept\n2\n4\n10\n3\n4\n");
            }
        }
    }
}

/// Refinements cost nothing (FEAT-0306): a program with refined
/// parameters and results, and function values used at types with other
/// refinements, compiles to the MIR and the LLVM IR (at -O0 and -O2) of
/// the same program without them, with `--contracts=off` and, once Z3
/// proves them, with `verify` and `check`: no call to the identity of the
/// marks is left, even unoptimized, and no wrapper or check of a
/// coercion. So does the result of a function with a trait constraint on
/// refined values, which a condition shows to have the refinement
/// (BUG-0081), and so do the refinements of erased arguments (BUG-0075)
/// and of implicit arguments (BUG-0117): proved, nothing is checked before
/// the application.
#[test]
fn cirkalang_refined_values_cost_nothing() {
    let root = repo_root().join("tests/cirkalang/contracts");
    let out = |name: &str, mode: &str, level: u8| {
        let path = root.join(format!("{name}.cirka"));
        let syntax = syntax_flag(&path);
        let flags: Vec<&str> = [mode]
            .into_iter()
            .filter(|m| !m.is_empty())
            .chain(syntax.as_deref())
            .collect();
        let (core, _) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &flags)
                .unwrap_or_else(|e| panic!("{name} {mode}: {e}"));
        let mut opts = cirka_driver::pipeline::Options::new("same");
        opts.opt_level = level;
        opts.build_dir =
            cirka_testkit::work_dir("cirkalang-refined-values", &format!("{name}{mode}{level}"));
        cirka_driver::pipeline::compile_core(core, "same", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
    };
    let mut modes = vec!["--contracts=off"];
    if cirka_smt::Solver::from_env().is_some() {
        modes.extend(["", "--contracts=check"]);
    } else {
        eprintln!("z3 not found (CIRKA_Z3): `verify` and `check` skipped");
    }
    let print = cirka_mir::print::print_module;
    for (name, want) in [
        ("refined_values", "15\n15\n5\n10\n5\n5\n1\n15\n"),
        ("erased_args", "6\n10\n8\n10\n"),
        ("erased_args_v2", "6\n10\n8\n10\n"),
        ("refined_implicits", "10\n3\n"),
        ("refined_implicits_v2", "10\n3\n"),
    ] {
        for &mode in &modes {
            for level in [0, 2] {
                let (with, without) = (
                    out(name, mode, level),
                    out(&format!("{name}_none"), mode, level),
                );
                let (a, b) = (print(&with.mir), print(&without.mir));
                assert!(
                    a == b,
                    "{name} {mode} -O{level}: the refinements left code behind {}",
                    first_difference(&b, &a)
                );
                assert!(
                    with.llvm == without.llvm,
                    "{name} {mode} -O{level}: the LLVM IR differs {}",
                    first_difference(&without.llvm, &with.llvm)
                );
                if level == 2 {
                    let r = cirka_mir::interp::run(&with.mir, b"5\n", u64::MAX).unwrap();
                    assert_eq!(r.stdout, want, "{name} {mode}");
                }
            }
        }
    }
}

/// With `--contracts=check`, a refinement of an erased argument of an
/// application that is not proved is checked before the application, in
/// both syntaxes (BUG-0075): lowering drops the argument, so the check
/// cannot be in place. Before, W0507 said that it was checked at run time,
/// but the check was dropped with the argument, and the program ran on. A
/// refinement through an alias of two layers is two checks. So when the
/// function applied is a coerced value (`erased_args_coerced`), and for
/// the refinement of an implicit argument found by unification, which was
/// not checked at all before (BUG-0117, `refined_implicits_check`). A
/// failed check stops the program with exit code 1, in the interpreter and
/// in native code.
#[test]
fn cirkalang_erased_arguments_checked_at_run_time() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let root = repo_root().join("tests/cirkalang/contracts");
    // The program, its W0507 warnings, an input that meets every check with
    // its output, and inputs that each break one refinement.
    type Breaks = &'static [(&'static str, &'static str)];
    let all: Breaks = &[
        ("1\n", "(n - 1) > 0"),
        ("25\n", "(20 - n) > 0"),
        ("3\n", "(n - 5) >= 0"),
        ("17\n", "(n - 5) < 10"),
    ];
    let coerced: Breaks = &[("11\n", "(12 - n) > 1")];
    let implicits: Breaks = &[("0\n", "n > 0"), ("-7\n", "(n + 5) > 0")];
    for (name, warned, ok, breaks) in [
        ("erased_args_check", 4, "1\n2\n3\n", all),
        ("erased_args_check_v2", 4, "1\n2\n3\n", all),
        ("erased_args_coerced", 1, "4\n", coerced),
        ("erased_args_coerced_v2", 1, "4\n", coerced),
        ("refined_implicits_check", 2, "8\n14\n", implicits),
        ("refined_implicits_check_v2", 2, "8\n14\n", implicits),
    ] {
        let path = root.join(format!("{name}.cirka"));
        let syntax = syntax_flag(&path).unwrap();
        let (core, warnings) = compile_cirka_with(
            &path,
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax.as_str(), "--contracts=check"],
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            warnings
                .matches("warning[W0507]: checked at run time")
                .count(),
            warned,
            "{name}: {warnings}"
        );
        let mut opts = cirka_driver::pipeline::Options::new("checked");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-erased-args", name);
        let mir = cirka_driver::pipeline::compile_core(core, "checked", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
            .mir;
        let run = |input: &str| cirka_mir::interp::run(&mir, input.as_bytes(), u64::MAX).unwrap();
        // Native code behaves as the interpreter (output and exit code; a
        // program stopped by a failed check does not free what it holds).
        let native = |input: &str, r: &cirka_mir::interp::RunResult| {
            let case = cirka_testkit::Case {
                path: path.clone(),
                name: format!("{name}-{}", input.trim()),
                header: Default::default(),
            };
            let leak_check = r.exit_code == 0;
            match cirka_integration::check_native_with(
                &cfg,
                &case,
                "cirkalang-erased-args",
                &mir,
                input.as_bytes(),
                r,
                true,
                leak_check,
            ) {
                Outcome::Fail(e) => panic!("{name} {input}: {e}"),
                Outcome::Pass | Outcome::Skip(_) => {}
            }
        };
        let r = run("7\n");
        assert_eq!(
            (r.exit_code, r.stdout.as_str()),
            (0, ok),
            "{name}: {}",
            r.stderr
        );
        native("7\n", &r);
        // Each input breaks one refinement.
        for (input, broken) in breaks {
            let r = run(input);
            assert_eq!(r.exit_code, 1, "{name} {input}: {}", r.stderr);
            assert!(
                r.stderr
                    .contains(&format!("contract violated in `Main.main`: {broken}")),
                "{name} {input}: {}",
                r.stderr
            );
            native(input, &r);
        }
    }
}

/// With `--contracts=check`, a function given where a function with a
/// refined result is expected is checked where it is given (ADR-157), and
/// that check is all that stands between `divNZ 100 (g x)` and a division
/// by zero, since the result of the call of `g` is assumed (open item 29,
/// `function_results_check`). What is not proved of the refinements of a
/// method of a trait that use only primitives is checked at run time
/// (BUG-0073 (c), `trait_method_contracts_check`): the arguments at the
/// calls and the result in the implementation. A failed check stops the
/// program with exit code 1, in the interpreter and in native code, in
/// both syntaxes.
#[test]
fn cirkalang_function_results_and_method_contracts_checked_at_run_time() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let root = repo_root().join("tests/cirkalang/contracts");
    // The program, what its warnings name, an input that meets every check
    // with its output, and inputs that each break one (with what the
    // message of the failed check names).
    type Breaks = &'static [(&'static str, &'static str)];
    let function_results: Breaks = &[
        ("12\n", "result of `Main.neg`: (neg x) > 0"),
        ("1\n", "(x - 1) > 0"),
    ];
    let function_warned: &[&str] = &[
        "the refinement of the result of `Main.neg`: `(neg x) > 0`",
        "the refinement `(x - 1) > 0`",
    ];
    let method_contracts: Breaks = &[("0\n", ""), ("5\n", ""), ("10\n", "")];
    for (name, warned, (input_ok, ok), breaks) in [
        (
            "function_results_check",
            function_warned,
            ("7\n", "33\n16\n"),
            function_results,
        ),
        (
            "function_results_check_v2",
            function_warned,
            ("7\n", "33\n16\n"),
            function_results,
        ),
        (
            "trait_method_contracts_check",
            &[][..],
            ("20\n", "20\n12\n10\n"),
            method_contracts,
        ),
        (
            "trait_method_contracts_check_v2",
            &[][..],
            ("20\n", "20\n12\n10\n"),
            method_contracts,
        ),
    ] {
        let path = root.join(format!("{name}.cirka"));
        let syntax = syntax_flag(&path).unwrap();
        let (core, warnings) = compile_cirka_with(
            &path,
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax.as_str(), "--contracts=check"],
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(
            warnings.contains("warning[W0507]: checked at run time"),
            "{name}: {warnings}"
        );
        for w in warned {
            assert!(warnings.contains(w), "{name}: {warnings}");
        }
        let mut opts = cirka_driver::pipeline::Options::new("checked");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-function-results", name);
        let mir = cirka_driver::pipeline::compile_core(core, "checked", &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
            .mir;
        let run = |input: &str| cirka_mir::interp::run(&mir, input.as_bytes(), u64::MAX).unwrap();
        // Native code behaves as the interpreter (output and exit code; a
        // program stopped by a failed check does not free what it holds).
        let native = |input: &str, r: &cirka_mir::interp::RunResult| {
            let case = cirka_testkit::Case {
                path: path.clone(),
                name: format!("{name}-{}", input.trim()),
                header: Default::default(),
            };
            let leak_check = r.exit_code == 0;
            match cirka_integration::check_native_with(
                &cfg,
                &case,
                "cirkalang-function-results",
                &mir,
                input.as_bytes(),
                r,
                true,
                leak_check,
            ) {
                Outcome::Fail(e) => panic!("{name} {input}: {e}"),
                Outcome::Pass | Outcome::Skip(_) => {}
            }
        };
        let r = run(input_ok);
        assert_eq!(
            (r.exit_code, r.stdout.as_str()),
            (0, ok),
            "{name}: {}",
            r.stderr
        );
        native(input_ok, &r);
        // Each input breaks one refinement.
        for (input, broken) in breaks {
            let r = run(input);
            assert_eq!(r.exit_code, 1, "{name} {input}: {}", r.stderr);
            assert!(
                r.stderr.contains("contract violated in `") && r.stderr.contains(broken),
                "{name} {input}: {}",
                r.stderr
            );
            native(input, &r);
        }
    }
}

/// The refinements of the parameters are assumed where a measure is
/// checked (open item 25) only when every recursive call meets them too:
/// with `--contracts=check`, a recursive call whose argument is checked
/// only at run time (W0507) does not make the function total, since a
/// proof is never run (as with `verify`, where the call is E0501,
/// verify/fail/measure_recursive_calls).
#[test]
fn cirkalang_measures_need_recursive_calls_to_meet_refinements() {
    let root = repo_root().join("tests/cirkalang/verify/fail");
    for name in ["measure_recursive_calls", "measure_recursive_calls_v2"] {
        let path = root.join(format!("{name}.cirka"));
        let syntax = syntax_flag(&path).unwrap();
        let err = compile_cirka_with(
            &path,
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax.as_str(), "--contracts=check"],
        )
        .err()
        .unwrap_or_else(|| panic!("{name} is accepted with --contracts=check"));
        for want in [
            "error[E0502]: cannot show that `fall` terminates",
            "error[E0506]: the proof `boom` is not total",
            "error[E0506]: the proof `spin` is not total",
        ] {
            assert!(err.contains(want), "{name}: no `{want}` in {err}");
        }
        assert!(!err.contains("error[E0501]"), "{name}: {err}");
    }
}

/// With `--contracts=check`, a precondition that is not proved is
/// checked before the application (FEAT-0305): a full call, a partial
/// application, and a call whose last parameter is erased (where a
/// refinement of that parameter would be dropped with it, BUG-0075).
/// The precondition of `g`, which the precondition of `f` uses, is
/// checked with it, where `f` is applied (the message names `main`, not
/// `f`, whose signature has the mark). A failed check stops the program
/// with exit code 1, in the interpreter and in native code.
#[test]
fn cirkalang_preconditions_checked_at_run_time() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let root = repo_root().join("tests/cirkalang/contracts");
    let flags = ["--syntax=v2", "--contracts=check"];
    let (core, warnings) = compile_cirka_with(
        &root.join("requires_v2_check.cirka"),
        cirka_driver::pipeline::SourceTests::Strip,
        &flags,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    for f in ["Main.clamp", "Main.pick"] {
        assert!(
            warnings.contains("warning[W0507]: checked at run time")
                && warnings.contains(&format!("precondition of `{f}`")),
            "{warnings}"
        );
    }
    let mut opts = cirka_driver::pipeline::Options::new("checked");
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("cirkalang-preconditions", "checked");
    let mir = cirka_driver::pipeline::compile_core(core, "checked", &opts, false)
        .unwrap_or_else(|_| panic!("does not compile"))
        .mir;
    let run = |input: &str| cirka_mir::interp::run(&mir, input.as_bytes(), u64::MAX).unwrap();
    // Native code behaves as the interpreter (output and exit code; a
    // program stopped by a failed check does not free what it holds).
    let native = |input: &str, r: &cirka_mir::interp::RunResult| {
        let case = cirka_testkit::Case {
            path: root.join("requires_v2_check.cirka"),
            name: format!("checked-{}", input.trim()),
            header: Default::default(),
        };
        let leak_check = r.exit_code == 0;
        let stdin = input.as_bytes();
        match cirka_integration::check_native_with(
            &cfg,
            &case,
            "cirkalang-preconditions",
            &mir,
            stdin,
            r,
            true,
            leak_check,
        ) {
            Outcome::Fail(e) => panic!("{input}: {e}"),
            Outcome::Pass | Outcome::Skip(_) => {}
        }
    };
    let ok = run("30\n");
    assert_eq!((ok.exit_code, ok.stdout.as_str()), (0, "10\n80\n2\n17\n"));
    native("30\n", &ok);
    // Each input breaks one precondition.
    for (input, broken) in [
        ("3\n", "precondition of `Main.clamp`: 10 <= n"),
        ("60\n", "precondition of `Main.clamp`: n <= 50"),
        ("14\n", "precondition of `Main.pick`: (n % 7) > 0"),
        ("13\n", "precondition of `Main.g`: (n - 13) /= 0"),
    ] {
        let r = run(input);
        assert_eq!(r.exit_code, 1, "{input}: {}", r.stderr);
        assert!(
            r.stderr
                .contains(&format!("contract violated in `Main.main`: {broken}")),
            "{input}: {}",
            r.stderr
        );
        native(input, &r);
    }
}

/// The refinements checked at run time in `trait_results_check` (both
/// syntaxes, [`cirkalang_refined_values_checked_at_run_time`]): the
/// results of `sum` and of `g` are values of the base type.
const TRAIT_RESULTS_WARNED: &[&str] = &[
    "`(sum ys) /= 0`",
    "`y /= 0`",
    "`(0 <= (sum xs)) && ((sum xs) < (size arr))`",
];

/// The inputs that break the checks of `trait_results_check`: the sum of a
/// list of values that are not 0 is 0, written directly, through a type
/// alias and an alias of it; a value that `g` makes is 0; a sum of indices
/// is not an index.
const TRAIT_RESULTS_BROKEN: &[(&str, &str)] = &[
    ("1\n", "contract violated in `Main.direct`: (sum ys) /= 0"),
    ("2\n", "contract violated in `Main.alias`: (sum ys) /= 0"),
    (
        "3\n",
        "contract violated in `Main.aliasOfAlias`: (sum ys) /= 0",
    ),
    ("4\n", "contract violated in `Main.nested`: y /= 0"),
    (
        "9\n",
        "contract violated in `Main.indexSum`: (0 <= (sum xs)) && ((sum xs) < (size arr))",
    ),
];

/// The inputs that break the checks of `trait_defaults_check`: 0 the one
/// in `viaBoth` (`both`), and 1 the one in `viaSumBoth` (`sumBoth`, which
/// gets the input less 1).
const TRAIT_DEFAULTS_BROKEN: &[(&str, &str)] = &[
    (
        "0\n",
        "contract violated in `Main.viaBoth`: parameter `d` of `Prelude.divNZ`: d /= 0",
    ),
    (
        "1\n",
        "contract violated in `Main.viaSumBoth`: parameter `d` of `Prelude.divNZ`: d /= 0",
    ),
];

/// With `--contracts=check`, what a function value must meet where it is
/// used at a function type without its refinements (BUG-0074) is checked
/// in the wrapper of the value, which then runs: `map (divNZ 100) xs`
/// checks each element of `xs`. The four reproductions of BUG-0074 (the
/// parameters of `Prelude.divNZ`, `Data.Array.index`, a legacy `requires`
/// and a v2 `refined(…)`), in the interpreter and in native code (with
/// the leak check when the program ends normally). Also refinements that
/// mention earlier parameters of the value, each checked on the parameter
/// it names, results and lambdas, and values checked against a parameter
/// type that only a refinement solves (review of FEAT-0306). The results
/// of functions with a trait constraint, values of the base type, are
/// checked where a refinement is needed (BUG-0081): before, the refinement
/// of the elements of a list was trusted for `sum ys`, which divided by
/// zero. The message of a failed check prints the refinement in the
/// notation of the syntax of its file (open item 34 of 12-cirkalang.md
/// §9.1). It needs no Z3: nothing here can be proved.
#[test]
fn cirkalang_refined_values_checked_at_run_time() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let root = repo_root().join("tests/cirkalang/contracts");
    type Broken<'a> = &'a [(&'a str, &'a str)];
    let cases: [(&str, &[&str], &[&str], (&str, &str), Broken); 11] = [
        (
            "refined_values_check",
            &["--contracts=check"],
            &[
                "of the parameter `d` of `Prelude.divNZ`",
                "of the parameter `i` of `Data.Array.index`",
                "of the parameter `d` of `Main.safeDiv`",
            ],
            ("21\n", "109\n2\n9\n"),
            &[
                (
                    "10\n",
                    "contract violated in `Main.divAll`: parameter `d` of `Prelude.divNZ`: d /= 0",
                ),
                (
                    "25\n",
                    "contract violated in `Main.indexAll`: parameter `i` of `Data.Array.index`: ",
                ),
                (
                    "22\n",
                    "contract violated in `Main.safeAll`: parameter `d` of `Main.safeDiv`: d /= 0",
                ),
            ],
        ),
        (
            "refined_values_check_v2",
            &["--syntax=v2", "--contracts=check"],
            &["of the parameter `d` of `Main.safeDiv`"],
            ("11\n", "22\n"),
            &[(
                "10\n",
                "contract violated in `Main.divAll`: parameter `d` of `Main.safeDiv`: d /= 0",
            )],
        ),
        (
            "refined_values_check_dependent",
            &["--contracts=check"],
            &[
                "of the parameter `x` of `Main.g`",
                "of the parameter `i` of `Data.Array.index`",
                "of the parameter `x` of `Main.clamp`",
            ],
            ("1\n", "25\n3\n5\n"),
            &[
                (
                    "2\n",
                    "contract violated in `Main.main`: parameter `x` of `Main.g`: d /= 0",
                ),
                (
                    "3\n",
                    "contract violated in `Main.main`: parameter `i` of `Data.Array.index`: \
                     (0 <= i) && (i < (size arr))",
                ),
                (
                    "4\n",
                    "contract violated in `Main.main`: parameter `x` of `Main.clamp`: lo <= hi",
                ),
            ],
        ),
        (
            "refined_values_check_results",
            &["--contracts=check"],
            &[
                "of the result of `Main.neg`: `(neg x) > 0`",
                "of the parameter `d` of this lambda: `d /= 0`",
            ],
            ("5\n", "5\n2\n"),
            &[
                (
                    "0\n",
                    "contract violated in `Main.pos`: result of `Main.neg`: (neg x) > 0",
                ),
                (
                    "1\n",
                    "contract violated in `Main.lambda`: parameter `d` of a lambda: d /= 0",
                ),
            ],
        ),
        (
            "late_values_check",
            &["--contracts=check"],
            &[
                "`(0 <= (fromInt (n - 1)))",
                "`(x - 1) /= 0`",
                "of the parameter `d` of `Prelude.divNZ`",
            ],
            ("2\n", "20\n100\n-100\n"),
            &[
                (
                    "0\n",
                    "contract violated in `Main.main`: (0 <= (fromInt (n - 1))) && \
                     ((fromInt (n - 1)) < (size (fromList (10 :: (20 :: (30 :: Nil))))))",
                ),
                ("1\n", "contract violated in `Main.main`: (x - 1) /= 0"),
                (
                    "3\n",
                    "contract violated in `Main.main`: parameter `d` of `Prelude.divNZ`: d /= 0",
                ),
            ],
        ),
        // The results of functions with a trait constraint (BUG-0081).
        (
            "trait_results_check",
            &["--syntax=legacy", "--contracts=check"],
            TRAIT_RESULTS_WARNED,
            ("7\n", "1\n2\n2\n3\n20\n"),
            TRAIT_RESULTS_BROKEN,
        ),
        (
            "trait_results_check_v2",
            &["--syntax=v2", "--contracts=check"],
            TRAIT_RESULTS_WARNED,
            ("7\n", "1\n2\n2\n3\n20\n"),
            TRAIT_RESULTS_BROKEN,
        ),
        // The default of a type variable that a trait constraint is about
        // (BUG-0081, open item 30).
        (
            "trait_defaults_check",
            &["--syntax=legacy", "--contracts=check"],
            &["of the parameter `d` of `Prelude.divNZ`"],
            ("5\n", "2\n10\n"),
            TRAIT_DEFAULTS_BROKEN,
        ),
        (
            "trait_defaults_check_v2",
            &["--syntax=v2", "--contracts=check"],
            &["of the parameter `d` of `Prelude.divNZ`"],
            ("5\n", "2\n10\n"),
            TRAIT_DEFAULTS_BROKEN,
        ),
        // The message prints the refinement in the notation of the syntax
        // of its file, as its diagnostics do (open item 34 of
        // 12-cirkalang.md §9.1): the legacy one as before, the v2 one in a
        // file in the v2 syntax.
        (
            "refined_values_check_notation",
            &["--syntax=legacy", "--contracts=check"],
            &["`if s then a /= 0 else True`"],
            ("1\n", "10\n"),
            &[
                (
                    "0\n",
                    "contract violated in `Main.use`: if s then a /= 0 else True",
                ),
                (
                    "5\n",
                    "contract violated in `Main.useNat`: case k of { Z => True; S s01 => a > 5 }",
                ),
            ],
        ),
        (
            "refined_values_check_notation_v2",
            &["--syntax=v2", "--contracts=check"],
            &["`if (s) { a /= 0 } else { True }`"],
            ("1\n", "10\n"),
            &[
                (
                    "0\n",
                    "contract violated in `Main.use`: if (s) { a /= 0 } else { True }",
                ),
                (
                    "5\n",
                    "contract violated in `Main.useNat`: match k { Z => True; S s01 => a > 5 }",
                ),
            ],
        ),
    ];
    for (name, flags, warned, (input, output), broken) in cases {
        let path = root.join(format!("{name}.cirka"));
        let (core, warnings) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, flags)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
        for w in warned {
            assert!(
                warnings.contains("warning[W0507]: checked at run time")
                    && warnings.contains(&format!("the refinement {w}")),
                "{name}: {warnings}"
            );
        }
        let mut opts = cirka_driver::pipeline::Options::new(name);
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-refined-checked", name);
        let mir = cirka_driver::pipeline::compile_core(core, name, &opts, false)
            .unwrap_or_else(|_| panic!("{name} does not compile"))
            .mir;
        let run = |input: &str| cirka_mir::interp::run(&mir, input.as_bytes(), u64::MAX).unwrap();
        // Native code behaves as the interpreter (output and exit code; a
        // program stopped by a failed check does not free what it holds).
        let native = |input: &str, r: &cirka_mir::interp::RunResult| {
            let case = cirka_testkit::Case {
                path: path.clone(),
                name: format!("{name}-{}", input.trim()),
                header: Default::default(),
            };
            let leak_check = r.exit_code == 0;
            match cirka_integration::check_native_with(
                &cfg,
                &case,
                "cirkalang-refined-checked",
                &mir,
                input.as_bytes(),
                r,
                true,
                leak_check,
            ) {
                Outcome::Fail(e) => panic!("{name} {input}: {e}"),
                Outcome::Pass | Outcome::Skip(_) => {}
            }
        };
        let ok = run(input);
        assert_eq!((ok.exit_code, ok.stdout.as_str()), (0, output), "{name}");
        native(input, &ok);
        // Each input breaks one refinement.
        for (input, message) in broken {
            let r = run(input);
            assert_eq!(r.exit_code, 1, "{name} {input}: {}", r.stderr);
            assert!(r.stderr.contains(message), "{name} {input}: {}", r.stderr);
            native(input, &r);
        }
    }
}

/// With `--contracts=check`, a precondition or a refinement that uses an
/// erased variable of the caller at run time cannot be checked then:
/// E0501 (FEAT-0305; before, an internal error of lowering). Choosing a
/// branch by an erased value uses it: lowering runs the first branch of
/// a match on an erased value, so the check tested that branch alone
/// (it let a broken precondition through, and stopped a correct
/// program). A match with one branch that does not use the fields is
/// checked at run time. A precondition (or refinement) that the
/// predicate of another uses is checked where that predicate is: in
/// `useF`, on its erased variable (before, an internal error). The check
/// of a refinement of an erased argument runs before the application
/// (BUG-0075): its value and its predicate cannot use an erased variable.
/// One that never runs where it is (inside an erased argument, in an
/// erased `let` or in a type, also a precondition) cannot be done at run
/// time: E0501, not W0507.
#[test]
fn cirkalang_checks_cannot_use_erased_variables() {
    let root = repo_root().join("tests/cirkalang/contracts");
    for (file, syntax, want) in [
        (
            "requires_v2_erased.cirka",
            "--syntax=v2",
            &[
                "the precondition of `Main.pick` cannot be checked at run time: it uses the erased `m`",
                "the precondition of `Main.pickIf` cannot be checked at run time: it uses the erased `s`",
                "the precondition of `Main.pickNat` cannot be checked at run time: it uses the erased `k`",
                "the precondition of `Main.pickLit` cannot be checked at run time: it uses the erased `j`",
                "the precondition of `Main.g` cannot be checked at run time: it uses the erased `i`",
            ][..],
        ),
        (
            "refine_erased.cirka",
            "--syntax=legacy",
            &[
                "the refinement `if s then a /= 0 else True` cannot be checked at run time: it uses the erased `s`",
                "the refinement `case k of { Z => True; S {s01} => a > 5 }` cannot be checked at run time: it uses the erased `k`",
                "the refinement `i > 0` cannot be checked at run time: it uses the erased `i`",
                "the refinement of the parameter `i` of `Main.below` cannot be checked at run \
                 time: it uses the erased `m`",
            ][..],
        ),
        (
            "erased_args_never_checked.cirka",
            "--syntax=legacy",
            &[
                "the refinement `m > 0` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > m` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the precondition of `Main.pre` cannot be checked at run time: the application \
                 is erased",
            ][..],
        ),
        (
            "refined_implicits_never_checked.cirka",
            "--syntax=legacy",
            &[
                "the refinement `m > 0` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
            ][..],
        ),
        (
            "refined_implicits_never_checked_v2.cirka",
            "--syntax=v2",
            &[
                "the refinement `m > 0` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
            ][..],
        ),
        (
            "erased_args_never_checked_v2.cirka",
            "--syntax=v2",
            &[
                "the refinement `m > 0` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > m` cannot be checked at run time: it uses the erased `m`",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the refinement `a > 0` cannot be checked at run time: the value is erased",
                "the precondition of `Main.pre` cannot be checked at run time: the application \
                 is erased",
            ][..],
        ),
        // The same in the v2 syntax: the refinements are printed in its
        // notation (open item 34 of 12-cirkalang.md §9.1).
        (
            "refine_erased_v2.cirka",
            "--syntax=v2",
            &[
                "the refinement `if (s) { a /= 0 } else { True }` cannot be checked at run time: it uses the erased `s`",
                "the refinement `match k { Z => True; S s01 => a > 5 }` cannot be checked at run time: it uses the erased `k`",
                "the refinement `i > 0` cannot be checked at run time: it uses the erased `i`",
                "the refinement of the parameter `i` of `Main.below` cannot be checked at run \
                 time: it uses the erased `m`",
            ][..],
        ),
    ] {
        let err = compile_cirka_with(
            &root.join(file),
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax, "--contracts=check"],
        )
        .unwrap_err();
        let errors: Vec<&str> = err
            .lines()
            .filter_map(|l| l.strip_prefix("error[E0501]: "))
            .collect();
        assert_eq!(errors, want, "{file}: {err}");
        if file.starts_with("erased_args") || file.starts_with("refined_implicits") {
            assert!(!err.contains("W0507"), "{file}: {err}");
            continue;
        }
        assert!(
            err.contains("- it would be checked here, in `Main.useF`"),
            "{file}: {err}"
        );
        // A coerced function value (review of FEAT-0306) names the
        // refinement in a note.
        if file.starts_with("refine_erased") {
            assert!(err.contains("= note: the refinement is `i < m`"), "{err}");
        }
        if file == "requires_v2_erased.cirka" {
            assert!(
                err.contains(
                    "warning[W0507]: checked at run time: cannot verify the precondition of \
                     `Main.pickBox`"
                ) || err.contains(
                    "warning[W0507]: checked at run time: cannot prove the precondition of \
                     `Main.pickBox`"
                ),
                "{err}"
            );
        }
    }
}

/// A mark inside the predicate of a check that never runs is never
/// checked either (BUG-0075): the precondition of `g`, which the
/// precondition of `f` uses, where `f` is applied in a type (`useT`, where
/// the check of `f` does not run). Both are E0501 with
/// `--contracts=check`; the inner one says that it is in a predicate that
/// is not checked at run time, and its help that the predicate is not
/// computed then. In both syntaxes.
#[test]
fn cirkalang_marks_in_unchecked_predicates_are_never_checked() {
    let root = repo_root().join("tests/cirkalang/contracts");
    for (file, syntax, outer) in [
        (
            "erased_args_nested_never_checked.cirka",
            "--syntax=legacy",
            "cannot be checked at run time: the value is erased",
        ),
        (
            "erased_args_nested_never_checked_v2.cirka",
            "--syntax=v2",
            "cannot be checked at run time: the application is erased",
        ),
    ] {
        let err = compile_cirka_with(
            &root.join(file),
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax, "--contracts=check"],
        )
        .unwrap_err();
        let errors: Vec<&str> = err
            .lines()
            .filter_map(|l| l.strip_prefix("error[E0501]: "))
            .collect();
        assert_eq!(errors.len(), 2, "{file}: {err}");
        assert!(errors[0].ends_with(outer), "{file}: {err}");
        let nested = "cannot be checked at run time: it is in a predicate that is not checked at \
                      run time";
        assert!(errors[1].ends_with(nested), "{file}: {err}");
        let help = "the predicate it is in is not computed at run time, so it cannot be checked \
                    then";
        assert!(err.contains(help), "{file}: {err}");
        assert!(!err.contains("W0507"), "{file}: {err}");
    }
}

/// `--dump=tt` prints the elaborated program in the notation of its
/// syntax (open item 34 of 12-cirkalang.md §9.1): a program in the v2
/// syntax in the v2 notation (`refined(…)`, `erased`, `[implicit …]`,
/// `===`, a block with the multiplicities of its `let`s, `match` with an
/// operator constructor infix, an operator as a value in parentheses),
/// the same program in the legacy syntax in the legacy notation, as
/// before. (The alternatives of a match are in the order of the
/// constructors.)
#[test]
fn cirkalang_dump_tt_follows_the_syntax() {
    let work = cirka_testkit::work_dir("cirkalang", "dump-tt");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let v2 = "-- syntax: v2\n\
              module Main;\n\
              fn small(refined(n : Int | n < 10), erased k : Int) -> Int { n }\n\
              fn same[implicit a : Type, Eq a](x : a, y : a) -> Int { if (x == y) { 1 } else { 0 } }\n\
              fn eqOne(x : Int, erased p : x === 1) -> Int { x }\n\
              fn pick(b : Bool, x : Int) -> Int {\n  \
                let y = x + 1;\n  \
                match b { True => y; False => x; }\n\
              }\n\
              fn len(xs : List Int) -> Int {\n  \
                match xs { Nil => 0; y :: ys => 1 + len ys; }\n\
              }\n\
              fn keep(x : Int, erased k : Int) -> Int { x }\n\
              fn ghost(x : Int) -> Int {\n  \
                let erased y = x;\n  \
                keep x y\n\
              }\n\
              fn sub(n : Int, xs : List Int) -> List Int { map ((-) n) xs }\n\
              fn main() -> IO () {\n  \
                printInt (small 1 2 + same 1 1 + eqOne 1 Refl + pick True 1 + len [1, 2] + ghost 3 + sum (sub 1 [2]))\n\
              }\n";
    let legacy = "-- syntax: legacy\n\
                  module Main\n\
                  small : {n : Int | n < 10} -> (0 k : Int) -> Int\n\
                  small n k = n\n\
                  same : Eq a => a -> a -> Int\n\
                  same x y = if x == y then 1 else 0\n\
                  eqOne : (x : Int) -> (0 p : Equal x 1) -> Int\n\
                  eqOne x p = x\n\
                  pick : Bool -> Int -> Int\n\
                  pick b x =\n  \
                    let y = x + 1 in\n  \
                    case b of\n    \
                      True => y\n    \
                      False => x\n\
                  len : List Int -> Int\n\
                  len xs =\n  \
                    case xs of\n    \
                      Nil => 0\n    \
                      y :: ys => 1 + len ys\n\
                  keep : Int -> (0 k : Int) -> Int\n\
                  keep x k = x\n\
                  ghost : Int -> Int\n\
                  ghost x = let 0 y = x in keep x y\n\
                  sub : Int -> List Int -> List Int\n\
                  sub n xs = map ((-) n) xs\n\
                  main : IO ()\n\
                  main = printInt (small 1 2 + same 1 1 + eqOne 1 Refl + pick True 1 + len [1, 2] + ghost 3 + sum (sub 1 [2]))\n";
    for (syntax, src, want) in [
        (
            "v2",
            v2,
            [
                "Main.small : refined(n : Int | n < 10) -> (erased k : Int) -> Int",
                "Main.same : [implicit a : Type, Eq a] -> a -> a -> Int",
                "Main.eqOne : (x : Int) -> (erased p : x === 1) -> Int",
                "Main.pick = \\b => \\x => { let y = x + 1; match b { False => x; True => y } }",
                "Main.len = \\xs => match xs { Nil => 0; y :: ys => 1 + len ys }",
                "Main.ghost = \\x => { let erased y = x; keep x y }",
                "Main.sub = \\n => \\xs => map ((-) n) xs",
            ],
        ),
        (
            "legacy",
            legacy,
            [
                "Main.small : {n : Int | n < 10} -> (0 k : Int) -> Int",
                "Main.same : {a : Type} -> {ω _ : Eq a} -> a -> a -> Int",
                "Main.eqOne : (x : Int) -> (0 p : Equal x 1) -> Int",
                "Main.pick = \\b => \\x => let y = x + 1 in case b of { False => x; True => y }",
                "Main.len = \\xs => case xs of { Nil => 0; :: y ys => 1 + len ys }",
                "Main.ghost = \\x => let y = x in keep x y",
                "Main.sub = \\n => \\xs => map (- n) xs",
            ],
        ),
    ] {
        let dir = work.join(syntax);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.cirka"), src).unwrap();
        let r = run_cirka(
            &dir,
            &[
                "check",
                &format!("--syntax={syntax}"),
                "--dump=tt",
                "--build-dir=build",
                "main.cirka",
            ],
            b"",
        );
        assert_eq!(r.code, 0, "{syntax}: {}", r.stderr);
        let tt: Vec<std::path::PathBuf> = std::fs::read_dir(dir.join("build"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "tt"))
            .collect();
        let [path] = tt.as_slice() else {
            panic!("{syntax}: {tt:?}")
        };
        let text = std::fs::read_to_string(path).unwrap();
        let main: Vec<&str> = text.lines().filter(|l| l.starts_with("Main.")).collect();
        for w in want {
            assert!(
                text.contains(w),
                "{syntax}: no `{w}` in the definitions of Main:\n{}",
                main.join("\n")
            );
        }
    }
}

/// With `--contracts=check`, a precondition that a method of an `impl`
/// would check at run time on an erased variable of the `impl` (E0501)
/// tells how to declare the variable to pass it at run time, in the syntax
/// of the `impl` (open item 19 of 12-cirkalang.md §9.1). Before, the help
/// told to compute what it uses at run time.
#[test]
fn cirkalang_checks_tell_how_to_pass_impl_variables() {
    let root = repo_root().join("tests/cirkalang/contracts");
    for (file, syntax, error, help) in [
        (
            "impl_erased_v2.cirka",
            "--syntax=v2",
            "the precondition of `Main.firstOf` cannot be checked at run time: it uses the erased \
             `n`",
            "= help: prove it (with a condition `if` or `requires`), or pass `n` at run time: \
             declare it `many n : Int` in the `impl`\n",
        ),
        (
            "impl_erased.cirka",
            "--syntax=legacy",
            "the refinement `n > 0` cannot be checked at run time: it uses the erased `n`",
            "= help: prove it (with a condition `if` or `requires`), or pass `n` at run time: \
             declare it in the `impl` (`impl {n : Int} -> …`)\n",
        ),
    ] {
        let err = compile_cirka_with(
            &root.join(file),
            cirka_driver::pipeline::SourceTests::Strip,
            &[syntax, "--contracts=check"],
        )
        .unwrap_err();
        let errors: Vec<&str> = err
            .lines()
            .filter_map(|l| l.strip_prefix("error[E0501]: "))
            .collect();
        assert_eq!(errors, [error], "{file}: {err}");
        assert!(err.contains(help), "{file}: {err}");
    }
}

/// Checks removed by proofs (FEAT-0234): with the refinements proved or
/// checked at run time, `A.index`, `divNZ` and `unreachable` compile to
/// the operations without checks; with `--contracts=off`, to the checked
/// ones.
#[test]
fn cirkalang_proofs_remove_checks() {
    let path = repo_root().join("tests/cirkalang/contracts/proved.cirka");
    let mir = |flags: &[&str]| {
        let (core, _) =
            compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, flags)
                .unwrap_or_else(|e| panic!("{e}"));
        let mut opts = cirka_driver::pipeline::Options::new("proved");
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-proved", &flags.join(""));
        cirka_driver::pipeline::compile_core(core, "proved", &opts, false)
            .unwrap_or_else(|_| panic!("does not compile"))
            .mir
    };
    // Without Z3, `check` checks the refinements at run time; with Z3,
    // `verify` proves them.
    let trusted = if cirka_smt::Solver::from_env().is_some() {
        mir(&[])
    } else {
        mir(&["--contracts=check"])
    };
    // The accesses of `search` (which the loop analysis of FEAT-0069 cannot
    // prove) and the division of `avg` (`""` is the whole module).
    let func = |m: &cirka_mir::Module, name: &str| -> String {
        let text = cirka_mir::print::print_module(m);
        text.split("\nfn ")
            .filter(|f| f.starts_with(name))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let search = func(&trusted, "Main.search");
    assert!(search.contains("prim array_get_unchecked("), "{search}");
    assert!(!search.contains("prim array_get("), "{search}");
    // `avg` may be inlined: nothing else divides by a proved divisor.
    assert!(func(&trusted, "").contains("prim div_nz("));
    // With Z3, every refinement is proved, also those of the elements of a
    // list and of the result of an action (BUG-0080): no check is left.
    if cirka_smt::Solver::from_env().is_some() {
        let all = func(&trusted, "");
        assert!(!all.contains("contract violated"), "{all}");
    }
    let r = cirka_mir::interp::run(&trusted, b"", u64::MAX).unwrap();
    assert_eq!(r.stdout, "3\n3\n-1\n3\n3\n3\n");
    let off = mir(&["--contracts=off"]);
    let search = func(&off, "Main.search");
    assert!(
        search.contains("prim array_get(") && !search.contains("_unchecked("),
        "{search}"
    );
    assert!(!func(&off, "").contains("div_nz("));
}

/// The MIR (at -O2) of the run test `name` (v006) compiled with `flags`.
fn mir_of(name: &str, flags: &[&str]) -> String {
    let path = repo_root().join(format!("tests/cirkalang/run/v006/{name}.cirka"));
    let (core, _) = compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, flags)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir(&format!("cirkalang-{name}"), &flags.join(""));
    let m = cirka_driver::pipeline::compile_core(core, name, &opts, false)
        .unwrap_or_else(|_| panic!("does not compile"))
        .mir;
    cirka_mir::print::print_module(&m)
}

/// The accesses that proofs make without checks (FEAT-0254,
/// spec-v0.0.6.md §5): in the MIR of the run test `name`, the functions
/// whose names start with each of `funcs` (with their workers) use the
/// operations `ops` without bounds checks, and no checked one, while under
/// `--contracts=off` they are checked. (The loop analysis of FEAT-0069
/// still removes the checks of a simple loop behind a test before the
/// loop under `off`, keeping the checked loop for when the test fails.)
/// With Z3 the indices are proved, so these functions check nothing at
/// run time; without it, `check` checks the refinements at run time
/// instead. Returns how long the compilation with the proofs took.
fn proofs_remove_checks(name: &str, funcs: &[(&str, &[&str])]) -> std::time::Duration {
    let z3 = cirka_smt::Solver::from_env().is_some();
    let func = |text: &str, prefix: &str| -> String {
        text.split("\nfn ")
            .filter(|f| f.starts_with(prefix))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let start = std::time::Instant::now();
    let trusted = if z3 {
        mir_of(name, &[])
    } else {
        mir_of(name, &["--contracts=check"])
    };
    let took = start.elapsed();
    let off = mir_of(name, &["--contracts=off"]);
    for (prefix, ops) in funcs {
        let t = func(&trusted, prefix);
        let o = func(&off, prefix);
        assert!(!t.is_empty(), "no function {prefix} in {name}");
        for op in *ops {
            assert!(t.contains(&format!("prim {op}_unchecked(")), "{op}: {t}");
            assert!(!t.contains(&format!("prim {op}(")), "{op}: {t}");
            assert!(o.contains(&format!("prim {op}(")), "{op}: {o}");
        }
        if z3 {
            assert!(!t.contains("contract violated"), "{t}");
        }
    }
    took
}

/// Unique arrays with their size in the type: the loops of
/// sized_arrays.cirka read and write without bounds checks.
#[test]
fn cirkalang_sized_arrays_remove_checks() {
    let t = proofs_remove_checks(
        "sized_arrays",
        &[
            ("Main.squares", &["bytes_set_i64"]),
            ("Main.prefix", &["bytes_get_f64", "bytes_set_f64"]),
            ("Main.reverse", &["array_get", "array_set"]),
        ],
    );
    // The checks of the refinements take a fraction of a second (BUG-0029:
    // 76 s, evaluating the loops that fill the arrays).
    assert!(
        t < std::time::Duration::from_secs(30),
        "compiled in {t:.2?} (BUG-0029)"
    );
}

/// Views of strings: the reads of string_views.cirka and the loops of
/// `Data.String` (whose views are within their strings, an invariant of
/// `Str`) have no bounds checks.
#[test]
fn cirkalang_string_views_remove_checks() {
    proofs_remove_checks(
        "string_views",
        &[
            ("Main.sumBytes", &["bytes_get"]),
            ("Main.palindrome", &["bytes_get"]),
            ("Data.String.skipSpace", &["bytes_get"]),
            ("Data.String.skipWord", &["bytes_get"]),
        ],
    );
}

/// The proof obligations of the libraries are not checked when a program
/// is compiled (FEAT-0244, spec-v0.0.5.md §4.3): they are checked here,
/// with `--libraries=verify`, on a program that imports every module of
/// the libraries. Skipped when Z3 is not installed (it is in the Docker
/// image).
#[test]
fn cirkalang_verify_libraries() {
    if cirka_smt::Solver::from_env().is_none() {
        eprintln!("z3 not found (CIRKA_Z3): skipped");
        return;
    }
    fn modules(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                modules(root, &p, out);
            } else if p.extension().is_some_and(|x| x == "cirka") {
                let rel = p.strip_prefix(root).unwrap().with_extension("");
                let segs: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect();
                out.push(segs.join("."));
            }
        }
    }
    let mut all = Vec::new();
    for root in cirka::lib_roots() {
        modules(&root, &root, &mut all);
    }
    all.sort();
    assert!(all.iter().any(|m| m == "Data.Array"), "{all:?}");
    let mut src = String::new();
    for (k, m) in all.iter().enumerate() {
        if m != "Prelude" {
            src.push_str(&format!("import {m} as L{k};\n"));
        }
    }
    src.push_str("\nfn main() -> IO () { pure () }\n");
    let dir = cirka_testkit::work_dir("cirkalang-verify-libraries", "all");
    let path = dir.join("Libraries.cirka");
    std::fs::write(&path, src).unwrap();
    // The program is written in the v2 syntax, the default (FEAT-0307).
    let r = compile_cirka_with(
        &path,
        cirka_driver::pipeline::SourceTests::Strip,
        &["--libraries=verify"],
    );
    match r {
        Ok((_, warnings)) => assert!(warnings.is_empty(), "{warnings}"),
        Err(e) => panic!("the libraries' obligations do not hold:\n{e}"),
    }
}

/// Termination by measures, decided by Z3 (FEAT-0230): the programs under
/// tests/cirkalang/verify/pass/ are accepted and print `.stdout`; those
/// under verify/fail/ report the diagnostics in `.stderr`. Skipped when Z3
/// is not installed (it is in the Docker image). The header `-- syntax:
/// legacy|v2` chooses the syntax of a program, else it is read in the
/// default syntax ([`compile_cirka_with`]).
#[test]
fn cirkalang_verify() {
    if cirka_smt::Solver::from_env().is_none() {
        eprintln!("z3 not found (CIRKA_Z3): skipped");
        return;
    }
    let root = repo_root().join("tests/cirkalang/verify");
    let pass = discover(&root.join("pass"), &["cirka"]);
    assert!(!pass.is_empty());
    run_suite("cirkalang-verify-pass", &pass, |c| {
        let (core, _) = match compile_case(c, cirka_driver::pipeline::SourceTests::Strip) {
            Ok(x) => x,
            Err(e) => return Outcome::Fail(e),
        };
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        opts.build_dir = cirka_testkit::work_dir("cirkalang-verify", &c.name);
        let out = match cirka_driver::pipeline::compile_core(core, &c.name, &opts, false) {
            Ok(o) => o,
            Err(ds) => {
                return Outcome::Fail(format!(
                    "{:?}",
                    ds.iter().map(|d| &d.message).collect::<Vec<_>>()
                ));
            }
        };
        match cirka_mir::interp::run(&out.mir, &[], u64::MAX) {
            Ok(r) => match check_expect(&c.sibling("stdout"), &r.stdout) {
                Ok(()) => Outcome::Pass,
                Err(e) => Outcome::Fail(e),
            },
            Err(e) => Outcome::Fail(e.to_string()),
        }
    });
    let fail = discover(&root.join("fail"), &["cirka"]);
    assert!(!fail.is_empty());
    run_suite("cirkalang-verify-fail", &fail, |c| {
        rejected_as_expected(c, cirka_driver::pipeline::SourceTests::Strip)
    });
}

/// Traits leave no dictionaries behind in optimized code (FEAT-0210): no
/// dictionary is built and no method is selected at run time for programs
/// that use traits at known types.
#[test]
fn cirkalang_traits_specialize_away() {
    let root = repo_root().join("tests/cirkalang/run/v002");
    for name in [
        "trait_basic",
        "trait_context",
        "trait_super",
        "trait_num",
        "trait_generic_loop",
        "derive",
    ] {
        let (mut core, _) = compile_cirka(&root.join(format!("{name}.cirka"))).unwrap();
        cirka_core::opt::optimize(&mut core).unwrap();
        cirka_core::opt::dce_globals(&mut core);
        // The declarations of the dictionary types stay.
        let text = cirka_core::print_program(&core);
        let left: Vec<&str> = text
            .lines()
            .filter(|l| !l.starts_with("(data ") && l.contains("$Dict"))
            .map(|l| l.trim())
            .collect();
        assert!(
            left.is_empty(),
            "{name}: dictionaries remain:\n{}",
            left.join("\n")
        );
        // A generic loop at a known type builds no boxes.
        if name == "trait_generic_loop" {
            let workers: Vec<&str> = text
                .split("\n(def ")
                .filter(|d| d.starts_with("Main.loop"))
                .collect();
            assert!(!workers.is_empty(), "{text}");
            for w in workers {
                assert!(
                    w.contains('#') && !w.contains("(con "),
                    "boxes in the loop:\n{w}"
                );
            }
        }
    }
}

/// Projects of several packages under tests/cirkalang/packages/<case>/
/// (FEAT-0214): `<case>/app` is built with its dependencies; it prints
/// `<case>.stdout`, or is rejected with the diagnostics in `<case>.stderr`.
/// A package is read in the syntax that its `cirka.toml` names, else in
/// the default syntax; only `wrong_syntax` may be read in the other syntax
/// ([`read_in_its_syntax`]).
#[test]
fn cirkalang_packages() {
    let dir = repo_root().join("tests/cirkalang/packages");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(!names.is_empty());
    let root = format!("{}/", repo_root().display());
    let mut failed = Vec::new();
    for n in names {
        let mut sm = SourceMap::new();
        let opts = cirka_driver::pipeline::Options::new("test");
        let res = match cirka::compile_package(&mut sm, &dir.join(&n).join("app"), &opts) {
            Ok(c) => {
                let mut o = cirka_driver::pipeline::Options::new(&n);
                o.build_dir = cirka_testkit::work_dir("cirkalang-packages", &n);
                match cirka_driver::pipeline::compile_core(c.core, &n, &o, false) {
                    Ok(out) => match cirka_mir::interp::run(&out.mir, &[], u64::MAX) {
                        Ok(r) if r.leaked == 0 => {
                            check_expect(&dir.join(format!("{n}.stdout")), &r.stdout)
                        }
                        Ok(r) => Err(format!("{} objects leaked", r.leaked)),
                        Err(e) => Err(e.to_string()),
                    },
                    Err(ds) => Err(ds
                        .iter()
                        .map(|d| d.message.clone())
                        .collect::<Vec<_>>()
                        .join("\n")),
                }
            }
            Err(errs) => {
                let text = errs
                    .iter()
                    .map(|d| render(d, &sm, Style::Plain))
                    .collect::<String>()
                    .replace(&root, "");
                read_in_its_syntax(&dir.join(&n), &text)
                    .and_then(|()| check_expect(&dir.join(format!("{n}.stderr")), &text))
            }
        };
        if let Err(e) = res {
            failed.push(format!("{n}: {e}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    // A library (no `src/Main.cirka`) is checked and tested with all its
    // modules, but cannot be built as a program.
    let lib = dir.join("diamond/util");
    for (mode, ok) in [
        (cirka_driver::pipeline::SourceTests::Check, true),
        (cirka_driver::pipeline::SourceTests::Run, true),
        (cirka_driver::pipeline::SourceTests::Strip, false),
    ] {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new("test");
        opts.tests = mode;
        match cirka::compile_package(&mut sm, &lib, &opts) {
            Ok(c) => {
                assert!(ok, "{mode:?}: a library was built as a program");
                if mode == cirka_driver::pipeline::SourceTests::Run {
                    assert!(c.core.binds.iter().any(|b| b.name.contains("test$")));
                }
            }
            Err(e) => {
                assert!(!ok, "{mode:?}: {}", e[0].message);
                assert_eq!(e[0].code.as_deref(), Some("E1107"));
            }
        }
    }
}

/// A package in the v2 syntax with dependencies in both syntaxes
/// (tests/cirkalang/packages/mixed_syntax, FEAT-0304), which
/// `cirkalang_packages` builds and runs: `--syntax=` chooses the syntax of
/// the package being built only, and a library in the v2 syntax (its root
/// module made by the compiler) is checked and its tests run, as
/// `cirka test` runs them.
#[test]
fn cirkalang_packages_in_two_syntaxes() {
    use cirka_driver::pipeline::SourceTests;
    let dir = repo_root().join("tests/cirkalang/packages/mixed_syntax");
    let compile = |pkg: &str, tests: SourceTests, flags: &[&str]| {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new("test");
        opts.tests = tests;
        opts.frontend_flags = flags.iter().map(|f| f.to_string()).collect();
        let r = cirka::compile_package(&mut sm, &dir.join(pkg), &opts);
        (r, sm)
    };
    let rendered = |errs: &[cirka_diagnostics::Diagnostic], sm: &SourceMap| -> String {
        errs.iter().map(|d| render(d, sm, Style::Plain)).collect()
    };
    // `--syntax=v2` does not reach the dependency in the legacy syntax (its
    // `syntax` key; a dependency without the key:
    // cirkalang_packages_flag_does_not_reach_dependencies).
    let (r, sm) = compile("app", SourceTests::Strip, &["--syntax=v2"]);
    if let Err(errs) = r {
        panic!("--syntax=v2:\n{}", rendered(&errs, &sm));
    }
    // `--syntax=legacy` overrides the `syntax` of the app's `cirka.toml`,
    // and only it: the errors are in the app's own modules, which are in
    // the v2 syntax (E1011, FEAT-0306).
    let (r, sm) = compile("app", SourceTests::Strip, &["--syntax=legacy"]);
    let Err(errs) = r else {
        panic!("--syntax=legacy read the app in the v2 syntax");
    };
    assert!(
        errs.iter().any(|e| e.code.as_deref() == Some("E1011")),
        "{}",
        rendered(&errs, &sm)
    );
    for e in &errs {
        let file = e.primary_span().map(|s| sm.file(s.file).name.clone());
        assert!(
            file.as_deref().is_some_and(|f| f.contains("/app/src/")),
            "an error outside the app: {}",
            rendered(std::slice::from_ref(e), &sm)
        );
    }
    // The library: its root module, made by the compiler, imports its
    // modules in its syntax; it is checked, and its tests run one by one.
    let (r, sm) = compile("new-lib", SourceTests::Check, &[]);
    if let Err(errs) = r {
        panic!("check new-lib:\n{}", rendered(&errs, &sm));
    }
    let (r, sm) = compile("new-lib", SourceTests::Run, &[]);
    let c = r.unwrap_or_else(|errs| panic!("test new-lib:\n{}", rendered(&errs, &sm)));
    let mut opts = cirka_driver::pipeline::Options::new("mixed_syntax_tests");
    opts.build_dir = cirka_testkit::work_dir("cirkalang-packages", "mixed_syntax_tests");
    let out = cirka_driver::pipeline::compile_core(c.core, "mixed_syntax_tests", &opts, false)
        .unwrap_or_else(|ds| panic!("{}", ds[0].message));
    let run = |arg: &str| {
        cirka_mir::interp::run_with_args(&out.mir, &[arg], &[], u64::MAX)
            .unwrap_or_else(|e| panic!("{arg}: {e}"))
    };
    let list = run("--list");
    let mut names: Vec<&str> = list.stdout.lines().collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "NewLib\tsumSquares adds the squares",
            "NewLib.Shapes\tthe area of a rectangle"
        ],
        "{}",
        list.stderr
    );
    for i in 0..names.len() {
        let r = run(&i.to_string());
        assert_eq!(r.exit_code, 0, "test {i}: {}{}", r.stdout, r.stderr);
        assert_eq!(r.leaked, 0, "test {i}");
    }
}

/// `--syntax=` does not reach a dependency without the `syntax` key either
/// (FEAT-0304): it is read in the default syntax, whatever the flag says
/// for the package being built. The packages are written here, not under
/// tests/ (whose packages name their syntax, FEAT-0307): the dependency in
/// the default syntax and the program in the other one, neither with the
/// key, so that the check holds whichever syntax is the default.
#[test]
fn cirkalang_packages_flag_does_not_reach_dependencies() {
    use cirkalang_resolve::Syntax;
    let (default, other) = (Syntax::DEFAULT, Syntax::DEFAULT.other());
    let in_syntax = |s: Syntax, legacy: &'static str, v2: &'static str| match s {
        Syntax::Legacy => legacy,
        Syntax::V2 => v2,
    };
    let dep = in_syntax(
        default,
        "module Dep\n\ndouble : Int -> Int\ndouble x = x + x\n",
        "module Dep;\n\nfn double(x : Int) -> Int { x + x }\n",
    );
    let main = in_syntax(
        other,
        "module Main\n\nimport Dep\n\nmain : IO ()\nmain = printInt (Dep.double 21)\n",
        "module Main;\n\nimport Dep;\n\nfn main() -> IO () { printInt (Dep.double 21) }\n",
    );
    // Neither text parses in the syntax it is not written in: otherwise
    // the build below would pass whatever syntax each package is read in.
    for (text, not) in [(dep, other), (main, default)] {
        let (_, errs) = cirkalang_syntax::parse_with(not, cirka_diagnostics::FileId(0), text);
        assert!(
            !errs.is_empty(),
            "{text}: parses in the {} syntax",
            not.name()
        );
    }
    let dir = cirka_testkit::work_dir("cirkalang-packages", "flag_and_dependency");
    let toml = |name: &str, rest: &str| {
        format!(
            "[package]\nname = \"{name}\"\nedition = \"{}\"\n{rest}",
            cirka::EDITION
        )
    };
    for (file, text) in [
        ("dep/cirka.toml", toml("dep", "")),
        ("dep/src/Dep.cirka", dep.to_string()),
        (
            "app/cirka.toml",
            toml("app", "\n[dependencies]\ndep = { path = \"../dep\" }\n"),
        ),
        ("app/src/Main.cirka", main.to_string()),
    ] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let compile = |flags: &[String]| {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new("test");
        opts.frontend_flags = flags.to_vec();
        let r = cirka::compile_package(&mut sm, &dir.join("app"), &opts);
        (r, sm)
    };
    let rendered = |errs: &[cirka_diagnostics::Diagnostic], sm: &SourceMap| -> String {
        errs.iter().map(|d| render(d, sm, Style::Plain)).collect()
    };
    // With the flag of the other syntax, the program is read in it and the
    // dependency in the default syntax.
    let flag = format!("--syntax={}", other.name());
    let (r, sm) = compile(std::slice::from_ref(&flag));
    let c = r.unwrap_or_else(|errs| panic!("{flag}:\n{}", rendered(&errs, &sm)));
    let mut opts = cirka_driver::pipeline::Options::new("flag_and_dependency");
    opts.build_dir = cirka_testkit::work_dir("cirkalang-packages", "flag_and_dependency_build");
    let out = cirka_driver::pipeline::compile_core(c.core, "flag_and_dependency", &opts, false)
        .unwrap_or_else(|ds| panic!("{}", ds[0].message));
    let r = cirka_mir::interp::run(&out.mir, &[], u64::MAX).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((r.stdout.as_str(), r.leaked), ("42\n", 0), "{}", r.stderr);
    // Without it, the program is read in the default syntax too: one E1011,
    // in the program.
    let (r, sm) = compile(&[]);
    let Err(errs) = r else {
        panic!(
            "without {flag}, the program was read in the {} syntax",
            other.name()
        );
    };
    assert!(
        errs.len() == 1
            && errs[0].code.as_deref() == Some("E1011")
            && errs[0]
                .primary_span()
                .is_some_and(|s| sm.file(s.file).name.ends_with("app/src/Main.cirka")),
        "{}",
        rendered(&errs, &sm)
    );
}

/// `cirka$bytes_write` of the support library (FEAT-0097) on the ranges
/// the libraries never pass it (`MkStr`'s invariant keeps a view's range in
/// its string; the run test `string_write_clamp` covers a `Builder`'s
/// offsets): over offsets and indices around the ends of the destination
/// and the source and at the extremes, where `j - i` and `len - off` wrap
/// around, a range that fits is copied inline and any other is clamped,
/// both as the model of the clamping says, at -O0 and -O2, in the
/// interpreter and in native code.
#[test]
fn cirkalang_support_bytes_write_clamps() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let vals = [i64::MIN, -1, 0, 1, 3, 4, 6, 7, i64::MAX];
    // "abc"[i..j] clamped to the string, written over "......" at `off`
    // clamped to it, as much as there is room for.
    let model = |off: i64, i: i64, j: i64| {
        let (mut u, s) = (*b"......", b"abc");
        let a = i.clamp(0, 3);
        let b = j.clamp(a, 3);
        let o = off.clamp(0, 6);
        let n = (b - a).min(6 - o) as usize;
        let (a, o) = (a as usize, o as usize);
        u[o..o + n].copy_from_slice(&s[a..a + n]);
        String::from_utf8(u.to_vec()).unwrap() + "\n"
    };
    let mut expected = String::new();
    for &off in &vals {
        for &i in &vals {
            for &j in &vals {
                expected += &model(off, i, j);
            }
        }
    }
    let lit = |v: i64| match v {
        i64::MIN => format!("(prim sub {} 1)", i64::MIN + 1),
        v => v.to_string(),
    };
    let alts: Vec<String> = vals
        .iter()
        .enumerate()
        .map(|(k, &v)| match k {
            8 => format!("(_ {})", lit(v)),
            k => format!("({k} {})", lit(v)),
        })
        .collect();
    let src = format!(
        "{}
(def grid$val (-> Int# Int#)
  (lam ((k Int#)) (case k (c Int#) Int# {})))
(def grid$one (-> Int# Int# Int# Int#)
  (lam ((off Int#) (i Int#) (j Int#))
    (let! (u Bytes (cirka$bytes_copy_at (prim bytes_new 6) 0 \"......\" 0 6))
    (let! (v Bytes (cirka$bytes_write u off \"abc\" i j))
    (let! (w Unit# (extern cirka_write_bytes v))
    (let! (x Unit# (extern cirka_write_char 10))
      0))))))
(def grid$go (-> Int# Int#)
  (lam ((k Int#))
    (case (prim lt k 729) (c Int#) Int#
      (0 0)
      (_ (let! (r Int# (grid$one (grid$val (prim quot k 81))
                                 (grid$val (prim rem (prim quot k 9) 9))
                                 (grid$val (prim rem k 9))))
           (grid$go (prim add k 1)))))))
(def main Int# (grid$go 0))
",
        include_str!("../crates/cirkalang-lower/src/support.core"),
        alts.join(" ")
    );
    let core = cirka_core::parse_program(cirka_diagnostics::FileId(0), &src)
        .unwrap_or_else(|e| panic!("{}", e.message));
    for level in [0u8, 2] {
        let name = format!("bytes_write_O{level}");
        let mut opts = cirka_driver::pipeline::Options::new(&name);
        opts.opt_level = level;
        opts.build_dir = cirka_testkit::work_dir("cirkalang-support", &name);
        let out = cirka_driver::pipeline::compile_core(core.clone(), &name, &opts, false)
            .unwrap_or_else(|ds| panic!("-O{level}: {}", ds[0].message));
        let r = cirka_mir::interp::run(&out.mir, &[], u64::MAX)
            .unwrap_or_else(|e| panic!("-O{level}: {e}"));
        assert_eq!(r.exit_code, 0, "-O{level}: {}", r.stderr);
        assert_eq!(r.leaked, 0, "-O{level}");
        if r.stdout != expected {
            panic!(
                "-O{level}: the interpreter differs from the model\n{}",
                cirka_testkit::line_diff(&expected, &r.stdout)
            );
        }
        let case = cirka_testkit::Case {
            path: repo_root().join("crates/cirkalang-lower/src/support.core"),
            name,
            header: Default::default(),
        };
        match cirka_integration::check_native(
            &cfg,
            &case,
            "cirkalang-support-native",
            &out.mir,
            &[],
            &r,
            true,
        ) {
            Outcome::Fail(e) => panic!("-O{level}: {e}"),
            Outcome::Pass | Outcome::Skip(_) => {}
        }
    }
}

/// The edits of `ds` in `file` (byte ranges and replacements, sorted) that
/// can be made together, and the indexes of the diagnostics they come
/// from: a diagnostic whose edits overlap those already taken waits for
/// the next round (in `f(g(1, 2), 3)` the inner call is rewritten first).
fn edits_of(
    ds: &[cirka_diagnostics::Diagnostic],
    file: cirka_diagnostics::FileId,
) -> (Vec<(usize, usize, String)>, Vec<usize>) {
    let overlap = |a: &(usize, usize, String), b: &(usize, usize, String)| {
        a.0 < b.1.max(b.0 + 1) && b.0 < a.1.max(a.0 + 1)
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let mut taken = Vec::new();
    for (i, d) in ds.iter().enumerate() {
        let mine: Vec<_> = d
            .suggestions
            .iter()
            .filter(|s| s.span.file == file)
            .map(|s| {
                (
                    s.span.start as usize,
                    s.span.end as usize,
                    s.replacement.clone(),
                )
            })
            .collect();
        if mine.is_empty() || mine.iter().any(|a| edits.iter().any(|b| overlap(a, b))) {
            continue;
        }
        edits.extend(mine);
        taken.push(i);
    }
    edits.sort_by_key(|e| (e.0, e.1));
    (edits, taken)
}

/// `src` with `edits` made, and the ranges that they fill in the result.
fn with_edits(src: &str, edits: &[(usize, usize, String)]) -> (String, Vec<(usize, usize)>) {
    let mut out = String::new();
    let mut filled = Vec::new();
    let mut at = 0;
    for (s, e, by) in edits {
        out.push_str(&src[at..*s]);
        filled.push((out.len(), out.len() + by.len()));
        out.push_str(by);
        at = *e;
    }
    out.push_str(&src[at..]);
    (out, filled)
}

/// Where offset `p` of a text is after `edits`: moved by those before it;
/// inside one, at the start of what replaces it.
fn moved(p: usize, edits: &[(usize, usize, String)]) -> usize {
    let mut delta = 0isize;
    for (s, e, by) in edits {
        if *e <= p {
            delta += by.len() as isize - (e - s) as isize;
        } else if *s <= p {
            return (*s as isize + delta) as usize;
        } else {
            break;
        }
    }
    (p as isize + delta) as usize
}

/// The first of the diagnostics `taken` of `old` (in `old_file`) whose
/// edits, made, give the diagnostics `new` (in `new_file`) and that is
/// reported again: with the same code and message at one of its labels.
fn reported_again(
    old: &[cirka_diagnostics::Diagnostic],
    taken: &[usize],
    edits: &[(usize, usize, String)],
    new: &[cirka_diagnostics::Diagnostic],
    old_file: cirka_diagnostics::FileId,
    new_file: cirka_diagnostics::FileId,
) -> Option<String> {
    taken.iter().map(|&i| &old[i]).find_map(|d| {
        let at: Vec<usize> = d
            .labels
            .iter()
            .filter(|l| l.span.file == old_file)
            .map(|l| moved(l.span.start as usize, edits))
            .collect();
        new.iter()
            .find(|e| {
                e.code == d.code
                    && e.message == d.message
                    && e.primary_span()
                        .is_some_and(|s| s.file == new_file && at.contains(&(s.start as usize)))
            })
            .map(|_| {
                format!(
                    "{}: `{}` is reported again",
                    d.code.as_deref().unwrap_or("-"),
                    d.message
                )
            })
    })
}

/// The errors of the program of case `c` with the text `text` (written
/// in a work directory, compiled with the libraries in the syntax of its
/// header), and the id of its file.
fn errors_of(
    c: &cirka_testkit::Case,
    text: &str,
) -> (
    SourceMap,
    cirka_diagnostics::FileId,
    Vec<cirka_diagnostics::Diagnostic>,
) {
    let key = c.path.strip_prefix(repo_root()).unwrap_or(&c.path);
    let dir = cirka_testkit::work_dir(
        "cirkalang-suggestions",
        &key.with_extension("").display().to_string(),
    );
    let path = dir.join(c.path.file_name().unwrap());
    std::fs::write(&path, text).unwrap();
    let mut roots = vec![dir.clone()];
    roots.extend(cirka::lib_roots());
    let mut opts = cirka_driver::pipeline::Options::new("test");
    opts.tests = if c.path.parent().is_some_and(|d| d.ends_with("test")) {
        cirka_driver::pipeline::SourceTests::Check
    } else {
        cirka_driver::pipeline::SourceTests::Strip
    };
    opts.frontend_flags = c
        .header
        .get("syntax")
        .map(|s| format!("--syntax={s}"))
        .into_iter()
        .collect();
    opts.build_dir = dir.join("build");
    let mut sm = SourceMap::new();
    let errs = match cirka::compile(&mut sm, &path, &roots, &opts, "test") {
        Ok(_) => Vec::new(),
        Err(ds) => ds.into_iter().filter(|d| d.is_error()).collect(),
    };
    let name = path.display().to_string();
    let file = (0..)
        .map(cirka_diagnostics::FileId)
        .take_while(|&id| sm.get(id).is_some())
        .find(|&id| sm.file(id).name == name)
        .unwrap_or_else(|| panic!("{name} is not in the source map"));
    (sm, file, errs)
}

/// The suggestions of diagnostics are exact edits (FEAT-0306, ADR-161):
/// - the programs of tests/cirkalang/fail/fixable, every error of which
///   has edits, compile once the edits are made, round by round (the
///   next stage of the compiler reports its errors then);
/// - in every other failing case, a diagnostic whose edits are made is
///   not reported again (at one of its labels), and in the cases of the
///   v2 syntax, which are only parsed, no error is at an edit after it.
#[test]
fn cirkalang_suggestions_fix_the_errors() {
    let fail = repo_root().join("tests/cirkalang/fail");
    let fixable = discover(&fail.join("fixable"), &["cirka"]);
    assert!(!fixable.is_empty());
    run_suite("cirkalang-suggestions-fixable", &fixable, |c| {
        if let Some(why) = cirka_integration::missing_requirement(c) {
            return Outcome::Skip(why);
        }
        let mut text = c.source();
        let mut last: Option<(Vec<_>, Vec<usize>, Vec<_>, _)> = None;
        for round in 1..=5 {
            let (sm, file, errs) = errors_of(c, &text);
            if let Some((old, taken, edits, old_file)) = &last
                && let Some(e) = reported_again(old, taken, edits, &errs, *old_file, file)
            {
                return Outcome::Fail(format!("round {round}: {e} after the edits:\n{text}"));
            }
            if errs.is_empty() {
                return if round == 1 {
                    Outcome::Fail("no errors".into())
                } else {
                    Outcome::Pass
                };
            }
            if let Some(d) = errs
                .iter()
                .find(|d| !d.suggestions.iter().any(|s| s.span.file == file))
            {
                return Outcome::Fail(format!(
                    "round {round}: an error without edits in\n{text}\n{}",
                    render(d, &sm, Style::Plain)
                ));
            }
            let (edits, taken) = edits_of(&errs, file);
            text = with_edits(&text, &edits).0;
            last = Some((errs, taken, edits, file));
        }
        Outcome::Fail(format!("errors remain after 5 rounds:\n{text}"))
    });
    let syntax_v2 = discover(&fail.join("syntax-v2"), &["cirka"]);
    run_suite("cirkalang-suggestions-syntax-v2", &syntax_v2, |c| {
        let src = c.source();
        let f = cirka_diagnostics::FileId(0);
        let (_, old) = cirkalang_syntax::parse_v2(f, &src);
        let (edits, taken) = edits_of(&old, f);
        if edits.is_empty() {
            return Outcome::Pass;
        }
        let (text, filled) = with_edits(&src, &edits);
        let (_, new) = cirkalang_syntax::parse_v2(f, &text);
        if let Some(e) = reported_again(&old, &taken, &edits, &new, f, f) {
            return Outcome::Fail(format!("{e} after the edits:\n{text}"));
        }
        // An error at an edit is one that the edits made, unless it was
        // there before (a diagnostic whose edits wait for the next round).
        let before = |e: &cirka_diagnostics::Diagnostic| {
            old.iter().enumerate().any(|(i, o)| {
                !taken.contains(&i)
                    && o.code == e.code
                    && o.message == e.message
                    && o.primary_span().map(|s| moved(s.start as usize, &edits))
                        == e.primary_span().map(|s| s.start as usize)
            })
        };
        let at_edit = new.iter().find(|e| {
            e.primary_span().is_some_and(|s| {
                let (s, t) = (s.start as usize, s.end as usize);
                filled
                    .iter()
                    .any(|&(a, b)| s < b.max(a + 1) && a < t.max(s + 1))
            }) && !before(e)
        });
        match at_edit {
            Some(e) => Outcome::Fail(format!(
                "after the edits, `{}` at an edit:\n{}",
                e.message,
                render_all(&format!("{}.cirka", c.name), &text, std::slice::from_ref(e))
            )),
            None => Outcome::Pass,
        }
    });
    let mut compiled = Vec::new();
    for d in COMPILED_FAIL_DIRS {
        if d != "fixable" {
            compiled.extend(discover(&fail.join(d), &["cirka"]));
        }
    }
    run_suite("cirkalang-suggestions-compiled", &compiled, |c| {
        let src = c.source();
        let (_, old_file, old) = errors_of(c, &src);
        let (edits, taken) = edits_of(&old, old_file);
        if edits.is_empty() {
            return Outcome::Pass;
        }
        let text = with_edits(&src, &edits).0;
        let (_, new_file, new) = errors_of(c, &text);
        match reported_again(&old, &taken, &edits, &new, old_file, new_file) {
            Some(e) => Outcome::Fail(format!("{e} after the edits:\n{text}")),
            None => Outcome::Pass,
        }
    });
}

/// `cirka check --error-format=json` (FEAT-0306, ADR-161): with the exit
/// code of the run without it, every record is valid JSON with every
/// field, the summary counts the records, and the records hold all of
/// the human output (a tab, non-ASCII text, notes, helps, warnings): see
/// [`check_against_human`]. A program without errors writes the summary
/// alone, and `--time-passes` adds timing records before it. A usage
/// error is a diagnostic without labels; an unknown format is reported
/// for people. (Every diagnostic of the other tests of this file is
/// checked in the process, in `compile_cirka_with`.)
#[test]
fn cirkalang_json_diagnostics() {
    use cirka_integration::diag_json::{Value, check_against_human, check_stream, read_in};
    let (_, cirka) = cirka_integration::cli_bins();
    let root = repo_root();
    let read = read_in(&root);
    let run = |args: &[&str]| {
        let mut cmd = std::process::Command::new(cirka);
        cmd.args(args).current_dir(&root).env("NO_COLOR", "1");
        cirka_testkit::run_with_stdin(cmd, None).unwrap()
    };
    let ok = "tests/cirkalang/run/v010/forward_refs.cirka";
    let cases: [(&[&str], i32); 5] = [
        (
            &[
                "--syntax=v2",
                "tests/cirkalang/fail/resolve-v2/lowercase_type.cirka",
            ],
            1,
        ),
        (
            &["--syntax=legacy", "tests/cirkalang/fail/cap/no_cap.cirka"],
            1,
        ),
        (
            &["--syntax=v2", "tests/cirkalang/fail/syntax-v2/tabs.cirka"],
            1,
        ),
        (
            &[
                "--syntax=v2",
                "--contracts=check",
                "tests/cirkalang/contracts/requires_v2_check.cirka",
            ],
            0,
        ),
        (&["--syntax=v2", ok], 0),
    ];
    let count = |records: &[Value], k: &str| {
        records
            .last()
            .and_then(|s| s.get(k))
            .and_then(Value::uint)
            .unwrap()
    };
    for (args, code) in cases {
        let human = run(&[&["check"][..], args].concat());
        let json = run(&[&["check", "--error-format=json"][..], args].concat());
        assert_eq!(
            (human.code, json.code),
            (code, code),
            "{args:?}:\n{}{}",
            human.stderr,
            json.stderr
        );
        // Each file is read in its own syntax: the errors are its own, not
        // the one E1011 of a file read in the other syntax (FEAT-0307).
        assert!(
            !human.stderr.contains("error[E1011]"),
            "{args:?}: {}",
            human.stderr
        );
        let records = check_against_human(&json.stderr, &human.stderr, &read)
            .unwrap_or_else(|e| panic!("{args:?}: {e}\n{}", json.stderr));
        assert_eq!(count(&records, "errors") > 0, code != 0, "{args:?}");
        if args.contains(&"--contracts=check") {
            assert!(count(&records, "warnings") > 0, "{}", json.stderr);
        }
        if args.contains(&ok) {
            assert_eq!(
                json.stderr,
                "{\"type\":\"summary\",\"errors\":0,\"warnings\":0}\n"
            );
        }
    }
    // Timing records come before the summary.
    let out = run(&[
        "check",
        "--error-format=json",
        "--time-passes",
        "--syntax=v2",
        ok,
    ]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let records = check_stream(&out.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    let stages: Vec<&str> = records
        .iter()
        .filter_map(|r| r.get("stage").and_then(Value::str))
        .collect();
    assert!(stages.contains(&"frontend (total)"), "{}", out.stderr);
    assert_eq!(stages.len() + 1, records.len(), "{}", out.stderr);
    // A usage error: a diagnostic without labels, with the usage as help.
    let out = run(&["check", "--error-format=json", "--bogus", ok]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    let records = check_stream(&out.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(records.len(), 2, "{}", out.stderr);
    let d = &records[0];
    assert_eq!(
        d.get("message").and_then(Value::str),
        Some("unknown option `--bogus`")
    );
    assert_eq!(
        d.get("labels").and_then(Value::arr).map(<[_]>::len),
        Some(0)
    );
    let help = d.get("help").and_then(Value::arr).unwrap();
    assert!(
        help.len() == 1 && help[0].str().unwrap().starts_with("usage: cirka "),
        "{}",
        out.stderr
    );
    // An unknown format: for people, as without `--error-format`.
    let out = run(&["check", "--error-format=xml", ok]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(
        out.stderr.starts_with(
            "cirka: unknown error format `xml` (expected `human` or `json`)\nusage: cirka "
        ),
        "{}",
        out.stderr
    );
}

/// The shaders of the Vulkan library (`lib/cirkalang/vulkan/shaders/`,
/// FEAT-0331) and the copies that the Vulkan tests compile
/// (`<test>.<name>.comp` / `.vert` / `.frag` next to a test, which the
/// harness compiles for the test's C helper) are the same files. Every
/// copy is in the list: a file `<test>.<name>` of tests/cirkalang/run/v010
/// whose `<name>` is a shader of the library and that the list leaves out
/// fails the test.
#[test]
fn vulkan_shader_copies_match_the_library() {
    let root = repo_root();
    let originals = root.join("lib/cirkalang/vulkan/shaders");
    let tests = root.join("tests/cirkalang/run/v010");
    let copies = [
        ("matmul.comp", "vulkan_matmul.matmul.comp"),
        ("attention.comp", "vulkan_attention.attention.comp"),
        ("sprite.vert", "vulkan_sprites.sprite.vert"),
        ("sprite.frag", "vulkan_sprites.sprite.frag"),
        ("sprite.vert", "vulkan_texture.sprite.vert"),
        ("sprite.frag", "vulkan_texture.sprite.frag"),
        ("sprite.vert", "vulkan_readback.sprite.vert"),
        ("sprite.frag", "vulkan_readback.sprite.frag"),
        ("sprite.vert", "vulkan_graphics_errors.sprite.vert"),
        ("sprite.frag", "vulkan_graphics_errors.sprite.frag"),
        ("sprite.vert", "gui_headless_frames.sprite.vert"),
        ("sprite.frag", "gui_headless_frames.sprite.frag"),
        ("sprite.vert", "game_run.sprite.vert"),
        ("sprite.frag", "game_run.sprite.frag"),
        ("sprite.vert", "game_fixed_run.sprite.vert"),
        ("sprite.frag", "game_fixed_run.sprite.frag"),
        ("sprite.vert", "game_run_limit.sprite.vert"),
        ("sprite.frag", "game_run_limit.sprite.frag"),
        ("sprite.vert", "game_pixels.sprite.vert"),
        ("sprite.frag", "game_pixels.sprite.frag"),
        ("sprite.vert", "game_layers.sprite.vert"),
        ("sprite.frag", "game_layers.sprite.frag"),
        ("sprite.vert", "gui_headless_input.sprite.vert"),
        ("sprite.frag", "gui_headless_input.sprite.frag"),
        ("sprite.vert", "vulkan_wsi_errors.sprite.vert"),
        ("sprite.frag", "vulkan_wsi_errors.sprite.frag"),
        ("sprite.vert", "vulkan_wsi_headless.sprite.vert"),
        ("sprite.frag", "vulkan_wsi_headless.sprite.frag"),
        ("sprite.vert", "vulkan_wsi_resize.sprite.vert"),
        ("sprite.frag", "vulkan_wsi_resize.sprite.frag"),
        ("mesh.vert", "gui_headless_frames.mesh.vert"),
        ("mesh.frag", "gui_headless_frames.mesh.frag"),
        ("mesh.vert", "vulkan_mesh.mesh.vert"),
        ("mesh.frag", "vulkan_mesh.mesh.frag"),
        ("mesh.vert", "vulkan_graphics_errors.mesh.vert"),
        ("mesh.frag", "vulkan_graphics_errors.mesh.frag"),
    ];
    for (original, copy) in copies {
        let want = std::fs::read_to_string(originals.join(original)).unwrap();
        let got = std::fs::read_to_string(tests.join(copy)).unwrap();
        assert_eq!(
            got, want,
            "{copy} differs from lib/cirkalang/vulkan/shaders/{original}"
        );
    }
    let names = |dir: &std::path::Path| -> std::collections::BTreeSet<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    };
    let library = names(originals.as_path());
    let listed: std::collections::BTreeSet<&str> = copies.iter().map(|&(_, c)| c).collect();
    let unlisted: Vec<String> = names(tests.as_path())
        .into_iter()
        .filter(|f| {
            f.split_once('.')
                .is_some_and(|(_, shader)| library.contains(shader))
                && !listed.contains(f.as_str())
        })
        .collect();
    assert!(
        unlisted.is_empty(),
        "copies of the library's shaders that the list leaves out: {}",
        unlisted.join(", ")
    );
}

/// The SDL3 samples of tests/cirkalang/gui/ (docs/design/21-gui-input-audio.md
/// §8.1, §8.2, FEAT-0335) compile to Core, MIR and LLVM IR at -O0 and -O2,
/// without warnings, and the IR passes `opt -passes=verify`. They are not
/// linked: Linux CI has no SDL3 (the cross builds link them). So the types
/// of `Gui.Sdl`, of the samples and of the SDL3 declarations of
/// `Gui.Sdl.Sys`, with the `"&SDL_..."` addresses of the functions that run
/// on the first thread, are checked on every run.
#[test]
fn gui_sdl_programs_compile() {
    cirka_testkit::init();
    // On the compiler's stack, as the CLI runs: the SPIR-V lists of the
    // samples are long, and some passes recurse along a list.
    let failed = on_stack(cirka_testkit::COMPILER_STACK, || {
        let cfg = cirka_driver::Config::from_env();
        let dir = repo_root().join("tests/cirkalang/gui");
        let mut failed = Vec::new();
        for name in ["gui_triangle", "gui_input_echo", "gui_audio_tone"] {
            let path = dir.join(format!("{name}.cirka"));
            let (core, warnings) =
                match compile_cirka_with(&path, cirka_driver::pipeline::SourceTests::Strip, &[]) {
                    Ok(x) => x,
                    Err(e) => {
                        failed.push(format!("{name}: {e}"));
                        continue;
                    }
                };
            if !warnings.is_empty() {
                failed.push(format!("{name}: unexpected warnings:\n{warnings}"));
            }
            for level in [0u8, 2] {
                let mut opts = cirka_driver::pipeline::Options::new(name);
                opts.opt_level = level;
                opts.build_dir =
                    cirka_testkit::work_dir("gui-sdl-compile", &format!("{name}-O{level}"));
                let out =
                    match cirka_driver::pipeline::compile_core(core.clone(), name, &opts, false) {
                        Ok(o) => o,
                        Err(ds) => {
                            let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
                            failed.push(format!("{name} -O{level}: {}", msgs.join("\n")));
                            continue;
                        }
                    };
                if !out.mir.libs.iter().any(|l| l == "SDL3") {
                    failed.push(format!(
                        "{name} -O{level}: SDL3 is not among the libraries {:?}",
                        out.mir.libs
                    ));
                }
                let ll = opts.build_dir.join("out.ll");
                std::fs::write(&ll, &out.llvm).unwrap();
                if let Err(e) = cirka_driver::native::verify_ir(&cfg, &ll) {
                    failed.push(format!("{name} -O{level}: opt -passes=verify failed:\n{e}"));
                }
            }
        }
        failed
    });
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The SPIR-V words in the SDL3 samples (tests/cirkalang/gui/,
/// docs/design/21-gui-input-audio.md §8.2, FEAT-0335) are what glslc makes
/// of their shaders in tests/cirkalang/gui/shaders/, which are copies of
/// the library's. Each list stands between `-- BEGIN SPIR-V
/// shaders/<file>` and `-- END SPIR-V shaders/<file>` as `fn <name>() ->
/// List (List Int)`, six words a line, so that the samples need neither
/// glslc nor a C helper on Windows and macOS. The library module
/// `Game.Shaders` (docs/design/22-games-2d.md §4.5, FEAT-0338) holds the
/// words of the library's own sprite shaders the same way, between
/// `-- BEGIN SPIR-V lib/cirkalang/vulkan/shaders/<file>` and its `END`
/// marker, compiled from lib/cirkalang/vulkan/shaders/ itself (no copy).
/// With CIRKA_BLESS=1 the test writes the lists that differ; otherwise a
/// difference fails. Without glslc, only the copies are checked.
#[test]
fn gui_sdl_sample_shaders_match_glslc() {
    let root = repo_root();
    let gui = root.join("tests/cirkalang/gui");
    let shaders = gui.join("shaders");
    for file in ["mesh.vert", "mesh.frag"] {
        let want =
            std::fs::read_to_string(root.join("lib/cirkalang/vulkan/shaders").join(file)).unwrap();
        let got = std::fs::read_to_string(shaders.join(file)).unwrap();
        assert_eq!(
            got, want,
            "tests/cirkalang/gui/shaders/{file} differs from lib/cirkalang/vulkan/shaders/{file}"
        );
    }
    let glslc = cirka_integration::glslc();
    let runs = std::process::Command::new(&glslc)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !runs {
        // A `skipped` line: CI's Counts step forbids a skip that names
        // glslc, so there the words are always compared.
        eprintln!(
            "skipped: {glslc} (CIRKA_GLSLC) cannot run, so the SPIR-V words of the samples and \
             of Game.Shaders are not compared with its output"
        );
        return;
    }
    let work = cirka_testkit::work_dir("gui-sdl-shaders", "spirv");
    let library = root.join("lib/cirkalang/vulkan/shaders");
    let game = root.join("lib/cirkalang/game/Game");
    let mut problems = Vec::new();
    // The program that holds a list (its directory and name), the shader
    // as the markers name it, the shader's source, and the list's function.
    for (dir, sample, file, source, func) in [
        (
            &gui,
            "gui_triangle",
            "shaders/mesh.vert",
            shaders.join("mesh.vert"),
            "meshVertWords",
        ),
        (
            &gui,
            "gui_triangle",
            "shaders/mesh.frag",
            shaders.join("mesh.frag"),
            "meshFragWords",
        ),
        (
            &game,
            "Shaders",
            "lib/cirkalang/vulkan/shaders/sprite.vert",
            library.join("sprite.vert"),
            "spriteVertWords",
        ),
        (
            &game,
            "Shaders",
            "lib/cirkalang/vulkan/shaders/sprite.frag",
            library.join("sprite.frag"),
            "spriteFragWords",
        ),
    ] {
        let spv = work.join(format!("{sample}-{func}.spv"));
        let out = std::process::Command::new(&glslc)
            .args(["--target-env=vulkan1.0", "-O", "-Werror", "-o"])
            .arg(&spv)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "glslc failed on {file}:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let bytes = std::fs::read(&spv).unwrap();
        assert!(
            !bytes.is_empty() && bytes.len().is_multiple_of(4),
            "{file}: {} bytes",
            bytes.len()
        );
        let words: Vec<u64> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u64::from(u32::from_le_bytes(*c)))
            .collect();
        let path = dir.join(format!("{sample}.cirka"));
        let text = std::fs::read_to_string(&path).unwrap();
        let begin = format!("-- BEGIN SPIR-V {file}\n");
        let end = format!("-- END SPIR-V {file}\n");
        let (Some(b), Some(e)) = (text.find(&begin), text.find(&end)) else {
            problems.push(format!("{sample}.cirka: no markers for {file}"));
            continue;
        };
        let start = b + begin.len();
        if e < start {
            problems.push(format!(
                "{sample}.cirka: the markers of {file} are out of order"
            ));
            continue;
        }
        // The numbers between the markers (the function's name has none).
        let got: Vec<u64> = text[start..e]
            .split(|ch: char| !ch.is_ascii_digit())
            .filter(|w| !w.is_empty())
            .map(|w| w.parse().unwrap())
            .collect();
        if got == words {
            continue;
        }
        if cirka_testkit::bless() {
            let list = spirv_list(func, &words);
            std::fs::write(&path, format!("{}{list}{}", &text[..start], &text[e..])).unwrap();
        } else {
            problems.push(format!(
                "{sample}.cirka: the words of {file} are not glslc's ({} words, glslc makes {}); \
                 CIRKA_BLESS=1 writes them",
                got.len(),
                words.len()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `fn <name>() -> List (List Int)` of SPIR-V words, six a line, in the
/// layout of `cirka fmt` ([`gui_sdl_sample_shaders_match_glslc`]).
fn spirv_list(name: &str, words: &[u64]) -> String {
    let rows: Vec<String> = words
        .chunks(6)
        .map(|r| {
            let ws: Vec<String> = r.iter().map(|w| w.to_string()).collect();
            format!("    [{}]", ws.join(", "))
        })
        .collect();
    format!(
        "fn {name}() -> List (List Int) {{\n  [\n{}\n  ]\n}}\n",
        rows.join(",\n")
    )
}

/// `lib/cirkalang/gui/sdl/layout_check.c` and the SDL3 constants of the
/// library agree (docs/design/21-gui-input-audio.md §8.2, FEAT-0335): each
/// `CHECK(<expr>, <number>, "<Module>.<name>");` of the C file names a
/// `fn <name>() -> Int { <number> }` of that module with the same number,
/// and every constant of `Gui.Sdl.Decode` and `Gui.Sdl.Sys` and every key,
/// modifier, button, pad and axis constant of `Gui` has a `CHECK`. A name
/// on one side only fails, in both directions. The cross builds compile
/// the C file against SDL3's headers; this test needs neither SDL3 nor a
/// C compiler.
#[test]
fn gui_sdl_layout_check_matches_the_library() {
    use std::collections::{BTreeMap, BTreeSet};
    let root = repo_root().join("lib/cirkalang/gui");
    // The `fn <name>() -> Int { <number> }` lines of a module.
    let constants = |module: &str| -> BTreeMap<String, i64> {
        let path = root.join(format!("{}.cirka", module.replace('.', "/")));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let mut out = BTreeMap::new();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("fn ") else {
                continue;
            };
            let Some((name, rest)) = rest.split_once("() -> Int { ") else {
                continue;
            };
            let Some(number) = rest.strip_suffix(" }") else {
                continue;
            };
            if let Ok(n) = number.parse::<i64>() {
                let old = out.insert(name.to_string(), n);
                assert!(old.is_none(), "{module}.{name} is defined twice");
            }
        }
        out
    };
    let modules = ["Gui", "Gui.Sdl.Decode", "Gui.Sdl.Sys"];
    let defined: BTreeMap<&str, BTreeMap<String, i64>> =
        modules.iter().map(|m| (*m, constants(m))).collect();
    let c = std::fs::read_to_string(root.join("sdl/layout_check.c")).unwrap();
    assert!(
        c.contains("#define CHECK(expr, value, name) _Static_assert((expr) == (value), name)"),
        "layout_check.c does not define CHECK over _Static_assert"
    );
    let mut checked: BTreeSet<(String, String)> = BTreeSet::new();
    let mut problems = Vec::new();
    for (k, line) in c.lines().enumerate() {
        let Some(args) = line.strip_prefix("CHECK(") else {
            continue;
        };
        let at = format!("layout_check.c:{}", k + 1);
        let Some(args) = args.strip_suffix(");") else {
            problems.push(format!("{at}: a CHECK does not end with `);`"));
            continue;
        };
        // `<expr>, <number>, "<Module>.<name>"`: the expression may hold
        // commas, the last two arguments do not.
        let parts: Vec<&str> = args.rsplitn(3, ", ").collect();
        let [quoted, number, expr] = parts.as_slice() else {
            problems.push(format!("{at}: a CHECK without 3 arguments"));
            continue;
        };
        if expr.trim().is_empty() {
            problems.push(format!("{at}: a CHECK of an empty expression"));
            continue;
        }
        let Some(full) = quoted.strip_prefix('"').and_then(|q| q.strip_suffix('"')) else {
            problems.push(format!("{at}: the name {quoted} is not a string"));
            continue;
        };
        let Some((module, name)) = full.rsplit_once('.') else {
            problems.push(format!("{at}: the name {full} has no module"));
            continue;
        };
        let Ok(want) = number.trim().parse::<i64>() else {
            problems.push(format!("{at}: {number} is not a decimal number"));
            continue;
        };
        let Some(consts) = defined.get(module) else {
            problems.push(format!("{at}: {module} is not one of {modules:?}"));
            continue;
        };
        match consts.get(name) {
            None => problems.push(format!(
                "{at}: {module} has no `fn {name}() -> Int {{ ... }}` (checked: {want})"
            )),
            Some(&got) if got != want => problems.push(format!(
                "{at}: {module}.{name} is {got} in the library, {want} in layout_check.c"
            )),
            Some(_) => {}
        }
        checked.insert((module.to_string(), name.to_string()));
    }
    // Every constant has a CHECK: all of the decoder's and of `Sys`, and
    // the numbers of `Gui` that are SDL3's.
    let sdl_number = |name: &str| {
        ["key", "scan", "mod", "button", "pad", "axis"]
            .iter()
            .any(|p| {
                name.strip_prefix(*p)
                    .is_some_and(|rest| rest.starts_with(|ch: char| ch.is_ascii_uppercase()))
            })
    };
    for (module, consts) in &defined {
        for name in consts.keys() {
            let needed = *module != "Gui" || sdl_number(name);
            if needed && !checked.contains(&(module.to_string(), name.clone())) {
                problems.push(format!("{module}.{name} has no CHECK in layout_check.c"));
            }
        }
    }
    // The tables are not empty (a change of the line format would
    // otherwise pass unnoticed).
    let gui_numbers = defined["Gui"].keys().filter(|n| sdl_number(n)).count();
    assert!(gui_numbers >= 62, "only {gui_numbers} SDL3 numbers in Gui");
    assert!(
        defined["Gui.Sdl.Decode"].len() >= 40,
        "only {} constants in Gui.Sdl.Decode",
        defined["Gui.Sdl.Decode"].len()
    );
    assert!(
        !defined["Gui.Sdl.Sys"].is_empty(),
        "no constants in Gui.Sdl.Sys"
    );
    assert!(
        problems.is_empty(),
        "layout_check.c and the library disagree:\n{}",
        problems.join("\n")
    );
}

/// libssl is linked only into the programs that import `Std.Net.Tls`
/// (docs/design/20-net-http.md §12.9, FEAT-0334): a program of
/// `Std.Net.Http` alone has neither `ssl` nor `crypto` among its C
/// libraries nor `libssl` among the `NEEDED` entries of its executable,
/// and a program of `Std.Net.Tls` has both. Skipped without libssl.
#[cfg(target_os = "linux")]
#[test]
fn cirkalang_tls_link_scope() {
    cirka_testkit::init();
    let cases = discover(&repo_root().join("tests/cirkalang/run/v010"), &["cirka"]);
    let find = |stem: &str| {
        cases
            .iter()
            .find(|c| c.path.file_stem().is_some_and(|s| s == stem))
            .unwrap_or_else(|| panic!("no test {stem}"))
    };
    let plain = find("net_http_basic");
    let tls = find("net_tls_pure");
    if let Some(why) = cirka_integration::missing_requirement(tls) {
        eprintln!("cirkalang_tls_link_scope skipped: {why}");
        return;
    }
    cirka_driver::native::ensure_runtime_built().unwrap();
    let needed = |c: &cirka_testkit::Case| -> (Vec<String>, String) {
        let cfg = cirka_driver::Config::from_env();
        let (core, _) = compile_case(c, cirka_driver::pipeline::SourceTests::Strip)
            .unwrap_or_else(|e| panic!("{}: {e}", c.name));
        let libs = core.libs.clone();
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        opts.build_dir = cirka_testkit::work_dir("cirkalang-tls-link", &c.name);
        let out = cirka_driver::pipeline::compile_core(core, &c.name, &opts, false).unwrap_or_else(
            |ds| {
                let text: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
                panic!("{}: {}", c.name, text.join("\n"))
            },
        );
        let exe = opts.build_dir.join("prog");
        let nopts = cirka_driver::native::NativeOptions {
            runtime: cirka_driver::native::RuntimeKind::Debug,
            ..Default::default()
        };
        cirka_driver::native::build_mir(&cfg, &out.mir, &opts.build_dir, &exe, &nopts)
            .unwrap_or_else(|e| panic!("{}: {e}", c.name));
        let o = std::process::Command::new("readelf")
            .arg("-d")
            .arg(&exe)
            .output()
            .unwrap_or_else(|e| panic!("cannot run readelf: {e}"));
        assert!(o.status.success(), "readelf -d {} failed", exe.display());
        (libs, String::from_utf8_lossy(&o.stdout).into_owned())
    };
    // The compiler runs in-process here, so it gets the stack that the
    // compiler's own threads have (the TLS programs overflow a test thread's
    // default stack).
    let (libs, dynamic) = on_stack(cirka_testkit::COMPILER_STACK, || needed(plain));
    assert!(
        !libs.iter().any(|l| l == "ssl" || l == "crypto"),
        "net_http_basic links {libs:?}"
    );
    assert!(
        !dynamic.contains("libssl") && !dynamic.contains("libcrypto"),
        "net_http_basic needs libssl:\n{dynamic}"
    );
    let (libs, dynamic) = on_stack(cirka_testkit::COMPILER_STACK, || needed(tls));
    assert!(
        libs.iter().any(|l| l == "ssl") && libs.iter().any(|l| l == "crypto"),
        "net_tls_pure links {libs:?}"
    );
    assert!(
        dynamic.contains("libssl"),
        "net_tls_pure does not need libssl:\n{dynamic}"
    );
}

/// The programs of [`cirkalang_long_expressions`]: a shape of `n` terms
/// in the legacy and the v2 syntax.
fn long_expression(shape: &str, v2: bool, n: usize) -> String {
    let ones = |sep: &str| vec!["1"; n].join(sep);
    let (header, body, main) = match (shape, v2) {
        ("chain", false) => (
            "legacy",
            format!("f : Int\nf = {}\n", ones(" + ")),
            "printInt f",
        ),
        ("chain", true) => (
            "v2",
            format!("fn f() -> Int {{ {} }}\n", ones(" + ")),
            "printInt f",
        ),
        ("list", false) => (
            "legacy",
            format!("f : List Int\nf = [{}]\n", ones(", ")),
            "printInt (sum f)",
        ),
        ("list", true) => (
            "v2",
            format!("fn f() -> List Int {{ [{}] }}\n", ones(", ")),
            "printInt (sum f)",
        ),
        ("else_if", false) => {
            let steps: String = (0..n)
                .map(|k| format!("if x == {k} then {k} else "))
                .collect();
            (
                "legacy",
                format!("g : Int -> Int\ng x = {steps}0\n"),
                "printInt (g 5)",
            )
        }
        ("else_if", true) => {
            let steps: String = (0..n)
                .map(|k| format!("if (x == {k}) {{ {k} }} else "))
                .collect();
            (
                "v2",
                format!("fn g(x : Int) -> Int {{ {steps}{{ 0 }} }}\n"),
                "printInt (g 5)",
            )
        }
        ("parens", false) => (
            "legacy",
            format!("f : Int\nf = {}1{}\n", "(".repeat(n), ")".repeat(n)),
            "printInt f",
        ),
        ("let", false) => {
            let steps: String = (1..n)
                .map(|k| format!("let x{k} = x{} + 1 in ", k - 1))
                .collect();
            (
                "legacy",
                format!("f : Int\nf = let x0 = 1 in {steps}x{}\n", n - 1),
                "printInt f",
            )
        }
        _ => unreachable!("{shape}"),
    };
    if v2 {
        format!("-- syntax: {header}\nmodule Main;\n\n{body}\nfn main() -> IO () {{ {main} }}\n")
    } else {
        format!("-- syntax: {header}\nmodule Main\n\n{body}\nmain : IO ()\nmain = {main}\n")
    }
}

/// Long expressions compile in time about proportional to their length
/// (BUG-0069): a chain of 20,000 `+`, a list literal of 20,000 elements and
/// 2,000 `else if`, in both syntaxes, each well inside the time limit of a
/// case (they took minutes at a tenth of that length when elaboration and
/// lowering were quadratic). Deeper input than the compiler's stack allows
/// is reported once (E1010) instead of crashing the compiler: 100,000
/// parentheses in the legacy syntax (whose parser has no limit of its own,
/// unlike the v2 parser's 256 levels) and a chain of 100,000 `+`, which
/// does not nest in the source but does in the elaborated program.
#[test]
fn cirkalang_long_expressions() {
    let dir = cirka_testkit::work_dir("cirkalang-long", "src");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut too_deep = Vec::new();
    for (shape, n) in [("chain", 20_000), ("list", 20_000), ("else_if", 2_000)] {
        for v2 in [false, true] {
            let name = format!("{shape}_{}", if v2 { "v2" } else { "legacy" });
            std::fs::write(
                dir.join(format!("{name}.cirka")),
                long_expression(shape, v2, n),
            )
            .unwrap();
        }
    }
    for (shape, v2) in [("parens", false), ("chain", false), ("chain", true)] {
        let name = format!("deep_{shape}_{}", if v2 { "v2" } else { "legacy" });
        std::fs::write(
            dir.join(format!("{name}.cirka")),
            long_expression(shape, v2, 100_000),
        )
        .unwrap();
        too_deep.push(name);
    }
    let cases = discover(&dir, &["cirka"]);
    run_suite("cirkalang-long", &cases, |c| {
        let deep = too_deep.contains(&c.name);
        match (compile_cirka(&c.path), deep) {
            (Ok(_), false) => Outcome::Pass,
            (Err(e), false) => Outcome::Fail(e),
            (Ok(_), true) => Outcome::Fail("compiled; expected E1010".into()),
            (Err(e), true) => {
                if e.matches("error[").count() == 1 && e.contains("error[E1010]") {
                    Outcome::Pass
                } else {
                    Outcome::Fail(format!("expected one E1010:\n{e}"))
                }
            }
        }
    });
}

/// What compiling a long expression in a thread whose stack is only the
/// declared budget gave ([`cirkalang_passes_after_elaboration_fit_the_stack`]).
#[derive(Debug, PartialEq)]
enum StackRoom {
    /// Compiled down to MIR and LLVM IR.
    Fits,
    /// One E1010 (elaboration stopped).
    TooDeep,
}

/// Compiles the program at `path` down to MIR and LLVM IR in the current
/// thread, with the Core optimizations (`-O2`).
fn stack_room(path: &std::path::Path) -> Result<StackRoom, String> {
    let mut sm = SourceMap::new();
    let mut roots = vec![path.parent().unwrap().to_path_buf()];
    roots.extend(cirka::lib_roots());
    let mut opts = cirka_driver::pipeline::Options::new("room");
    opts.opt_level = 2;
    opts.frontend_flags
        .extend(cirka_integration::syntax_flag(path));
    opts.build_dir = cirka_testkit::work_dir("cirkalang-stack-room", "out");
    match cirka::compile(&mut sm, path, &roots, &opts, "room") {
        Ok(c) => match cirka_driver::pipeline::compile_core(c.core, "room", &opts, false) {
            Ok(out) if out.warnings.is_empty() => Ok(StackRoom::Fits),
            Ok(out) => {
                let msgs: Vec<String> = out.warnings.iter().map(|d| d.message.clone()).collect();
                Err(format!("warnings: {msgs:?}"))
            }
            Err(ds) => {
                let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
                Err(format!("the Core does not compile: {msgs:?}"))
            }
        },
        Err(ds) => {
            let errs: Vec<&cirka_diagnostics::Diagnostic> =
                ds.iter().filter(|d| d.is_error()).collect();
            if errs.len() == 1 && errs[0].code.as_deref() == Some("E1010") {
                Ok(StackRoom::TooDeep)
            } else {
                let msgs: Vec<String> = errs
                    .iter()
                    .map(|d| format!("{:?}: {}", d.code, d.message))
                    .collect();
                Err(format!("{msgs:?}"))
            }
        }
    }
}

/// Only the front end asks the stack budget (BUG-0069): the passes after
/// elaboration (the checks of totality and refinements, lowering to Core,
/// the Core and MIR passes and the LLVM IR) recurse over the same program
/// unguarded, with twice the room that the front end may use
/// (01-architecture.md §4). The Core optimizations need more than that per
/// level: for a program too deep for the compiling thread, the shared
/// driver runs them and the passes after them on a thread with a stack
/// sized for its depth, so they are not left out (no warning). In a
/// thread whose stack is just the declared budget, the longest chain of
/// `+`, list literal and chain of `else if` that elaborate (found by
/// bisection, to within 5%), and the shortest that do not, go through all
/// of them without overflowing the stack (which would abort the test).
#[test]
fn cirkalang_passes_after_elaboration_fit_the_stack() {
    const STACK: usize = 16 << 20;
    let dir = cirka_testkit::work_dir("cirkalang-stack-room", "src");
    let compile = |shape: &str, n: usize| -> StackRoom {
        let path = dir.join(format!("{shape}{n}.cirka"));
        std::fs::write(&path, long_expression(shape, false, n)).unwrap();
        let result = std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(s, || {
                    cirka_diagnostics::stack::set_budget(STACK);
                    stack_room(&path)
                })
                .unwrap()
                .join()
                .unwrap()
        });
        let _ = std::fs::remove_file(&path);
        result.unwrap_or_else(|e| panic!("{shape} of {n}:\n{e}"))
    };
    for shape in ["chain", "list", "else_if"] {
        // A short one first: the passes on the libraries fit too.
        assert_eq!(compile(shape, 1), StackRoom::Fits);
        // The largest length that fits is in [lo, hi).
        let mut lo = 1;
        let mut hi = 64;
        while compile(shape, hi) == StackRoom::Fits {
            lo = hi;
            hi *= 2;
            assert!(hi <= 1 << 20, "{shape}: no length is too deep");
        }
        while hi - lo > lo / 20 + 1 {
            let mid = lo + (hi - lo) / 2;
            match compile(shape, mid) {
                StackRoom::Fits => lo = mid,
                StackRoom::TooDeep => hi = mid,
            }
        }
        assert!(lo >= 64, "{shape}: only {lo} terms elaborate");
        eprintln!("[cirkalang-stack-room] {shape}: {lo} terms fit, {hi} are too deep");
    }
}

/// Runs `f` on a thread whose stack is just `size` bytes, declared as the
/// stack budget (as the compilers' threads declare theirs).
fn on_stack<T: Send>(size: usize, f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(size)
            .spawn_scoped(s, || {
                cirka_diagnostics::stack::set_budget(size);
                f()
            })
            .unwrap()
            .join()
            .unwrap()
    })
}

/// The Core of the legacy program of `shape` and length `n`
/// ([`long_expression`]), written to `dir` to be compiled.
fn long_core(dir: &std::path::Path, shape: &str, n: usize) -> cirka_core::Program {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join(format!("{shape}{n}.cirka"));
    std::fs::write(&path, long_expression(shape, false, n)).unwrap();
    let core = match compile_cirka(&path) {
        Ok((core, _)) => core,
        Err(e) => panic!("{shape} of {n}:\n{e}"),
    };
    let _ = std::fs::remove_file(&path);
    core
}

/// The binding of `core` that nests deepest once the driver has removed
/// what `main` does not use (its "Core cleanups").
fn deepest_used(core: &cirka_core::Program) -> cirka_core::opt::Deepest {
    let mut q = core.clone();
    cirka_core::opt::resolve_cleanups(&mut q).unwrap_or_else(|e| panic!("{}", e.message));
    cirka_core::opt::deepest(&q).expect("a binding")
}

/// Compiles `core` at `-O2` through the shared driver, which may move the
/// Core optimizations to a thread of a stack of up to `max_stack` bytes;
/// the optimized Core is dumped to `build/deep.opt.core`.
fn compile_deep(
    core: cirka_core::Program,
    build: &std::path::Path,
    max_stack: usize,
) -> cirka_driver::pipeline::Output {
    let mut opts = cirka_driver::pipeline::Options::new("deep");
    opts.opt_level = 2;
    opts.build_dir = build.to_path_buf();
    opts.max_stack = max_stack;
    opts.dumps = vec![cirka_driver::pipeline::Stage::CoreOpt];
    match cirka_driver::pipeline::compile_core(core, "deep", &opts, false) {
        Ok(out) => out,
        Err(ds) => {
            let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
            panic!("the Core does not compile: {msgs:?}")
        }
    }
}

/// A program that fits the compiling thread is optimized on it, as before
/// the shared driver could move the optimizations (BUG-0069): no bigger
/// thread, no warning, optimized.
#[test]
fn cirkalang_core_stack_normal_program_in_place() {
    let dir = cirka_testkit::work_dir("cirkalang-core-stack", "normal");
    for stack in [16 << 20, cirka_testkit::COMPILER_STACK] {
        for shape in ["chain", "else_if"] {
            let (bigger, warnings, stats) = on_stack(stack, || {
                let out = compile_deep(long_core(&dir, shape, 10), &dir.join("out"), MAX_STACK);
                (out.stack, out.warnings.len(), out.core_stats)
            });
            assert_eq!((bigger, warnings), (None, 0), "{shape}");
            let stats = stats.expect("optimized");
            assert_eq!(stats.too_deep, None, "{shape}");
            assert!(stats.iterations > 0, "{shape}: {stats:?}");
        }
    }
}

/// The Core optimizations fit the stack that the compiling thread has
/// left up to the depth at which the shared driver moves them to a bigger
/// thread (BUG-0069, `opt::STACK_PER_LEVEL`): on a thread whose stack is
/// just the declared budget (16 MiB, about 256 levels), the longest chain
/// of `+`, list literal, chain of `else if` and chain of `let` whose Core
/// nests within that depth (found by bisection) are optimized on it,
/// without a warning and without overflowing the stack (which would abort
/// the test).
#[test]
fn cirkalang_core_stack_just_under_the_limit() {
    let dir = cirka_testkit::work_dir("cirkalang-core-stack", "under");
    for shape in ["chain", "list", "else_if", "let"] {
        let (n, depth, limit, bigger, warnings, stats) = on_stack(16 << 20, || {
            // Two levels less: the driver asks one level below this frame.
            let limit = cirka_core::opt::levels_in_place().expect("a budget") - 2;
            let depth = |n: usize| deepest_used(&long_core(&dir, shape, n)).depth;
            assert!(depth(1) <= limit, "{shape}: the libraries nest too deeply");
            // The longest that fits is in [lo, hi).
            let (mut lo, mut hi) = (1, 16);
            while depth(hi) <= limit {
                lo = hi;
                hi *= 2;
            }
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if depth(mid) <= limit {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            let core = long_core(&dir, shape, lo);
            let depth = deepest_used(&core).depth;
            let out = compile_deep(core, &dir.join("out"), MAX_STACK);
            (
                lo,
                depth,
                limit,
                out.stack,
                out.warnings.len(),
                out.core_stats,
            )
        });
        assert_eq!((bigger, warnings), (None, 0), "{shape} of {n}");
        let stats = stats.expect("optimized");
        assert_eq!(stats.too_deep, None, "{shape} of {n}");
        eprintln!("[cirkalang-core-stack] {shape}: {n} nest {depth} levels (limit {limit})");
    }
}

/// A program too deep for the optimizations on the compiling thread is
/// optimized on a thread with a stack sized for its depth (BUG-0069), and
/// compiles to the same Core, MIR and LLVM IR as on a thread with a stack
/// large enough for it: a chain of 600 `+` on a thread of 16 MiB (about
/// 256 levels) and on one of the testkit's size.
#[test]
fn cirkalang_core_stack_deeper_on_a_bigger_thread() {
    let dir = cirka_testkit::work_dir("cirkalang-core-stack", "bigger");
    let compile = |stack: usize, build: &str| {
        on_stack(stack, || {
            let out = compile_deep(long_core(&dir, "chain", 600), &dir.join(build), MAX_STACK);
            let dump = dir.join(build).join("deep.opt.core");
            let core = std::fs::read_to_string(dump).unwrap();
            let stats = out.core_stats.expect("optimized");
            let mir = cirka_mir::print::print_module(&out.mir);
            let code = (without_ids(&core), mir, out.llvm);
            (out.stack, out.warnings.len(), stats.too_deep, code)
        })
    };
    let (small, warnings, too_deep, code) = compile(16 << 20, "small");
    assert!(small.is_some(), "not moved to a bigger thread");
    assert_eq!((warnings, too_deep), (0, None));
    let (big, warnings, too_deep, same) = compile(cirka_testkit::COMPILER_STACK, "big");
    assert_eq!((big, warnings, too_deep), (None, 0, None));
    assert!(code.0 == same.0, "the optimized Core differs");
    assert!(code.1 == same.1, "the MIR differs");
    assert!(code.2 == same.2, "the LLVM IR differs");
}

/// `text` without the numbers that tell apart variables of the same name
/// (`x~12`): type variables are numbered across the process.
fn without_ids(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '~' {
            while chars.next_if(|d| d.is_ascii_digit()).is_some() {}
        }
    }
    out
}

/// A program that would need a bigger stack than the driver may take
/// (`Options::max_stack`, set low here) is compiled without the Core
/// optimizations, and the driver warns of it, naming the binding and its
/// depth (BUG-0069).
#[test]
fn cirkalang_core_stack_fallback_warns() {
    let dir = cirka_testkit::work_dir("cirkalang-core-stack", "fallback");
    let (deep, bigger, warnings, stats) = on_stack(16 << 20, || {
        let core = long_core(&dir, "chain", 600);
        let deep = deepest_used(&core);
        let out = compile_deep(core, &dir.join("out"), 1 << 20);
        (deep, out.stack, out.warnings, out.core_stats)
    });
    assert_eq!(bigger, None);
    assert_eq!(stats.expect("asked for").too_deep, Some(deep.clone()));
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let w = &warnings[0];
    assert!(!w.is_error(), "{w:?}");
    for part in [
        format!("`{}`", deep.binding),
        format!("{} levels", deep.depth),
        "without the Core optimizations".to_string(),
    ] {
        assert!(w.message.contains(&part), "{part:?} in {:?}", w.message);
    }
}

/// BUG-0113: in `run/v007/string_search_paths`, the product joins around
/// `Data.String.slice` (FEAT-1009) pass the bytes of a string to
/// `cirka$bytes_find_loop` through a field of an unboxed tuple. The joint
/// analysis counts the fields of a product join that every tail passes
/// evaluated (BUG-0344's R1), so the loop's bytes `s` stay an evaluated
/// parameter: Core → MIR adds no `force` of them, and the uniqueness
/// specialization (`cirka-mir`'s `uniq.rs`) makes no `$slow` copies of
/// the loop (nor `$slow$u`).
#[test]
fn string_search_loop_keeps_its_bytes_evaluated() {
    cirka_testkit::init();
    let name = "string_search_paths";
    let path = repo_root().join("tests/cirkalang/run/v007/string_search_paths.cirka");
    let (core, _) = compile_cirka(&path).unwrap_or_else(|e| panic!("{e}"));
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.build_dir = cirka_testkit::work_dir("cirkalang-bug0113", name);
    opts.skip_llvm = true;
    let out = cirka_driver::pipeline::compile_core(core, name, &opts, false).unwrap_or_else(|ds| {
        let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
        panic!("{}", msgs.join("\n"))
    });
    let loops: Vec<&str> = out
        .mir
        .funcs
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.starts_with("cirka$bytes_find_loop"))
        .collect();
    assert!(!loops.is_empty(), "no `cirka$bytes_find_loop` in the MIR");
    assert!(
        !loops.iter().any(|n| n.contains("$slow")),
        "slow copies of the loop: {loops:?}"
    );
}
