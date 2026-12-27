//! MIR tests: verifier failures (`tests/mir/fail`) and execution
//! (`tests/mir/*.mir`) on the interpreter, the bytecode VM and natively.

use cirka_diagnostics::FileId;
use cirka_testkit::{Outcome, check_expect, check_expect_with, discover, repo_root, run_suite};

#[test]
fn mir_verifier_failures() {
    let cases = discover(&repo_root().join("tests/mir/fail"), &["mir"]);
    assert!(!cases.is_empty());
    run_suite("mir-fail", &cases, |c| {
        let m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        let errs = cirka_mir::verify::verify_module(&m);
        if errs.is_empty() {
            return Outcome::Fail("verifier accepted an invalid program".into());
        }
        match check_expect(
            &c.sibling("stderr"),
            &cirka_mir::verify::render_errors(&errs),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// Expected exit code from `<case>.exitcode` (default 0).
pub fn expected_exit(c: &cirka_testkit::Case) -> i32 {
    std::fs::read_to_string(c.sibling("exitcode"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

#[test]
fn mir_run_interpreter() {
    let cases = discover(&repo_root().join("tests/mir/run"), &["mir"]);
    assert!(!cases.is_empty());
    run_suite("mir-run-interp", &cases, |c| {
        if c.header.get("skip-backend") == Some("interp") {
            return Outcome::Skip("skip-backend: interp".into());
        }
        let m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        let errs = cirka_mir::verify::verify_module(&m);
        if !errs.is_empty() {
            return Outcome::Fail(cirka_mir::verify::render_errors(&errs));
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let r = match cirka_mir::interp::run(&m, &stdin, u64::MAX) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(e),
        };
        if let Err(e) = check_expect(&c.sibling("stdout"), &r.stdout) {
            return Outcome::Fail(e);
        }
        if r.exit_code != expected_exit(c) {
            return Outcome::Fail(format!(
                "exit code {} (expected {})\nstderr: {}",
                r.exit_code,
                expected_exit(c),
                r.stderr
            ));
        }
        let expect_leak: u64 = c
            .header
            .get("expect-leak")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        if r.leaked != expect_leak {
            return Outcome::Fail(format!(
                "{} objects leaked (expected {expect_leak})",
                r.leaked
            ));
        }
        Outcome::Pass
    });
}

/// The bytecode VM (FEAT-1035, 06-ir.md §2.6): every run test and Perceus
/// test gives the interpreter's output, exit code and leaks, and the same
/// allocation, free and reuse counts. The interpreter is the reference, so
/// what it cannot run (`skip-backend: interp`: threads, the event loop,
/// 10^8 calls) is skipped here too.
#[test]
fn mir_run_vm() {
    let root = repo_root();
    let mut cases = discover(&root.join("tests/mir/run"), &["mir"]);
    cases.extend(discover(&root.join("tests/mir/perceus"), &["mir"]));
    assert!(!cases.is_empty());
    run_suite("mir-run-vm", &cases, |c| {
        match c.header.get("skip-backend") {
            Some("interp") => return Outcome::Skip("skip-backend: interp (no reference)".into()),
            Some("vm") => return Outcome::Skip("skip-backend: vm".into()),
            _ => {}
        }
        let mut m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        if c.path.parent().is_some_and(|d| d.ends_with("perceus")) {
            perceus_pipeline(c, &mut m);
        }
        let errs = cirka_mir::verify::verify_module(&m);
        if !errs.is_empty() {
            return Outcome::Fail(cirka_mir::verify::render_errors(&errs));
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let reference = match cirka_mir::interp::run(&m, &stdin, u64::MAX) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(format!("interpreter: {e}")),
        };
        let r = match cirka_mir::vm::run(&m, &stdin, u64::MAX) {
            Ok(r) => r,
            Err(e) => return Outcome::Fail(format!("vm: {e}")),
        };
        if let Err(e) = same_run(&reference, &r) {
            return Outcome::Fail(e);
        }
        match check_expect(&c.sibling("stdout"), &r.stdout) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// Whether the VM's run `vm` matches the interpreter's `interp`: output,
/// exit code, leaks and the allocation counts.
fn same_run(
    interp: &cirka_mir::interp::RunResult,
    vm: &cirka_mir::interp::RunResult,
) -> Result<(), String> {
    let (a, b) = (&interp.stats, &vm.stats);
    let pairs = [
        ("allocs", a.allocs, b.allocs),
        ("frees", a.frees, b.frees),
        ("reuses", a.reuses, b.reuses),
        ("max_live", a.max_live, b.max_live),
        ("array_copies", a.array_copies, b.array_copies),
        ("leaked", interp.leaked, vm.leaked),
    ];
    for (what, x, y) in pairs {
        if x != y {
            return Err(format!("{what}: interpreter {x}, vm {y}"));
        }
    }
    if interp.stdout != vm.stdout {
        return Err(format!(
            "stdout differs\ninterpreter:\n{}\nvm:\n{}",
            interp.stdout, vm.stdout
        ));
    }
    if interp.stderr != vm.stderr {
        return Err(format!(
            "stderr differs\ninterpreter:\n{}\nvm:\n{}",
            interp.stderr, vm.stderr
        ));
    }
    if interp.exit_code != vm.exit_code || interp.orderly != vm.orderly {
        return Err(format!(
            "exit: interpreter {} (orderly {}), vm {} (orderly {})",
            interp.exit_code, interp.orderly, vm.exit_code, vm.orderly
        ));
    }
    Ok(())
}

#[test]
fn mir_run_native() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let mut cases = discover(&repo_root().join("tests/mir/run"), &["mir"]);
    cases.extend(discover(&repo_root().join("tests/mir/perceus"), &["mir"]));
    run_suite("mir-run-native", &cases, |c| {
        let mut m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        if c.path.parent().is_some_and(|d| d.ends_with("perceus")) {
            perceus_pipeline(c, &mut m);
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let interp_ok = c.header.get("skip-backend") != Some("interp");
        let reference = if interp_ok {
            match cirka_mir::interp::run(&m, &stdin, u64::MAX) {
                Ok(r) => r,
                Err(e) => return Outcome::Fail(format!("interpreter: {e}")),
            }
        } else {
            cirka_mir::interp::RunResult {
                stdout: std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default(),
                stderr: String::new(),
                exit_code: expected_exit(c),
                stats: Default::default(),
                leaked: 0,
                orderly: expected_exit(c) == 0,
            }
        };
        cirka_integration::check_native(&cfg, c, "mir-native", &m, &stdin, &reference, interp_ok)
    });
}

/// The ThreadSanitizer configuration of the `tsan: 1` tests detects races:
/// a program with a deliberate data race (`tests/mir/tsan/race.mir`) is
/// reported (05-runtime.md §9.7). Skipped where TSan cannot run.
#[test]
fn tsan_reports_a_data_race() {
    use cirka_driver::native::{self, NativeOptions, RuntimeKind};
    cirka_testkit::init();
    let cfg = cirka_driver::Config::from_env();
    if !native::tsan_usable(&cfg) {
        eprintln!("skipped: ThreadSanitizer cannot run here");
        return;
    }
    native::ensure_tsan_runtime_built().unwrap();
    let src = std::fs::read_to_string(repo_root().join("tests/mir/tsan/race.mir")).unwrap();
    let m = cirka_mir::parse(FileId(0), &src).expect("parse");
    let work = cirka_testkit::work_dir("mir-tsan", "race");
    let exe = work.join("prog");
    let opts = NativeOptions {
        runtime: RuntimeKind::Tsan,
        ..Default::default()
    };
    native::build_mir(&cfg, &m, &work, &exe, &opts).unwrap();
    let out = std::process::Command::new(&exe)
        .env("TSAN_OPTIONS", "halt_on_error=1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("WARNING: ThreadSanitizer: data race"),
        "no race reported (status {:?}):\n{stderr}",
        out.status
    );
    assert!(!out.status.success());
}

/// A thread still running at the end of `main` does not keep the process
/// alive, and the leak check of the debug runtime says that it could not
/// run (`tests/mir/exit/running_thread.mir`, 05-runtime.md §9.1).
#[test]
fn leak_check_skipped_with_running_threads() {
    use cirka_driver::native::{self, NativeOptions, RuntimeKind};
    cirka_testkit::init();
    native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let src =
        std::fs::read_to_string(repo_root().join("tests/mir/exit/running_thread.mir")).unwrap();
    let m = cirka_mir::parse(FileId(0), &src).expect("parse");
    let work = cirka_testkit::work_dir("mir-exit", "running_thread");
    let exe = work.join("prog");
    let opts = NativeOptions {
        runtime: RuntimeKind::Debug,
        ..Default::default()
    };
    native::build_mir(&cfg, &m, &work, &exe, &opts).unwrap();
    let out = std::process::Command::new(&exe)
        .env("CIRKA_LEAK_CHECK", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "status {:?}:\n{stderr}", out.status);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "main ends\n");
    assert!(
        stderr.contains("cirka: leak check skipped: 1 threads still running"),
        "{stderr}"
    );
}

/// The hand-written binary-trees benchmark (FEAT-0016) stays valid: it
/// verifies, runs leak-free in the interpreter at a small depth and matches
/// the Rust baseline's output.
#[test]
fn bench_binary_trees_mir() {
    let root = repo_root();
    for (path, perceus) in [
        ("bench/binary-trees/mir/main.mir", false),
        ("bench/binary-trees/mir-perceus/main.mir", true),
    ] {
        check_binary_trees(&std::fs::read_to_string(root.join(path)).unwrap(), perceus);
    }
}

fn check_binary_trees(src: &str, perceus: bool) {
    let mut m = cirka_mir::parse(FileId(0), src).expect("parse");
    if perceus {
        cirka_mir::perceus::run(&mut m);
    }
    let errs = cirka_mir::verify::verify_module(&m);
    assert!(
        errs.is_empty(),
        "{}",
        cirka_mir::verify::render_errors(&errs)
    );
    let r = cirka_mir::interp::run_with_args(&m, &["6"], b"", u64::MAX).unwrap();
    assert_eq!(r.exit_code, 0, "{}", r.stderr);
    assert_eq!(r.leaked, 0);
    // The bytecode VM runs it the same way (FEAT-1035).
    let v = cirka_mir::vm::run_with_args(&m, &["6"], b"", u64::MAX).unwrap();
    same_run(&r, &v).unwrap();
    let expected = "\
stretch tree of depth 7\t check: 255
64\t trees of depth 4\t check: 1984
16\t trees of depth 6\t check: 2032
long lived tree of depth 6\t check: 127
";
    assert_eq!(r.stdout, expected);
}

/// Whose `.stdout` a [`run_checked`] run compares with.
///
/// A run of a transformed copy of a module (dup/drop stripped and
/// re-inserted, parameters made owned) must never write the expected output:
/// in a bless run it would store its own, possibly wrong, output, and the
/// suite that owns the file would write the right one back later, so the
/// bless patch would not show it (BUG-0330).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    /// The suite owns the `.stdout`: a bless run may rewrite it.
    Owner,
    /// The module is a copy of one another suite owns: compare only.
    Copy,
}

/// Runs a module (after Perceus) in the interpreter and checks the case's
/// expected stdout / exit code and that nothing leaks. `bless` is the bless
/// flag of the run; it takes effect only with [`Expect::Owner`].
fn run_checked(
    c: &cirka_testkit::Case,
    m: &cirka_mir::Module,
    expect: Expect,
    bless: bool,
) -> Outcome {
    let errs = cirka_mir::verify::verify_module(m);
    if !errs.is_empty() {
        return Outcome::Fail(format!(
            "{}\n{}",
            cirka_mir::verify::render_errors(&errs),
            cirka_mir::print_module(m)
        ));
    }
    let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
    let r = match cirka_mir::interp::run(m, &stdin, u64::MAX) {
        Ok(r) => r,
        Err(e) => return Outcome::Fail(e),
    };
    let write = bless && expect == Expect::Owner;
    if let Err(e) = check_expect_with(&c.sibling("stdout"), &r.stdout, write) {
        return Outcome::Fail(match expect {
            Expect::Owner => e,
            // CIRKA_BLESS does not update the expectation of a copy.
            Expect::Copy => e.replace(
                "(set CIRKA_BLESS=1 to update)",
                "(a copy of the module: bless the suite that owns the file)",
            ),
        });
    }
    if r.exit_code != expected_exit(c) {
        return Outcome::Fail(format!("exit code {} (stderr: {})", r.exit_code, r.stderr));
    }
    if r.leaked != 0 {
        return Outcome::Fail(format!(
            "{} objects leaked\n{}",
            r.leaked,
            cirka_mir::print_module(m)
        ));
    }
    Outcome::Pass
}

/// `pipeline: rc` = dup/drop insertion only (no borrow inference, reuse or
/// fusion); otherwise the whole Perceus pipeline.
fn perceus_pipeline(c: &cirka_testkit::Case, m: &mut cirka_mir::Module) {
    if c.header.get("pipeline") == Some("rc") {
        cirka_mir::perceus::insert_rc(m);
    } else {
        cirka_mir::perceus::run(m);
    }
}

/// Perceus snapshots (FEAT-0020): `tests/mir/perceus/*.mir` contain no
/// dup/drop; the annotated output is compared with `.out` and the program
/// must run leak-free.
#[test]
fn mir_perceus() {
    let cases = discover(&repo_root().join("tests/mir/perceus"), &["mir"]);
    assert!(!cases.is_empty());
    run_suite("mir-perceus", &cases, |c| {
        let mut m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        perceus_pipeline(c, &mut m);
        if let Err(e) = check_expect(&c.sibling("out"), &cirka_mir::print_module(&m)) {
            return Outcome::Fail(e);
        }
        run_checked(c, &m, Expect::Owner, cirka_testkit::bless())
    });
}

/// Every hand-annotated run test still works after stripping its dup/drop
/// and re-inserting them with Perceus.
#[test]
fn mir_perceus_roundtrip() {
    let cases = discover(&repo_root().join("tests/mir/run"), &["mir"]);
    run_suite("mir-perceus-roundtrip", &cases, |c| {
        if c.header.get("skip-backend") == Some("interp") || c.header.get("expect-leak").is_some() {
            return Outcome::Skip("not applicable".into());
        }
        let mut m = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        cirka_mir::perceus::strip_rc(&mut m);
        cirka_mir::perceus::run(&mut m);
        run_checked(c, &m, Expect::Copy, cirka_testkit::bless())
    });
}

/// Borrow inference (FEAT-0021): every run test and Perceus snapshot input,
/// with its hand-written ownership removed (all parameters owned, no
/// dup/drop), runs leak-free after borrow inference + Perceus and executes
/// no more dup/drop operations than with Perceus alone. The counts are
/// written to `_build/borrow-inference.txt`.
#[test]
fn mir_borrow_inference() {
    let root = repo_root();
    let mut cases = discover(&root.join("tests/mir/run"), &["mir"]);
    cases.extend(discover(&root.join("tests/mir/perceus"), &["mir"]));
    let report = std::sync::Mutex::new(Vec::new());
    run_suite("mir-borrow", &cases, |c| {
        if c.header.get("skip-backend") == Some("interp") || c.header.get("expect-leak").is_some() {
            return Outcome::Skip("not applicable".into());
        }
        let mut base = match cirka_mir::parse(FileId(0), &c.source()) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(format!("parse error: {}", e.message)),
        };
        cirka_mir::perceus::strip_rc(&mut base);
        for f in &mut base.funcs {
            for p in &mut f.params {
                p.own = cirka_mir::Own::Owned;
            }
        }
        let mut plain = base.clone();
        cirka_mir::perceus::insert_rc(&mut plain);
        let mut inferred = base;
        cirka_mir::borrow::infer_borrow(&mut inferred);
        cirka_mir::perceus::insert_rc(&mut inferred);
        if let Outcome::Fail(e) = run_checked(c, &inferred, Expect::Copy, cirka_testkit::bless()) {
            return Outcome::Fail(e);
        }
        if let Outcome::Fail(e) = run_checked(c, &plain, Expect::Copy, cirka_testkit::bless()) {
            // In-place primitives (array_set) need a unique object; with
            // every parameter owned the caller must dup it, so only the
            // inferred version can run.
            if e.contains("on a shared object") {
                report
                    .lock()
                    .unwrap()
                    .push(format!("{}: (needs borrowing) -> ok", c.name));
                return Outcome::Pass;
            }
            return Outcome::Fail(e);
        }
        let ops = |m: &cirka_mir::Module| {
            cirka_mir::interp::run(m, &[], u64::MAX)
                .map(|r| r.stats.rc_ops)
                .unwrap_or(0)
        };
        let (a, b) = (ops(&plain), ops(&inferred));
        report
            .lock()
            .unwrap()
            .push(format!("{}: {a} -> {b}", c.name));
        if b > a {
            return Outcome::Fail(format!(
                "borrow inference increased dup/drop count: {a} -> {b}"
            ));
        }
        Outcome::Pass
    });
    let mut lines = report.into_inner().unwrap();
    lines.sort();
    let dir = root.join("_build");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("borrow-inference.txt"), lines.join("\n") + "\n");
}

/// FBIP (FEAT-0022): `map` over a unique list allocates nothing new; over a
/// shared list it copies.
#[test]
fn fbip_map_reuses_unique_cells() {
    let src = std::fs::read_to_string(repo_root().join("tests/mir/perceus/map_reuse.mir")).unwrap();
    let mut m = cirka_mir::parse(FileId(0), &src).unwrap();
    cirka_mir::perceus::run(&mut m);
    let errs = cirka_mir::verify::verify_module(&m);
    assert!(
        errs.is_empty(),
        "{}",
        cirka_mir::verify::render_errors(&errs)
    );
    let r = cirka_mir::interp::run(&m, b"", u64::MAX).unwrap();
    assert_eq!(r.stdout, "501500 502500\n");
    assert_eq!(r.leaked, 0);
    // range: 1000 cells (Nil is static). The first map reuses all of them;
    // ys is still used afterwards, so the second map copies 1000 cells.
    assert_eq!(r.stats.reuses, 1000, "{:?}", r.stats);
    assert_eq!(r.stats.allocs, 2000, "{:?}", r.stats);
}

/// BUG-0330: a run of a transformed copy only compares, even in a bless run,
/// while the owner of the `.stdout` rewrites it. Bless is forced by the
/// parameter: `std::env::set_var` is `unsafe`, and the tests of this binary
/// run in parallel, so setting `CIRKA_BLESS` would bless the others too.
#[test]
fn roundtrip_copy_run_never_blesses_but_owner_run_does() {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("cirka-mir-bless-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hello.mir"),
        "extern fn cirka_write_bytes(ptr) -> void\n\nfn main() -> i64 {\nentry:\n  let _ = extern cirka_write_bytes(\"right\\n\")\n  ret 0\n}\n",
    )
    .unwrap();
    let stdout = dir.join("hello.stdout");
    std::fs::write(&stdout, "wrong\n").unwrap();

    let cases = discover(&dir, &["mir"]);
    assert_eq!(cases.len(), 1);
    let c = &cases[0];
    let mut m = cirka_mir::parse(FileId(0), &c.source()).expect("parse");
    cirka_mir::perceus::strip_rc(&mut m);
    cirka_mir::perceus::run(&mut m);

    let copy = run_checked(c, &m, Expect::Copy, true);
    assert!(matches!(copy, Outcome::Fail(_)), "copy run: {copy:?}");
    assert_eq!(std::fs::read(&stdout).unwrap(), b"wrong\n");

    let owner = run_checked(c, &m, Expect::Owner, true);
    assert!(matches!(owner, Outcome::Pass), "owner run: {owner:?}");
    assert_eq!(std::fs::read(&stdout).unwrap(), b"right\n");

    let _ = std::fs::remove_dir_all(&dir);
}
