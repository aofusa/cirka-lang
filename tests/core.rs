//! Common Core tests (FEAT-0030): Lint of valid and invalid programs, and
//! printer/parser round trips.

use cirka_diagnostics::FileId;
use cirka_testkit::{Outcome, check_expect, discover, repo_root, run_suite};

fn parse(c: &cirka_testkit::Case) -> Result<cirka_core::Program, String> {
    cirka_core::parse_program(FileId(0), &c.source()).map_err(|d| {
        let mut sm = cirka_diagnostics::SourceMap::new();
        sm.add(c.name.clone(), c.source());
        cirka_diagnostics::render(&d, &sm, cirka_diagnostics::Style::Plain)
    })
}

/// Every program under tests/core/run passes Lint and survives
/// print → parse → print unchanged.
#[test]
fn core_lint_ok_and_roundtrip() {
    let cases = discover(&repo_root().join("tests/core/run"), &["core"]);
    assert!(!cases.is_empty());
    run_suite("core-lint-ok", &cases, |c| {
        let p = match parse(c) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(e),
        };
        let errs = cirka_core::lint::lint_program(&p);
        if !errs.is_empty() {
            return Outcome::Fail(cirka_core::lint::render_errors(&errs));
        }
        let text = cirka_core::print_program(&p);
        let p2 = match cirka_core::parse_program(FileId(0), &text) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(format!("reparse: {}\n{text}", e.message)),
        };
        let errs = cirka_core::lint::lint_program(&p2);
        if !errs.is_empty() {
            return Outcome::Fail(format!(
                "{}\n{text}",
                cirka_core::lint::render_errors(&errs)
            ));
        }
        let text2 = cirka_core::print_program(&p2);
        if text != text2 {
            return Outcome::Fail(cirka_testkit::line_diff(&text, &text2));
        }
        Outcome::Pass
    });
}

/// Every program under tests/core/fail is rejected by Lint with the
/// messages in its `.stderr`.
#[test]
fn core_lint_failures() {
    let cases = discover(&repo_root().join("tests/core/fail"), &["core"]);
    assert!(!cases.is_empty());
    run_suite("core-lint-fail", &cases, |c| {
        let out = match parse(c) {
            Ok(p) => {
                let errs = cirka_core::lint::lint_program(&p);
                if errs.is_empty() {
                    return Outcome::Fail("Lint accepted the program".into());
                }
                cirka_core::lint::render_errors(&errs)
            }
            Err(e) => e,
        };
        match check_expect(&c.sibling("stderr"), &out) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// `p` as every build has it before Core → MIR, whatever the optimization
/// level: without what `main` does not reach and with its `cleanup`s
/// replaced (06-ir.md §1.8).
fn resolved(mut p: cirka_core::Program) -> Result<cirka_core::Program, String> {
    cirka_core::opt::resolve_cleanups(&mut p).map_err(|e| e.message)?;
    Ok(p)
}

/// The exit code of a run test (`.exitcode`, 0 without one).
fn expected_exit(c: &cirka_testkit::Case) -> i32 {
    std::fs::read_to_string(c.sibling("exitcode"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// Core → MIR → Perceus for every program in tests/core/run, unoptimized
/// ([`resolved`] only): the MIR verifies, the interpreter prints `.stdout`
/// without leaks and exits with `.exitcode`, and native code (debug and
/// release runtimes) agrees with the interpreter (FEAT-0031).
/// A test with a `<name>.c` is linked with it (FEAT-0047); one the
/// interpreter cannot run (`; skip-backend: interp`, C callbacks) is
/// checked against `.stdout` natively only.
#[test]
fn core_run() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let cases = discover(&repo_root().join("tests/core/run"), &["core"]);
    run_suite("core-run", &cases, |c| {
        let p = match parse(c).and_then(resolved) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(e),
        };
        let link = match cirka_integration::c_helper(&cfg, c, "core-native") {
            Ok(l) => l,
            Err(e) => return Outcome::Fail(e),
        };
        let libs = cirka_integration::helper_libraries(c, "core-native");
        let mut m = match cirka_mir::lower::lower_program(&p) {
            Ok(m) => m,
            Err(errs) => return Outcome::Fail(cirka_core::lint::render_errors(&errs)),
        };
        cirka_mir::perceus::run(&mut m);
        let errs = cirka_mir::verify::verify_module(&m);
        if !errs.is_empty() {
            return Outcome::Fail(format!(
                "{}\n{}",
                cirka_mir::verify::render_errors(&errs),
                cirka_mir::print_module(&m)
            ));
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        if c.header.get("skip-backend") == Some("interp") {
            let r = cirka_mir::interp::RunResult {
                stdout: std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default(),
                stderr: String::new(),
                exit_code: expected_exit(c),
                stats: Default::default(),
                leaked: 0,
                orderly: expected_exit(c) == 0,
            };
            return cirka_integration::check_native_linked(
                &cfg,
                c,
                "core-native",
                &m,
                &stdin,
                &r,
                false,
                true,
                &link,
            );
        }
        let r = match cirka_mir::interp::run_linked(&m, &libs, &stdin, u64::MAX) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(format!("{e}\n{}", cirka_mir::print_module(&m))),
        };
        if let Err(e) = check_expect(&c.sibling("stdout"), &r.stdout) {
            return Outcome::Fail(e);
        }
        if r.exit_code != expected_exit(c) {
            return Outcome::Fail(format!(
                "exit code {} (expected {})\n{}",
                r.exit_code,
                expected_exit(c),
                r.stderr
            ));
        }
        if r.leaked != 0 {
            return Outcome::Fail(format!(
                "{} objects leaked\n{}",
                r.leaked,
                cirka_mir::print_module(&m)
            ));
        }
        cirka_integration::check_native_linked(
            &cfg,
            c,
            "core-native",
            &m,
            &stdin,
            &r,
            true,
            true,
            &link,
        )
    });
}

/// The MIR of every program in tests/core/run survives print → parse →
/// print unchanged and verifies after parsing: the MIR text covers what
/// Core produces (C aggregates, signatures and extern kinds, FEAT-0047).
#[test]
fn core_mir_roundtrip() {
    let cases = discover(&repo_root().join("tests/core/run"), &["core"]);
    run_suite("core-mir-roundtrip", &cases, |c| {
        let p = match parse(c).and_then(resolved) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(e),
        };
        let mut m = match cirka_mir::lower::lower_program(&p) {
            Ok(m) => m,
            Err(errs) => return Outcome::Fail(cirka_core::lint::render_errors(&errs)),
        };
        cirka_mir::perceus::run(&mut m);
        let text = cirka_mir::print_module(&m);
        let m2 = match cirka_mir::parse(FileId(0), &text) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("reparse: {}\n{text}", e.message)),
        };
        let errs = cirka_mir::verify::verify_module(&m2);
        if !errs.is_empty() {
            return Outcome::Fail(format!(
                "{}\n{text}",
                cirka_mir::verify::render_errors(&errs)
            ));
        }
        let text2 = cirka_mir::print_module(&m2);
        if text != text2 {
            return Outcome::Fail(cirka_testkit::line_diff(&text, &text2));
        }
        Outcome::Pass
    });
}

/// Interprets `p` after Core→MIR and Perceus, with the C helper's
/// library `libs` ([`cirka_integration::helper_libraries`]).
fn interp_core(
    p: &cirka_core::Program,
    libs: &[std::path::PathBuf],
    stdin: &[u8],
) -> Result<cirka_mir::interp::RunResult, String> {
    let m = mir_of(p)?;
    cirka_mir::interp::run_linked(&m, libs, stdin, u64::MAX).map_err(|e| e.to_string())
}

/// The verified MIR of `p` after Core→MIR and Perceus.
fn mir_of(p: &cirka_core::Program) -> Result<cirka_mir::Module, String> {
    let p = resolved(p.clone())?;
    let mut m =
        cirka_mir::lower::lower_program(&p).map_err(|e| cirka_core::lint::render_errors(&e))?;
    cirka_mir::perceus::run(&mut m);
    let errs = cirka_mir::verify::verify_module(&m);
    if !errs.is_empty() {
        return Err(cirka_mir::verify::render_errors(&errs));
    }
    Ok(m)
}

/// The Core simplifier (FEAT-0033) keeps the results of every program in
/// tests/core/run (stdout, exit code, no leaks, Lint after each pass) and
/// never increases the number of allocations; `opt_inline` must get
/// strictly fewer, and a program with `; opt-max-allocs: N` at most `N`
/// (FEAT-0081). The counts are written to `_build/core-opt-allocs.txt`.
/// A program the interpreter cannot run (C callbacks) is checked natively
/// after optimization instead.
#[test]
fn core_opt_reduces_allocations() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let cases = discover(&repo_root().join("tests/core/run"), &["core"]);
    let table = std::sync::Mutex::new(Vec::new());
    run_suite("core-opt", &cases, |c| {
        let p = match parse(c) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(e),
        };
        let link = match cirka_integration::c_helper(&cfg, c, "core-opt") {
            Ok(l) => l,
            Err(e) => return Outcome::Fail(e),
        };
        let libs = cirka_integration::helper_libraries(c, "core-opt");
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        if c.header.get("skip-backend") == Some("interp") {
            let mut q = p.clone();
            if let Err(e) = cirka_core::opt::optimize_with_stats(&mut q) {
                return Outcome::Fail(e.message);
            }
            let m = match mir_of(&q) {
                Ok(m) => m,
                Err(e) => return Outcome::Fail(format!("{e}\n{}", cirka_core::print_program(&q))),
            };
            let r = cirka_mir::interp::RunResult {
                stdout: std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default(),
                stderr: String::new(),
                exit_code: expected_exit(c),
                stats: Default::default(),
                leaked: 0,
                orderly: expected_exit(c) == 0,
            };
            return cirka_integration::check_native_linked(
                &cfg,
                c,
                "core-opt-native",
                &m,
                &stdin,
                &r,
                false,
                true,
                &link,
            );
        }
        let before = match interp_core(&p, &libs, &stdin) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(e),
        };
        let mut q = p.clone();
        let st = match cirka_core::opt::optimize_with_stats(&mut q) {
            Ok(st) => st,
            Err(e) => return Outcome::Fail(e.message),
        };
        let after = match interp_core(&q, &libs, &stdin) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(format!("{e}\n{}", cirka_core::print_program(&q))),
        };
        if (&after.stdout, after.exit_code) != (&before.stdout, before.exit_code) {
            return Outcome::Fail(format!(
                "optimized program differs (exit {} vs {})\n{}",
                after.exit_code,
                before.exit_code,
                cirka_testkit::line_diff(&before.stdout, &after.stdout)
            ));
        }
        if after.leaked != 0 {
            return Outcome::Fail(format!(
                "{} objects leaked after optimization",
                after.leaked
            ));
        }
        let (a0, a1) = (before.stats.allocs, after.stats.allocs);
        table.lock().unwrap().push(format!(
            "{:<16} allocs {a0:>8} -> {a1:>8}  ({st:?})",
            c.name
        ));
        if a1 > a0 || (c.name == "opt_inline" && a1 >= a0) {
            return Outcome::Fail(format!("allocations {a0} -> {a1}"));
        }
        if let Some(m) = c.header.get("opt-max-allocs") {
            match m.trim().parse::<u64>() {
                Ok(m) if a1 > m => {
                    return Outcome::Fail(format!(
                        "{a1} allocations after optimization (opt-max-allocs: {m})"
                    ));
                }
                Ok(_) => {}
                Err(_) => return Outcome::Fail(format!("bad opt-max-allocs: {m}")),
            }
        }
        Outcome::Pass
    });
    let mut t = table.into_inner().unwrap();
    t.sort();
    let out = repo_root().join("_build/core-opt-allocs.txt");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    std::fs::write(out, t.join("\n") + "\n").unwrap();
}

/// `stderr` with `prefix` (the interpreter's `panic: `, a native program's
/// name) shown as `<prog>: `.
fn normalize_prog(stderr: &str, prefix: &str) -> String {
    stderr
        .lines()
        .map(|l| match l.strip_prefix(prefix) {
            Some(rest) => format!("<prog>: {rest}\n"),
            None => format!("{l}\n"),
        })
        .collect()
}

/// The uncaught-exception hook (FEAT-0145, 05-runtime.md §6.5) of every
/// program in tests/core/hook, named by its `; uncaught-hook:` header (the
/// text form has no field for it). Unoptimized and optimized, the hook
/// stays, and the interpreter prints `.stdout` and `.stderr` (its
/// `panic: ` shown as `<prog>: `) and exits with `.exitcode`, leaving
/// objects only where the program ended without unwinding with a code
/// other than 0 (the rule of the aCHC tests). Native code (debug and
/// release runtimes) agrees, its stderr included. `; skip-backend:
/// interp` (C callbacks, threads): native code alone is checked against
/// the files, its leaks only when it exits with 0.
#[test]
fn core_uncaught_hook() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let cases = discover(&repo_root().join("tests/core/hook"), &["core"]);
    assert!(!cases.is_empty());
    run_suite("core-hook", &cases, |c| {
        let mut p = match parse(c) {
            Ok(p) => p,
            Err(e) => return Outcome::Fail(e),
        };
        let Some(hook) = c.header.get("uncaught-hook") else {
            return Outcome::Fail("no `uncaught-hook` header".into());
        };
        p.uncaught_hook = Some(hook.to_string());
        let errs = cirka_core::lint::lint_program(&p);
        if !errs.is_empty() {
            return Outcome::Fail(cirka_core::lint::render_errors(&errs));
        }
        for (suite, optimize) in [("core-hook-native", false), ("core-hook-opt-native", true)] {
            let mut q = match resolved(p.clone()) {
                Ok(q) => q,
                Err(e) => return Outcome::Fail(e),
            };
            if optimize && let Err(e) = cirka_core::opt::optimize(&mut q) {
                return Outcome::Fail(e.message);
            }
            if q.uncaught_hook.as_deref() != Some(hook) {
                return Outcome::Fail(format!(
                    "[{suite}] the hook is gone\n{}",
                    cirka_core::print_program(&q)
                ));
            }
            let m = match mir_of(&q) {
                Ok(m) => m,
                Err(e) => return Outcome::Fail(format!("[{suite}] {e}")),
            };
            let interp_ok = c.header.get("skip-backend") != Some("interp");
            let r = if interp_ok {
                match cirka_mir::interp::run(&m, &[], u64::MAX) {
                    Ok(r) => r,
                    Err(e) => return Outcome::Fail(format!("[{suite}] {e}")),
                }
            } else {
                cirka_mir::interp::RunResult {
                    stdout: std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default(),
                    stderr: String::new(),
                    exit_code: expected_exit(c),
                    stats: Default::default(),
                    leaked: 0,
                    orderly: false,
                }
            };
            if interp_ok {
                if let Err(e) = check_expect(&c.sibling("stdout"), &r.stdout) {
                    return Outcome::Fail(format!("[{suite}] stdout: {e}"));
                }
                let err = normalize_prog(&r.stderr, "panic: ");
                if let Err(e) = check_expect(&c.sibling("stderr"), &err) {
                    return Outcome::Fail(format!("[{suite}] stderr: {e}"));
                }
                if r.exit_code != expected_exit(c) {
                    return Outcome::Fail(format!(
                        "[{suite}] exit code {} (expected {})",
                        r.exit_code,
                        expected_exit(c)
                    ));
                }
            }
            let leak_check = r.exit_code == 0 || r.orderly;
            if leak_check && r.leaked != 0 {
                return Outcome::Fail(format!("[{suite}] {} objects leaked", r.leaked));
            }
            match cirka_integration::check_native_linked(
                &cfg,
                c,
                suite,
                &m,
                &[],
                &r,
                interp_ok,
                leak_check,
                &[],
            ) {
                Outcome::Pass => {}
                o => return o,
            }
            // The release program, built there, prints what the
            // interpreter does (the check above leaves stderr out).
            let exe = cirka_testkit::work_dir(suite, &c.name).join("prog-release");
            let out = match cirka_testkit::run_with_stdin(std::process::Command::new(&exe), None) {
                Ok(o) => o,
                Err(e) => return Outcome::Fail(format!("[{suite}] {e}")),
            };
            let err = normalize_prog(&out.stderr, "prog-release: ");
            if let Err(e) = check_expect(&c.sibling("stderr"), &err) {
                return Outcome::Fail(format!("[{suite}] native stderr: {e}"));
            }
        }
        Outcome::Pass
    });
}

/// Risk R4 of FEAT-0145: in a program that does not unwind exceptions, an
/// exception whose hook returns 0 (as aCHC's does for `ExitSuccess`) ends
/// the program where it was raised with the objects that `exit 0` leaves
/// there. 100 frames deep, each holding a list cell across its call, the
/// interpreter and native code (the debug runtime, with its leak check)
/// leave as many objects after the hook, which allocates and frees a list
/// of its own and consumes the exception, as after `cirka_exit 0`.
#[test]
fn uncaught_hook_leaves_what_exit_leaves() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let src = |end: &str| {
        format!(
            "(data Int () (I# Int#))
             (data List (a) (Nil) (Cons a (List a)))
             (extern cirka_write_i64 (Int#) Unit#)
             (extern cirka_write_char (Int#) Unit#)
             (extern cirka_exit (Int#) Unit#)
             (def say (-> Int# Unit#)
               (lam ((n Int#))
                 (let! (u Unit# (extern cirka_write_i64 n)) (extern cirka_write_char 10))))
             (def list (-> Int# (List Int))
               (lam ((n Int#))
                 (case n (s Int#) (List Int)
                   (0 (con Nil (Int)))
                   (_ (con Cons (Int) (con I# () n) (list (prim sub n 1)))))))
             (def total (-> (List Int) Int# Int#)
               (lam ((xs (List Int)) (acc Int#))
                 (case xs (s (List Int)) Int#
                   ((Nil) acc)
                   ((Cons y ys) (case y (t Int) Int# ((I# v) (total ys (prim add acc v))))))))
             (def deep (-> Int# Int)
               (lam ((n Int#))
                 (case n (s Int#) Int
                   (0 {end})
                   (_ (let! (c (List Int) (con Cons (Int) (con I# () n) (con Nil (Int))))
                        (case (deep (prim sub n 1)) (r Int) Int
                          ((I# v) (con I# () (prim add v (total c 0))))))))))
             (def hook (-> Any Int#)
               (lam ((e Any))
                 (case (cast e Int) (s Int) Int#
                   ((I# v) (let! (u Unit# (say (total (list v) 0))) 0)))))
             (def main Int# (case (deep 100) (r Int) Int# ((I# v) v)))"
        )
    };
    let mut left = Vec::new();
    for (name, end, stdout) in [
        (
            "exit",
            "(let! (u Unit# (extern cirka_exit 0)) (panic \"unreachable\" Int))",
            "",
        ),
        (
            "hook",
            "(prim raise (Int) (cast (con I# () 10) Any))",
            "55\n",
        ),
    ] {
        let mut p = cirka_core::parse_program(FileId(0), &src(end)).unwrap();
        p.uncaught_hook = Some("hook".into());
        let m = mir_of(&p).unwrap();
        assert_eq!(m.uncaught_hook.is_some(), name == "hook");
        let r = cirka_mir::interp::run(&m, &[], u64::MAX).unwrap();
        assert_eq!((r.exit_code, r.stdout.as_str()), (0, stdout), "{name}");
        let work = cirka_testkit::work_dir("core-hook-r4", name);
        let exe = work.join("prog");
        let opts = cirka_driver::native::NativeOptions {
            runtime: cirka_driver::native::RuntimeKind::Debug,
            ..Default::default()
        };
        cirka_driver::native::build_mir(&cfg, &m, &work, &exe, &opts).unwrap();
        let mut cmd = std::process::Command::new(&exe);
        cmd.env("CIRKA_STATS", "1").env("CIRKA_LEAK_CHECK", "1");
        let out = cirka_testkit::run_with_stdin(cmd, None).unwrap();
        assert_eq!(
            (out.code, out.stdout.as_str()),
            (0, stdout),
            "{name}: {}",
            out.stderr
        );
        let (allocs, frees) = cirka_integration::parse_stats(&out.stderr).unwrap();
        let report = out
            .stderr
            .lines()
            .find(|l| l.ends_with("objects leaked"))
            .map(str::to_string);
        left.push((r.leaked, allocs - frees, report));
    }
    assert!(left[0].0 >= 200, "{left:?}");
    assert_eq!(left[0], left[1]);
}
