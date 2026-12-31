//! The bidirectional FFI examples of `examples/ffi/` (FEAT-1041,
//! docs/design/08-ffi.md §10.4): C, Rust and Python call CirkaLang
//! libraries, and a CirkaLang program calls a C library.
//!
//! Each example has a `build.sh` with the commands a user types. The test
//! runs that script with the variables `CIRKA`, `CC`, `CIRKA_INCLUDE` and
//! `OUT` (a work directory under `_build/test-work/`), then runs what it
//! built with `CIRKA_LEAK_CHECK=1` (the examples build with the debug
//! runtime). A program must exit with 0 and write nothing to stderr (a leak
//! is reported there), and its stdout is compared with the example's
//! `expected/*.stdout` (`CIRKA_BLESS=1` writes them).
//!
//! A case is skipped, with a line `[ffi-examples] skipped <case>: <why>`
//! that the summary counts, only when a tool it needs is not installed
//! (`python3`, `valgrind`). Every other problem is a failure.

use cirka_testkit::{
    Case, Header, Outcome, RunOutput, check_expect, repo_root, run_suite, run_with_stdin,
    valgrind_command, valgrind_errors,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The result of a case: passed (`Ok(None)`), skipped because a tool is
/// missing (`Ok(Some(why))`), or failed.
type CaseResult = Result<Option<String>, String>;

fn example_dir(name: &str) -> PathBuf {
    repo_root().join("examples/ffi").join(name)
}

fn work(case: &str) -> PathBuf {
    cirka_testkit::work_dir("ffi-examples", case)
}

/// The runtime of the examples: the debug one, which the leak check needs.
const DEBUG: &str = "debug";

/// Runs `build.sh` of the example `name` with `OUT` set to `out`.
fn build_example(name: &str, out: &Path) -> Result<(), String> {
    build_in(&example_dir(name), name, out, DEBUG)
}

/// Runs the `build.sh` in `dir` with `OUT` set to `out`, and the variables
/// that its header comment lists. `runtime` (`RUNTIME`) is always set, so
/// that a `RUNTIME` of the outer environment cannot change what is built.
fn build_in(dir: &Path, what: &str, out: &Path, runtime: &str) -> Result<(), String> {
    run_build(dir, what, out, runtime, false)
}

/// Like `build_in`, but from the directory `/` and with `CIRKA`,
/// `CIRKA_INCLUDE` and `OUT` as paths relative to it (the absolute path
/// without its leading `/`). The scripts must make these absolute before
/// they change into their own directory; a user types relative paths.
fn build_in_relative(dir: &Path, what: &str, out: &Path, runtime: &str) -> Result<(), String> {
    run_build(dir, what, out, runtime, true)
}

fn run_build(
    dir: &Path,
    what: &str,
    out: &Path,
    runtime: &str,
    relative: bool,
) -> Result<(), String> {
    let cfg = cirka_driver::Config::from_env();
    let (_, cirka) = cirka_integration::cli_bins();
    let include = repo_root().join("crates/cirka-runtime/include");
    let path = |p: &Path| -> PathBuf {
        if relative {
            p.strip_prefix("/").unwrap_or(p).to_path_buf()
        } else {
            p.to_path_buf()
        }
    };
    let mut cmd = Command::new("sh");
    cmd.arg(dir.join("build.sh"))
        .current_dir(if relative { Path::new("/") } else { out })
        .env("CIRKA", path(cirka))
        .env("CC", &cfg.clang)
        .env("AR", &cfg.ar)
        .env("CIRKA_INCLUDE", path(&include))
        .env("OUT", path(out))
        .env("RUNTIME", runtime);
    clean_cargo_env(&mut cmd);
    let how = if relative { " (relative paths)" } else { "" };
    let r =
        run_with_stdin(cmd, None).map_err(|e| format!("cannot run {what}/build.sh{how}: {e}"))?;
    if r.code != 0 {
        return Err(format!(
            "{what}/build.sh{how} exited with {}:\n{}{}",
            r.code, r.stdout, r.stderr
        ));
    }
    Ok(())
}

/// Removes what the `cargo test` that runs this test sets for itself, so
/// that a `cargo build` of an example (rust_to_cirka) is its own build: the
/// target directory of the outer build, its flags and wrappers, and the
/// variables about its package would else leak into it. `CARGO` (the path of
/// cargo), `CARGO_HOME`, `RUSTUP_HOME` and `RUSTUP_TOOLCHAIN` stay. The
/// script runs the outer cargo (`CARGO=${CARGO:-cargo}`), so the nested build
/// uses the same cargo, and so the same toolchain, as the outer build;
/// rust-toolchain.toml is not consulted for it (the repository's file chose
/// the toolchain of the outer build).
fn clean_cargo_env(cmd: &mut Command) {
    // `CARGO_BUILD_*` covers `CARGO_BUILD_TARGET` (it would move the binary
    // out of target/release/) and `CARGO_BUILD_TARGET_DIR`; `CARGO_TARGET_*`
    // covers `CARGO_TARGET_DIR` and the settings of a target triple.
    const PREFIXES: [&str; 7] = [
        "CARGO_PKG_",
        "CARGO_MANIFEST_",
        "CARGO_CRATE_",
        "CARGO_BIN_",
        "CARGO_PRIMARY_",
        "CARGO_BUILD_",
        "CARGO_TARGET_",
    ];
    const NAMES: [&str; 7] = [
        "RUSTFLAGS",
        "RUSTDOCFLAGS",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_MAKEFLAGS",
    ];
    for (k, _) in std::env::vars_os() {
        // A name that is not UTF-8 cannot be one of the above.
        let Some(name) = k.to_str() else { continue };
        if NAMES.contains(&name) || PREFIXES.iter().any(|p| name.starts_with(p)) {
            cmd.env_remove(name);
        }
    }
}

/// Runs a program of an example with the leak check on (and no statistics).
fn run_program(mut cmd: Command, what: &str) -> Result<RunOutput, String> {
    cmd.env("CIRKA_LEAK_CHECK", "1").env_remove("CIRKA_STATS");
    run_with_stdin(cmd, None).map_err(|e| format!("cannot run {what}: {e}"))
}

/// A program that must exit with 0 and write nothing to stderr (no leak);
/// its stdout is the file `expected`.
fn expect_clean(r: &RunOutput, what: &str, expected: &Path) -> Result<(), String> {
    if r.code != 0 || !r.stderr.is_empty() {
        return Err(format!("{what}: exit {}\n{}{}", r.code, r.stdout, r.stderr));
    }
    // A bless run writes the file, also the first one of an example.
    if let Some(dir) = expected.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    check_expect(expected, &r.stdout).map_err(|e| format!("{what}: {e}"))
}

/// The exit code of a process that aborted (`SIGABRT`), as `exit_code`
/// shows it: 128 + 6.
const ABORTED: i32 = 134;

/// A program whose export panics: it aborts with the message of the
/// export, and prints nothing to stdout.
fn expect_panic(r: &RunOutput, what: &str, sym: &str, text: &str) -> Result<(), String> {
    let head = format!("cirka: uncaught exception in exported function {sym}: ");
    if r.code != ABORTED
        || !r.stdout.is_empty()
        || !r.stderr.contains(&head)
        || !r.stderr.contains(text)
    {
        return Err(format!(
            "{what}: expected an abort (exit {ABORTED}) with `{head}{text}`, got exit {}\n{}{}",
            r.code, r.stdout, r.stderr
        ));
    }
    Ok(())
}

/// Whether `tool --version` runs.
fn tool_runs(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn valgrind_bin() -> String {
    std::env::var("CIRKA_VALGRIND_BIN")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "valgrind".into())
}

/// `examples/ffi/c_to_cirka`: a C program calls a CirkaLang library linked
/// as an archive and as a shared object. The leak check finds nothing, and
/// the panic program aborts with the export's message.
fn c_to_cirka() -> CaseResult {
    let out = work("c_to_cirka");
    build_example("c_to_cirka", &out)?;
    let expected = example_dir("c_to_cirka").join("expected/main.stdout");
    for exe in ["main_static", "main_shared"] {
        let r = run_program(Command::new(out.join(exe)), exe)?;
        expect_clean(&r, exe, &expected)?;
    }
    let r = run_program(Command::new(out.join("panic_main")), "panic_main")?;
    expect_panic(&r, "panic_main", "demo_fail", "demo failure")?;
    Ok(None)
}

/// The static link of `c_to_cirka` with the release runtime under valgrind
/// and `CIRKA_ALLOC=system`: no memory error. The release runtime has its own
/// allocator (the debug one always uses `malloc`), and `CIRKA_ALLOC=system`
/// only changes that one. It has no leak check (`CIRKA_LEAK_CHECK` is the
/// debug runtime's), so valgrind's error check is what this case adds. The
/// build uses relative paths, from `/` (the regression test of the scripts'
/// relative paths).
fn c_to_cirka_valgrind() -> CaseResult {
    let bin = valgrind_bin();
    if !tool_runs(&bin) {
        return Ok(Some(format!("{bin} (CIRKA_VALGRIND_BIN) is not installed")));
    }
    let out = work("c_to_cirka_valgrind");
    build_in_relative(&example_dir("c_to_cirka"), "c_to_cirka", &out, "release")?;
    let mut cmd = valgrind_command(&out.join("main_static"));
    cmd.env("CIRKA_ALLOC", "system");
    let r = run_program(cmd, "valgrind main_static")?;
    // On the case's own thread: the suite's count of runs under valgrind.
    cirka_testkit::note_valgrind_run();
    if let Some(report) = valgrind_errors(&r) {
        return Err(format!("valgrind reported errors:\n{report}"));
    }
    let expected = example_dir("c_to_cirka").join("expected/main.stdout");
    expect_clean(&r, "valgrind main_static", &expected)?;
    Ok(None)
}

/// `examples/ffi/cirka_to_c`: a CirkaLang program calls a C library through
/// the declarations of `cirka bindgen`. The committed `Geom.cirka` is what
/// bindgen writes now (a changed header or generator shows as a diff), and
/// the program runs without a leak.
fn cirka_to_c() -> CaseResult {
    let out = work("cirka_to_c");
    build_example("cirka_to_c", &out)?;
    let dir = example_dir("cirka_to_c");
    let generated = std::fs::read_to_string(out.join("Geom.cirka"))
        .map_err(|e| format!("cirka bindgen wrote no Geom.cirka: {e}"))?;
    check_expect(&dir.join("Geom.cirka"), &generated)
        .map_err(|e| format!("Geom.cirka is not what `cirka bindgen geom.h` writes: {e}"))?;
    let r = run_program(Command::new(out.join("cirka_to_c")), "cirka_to_c")?;
    expect_clean(&r, "cirka_to_c", &dir.join("expected/main.stdout"))?;
    Ok(None)
}

/// `examples/ffi/rust_to_cirka`: a Rust program (its own Cargo project,
/// built offline into temporary target directories) calls the library of
/// `c_to_cirka` through hand-written `extern "C"` declarations, and checks
/// its `#[repr(C)]` struct against the layout in the generated header. It is
/// linked twice, with the shared object and with the static archive
/// (BUG-0195: the runtime's symbols in the archive are local, so they do not
/// clash with those of Rust's std), and both print the same.
fn rust_to_cirka() -> CaseResult {
    let out = work("rust_to_cirka");
    build_example("rust_to_cirka", &out)?;
    let expected = example_dir("rust_to_cirka").join("expected/main.stdout");
    let shared = out.join("target/release/rust_to_cirka");
    let r = run_program(Command::new(&shared), "rust_to_cirka (shared object)")?;
    expect_clean(&r, "rust_to_cirka (shared object)", &expected)?;
    // The shared object is removed first: the program of the static link
    // must not need it.
    std::fs::remove_file(out.join("libdemo.so"))
        .map_err(|e| format!("cannot remove libdemo.so of rust_to_cirka: {e}"))?;
    let exe = out.join("target-static/release/rust_to_cirka");
    let r = run_program(Command::new(&exe), "rust_to_cirka (static archive)")?;
    expect_clean(&r, "rust_to_cirka (static archive)", &expected)?;
    Ok(None)
}

/// `examples/ffi/python_to_cirka`: `python3 -I demo.py` calls the shared
/// object of `c_to_cirka` through `ctypes`, with a `ctypes.Structure` whose
/// size and field offsets it checks against the generated header. The leak
/// check is the Cirka runtime's: what Python allocates does not count.
fn python_to_cirka() -> CaseResult {
    if !tool_runs("python3") {
        return Ok(Some("python3 is not installed".into()));
    }
    let out = work("python_to_cirka");
    build_example("python_to_cirka", &out)?;
    let dir = example_dir("python_to_cirka");
    let mut cmd = Command::new("python3");
    cmd.arg("-I")
        .arg(dir.join("demo.py"))
        .current_dir(&out)
        .env("CIRKA_DEMO_LIB", out.join("libdemo.so"))
        .env("CIRKA_DEMO_HEADER", out.join("demo.h"));
    let r = run_program(cmd, "python3 -I demo.py")?;
    expect_clean(&r, "python3 -I demo.py", &dir.join("expected/main.stdout"))?;
    Ok(None)
}

/// The call-cost benchmark of `bench/ffi/` (FEAT-1041): the C driver (C
/// calls CirkaLang exports) and the CirkaLang program (CirkaLang calls C
/// through `extern`) run with `CIRKA_STATS=1` for N and for 2N calls per run.
/// Their checksums must be the values computed from N (so N is used), and
/// their allocation counts must be equal: nothing is allocated per call. The
/// times (ns per call) are for `bench/ffi/run.sh`; they are not checked.
fn ffi_bench_allocations() -> CaseResult {
    let out = work("ffi_bench");
    build_in(&repo_root().join("bench/ffi"), "bench/ffi", &out, "release")?;
    for prog in ["driver", "cirka_to_c"] {
        let mut counts = Vec::new();
        for n in [1000i64, 2000] {
            let mut cmd = Command::new(out.join(prog));
            cmd.arg(n.to_string())
                .env("CIRKA_STATS", "1")
                .env_remove("CIRKA_LEAK_CHECK");
            let r = run_with_stdin(cmd, None).map_err(|e| format!("cannot run {prog} {n}: {e}"))?;
            if r.code != 0 || !r.stdout.contains("ns/call") {
                return Err(format!(
                    "{prog} {n}: exit {}\n{}{}",
                    r.code, r.stdout, r.stderr
                ));
            }
            // The checksum depends on N, so a program that ignored N (or
            // read it as 0) would fail here, though its counts are equal.
            let sum = n * (n - 1) / 2;
            let want = if prog == "driver" {
                10 * (2 * sum + 3 * n)
            } else {
                5 * (3 * sum + 3 * n)
            };
            let got = r
                .stdout
                .lines()
                .find_map(|l| l.strip_prefix("checksum "))
                .and_then(|v| v.trim().parse::<i64>().ok());
            if got != Some(want) {
                return Err(format!(
                    "{prog} {n}: expected `checksum {want}`, got {got:?}:\n{}",
                    r.stdout
                ));
            }
            let allocs = cirka_integration::stat(&r.stderr, "allocs")
                .ok_or_else(|| format!("{prog} {n}: no statistics:\n{}", r.stderr))?;
            counts.push(allocs);
        }
        eprintln!(
            "[ffi-examples] bench/ffi {prog}: {} allocations at N = 1000, {} at N = 2000",
            counts[0], counts[1]
        );
        if counts[0] != counts[1] {
            return Err(format!(
                "{prog}: {} allocations for 5 runs of 1000 calls, {} for 5 runs of 2000: \
                 something is allocated per call",
                counts[0], counts[1]
            ));
        }
    }
    // The times of one run with the default N, the one run.sh and the README
    // show (it also shows that this N does not overflow the stack). For the
    // memo of FEAT-1041; not checked: the machines of CI differ, and
    // bench/ffi/run.sh is the measurement.
    for prog in ["driver", "cirka_to_c"] {
        let mut cmd = Command::new(out.join(prog));
        cmd.env_remove("CIRKA_LEAK_CHECK").env_remove("CIRKA_STATS");
        let r = run_with_stdin(cmd, None).map_err(|e| format!("cannot run {prog}: {e}"))?;
        if r.code != 0 || !r.stdout.contains("ns/call") {
            return Err(format!(
                "{prog} (default N): exit {}\n{}{}",
                r.code, r.stdout, r.stderr
            ));
        }
        // One write per line, as run_suite does (scripts/test-counts.py).
        for line in r.stdout.lines().filter(|l| l.contains("ns/call")) {
            let line = format!("[ffi-examples] bench/ffi {prog} (default N): {line}\n");
            eprint!("{line}");
        }
    }
    Ok(None)
}

#[test]
fn ffi_examples() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    cirka_driver::native::ensure_pic_runtime_built().unwrap();
    // Built once here, not by the first case that needs it.
    let _ = cirka_integration::cli_bins();
    let names = [
        "c_to_cirka",
        "c_to_cirka_valgrind",
        "cirka_to_c",
        "rust_to_cirka",
        "python_to_cirka",
        "ffi_bench_allocations",
    ];
    let cases: Vec<Case> = names
        .iter()
        .map(|n| Case {
            path: match *n {
                "ffi_bench_allocations" => repo_root().join("bench/ffi"),
                n => example_dir(n.trim_end_matches("_valgrind")),
            },
            name: n.to_string(),
            header: Header::default(),
        })
        .collect();
    run_suite("ffi-examples", &cases, |c| {
        let r = match c.name.as_str() {
            "c_to_cirka" => c_to_cirka(),
            "c_to_cirka_valgrind" => c_to_cirka_valgrind(),
            "cirka_to_c" => cirka_to_c(),
            "rust_to_cirka" => rust_to_cirka(),
            "python_to_cirka" => python_to_cirka(),
            "ffi_bench_allocations" => ffi_bench_allocations(),
            other => Err(format!("unknown case {other}")),
        };
        match r {
            Ok(None) => Outcome::Pass,
            Ok(Some(why)) => Outcome::Skip(why),
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// The programs of [`bug0345_callback_late_repeat`]: the original test, whose
/// thread may or may not yield in `waitScrubbed`, and the two variants that
/// fix the timing either way (tests/cirkalang/run/v010/).
const BUG0345_PROGRAMS: [&str; 3] = [
    "callback_struct_args_late",
    "callback_struct_args_late_yield",
    "callback_struct_args_late_noyield",
];

/// How many times [`bug0345_callback_late_repeat`] runs each executable,
/// unless `CIRKA_BUG0345_RUNS` says otherwise.
const BUG0345_RUNS: usize = 300;

/// The longest one run of a program may take: a hang fails the test instead
/// of the job (the run harness has no such bound).
const BUG0345_RUN_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// BUG-0345: how often the objects a run leaves at exit vary, and that
/// the per-run rule holds on every run. Each of the three programs
/// `callback_struct_args_late{,_yield,_noyield}` is built once for each
/// native configuration that the run harness uses for it (debug, release
/// and, with `-- tsan: 1` where ThreadSanitizer runs, `tsan` and
/// `tsan-system`) and the executable is run N times (300; the environment
/// variable `CIRKA_BUG0345_RUNS` changes it). Every run goes through
/// `cirka_integration::check_native_output`, the checks of
/// `check_native_linked` that `cirkalang_run` applies to a run: the exit
/// code, the stdout of the `.stdout` file, no `ThreadSanitizer` report, no
/// `objects leaked` or `caf_held mismatch`, and `allocs − frees ==
/// caf_held` of that run alone (ADR-423).
///
/// One line per program and configuration shows whether the timing really
/// varies (the failure of BUG-0345 held 2 objects on one run, 3 on
/// another): how many runs held how many objects (`caf_held`), and how
/// many runs left how many unfreed (`allocs − frees`, `leftover`); on a run
/// that passes the two are equal.
///
/// ```text
/// bug0345-repeat <program> <runtime>: runs N, failures F, caf_held {v1: n1, v2: n2}, leftover {v1: n1, v2: n2}
/// ```
///
/// The distribution is not asserted on; the test fails when any run fails
/// (every failure is printed with its program, runtime, run index and
/// reason).
///
/// Time: a run of these programs is a few thread starts and the handshakes
/// of the C helper (no sleeps), a few milliseconds with the debug and
/// release runtimes, a few hundred at most under ThreadSanitizer (the
/// start of its runtime dominates: 3 programs × 2 configurations × 300
/// runs are 1800 starts). That is about 2 to 9 minutes on a CI runner in
/// all, plus 12 builds of the executables (a second or two each) and, on a
/// cold cache, the build of the runtimes; `CIRKA_BUG0345_RUNS` lowers N.
///
/// Ignored: it runs only with the control lines of 10-testing.md §6.2
/// (the way of `ir_hashes`), in the `misc` job:
///
/// ```text
/// ci-shards: misc
/// ci-filter: --release -- --ignored --test-threads=1 bug0345_callback_late_repeat
/// ```
#[test]
#[ignore = "counts how often BUG-0345's runs differ; run by `ci-filter: ... --ignored ... bug0345_callback_late_repeat` (10-testing.md)"]
fn bug0345_callback_late_repeat() {
    use cirka_driver::pipeline::{Options, SourceTests, compile_core};
    use std::collections::BTreeMap;

    const SUITE: &str = "bug0345-repeat";
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let runs_each: usize = std::env::var("CIRKA_BUG0345_RUNS")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| {
            v.trim()
                .parse()
                .unwrap_or_else(|_| panic!("CIRKA_BUG0345_RUNS must be a number, not `{v}`"))
        })
        .unwrap_or(BUG0345_RUNS);
    assert!(runs_each > 0, "CIRKA_BUG0345_RUNS must be at least 1");
    // The output starts with a newline: with `--nocapture` libtest has
    // already printed `test <name> ... ` on the line.
    println!();
    let mut failures: Vec<String> = Vec::new();
    for prog in BUG0345_PROGRAMS {
        let path = repo_root().join(format!("tests/cirkalang/run/v010/{prog}.cirka"));
        let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{prog}: {e}"));
        let c = Case {
            path,
            name: format!("v010/{prog}"),
            header: Header::parse(&src),
        };
        // As `cirkalang_run` has it: no interpreter for these programs, the
        // native runs are compared with the `.stdout` file.
        assert_eq!(c.header.get("skip-backend"), Some("interp"), "{prog}");
        let (core, warnings) =
            cirka_integration::compile_cirka_with(&c.path, SourceTests::Strip, &[])
                .unwrap_or_else(|e| panic!("{prog}: {e}"));
        assert!(
            warnings.is_empty(),
            "{prog}: unexpected warnings:\n{warnings}"
        );
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let want_code: i32 = std::fs::read_to_string(c.expect_file("exitcode"))
            .map(|s| s.trim().parse().unwrap())
            .unwrap_or(0);
        let link_args =
            cirka_integration::c_helper(&cfg, &c, SUITE).unwrap_or_else(|e| panic!("{prog}: {e}"));
        let mut opts = Options::new(&c.name);
        opts.opt_level = 2;
        opts.build_dir = cirka_testkit::work_dir(SUITE, &c.name);
        let mir = match compile_core(core, &c.name, &opts, false) {
            Ok(o) => o.mir,
            Err(ds) => {
                let ms: Vec<String> = ds.into_iter().map(|d| d.message).collect();
                panic!("{prog}: {}", ms.join("\n"));
            }
        };
        let reference = cirka_mir::interp::RunResult {
            stdout: std::fs::read_to_string(c.expect_file("stdout")).unwrap_or_default(),
            stderr: String::new(),
            exit_code: want_code,
            stats: Default::default(),
            leaked: 0,
            orderly: want_code == 0,
        };
        let configs = cirka_integration::native_runs(&cfg, &c).unwrap_or_else(|e| panic!("{e}"));
        if !configs.iter().any(|(_, n, _)| *n == "tsan") {
            // `skipped` with `tsan` on one line: CI's forbidden-skip rule
            // (scripts/test-counts.py --forbid-skip) fails the run, as CI
            // requires ThreadSanitizer.
            println!(
                "bug0345-repeat {prog}: skipped tsan runs: ThreadSanitizer is not usable here"
            );
        }
        for (rt, name, alloc) in configs {
            let (exe, ir) = match cirka_integration::build_native(
                &cfg, &c, SUITE, &mir, &link_args, rt, name,
            ) {
                Ok(x) => x,
                Err(e) => {
                    failures.push(format!("{prog} {name}: build: {e}"));
                    continue;
                }
            };
            let mut failed = 0usize;
            // How many runs held how many objects at exit (`None`: no
            // `caf_held` in the statistics line).
            let mut held: BTreeMap<Option<u64>, usize> = BTreeMap::new();
            // How many runs left how many objects unfreed (`allocs − frees`;
            // `None`: no statistics line, or more frees than allocations).
            let mut left: BTreeMap<Option<u64>, usize> = BTreeMap::new();
            for i in 1..=runs_each {
                let cmd = cirka_integration::native_command(&exe, &c, rt, alloc, false);
                let out = match cirka_testkit::run_with_stdin_timeout(
                    cmd,
                    Some(&stdin),
                    BUG0345_RUN_LIMIT,
                ) {
                    Ok(o) => o,
                    Err(e) => {
                        failed += 1;
                        failures.push(format!("{prog} {name} run {i}: {e}"));
                        continue;
                    }
                };
                *held
                    .entry(cirka_integration::stat(&out.stderr, "caf_held"))
                    .or_default() += 1;
                *left
                    .entry(
                        cirka_integration::parse_stats(&out.stderr)
                            .and_then(|(a, f)| a.checked_sub(f)),
                    )
                    .or_default() += 1;
                if let Err(e) = cirka_integration::check_native_output(
                    &c,
                    SUITE,
                    name,
                    false,
                    &ir,
                    &reference,
                    false,
                    want_code == 0,
                    &out,
                ) {
                    failed += 1;
                    failures.push(format!("{prog} {name} run {i}: {e}"));
                }
            }
            let dist = |m: &BTreeMap<Option<u64>, usize>| {
                m.iter()
                    .map(|(v, n)| match v {
                        Some(v) => format!("{v}: {n}"),
                        None => format!("none: {n}"),
                    })
                    .collect::<Vec<String>>()
                    .join(", ")
            };
            println!(
                "bug0345-repeat {prog} {name}: runs {runs_each}, failures {failed}, caf_held {{{}}}, leftover {{{}}}",
                dist(&held),
                dist(&left)
            );
        }
    }
    for f in &failures {
        println!("bug0345-repeat FAIL {f}");
    }
    assert!(
        failures.is_empty(),
        "{} run(s) broke the per-run rule (BUG-0345); they are listed above",
        failures.len()
    );
}
