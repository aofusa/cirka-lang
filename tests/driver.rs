//! Shared driver tests (FEAT-0032): both CLIs (`achc` and `cirka`) compile
//! Core input through the same pipeline and give the same results.

use cirka_testkit::{Case, Outcome, discover, repo_root, run_suite};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(bin: &PathBuf, args: &[&str], cwd: &std::path::Path) -> cirka_testkit::RunOutput {
    let mut cmd = Command::new(bin);
    cmd.args(args).current_dir(cwd).env("CIRKA_LEAK_CHECK", "1");
    cirka_testkit::run_with_stdin(cmd, None).unwrap()
}

/// `achc run` and `cirka run` on every tests/core/run program print the
/// expected output with the same exit code, at -O0 and -O2. Programs with
/// a C helper (FEAT-0047) link it with the linker flags of the CLIs.
#[test]
fn both_clis_agree_on_core_input() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (achc, cirka) = cirka_integration::cli_bins();
    let cases = discover(&repo_root().join("tests/core/run"), &["core"]);
    assert!(!cases.is_empty());
    run_suite("driver-core", &cases, |c| {
        let link = match cirka_integration::c_helper(&cfg, c, "driver-core") {
            Ok(l) => l,
            Err(e) => return Outcome::Fail(e),
        };
        let expected = std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default();
        // Without `.exitcode`, `main`'s result is the exit code: all runs
        // must agree with each other.
        let mut code: Option<i32> = std::fs::read_to_string(c.sibling("exitcode"))
            .ok()
            .and_then(|s| s.trim().parse().ok());
        let src = c.path.to_str().unwrap();
        let mut outs = Vec::new();
        for (tool, bin) in [("achc", achc), ("cirka", cirka)] {
            for (o, rt) in [("-O0", "--runtime=debug"), ("-O2", "--runtime=release")] {
                let work = cirka_testkit::work_dir("driver-core", &format!("{}-{tool}{o}", c.name));
                let bd = format!("--build-dir={}", work.display());
                let mut args = vec!["run", o, rt, &bd];
                args.extend(link.iter().map(String::as_str));
                args.push(src);
                let out = run(bin, &args, &work);
                let want = *code.get_or_insert(out.code);
                if out.stdout != expected || out.code != want {
                    return Outcome::Fail(format!(
                        "{tool} {o}: exit {} (expected {want})\n{}\n{}",
                        out.code,
                        cirka_testkit::line_diff(&expected, &out.stdout),
                        out.stderr
                    ));
                }
                if out.stderr.contains("leaked") {
                    return Outcome::Fail(format!("{tool} {o}: {}", out.stderr));
                }
                outs.push(out);
            }
        }
        if outs.windows(2).any(|w| w[0].stdout != w[1].stdout) {
            return Outcome::Fail("CLIs disagree".into());
        }
        Outcome::Pass
    });
}

/// The final MIR (`--dump=mir-opt`) of aCHC and CirkaLang programs reads
/// back (BUG-0045): it has operator names (`Cirka.Base.++`) and names with
/// dots (`Prelude.Nil`). The parsed module verifies, and printing it gives
/// the same text.
#[test]
fn optimized_mir_of_both_frontends_reads_back() {
    cirka_testkit::init();
    let (achc, cirka) = cirka_integration::cli_bins();
    let mut quoted = 0;
    for (bin, src) in [
        (achc, "bench/spectral-norm/plain.hs"),
        (achc, "bench/fannkuch-redux/plain.hs"),
        (cirka, "bench/spectral-norm/main.cirka"),
        (cirka, "bench/cli-grep/main.cirka"),
    ] {
        let path = repo_root().join(src);
        let work = cirka_testkit::work_dir("driver-mir-text", &src.replace('/', "-"));
        let bd = format!("--build-dir={}", work.display());
        let ll = work.join("out.ll");
        let out = run(
            bin,
            &[
                "build",
                "-O2",
                "--emit=llvm",
                "--dump=mir-opt",
                &bd,
                "-o",
                ll.to_str().unwrap(),
                path.to_str().unwrap(),
            ],
            &work,
        );
        assert_eq!(out.code, 0, "{src}: {}", out.stderr);
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let dump = work.join(format!("{stem}.opt.mir"));
        let text = std::fs::read_to_string(&dump)
            .unwrap_or_else(|e| panic!("{src}: {}: {e}", dump.display()));
        quoted += text.matches('`').count();
        let m = cirka_mir::parse(cirka_diagnostics::FileId(0), &text)
            .unwrap_or_else(|e| panic!("{src}: {}", e.message));
        let errs = cirka_mir::verify::verify_module(&m);
        assert!(
            errs.is_empty(),
            "{src}: {}",
            cirka_mir::verify::render_errors(&errs)
        );
        let again = cirka_mir::print_module(&m);
        assert!(
            text == again,
            "{src}:\n{}",
            cirka_testkit::line_diff(&text, &again)
        );
    }
    assert!(
        quoted > 0,
        "no quoted name: the programs no longer cover BUG-0045"
    );
}

/// `check` reports Lint errors of a `.core` file as diagnostics (exit 1)
/// identically from both CLIs, and `--dump` writes every stage.
#[test]
fn check_and_dump() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (achc, cirka) = cirka_integration::cli_bins();
    let fail = discover(&repo_root().join("tests/core/fail"), &["core"]);
    let bad = fail[0].path.to_str().unwrap().to_string();
    let work = cirka_testkit::work_dir("driver-misc", "check");
    let a = run(achc, &["check", &bad], &work);
    let b = run(cirka, &["check", &bad], &work);
    assert_eq!(a.code, 1, "{}", a.stderr);
    assert!(a.stderr.contains("error"), "{}", a.stderr);
    assert_eq!(a, b);

    let ok = repo_root().join("tests/core/run/haskell_style.core");
    let bd = work.join("dump");
    let out = run(
        cirka,
        &[
            "build",
            "--dump=all",
            &format!("--build-dir={}", bd.display()),
            "-o",
            work.join("hs").to_str().unwrap(),
            ok.to_str().unwrap(),
        ],
        &work,
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    for ext in ["core", "opt.core", "mir", "opt.mir", "ll"] {
        let p = bd.join(format!("haskell_style.{ext}"));
        assert!(p.exists(), "missing dump {}", p.display());
    }
    let r = run(&work.join("hs"), &[], &work);
    assert_eq!(
        r.stdout,
        std::fs::read_to_string(ok.with_extension("stdout")).unwrap()
    );

    let u = run(achc, &["frobnicate", "x.core"], &work);
    assert_eq!(u.code, 2);
    assert!(u.stderr.contains("unknown command"));
}

/// An installation without z3 (FEAT-0347 R6c; 23-distribution.md sections 3
/// and 7): `cirka check` (which verifies and builds nothing) on a program
/// whose proofs need Z3, with `CIRKA_Z3` unset, no `libexec/z3` in the layout
/// of the binary ([`cirka_driver::layout::Layout::current`] is `<bin>/..`) and
/// a `PATH` of an empty directory of the test's own, fails with E0501 and names
/// Z3 and `CIRKA_Z3`; so does a `CIRKA_Z3` that names a file that does not
/// exist.
#[test]
fn check_without_z3_is_an_error_that_names_z3_and_cirka_z3() {
    cirka_testkit::init();
    let (_, cirka) = cirka_integration::cli_bins();
    let layout = cirka_driver::layout::Layout::at(cirka.parent().unwrap());
    assert_eq!(
        layout.z3(),
        None,
        "the layout of {} has a z3: the test would use it",
        cirka.display()
    );
    let work = cirka_testkit::work_dir("driver-misc", "no-z3");
    let empty = work.join("empty-path");
    let _ = std::fs::remove_dir_all(&empty);
    std::fs::create_dir_all(&empty).unwrap();
    // A proof of the verify tests that evaluation does not decide (`n + 1 >
    // 0` under `n >= 0`): only Z3 proves it.
    let src = repo_root().join("tests/cirkalang/verify/pass/data_argument_results_v2.cirka");
    let missing = work.join("no-such-directory/z3");
    assert!(!missing.exists());
    for (what, z3) in [
        ("unset", None),
        ("a file that does not exist", Some(&missing)),
    ] {
        let bd = work.join(if z3.is_some() {
            "build-missing"
        } else {
            "build-unset"
        });
        let _ = std::fs::remove_dir_all(&bd);
        let mut cmd = Command::new(cirka);
        cmd.args([
            "check",
            &format!("--build-dir={}", bd.display()),
            src.to_str().unwrap(),
        ])
        .current_dir(&work)
        .env("PATH", &empty)
        .env_remove("CIRKA_Z3");
        if let Some(p) = z3 {
            cmd.env("CIRKA_Z3", p);
        }
        let out = cmd.output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{what}: {stderr}");
        assert!(stderr.contains("error[E0501]: "), "{what}: {stderr}");
        assert!(
            stderr.contains("Z3") && stderr.contains("`CIRKA_Z3`"),
            "{what}: {stderr}"
        );
        assert!(
            stderr.contains("it needs Z3, which was not found (set `CIRKA_Z3`)"),
            "{what}: {stderr}"
        );
    }
}

/// The report of `cirka test` on the package `new-lib` of the v2 syntax.
const NEW_LIB_REPORT: &str = "running 2 tests
test NewLib \"sumSquares adds the squares\" ... ok
test NewLib.Shapes \"the area of a rectangle\" ... ok

test result: ok. 2 passed; 0 failed; 0 filtered out
";

/// `cirka test` on tests/cirkalang/test/**/*.cirka (FEAT-0216): each test
/// runs in its own process, with the leak check (a test that leaves
/// objects alive fails: `leak`); the report is `.stdout` and the exit code
/// `.exitcode` (default 0). `--filter=` selects tests by name. The
/// headers `-- syntax:` and `-- flags:` are flags of `cirka test`. The
/// files of `v2/` are in the v2 syntax and report what their legacy twins
/// report ([`twin_agrees`], FEAT-0306). A package in the v2 syntax is
/// tested too.
#[test]
fn cirka_source_tests() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (achc, cirka) = cirka_integration::cli_bins();
    let cases = discover(&repo_root().join("tests/cirkalang/test"), &["cirka"]);
    assert!(!cases.is_empty());
    run_suite("cirka-test", &cases, |c| {
        let work = cirka_testkit::work_dir("cirka-test", &c.name);
        let bd = format!("--build-dir={}", work.display());
        let dir = c.path.parent().unwrap();
        let file = c.path.file_name().unwrap().to_str().unwrap();
        let mut flags: Vec<String> = c
            .header
            .get("syntax")
            .map(|s| format!("--syntax={s}"))
            .into_iter()
            .collect();
        flags.extend(c.header.flags());
        let test = |more: &[&str]| {
            let mut args = vec!["test", bd.as_str()];
            args.extend(flags.iter().map(String::as_str));
            args.extend(more);
            args.push(file);
            run(cirka, &args, dir)
        };
        let out = test(&[]);
        let want: i32 = std::fs::read_to_string(c.sibling("exitcode"))
            .map(|s| s.trim().parse().unwrap())
            .unwrap_or(0);
        if out.code != want {
            return Outcome::Fail(format!(
                "exit {} (expected {want})\n{}{}",
                out.code, out.stdout, out.stderr
            ));
        }
        if let Err(e) = cirka_testkit::check_expect(&c.sibling("stdout"), &out.stdout) {
            return Outcome::Fail(e);
        }
        if let Err(e) = twin_agrees(c) {
            return Outcome::Fail(e);
        }
        // Filtering, and the same file still builds and runs as a program.
        let f = test(&["--filter=twice"]);
        if !f.stdout.contains("filtered out") || f.code != 0 && want == 0 {
            return Outcome::Fail(format!("--filter: {}{}", f.stdout, f.stderr));
        }
        Outcome::Pass
    });
    // A package in the v2 syntax (`syntax = "v2"` in its cirka.toml): its
    // tests run natively without `--syntax=` (FEAT-0306).
    let pkg = repo_root().join("tests/cirkalang/packages/mixed_syntax/new-lib");
    let work = cirka_testkit::work_dir("cirka-test", "new-lib");
    let bd = format!("--build-dir={}", work.display());
    let out = run(cirka, &["test", &bd, pkg.to_str().unwrap()], &work);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout == NEW_LIB_REPORT,
        "cirka test new-lib:\n{}",
        cirka_testkit::line_diff(NEW_LIB_REPORT, &out.stdout)
    );
    // Haskell sources have no tests in source files.
    let hs = repo_root().join("tests/achc/run/h1/fact.hs");
    let work = cirka_testkit::work_dir("cirka-test", "achc");
    let bd = format!("--build-dir={}", work.display());
    let out = run(achc, &["test", &bd, hs.to_str().unwrap()], &work);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.contains("not supported"), "{}", out.stderr);
}

/// A program that writes to stderr and prints how many arguments it has.
const ARGS_PROG: &str = "import Std.Env as Env
import Std.IO as IO

main : IO ()
main = do
  as <- Env.args
  IO.ePutStrLn \"from the program\"
  print (Prelude.length as)
";

/// With `--error-format=json` (FEAT-0306, ADR-161), the report ends with
/// its summary before the program or the tests run: what they write to
/// stderr comes after it, and an `--error-format=json` after `--` is the
/// program's. aCHC reports an error of the pipeline as a record.
#[test]
fn json_report_ends_before_the_program() {
    use cirka_diagnostics::json::summary_json;
    use cirka_integration::diag_json::{Value, check_stream};
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (achc, cirka) = cirka_integration::cli_bins();
    let work = cirka_testkit::work_dir("driver-json", "prog");
    std::fs::write(work.join("Prog.cirka"), ARGS_PROG).unwrap();
    let bd = format!("--build-dir={}", work.display());
    // `ARGS_PROG` is in the legacy syntax.
    let legacy = "--syntax=legacy";
    let plain = run(cirka, &["run", legacy, &bd, "Prog.cirka"], &work);
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    assert_eq!(plain.stderr, "from the program\n");
    let n: usize = plain.stdout.trim().parse().unwrap();
    let json = run(
        cirka,
        &[
            "run",
            "--error-format=json",
            legacy,
            &bd,
            "Prog.cirka",
            "--",
            "--error-format=json",
        ],
        &work,
    );
    assert_eq!(json.code, 0, "{}", json.stderr);
    assert_eq!(
        json.stderr,
        format!("{}\nfrom the program\n", summary_json(0, 0))
    );
    assert_eq!(json.stdout, format!("{}\n", n + 1));
    // `cirka test`: the summary, then the results on stdout.
    let pkg = repo_root().join("tests/cirkalang/packages/mixed_syntax/new-lib");
    let out = run(
        cirka,
        &["test", "--error-format=json", &bd, pkg.to_str().unwrap()],
        &work,
    );
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    assert_eq!(out.stderr, format!("{}\n", summary_json(0, 0)));
    assert!(
        out.stdout == NEW_LIB_REPORT,
        "{}",
        cirka_testkit::line_diff(NEW_LIB_REPORT, &out.stdout)
    );
    // aCHC: Haskell sources have no tests in source files.
    let hs = repo_root().join("tests/achc/run/h1/fact.hs");
    let out = run(
        achc,
        &["test", "--error-format=json", &bd, hs.to_str().unwrap()],
        &work,
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    let records = check_stream(&out.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(records.len(), 2, "{}", out.stderr);
    assert!(
        records[0]
            .get("message")
            .and_then(Value::str)
            .is_some_and(|m| m.contains("not supported")),
        "{}",
        out.stderr
    );
}

/// A test file of `v2/` has the header `-- syntax: v2` and reports what
/// its legacy twin of the same name reports: the same `.stdout` and the
/// same `.exitcode` (FEAT-0306). One without a twin says why in its header
/// (`-- v2-only: why`): a comparison is not skipped silently. (A report
/// that prints a term differs: the message of a failed run-time check
/// prints its refinement in the notation of the syntax of its file, open
/// item 34 of 12-cirkalang.md §9.1, so one whose predicate has an `if`, a
/// `match` or a `let` is not the same in the two syntaxes. Twins keep
/// such contracts out of their reports; a test that needs one is
/// `-- v2-only:`, saying so.)
fn twin_agrees(c: &Case) -> Result<(), String> {
    let Some(stem) = c.name.strip_prefix("v2/") else {
        return Ok(());
    };
    if c.header.get("syntax") != Some("v2") {
        return Err(format!("v2/{stem}.cirka needs the header `-- syntax: v2`"));
    }
    let twin = repo_root().join(format!("tests/cirkalang/test/{stem}.cirka"));
    match (twin.exists(), c.header.get("v2-only")) {
        (false, Some(_)) => Ok(()),
        (true, Some(_)) => Err(format!(
            "v2/{stem}.cirka has the legacy twin {stem}.cirka: drop `-- v2-only:`"
        )),
        (false, None) => Err(format!(
            "v2/{stem}.cirka has no legacy twin {stem}.cirka: write one, or say why not with \
             `-- v2-only: why`"
        )),
        (true, None) => {
            for ext in ["stdout", "exitcode"] {
                let read = |p: std::path::PathBuf| std::fs::read_to_string(p).ok();
                if read(c.sibling(ext)) != read(twin.with_extension(ext)) {
                    return Err(format!(
                        "v2/{stem}.{ext} differs from {stem}.{ext}: a v2 twin reports what its \
                         legacy program reports"
                    ));
                }
            }
            Ok(())
        }
    }
}

/// [`twin_agrees`] fails a v2 file without the header or without a twin,
/// and one whose report differs from its twin's.
#[test]
fn v2_test_twins_are_checked() {
    let dir = repo_root().join("tests/cirkalang/test");
    let case = |name: &str, src: &str| Case {
        path: dir.join(format!("{name}.cirka")),
        name: name.into(),
        header: cirka_testkit::Header::parse(src),
    };
    assert_eq!(twin_agrees(&case("digits", "-- x\n")), Ok(()));
    assert_eq!(twin_agrees(&case("v2/digits", "-- syntax: v2\n")), Ok(()));
    let e = twin_agrees(&case("v2/digits", "-- a v2 test\n")).unwrap_err();
    assert!(e.contains("-- syntax: v2"), "{e}");
    let e = twin_agrees(&case("v2/nothing", "-- syntax: v2\n")).unwrap_err();
    assert!(e.contains("no legacy twin"), "{e}");
    assert_eq!(
        twin_agrees(&case("v2/nothing", "-- syntax: v2\n-- v2-only: why\n")),
        Ok(())
    );
    let e = twin_agrees(&case("v2/digits", "-- syntax: v2\n-- v2-only: why\n")).unwrap_err();
    assert!(e.contains("drop `-- v2-only:`"), "{e}");
    // `v2/caps` has its own expectations: those of `digits` differ.
    let e = twin_agrees(&Case {
        path: dir.join("v2/caps.cirka"),
        name: "v2/digits".into(),
        header: cirka_testkit::Header::parse("-- syntax: v2\n"),
    })
    .unwrap_err();
    assert!(
        e.contains("v2/digits.stdout differs from digits.stdout"),
        "{e}"
    );
}

/// The output of a tool run on `path` (it must succeed).
fn tool_output(tool: &str, args: &[&str], path: &std::path::Path) -> String {
    let out = Command::new(tool).args(args).arg(path).output().unwrap();
    assert!(out.status.success(), "{tool} {args:?} {}", path.display());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The runtime reaches its own functions and statics directly, not
/// through the GOT (FEAT-1026): no GOT slot of a program holds the address
/// of a static or of a C entry point (`cirka_*`) of the runtime's own
/// object. (The archive also holds `core`, `compiler_builtins` and
/// `cirka_bigint`, which reach the runtime and each other through the
/// GOT; the program's own functions, such as `cirka_call_1`, are reached
/// from the runtime through the GOT too.)
#[test]
fn runtime_symbols_are_not_reached_through_the_got() {
    use cirka_driver::native::{RuntimeKind, find_runtime};
    use std::collections::{HashMap, HashSet};
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let rt = find_runtime(&cirka_driver::Config::from_env(), RuntimeKind::Release).unwrap();
    let (_, cirka) = cirka_integration::cli_bins();
    let work = cirka_testkit::work_dir("driver-got", "net_recv_empty");
    let exe = work.join("net_recv_empty");
    let src = repo_root().join("tests/cirkalang/run/v007/net_recv_empty.cirka");
    let bd = format!("--build-dir={}", work.display());
    // In the syntax of its header (FEAT-0307).
    let syntax = cirka_integration::syntax_flag(&src);
    let mut args: Vec<&str> = vec!["build", "-O2", &bd, "-o", exe.to_str().unwrap()];
    args.extend(syntax.as_deref());
    args.push(src.to_str().unwrap());
    let out = run(cirka, &args, &work);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    // The statics and C entry points of the runtime's object
    // (`archive:member:address type name`).
    let members = tool_output("nm", &["-A", "--defined-only"], &rt);
    let own: HashSet<&str> = members
        .lines()
        .filter_map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
            [file, ty, name] => {
                let member = file.rsplit(':').nth(1)?;
                let data = "bBdDrR".contains(ty);
                let entry = ty == "T" && name.starts_with("cirka_");
                (member.starts_with("cirka_rt-") && (data || entry)).then_some(name)
            }
            _ => None,
        })
        .collect();
    assert!(own.contains("cirka_alloc"), "{members}");
    // The program's symbols by address.
    let syms = tool_output("nm", &["--defined-only"], &exe);
    let mut at: HashMap<u64, Vec<&str>> = HashMap::new();
    for l in syms.lines() {
        if let [a, _, name] = l.split_whitespace().collect::<Vec<_>>()[..] {
            at.entry(u64::from_str_radix(a, 16).unwrap())
                .or_default()
                .push(name);
        }
    }
    // The GOT, and the targets of its slots (`R_X86_64_RELATIVE`: the
    // addend is the address).
    let sections = tool_output("readelf", &["-SW"], &exe);
    let (got, size) = sections
        .lines()
        .find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let i = f.iter().position(|w| *w == ".got")?;
            let hex = |w: &str| u64::from_str_radix(w, 16).ok();
            Some((hex(f.get(i + 2)?)?, hex(f.get(i + 4)?)?))
        })
        .unwrap_or_else(|| panic!("no .got:\n{sections}"));
    let relocs = tool_output("readelf", &["-rW"], &exe);
    let mut through_got = Vec::new();
    for l in relocs.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() != 4 || f[2] != "R_X86_64_RELATIVE" {
            continue;
        }
        let (Ok(off), Ok(target)) = (u64::from_str_radix(f[0], 16), u64::from_str_radix(f[3], 16))
        else {
            continue;
        };
        if (got..got + size).contains(&off) {
            for name in at.get(&target).into_iter().flatten() {
                if own.contains(name) {
                    through_got.push(*name);
                }
            }
        }
    }
    assert!(
        through_got.is_empty(),
        "reached through the GOT: {through_got:?}"
    );
}

/// The runtime functions that run for each operation of a program are
/// linked next to each other, with the program's closure calls
/// (`.text.hot.*`, FEAT-1023): between the first and the last of those a
/// server uses there is no other function, of the runtime or of the
/// program.
#[test]
fn hot_runtime_functions_are_linked_together() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (_, cirka) = cirka_integration::cli_bins();
    let work = cirka_testkit::work_dir("driver-hot", "net_recv_empty");
    let exe = work.join("net_recv_empty");
    let src = repo_root().join("tests/cirkalang/run/v007/net_recv_empty.cirka");
    let bd = format!("--build-dir={}", work.display());
    // In the syntax of its header (FEAT-0307).
    let syntax = cirka_integration::syntax_flag(&src);
    let mut args: Vec<&str> = vec!["build", "-O2", &bd, "-o", exe.to_str().unwrap()];
    args.extend(syntax.as_deref());
    args.push(src.to_str().unwrap());
    let out = run(cirka, &args, &work);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let nm = Command::new("nm")
        .args(["-n", "--defined-only"])
        .arg(&exe)
        .output()
        .unwrap();
    assert!(nm.status.success());
    // The functions of the text, in address order.
    let text = String::from_utf8_lossy(&nm.stdout);
    let syms: Vec<&str> = text
        .lines()
        .filter_map(|l| match l.split_whitespace().collect::<Vec<_>>()[..] {
            [_, "T" | "t", name] => Some(name),
            _ => None,
        })
        .collect();
    let used = [
        "cirka_alloc",
        "cirka_free_object",
        "cirka_errno",
        "cirka_loop_run",
        "cirka_async_watch",
        "cirka_async_events",
        "cirka_sock_recv",
        "cirka_call_1",
    ];
    let at = |name: &str| {
        syms.iter()
            .position(|s| *s == name)
            .unwrap_or_else(|| panic!("{name} is not linked:\n{text}"))
    };
    let lo = used.iter().map(|n| at(n)).min().unwrap();
    let hi = used.iter().map(|n| at(n)).max().unwrap();
    let hot = |s: &str| {
        s.starts_with("cirka_apply_") && !s.ends_with("_slow")
            || s.contains("read_now")
            || s.contains("free_walk")
            || [
                "cirka_alloc",
                "cirka_free_object",
                "cirka_free_raw",
                "cirka_drop_reuse",
                "cirka_dec_ref_slow",
                "cirka_dup",
                "cirka_drop",
                "cirka_force",
                "cirka_mk_pap",
                "cirka_errno",
                "cirka_loop_run",
                "cirka_async_watch",
                "cirka_async_events",
                "cirka_sock_recv",
                "cirka_sock_send",
                "cirka_net_send",
                "cirka_sock_accept",
                "cirka_bytes_from",
                "cirka_call_1",
            ]
            .contains(&s)
    };
    let others: Vec<&str> = syms[lo..=hi].iter().copied().filter(|s| !hot(s)).collect();
    assert!(
        others.is_empty(),
        "{others:?} among the hot functions:\n{text}"
    );
}

/// The files of a program for [`check_frontend_cache`]: the main file says
/// `greet "WORD"`, the module `Util` defines `greet` as `"PREFIX" ++ s`
/// and has a construct that warns.
struct CacheProgram {
    main: (&'static str, &'static str),
    util: (&'static str, &'static str),
    /// A file with the front end's extension that nothing imports.
    extra: &'static str,
    /// A front-end flag that does not change the result.
    flag: &'static str,
    /// The main file that also imports a library module (with `WORD`).
    main_with_library: &'static str,
    /// A file in the main file's directory that hides that library
    /// module: its path, a newline, a text that does not compile.
    shadow: &'static str,
}

/// One compile through `cache` with a new source map; see
/// [`cached_compile_in`].
fn cached_compile(
    cache: &mut cirka_driver::cache::FrontendCache,
    main: &std::path::Path,
    opts: &cirka_driver::pipeline::Options,
) -> Result<(String, String, String), String> {
    cached_compile_in(cache, &mut cirka_diagnostics::SourceMap::new(), main, opts)
}

/// One compile through `cache` with the source map `sm`: the printed MIR,
/// the output of the VM and the rendered warnings; or the rendered errors.
fn cached_compile_in(
    cache: &mut cirka_driver::cache::FrontendCache,
    sm: &mut cirka_diagnostics::SourceMap,
    main: &std::path::Path,
    opts: &cirka_driver::pipeline::Options,
) -> Result<(String, String, String), String> {
    use cirka_diagnostics::{SourceMap, Style, render};
    let render_all = |sm: &SourceMap, ds: &[cirka_diagnostics::Diagnostic]| {
        ds.iter()
            .map(|d| render(d, sm, Style::Plain))
            .collect::<String>()
    };
    let c = match cache
        .compile(sm, main, opts)
        .expect("the front end takes the file")
    {
        Ok(c) => c,
        Err(ds) => return Err(render_all(&*sm, &ds)),
    };
    let no_args: [&str; 0] = [];
    let r = cirka_mir::interp::execute(
        &c.output.mir,
        cirka_mir::interp::RunMode::Fast,
        &no_args,
        cirka_mir::interp::Io::Captured(b""),
        u64::MAX,
    )?;
    Ok((
        cirka_mir::print_module(&c.output.mir),
        r.stdout,
        render_all(&*sm, &c.warnings),
    ))
}

/// The number of sources in `sm`.
fn source_count(sm: &cirka_diagnostics::SourceMap) -> u32 {
    let mut n = 0;
    while sm.get(cirka_diagnostics::FileId(n)).is_some() {
        n += 1;
    }
    n
}

/// The in-process cache of compiles (FEAT-0309, ADR-213): an unchanged
/// program is a hit equal to a cold compile, warnings included; one
/// source map kept across an edit still hits afterwards and does not
/// grow; editing the main file or a module it imports, adding a source
/// file under its directory, a file that hides a library module, deleting
/// an imported module, changing one or two options or a front-end flag is
/// a miss with the new result (or the new error); a failed compile is not
/// kept and drops the result it replaces; after the edits are undone, the
/// compile equals the first one. The working directory, the verifier's
/// variables and the solver are in the key too: the unit tests of
/// `cirka_driver::cache` vary them (changing them here would race with
/// the other tests of the process).
fn check_frontend_cache(spec: cirka_driver::cache::FrontendSpec, case: &str, p: &CacheProgram) {
    use cirka_driver::cache::{CacheStats, FrontendCache};
    let dir = cirka_testkit::work_dir("driver", case);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join(p.main.0);
    let util = dir.join(p.util.0);
    let write = |word: &str, prefix: &str| {
        std::fs::write(&main, p.main.1.replace("WORD", word)).unwrap();
        std::fs::write(&util, p.util.1.replace("PREFIX", prefix)).unwrap();
    };
    let mut opts = cirka_driver::pipeline::Options::new("Main");
    opts.build_dir = dir.join("_build");
    opts.skip_llvm = true;
    let stats = |hits, misses, uncached| CacheStats {
        hits,
        misses,
        uncached,
    };
    let mut cache = FrontendCache::new(spec);
    write("one", "hello, ");
    let first = cached_compile(&mut cache, &main, &opts).unwrap();
    assert_eq!(first.1, "hello, one\n");
    assert!(!first.2.is_empty(), "no warning: {}", first.2);
    assert_eq!(cache.stats(), stats(0, 1, 0));
    // Unchanged: a hit, equal to a cold compile, with the same warnings.
    assert_eq!(cached_compile(&mut cache, &main, &opts).unwrap(), first);
    assert_eq!(cache.stats(), stats(1, 1, 0));
    let cold = cached_compile(&mut FrontendCache::new(spec), &main, &opts).unwrap();
    assert_eq!(cold, first);
    // One source map kept across compiles, as the REPL and `--watch` may
    // keep it: an edit is a miss, the next compile a hit again, and the
    // map holds the sources of one compile only.
    let mut sm = cirka_diagnostics::SourceMap::new();
    assert_eq!(
        cached_compile_in(&mut cache, &mut sm, &main, &opts).unwrap(),
        first
    );
    let n = source_count(&sm);
    write("two", "hello, ");
    let r = cached_compile_in(&mut cache, &mut sm, &main, &opts).unwrap();
    assert_eq!(r.1, "hello, two\n");
    assert_eq!(source_count(&sm), n);
    assert_eq!(
        cached_compile_in(&mut cache, &mut sm, &main, &opts).unwrap(),
        r
    );
    assert_eq!(source_count(&sm), n);
    assert_eq!(cache.stats(), stats(3, 2, 0));
    // The imported module.
    write("two", "hi, ");
    let r = cached_compile(&mut cache, &main, &opts).unwrap();
    assert_eq!(r.1, "hi, two\n");
    assert_eq!(cache.stats(), stats(3, 3, 0));
    // A new source file may hide a module: a miss.
    let (extra_name, extra_text) = p.extra.split_once('\n').unwrap();
    let extra = dir.join(extra_name);
    std::fs::write(&extra, extra_text).unwrap();
    assert_eq!(cached_compile(&mut cache, &main, &opts).unwrap(), r);
    assert_eq!(cache.stats(), stats(3, 4, 0));
    // The options and the front-end flags are part of the key; each key
    // keeps its own result, also one with two options changed.
    let mut o0 = opts.clone();
    o0.opt_level = 0;
    let r0 = cached_compile(&mut cache, &main, &o0).unwrap();
    assert_eq!(r0.1, "hi, two\n");
    assert_eq!(cache.stats(), stats(3, 5, 0));
    assert_eq!(cached_compile(&mut cache, &main, &opts).unwrap(), r);
    assert_eq!(cache.stats(), stats(4, 5, 0));
    let mut flagged = opts.clone();
    flagged.frontend_flags.push(p.flag.to_string());
    assert_eq!(cached_compile(&mut cache, &main, &flagged).unwrap(), r);
    assert_eq!(cache.stats(), stats(4, 6, 0));
    let mut o0_elsewhere = o0.clone();
    o0_elsewhere.build_dir = dir.join("_build-elsewhere");
    assert_eq!(
        cached_compile(&mut cache, &main, &o0_elsewhere).unwrap(),
        r0
    );
    assert_eq!(cache.stats(), stats(4, 7, 0));
    assert_eq!(cached_compile(&mut cache, &main, &o0).unwrap(), r0);
    assert_eq!(cache.stats(), stats(5, 7, 0));
    assert_eq!(cache.len(), 4);
    // A file in the main file's directory that hides a library module
    // the program imports: the error it causes, then the library again.
    std::fs::write(&main, p.main_with_library.replace("WORD", "two")).unwrap();
    let with_library = cached_compile(&mut cache, &main, &opts).unwrap();
    assert_eq!(with_library.1, "hi, two\n");
    assert_eq!(cache.stats(), stats(5, 8, 0));
    let (shadow_name, shadow_text) = p.shadow.split_once('\n').unwrap();
    let shadow = dir.join(shadow_name);
    std::fs::create_dir_all(shadow.parent().unwrap()).unwrap();
    std::fs::write(&shadow, shadow_text).unwrap();
    assert!(cached_compile(&mut cache, &main, &opts).is_err());
    assert_eq!(cache.stats(), stats(5, 8, 1));
    std::fs::remove_dir_all(shadow.parent().unwrap()).unwrap();
    assert_eq!(
        cached_compile(&mut cache, &main, &opts).unwrap(),
        with_library
    );
    assert_eq!(cache.stats(), stats(5, 9, 1));
    // A deleted import: the error, then the module back.
    write("two", "hi, ");
    std::fs::remove_file(&util).unwrap();
    assert!(cached_compile(&mut cache, &main, &opts).is_err());
    assert_eq!(cache.stats(), stats(5, 9, 2));
    write("two", "hi, ");
    assert_eq!(cached_compile(&mut cache, &main, &opts).unwrap(), r);
    assert_eq!(cache.stats(), stats(5, 10, 2));
    assert_eq!(cache.len(), 4);
    // A failed compile drops the result it replaces, and is not kept: the
    // same failure again is compiled again.
    std::fs::write(&main, "this is not a program\n").unwrap();
    assert!(cached_compile(&mut cache, &main, &opts).is_err());
    assert_eq!(cache.stats(), stats(5, 10, 3));
    assert_eq!(cache.len(), 3);
    assert!(cached_compile(&mut cache, &main, &opts).is_err());
    assert_eq!(cache.stats(), stats(5, 10, 4));
    assert_eq!(cache.len(), 3);
    // The edits undone: the same as the first compile.
    std::fs::remove_file(&extra).unwrap();
    write("one", "hello, ");
    assert_eq!(cached_compile(&mut cache, &main, &opts).unwrap(), first);
    assert_eq!(cache.stats(), stats(5, 11, 4));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Runs `f` on a thread with the stack of the compilers.
fn on_compiler_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(cirka_testkit::COMPILER_STACK)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn frontend_cache_cirkalang() {
    on_compiler_stack(|| {
        check_frontend_cache(
            cirka::cache_spec(),
            "cache-cirkalang",
            &CacheProgram {
                main: (
                    "Main.cirka",
                    "module Main;\n\nimport Util;\n\nfn main() -> IO () do {\n  putStrLn (greet \"WORD\")\n}\n",
                ),
                util: (
                    "Util.cirka",
                    "module Util;\n\nfn greet(s : String) -> String { \"PREFIX\" ++ s }\n\n\
                     -- Never matched: a warning (W1231).\n\
                     fn pick(b : Bool) -> Int {\n  match b {\n    _ => 1;\n    True => 2;\n  }\n}\n",
                ),
                extra: "Extra.cirka\nmodule Extra;\n\nfn unused() -> Int { 1 }\n",
                flag: "--syntax=v2",
                main_with_library: "module Main;\n\nimport Util;\nimport Data.Lazy;\n\n\
                                    fn main() -> IO () do {\n  putStrLn (greet \"WORD\")\n}\n",
                shadow: "Data/Lazy.cirka\nmodule Data.Lazy;\n\nthis does not compile\n",
            },
        )
    });
}

#[test]
fn frontend_cache_achc() {
    on_compiler_stack(|| {
        check_frontend_cache(
            achc::cache_spec(),
            "cache-achc",
            &CacheProgram {
                main: (
                    "Main.hs",
                    "module Main where\n\nimport Util (greet)\n\nmain :: IO ()\nmain = putStrLn (greet \"WORD\")\n",
                ),
                util: (
                    "Util.hs",
                    "module Util (greet) where\n\ngreet :: String -> String\ngreet s = \"PREFIX\" ++ s\n\n\
                     -- A field left out: a warning (W0617).\n\
                     data R = R { rf :: Int, rg :: Int }\n\nr :: R\nr = R { rf = 1 }\n",
                ),
                extra: "Extra.hs\nmodule Extra where\n\nunused :: Int\nunused = 1\n",
                flag: "--ownership=warn",
                main_with_library: "module Main where\n\nimport Util (greet)\nimport Data.Function ()\n\n\
                                    main :: IO ()\nmain = putStrLn (greet \"WORD\")\n",
                shadow: "Data/Function.hs\nmodule Data.Function where\n\nthis does not compile =\n",
            },
        )
    });
}

/// The defined symbols of an object, an archive or (with `-D`) the dynamic
/// symbols of a shared object, as `$CIRKA_NM --defined-only` lists them.
fn defined_symbols(cfg: &cirka_driver::Config, path: &Path, dynamic: bool) -> Vec<String> {
    let mut cmd = Command::new(&cfg.nm);
    if dynamic {
        cmd.arg("-D");
    }
    let out = cmd
        .arg("--defined-only")
        .arg(path)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", cfg.nm));
    assert!(
        out.status.success(),
        "{} {}: {}",
        cfg.nm,
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() == 3).then(|| w[2].to_string())
        })
        .collect()
}

/// The global symbols that an object or an archive defines, sorted
/// (`$CIRKA_NM --defined-only --extern-only`).
fn global_symbols(cfg: &cirka_driver::Config, path: &Path) -> Vec<String> {
    nm_symbols(cfg, path, &["--defined-only", "--extern-only"], 3)
}

/// The global symbols that an object or an archive uses and does not define
/// (`$CIRKA_NM --undefined-only --extern-only`), sorted.
fn undefined_symbols(cfg: &cirka_driver::Config, path: &Path) -> Vec<String> {
    nm_symbols(cfg, path, &["--undefined-only", "--extern-only"], 2)
}

/// The names in the lines of `$CIRKA_NM <flags> <path>` with `words` words
/// (a line of a defined symbol has the value and the type before the name,
/// one of an undefined symbol the type only), sorted and once each.
fn nm_symbols(
    cfg: &cirka_driver::Config,
    path: &Path,
    flags: &[&str],
    words: usize,
) -> Vec<String> {
    let out = Command::new(&cfg.nm)
        .args(flags)
        .arg(path)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {}: {e}", cfg.nm));
    assert!(
        out.status.success(),
        "{} {flags:?} {}: {}",
        cfg.nm,
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    let mut names: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            (w.len() == words).then(|| w[words - 1].to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The ELF members of the `ar` archive `path` (not its symbol table or its
/// table of long names): their names, without the trailing `/` of the GNU
/// format, and their bytes.
fn archive_members(path: &Path) -> Vec<(String, Vec<u8>)> {
    let bytes =
        std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    assert_eq!(
        &bytes[..8],
        b"!<arch>\n",
        "{} is not an archive",
        path.display()
    );
    let mut members = Vec::new();
    let mut at = 8;
    while at + 60 <= bytes.len() {
        let header = &bytes[at..at + 60];
        let name = String::from_utf8_lossy(&header[..16]).trim().to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .unwrap_or_else(|e| panic!("{}: a bad member size: {e}", path.display()));
        let body = &bytes[at + 60..at + 60 + size];
        // `/` and `//` (the symbol table and the long names), and `/SYM64/`.
        if body.starts_with(b"\x7fELF") {
            members.push((name.trim_end_matches('/').to_string(), body.to_vec()));
        }
        at += 60 + size + size % 2;
    }
    members
}

/// The types of the section headers of an ELF64 little-endian object.
fn elf_section_types(obj: &[u8]) -> Vec<u32> {
    assert!(
        obj.starts_with(b"\x7fELF") && obj[4] == 2 && obj[5] == 1,
        "not an ELF64 little-endian object"
    );
    let u16_at = |o: usize| u16::from_le_bytes(obj[o..o + 2].try_into().unwrap()) as usize;
    let u32_at = |o: usize| u32::from_le_bytes(obj[o..o + 4].try_into().unwrap());
    let u64_at = |o: usize| u64::from_le_bytes(obj[o..o + 8].try_into().unwrap()) as usize;
    let (shoff, entsize) = (u64_at(0x28), u16_at(0x3a));
    // From 0xff00 sections on, `e_shnum` is 0 and the count is the
    // `sh_size` of section 0 (ELF's extended numbering).
    let num = match u16_at(0x3c) {
        0 if shoff != 0 => u64_at(shoff + 0x20),
        n => n,
    };
    assert!(num > 0, "the object has no section headers");
    (0..num).map(|i| u32_at(shoff + i * entsize + 4)).collect()
}

/// Runs `cmd` (a compiler or a host program) and returns its output.
fn run_cmd(mut cmd: Command, what: &str) -> cirka_testkit::RunOutput {
    cmd.env("CIRKA_LEAK_CHECK", "1");
    let out = cirka_testkit::run_with_stdin(cmd, None)
        .unwrap_or_else(|e| panic!("cannot run {what}: {e}"));
    assert_eq!(out.code, 0, "{what}: {}{}", out.stdout, out.stderr);
    out
}

/// Functions exported to C (FEAT-0313, ADR-248, ADR-249): a CirkaLang
/// library with `export "C" fn`, built as a `staticlib` and a `cdylib`
/// with the release and the debug runtime, linked with a C host
/// (`tests/driver/exports/host.c`). The `cdylib`'s dynamic symbols are the
/// runtime's API and the exports. The host calls the exports (integers,
/// `CInt`, `Float`, an action that allocates, a wrapper with an erased
/// field as a result, nested exports through C, and C called on a thread
/// the runtime started, where `cirka_rt_init` answers -2) from two threads
/// with the leak check on, and nothing is written to stderr. An export
/// called before `cirka_rt_init`, and one that panics (also the inner or
/// the outer one of nested exports), abort with their messages instead of
/// running Cirka code on an uninitialized runtime or returning into C.
#[test]
fn exports_are_called_from_a_c_host() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/exports");
    let src = dir.join("exports.cirka");
    let include = format!(
        "-I{}",
        repo_root().join("crates/cirka-runtime/include").display()
    );
    let linker_defined = ["_init", "_fini", "_edata", "_end", "__bss_start"];
    for rt in ["release", "debug"] {
        let work = cirka_testkit::work_dir("driver-exports", rt);
        let build = |emit: &str, out: &Path| {
            let mut cmd = Command::new(cirka);
            cmd.current_dir(&work)
                .arg("build")
                .arg(format!("--emit={emit}"))
                .arg(format!("--runtime={rt}"))
                .arg(format!("--build-dir={}", work.join(emit).display()))
                .arg("-o")
                .arg(out)
                .arg(&src);
            run_cmd(cmd, &format!("cirka build --emit={emit} --runtime={rt}"));
        };
        let archive = work.join("libexports.a");
        let so_dir = work.join("so");
        std::fs::create_dir_all(&so_dir).unwrap();
        let shared = so_dir.join("libexports.so");
        build("staticlib", &archive);
        build("cdylib", &shared);
        let mut dynamic = defined_symbols(&cfg, &shared, true);
        dynamic.retain(|s| !linker_defined.contains(&s.as_str()));
        dynamic.sort();
        let api = [
            "add",
            "boom",
            "cirka_rt_init",
            "cirka_rt_shutdown",
            "half",
            "inner",
            "on_thread",
            "outer",
            "sum_squares",
            "tagged",
            "twice",
        ];
        assert_eq!(
            dynamic, api,
            "{rt}: the dynamic symbols of the shared object"
        );
        // The archive's globals are the same (ADR-289).
        assert_eq!(
            global_symbols(&cfg, &archive),
            api,
            "{rt}: the global symbols of the archive"
        );
        let link = |name: &str, inputs: &[String]| {
            let exe = work.join(name);
            let mut cmd = Command::new(&cfg.clang);
            cmd.args(["-O2", "-Wall", "-Werror"])
                .arg(&include)
                .arg(dir.join("host.c"))
                .args(inputs)
                .args(["-lm", "-lpthread", "-o"])
                .arg(&exe);
            run_cmd(cmd, &format!("{rt}: linking {name}"));
            exe
        };
        let hosts = [
            link(
                "host-staticlib",
                &["-lm".to_string(), archive.display().to_string()],
            ),
            link(
                "host-cdylib",
                &[
                    format!("-L{}", so_dir.display()),
                    "-lexports".to_string(),
                    format!("-Wl,-rpath,{}", so_dir.display()),
                    // The library calls the host's `host_reenter`.
                    "-rdynamic".to_string(),
                ],
            ),
        ];
        for exe in hosts {
            let name = exe.display().to_string();
            let mut cmd = Command::new(&exe);
            cmd.env_remove("CIRKA_STATS");
            let out = run_cmd(cmd, &format!("{rt}: {name}"));
            assert_eq!(out.stdout, "ok\n", "{rt}: {name}");
            assert_eq!(out.stderr, "", "{rt}: {name}");
            for (arg, msg) in [
                ("uninit", "cirka: add was called before cirka_rt_init\n"),
                (
                    "boom",
                    "cirka: uncaught exception in exported function boom: boom\n",
                ),
                // Nested exports: the message names the export it leaves.
                (
                    "inner",
                    "cirka: uncaught exception in exported function inner: inner\n",
                ),
                (
                    "outer",
                    "cirka: uncaught exception in exported function outer: outer\n",
                ),
            ] {
                let mut cmd = Command::new(&exe);
                cmd.arg(arg).env("CIRKA_LEAK_CHECK", "1");
                let out = cirka_testkit::run_with_stdin(cmd, None)
                    .unwrap_or_else(|e| panic!("cannot run {name} {arg}: {e}"));
                // Aborted (SIGABRT), not an exit code of the program.
                assert!(
                    out.code != 0 && out.code != 1,
                    "{rt}: {name} {arg}: {} {}",
                    out.code,
                    out.stderr
                );
                assert_eq!(out.stdout, "", "{rt}: {name} {arg}");
                assert!(
                    out.stderr.ends_with(msg),
                    "{rt}: {name} {arg}: {}",
                    out.stderr
                );
            }
        }
    }
}

/// Runs `exe arg`, which must abort (not exit with a code of the
/// program) with nothing on stdout and stderr ending with `msg`.
fn expect_abort(exe: &Path, arg: Option<&str>, msg: &str) {
    let mut cmd = Command::new(exe);
    cmd.args(arg)
        .env("CIRKA_LEAK_CHECK", "1")
        .env_remove("CIRKA_STATS");
    let what = format!("{} {}", exe.display(), arg.unwrap_or(""));
    let out = cirka_testkit::run_with_stdin(cmd, None)
        .unwrap_or_else(|e| panic!("cannot run {what}: {e}"));
    assert!(
        out.code != 0 && out.code != 1,
        "{what}: {} {}",
        out.code,
        out.stderr
    );
    assert_eq!(out.stdout, "", "{what}");
    assert!(out.stderr.ends_with(msg), "{what}: {}", out.stderr);
}

/// Exports whose handlers raise (FEAT-0313, ADR-248): CirkaLang has no
/// `raise`, so the handlers are Core, with `Program::exports` set by hand,
/// built as a `staticlib` and linked with `tests/driver/exports/core_host.c`.
/// Without unwinding, `raise` reaches `cirka_raise_abort`, which sees the
/// thread's export; with `--unwind`, the entry's catch-all pad calls
/// `cirka_export_uncaught`, also for a handler whose own `catch` handles
/// one exception and not the next. Each prints the export's message and
/// aborts.
#[test]
fn raising_exports_abort_instead_of_unwinding_into_c() {
    use cirka_core::{CSig, CTy, Export};
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let dir = repo_root().join("tests/driver/exports");
    let include = format!(
        "-I{}",
        repo_root().join("crates/cirka-runtime/include").display()
    );
    let base = "(data Int () (I# Int#))
        (def check (-> Int# Int)
          (lam ((n Int#))
            (case (prim lt n 0) (s Int#) Int
              (0 (con I# () n))
              (_ (prim raise (Int) (cast (con I# () n) Any))))))
        (def raise_h (-> Int# Int#)
          (lam ((n Int#)) (case (check n) (r Int) Int# ((I# v) v))))
        (def main Int# 0)";
    let guard = "(def guard_h (-> Int# Int#)
          (lam ((n Int#))
            (case (prim lt 100 n) (s Int#) Int#
              (0 (let! (r Int (prim catch (Int) (lam ((w Unit#)) (check n))
                                 (lam ((e Any) (w2 Unit#)) (con I# () (prim neg 1)))
                                 unit))
                   (case r (t Int) Int# ((I# v) v))))
              (_ (case (check (prim neg n)) (r Int) Int# ((I# v) v))))))";
    let sig = CSig::scalars(&[CTy::I64], CTy::I64);
    let export = |h: &str| Export {
        symbol: h.to_string(),
        handler: h.to_string(),
        c_sig: sig.clone(),
    };
    for unwind in [false, true] {
        let mode = if unwind { "unwind" } else { "plain" };
        let src = if unwind {
            format!("{base}\n{guard}")
        } else {
            base.to_string()
        };
        let mut p = cirka_core::parse_program(cirka_diagnostics::FileId(0), &src).unwrap();
        p.exports.push(export("raise_h"));
        if unwind {
            p.exports.push(export("guard_h"));
        }
        let mut m = cirka_mir::lower::lower_program(&p)
            .unwrap_or_else(|e| panic!("{mode}: {}", cirka_core::lint::render_errors(&e)));
        cirka_mir::perceus::run(&mut m);
        let errs = cirka_mir::verify::verify_module(&m);
        assert!(
            errs.is_empty(),
            "{mode}: {}",
            cirka_mir::verify::render_errors(&errs)
        );
        assert_eq!(m.catches(), unwind, "{mode}");
        let nopts = cirka_driver::native::NativeOptions {
            runtime: cirka_driver::native::RuntimeKind::Debug,
            unwind,
            ..Default::default()
        };
        let ir = cirka_codegen_llvm::emit(
            &m,
            cirka_codegen_llvm::Options {
                library: true,
                ..nopts.codegen_options()
            },
        );
        assert_eq!(
            ir.contains("call void @cirka_export_uncaught("),
            unwind,
            "{mode}: {ir}"
        );
        let work = cirka_testkit::work_dir("driver-exports-raise", mode);
        let archive = work.join("libraising.a");
        let symbols: Vec<String> = m.exports.iter().map(|x| x.symbol.clone()).collect();
        cirka_driver::native::link_library(
            &cfg,
            &ir,
            &work.join("build"),
            &archive,
            cirka_driver::native::Emit::Staticlib,
            &nopts,
            &symbols,
        )
        .unwrap_or_else(|e| panic!("{mode}: {e}"));
        let exe = work.join("host");
        let mut cmd = Command::new(&cfg.clang);
        cmd.args(["-O2", "-Wall", "-Werror"])
            .args(unwind.then_some("-DWITH_GUARD"))
            .arg(&include)
            .arg(dir.join("core_host.c"))
            .arg(&archive)
            .args(["-lm", "-lpthread", "-o"])
            .arg(&exe);
        run_cmd(cmd, &format!("{mode}: linking the host"));
        let mut cmd = Command::new(&exe);
        cmd.env_remove("CIRKA_STATS");
        let out = run_cmd(cmd, &format!("{mode}: host"));
        assert_eq!(out.stdout, "ok\n", "{mode}");
        assert_eq!(out.stderr, "", "{mode}");
        expect_abort(
            &exe,
            Some("raise"),
            "cirka: uncaught exception in exported function raise_h: uncaught exception\n",
        );
        if unwind {
            expect_abort(
                &exe,
                Some("guard"),
                "cirka: uncaught exception in exported function guard_h: uncaught exception\n",
            );
        }
    }
}

/// Builds `tests/driver/exports/<src>` with `cirka build --emit=staticlib`
/// and the runtime `rt` (with `extra` arguments), links the C host `host`
/// with it (with `cflags`), and returns the host.
fn export_host(src: &str, host: &str, rt: &str, extra: &[String], cflags: &[&str]) -> PathBuf {
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/exports");
    let stem = src.trim_end_matches(".cirka");
    let work = cirka_testkit::work_dir(&format!("driver-exports-{stem}"), &format!("{host}-{rt}"));
    let archive = work.join(format!("lib{stem}.a"));
    let mut cmd = Command::new(cirka);
    cmd.current_dir(&work)
        .arg("build")
        .arg("--emit=staticlib")
        .arg(format!("--runtime={rt}"))
        .arg(format!("--build-dir={}", work.join("build").display()))
        .args(extra)
        .arg("-o")
        .arg(&archive)
        .arg(dir.join(src));
    run_cmd(cmd, &format!("cirka build {src} --runtime={rt}"));
    let exe = work.join("host");
    let mut cmd = Command::new(&cfg.clang);
    cmd.args(["-O2", "-Wall", "-Werror"])
        .args(cflags)
        .arg(format!(
            "-I{}",
            repo_root().join("crates/cirka-runtime/include").display()
        ))
        .arg(dir.join(host))
        .arg("-lm")
        .arg(&archive)
        .args(["-lm", "-lpthread", "-o"])
        .arg(&exe);
    run_cmd(cmd, &format!("{rt}: linking {host}"));
    exe
}

/// Structs and unions by value through exports (FEAT-0313, 08-ffi.md
/// §10.2): `tests/driver/exports/structs.cirka` takes and returns one
/// struct in each System V class (registers, mixed, memory), a pointer to a
/// struct and a union, called by `structs_host.c` with the leak check on,
/// with the release and the debug runtime.
#[test]
fn exports_pass_structs_and_unions_by_value() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    for rt in ["release", "debug"] {
        let exe = export_host("structs.cirka", "structs_host.c", rt, &[], &[]);
        let mut cmd = Command::new(&exe);
        cmd.env_remove("CIRKA_STATS");
        let out = run_cmd(cmd, &format!("{rt}: structs_host"));
        assert_eq!(out.stdout, "ok\n", "{rt}");
        assert_eq!(out.stderr, "", "{rt}");
    }
}

/// The C header of the exports (`build --emit-header`, FEAT-0313,
/// spec-v0.1.1.md §3, 08-ffi.md §10.3). `tests/driver/exports/header.cirka`
/// is built as a `staticlib` with its header, which:
/// - matches the golden file `header_api.h` (blessed with `CIRKA_BLESS=1`);
/// - is the same, byte for byte, in a second build, and for
///   `header_reordered.cirka`, the same program in another order;
/// - compiles as C11 and as C++17 with every warning an error;
/// - lets `header_host.c` call an export of each kind (scalars, a pointer,
///   a struct and a union by value, a function pointer, `void`), linked
///   with the library, with the leak check of the debug runtime on.
#[test]
fn emitted_header_compiles_and_links() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/exports");
    let include = format!(
        "-I{}",
        repo_root().join("crates/cirka-runtime/include").display()
    );
    let work = cirka_testkit::work_dir("driver-exports-header", "debug");
    // Builds `src` in its own directory; returns the header and the archive.
    let build = |case: &str, src: &str| {
        let out = work.join(case);
        std::fs::create_dir_all(&out).unwrap();
        let header = out.join("api.h");
        let archive = out.join("libheader.a");
        let _ = std::fs::remove_file(&header);
        let mut cmd = Command::new(cirka);
        cmd.current_dir(&out)
            .arg("build")
            .arg("--emit=staticlib")
            .arg("--runtime=debug")
            .arg(format!("--build-dir={}", out.join("build").display()))
            .arg("--emit-header")
            .arg(&header)
            .arg("-o")
            .arg(&archive)
            .arg(dir.join(src));
        let r = run_cmd(cmd, &format!("cirka build --emit-header ({case})"));
        // `--emit=staticlib` prints how to link the host (FEAT-1040); nothing else.
        assert!(
            r.stderr
                .lines()
                .all(|l| l.starts_with("note: link the host with: ")),
            "{case}: {}",
            r.stderr
        );
        let text = std::fs::read_to_string(&header)
            .unwrap_or_else(|e| panic!("{case}: {}: {e}", header.display()));
        (text, out, archive)
    };
    let (first, out, archive) = build("first", "header.cirka");
    cirka_testkit::check_expect(&dir.join("header_api.h"), &first).unwrap();
    let (second, _, _) = build("second", "header.cirka");
    assert_eq!(first, second, "the header differs between two builds");
    let (reordered, _, _) = build("reordered", "header_reordered.cirka");
    assert_eq!(
        first, reordered,
        "the header depends on the order of the declarations"
    );
    // The header alone, as C and as C++.
    let header = out.join("api.h");
    for (lang, std) in [("c", "-std=c11"), ("c++", "-std=c++17")] {
        let mut cmd = Command::new(&cfg.clang);
        cmd.args(["-x", lang, std, "-Wall", "-Wextra", "-Werror", "-pedantic"])
            .arg("-fsyntax-only")
            .arg(&include)
            .arg(&header);
        run_cmd(cmd, &format!("compiling the header as {lang}"));
    }
    // A host that includes it.
    let exe = out.join("host");
    let mut cmd = Command::new(&cfg.clang);
    cmd.args([
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-pedantic",
    ])
    .arg(&include)
    .arg(format!("-I{}", out.display()))
    .arg(dir.join("header_host.c"))
    .arg("-lm")
    .arg(&archive)
    .args(["-lm", "-lpthread", "-o"])
    .arg(&exe);
    run_cmd(cmd, "linking header_host.c");
    let mut cmd = Command::new(&exe);
    cmd.env_remove("CIRKA_STATS");
    let r = run_cmd(cmd, "header_host");
    assert_eq!(r.stdout, "ok\n");
    assert_eq!(r.stderr, "");
}

/// `--emit-header` errors are diagnostics, never panics (FEAT-0313): a
/// header that cannot be written (its directory does not exist), the
/// option outside `build`, and a front end that exports nothing to C
/// (aCHC, a Core file).
#[test]
fn emit_header_errors_are_diagnostics() {
    cirka_testkit::init();
    let (achc, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver");
    let work = cirka_testkit::work_dir("driver-exports-header", "errors");
    let run = |bin: &Path, args: &[&str], src: &Path| {
        let mut cmd = Command::new(bin);
        cmd.current_dir(&work)
            .args(args)
            .arg(format!("--build-dir={}", work.join("build").display()))
            .arg(src);
        let out = cirka_testkit::run_with_stdin(cmd, None).unwrap();
        assert!(
            !out.stderr.contains("panicked") && !out.stderr.contains("internal compiler error"),
            "{args:?}: {}",
            out.stderr
        );
        out
    };
    let src = dir.join("exports/header.cirka");
    let missing = work.join("no-such-dir").join("api.h");
    let missing = missing.display().to_string();
    let out = run(
        cirka,
        &[
            "build",
            "--emit=staticlib",
            "--emit-header",
            missing.as_str(),
        ],
        &src,
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr
            .contains(&format!("cannot write the C header {missing}: ")),
        "{}",
        out.stderr
    );
    let out = run(cirka, &["check", "--emit-header", "api.h"], &src);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("option of `build`"), "{}", out.stderr);
    let out = run(
        achc,
        &["build", "--emit=staticlib", "--emit-header", "api.h"],
        &dir.join("library/Answer.hs"),
    );
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(
        out.stderr.contains("achc writes no C header"),
        "{}",
        out.stderr
    );
    assert!(!work.join("api.h").exists());
}

/// The names of the C header (FEAT-0313, spec-v0.1.1.md §3): a name that C
/// cannot read is E1278 (`header_names.cirka`, and export symbols in
/// `header_symbols.cirka`), a function pointer type that C cannot spell
/// or a type nested deeper than the export check looks is E1277
/// (`header_deep_chain.cirka`, never an internal error), function pointers
/// nested 8 levels deep are spelled (`header_deep.cirka`), two different
/// function pointer types or two structs of the same C name are E1279
/// (`header_typedef_clash.cirka`, `clash/`), and no header is written. The
/// same function pointer type made twice is declared once, and `CLong`
/// makes the header check the size of `long` (`header_typedefs.cirka`).
/// Function pointer types nested 16 levels deep through aliases, with 4
/// parameters each, build at once with one `typedef` per level
/// (`header_alias_tower.cirka`, BUG-0199, ADR-290).
#[test]
fn emit_header_names_and_clashes() {
    cirka_testkit::init();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/exports");
    let work = cirka_testkit::work_dir("driver-exports-header", "names");
    // Builds `src` to LLVM IR with `--emit-header`: the run and the header.
    let build = |case: &str, src: &Path| {
        let out = work.join(case);
        std::fs::create_dir_all(&out).unwrap();
        let header = out.join("api.h");
        let _ = std::fs::remove_file(&header);
        let mut cmd = Command::new(cirka);
        cmd.current_dir(&out)
            .arg("build")
            .arg("--emit=llvm")
            .arg(format!("--build-dir={}", out.join("build").display()))
            .arg("--emit-header")
            .arg(&header)
            .arg("-o")
            .arg(out.join("out.ll"))
            .arg(src);
        let r = cirka_testkit::run_with_stdin(cmd, None).unwrap();
        assert!(
            !r.stderr.contains("panicked") && !r.stderr.contains("internal compiler error"),
            "{case}: {}",
            r.stderr
        );
        (r, std::fs::read_to_string(&header).ok())
    };
    let fails = |case: &str, src: &Path, code: &str, count: usize, names: &[&str]| {
        let (r, header) = build(case, src);
        assert_eq!(r.code, 1, "{case}: {}", r.stderr);
        assert_eq!(
            r.stderr.matches(&format!("error[{code}]")).count(),
            count,
            "{case}: {}",
            r.stderr
        );
        for n in names {
            assert!(r.stderr.contains(n), "{case}: no `{n}` in {}", r.stderr);
        }
        assert!(header.is_none(), "{case}: a header was written");
    };
    fails(
        "names",
        &dir.join("header_names.cirka"),
        "E1278",
        2,
        &["`class`", "`x'`"],
    );
    fails(
        "symbols",
        &dir.join("header_symbols.cirka"),
        "E1278",
        2,
        &["`class`", "`size_t`"],
    );
    fails(
        "typedef-clash",
        &dir.join("header_typedef_clash.cirka"),
        "E1279",
        2,
        &["`g_arg0_arg0_fn`", "`Cb_arg0_fn`"],
    );
    fails(
        "record-clash",
        &dir.join("clash/Main.cirka"),
        "E1279",
        1,
        &["`Pt`"],
    );
    fails(
        "deep-chain",
        &dir.join("header_deep_chain.cirka"),
        "E1277",
        1,
        &[
            "its function type is not a C function type",
            "`S0.s`",
            "`S17.cb`",
        ],
    );
    let (r, header) = build("deep", &dir.join("header_deep.cirka"));
    assert_eq!(r.code, 0, "{}", r.stderr);
    let header = header.expect("the header of header_deep.cirka");
    let inner = format!("deep_arg0{}_fn", "_arg0".repeat(7));
    assert!(
        header.contains(&format!("typedef int (*{inner})(int);")),
        "{header}"
    );
    let (r, header) = build("typedefs", &dir.join("header_typedefs.cirka"));
    assert_eq!(r.code, 0, "{}", r.stderr);
    let header = header.expect("the header of header_typedefs.cirka");
    assert_eq!(
        header
            .matches("typedef int (*f_arg0_arg0_fn)(int);")
            .count(),
        1,
        "{header}"
    );
    assert!(
        header.contains("typedef int (*f_arg0_fn)(f_arg0_arg0_fn);"),
        "{header}"
    );
    assert!(header.contains("sizeof(long) == 8"), "{header}");
    assert!(header.contains("#ifndef CIRKA_EXPORT_API_H"), "{header}");
    let (r, header) = build("alias-tower", &dir.join("header_alias_tower.cirka"));
    assert_eq!(r.code, 0, "{}", r.stderr);
    let header = header.expect("the header of header_alias_tower.cirka");
    assert_eq!(header.matches("typedef ").count(), 16, "{header}");
    assert!(
        header.contains(
            "typedef int (*e_arg0_fn)(e_arg0_arg0_fn, e_arg0_arg0_fn, e_arg0_arg0_fn, \
             e_arg0_arg0_fn);"
        ),
        "{header}"
    );
    assert!(header.contains("int e(e_arg0_fn cb);"), "{header}");
}

/// An executable runs exported functions on its own threads only (FEAT-0313,
/// ADR-249): `tests/driver/exports/exe.cirka` calls C
/// (`tests/driver/exports/exe_host.c`, linked with `-Wl,`), which calls the
/// export on a thread it started. The call aborts with a message instead of
/// running Cirka code on a thread the runtime did not set up.
#[test]
fn exports_on_a_c_thread_of_an_executable_abort() {
    cirka_testkit::init();
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/exports");
    let work = cirka_testkit::work_dir("driver-exports-exe", "thread");
    let obj = work.join("exe_host.o");
    let mut cmd = Command::new(&cfg.clang);
    cmd.args(["-O2", "-Wall", "-Werror", "-c"])
        .arg(dir.join("exe_host.c"))
        .arg("-o")
        .arg(&obj);
    run_cmd(cmd, "compiling exe_host.c");
    let exe = work.join("exe");
    let mut cmd = Command::new(cirka);
    cmd.current_dir(&work)
        .arg("build")
        .arg(format!("--build-dir={}", work.join("build").display()))
        .arg(format!("-Wl,{}", obj.display()))
        .arg("-o")
        .arg(&exe)
        .arg(dir.join("exe.cirka"));
    run_cmd(cmd, "cirka build exe.cirka");
    expect_abort(
        &exe,
        None,
        "cirka: add was called on a thread that the Cirka runtime did not start \
         (an executable runs exported functions on its own threads only)\n",
    );
}

/// Library outputs (FEAT-1040, ADR-236..238): `build --emit=obj`,
/// `staticlib` and `cdylib` of a CirkaLang and an aCHC program, with the
/// release and the debug runtime. The object has the module's hidden
/// entries and no `main` or `cirka_main`; the archive defines the runtime's
/// C API as its only global symbols, and the shared object exports that API
/// only. A C host
/// (`tests/driver/library/host.c`) linked with each of them (the object
/// with the library flavour of the runtime, the shared object through an
/// rpath) initializes and shuts the runtime down several times, also from
/// a second thread, with nothing on stderr. The object's link also allocates
/// and releases objects and reads the thread block (`cirka_tls_addr`) on
/// both threads, `CIRKA_STATS=1` counts their allocations, and an object
/// kept on purpose is reported by the debug runtime's leak check. The
/// archive's global definitions are the C API only (ADR-289), so its host
/// cannot call those runtime entries; exports reach them, in
/// `library_host_threads_run_exports`. (The shared object's thread block is
/// reached only through exports as well.)
#[test]
fn library_outputs_link_into_a_c_host() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (achc, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/library");
    let host = dir.join("host.c");
    let include = format!(
        "-I{}",
        repo_root().join("crates/cirka-runtime/include").display()
    );
    // What a `cdylib` may export besides the API: symbols the linker
    // defines for every shared object.
    let linker_defined = ["_init", "_fini", "_edata", "_end", "__bss_start"];
    for (tool, bin, src) in [
        ("cirka", cirka, "answer.cirka"),
        ("achc", achc, "Answer.hs"),
    ] {
        for (rt, kind) in [
            ("release", cirka_driver::native::RuntimeKind::Release),
            ("debug", cirka_driver::native::RuntimeKind::Debug),
        ] {
            let work = cirka_testkit::work_dir("driver-library", &format!("{tool}-{rt}"));
            let build = |emit: &str, out: &Path| {
                let mut cmd = Command::new(bin);
                cmd.current_dir(&work)
                    .arg("build")
                    .arg(format!("--emit={emit}"))
                    .arg(format!("--runtime={rt}"))
                    .arg(format!("--build-dir={}", work.join(emit).display()))
                    .arg("-o")
                    .arg(out)
                    // In the syntax of its header (FEAT-0307).
                    .args(cirka_integration::syntax_flag(&dir.join(src)))
                    .arg(dir.join(src));
                run_cmd(cmd, &format!("{tool} build --emit={emit} --runtime={rt}"));
            };
            let what = format!("{tool} --runtime={rt}");
            let obj = work.join("answer.o");
            let archive = work.join("libanswer.a");
            // Alone in its directory: `-lanswer` finds it, not the archive.
            let so_dir = work.join("so");
            std::fs::create_dir_all(&so_dir).unwrap();
            let shared = so_dir.join("libanswer.so");
            build("obj", &obj);
            build("staticlib", &archive);
            build("cdylib", &shared);

            let syms = defined_symbols(&cfg, &obj, false);
            for s in ["cirka_module_init", "cirka_tls_addr", "cirka_call_1"] {
                assert!(syms.iter().any(|x| x == s), "{what}: {s} in {syms:?}");
            }
            for s in ["main", "cirka_main", "cirka_rt_init"] {
                assert!(!syms.iter().any(|x| x == s), "{what}: {s} in {syms:?}");
            }
            // The archive's only global definitions are the runtime's C API
            // (this module has no exports): ADR-289.
            assert_eq!(
                global_symbols(&cfg, &archive),
                ["cirka_rt_init", "cirka_rt_shutdown"],
                "{what}: the globals of the archive"
            );
            let mut dynamic = defined_symbols(&cfg, &shared, true);
            dynamic.retain(|s| !linker_defined.contains(&s.as_str()));
            dynamic.sort();
            assert_eq!(dynamic, ["cirka_rt_init", "cirka_rt_shutdown"], "{what}");

            // The C host, linked three ways; libm before the Cirka object
            // or archive (BUG-0154). The object's link also uses the thread
            // block from both threads (`-DCIRKA_STATIC`): the archive keeps
            // the runtime's entries local.
            let pic_rt = cirka_driver::native::find_pic_runtime(&cfg, kind).unwrap();
            let link = |name: &str, static_link: bool, inputs: &[String]| {
                let exe = work.join(name);
                let mut cmd = Command::new(&cfg.clang);
                cmd.args(["-O2", "-Wall", "-Werror"])
                    .arg(&include)
                    .args(static_link.then_some("-DCIRKA_STATIC"))
                    .arg(&host)
                    .args(inputs)
                    .args(["-lm", "-lpthread", "-o"])
                    .arg(&exe);
                run_cmd(cmd, &format!("{what}: linking {name}"));
                (exe, static_link)
            };
            let s = |p: &Path| p.display().to_string();
            let lm = || "-lm".to_string();
            let hosts = [
                link("host-obj", true, &[lm(), s(&obj), s(&pic_rt)]),
                // The archive's runtime entries are local (ADR-289): the
                // host reaches the thread block and the allocator through
                // exports only, which `library_host_threads_run_exports`
                // does, so this link has no `-DCIRKA_STATIC`.
                link("host-staticlib", false, &[lm(), s(&archive)]),
                link(
                    "host-cdylib",
                    false,
                    &[
                        format!("-L{}", so_dir.display()),
                        "-lanswer".to_string(),
                        format!("-Wl,-rpath,{}", so_dir.display()),
                    ],
                ),
            ];
            let run_host = |exe: &Path, args: &[&str], stats: bool| {
                let mut cmd = Command::new(exe);
                cmd.args(args);
                // Only the runs that ask for statistics print them, whatever
                // the environment of the test.
                if stats {
                    cmd.env("CIRKA_STATS", "1");
                } else {
                    cmd.env_remove("CIRKA_STATS");
                }
                let out = run_cmd(cmd, &format!("{what}: {} {args:?}", exe.display()));
                assert_eq!(out.stdout, "ok\n", "{what}: {}", exe.display());
                out
            };
            for (exe, static_link) in hosts {
                let name = exe.display();
                // The leak check (debug runtime) finds nothing, and nothing
                // else is written.
                let out = run_host(&exe, &[], false);
                assert_eq!(out.stderr, "", "{what}: {name}");
                // Each last shutdown prints the statistics; the static
                // hosts allocated.
                let out = run_host(&exe, &[], true);
                let allocs: Vec<u64> = out
                    .stderr
                    .lines()
                    .filter_map(|l| l.strip_prefix("cirka-stats: allocs="))
                    .map(|l| l.split(' ').next().unwrap().parse().unwrap())
                    .collect();
                assert!(!allocs.is_empty(), "{what}: {name}: {}", out.stderr);
                if static_link {
                    assert!(
                        allocs.iter().any(|&n| n > 0),
                        "{what}: {name}: {}",
                        out.stderr
                    );
                    // An object kept on purpose: the debug runtime's leak
                    // report sees it, so the check above is live.
                    let out = run_host(&exe, &["leak"], false);
                    if kind == cirka_driver::native::RuntimeKind::Debug {
                        assert!(
                            out.stderr.contains("cirka: 1 objects leaked\n"),
                            "{what}: {name}: {}",
                            out.stderr
                        );
                    } else {
                        assert_eq!(out.stderr, "", "{what}: {name}");
                    }
                }
            }
        }
    }
}

/// Host threads running exports in a library (FEAT-1040, ADR-238,
/// 05-runtime.md §7.1): `tests/driver/library/threads.cirka`, built as a
/// `cdylib` and a `staticlib` with the release and the debug runtime, is
/// called by `tests/driver/library/threads_host.c` from two host threads at
/// once. The `cdylib`'s dynamic symbols are exactly the runtime's C API and
/// the export. Each thread's number (in its block of the runtime) stays the
/// same within the thread and differs between the threads, also through
/// the shared object's TLS. The debug runtime's leak check finds nothing.
/// With `CIRKA_STATS=1`, the first shutdown counts the allocations of the
/// two ended host threads (their end hook), and the second cycle, one call
/// on the main thread, reports only its own.
#[test]
fn library_host_threads_run_exports() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let dir = repo_root().join("tests/driver/library");
    let src = dir.join("threads.cirka");
    let include = format!(
        "-I{}",
        repo_root().join("crates/cirka-runtime/include").display()
    );
    let linker_defined = ["_init", "_fini", "_edata", "_end", "__bss_start"];
    // The calls of each host thread in the first cycle (`CALLS` in the
    // host): each allocates at least once.
    let calls = 1000;
    for rt in ["release", "debug"] {
        let work = cirka_testkit::work_dir("driver-library-threads", rt);
        let build = |emit: &str, out: &Path| {
            let mut cmd = Command::new(cirka);
            cmd.current_dir(&work)
                .arg("build")
                .arg(format!("--emit={emit}"))
                .arg(format!("--runtime={rt}"))
                .arg(format!("--build-dir={}", work.join(emit).display()))
                .arg("-o")
                .arg(out)
                .args(cirka_integration::syntax_flag(&src))
                .arg(&src);
            run_cmd(cmd, &format!("cirka build --emit={emit} --runtime={rt}"));
        };
        let archive = work.join("libthreads.a");
        let so_dir = work.join("so");
        std::fs::create_dir_all(&so_dir).unwrap();
        let shared = so_dir.join("libthreads.so");
        build("staticlib", &archive);
        build("cdylib", &shared);
        let mut dynamic = defined_symbols(&cfg, &shared, true);
        dynamic.retain(|s| !linker_defined.contains(&s.as_str()));
        dynamic.sort();
        assert_eq!(
            dynamic,
            ["cirka_rt_init", "cirka_rt_shutdown", "work"],
            "{rt}: the dynamic symbols of the shared object"
        );
        assert_eq!(
            global_symbols(&cfg, &archive),
            ["cirka_rt_init", "cirka_rt_shutdown", "work"],
            "{rt}: the global symbols of the archive"
        );
        let link = |name: &str, inputs: &[String]| {
            let exe = work.join(name);
            let mut cmd = Command::new(&cfg.clang);
            cmd.args(["-O2", "-Wall", "-Werror"])
                .arg(&include)
                .arg(dir.join("threads_host.c"))
                .args(inputs)
                .args(["-lm", "-lpthread", "-o"])
                .arg(&exe);
            run_cmd(cmd, &format!("{rt}: linking {name}"));
            exe
        };
        let hosts = [
            link(
                "host-cdylib",
                &[
                    format!("-L{}", so_dir.display()),
                    "-lthreads".to_string(),
                    format!("-Wl,-rpath,{}", so_dir.display()),
                ],
            ),
            link(
                "host-staticlib",
                &["-lm".to_string(), archive.display().to_string()],
            ),
        ];
        for exe in hosts {
            let what = format!("{rt}: {}", exe.display());
            // The leak check (debug runtime) finds nothing, and nothing
            // else is written.
            let mut cmd = Command::new(&exe);
            cmd.env_remove("CIRKA_STATS");
            let out = run_cmd(cmd, &what);
            assert_eq!(out.stdout, "ok\n", "{what}");
            assert_eq!(out.stderr, "", "{what}");
            // One report per cycle, each of its own cycle.
            let mut cmd = Command::new(&exe);
            cmd.env("CIRKA_STATS", "1");
            let out = run_cmd(cmd, &what);
            assert_eq!(out.stdout, "ok\n", "{what}");
            let allocs: Vec<u64> = out
                .stderr
                .lines()
                .filter_map(|l| l.strip_prefix("cirka-stats: allocs="))
                .map(|l| l.split(' ').next().unwrap().parse().unwrap())
                .collect();
            assert_eq!(allocs.len(), 2, "{what}: {}", out.stderr);
            assert!(
                allocs[0] >= 2 * calls,
                "{what}: the ended host threads are counted: {}",
                out.stderr
            );
            assert!(
                allocs[1] > 0 && allocs[1] < allocs[0],
                "{what}: the second cycle counts its own only: {}",
                out.stderr
            );
        }
    }
}

/// The archive of `--emit=staticlib` (BUG-0195, BUG-0154, ADR-289): one ELF
/// object, named after the archive, whose only global definitions are the
/// runtime's C API and the exports; with the release and the debug runtime.
/// `tests/driver/library/floor.cirka` calls `floor` of libm and exports
/// `floor_of`.
///
/// - No symbol of the runtime's Rust code (`rust_begin_unwind`,
///   `rust_eh_personality`, mangled names) or of compiler-builtins is
///   global, so a Rust program that links the archive has no duplicate
///   definition; `floor` is undefined, so the host's `-lm` resolves the
///   call, not compiler-builtins' weak `floor`.
/// - No section group (`SHT_GROUP`, COMDAT) remains, so the host's linker
///   cannot merge one of ours with its own.
/// - What the runtime takes from the host's C library and start files
///   (`__cxa_thread_atexit_impl`, `__dso_handle`) stays undefined: the host
///   provides it.
#[test]
fn staticlib_keeps_only_the_api_and_the_exports_global() {
    cirka_testkit::init();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let src = repo_root().join("tests/driver/library/floor.cirka");
    for rt in ["release", "debug"] {
        let work = cirka_testkit::work_dir("driver-staticlib-symbols", rt);
        let archive = work.join("libfloor.a");
        let mut cmd = Command::new(cirka);
        cmd.current_dir(&work)
            .arg("build")
            .arg("--emit=staticlib")
            .arg(format!("--runtime={rt}"))
            .arg(format!("--build-dir={}", work.join("build").display()))
            .arg("-o")
            .arg(&archive)
            .arg(&src);
        run_cmd(cmd, &format!("{rt}: cirka build --emit=staticlib"));

        let globals = global_symbols(&cfg, &archive);
        assert_eq!(
            globals,
            ["cirka_rt_init", "cirka_rt_shutdown", "floor_of"],
            "{rt}: the global definitions of the archive (a `floor` or `rust_*` here is \
             the runtime's symbol leaking out)"
        );
        let undefined = undefined_symbols(&cfg, &archive);
        for sym in ["floor", "__cxa_thread_atexit_impl", "__dso_handle"] {
            assert!(
                undefined.iter().any(|s| s == sym),
                "{rt}: `{sym}` should be undefined in the archive (the host's link resolves \
                 it); undefined: {undefined:?}"
            );
        }

        let members = archive_members(&archive);
        let names: Vec<&str> = members.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["libfloor.o"], "{rt}: the members of the archive");
        let types = elf_section_types(&members[0].1);
        // SHT_GROUP is 17.
        assert!(
            !types.contains(&17),
            "{rt}: the archive's object still has a section group (SHT_GROUP); `--force-group-allocation` \
             of the `-r` link did not take effect"
        );
    }
}
