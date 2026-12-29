//! aCHC front end tests: parse snapshots and syntax errors (FEAT-0100,
//! FEAT-0101).

use cirka_diagnostics::{SourceMap, Style, render};
use cirka_testkit::{Case, Outcome, check_expect, discover, repo_root, run_suite};
use std::sync::atomic::{AtomicUsize, Ordering};

fn render_all(name: &str, src: &str, errs: &[cirka_diagnostics::Diagnostic]) -> String {
    let mut sm = SourceMap::new();
    sm.add(name, src);
    errs.iter().map(|d| render(d, &sm, Style::Plain)).collect()
}

/// tests/achc/parse/*.hs parse without errors; the AST dump matches `.ast`.
#[test]
fn achc_parse_snapshots() {
    let cases = discover(&repo_root().join("tests/achc/parse"), &["hs", "chs"]);
    assert!(!cases.is_empty());
    run_suite("achc-parse", &cases, |c| {
        let src = c.source();
        let (m, errs) = achc_syntax::parse(cirka_diagnostics::FileId(0), &src);
        if !errs.is_empty() {
            return Outcome::Fail(render_all(&c.name, &src, &errs));
        }
        match check_expect(&c.sibling("ast"), &achc_syntax::print::print_module(&m)) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// tests/achc/fail/syntax/*.hs report the errors in `.stderr`.
#[test]
fn achc_syntax_errors() {
    let cases = discover(&repo_root().join("tests/achc/fail/syntax"), &["hs"]);
    assert!(!cases.is_empty());
    run_suite("achc-syntax-fail", &cases, |c| {
        let src = c.source();
        let (_, errs) = achc_syntax::parse(cirka_diagnostics::FileId(0), &src);
        if errs.is_empty() {
            return Outcome::Fail("no syntax error reported".into());
        }
        match check_expect(
            &c.sibling("stderr"),
            &render_all(&format!("{}.hs", c.name), &src, &errs),
        ) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// tests/achc/fail/compile/*.{hs,chs}: programs that the compiler rejects
/// with the errors in `.stderr` when they use lib/cirka-base itself (not
/// the small library of the type checker tests), e.g. the types of extern
/// blocks (FEAT-0130).
#[test]
fn achc_compile_errors() {
    let cases = discover(&repo_root().join("tests/achc/fail/compile"), &["hs", "chs"]);
    assert!(!cases.is_empty());
    let root = format!("{}/", repo_root().display());
    run_suite("achc-compile-fail", &cases, |c| {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        opts.frontend_flags = c.header.flags();
        let roots = vec![c.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
        let errs = match achc::compile(&mut sm, &c.path, &roots, &opts, "test") {
            Ok(_) => return Outcome::Fail("compiled, but errors are expected".into()),
            Err(ds) => ds,
        };
        let text: String = errs
            .iter()
            .map(|d| render(d, &sm, Style::Plain))
            .collect::<String>()
            .replace(&root, "");
        match check_expect(&c.sibling("stderr"), &text) {
            Ok(()) => Outcome::Pass,
            Err(e) => Outcome::Fail(e),
        }
    });
}

/// Multi-module programs under tests/achc/modules/<name>/Main.hs
/// (FEAT-0102): the renamed main module matches `<name>.rn`, or the
/// diagnostics match `<name>.stderr` when renaming fails.
#[test]
fn achc_modules() {
    let dir = repo_root().join("tests/achc/modules");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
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
        let mdir = dir.join(&n);
        let main = mdir.join("Main.hs");
        let src = std::fs::read_to_string(&main).unwrap();
        let mut sm = SourceMap::new();
        let id = sm.add(main.display().to_string(), src.clone());
        let mut loader = achc_rename::FsLoader::new(vec![mdir]);
        let opts = achc_rename::Options::default();
        let r = achc_rename::rename_program(&mut sm, id, &src, false, &mut loader, &opts);
        let (path, text) = match r {
            Ok(p) => (
                dir.join(format!("{n}.rn")),
                achc_syntax::print::print_module(&p.modules.last().unwrap().ast),
            ),
            Err(errs) => (
                dir.join(format!("{n}.stderr")),
                errs.iter()
                    .map(|d| render(d, &sm, Style::Plain))
                    .collect::<String>()
                    .replace(&root, ""),
            ),
        };
        if let Err(e) = check_expect(&path, &text) {
            failed.push(format!("{n}: {e}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Type checker tests (FEAT-0103) against the small library in
/// tests/achc/typeck/lib: `ok/*.hs` (and `.chs`) type check, the inferred
/// bindings of `Main` match `.tc` and the warnings `.warn` (none when
/// absent); `fail/*.hs` report the errors in `.stderr`. The ownership level
/// is `strict` unless the header says `-- flags: --ownership=…`.
#[test]
fn achc_typeck() {
    let dir = repo_root().join("tests/achc/typeck");
    let root = format!("{}/", repo_root().display());
    let mut failed = Vec::new();
    for (sub, ok) in [("ok", true), ("fail", false)] {
        let cases = discover(&dir.join(sub), &["hs", "chs"]);
        assert!(!cases.is_empty());
        for c in cases {
            let src = c.source();
            let mut sm = SourceMap::new();
            let id = sm.add(c.path.display().to_string(), src.clone());
            let mut loader = achc_rename::FsLoader::new(vec![
                dir.join("lib"),
                c.path.parent().unwrap().to_path_buf(),
            ]);
            let opts = achc_rename::Options::default();
            let chs = c.path.extension().is_some_and(|e| e == "chs");
            // `-- flags: --ownership=…` (default strict here).
            let mut dopts = cirka_driver::pipeline::Options::new(&c.name);
            dopts.frontend_flags = vec!["--ownership=strict".into()];
            dopts.frontend_flags.extend(c.header.flags());
            let level = achc::ownership_level(&dopts).unwrap();
            let r = achc_rename::rename_program(&mut sm, id, &src, chs, &mut loader, &opts)
                .and_then(|p| achc_typeck::typecheck_in(&p, None, &|_| false, level));
            let (ext, text) = match r {
                Ok(p) => {
                    let warn: String = p
                        .warnings
                        .iter()
                        .map(|d| render(d, &sm, Style::Plain))
                        .collect::<String>()
                        .replace(&root, "");
                    let wpath = c.sibling("warn");
                    if (!warn.is_empty() || wpath.exists())
                        && let Err(e) = check_expect(&wpath, &warn)
                    {
                        failed.push(format!("{sub}/{}: warnings: {e}", c.name));
                    }
                    ("tc", achc_typeck::tast::print_module_binds(&p, "Main"))
                }
                Err(errs) => (
                    "stderr",
                    errs.iter()
                        .map(|d| render(d, &sm, Style::Plain))
                        .collect::<String>()
                        .replace(&root, ""),
                ),
            };
            if (ext == "tc") != ok {
                failed.push(format!("{sub}/{}: unexpected result\n{text}", c.name));
                continue;
            }
            if let Err(e) = check_expect(&c.sibling(ext), &text) {
                failed.push(format!("{sub}/{}: {e}", c.name));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Desugaring to Core (FEAT-0104): the Core of the `Main` bindings
/// matches `.core` and the warnings match `.warn`.
#[test]
fn achc_desugar() {
    let dir = repo_root().join("tests/achc/desugar");
    let root = format!("{}/", repo_root().display());
    let cases = discover(&dir, &["hs"]);
    assert!(!cases.is_empty());
    let mut failed = Vec::new();
    for c in cases {
        let src = c.source();
        let mut sm = SourceMap::new();
        let id = sm.add(c.path.display().to_string(), src.clone());
        let mut loader =
            achc_rename::FsLoader::new(vec![repo_root().join("tests/achc/typeck/lib")]);
        let opts = achc_rename::Options::default();
        let r = achc_rename::rename_program(&mut sm, id, &src, false, &mut loader, &opts)
            .and_then(|p| achc_typeck::typecheck(&p))
            .and_then(|t| achc_desugar::desugar(&t));
        let out = match r {
            Ok(o) => o,
            Err(errs) => {
                let text: String = errs
                    .iter()
                    .map(|d| render(d, &sm, Style::Plain))
                    .collect::<String>()
                    .replace(&root, "");
                // A `.stderr` file expects the program to be rejected.
                let epath = c.sibling("stderr");
                if epath.exists() {
                    if let Err(e) = check_expect(&epath, &text) {
                        failed.push(format!("{}: {e}", c.name));
                    }
                } else {
                    failed.push(format!("{}: {text}", c.name));
                }
                continue;
            }
        };
        let core: String = out
            .program
            .binds
            .iter()
            .filter(|b| b.name.starts_with("Main."))
            .map(cirka_core::print::print_bind)
            .collect::<Vec<_>>()
            .join("\n");
        let warn: String = out
            .warnings
            .iter()
            .map(|d| render(d, &sm, Style::Plain))
            .collect::<String>()
            .replace(&root, "");
        for (ext, text) in [("core", core), ("warn", warn)] {
            if let Err(e) = check_expect(&c.sibling(ext), &text) {
                failed.push(format!("{}: {e}", c.name));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// MIR snapshots under tests/achc/mir/ (FEAT-0121): the MIR of the `Main`
/// functions after Perceus at -O0 matches `.mir`. A `-- no-rc: f g` header
/// line asserts that those functions (and the thunks and lambdas lifted
/// out of them) contain no `dup` / `drop`.
#[test]
fn achc_mir() {
    let dir = repo_root().join("tests/achc/mir");
    let root = format!("{}/", repo_root().display());
    let mut failed = Vec::new();
    for c in discover(&dir, &["hs"]) {
        let mut sm = SourceMap::new();
        let opts = cirka_driver::pipeline::Options::new(&c.name);
        let roots = vec![dir.clone(), achc::lib_dir()];
        let mut core = match achc::compile(&mut sm, &c.path, &roots, &opts, "test") {
            Ok(x) => x.core,
            Err(ds) => {
                let text: String = ds.iter().map(|d| render(d, &sm, Style::Plain)).collect();
                failed.push(format!("{}: {}", c.name, text.replace(&root, "")));
                continue;
            }
        };
        // What every build does before Core → MIR (06-ir.md §1.8).
        if let Err(e) = cirka_core::opt::resolve_cleanups(&mut core) {
            failed.push(format!("{}: {}", c.name, e.message));
            continue;
        }
        let mut m = match cirka_mir::lower::lower_program(&core) {
            Ok(m) => m,
            Err(e) => {
                failed.push(format!("{}: lowering failed: {e:?}", c.name));
                continue;
            }
        };
        cirka_mir::perceus::run(&mut m);
        let funcs: Vec<_> = m
            .funcs
            .iter()
            .filter(|f| f.name.starts_with("Main."))
            .collect();
        let text: String = funcs
            .iter()
            .map(|f| cirka_mir::print::print_function(&m, f) + "\n")
            .collect();
        let src = c.source();
        let no_rc: Vec<&str> = src
            .lines()
            .filter_map(|l| l.strip_prefix("-- no-rc:"))
            .flat_map(|l| l.split_whitespace())
            .collect();
        for name in no_rc {
            let main = format!("Main.{name}");
            for f in funcs
                .iter()
                .filter(|f| f.name == main || f.name.starts_with(&format!("{main}$")))
            {
                let body = cirka_mir::print::print_function(&m, f);
                if body.lines().any(|l| {
                    let l = l.trim_start();
                    l.starts_with("dup ") || l.starts_with("drop ")
                }) {
                    failed.push(format!(
                        "{}: `{}` has RC operations:\n{body}",
                        c.name, f.name
                    ));
                }
            }
        }
        if let Err(e) = check_expect(&c.sibling("mir"), &text) {
            failed.push(format!("{}: {e}", c.name));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// Haskell programs under tests/achc/run/<milestone>/ (FEAT-0105): the
/// interpreter prints `.stdout` (exit code `.exitcode`, default 0) at -O0
/// and -O2 without leaks, native code with both runtimes agrees, the
/// warnings match `.warn` (none when absent) and, when `CIRKA_GHC` is set,
/// GHC prints the same and exits with the same code.
#[test]
fn achc_run() {
    run_programs("achc-run", "run", &[0, 2]);
}

/// The differential corpus under tests/achc/diff/ (FEAT-0117): checked like
/// the run tests. The expectations were produced by GHC 9.4 (`-O0`) and are
/// compared with GHC again (`CIRKA_GHC` unset means `ghc`; empty means none).
#[test]
fn achc_diff() {
    // Optimized builds only: the run tests cover -O0, and the interpreter
    // at -O0 makes the larger programs slow.
    run_programs("achc-diff", "diff", &[2]);
}

fn run_programs(suite: &str, sub: &str, default_levels: &[u8]) {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let root = format!("{}/", repo_root().display());
    // A directory with a `Main.hs` is one program of several modules.
    // A directory with a `Main.hs` (or `Main.chs`) is one program of
    // several modules.
    let is_main = |p: &std::path::Path| {
        p.file_name()
            .is_some_and(|n| n == "Main.hs" || n == "Main.chs")
    };
    let cases: Vec<_> = discover(&repo_root().join("tests/achc").join(sub), &["hs", "chs"])
        .into_iter()
        .filter(|c| {
            is_main(&c.path)
                || !c
                    .path
                    .ancestors()
                    .skip(1)
                    .take_while(|d| !d.ends_with(sub))
                    .any(|d| d.join("Main.hs").exists() || d.join("Main.chs").exists())
        })
        .collect();
    assert!(!cases.is_empty());
    cirka_testkit::announce_ghc_comparisons(suite);
    // The cases GHC compared, and those it did not: `-- ghc: skip` and `.chs`.
    let compared = AtomicUsize::new(0);
    let marked = AtomicUsize::new(0);
    let chs = AtomicUsize::new(0);
    let case = |c: &Case| -> Outcome {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        // `-- flags: --ownership=…` are frontend options.
        opts.frontend_flags = c.header.flags();
        let roots = vec![c.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
        let compiled = match achc::compile(&mut sm, &c.path, &roots, &opts, "test") {
            Ok(x) => x,
            Err(ds) => {
                return Outcome::Fail(
                    ds.iter()
                        .map(|d| render(d, &sm, Style::Plain))
                        .collect::<String>()
                        .replace(&root, ""),
                );
            }
        };
        let warn: String = compiled
            .warnings
            .iter()
            .map(|d| render(d, &sm, Style::Plain))
            .collect::<String>()
            .replace(&root, "");
        let wpath = c.sibling("warn");
        if (!warn.is_empty() || wpath.exists())
            && let Err(e) = check_expect(&wpath, &warn)
        {
            return Outcome::Fail(format!("warnings: {e}"));
        }
        let stdin = std::fs::read(c.sibling("stdin")).unwrap_or_default();
        let want_code: i32 = std::fs::read_to_string(c.sibling("exitcode"))
            .map(|s| s.trim().parse().unwrap())
            .unwrap_or(0);
        let want_err = std::fs::read_to_string(c.sibling("stderr")).ok();
        // `-- ghc: skip` in the header: the program uses aCHC extensions
        // beyond GHC (e.g. inferred let multiplicities, FEAT-0120).
        let marked_skip = std::fs::read_to_string(&c.path)
            .unwrap_or_default()
            .lines()
            .take(5)
            .any(|l| l.trim() == "-- ghc: skip");
        let is_chs = c.path.extension().is_some_and(|e| e == "chs");
        if is_chs {
            chs.fetch_add(1, Ordering::Relaxed);
        } else if marked_skip {
            marked.fetch_add(1, Ordering::Relaxed);
        }
        let ghc_skip = marked_skip || is_chs;
        if !ghc_skip && let Some(r) = cirka_testkit::ghc_reference(&c.path, Some(&stdin), &[]) {
            match r {
                Ok(g) => {
                    compared.fetch_add(1, Ordering::Relaxed);
                    let want = std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default();
                    if g.stdout != want || g.code != want_code {
                        return Outcome::Fail(format!(
                            "GHC disagrees with the expectation (exit {}):\n{}",
                            g.code,
                            cirka_testkit::line_diff(&want, &g.stdout)
                        ));
                    }
                    // GHC may print more call stack lines (from inside base).
                    if let Some(w) = &want_err {
                        let ge = normalize_stderr(&g.stderr, "prog: ", &root);
                        if !ge.starts_with(w.as_str()) {
                            return Outcome::Fail(format!(
                                "GHC's stderr does not start with the expectation:\n{}",
                                cirka_testkit::line_diff(w, &ge)
                            ));
                        }
                    }
                }
                // GHC is optional outside the Docker image: a GHC that
                // cannot run is skipped only when the probe found none (the
                // suite's line says so); once it did, it is a failure (BUG-0341).
                Err(e) if e.starts_with("cannot run") && cirka_testkit::ghc_probe().is_err() => {}
                Err(e) => return Outcome::Fail(e),
            }
        }
        let expect_leak = c.header.get("expect-leak").is_some();
        // `-- skip-backend: interp`: the interpreter cannot run the program
        // (C callbacks, FEAT-0047); every level is checked natively
        // against `.stdout`. A `<name>.c` next to the test is linked.
        let interp = c.header.get("skip-backend") != Some("interp");
        let link = match cirka_integration::c_helper(&cfg, c, suite) {
            Ok(l) => l,
            Err(e) => return Outcome::Fail(e),
        };
        let libs = cirka_integration::helper_libraries(c, suite);
        let mut reference = None;
        // `-- opt-levels: 2` limits a test to optimized builds (e.g. lazy
        // accumulators that need a deep stack at -O0, like GHC -O0).
        let levels: Vec<u8> = match c.header.get("opt-levels") {
            Some(l) => l
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect(),
            None => default_levels.to_vec(),
        };
        let last_level = levels.last().copied();
        for level in levels {
            let mut opts = cirka_driver::pipeline::Options::new(&c.name);
            opts.opt_level = level;
            opts.build_dir = cirka_testkit::work_dir("achc-run", &c.name);
            let out = match cirka_driver::pipeline::compile_core(
                compiled.core.clone(),
                &c.name,
                &opts,
                false,
            ) {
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
            if !interp {
                let r = cirka_mir::interp::RunResult {
                    stdout: std::fs::read_to_string(c.sibling("stdout")).unwrap_or_default(),
                    stderr: String::new(),
                    exit_code: want_code,
                    stats: Default::default(),
                    leaked: 0,
                    orderly: want_code == 0,
                };
                match cirka_integration::check_native_linked(
                    &cfg,
                    c,
                    "achc-native",
                    &out.mir,
                    &stdin,
                    &r,
                    false,
                    want_code == 0 && !expect_leak,
                    &link,
                ) {
                    Outcome::Pass => {}
                    Outcome::Fail(e) => return Outcome::Fail(format!("-O{level}: {e}")),
                    o => return o,
                }
                if want_err.is_some()
                    && let Err(e) = check_native_stderr(c, &stdin, &root)
                {
                    return Outcome::Fail(format!("-O{level}: {e}"));
                }
                continue;
            }
            let r = match cirka_mir::interp::run_linked(&out.mir, &libs, &stdin, u64::MAX) {
                Ok(r) => r,
                Err(e) => return Outcome::Fail(format!("-O{level}: {e}")),
            };
            if let Err(e) = check_expect(&c.sibling("stdout"), &r.stdout) {
                return Outcome::Fail(format!("-O{level}: {e}"));
            }
            if r.exit_code != want_code {
                return Outcome::Fail(format!(
                    "-O{level}: exit code {} (expected {want_code})",
                    r.exit_code
                ));
            }
            if want_err.is_some() {
                let e = normalize_stderr(&r.stderr, "panic: ", &root);
                if let Err(e) = check_expect(&c.sibling("stderr"), &e) {
                    return Outcome::Fail(format!("-O{level}: stderr: {e}"));
                }
            }
            // `-- expect-leak: 1`: the program leaks (e.g. cyclic data
            // under `--cycles=warn`, FEAT-0126).
            if expect_leak && r.leaked == 0 {
                return Outcome::Fail(format!("-O{level}: no leak, but `expect-leak` is set"));
            }
            // Objects alive when `error`, `exit` or an exception in abort
            // mode ended the program where it was are not leaks: its frames
            // still held them (an `exitSuccess` inside a loop of `main`,
            // BUG-0067). Only an orderly end (`main` returned, or an
            // uncaught exception unwound, FEAT-0040) must leave none.
            if r.leaked != 0 && r.orderly && !expect_leak {
                return Outcome::Fail(format!("-O{level}: {} objects leaked", r.leaked));
            }
            // `achc run --interp` (FEAT-0309): the VM does the same.
            if let Err(e) = cirka_integration::check_vm_agrees(&out.mir, &libs, &stdin, &r) {
                return Outcome::Fail(format!("-O{level}: {e}"));
            }
            reference = Some((out.mir, r));
        }
        let Some((m, r)) = reference else {
            if c.header.get("same-cost-as").is_some() {
                return Outcome::Fail("`same-cost-as` needs the interpreter".into());
            }
            return Outcome::Pass;
        };
        // `-- same-cost-as: hand.hs` (FEAT-0061), compared at -O2.
        if c.header.get("same-cost-as").is_some() {
            if last_level != Some(2) {
                return Outcome::Fail("`same-cost-as` needs -O2 among the levels".into());
            }
            let hand = |p: &std::path::Path| {
                let mut sm = SourceMap::new();
                let roots = vec![p.parent().unwrap().to_path_buf(), achc::lib_dir()];
                let opts = cirka_driver::pipeline::Options::new("hand");
                let compiled = achc::compile(&mut sm, p, &roots, &opts, "test").map_err(|ds| {
                    ds.iter()
                        .map(|d| render(d, &sm, Style::Plain))
                        .collect::<String>()
                })?;
                cirka_integration::cost_at_o2(compiled.core, &c.name, &stdin)
            };
            let mine = cirka_integration::Cost::of(&m, &r);
            if let Err(e) = cirka_integration::check_same_cost(c, mine, hand) {
                return Outcome::Fail(e);
            }
        }
        match cirka_integration::check_native_linked(
            &cfg,
            c,
            "achc-native",
            &m,
            &stdin,
            &r,
            true,
            r.orderly && !expect_leak,
            &link,
        ) {
            Outcome::Pass => {}
            o => return o,
        }
        if want_err.is_some()
            && let Err(e) = check_native_stderr(c, &stdin, &root)
        {
            return Outcome::Fail(e);
        }
        Outcome::Pass
    };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_suite(suite, &cases, &case)
    }));
    // The count line comes even when cases failed (run_suite panics).
    let extra = format!(
        ", {} marked ghc: skip, {} .chs",
        marked.load(Ordering::Relaxed),
        chs.load(Ordering::Relaxed)
    );
    let counted =
        cirka_testkit::report_ghc_compared(suite, compared.load(Ordering::Relaxed), &extra);
    if let Err(p) = ran {
        std::panic::resume_unwind(p);
    }
    if let Err(m) = counted {
        panic!("[{suite}] {m}");
    }
}

/// The release program that [`cirka_integration::check_native_linked`]
/// built for `c` prints `.stderr` (that check leaves stderr out): the
/// runtime's messages and the uncaught-exception hook's (FEAT-0145), also
/// in the tests the interpreter cannot run (`skip-backend: interp`).
fn check_native_stderr(c: &cirka_testkit::Case, stdin: &[u8], root: &str) -> Result<(), String> {
    let exe = cirka_testkit::work_dir("achc-native", &c.name).join("prog-release");
    let mut cmd = std::process::Command::new(&exe);
    for (k, v) in c.header.runtime_env() {
        cmd.env(k, v);
    }
    let out =
        cirka_testkit::run_with_stdin(cmd, Some(stdin)).map_err(|e| format!("native: {e}"))?;
    let e = normalize_stderr(&out.stderr, "prog-release: ", root);
    check_expect(&c.sibling("stderr"), &e).map_err(|e| format!("native stderr: {e}"))
}

/// The uncaught-exception hook (FEAT-0145, 05-runtime.md §6.5): the
/// desugarer gives every program `$uncaught`, and dead code elimination
/// keeps it only in a program that raises a value (`throw`, `throwIO`,
/// `exitWith`). A
/// program whose failures are all messages of the runtime (`error`, a
/// failed output to a standard handle) keeps no hook, and its code is that
/// of a program without one. None of them
/// catches, so none keeps the table of the runtime's messages.
#[test]
fn achc_uncaught_hook_only_when_raising() {
    let dir = repo_root().join("tests/achc/diff");
    for (file, kept) in [
        ("exc_throw.hs", true),
        ("exc_uncaught_custom.hs", true),
        // `exitWith` raises the exit code; the hook reads it.
        ("exit_failure.hs", true),
        ("error_bang.hs", false),
        ("hof_folds.hs", false),
        // A failed output to a standard handle is a message of the runtime
        // (BUG-0062).
        ("output_encoding_stdout.hs", false),
    ] {
        let mut sm = SourceMap::new();
        let opts = cirka_driver::pipeline::Options::new("hook");
        let roots = vec![dir.clone(), achc::lib_dir()];
        let mut core = match achc::compile(&mut sm, &dir.join(file), &roots, &opts, "hook") {
            Ok(x) => x.core,
            Err(_) => panic!("{file} is rejected"),
        };
        assert_eq!(core.uncaught_hook.as_deref(), Some("$uncaught"), "{file}");
        cirka_core::opt::resolve_cleanups(&mut core).unwrap();
        assert_eq!(core.uncaught_hook.is_some(), kept, "{file}");
        assert_eq!(core.bind("$uncaught").is_some(), kept, "{file}");
        // The runtime reports its messages itself: the hook does not reach
        // the table that makes them typed exceptions (FEAT-0145), which
        // only a program that catches needs.
        assert!(
            core.bind("Cirka.Base.cirkaRuntimeException").is_none(),
            "{file}: the message table is live without catch"
        );
    }
}

/// `--cycles=error` (FEAT-0126) rejects a recursive value binding (W0401
/// as an error); `--cycles=collect` accepts it without warnings.
#[test]
fn achc_cycles_flag() {
    let path = repo_root().join("tests/achc/run/h3/cycles_warn.hs");
    let roots = vec![path.parent().unwrap().to_path_buf(), achc::lib_dir()];
    let compile = |flag: &str| {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new("cycles");
        opts.frontend_flags = vec![flag.to_string()];
        achc::compile(&mut sm, &path, &roots, &opts, "cycles")
    };
    let errs = compile("--cycles=error").err().expect("rejected");
    assert!(
        errs.iter()
            .all(|d| d.code.as_deref() == Some("W0401") && d.is_error())
    );
    let ok = compile("--cycles=collect").unwrap_or_else(|_| panic!("rejected"));
    assert!(ok.warnings.is_empty());
    assert!(ok.core.collect_cycles);
    let warn = compile("--cycles=warn").unwrap_or_else(|_| panic!("rejected"));
    assert!(!warn.core.collect_cycles);
    assert_eq!(warn.warnings.len(), 1);
}

/// `achc.toml` packages (FEAT-0105): tests/achc/pkg/hello compiles through
/// the frontend of the `achc` driver and prints its greeting.
#[test]
fn achc_package() {
    let dir = repo_root().join("tests/achc/pkg/hello");
    let mut sm = SourceMap::new();
    let opts = cirka_driver::pipeline::Options::new("hello");
    let core = match achc::frontend(&mut sm, &dir, &opts) {
        Some(Ok(out)) => out.program,
        Some(Err(ds)) => panic!(
            "{}",
            ds.iter()
                .map(|d| render(d, &sm, Style::Plain))
                .collect::<String>()
        ),
        None => panic!("the package was not recognized"),
    };
    let out = cirka_driver::pipeline::compile_core(core, "hello", &opts, false).unwrap();
    let r = cirka_mir::interp::run(&out.mir, b"", u64::MAX).unwrap();
    assert_eq!(r.stdout, "hello, package\n");
    assert_eq!(r.leaked, 0);
    // Not a Haskell file: left to the driver (`.core`) or rejected.
    assert!(achc::frontend(&mut sm, &dir.join("achc.toml.bak"), &opts).is_none());
}

/// The program's arguments and environment decode as GHC's file system
/// encoding (BUG-0061): each byte of a malformed UTF-8 sequence becomes
/// U+DC00 + the byte. The harness passes no such bytes; GHC's answers for
/// these are in the ticket. The interpreter reads the environment of the
/// test, where the variable is unset.
#[test]
fn achc_args_roundtrip() {
    use std::os::unix::ffi::OsStrExt;
    cirka_testkit::init();
    let path = repo_root().join("tests/achc/args/utf8_args.hs");
    let roots = vec![path.parent().unwrap().to_path_buf(), achc::lib_dir()];
    let mut sm = SourceMap::new();
    let opts = cirka_driver::pipeline::Options::new("utf8_args");
    let core = match achc::compile(&mut sm, &path, &roots, &opts, "args") {
        Ok(c) => c.core,
        Err(ds) => panic!(
            "{}",
            ds.iter()
                .map(|d| render(d, &sm, Style::Plain))
                .collect::<String>()
        ),
    };
    let out = cirka_driver::pipeline::compile_core(core, "utf8_args", &opts, false).unwrap();
    let args: [&[u8]; 2] = [b"x\xffy\xe3\x81z", "\u{e9}".as_bytes()];
    let want = "[[120,56575,121,56547,56449,122],[233]]\n";
    let r = cirka_mir::interp::run_with_args(&out.mir, &args, b"", u64::MAX).unwrap();
    assert_eq!(r.stdout, format!("{want}Nothing\n"));
    assert_eq!((r.exit_code, r.leaked), (0, 0));
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let work = cirka_testkit::work_dir("achc-args", "utf8_args");
    let exe = work.join("prog");
    let nopts = cirka_driver::native::NativeOptions {
        runtime: cirka_driver::native::RuntimeKind::Debug,
        ..Default::default()
    };
    cirka_driver::native::build_mir(&cfg, &out.mir, &work, &exe, &nopts).unwrap();
    let o = std::process::Command::new(&exe)
        .args(args.iter().map(|a| std::ffi::OsStr::from_bytes(a)))
        .env(
            "CIRKA_TEST_BYTES",
            std::ffi::OsStr::from_bytes(b"a\xc0\x80b"),
        )
        .env("CIRKA_LEAK_CHECK", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        format!("{want}Just [97,56512,56448,98]\n")
    );
    assert!(o.status.success() && err.is_empty(), "{err}");
}

/// Stderr of a run with the program name prefix (`prog: ` of GHC's
/// binaries, `panic: ` of the interpreter) shown as `<prog>: ` and the
/// repository root removed from paths. GHC results are cached and may come
/// from a checkout elsewhere (`/work` in Docker), so any absolute path in
/// front of `tests/` is removed as well.
fn normalize_stderr(s: &str, prefix: &str, root: &str) -> String {
    s.lines()
        .map(|l| {
            let l = strip_checkout_paths(&l.replace(root, ""));
            match l.strip_prefix(prefix) {
                Some(rest) => format!("<prog>: {rest}\n"),
                None => format!("{l}\n"),
            }
        })
        .collect()
}

/// `... at /any/where/tests/x.hs:1:2` becomes `... at tests/x.hs:1:2`.
fn strip_checkout_paths(l: &str) -> String {
    l.split(' ')
        .map(|w| match w.find("/tests/") {
            Some(i) if w.starts_with('/') => &w[i + 1..],
            _ => w,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `--error-format=json` of aCHC (FEAT-0306, ADR-161): the JSON of the
/// diagnostics of every program of tests/achc/fail and of the warnings of
/// the programs of tests/achc/run/h1 with a `.warn` is valid, has every
/// field and holds the human output ([`check_in_process`]); `achc check`
/// writes such records, with the exit code of the run without the flag
/// (see [`check_against_human`]). It runs alone with `cargo test --test
/// achc achc_json` (the suite takes long).
#[test]
fn achc_json_diagnostics() {
    use cirka_integration::diag_json::{
        Value, check_against_human, check_in_process, check_stream, read_in,
    };
    let root = repo_root();
    let mut failed = Vec::new();
    for c in discover(&root.join("tests/achc/fail/syntax"), &["hs"]) {
        let src = c.source();
        let mut sm = SourceMap::new();
        let id = sm.add(format!("{}.hs", c.name), src.clone());
        let (_, errs) = achc_syntax::parse(id, &src);
        if let Err(e) = check_in_process(&errs, &sm) {
            failed.push(format!("{}: {e}", c.name));
        }
    }
    let mut cases = discover(&root.join("tests/achc/fail/compile"), &["hs", "chs"]);
    cases.extend(
        discover(&root.join("tests/achc/run/h1"), &["hs"])
            .into_iter()
            .filter(|c| c.sibling("warn").exists()),
    );
    for c in cases {
        let mut sm = SourceMap::new();
        let mut opts = cirka_driver::pipeline::Options::new(&c.name);
        opts.frontend_flags = c.header.flags();
        let roots = vec![c.path.parent().unwrap().to_path_buf(), achc::lib_dir()];
        let ds = match achc::compile(&mut sm, &c.path, &roots, &opts, "test") {
            Ok(x) => x.warnings,
            Err(ds) => ds,
        };
        if ds.is_empty() {
            failed.push(format!("{}: no diagnostics", c.name));
        }
        if let Err(e) = check_in_process(&ds, &sm) {
            failed.push(format!("{}: {e}", c.name));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    let (achc, _) = cirka_integration::cli_bins();
    let read = read_in(&root);
    let run = |args: &[&str]| {
        let mut cmd = std::process::Command::new(achc);
        cmd.args(args).current_dir(&root).env("NO_COLOR", "1");
        cirka_testkit::run_with_stdin(cmd, None).unwrap()
    };
    for (file, code) in [
        ("tests/achc/fail/compile/exist_followup.hs", 1),
        ("tests/achc/run/h1/lazy.hs", 0),
    ] {
        let human = run(&["check", file]);
        let json = run(&["check", "--error-format=json", file]);
        assert_eq!(
            (human.code, json.code),
            (code, code),
            "{file}:\n{}{}",
            human.stderr,
            json.stderr
        );
        let records = check_against_human(&json.stderr, &human.stderr, &read)
            .unwrap_or_else(|e| panic!("{file}: {e}\n{}", json.stderr));
        let n = |k: &str| records.last().and_then(|s| s.get(k)).and_then(Value::uint);
        let (errors, warnings) = (n("errors").unwrap(), n("warnings").unwrap());
        assert_eq!(errors > 0, code != 0, "{}", json.stderr);
        assert!(errors + warnings > 0, "{}", json.stderr);
    }
    let out = run(&["check", "--error-format=json", "--bogus", "x.hs"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    let records = check_stream(&out.stderr, false).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(records.len(), 2, "{}", out.stderr);
    assert!(
        records[0]
            .get("help")
            .and_then(Value::arr)
            .is_some_and(|h| h[0].str().unwrap().starts_with("usage: achc ")),
        "{}",
        out.stderr
    );
}
