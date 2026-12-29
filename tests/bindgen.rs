//! bindgen tests (FEAT-0048, 08-ffi.md §6).
//!
//! - tests/bindgen/gen/*.h: the declarations written for aCHC (`.hs`) and
//!   CirkaLang (`.cirka`, and `.v2.cirka` in the v2 syntax: the same
//!   declarations, FEAT-0306, formatted by `cirka fmt` as `cirka bindgen`
//!   writes them), or clang's diagnostics (`.stderr`), which the front
//!   ends accept. The arguments of `bindgen` are in the
//!   `// bindgen:` comment. A case with `// achc: <bug>` has no `.hs`:
//!   aCHC cannot read its declarations yet (the bug says why).
//! - tests/bindgen/run/<case>/<name>.h: `achc bindgen` / `cirka bindgen`
//!   write the module `<Name>` from the header, which `Main.hs` /
//!   `Main.cirka` uses; each program prints `Main.stdout` (or its own
//!   `Main.hs.stdout` / `Main.cirka.stdout`). `Main.v2.cirka` is the
//!   CirkaLang program in the v2 syntax, with the module that
//!   `cirka bindgen --syntax=v2` writes: it prints what `Main.cirka`
//!   prints (FEAT-0306). A `<name>.c`
//!   next to the header is a C library linked with the program, as are
//!   the `--link=` libraries. With `CIRKA_GHC`, GHC runs `Main.hs` too
//!   (not with `--extern`, whose extern block is aCHC's, FEAT-0130).
//! - Whole system headers (`math.h`, `vulkan_core.h`) are converted to
//!   both languages, CirkaLang in both syntaxes.
//!
//! A case with `// requires: <header>` is skipped when that header cannot
//! be included: the Vulkan headers are in the Docker image, and
//! scripts/ci.sh requires them there.

use cirka_bindgen::model::Def;
use cirka_bindgen::{Env, Lang, Syntax};
use cirka_testkit::{Case, Outcome, check_expect, discover, repo_root, run_suite};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The arguments of `bindgen` for the header of a case: its `bindgen:`
/// comment, then the header.
fn bindgen_args(c: &Case) -> Vec<String> {
    let mut args: Vec<String> = c
        .header
        .get("bindgen")
        .unwrap_or_default()
        .split_whitespace()
        .map(String::from)
        .collect();
    args.push(c.path.display().to_string());
    args
}

/// Whether `#include <header>` compiles with the configured clang.
fn includable(cfg: &cirka_driver::Config, header: &str) -> bool {
    let child = Command::new(&cfg.clang)
        .args(["-fsyntax-only", "-x", "c", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "#include <{header}>");
    }
    child.wait().is_ok_and(|s| s.success())
}

/// Why the case cannot run here (`requires:` a header that is missing).
fn missing_requirement(cfg: &cirka_driver::Config, c: &Case) -> Option<String> {
    let h = c.header.get("requires")?;
    (!includable(cfg, h)).then(|| format!("<{h}> is not installed"))
}

/// The gen cases whose CirkaLang names differ between the syntaxes: the
/// v2 output avoids more words (08-ffi.md §6).
const NAMES_DIFFER: &[&str] = &["keywords"];

/// `opts` writing CirkaLang in `syntax`.
fn in_syntax(opts: &cirka_bindgen::Options, syntax: Syntax) -> cirka_bindgen::Options {
    cirka_bindgen::Options {
        syntax,
        ..opts.clone()
    }
}

/// tests/bindgen/gen/*.h: the output for both languages (CirkaLang in both
/// syntaxes), or the errors.
#[test]
fn bindgen_golden() {
    cirka_testkit::init();
    let env = Env::from_env();
    let root = format!("{}/", repo_root().display());
    let cases = discover(&repo_root().join("tests/bindgen/gen"), &["h"]);
    assert!(!cases.is_empty());
    run_suite("bindgen-gen", &cases, |c| {
        let a = match cirka_bindgen::cli::parse_args(&bindgen_args(c)) {
            Ok(a) => a,
            Err(e) => return Outcome::Fail(e),
        };
        let source = c.path.file_name().unwrap().to_string_lossy();
        // The Haskell of a case that names a bug in `achc:` is neither
        // written nor checked.
        let with_hs = c.header.get("achc").is_none();
        let (hs, cirka, cirka_v2, stderr) = match cirka_bindgen::generate(&env, &a.opts) {
            Ok(h) => {
                let cirka_in =
                    |s| cirka_bindgen::print(&h, &in_syntax(&a.opts, s), Lang::Cirka, &source);
                (
                    if with_hs {
                        cirka_bindgen::print(&h, &a.opts, Lang::Haskell, &source)
                    } else {
                        String::new()
                    },
                    cirka_in(Syntax::Legacy),
                    cirka_in(Syntax::V2),
                    String::new(),
                )
            }
            Err(es) => (
                String::new(),
                String::new(),
                String::new(),
                es.iter()
                    .map(|e| format!("{}\n", e.replace(&root, "")))
                    .collect(),
            ),
        };
        // `cirka bindgen` writes the v2 syntax formatted by `cirka fmt`
        // (open item 32 of 12-cirkalang.md §9.1).
        let cirka_v2 = if cirka_v2.is_empty() {
            cirka_v2
        } else {
            match cirka::format_bindgen_v2(&cirka_v2) {
                Ok(t) => t,
                Err(e) => return Outcome::Fail(format!("the v2 output cannot be formatted: {e}")),
            }
        };
        if !hs.is_empty()
            && let Err(e) = achc_accepts(c, a.opts.module.as_deref().unwrap_or("Bindings"), &hs)
        {
            return Outcome::Fail(e);
        }
        if !cirka.is_empty()
            && let Err(e) = cirka_accepts(c, &cirka)
        {
            return Outcome::Fail(e);
        }
        if !cirka_v2.is_empty() {
            if let Err(e) = cirka_accepts_v2(c, &cirka_v2) {
                return Outcome::Fail(format!("the v2 output:\n{e}"));
            }
            if !NAMES_DIFFER.contains(&c.name.as_str())
                && let Err(e) = same_declarations(&cirka, &cirka_v2)
            {
                return Outcome::Fail(e);
            }
        }
        for (ext, text) in [
            ("hs", hs),
            ("cirka", cirka),
            ("v2.cirka", cirka_v2),
            ("stderr", stderr),
        ] {
            if let Err(e) = check_expect(&c.sibling(ext), &text) {
                return Outcome::Fail(e);
            }
        }
        Outcome::Pass
    });
}

/// A header with every kind of 8-byte integer (FEAT-1049, 08-ffi.md §7.5).
const INT64_H: &str = "#include <stddef.h>\n#include <stdint.h>\n\
typedef uint64_t VkDeviceSize;\n\
struct wide {\n    long l;\n    unsigned long ul;\n    long long ll;\n    unsigned long long ull;\n    \
int64_t i64;\n    uint64_t u64;\n    intptr_t ip;\n    uintptr_t up;\n    VkDeviceSize size;\n    \
size_t sz;\n};\n\
long f_long(long a, unsigned long b);\n\
long long f_llong(long long a, unsigned long long b);\n\
int64_t f_i64(int64_t a, uint64_t b, intptr_t c, uintptr_t d, VkDeviceSize e);\n";

/// The 8-byte integers of a real header (FEAT-1049, 08-ffi.md §7.5): C
/// `long` and `unsigned long` are `CLong` and `CULong`; `long long`,
/// `int64_t`, `uint64_t`, `intptr_t`, `uintptr_t` and a typedef of
/// `uint64_t` (`VkDeviceSize`), which are 64 bits on Windows too, are
/// `CLLong` and `CULLong`, as fields and as parameters and results;
/// `size_t` stays `CSize`. The output says so in its first lines.
#[test]
fn bindgen_64_bit_integers() {
    cirka_testkit::init();
    let env = Env::from_env();
    let work = cirka_testkit::work_dir("bindgen-int64", "header");
    let header = work.join("int64.h");
    std::fs::write(&header, INT64_H).unwrap();
    let opts = cirka_bindgen::Options {
        header,
        files: Some(cirka_bindgen::model::Globs::parse("*/int64.h")),
        syntax: Syntax::V2,
        ..Default::default()
    };
    let h = cirka_bindgen::generate(&env, &opts).unwrap_or_else(|es| panic!("{}", es.join("\n")));
    let printed = cirka_bindgen::print(&h, &opts, Lang::Cirka, "int64.h");
    let out = cirka::format_bindgen_v2(&printed).unwrap_or_else(|e| panic!("{e}\n{printed}"));
    for line in [
        "-- 64-bit integers are `CLLong` and `CULLong`, C `long` is `CLong` (08-ffi.md §7.5).",
        "  type VkDeviceSize = CULLong;",
        "    l : CLong;",
        "    ul : CULong;",
        "    ll : CLLong;",
        "    ull : CULLong;",
        "    i64 : CLLong;",
        "    u64 : CULLong;",
        "    ip : CLLong;",
        "    up : CULLong;",
        "    size : VkDeviceSize;",
        "    sz : CSize;",
        "  fn f_long(a : CLong, b : CULong) -> IO CLong;",
        "  fn f_llong(a : CLLong, b : CULLong) -> IO CLLong;",
        "  fn f_i64(a : CLLong, b : CULLong, c : CLLong, d : CULLong, e : VkDeviceSize) -> IO CLLong;",
    ] {
        assert!(out.lines().any(|l| l == line), "no `{line}` in:\n{out}");
    }
}

/// The v2 output of bindgen is in the canonical form (FEAT-0306; `cirka
/// bindgen` formats it, open item 32 of 12-cirkalang.md §9.1): the
/// formatter leaves the goldens tests/bindgen/gen/*.v2.cirka as they are.
#[test]
fn bindgen_v2_output_is_formatted() {
    let cases: Vec<Case> = discover(&repo_root().join("tests/bindgen/gen"), &["cirka"])
        .into_iter()
        .filter(|c| c.name.ends_with(".v2"))
        .collect();
    assert!(!cases.is_empty());
    run_suite("bindgen-v2-formatted", &cases, |c| {
        let src = c.source();
        match cirkalang_fmt::format_v2(cirka_diagnostics::FileId(0), &src) {
            Ok(out) if out == src => Outcome::Pass,
            Ok(out) => Outcome::Fail(format!(
                "the formatter changes it:\n{}",
                cirka_testkit::line_diff(&src, &out)
            )),
            Err(e) => Outcome::Fail(format!("{:?}", e.into_diagnostics())),
        }
    });
}

/// What `cirka bindgen --syntax=v2` writes is the `.v2.cirka` golden of
/// each gen case: the declarations in the canonical form of `cirka fmt`
/// (open item 32 of 12-cirkalang.md §9.1), which `cirka fmt --check`
/// passes, without a warning. The command formats what bindgen prints: in
/// wide.h, whose lines are too wide, the printed text is not the golden.
#[test]
fn bindgen_v2_output_passes_fmt_check() {
    cirka_testkit::init();
    let (_, cirka) = cirka_integration::cli_bins();
    let cfg = cirka_driver::Config::from_env();
    let env = Env::from_env();
    let gen_dir = repo_root().join("tests/bindgen/gen");
    let work = cirka_testkit::work_dir("bindgen-v2-fmt", "check");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let (mut checked, mut reformatted) = (Vec::new(), Vec::new());
    for c in discover(&gen_dir, &["h"]) {
        let Ok(golden) = std::fs::read_to_string(c.sibling("v2.cirka")) else {
            continue;
        };
        if missing_requirement(&cfg, &c).is_some() {
            continue;
        }
        // The header relative to gen/, as the goldens name it.
        let source = c.path.file_name().unwrap().to_string_lossy().to_string();
        let out = work.join(format!("{}.cirka", c.name));
        let mut args: Vec<String> = ["bindgen", "--syntax=v2", "-o"]
            .map(String::from)
            .into_iter()
            .chain([out.display().to_string()])
            .collect();
        let mut header = bindgen_args(&c);
        header.pop();
        args.extend(header);
        args.push(source.clone());
        let r = run(cirka, &args, &gen_dir);
        assert_eq!(r.code, 0, "{}: {}", c.name, r.stderr);
        assert!(r.stderr.is_empty(), "{}: {}", c.name, r.stderr);
        let written = std::fs::read_to_string(&out).unwrap();
        assert!(
            written == golden,
            "{}: `cirka bindgen --syntax=v2` does not write {}.v2.cirka:\n{}",
            c.name,
            c.name,
            cirka_testkit::line_diff(&golden, &written)
        );
        let fmt = ["fmt", "--check", "--syntax=v2"]
            .map(String::from)
            .into_iter()
            .chain([out.display().to_string()])
            .collect::<Vec<_>>();
        let r = run(cirka, &fmt, &work);
        assert_eq!(r.code, 0, "{}: {}{}", c.name, r.stdout, r.stderr);
        // What bindgen prints, which the command formats.
        let a = cirka_bindgen::cli::parse_args(&bindgen_args(&c)).unwrap();
        let h = cirka_bindgen::generate(&env, &a.opts).unwrap();
        let printed =
            cirka_bindgen::print(&h, &in_syntax(&a.opts, Syntax::V2), Lang::Cirka, &source);
        if printed != golden {
            reformatted.push(c.name.clone());
        }
        checked.push(c.name.clone());
    }
    assert!(checked.len() >= 5, "{checked:?}");
    assert!(
        reformatted.iter().any(|n| n == "wide"),
        "the command formats nothing that bindgen prints: {reformatted:?}"
    );
}

/// The legacy and the v2 outputs of bindgen parse, without errors, to the
/// same AST (but for the source positions, `print::structure`): the v2
/// output declares the same names with the same types (FEAT-0306).
fn same_declarations(legacy: &str, v2: &str) -> Result<(), String> {
    same_declarations_by(legacy, v2, cirkalang_syntax::print::structure)
}

/// [`same_declarations`], comparing the ASTs as `dump` writes them. The
/// whole AST (`print::structure`) of the 20,000 lines of vulkan_core.h
/// took 17 s on the host: its declarations (`print::print_module`, which
/// writes every name, type, symbol, `...` and field of an extern block)
/// are compared instead.
fn same_declarations_by(
    legacy: &str,
    v2: &str,
    dump: fn(&cirkalang_syntax::ast::Module) -> String,
) -> Result<(), String> {
    use cirka_diagnostics::FileId;
    let parse = |what: &str, (m, errs): (cirkalang_syntax::ast::Module, Vec<_>)| {
        if errs.is_empty() {
            Ok(dump(&m))
        } else {
            Err(format!("the {what} output does not parse: {errs:?}"))
        }
    };
    let old = parse("legacy", cirkalang_syntax::parse(FileId(0), legacy))?;
    let new = parse("v2", cirkalang_syntax::parse_v2(FileId(0), v2))?;
    if old == new {
        Ok(())
    } else {
        Err(format!(
            "the v2 output declares something else than the legacy one:\n{}",
            cirka_testkit::line_diff(&old, &new)
        ))
    }
}

/// A file of tests/bindgen/gen.
fn gen_file(name: &str) -> String {
    std::fs::read_to_string(repo_root().join("tests/bindgen/gen").join(name)).unwrap()
}

/// `BIN bindgen FLAGS ARGS extern.h` in tests/bindgen/gen, with the
/// arguments `ARGS` of the gen case extern.h and the header relative to
/// the directory (as its goldens name it), in this environment and `env`.
fn bindgen_extern_h(bin: &Path, flags: &[&str], env: &[(&str, &str)]) -> cirka_testkit::RunOutput {
    let header = cirka_testkit::Header::parse(&gen_file("extern.h"));
    let mut cmd = Command::new(bin);
    cmd.arg("bindgen")
        .args(flags)
        .args(header.get("bindgen").unwrap().split_whitespace())
        .arg("extern.h")
        .current_dir(repo_root().join("tests/bindgen/gen"))
        .envs(env.iter().copied());
    cirka_testkit::run_with_stdin(cmd, None).unwrap()
}

/// `cirka bindgen` writes the syntax of `--syntax=`, else the compiler's
/// default; an unknown syntax, and any `--syntax=` given to `achc
/// bindgen`, are usage errors (FEAT-0306).
#[test]
fn bindgen_cli_syntax() {
    cirka_testkit::init();
    let (achc, cirka) = cirka_integration::cli_bins();
    let golden = gen_file;
    let bindgen = |bin: &Path, syntax: &[&str]| bindgen_extern_h(bin, syntax, &[]);
    let default = match cirkalang_syntax::Syntax::DEFAULT {
        cirkalang_syntax::Syntax::Legacy => "extern.cirka",
        cirkalang_syntax::Syntax::V2 => "extern.v2.cirka",
    };
    for (syntax, expected) in [
        (&["--syntax=v2"][..], "extern.v2.cirka"),
        (&["--syntax=legacy"][..], "extern.cirka"),
        (&[][..], default),
    ] {
        let out = bindgen(cirka, syntax);
        assert_eq!(out.code, 0, "{syntax:?}: {}", out.stderr);
        // Without a warning: only the v2 syntax is formatted (open item 32
        // of 12-cirkalang.md §9.1), and it formats.
        assert!(out.stderr.is_empty(), "{syntax:?}: {}", out.stderr);
        assert!(
            out.stdout == golden(expected),
            "{syntax:?} does not write {expected}:\n{}",
            cirka_testkit::line_diff(&golden(expected), &out.stdout)
        );
    }
    let out = bindgen(cirka, &["--syntax=bogus"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    for part in [
        "cirka bindgen: unknown syntax mode in `--syntax=bogus`",
        "usage: cirka bindgen",
        "--syntax=legacy|v2",
    ] {
        assert!(out.stderr.contains(part), "{part} in\n{}", out.stderr);
    }
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    // aCHC rejects every `--syntax=` alike, without suggesting one.
    for syntax in ["--syntax=v2", "--syntax=bogus"] {
        let out = bindgen(achc, &[syntax]);
        assert_eq!(out.code, 2, "{syntax}: {}", out.stderr);
        for part in [
            "achc bindgen: `--syntax` is an option of `cirka bindgen`",
            "usage: achc bindgen",
        ] {
            assert!(out.stderr.contains(part), "{part} in\n{}", out.stderr);
        }
        assert!(
            !out.stderr.contains("unknown syntax mode"),
            "{syntax}: {}",
            out.stderr
        );
    }
}

/// `bindgen --error-format=json` (FEAT-0306, ADR-161): clang's errors are
/// records with a label at their place in the header, an error without a
/// place (a file that cannot be read) has no label, and the summary
/// counts them (no record says that nothing was written); usage errors,
/// such as `--syntax=` given to `achc bindgen`, are records too. Without
/// the flag, the output is as before.
#[test]
fn bindgen_json_errors() {
    use cirka_integration::diag_json::{Value, check_positions, check_stream, read_in};
    cirka_testkit::init();
    let (achc, cirka) = cirka_integration::cli_bins();
    let work = cirka_testkit::work_dir("bindgen-json", "bad");
    std::fs::write(work.join("bad.h"), "int x;\n/* \u{3042} */ foo y;\n").unwrap();
    let run = |bin: &Path, args: &[&str]| {
        let mut cmd = Command::new(bin);
        cmd.arg("bindgen").args(args).current_dir(&work);
        cirka_testkit::run_with_stdin(cmd, None).unwrap()
    };
    let human = run(cirka, &["bad.h"]);
    assert_eq!(human.code, 1, "{}", human.stderr);
    assert!(
        human.stderr.contains("bad.h:2:")
            && human
                .stderr
                .ends_with("cirka bindgen: no declarations written\n"),
        "{}",
        human.stderr
    );
    let json = run(cirka, &["--error-format=json", "bad.h"]);
    assert_eq!(json.code, 1, "{}", json.stderr);
    let records = check_stream(&json.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    check_positions(&records, &read_in(&work)).unwrap_or_else(|e| panic!("{e}"));
    let d = &records[0];
    assert_eq!(
        d.get("message").and_then(Value::str),
        Some("unknown type name 'foo'"),
        "{}",
        json.stderr
    );
    let label = &d.get("labels").and_then(Value::arr).unwrap()[0];
    // `foo` is at column 9: `あ` is one character (clang counts 3 bytes).
    let at = |k: &str| label.get(k).and_then(Value::uint);
    assert_eq!(
        (at("line"), at("col"), at("byte_start")),
        (Some(2), Some(9), Some(17)),
        "{}",
        json.stderr
    );
    assert!(!json.stderr.contains("no declarations written"));
    let json = run(cirka, &["--error-format=json", "missing.h"]);
    assert_eq!(json.code, 1, "{}", json.stderr);
    let records = check_stream(&json.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(records.len(), 2, "{}", json.stderr);
    assert!(
        records[0]
            .get("message")
            .and_then(Value::str)
            .is_some_and(|m| m.starts_with("cannot read")),
        "{}",
        json.stderr
    );
    // Usage errors.
    for (bin, args, message) in [
        (
            achc,
            &["--error-format=json", "--syntax=v2", "bad.h"][..],
            "`--syntax` is an option of `cirka bindgen`",
        ),
        (
            cirka,
            &["--error-format=json", "--syntax=bogus", "bad.h"][..],
            "unknown syntax mode in `--syntax=bogus`",
        ),
    ] {
        let out = run(bin, args);
        assert_eq!(out.code, 2, "{}", out.stderr);
        let records = check_stream(&out.stderr, false).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(records.len(), 2, "{}", out.stderr);
        assert!(
            records[0]
                .get("message")
                .and_then(Value::str)
                .is_some_and(|m| m.starts_with(message)),
            "{}",
            out.stderr
        );
    }
    let out = run(cirka, &["--error-format=xml", "bad.h"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(
        out.stderr.starts_with(
            "cirka bindgen: unknown error format `xml` (expected `human` or `json`)\n"
        ),
        "{}",
        out.stderr
    );
}

/// Without `CIRKA_LIBCLANG`, bindgen also tries the libclang of the LLVM
/// of `CIRKA_CLANG` when `CIRKA_LLVM_VERSION` names an LLVM that is not
/// installed (BUG-0086: on a host with LLVM 18 and `CIRKA_CLANG=clang`,
/// the version 23 of .env.sample made every bindgen test fail with
/// "cannot load libclang").
#[test]
fn bindgen_finds_the_libclang_of_cirka_clang() {
    cirka_testkit::init();
    let (_, cirka) = cirka_integration::cli_bins();
    let env = [("CIRKA_LLVM_VERSION", "0"), ("CIRKA_LIBCLANG", "")];
    let out = bindgen_extern_h(cirka, &["--syntax=legacy"], &env);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout == gen_file("extern.cirka"),
        "{}",
        cirka_testkit::line_diff(&gen_file("extern.cirka"), &out.stdout)
    );
}

/// [`same_declarations`] tells a v2 module that declares the same as a
/// legacy one from one that does not, and from one that does not parse,
/// with either dump of the AST.
#[test]
fn same_declarations_compares_the_asts() {
    use cirkalang_syntax::print::{print_module, structure};
    let legacy = "import Foreign\n\nextern \"C\" where\n  f : (x : CInt) -> IO CInt\n\n  \
                  struct S where\n    a : CInt\n";
    let v2 = |decl: &str, field: &str| {
        format!(
            "import Foreign;\n\nextern \"C\" {{\n  {decl}\n\n  struct S {{\n    {field}\n  }}\n}}\n"
        )
    };
    let dumps = [structure, print_module];
    for dump in dumps {
        assert_eq!(
            same_declarations_by(legacy, &v2("fn f(x : CInt) -> IO CInt;", "a : CInt;"), dump),
            Ok(())
        );
    }
    for (decl, field) in [
        ("fn g(x : CInt) -> IO CInt;", "a : CInt;"),
        ("fn f(y : CInt) -> IO CInt;", "a : CInt;"),
        ("fn f(x : CInt) -> CInt;", "a : CInt;"),
        ("fn f(x : CInt) -> IO CInt = \"g\";", "a : CInt;"),
        ("fn f(x : CInt, ...) -> IO CInt;", "a : CInt;"),
        ("fn f(x : CInt) -> IO CInt;", "a_ : CInt;"),
        ("fn f(x : CInt) -> IO CInt;", "a : CUInt;"),
    ] {
        for dump in dumps {
            assert!(
                same_declarations_by(legacy, &v2(decl, field), dump).is_err(),
                "{decl} {field}"
            );
        }
    }
    let e = same_declarations(
        legacy,
        &v2("fn f(x : CInt) -> IO CInt {- no -};", "a : CInt;"),
    )
    .unwrap_err();
    assert!(e.contains("the v2 output does not parse"), "{e}");
}

/// The CirkaLang printer never writes a keyword of the lexer as a name
/// (BUG-0084: `deriving` and `decreasing` were missing from its words):
/// a field or parameter of that name takes a `_`, a function is skipped.
/// The v2 output avoids every keyword of the v2 syntax (FEAT-0306), the
/// legacy output those of both syntaxes.
#[test]
fn bindgen_reserves_every_keyword() {
    use cirka_bindgen::print_cirka::reserved_word;
    use cirkalang_syntax::lexer::Kw;
    for &k in Kw::ALL {
        let w = k.name();
        assert!(
            reserved_word(w, Syntax::V2),
            "`{w}` is a keyword of the v2 syntax"
        );
        if Kw::from_str_v2(w).is_none() {
            assert!(
                reserved_word(w, Syntax::Legacy),
                "`{w}` is a keyword of both syntaxes"
            );
        }
    }
    // The contextual words of v2 that start a declaration, and `property`.
    for w in ["test", "tests", "property"] {
        assert!(reserved_word(w, Syntax::V2), "{w}");
        assert!(!reserved_word(w, Syntax::Legacy), "{w}");
    }
}

/// The aCHC front end accepts the module `text` (imported by a `Main`).
fn achc_accepts(c: &Case, module: &str, text: &str) -> Result<(), String> {
    let work = cirka_testkit::work_dir("bindgen-gen", &c.name);
    let main = work.join("Main.hs");
    std::fs::write(work.join(format!("{module}.hs")), text).map_err(|e| e.to_string())?;
    std::fs::write(
        &main,
        format!("import {module} ()\n\nmain :: IO ()\nmain = return ()\n"),
    )
    .map_err(|e| e.to_string())?;
    let mut sm = cirka_diagnostics::SourceMap::new();
    let opts = cirka_driver::pipeline::Options::new(&c.name);
    let roots = vec![work.clone(), achc::lib_dir()];
    achc::compile(&mut sm, &main, &roots, &opts, "test")
        .map(|_| ())
        .map_err(|ds| {
            ds.iter()
                .map(|d| cirka_diagnostics::render(d, &sm, cirka_diagnostics::Style::Plain))
                .collect()
        })
}

/// The CirkaLang front end accepts the module `text` (spec-v0.0.6.md §1),
/// the legacy output, imported by a `Main` in the legacy syntax.
/// Everything the declarations expand to is checked, used or not
/// (`--extern-items=all`, §1.10).
fn cirka_accepts(c: &Case, text: &str) -> Result<(), String> {
    cirka_compiles(
        "bindgen-gen",
        &c.name,
        text,
        "module Main\n\nimport Bindings as B\n\nmain : IO ()\nmain = pure ()\n",
        &["--extern-items=all", "--syntax=legacy"],
        2,
    )
}

/// [`cirka_accepts`] for the v2 output, with a `Main` in the v2 syntax.
fn cirka_accepts_v2(c: &Case, text: &str) -> Result<(), String> {
    cirka_compiles(
        "bindgen-gen",
        &format!("{}-v2", c.name),
        text,
        "module Main;\n\nimport Bindings as B;\n\nfn main() -> IO () { pure () }\n",
        &["--extern-items=all", "--syntax=v2"],
        2,
    )
}

/// `cirka` compiles `main` (a module `Main`) with the module `Bindings` =
/// `text` to LLVM IR, optimizing the Core at `opt_level` (0: what
/// `cirka check` does).
fn cirka_compiles(
    suite: &str,
    name: &str,
    text: &str,
    main: &str,
    flags: &[&str],
    opt_level: u8,
) -> Result<(), String> {
    let work = cirka_testkit::work_dir(suite, name);
    let main_path = work.join("Main.cirka");
    std::fs::write(work.join("Bindings.cirka"), text).map_err(|e| e.to_string())?;
    std::fs::write(&main_path, main).map_err(|e| e.to_string())?;
    let mut sm = cirka_diagnostics::SourceMap::new();
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.frontend_flags = flags.iter().map(|f| f.to_string()).collect();
    opts.opt_level = opt_level;
    if opt_level == 0 {
        opts.tests = cirka_driver::pipeline::SourceTests::Check;
    }
    let mut roots = vec![work.clone()];
    roots.extend(cirka::lib_roots());
    cirka::compile(&mut sm, &main_path, &roots, &opts, "test")
        .map(|_| ())
        .map_err(|ds| {
            ds.iter()
                .map(|d| cirka_diagnostics::render(d, &sm, cirka_diagnostics::Style::Plain))
                .collect()
        })
}

/// A program using structs (nested, and one of 106 fields), enums,
/// constants and a function of the whole `vulkan_core.h` (FEAT-0255).
const VULKAN_MAIN: &str = r#"module Main

import Foreign
import Bindings

main : IO ()
main = do
  print (VK_API_VERSION_1_0, VK_STRUCTURE_TYPE_APPLICATION_INFO, VK_SUCCESS)
  print (sizeOf (nullPtr : Ptr VkPhysicalDeviceProperties))
  (r, v) <- alloca (\p => do
    r <- vkEnumerateInstanceVersion p
    v <- peek p
    pure (r, v))
  print (r == VK_SUCCESS, v)
  withCString "app" (\name => do
    let app = MkVkApplicationInfo VK_STRUCTURE_TYPE_APPLICATION_INFO nullPtr name 1 nullPtr 0 VK_API_VERSION_1_0
    withValue app (\p => do
      app2 <- peek p
      print (app2 == app)))
  withValue zeroed (\p => do
    props <- peek p
    print (VkPhysicalDeviceLimits.maxComputeSharedMemorySize (VkPhysicalDeviceProperties.limits props))
    print (VkPhysicalDeviceProperties.deviceType props == VK_PHYSICAL_DEVICE_TYPE_CPU))
"#;

/// [`VULKAN_MAIN`] in the v2 syntax (FEAT-0306).
const VULKAN_MAIN_V2: &str = r#"module Main;

import Foreign;
import Bindings;

fn main() -> IO () do {
  print (VK_API_VERSION_1_0, VK_STRUCTURE_TYPE_APPLICATION_INFO, VK_SUCCESS);
  print (sizeOf (nullPtr : Ptr VkPhysicalDeviceProperties));
  (r, v) <- alloca (\p => do {
    r <- vkEnumerateInstanceVersion p;
    v <- peek p;
    pure (r, v)
  });
  print (r == VK_SUCCESS, v);
  withCString "app" (\name => do {
    let app = MkVkApplicationInfo VK_STRUCTURE_TYPE_APPLICATION_INFO nullPtr name 1 nullPtr 0 VK_API_VERSION_1_0;
    withValue app (\p => do {
      app2 <- peek p;
      print (app2 == app)
    })
  });
  withValue zeroed (\p => do {
    props <- peek p;
    print (VkPhysicalDeviceLimits.maxComputeSharedMemorySize (VkPhysicalDeviceProperties.limits props));
    print (VkPhysicalDeviceProperties.deviceType props == VK_PHYSICAL_DEVICE_TYPE_CPU)
  })
}
"#;

fn run(bin: &Path, args: &[String], cwd: &Path) -> cirka_testkit::RunOutput {
    let mut cmd = Command::new(bin);
    cmd.args(args).current_dir(cwd).env("CIRKA_LEAK_CHECK", "1");
    cirka_testkit::run_with_stdin(cmd, None).unwrap()
}

/// `Name` for the header `name.h`.
fn module_name(header: &Path) -> String {
    let stem = header.file_stem().unwrap().to_string_lossy();
    let mut c = stem.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

/// A program of a run case: who runs it, the file, its extension and the
/// flags of `bindgen` and `run` (the syntax).
struct Program<'a> {
    tool: &'a str,
    bin: &'a Path,
    file: &'a str,
    ext: &'a str,
    flags: &'a [&'a str],
}

/// Generates the module of a run case with `TOOL bindgen` into `work`
/// next to a copy of the program (`Main.<ext>`), and runs the program at
/// -O0 and -O2.
fn run_with(
    p: &Program,
    c: &Case,
    work: &Path,
    link: &[String],
    expected: &str,
) -> Result<(), String> {
    let Program {
        tool,
        bin,
        file,
        ext,
        flags,
    } = *p;
    let flags = flags.iter().map(|f| f.to_string());
    let dir = c.path.parent().unwrap();
    let main = dir.join(file);
    let module = work.join(format!("{}.{ext}", module_name(&c.path)));
    let mut args = vec!["bindgen".to_string()];
    args.extend(flags.clone());
    args.extend(bindgen_args(c));
    args.extend(["-o".to_string(), module.display().to_string()]);
    let out = run(bin, &args, work);
    if out.code != 0 {
        return Err(format!("{tool} bindgen: exit {}\n{}", out.code, out.stderr));
    }
    let program = work.join(format!("Main.{ext}"));
    std::fs::copy(&main, &program).map_err(|e| format!("cannot copy {}: {e}", main.display()))?;
    for (o, rt) in [("-O0", "--runtime=debug"), ("-O2", "--runtime=release")] {
        let mut args = vec![
            "run".to_string(),
            o.to_string(),
            rt.to_string(),
            format!("--build-dir={}", work.join(format!("build{o}")).display()),
        ];
        args.extend(flags.clone());
        args.extend(link.iter().cloned());
        args.push(program.display().to_string());
        let out = run(bin, &args, work);
        if out.stdout != expected || out.code != 0 {
            return Err(format!(
                "{tool} {o}: exit {}\n{}\n{}",
                out.code,
                cirka_testkit::line_diff(expected, &out.stdout),
                out.stderr
            ));
        }
        if out.stderr.contains("leaked") {
            return Err(format!("{tool} {o}: {}", out.stderr));
        }
    }
    Ok(())
}

/// tests/bindgen/run/<case>/: programs using generated modules, with
/// both CLIs (and GHC).
#[test]
fn bindgen_run() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (achc, cirka) = cirka_integration::cli_bins();
    let cases = discover(&repo_root().join("tests/bindgen/run"), &["h"]);
    assert!(!cases.is_empty());
    cirka_testkit::announce_ghc_comparisons("bindgen-run");
    let compared = std::sync::atomic::AtomicUsize::new(0);
    let case = |c: &Case| -> Outcome {
        if let Some(why) = missing_requirement(&cfg, c) {
            return Outcome::Skip(why);
        }
        let opts = match cirka_bindgen::cli::parse_args(&bindgen_args(c)) {
            Ok(a) => a.opts,
            Err(e) => return Outcome::Fail(e),
        };
        let mut link = match cirka_integration::c_helper(&cfg, c, "bindgen-run") {
            Ok(l) => l,
            Err(e) => return Outcome::Fail(e),
        };
        link.extend(opts.links.iter().map(|l| format!("-l{l}")));
        let dir = c.path.parent().unwrap();
        let expected = std::fs::read_to_string(dir.join("Main.stdout")).unwrap_or_default();
        let mut programs = 0;
        let (legacy, v2) = (["--syntax=legacy"], ["--syntax=v2"]);
        for p in [
            Program {
                tool: "achc",
                bin: achc,
                file: "Main.hs",
                ext: "hs",
                flags: &[],
            },
            // The legacy program, with the module that `cirka bindgen
            // --syntax=legacy` writes.
            Program {
                tool: "cirka",
                bin: cirka,
                file: "Main.cirka",
                ext: "cirka",
                flags: &legacy,
            },
            // The v2 program prints what the legacy one prints.
            Program {
                tool: "cirka-v2",
                bin: cirka,
                file: "Main.v2.cirka",
                ext: "cirka",
                flags: &v2,
            },
        ] {
            let (tool, ext) = (p.tool, p.ext);
            if !dir.join(p.file).exists() {
                continue;
            }
            programs += 1;
            let work = cirka_testkit::work_dir("bindgen-run", &format!("{}-{tool}", c.name));
            let expected = std::fs::read_to_string(dir.join(format!("Main.{ext}.stdout")))
                .unwrap_or_else(|_| expected.clone());
            if let Err(e) = run_with(&p, c, &work, &link, &expected) {
                return Outcome::Fail(e);
            }
            // GHC runs the same program with the same generated module
            // (Haskell 2010 FFI, not an extern block).
            if ext == "hs" && !opts.extern_block {
                let mut ghc_args: Vec<String> = Vec::new();
                if c.sibling("c").exists() {
                    ghc_args.push(c.sibling("c").display().to_string());
                }
                ghc_args.extend(opts.links.iter().map(|l| format!("-l{l}")));
                let ghc =
                    cirka_testkit::ghc_reference_with(&work.join("Main.hs"), None, &[], &ghc_args);
                if matches!(ghc, Some(Ok(_))) {
                    compared.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                match ghc {
                    Some(Ok(g)) if g.stdout != expected || g.code != 0 => {
                        return Outcome::Fail(format!(
                            "GHC disagrees with the expectation (exit {}):\n{}{}",
                            g.code,
                            cirka_testkit::line_diff(&expected, &g.stdout),
                            g.stderr
                        ));
                    }
                    // GHC is optional outside the Docker image: a GHC that
                    // cannot run is a failure once the probe found one (BUG-0341).
                    Some(Err(e))
                        if !e.starts_with("cannot run") || cirka_testkit::ghc_probe().is_ok() =>
                    {
                        return Outcome::Fail(e);
                    }
                    _ => {}
                }
            }
        }
        if programs == 0 {
            return Outcome::Fail("no Main.hs or Main.cirka".into());
        }
        Outcome::Pass
    };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_suite("bindgen-run", &cases, &case)
    }));
    // The count line comes even when cases failed (run_suite panics).
    let counted = cirka_testkit::report_ghc_compared(
        "bindgen-run",
        compared.load(std::sync::atomic::Ordering::Relaxed),
        "",
    );
    if let Err(p) = ran {
        std::panic::resume_unwind(p);
    }
    if let Err(m) = counted {
        panic!("[bindgen-run] {m}");
    }
}

/// Whole system headers: every declaration is read (no layout falls back
/// to an opaque type) and printed in both languages, CirkaLang in both
/// syntaxes, which print the same declarations (`print::print_module`,
/// FEAT-0306). The formatted v2 output of `vulkan_core.h` is the library
/// module `Vulkan.Sys` (FEAT-0307).
#[test]
fn bindgen_system_headers() {
    cirka_testkit::init();
    let cfg = cirka_driver::Config::from_env();
    let env = Env::from_env();
    let work = cirka_testkit::work_dir("bindgen-system", "headers");
    // (header, at least this many functions and records)
    let headers = [("math.h", 100, 0), ("vulkan/vulkan_core.h", 300, 500)];
    let mut failures = Vec::new();
    for (header, min_functions, min_records) in headers {
        if !includable(&cfg, header) {
            eprintln!("[bindgen-system] skipped <{header}>: not installed");
            continue;
        }
        let wrapper: PathBuf = work.join(format!("{}.h", header.replace('/', "_")));
        std::fs::write(&wrapper, format!("#include <{header}>\n")).unwrap();
        let opts = cirka_bindgen::Options {
            header: wrapper,
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let h = match cirka_bindgen::generate(&env, &opts) {
            Ok(h) => h,
            Err(es) => {
                failures.push(format!("<{header}>:\n{}", es.join("\n")));
                continue;
            }
        };
        let hs = cirka_bindgen::print(&h, &opts, Lang::Haskell, header);
        let cirka = cirka_bindgen::print(&h, &opts, Lang::Cirka, header);
        let printed_v2 =
            cirka_bindgen::print(&h, &in_syntax(&opts, Syntax::V2), Lang::Cirka, header);
        let count = |f: fn(&Def) -> bool| h.items.iter().filter(|it| f(&it.def)).count();
        let functions = count(|d| matches!(d, Def::Function(_)));
        let records = count(|d| matches!(d, Def::Record(_)));
        eprintln!(
            "[bindgen-system] <{header}>: {} declarations ({functions} functions, {records} \
             records), {} + {} bytes, {:.2?}",
            h.items.len(),
            hs.len(),
            cirka.len(),
            start.elapsed()
        );
        for it in &h.items {
            if let Def::Opaque(Some(why)) = &it.def {
                failures.push(format!("<{header}>: {} is opaque: {why}", it.name));
            }
        }
        // `cirka bindgen` writes the v2 syntax in the canonical form of
        // `cirka fmt` (open item 32 of 12-cirkalang.md §9.1): formatted
        // once, the formatter leaves it as it is (`cirka fmt --check`).
        let formatting = std::time::Instant::now();
        let cirka_v2 = match cirka::format_bindgen_v2(&printed_v2) {
            Ok(t) => t,
            Err(e) => {
                failures.push(format!(
                    "<{header}>: the v2 output cannot be formatted: {e}"
                ));
                continue;
            }
        };
        let took = formatting.elapsed();
        let wide = |t: &str| t.lines().filter(|l| l.chars().count() > 100).count();
        eprintln!(
            "[bindgen-system] <{header}>: the v2 output formatted in {took:.2?}: {} lines ({} \
             over 100 columns), {} as printed ({}); formatting {}",
            cirka_v2.lines().count(),
            wide(&cirka_v2),
            printed_v2.lines().count(),
            wide(&printed_v2),
            if cirka_v2 == printed_v2 {
                "changed nothing"
            } else {
                "changed the text"
            }
        );
        match cirka::format_bindgen_v2(&cirka_v2) {
            Ok(again) if again == cirka_v2 => {}
            Ok(again) => failures.push(format!(
                "<{header}>: the formatted v2 output changes when formatted again:\n{}",
                cirka_testkit::line_diff(&cirka_v2, &again)
            )),
            Err(e) => failures.push(format!(
                "<{header}>: the formatted v2 output cannot be formatted again: {e}"
            )),
        }
        // The v2 output declares what the legacy one declares.
        let start = std::time::Instant::now();
        if let Err(e) =
            same_declarations_by(&cirka, &cirka_v2, cirkalang_syntax::print::print_module)
        {
            failures.push(format!("<{header}>: {e}"));
        }
        eprintln!(
            "[bindgen-system] <{header}>: the outputs in the two syntaxes ({} and {} bytes) \
             compared in {:.2?}",
            cirka.len(),
            cirka_v2.len(),
            start.elapsed()
        );
        // The module `Vulkan.Sys` of the Vulkan library (FEAT-0251,
        // spec-v0.0.6.md §3) is this output in the v2 syntax, as
        // `cirka bindgen --syntax=v2` writes it (formatted, FEAT-0307): it
        // declares what the legacy output declares. `CIRKA_BLESS=1`
        // regenerates it when the header changes.
        if header == "vulkan/vulkan_core.h" {
            let sys_opts = cirka_bindgen::Options {
                header: opts.header.clone(),
                module: Some("Vulkan.Sys".into()),
                links: vec!["vulkan".into()],
                syntax: Syntax::V2,
                ..Default::default()
            };
            let start = std::time::Instant::now();
            let printed = cirka_bindgen::print(&h, &sys_opts, Lang::Cirka, header);
            match cirka::format_bindgen_v2(&printed) {
                Ok(sys) => {
                    eprintln!(
                        "[bindgen-system] <{header}>: Vulkan/Sys.cirka printed and formatted in \
                         {:.2?}: {} lines, {} bytes",
                        start.elapsed(),
                        sys.lines().count(),
                        sys.len()
                    );
                    let legacy = cirka_bindgen::print(
                        &h,
                        &in_syntax(&sys_opts, Syntax::Legacy),
                        Lang::Cirka,
                        header,
                    );
                    let path = repo_root().join("lib/cirkalang/vulkan/Vulkan/Sys.cirka");
                    for r in [
                        same_declarations_by(&legacy, &sys, cirkalang_syntax::print::print_module),
                        check_expect(&path, &sys),
                    ] {
                        if let Err(e) = r {
                            failures.push(format!(
                                "<{header}>: lib/cirkalang/vulkan/Vulkan/Sys.cirka: {e}"
                            ));
                        }
                    }
                }
                Err(e) => failures.push(format!(
                    "<{header}>: Vulkan/Sys.cirka cannot be formatted: {e}"
                )),
            }
        }
        // The whole CirkaLang output is checked in seconds for a program
        // using a part of it (spec-v0.0.6.md §1.10; 51 s before FEAT-0255),
        // and compiles optimized. The limit is on the CPU time of this
        // thread, where the compiler runs: the wall-clock time of the same
        // work passed 30 s when the other tests loaded the machine
        // (BUG-0064). The LLVM tools of `-O2` run in child processes.
        // The v2 output is checked too (FEAT-0306): it declares what the
        // legacy one declares (compared above), so -O2 adds nothing.
        if header == "vulkan/vulkan_core.h" {
            let legacy = ["--syntax=legacy"];
            for (what, name, text, main, flags, opt_level) in [
                ("checked", "vulkan", &cirka, VULKAN_MAIN, &legacy[..], 0),
                (
                    "compiled with -O2",
                    "vulkan",
                    &cirka,
                    VULKAN_MAIN,
                    &legacy,
                    2,
                ),
                (
                    "in the v2 syntax checked",
                    "vulkan-v2",
                    &cirka_v2,
                    VULKAN_MAIN_V2,
                    &["--syntax=v2"],
                    0,
                ),
            ] {
                let start = std::time::Instant::now();
                let cpu = cirka_testkit::thread_cpu_time();
                match cirka_compiles("bindgen-system", name, text, main, flags, opt_level) {
                    Ok(()) => {
                        let t = start.elapsed();
                        let c = cpu
                            .zip(cirka_testkit::thread_cpu_time())
                            .map(|(a, b)| b.saturating_sub(a));
                        let took = match c {
                            Some(c) => format!("{t:.2?} ({c:.2?} of CPU time)"),
                            None => format!("{t:.2?}"),
                        };
                        eprintln!(
                            "[bindgen-system] <{header}>: the CirkaLang output {what} in {took}"
                        );
                        if c.unwrap_or(t) > std::time::Duration::from_secs(30) {
                            failures
                                .push(format!("<{header}>: the CirkaLang output {what} in {took}"));
                        }
                    }
                    Err(e) => {
                        failures.push(format!("<{header}>: the CirkaLang output ({what}):\n{e}"))
                    }
                }
            }
        }
        if functions < min_functions || records < min_records {
            failures.push(format!(
                "<{header}>: {functions} functions and {records} records (expected at least \
                 {min_functions} and {min_records})"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
