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
