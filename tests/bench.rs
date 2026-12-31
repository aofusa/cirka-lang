//! The benchmark programs (FEAT-0043, 10-testing.md §5) print the same as
//! their Rust baseline for a small argument.
//!
//! Each `bench/<name>/check` holds the argument on its first line and the
//! expected output after it. Every implementation of the directory is
//! compiled at -O2 and run by the MIR interpreter without leaks:
//! `plain.hs` / `own.chs` with aCHC (unless the file says
//! `-- achc: skip`), `main.cirka` (and `direct.cirka`, the version without
//! the abstraction it measures) with CirkaLang. `rust/main.rs` must print
//! the expectation too, and `plain.hs` under GHC when `CIRKA_GHC` is set.
//! `bench/dense/<name>/check` (FEAT-0330) is checked the same way, with
//! `main.cirka` also built natively and the C versions too
//! ([`dense_programs`]).

use cirka_diagnostics::{SourceMap, Style, render};
use cirka_testkit::repo_root;
use std::path::{Path, PathBuf};

/// An implementation compiled to Core, or the rendered errors.
fn compile(path: &Path) -> Result<cirka_core::Program, String> {
    let mut sm = SourceMap::new();
    let mut opts = cirka_driver::pipeline::Options::new("bench");
    // Without Z3, the contracts are checked at run time (W0507), which
    // prints the same.
    let no_z3 = cirka_smt::Solver::from_env().is_none();
    let root = repo_root().display().to_string() + "/";
    let render_diags = |sm: &SourceMap, ds: &[cirka_diagnostics::Diagnostic]| {
        ds.iter()
            .map(|d| render(d, sm, Style::Plain))
            .collect::<String>()
            .replace(&root, "")
    };
    let dir = path.parent().unwrap().to_path_buf();
    if path.extension().is_some_and(|e| e == "cirka") {
        let mut roots = vec![dir];
        roots.extend(cirka::lib_roots());
        if no_z3 {
            opts.frontend_flags.push("--contracts=check".into());
        }
        match cirka::compile(&mut sm, path, &roots, &opts, "Main") {
            Ok(c)
                if c.warnings
                    .iter()
                    .all(|w| no_z3 && w.code.as_deref() == Some("W0507")) =>
            {
                Ok(c.core)
            }
            Ok(c) => Err(format!("warnings\n{}", render_diags(&sm, &c.warnings))),
            Err(ds) => Err(render_diags(&sm, &ds)),
        }
    } else {
        let roots = vec![dir, achc::lib_dir()];
        match achc::compile(&mut sm, path, &roots, &opts, "bench") {
            Ok(c) if c.warnings.is_empty() => Ok(c.core),
            Ok(c) => Err(format!("warnings\n{}", render_diags(&sm, &c.warnings))),
            Err(ds) => Err(render_diags(&sm, &ds)),
        }
    }
}

fn run_interp(name: &str, core: cirka_core::Program, arg: &str) -> Result<String, String> {
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("bench", name);
    let out = cirka_driver::pipeline::compile_core(core, name, &opts, false)
        .map_err(|ds| ds[0].message.clone())?;
    let r = cirka_mir::interp::run_with_args(&out.mir, &[arg], b"", u64::MAX)?;
    if r.exit_code != 0 || r.leaked != 0 {
        return Err(format!(
            "exit {} leaked {}\n{}{}",
            r.exit_code, r.leaked, r.stdout, r.stderr
        ));
    }
    // In-place updates of the bench programs never copy (BUG-0032: a kept
    // reference made every write of bench/array-sort copy the array).
    if r.stats.array_copies != 0 {
        return Err(format!(
            "{} copies of shared arrays by in-place updates",
            r.stats.array_copies
        ));
    }
    Ok(r.stdout)
}

fn run_rust(name: &str, src: &Path, arg: &str) -> Result<String, String> {
    let exe = cirka_testkit::work_dir("bench", name).join("rust");
    let st = std::process::Command::new("rustc")
        .args(["-O", "-o"])
        .arg(&exe)
        .arg(src)
        .status()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    if !st.success() {
        return Err("rustc failed".into());
    }
    let out = std::process::Command::new(&exe)
        .arg(arg)
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `-- skip-backend: interp` in the first lines: the program uses threads,
/// which the MIR interpreter does not run (bench/session), and is built
/// and run natively instead.
fn native_only(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .take(5)
        .any(|l| l.trim() == "-- skip-backend: interp")
}

/// The output of the program built at -O2 and run natively, without leaks.
fn run_native(name: &str, core: cirka_core::Program, arg: &str) -> Result<String, String> {
    cirka_driver::native::ensure_runtime_built()?;
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("bench", name);
    let out = cirka_driver::pipeline::compile_core(core, name, &opts, false)
        .map_err(|ds| ds[0].message.clone())?;
    let cfg = cirka_driver::Config::from_env();
    let exe = opts.build_dir.join("prog");
    cirka_driver::native::build_mir(&cfg, &out.mir, &opts.build_dir, &exe, &Default::default())?;
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg(arg).env("CIRKA_LEAK_CHECK", "1");
    let r = cirka_testkit::run_with_stdin(cmd, None).map_err(|e| e.to_string())?;
    if r.code != 0 {
        return Err(format!("exit {}\n{}{}", r.code, r.stdout, r.stderr));
    }
    Ok(r.stdout)
}

/// The output of the C program `src` built with `$CIRKA_CLANG` (else
/// `clang`) at -O2, run with `arg`. `Err("cannot run ...")` when the
/// compiler cannot be started (it is optional outside the Docker image).
fn run_c(name: &str, src: &Path, arg: &str) -> Result<String, String> {
    let clang = std::env::var("CIRKA_CLANG").unwrap_or_else(|_| "clang".into());
    let exe = cirka_testkit::work_dir("bench", name).join("c");
    let st = std::process::Command::new(&clang)
        .args(["-O2", "-o"])
        .arg(&exe)
        .arg(src)
        .arg("-lm")
        .status()
        .map_err(|e| format!("cannot run {clang}: {e}"))?;
    if !st.success() {
        return Err(format!("{clang} failed"));
    }
    let out = std::process::Command::new(&exe)
        .arg(arg)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "exit {:?}\n{}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What `rust-intrin/main.rs` prints on a CPU without AVX2 and FMA.
const NO_AVX2: &str = "rust-intrin: this CPU has no AVX2 and FMA\n";

/// The signature of [`run_interp`] and [`run_native`].
type Runner = fn(&str, cirka_core::Program, &str) -> Result<String, String>;

/// The benchmarks of bench/dense (FEAT-0330, 19-dense-simd.md §10.3): the
/// check of `main.cirka` on the MIR interpreter and natively (both without
/// leaks), and those of the Rust and C versions (`rust-intrin/` and
/// `naive/` too), against `<name>/check`. A compiler that cannot be started
/// skips its versions with a note, as `run_rust` does. With `CIRKA_BLESS=1`
/// the interpreter's output becomes the expectation. Returns the failures
/// and the number of versions that ran.
fn dense_programs() -> (Vec<String>, usize) {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo_root().join("bench/dense"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|d| d.join("check").exists())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 6, "bench/dense programs with a `check` file");
    let mut failed = Vec::new();
    let mut ran = 0;
    let runners: [(&str, Runner); 2] = [("interp", run_interp), ("native", run_native)];
    for dir in &dirs {
        let bench = dir.file_name().unwrap().to_string_lossy().to_string();
        let check = std::fs::read_to_string(dir.join("check")).unwrap();
        let (arg, want) = check.split_once('\n').unwrap_or((check.trim_end(), ""));
        let mut want = want.to_string();
        let main = dir.join("main.cirka");
        for (how, run) in runners {
            let name = format!("dense-{bench}-{how}");
            ran += 1;
            match compile(&main).and_then(|core| run(&name, core, arg)) {
                Ok(out) if out == want => {}
                Ok(out) if how == "interp" && cirka_testkit::bless() => {
                    std::fs::write(dir.join("check"), format!("{arg}\n{out}")).unwrap();
                    want = out;
                }
                Ok(out) => failed.push(format!(
                    "dense/{bench}/main.cirka ({how}): output differs\n{}",
                    cirka_testkit::line_diff(&want, &out)
                )),
                Err(e) => failed.push(format!("dense/{bench}/main.cirka ({how}): {e}")),
            }
        }
        let others = [
            ("rust/main.rs", true),
            ("rust-intrin/main.rs", true),
            ("c/main.c", false),
            ("naive/main.c", false),
        ];
        for (file, rust) in others {
            let src = dir.join(file);
            if !src.exists() {
                continue;
            }
            let name = format!("dense-{bench}-{}", file.replace(['/', '.'], "-"));
            let r = if rust {
                run_rust(&name, &src, arg)
            } else {
                run_c(&name, &src, arg)
            };
            match r {
                Ok(out) if out == want => ran += 1,
                Ok(out) if out == NO_AVX2 => eprintln!("dense/{bench}/{file}: skipped (no AVX2)"),
                Ok(out) => failed.push(format!(
                    "dense/{bench}/{file}: output differs\n{}",
                    cirka_testkit::line_diff(&want, &out)
                )),
                Err(e) if e.starts_with("cannot run") => {
                    eprintln!("dense/{bench}/{file}: skipped ({e})");
                }
                Err(e) => failed.push(format!("dense/{bench}/{file}: {e}")),
            }
        }
    }
    (failed, ran)
}

fn skipped(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .take(5)
        .any(|l| l.trim() == "-- achc: skip")
}

#[test]
fn bench_programs() {
    cirka_testkit::init();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(repo_root().join("bench"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|d| d.join("check").exists())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 6, "bench programs with a `check` file");
    cirka_testkit::announce_ghc_comparisons("bench");
    let mut failed = Vec::new();
    let mut ran = 0;
    let mut ghc_compared = 0;
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, || {
                for dir in &dirs {
                    let bench = dir.file_name().unwrap().to_string_lossy().to_string();
                    let check = std::fs::read_to_string(dir.join("check")).unwrap();
                    let (arg, want) = check.split_once('\n').unwrap();
                    let rust = dir.join("rust/main.rs");
                    if rust.exists() {
                        match run_rust(&bench, &rust, arg) {
                            Ok(out) if out == want => {}
                            Ok(out) => failed.push(format!("{bench}/rust: printed\n{out}")),
                            // rustc is optional outside the Docker image.
                            Err(e) if e.starts_with("cannot run") => {}
                            Err(e) => failed.push(format!("{bench}/rust: {e}")),
                        }
                    }
                    let plain = dir.join("plain.hs");
                    if plain.exists()
                        && let Some(r) =
                            cirka_testkit::ghc_reference(&plain, None, &[arg.to_string()])
                    {
                        match r {
                            Ok(g) if g.stdout == want => ghc_compared += 1,
                            Ok(g) => {
                                ghc_compared += 1;
                                failed.push(format!("{bench}/ghc: printed\n{}", g.stdout));
                            }
                            // Skipped only when the probe found no GHC (BUG-0341).
                            Err(e)
                                if e.starts_with("cannot run")
                                    && cirka_testkit::ghc_probe().is_err() => {}
                            Err(e) => failed.push(format!("{bench}/ghc: {e}")),
                        }
                    }
                    for file in ["plain.hs", "own.chs", "main.cirka", "direct.cirka"] {
                        let path = dir.join(file);
                        if !path.exists() || skipped(&path) {
                            continue;
                        }
                        let name = format!("{bench}-{}", file.replace('.', "-"));
                        ran += 1;
                        let run = if native_only(&path) {
                            run_native
                        } else {
                            run_interp
                        };
                        match compile(&path).and_then(|core| run(&name, core, arg)) {
                            Ok(out) if out == want => {}
                            Ok(out) => failed.push(format!(
                                "{bench}/{file}: output differs\n{}",
                                cirka_testkit::line_diff(want, &out)
                            )),
                            Err(e) => failed.push(format!("{bench}/{file}: {e}")),
                        }
                    }
                }
                let (dense_failed, dense_ran) = dense_programs();
                failed.extend(dense_failed);
                // Six programs, each on the interpreter and natively.
                assert!(dense_ran >= 12, "only {dense_ran} bench/dense versions ran");
            })
            .unwrap();
        h.join().unwrap();
    });
    // The count line comes even when cases failed.
    if let Err(m) = cirka_testkit::report_ghc_compared("bench", ghc_compared, "") {
        failed.push(m);
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(ran >= 12, "only {ran} implementations ran");
}

/// The programs of bench/tailcc-xargs (BUG-0334, 22-games-2d.md §11.1),
/// which measure on a Mac what the overflow area of `tailcc` costs on
/// AArch64 (`README.md` there): each `<x>/main.cirka`, given the count on
/// the first line of `<x>/check`, prints the rest of that file, on the MIR
/// interpreter and natively at -O2, without leaks. Short runs of the
/// programs that the Mac runs long, on Linux x86-64, where the overflow
/// area is not used: they check the checksums, which the timing runs
/// compare between the two compilers. The expected lines come from a model
/// of the programs, not from a bless: there is no `CIRKA_BLESS` here.
/// tests/targets.rs checks that the programs use the area on AArch64.
#[test]
fn tailcc_xargs_programs() {
    cirka_testkit::init();
    let dir = repo_root().join("bench/tailcc-xargs");
    let mut failed = Vec::new();
    let mut ran = 0;
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, || {
                let runners: [(&str, Runner); 2] = [("interp", run_interp), ("native", run_native)];
                for prog in ["a", "b", "c", "d"] {
                    let check = std::fs::read_to_string(dir.join(prog).join("check")).unwrap();
                    let (arg, want) = check.split_once('\n').unwrap();
                    let main = dir.join(prog).join("main.cirka");
                    for (how, run) in runners {
                        let name = format!("tailcc-xargs-{prog}-{how}");
                        ran += 1;
                        match compile(&main).and_then(|core| run(&name, core, arg)) {
                            Ok(out) if out == want => {}
                            Ok(out) => failed.push(format!(
                                "tailcc-xargs/{prog} ({how}): output differs\n{}",
                                cirka_testkit::line_diff(want, &out)
                            )),
                            Err(e) => failed.push(format!("tailcc-xargs/{prog} ({how}): {e}")),
                        }
                    }
                }
            })
            .unwrap();
        h.join().unwrap();
    });
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert_eq!(ran, 8);
}

/// The answer of the HTTP benchmark's servers to `GET` (FEAT-0243).
const HTTP_HELLO: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 13\r\n\r\nHello, World!";

/// Talks to the HTTP server on `port`: pipelined requests, a request
/// split across writes, and another method (400, then closed).
fn http_exchange(port: u16) -> Result<(), String> {
    use std::io::{Read, Write};
    let connect = || -> Result<std::net::TcpStream, String> {
        let s = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        Ok(s)
    };
    let read = |s: &mut std::net::TcpStream, n: usize| -> Result<Vec<u8>, String> {
        let mut got = vec![0u8; n];
        s.read_exact(&mut got)
            .map_err(|e| format!("reading {n} bytes: {e}"))?;
        Ok(got)
    };
    let mut s = connect()?;
    s.write_all(b"GET /a HTTP/1.1\r\nHost: localhost\r\n\r\nGET /b HTTP/1.1\r\n\r\n")
        .map_err(|e| e.to_string())?;
    if read(&mut s, 2 * HTTP_HELLO.len())? != [HTTP_HELLO, HTTP_HELLO].concat() {
        return Err("pipelined requests: wrong answers".into());
    }
    s.write_all(b"GET /split HT").map_err(|e| e.to_string())?;
    std::thread::sleep(std::time::Duration::from_millis(20));
    s.write_all(b"TP/1.1\r\n\r\n").map_err(|e| e.to_string())?;
    if read(&mut s, HTTP_HELLO.len())? != HTTP_HELLO {
        return Err("split request: wrong answer".into());
    }
    s.write_all(b"POST / HTTP/1.1\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut rest = Vec::new();
    s.read_to_end(&mut rest).map_err(|e| e.to_string())?;
    let bad: &[u8] = b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    if rest != bad {
        return Err(format!(
            "another method: answered {:?}",
            String::from_utf8_lossy(&rest)
        ));
    }
    Ok(())
}

/// Runs the server `exe` on a free port (printed first) and gives the port
/// to `f`; the server is killed afterwards.
fn with_server(exe: &Path, f: impl FnOnce(u16) -> Result<(), String>) -> Result<(), String> {
    use std::io::BufRead;
    let mut child = std::process::Command::new(exe)
        .arg("0")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    let mut line = String::new();
    let out = child.stdout.take().unwrap();
    let r = std::io::BufReader::new(out)
        .read_line(&mut line)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            line.trim()
                .parse::<u16>()
                .map_err(|_| format!("printed {line:?} instead of the port"))
        })
        .and_then(f);
    let _ = child.kill();
    let _ = child.wait();
    r
}

/// The servers of the HTTP benchmark (bench/http-server/, FEAT-0243)
/// answer as `load.rs` expects, and the load runs against the CirkaLang
/// one. The Rust server and the load need `rustc` (in the Docker image).
#[test]
fn http_server() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cfg = cirka_driver::Config::from_env();
    let dir = repo_root().join("bench/http-server");
    let work = cirka_testkit::work_dir("bench", "http-server");
    let core = compile(&dir.join("server.cirka")).unwrap();
    let mut opts = cirka_driver::pipeline::Options::new("http-server");
    opts.opt_level = 2;
    opts.build_dir = work.clone();
    let out = cirka_driver::pipeline::compile_core(core, "http-server", &opts, false)
        .map_err(|ds| ds[0].message.clone())
        .unwrap();
    let cirka = work.join("server-cirka");
    let native = cirka_driver::native::NativeOptions {
        runtime: cirka_driver::native::RuntimeKind::Debug,
        ..Default::default()
    };
    cirka_driver::native::build_mir(&cfg, &out.mir, &work, &cirka, &native).unwrap();
    let rustc = |src: &str, exe: &str| -> Option<PathBuf> {
        let exe = work.join(exe);
        let st = std::process::Command::new("rustc")
            .args(["-O", "-o"])
            .arg(&exe)
            .arg(dir.join(src))
            .status()
            .ok()?;
        assert!(st.success(), "rustc failed on {src}");
        Some(exe)
    };
    let load = rustc("load.rs", "load");
    with_server(&cirka, |port| {
        http_exchange(port)?;
        if let Some(load) = &load {
            let out = std::process::Command::new(load)
                .args([port.to_string(), "4".into(), "200".into()])
                .output()
                .map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&out.stdout);
            if !out.status.success() || !text.starts_with("requests=800 ") {
                return Err(format!(
                    "load: {text}{}",
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
        Ok(())
    })
    .unwrap();
    if let Some(rust) = rustc("rust/server.rs", "server-rust") {
        with_server(&rust, http_exchange).unwrap();
    }
}

/// The programs of `vm_speed` and their default arguments: larger than the
/// `check` argument and far below `args` (the native comparison), for about
/// one to three seconds on the interpreter in a release build.
/// `CIRKA_VM_BENCH_ARGS="binary-trees=16,mandelbrot=300"` overrides them.
const VM_SPEED_PROGRAMS: &[(&str, &str)] = &[
    ("mandelbrot", "400"),
    ("spectral-norm", "250"),
    ("n-body", "100000"),
    ("binary-search", "64"),
    ("binary-trees", "14"),
    ("array-sort", "200000"),
];

/// The median of the (non-empty) samples.
fn median(v: &[std::time::Duration]) -> std::time::Duration {
    let mut s = v.to_vec();
    s.sort();
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2
    }
}

fn ms(d: std::time::Duration) -> String {
    format!("{:.2}", d.as_secs_f64() * 1000.0)
}

/// Compiles a benchmark source to MIR at -O2 (not timed).
fn compile_mir(name: &str, path: &Path) -> Result<cirka_mir::ir::Module, String> {
    compile_mir_at(name, path, 2)
}

/// Compiles a benchmark source to MIR at the level `opt_level`.
fn compile_mir_at(name: &str, path: &Path, opt_level: u8) -> Result<cirka_mir::ir::Module, String> {
    let core = compile(path)?;
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.opt_level = opt_level;
    opts.build_dir = cirka_testkit::work_dir("bench", name);
    let out = cirka_driver::pipeline::compile_core(core, name, &opts, false)
        .map_err(|ds| ds[0].message.clone())?;
    Ok(out.mir)
}

/// One timed `execute`; the run must exit 0 without leaks.
fn timed_run(
    m: &cirka_mir::ir::Module,
    mode: cirka_mir::interp::RunMode,
    arg: &str,
) -> Result<(std::time::Duration, String, i32), String> {
    let t = std::time::Instant::now();
    let r = cirka_mir::interp::execute(
        m,
        mode,
        &[arg],
        cirka_mir::interp::Io::Captured(b""),
        u64::MAX,
    )?;
    let d = t.elapsed();
    if r.exit_code != 0 || r.leaked != 0 {
        return Err(format!(
            "{mode:?}: exit {} leaked {}\n{}{}",
            r.exit_code, r.leaked, r.stdout, r.stderr
        ));
    }
    Ok((d, r.stdout, r.exit_code))
}

/// Measures the bytecode VM (`RunMode::Fast`) against the reference
/// interpreter (`RunMode::Safe`) in one process (FEAT-1035, 10-testing.md
/// §5). Only the execution is timed, not the compilation to MIR. Run:
/// `cargo test --release --test bench -- --ignored --nocapture vm_speed`.
/// No assertion on speed; a mismatch of the outputs fails.
#[test]
#[ignore]
fn vm_speed() {
    use cirka_mir::interp::RunMode;
    cirka_testkit::init();
    let runs = match std::env::var("CIRKA_VM_BENCH_RUNS") {
        Err(_) => 3,
        Ok(v) => match v.trim().parse::<usize>() {
            Ok(n) if n >= 1 => n.max(3),
            _ => panic!("CIRKA_VM_BENCH_RUNS must be an integer of at least 3 (got {v:?})"),
        },
    };
    let known: Vec<&str> = VM_SPEED_PROGRAMS.iter().map(|(n, _)| *n).collect();
    let mut overrides: Vec<(String, String)> = Vec::new();
    for kv in std::env::var("CIRKA_VM_BENCH_ARGS")
        .unwrap_or_default()
        .split(',')
        .filter(|kv| !kv.trim().is_empty())
    {
        let Some((k, v)) = kv.split_once('=') else {
            panic!(
                "CIRKA_VM_BENCH_ARGS: entry {kv:?} is not name=argument (known programs: {})",
                known.join(", ")
            );
        };
        let (k, v) = (k.trim(), v.trim());
        if !known.contains(&k) || v.is_empty() {
            panic!(
                "CIRKA_VM_BENCH_ARGS: bad entry {kv:?} (known programs: {})",
                known.join(", ")
            );
        }
        overrides.push((k.to_string(), v.to_string()));
    }
    let mut report = String::new();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    report.push_str(&format!(
        "## vm_speed\n\nprofile: {profile}, runs per mode: {runs}, times in ms (execution only, \
         the compilation to MIR is not timed; one untimed warm-up pair first; Safe and Fast alternate, the order too)\n\n"
    ));
    report.push_str(
        "| program | argument | interpreter median | VM median | ratio (interp / VM) \
         | interpreter min / max | VM min / max |\n|---|---|---|---|---|---|---|\n",
    );
    let mut startup = String::new();
    let mut failed = Vec::new();
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, || {
                for (name, default_arg) in VM_SPEED_PROGRAMS {
                    let arg = overrides
                        .iter()
                        .find(|(k, _)| k == name)
                        .map_or(*default_arg, |(_, v)| v.as_str());
                    let path = repo_root().join("bench").join(name).join("main.cirka");
                    let one = || -> Result<String, String> {
                        let m = compile_mir(&format!("vm-speed-{name}"), &path)?;
                        let (mut safe, mut fast) = (Vec::new(), Vec::new());
                        let mut want: Option<(String, i32)> = None;
                        // One untimed warm-up pair, then the timed pairs with
                        // the order alternating.
                        for i in 0..=runs {
                            let order = if i % 2 == 0 {
                                [RunMode::Safe, RunMode::Fast]
                            } else {
                                [RunMode::Fast, RunMode::Safe]
                            };
                            for mode in order {
                                let (d, out, code) = timed_run(&m, mode, arg)?;
                                match &want {
                                    None => want = Some((out, code)),
                                    Some((o, c)) if *o == out && *c == code => {}
                                    Some((o, _)) => {
                                        return Err(format!(
                                            "{mode:?} printed differently:\n{}",
                                            cirka_testkit::line_diff(o, &out)
                                        ));
                                    }
                                }
                                if i == 0 {
                                    continue;
                                }
                                match mode {
                                    RunMode::Safe => safe.push(d),
                                    RunMode::Fast => fast.push(d),
                                }
                            }
                        }
                        let (ms_, mf) = (median(&safe), median(&fast));
                        let mm = |v: &[std::time::Duration]| {
                            format!(
                                "{} / {}",
                                ms(*v.iter().min().unwrap()),
                                ms(*v.iter().max().unwrap())
                            )
                        };
                        Ok(format!(
                            "| {name} | {arg} | {} | {} | {:.2} | {} | {} |\n",
                            ms(ms_),
                            ms(mf),
                            ms_.as_secs_f64() / mf.as_secs_f64().max(1e-9),
                            mm(&safe),
                            mm(&fast)
                        ))
                    };
                    match one() {
                        Ok(row) => report.push_str(&row),
                        Err(e) => failed.push(format!("{name} {arg}: {e}")),
                    }
                }
                // Start-up: a program that prints one line.
                let dir = cirka_testkit::work_dir("bench", "vm-speed-startup");
                let src = dir.join("main.cirka");
                std::fs::write(
                    &src,
                    "module Main;\n\nfn main() -> IO () do {\n  putStrLn \"hello\"\n}\n",
                )
                .unwrap();
                match compile_mir("vm-speed-startup", &src) {
                    Err(e) => failed.push(format!("start-up program: {e}")),
                    Ok(m) => {
                        let n = 10.max(runs);
                        let mut fast = Vec::new();
                        let mut safe = Vec::new();
                        let mut trans = Vec::new();
                        for _ in 0..n {
                            let t = std::time::Instant::now();
                            let p = cirka_mir::bytecode::compile(&m);
                            trans.push(t.elapsed());
                            if let Err(e) = p {
                                failed.push(format!("start-up translation: {e}"));
                            }
                            for mode in [RunMode::Fast, RunMode::Safe] {
                                match timed_run(&m, mode, "") {
                                    Ok((d, out, _)) if out == "hello\n" => match mode {
                                        RunMode::Fast => fast.push(d),
                                        RunMode::Safe => safe.push(d),
                                    },
                                    Ok((_, out, _)) => {
                                        failed.push(format!("start-up program printed {out:?}"))
                                    }
                                    Err(e) => failed.push(format!("start-up program: {e}")),
                                }
                            }
                        }
                        if !fast.is_empty() && !safe.is_empty() && !trans.is_empty() {
                            startup = format!(
                                "\n### start-up (a program printing one line, {n} runs, \
                                 target: under 50 ms)\n\n\
                                 - execute(Fast) median: {} ms (includes the translation)\n\
                                 - bytecode translation alone, median: {} ms\n\
                                 - execute(Safe) median: {} ms\n",
                                ms(median(&fast)),
                                ms(median(&trans)),
                                ms(median(&safe))
                            );
                        }
                    }
                }
            })
            .unwrap();
        h.join().unwrap();
    });
    report.push_str(&startup);
    println!("{report}");
    if let Ok(out) = std::env::var("CIRKA_BENCH_OUT")
        && !out.is_empty()
    {
        std::fs::write(&out, &report).unwrap();
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The `cirka-mir` binary of the workspace (`crates/cirka-driver`), built
/// in the profile of this test, as `cli_bins` builds `achc` and `cirka`.
fn cirka_mir_bin() -> PathBuf {
    build_in_profile(&["-p", "cirka-driver", "--bin", "cirka-mir"]).join("cirka-mir")
}

/// Runs `cargo build -q <args>` in the profile of this test and returns
/// the directory of the binaries of that profile.
fn build_in_profile(args: &[&str]) -> PathBuf {
    let release = !cfg!(debug_assertions);
    let mut cmd = std::process::Command::new(env!("CARGO"));
    cmd.arg("build").arg("-q").args(args);
    if release {
        cmd.arg("--release");
    }
    let st = cmd.current_dir(repo_root()).status().unwrap();
    assert!(st.success(), "cargo build {args:?} failed");
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| repo_root().join("target"));
    let target = if target.is_relative() {
        repo_root().join(target)
    } else {
        target
    };
    target.join(if release { "release" } else { "debug" })
}

/// Whether `cmd --version` runs.
fn tool_runs(cmd: &str) -> bool {
    std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The summary and the first `n` functions of a `callgrind_annotate`
/// report (the lines after the `file:function` header).
fn annotate_top(report: &str, n: usize) -> String {
    let lines: Vec<&str> = report.lines().collect();
    let Some(h) = lines.iter().position(|l| l.contains("file:function")) else {
        return lines
            .iter()
            .take(n + 20)
            .map(|l| format!("{l}\n"))
            .collect();
    };
    let mut out = String::new();
    if let Some(t) = lines.iter().find(|l| l.contains("PROGRAM TOTALS")) {
        out.push_str(t);
        out.push('\n');
    }
    out.push_str(lines[h]);
    out.push('\n');
    let shown = lines[h + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("----"))
        .take(n);
    for l in shown {
        // Long (generic) Rust names are cut for the report.
        let l: String = l.chars().take(220).collect();
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// The `n` source lines with the highest counts in the auto-annotated
/// sources of a `callgrind_annotate --auto=yes` report, among the files
/// whose path ends with one of `files`: count, file name, line number and
/// text. The report gives each file as `-- Auto-annotated source: <path>`
/// and each run of lines after `-- line <n> ----`; a line is a count (or
/// `.`), perhaps a percentage in parentheses, then the source.
fn hot_lines(report: &str, files: &[&str], n: usize) -> String {
    let mut found: Vec<(u64, String, usize, String)> = Vec::new();
    let mut file: Option<String> = None;
    let mut line = 1usize;
    for l in report.lines() {
        if let Some(path) = l.strip_prefix("-- Auto-annotated source:") {
            let path = path.trim();
            file = files
                .iter()
                .any(|f| path.ends_with(f))
                .then(|| path.rsplit('/').next().unwrap_or(path).to_string());
            line = 1;
            continue;
        }
        if let Some(rest) = l.strip_prefix("-- line ") {
            if let Some(k) = rest.split_whitespace().next().and_then(|k| k.parse().ok()) {
                line = k;
            }
            continue;
        }
        if l.starts_with("--") {
            continue;
        }
        let Some(name) = &file else {
            continue;
        };
        let t = l.trim_start();
        let (count, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        let value = if count == "." {
            Some(0)
        } else if !count.is_empty() && count.chars().all(|c| c.is_ascii_digit() || c == ',') {
            count.replace(',', "").parse::<u64>().ok()
        } else {
            None
        };
        let Some(value) = value else {
            continue;
        };
        let mut text = rest.trim_start();
        if text.starts_with('(')
            && let Some(end) = text.find("%)")
        {
            text = text[end + 2..].trim_start();
        }
        if value > 0 {
            let text: String = text.chars().take(110).collect();
            found.push((value, name.clone(), line, text));
        }
        line += 1;
    }
    found.sort_by_key(|e| std::cmp::Reverse(e.0));
    found
        .iter()
        .take(n)
        .map(|(c, f, l, t)| format!("{c:>14}  {f}:{l}  {t}\n"))
        .collect()
}

/// The instruction total (`Ir`) of a callgrind output file: its
/// `summary:` (or `totals:`) line.
fn callgrind_total(cg: &Path) -> Result<u64, String> {
    let text = std::fs::read_to_string(cg).map_err(|e| format!("read {}: {e}", cg.display()))?;
    text.lines()
        .find_map(|l| {
            l.strip_prefix("summary:")
                .or_else(|| l.strip_prefix("totals:"))
        })
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("no instruction total in {}", cg.display()))
}

/// Profiles the programs of `vm_speed` under callgrind, one program and
/// mode at a time (FEAT-1035, 10-testing.md §5): each is compiled to MIR at
/// -O2, written with the MIR printer to the work directory and run by
/// `cirka-mir exec --mode=<mode>` under `valgrind --tool=callgrind`, in
/// each mode. The test prints a table of the instruction totals per mode
/// and their ratio (Safe / Fast), which, unlike times, a noisy machine
/// does not change; then, for the Fast mode, the top 40 functions of
/// `callgrind_annotate` by own cost (`--inclusive=no`) and by cost with
/// callees (`--inclusive=yes`). Run:
/// `cargo test --release --test bench -- --ignored --nocapture vm_profile`.
/// Without valgrind (or `callgrind_annotate`) it says so and passes.
///
/// - `CIRKA_VM_PROFILE`: the programs, as `binary-trees,n-body=50000`
///   (default `mandelbrot,binary-trees,n-body`; without `=`, the argument
///   of `vm_speed`);
/// - `CIRKA_VM_PROFILE_MODES`: the modes, `fast,safe` by default (`fast`
///   alone skips the slow interpreter runs);
/// - `CIRKA_VALGRIND_BIN`: the valgrind command.
#[test]
#[ignore]
fn vm_profile() {
    use cirka_mir::interp::RunMode;
    cirka_testkit::init();
    let valgrind = std::env::var("CIRKA_VALGRIND_BIN")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "valgrind".into());
    if !tool_runs(&valgrind) {
        println!("vm_profile: skipped, `{valgrind} --version` does not run (no valgrind)");
        return;
    }
    // Its `--version` may exit with a failure status: only its start counts.
    if std::process::Command::new("callgrind_annotate")
        .arg("--help")
        .output()
        .is_err()
    {
        println!("vm_profile: skipped, `callgrind_annotate` cannot be started");
        return;
    }
    let mut modes: Vec<RunMode> = Vec::new();
    let mode_spec = std::env::var("CIRKA_VM_PROFILE_MODES")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "fast,safe".into());
    for m in mode_spec.split(',').filter(|m| !m.trim().is_empty()) {
        match RunMode::parse(m.trim()) {
            Some(mode) if !modes.contains(&mode) => modes.push(mode),
            Some(_) => {}
            None => panic!("CIRKA_VM_PROFILE_MODES: unknown mode {m:?} (fast or safe)"),
        }
    }
    let known: Vec<&str> = VM_SPEED_PROGRAMS.iter().map(|(n, _)| *n).collect();
    let spec = std::env::var("CIRKA_VM_PROFILE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "mandelbrot,binary-trees,n-body".into());
    let mut programs: Vec<(String, String)> = Vec::new();
    for item in spec.split(',').filter(|s| !s.trim().is_empty()) {
        let (name, arg) = match item.split_once('=') {
            Some((n, a)) => (n.trim(), Some(a.trim())),
            None => (item.trim(), None),
        };
        let Some((_, default_arg)) = VM_SPEED_PROGRAMS.iter().find(|(n, _)| *n == name) else {
            panic!(
                "CIRKA_VM_PROFILE: unknown program {name:?} (known programs: {})",
                known.join(", ")
            );
        };
        let arg = match arg {
            Some("") => panic!("CIRKA_VM_PROFILE: empty argument in {item:?}"),
            Some(a) => a,
            None => *default_arg,
        };
        programs.push((name.to_string(), arg.to_string()));
    }
    let bin = cirka_mir_bin();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut failed = Vec::new();
    let mut table = format!(
        "## vm_profile: instruction totals (callgrind Ir, {profile} build)\n\n\
         | program | argument | Safe (interpreter) | Fast (VM) | ratio (Safe / Fast) |\n\
         |---|---|---|---|---|\n"
    );
    let mut details = String::new();
    for (name, arg) in &programs {
        let one = |mode: RunMode, details: &mut String| -> Result<u64, String> {
            let path = repo_root().join("bench").join(name).join("main.cirka");
            let case = format!("vm-profile-{name}");
            let dir = cirka_testkit::work_dir("bench", &case);
            // The compiler needs the large stack of the other tests.
            let text = std::thread::scope(|s| {
                std::thread::Builder::new()
                    .stack_size(cirka_testkit::COMPILER_STACK)
                    .spawn_scoped(s, || {
                        compile_mir(&case, &path).map(|m| cirka_mir::print_module(&m))
                    })
                    .unwrap()
                    .join()
                    .unwrap()
            })?;
            let mir = dir.join(format!("{name}.mir"));
            std::fs::write(&mir, text).map_err(|e| format!("write {}: {e}", mir.display()))?;
            let cg = dir.join(format!("cg-{}.out", mode.name()));
            let _ = std::fs::remove_file(&cg);
            let out = std::process::Command::new(&valgrind)
                .arg("-q")
                .arg("--tool=callgrind")
                .arg(format!("--callgrind-out-file={}", cg.display()))
                .arg(&bin)
                .arg("exec")
                .arg(format!("--mode={}", mode.name()))
                .arg(mir)
                .arg("--")
                .arg(arg)
                .output()
                .map_err(|e| format!("cannot run {valgrind}: {e}"))?;
            if !out.status.success() {
                return Err(format!(
                    "cirka-mir exec --mode={} under callgrind failed ({}):\n{}{}",
                    mode.name(),
                    out.status,
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
            let total = callgrind_total(&cg)?;
            if mode != RunMode::Fast {
                return Ok(total);
            }
            details.push_str(&format!(
                "## vm_profile: {name} {arg}, mode fast ({profile} build)\n\n"
            ));
            for inclusive in ["no", "yes"] {
                let a = std::process::Command::new("callgrind_annotate")
                    .arg(format!("--inclusive={inclusive}"))
                    .arg("--threshold=100")
                    .arg("--auto=no")
                    .arg(&cg)
                    .output()
                    .map_err(|e| format!("cannot run callgrind_annotate: {e}"))?;
                if !a.status.success() {
                    return Err(format!(
                        "callgrind_annotate --inclusive={inclusive} failed:\n{}",
                        String::from_utf8_lossy(&a.stderr)
                    ));
                }
                details.push_str(&format!(
                    "### callgrind_annotate --inclusive={inclusive} (top 40)\n\n```\n{}```\n\n",
                    annotate_top(&String::from_utf8_lossy(&a.stdout), 40)
                ));
            }
            // The hottest source lines of the VM, the compiler of the
            // bytecode and the machine (code inlined into `exec` counts at
            // its own line).
            let a = std::process::Command::new("callgrind_annotate")
                .arg("--inclusive=no")
                .arg("--threshold=100")
                .arg("--auto=yes")
                .arg(format!("--include={}", repo_root().display()))
                .arg(&cg)
                .output()
                .map_err(|e| format!("cannot run callgrind_annotate: {e}"))?;
            if !a.status.success() {
                return Err(format!(
                    "callgrind_annotate --auto=yes failed:\n{}",
                    String::from_utf8_lossy(&a.stderr)
                ));
            }
            details.push_str(&format!(
                "### hottest lines of vm.rs, bytecode.rs and interp.rs (own cost, top 30)\n\n```\n{}```\n\n",
                hot_lines(
                    &String::from_utf8_lossy(&a.stdout),
                    &[
                        "cirka-mir/src/vm.rs",
                        "cirka-mir/src/bytecode.rs",
                        "cirka-mir/src/interp.rs"
                    ],
                    30
                )
            ));
            Ok(total)
        };
        let mut totals: [Option<u64>; 2] = [None, None];
        for &mode in &modes {
            match one(mode, &mut details) {
                Ok(t) => totals[(mode == RunMode::Fast) as usize] = Some(t),
                Err(e) => failed.push(format!("{name} {arg} {}: {e}", mode.name())),
            }
        }
        let cell = |t: Option<u64>| match t {
            Some(t) => t.to_string(),
            None => "-".to_string(),
        };
        let ratio = match totals {
            [Some(s), Some(f)] if f > 0 => format!("{:.2}", s as f64 / f as f64),
            _ => "-".to_string(),
        };
        table.push_str(&format!(
            "| {name} | {arg} | {} | {} | {ratio} |\n",
            cell(totals[0]),
            cell(totals[1])
        ));
    }
    println!("{table}\n{details}");
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

// ---------------------------------------------------------------------
// The edit-run loop (FEAT-0309)

/// The frontend of an `edit_run` program.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lang {
    Cirka,
    Achc,
}

/// A program of `edit_run`: its files (name, text). The first is the main
/// file; each edit writes `edit <n>` where it says `EDIT`. The others are
/// written once and never change (unchanged dependency modules).
struct EditCase {
    name: &'static str,
    lang: Lang,
    files: &'static [(&'static str, &'static str)],
}

/// A program that imports several modules of the standard library and
/// one module of its own.
const EDIT_CIRKA_STD: &str = "module Main;

import Std.Math;
import Std.Env as Env;
import Std.Time as T;
import Std.Fs as Fs;
import Std.Process (processId);
import Util;

fn r3(x : Float) -> Float { round (x * 1000.0) / 1000.0 }

fn main(env : Cap Environment, clk : Cap Clock) -> IO () do {
  as <- Env.args;
  print (Prelude.length as);
  v <- Env.getEnv env \"CIRKA_EDIT_RUN_SURELY_UNSET_VARIABLE\";
  print v;
  t0 <- T.monotonic clk;
  t1 <- T.monotonic clk;
  print (t1 >= t0);
  print (r3 (sqrt 2.0));
  putStrLn (greet \"EDIT\")
}
";

const EDIT_CIRKA_UTIL: &str = "module Util;

fn greet(s : String) -> String { \"hello, \" ++ s }
";

/// The same for aCHC: several modules of the base library (the mtl ones
/// re-export more) and one of its own.
const EDIT_ACHC_BASE: &str = "module Main where

import Control.Monad.State
import Data.Char (toUpper)
import Data.List (nub, sort)
import Data.Maybe (fromMaybe)
import System.Environment (getArgs)
import Util (greet)

main :: IO ()
main = do
  args <- getArgs
  print (length args)
  print (sort (nub [3, 1, 2, 3 :: Int]))
  putStrLn (map toUpper \"abc\")
  print (fromMaybe 0 (Just (5 :: Int)))
  forM_ [1, 2 :: Int] print
  print (evalState (modify (+ 1) >> get) (41 :: Int))
  putStrLn (greet \"EDIT\")
";

const EDIT_ACHC_UTIL: &str = "module Util (greet) where

greet :: String -> String
greet s = \"hello, \" ++ s
";

const EDIT_CASES: &[EditCase] = &[
    EditCase {
        name: "cirka-small",
        lang: Lang::Cirka,
        files: &[(
            "Main.cirka",
            "module Main;\n\nfn main() -> IO () do {\n  putStrLn \"hello, EDIT\"\n}\n",
        )],
    },
    EditCase {
        name: "cirka-std",
        lang: Lang::Cirka,
        files: &[
            ("Main.cirka", EDIT_CIRKA_STD),
            ("Util.cirka", EDIT_CIRKA_UTIL),
        ],
    },
    EditCase {
        name: "achc-small",
        lang: Lang::Achc,
        files: &[(
            "Main.hs",
            "main :: IO ()\nmain = putStrLn \"hello, EDIT\"\n",
        )],
    },
    EditCase {
        name: "achc-base",
        lang: Lang::Achc,
        files: &[("Main.hs", EDIT_ACHC_BASE), ("Util.hs", EDIT_ACHC_UTIL)],
    },
];

/// The edits after the first (cold) compile.
const EDIT_RUNS: usize = 5;

/// Stage times of one run (stage, seconds), in the order they ended; a
/// stage may come more than once (its times add up).
type Stages = Vec<(String, f64)>;

/// The stage of the whole edit-to-run time in this process.
const EDIT_TO_RUN: &str = "edit to run (compile + execution)";
/// The stage of the wall time of a whole command.
const WALL: &str = "wall time of the command";

/// How long parsing every source file of `sm` takes alone: the frontends
/// time parsing together with name resolution, which loads the imported
/// modules as it goes. (Re-measured after the compile, so the files are
/// in memory.)
fn reparse(sm: &SourceMap) -> std::time::Duration {
    use cirka_diagnostics::FileId;
    let t = std::time::Instant::now();
    let mut i = 0;
    while let Some(f) = sm.get(FileId(i)) {
        let id = FileId(i);
        if f.name.ends_with(".cirka") {
            let _ = cirkalang_syntax::parse_with(cirkalang_syntax::Syntax::V2, id, &f.text);
        } else if f.name.ends_with(".chs") {
            let _ = achc_syntax::parse_with(id, &f.text, achc_syntax::CHS_EXTENSIONS);
        } else if f.name.ends_with(".hs") {
            let _ = achc_syntax::parse(id, &f.text);
        }
        i += 1;
    }
    t.elapsed()
}

/// Compiles and runs the main file of `case` in `dir` in this process, as
/// `run --interp` does (the frontend, `compile_core` without LLVM IR, the
/// VM), through `cache` (FEAT-0309, ADR-213), with `build` as the build
/// directory. Returns the stage times: those of `--time-passes`
/// (`Options::timings`; the frontend's and `compile_core`'s only on a
/// miss), the whole compile, parsing alone, the bytecode translation alone
/// and the execution; and the program's output.
fn edit_run_in_process(
    case: &EditCase,
    dir: &Path,
    build: &Path,
    cache: &mut cirka_driver::cache::FrontendCache,
    opt_level: u8,
) -> Result<(Stages, String), String> {
    use cirka_driver::pipeline::{Options, Timings};
    use cirka_mir::interp::{Io, RunMode, execute};
    let render_all = |sm: &SourceMap, ds: &[cirka_diagnostics::Diagnostic]| {
        ds.iter()
            .map(|d| render(d, sm, Style::Plain))
            .collect::<String>()
    };
    let main = dir.join(case.files[0].0);
    let mut opts = Options::new("Main");
    opts.build_dir = build.to_path_buf();
    opts.skip_llvm = true;
    opts.opt_level = opt_level;
    let timings = Timings::new();
    opts.timings = Some(timings.clone());
    let mut sm = SourceMap::new();
    let t = std::time::Instant::now();
    let c = cache
        .compile(&mut sm, &main, &opts)
        .ok_or("the frontend does not take the file")?
        .map_err(|ds| render_all(&sm, &ds))?;
    let compile = t.elapsed();
    let mut stages = timings.take();
    stages.push((
        "compile (cache check, frontend, Core to verified MIR)".into(),
        compile.as_secs_f64(),
    ));
    stages.push((
        "parsing alone (re-measured, part of the frontend)".into(),
        reparse(&sm).as_secs_f64(),
    ));
    let mir = &c.output.mir;
    let t = std::time::Instant::now();
    let _ = cirka_mir::bytecode::compile(mir)?;
    stages.push((
        "bytecode translation alone (part of the execution)".into(),
        t.elapsed().as_secs_f64(),
    ));
    let no_args: [&str; 0] = [];
    let t = std::time::Instant::now();
    let r = execute(mir, RunMode::Fast, &no_args, Io::Captured(b""), u64::MAX)?;
    let run = t.elapsed();
    stages.push((
        "execution (VM, with the translation)".into(),
        run.as_secs_f64(),
    ));
    stages.push((EDIT_TO_RUN.into(), (compile + run).as_secs_f64()));
    if r.exit_code != 0 || r.leaked != 0 {
        return Err(format!(
            "exit {} leaked {}\n{}{}",
            r.exit_code, r.leaked, r.stdout, r.stderr
        ));
    }
    Ok((stages, r.stdout))
}

/// A line of `--time-passes` (`time:     0.012 s  stage`) as (stage,
/// seconds).
fn parse_time_line(l: &str) -> Option<(String, f64)> {
    let (secs, stage) = l.strip_prefix("time:")?.trim_start().split_once(" s  ")?;
    Some((stage.to_string(), secs.trim().parse().ok()?))
}

/// `<bin> run [--interp] --time-passes <main file>` in `dir`: the stage
/// times it printed and the wall time of the command, and the program's
/// output.
fn edit_run_cli(
    bin: &Path,
    interp: bool,
    case: &EditCase,
    dir: &Path,
) -> Result<(Stages, String), String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("run");
    if interp {
        cmd.arg("--interp");
    }
    cmd.arg("--time-passes")
        .arg(case.files[0].0)
        .current_dir(dir)
        .env("NO_COLOR", "1");
    let t = std::time::Instant::now();
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {}: {e}", bin.display()))?;
    let wall = t.elapsed();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(format!(
            "`{} run{}` ended with {}:\n{stderr}",
            bin.display(),
            if interp { " --interp" } else { "" },
            out.status
        ));
    }
    let mut stages: Stages = stderr.lines().filter_map(parse_time_line).collect();
    stages.push((WALL.into(), wall.as_secs_f64()));
    Ok((stages, String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// The median of (non-empty) samples.
fn median_f64(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// The time of `stage` in one run (the sum when it comes more than once).
fn stage_time(run: &[(String, f64)], stage: &str) -> Option<f64> {
    let v: Vec<f64> = run
        .iter()
        .filter(|(s, _)| s == stage)
        .map(|(_, t)| *t)
        .collect();
    (!v.is_empty()).then(|| v.iter().sum())
}

/// A cell of a table: the time of one run, or the median (min - max) of
/// several, in ms.
fn time_cell(v: &[f64]) -> String {
    let ms = |x: f64| format!("{:.1}", x * 1000.0);
    match v {
        [] => "-".to_string(),
        [x] => ms(*x),
        _ => {
            let min = v.iter().copied().fold(f64::INFINITY, f64::min);
            let max = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            format!("{} ({} - {})", ms(median_f64(v)), ms(min), ms(max))
        }
    }
}

/// A table with a row per stage (in the order they first come) and a
/// column per group of runs.
fn stage_table(cols: &[(&str, &[Stages])]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for (_, runs) in cols {
        for run in *runs {
            for (n, _) in run {
                if !names.contains(&n.as_str()) {
                    names.push(n);
                }
            }
        }
    }
    let mut s = String::from("| stage |");
    for (h, _) in cols {
        s.push_str(&format!(" {h} |"));
    }
    s.push_str("\n|---|");
    for _ in cols {
        s.push_str("---|");
    }
    s.push('\n');
    for n in names {
        s.push_str(&format!("| {n} |"));
        for (_, runs) in cols {
            let v: Vec<f64> = runs.iter().filter_map(|r| stage_time(r, n)).collect();
            s.push_str(&format!(" {} |", time_cell(&v)));
        }
        s.push('\n');
    }
    s
}

/// The median of `stage` over `runs`, in ms.
fn stage_median(runs: &[Stages], stage: &str) -> Option<f64> {
    let v: Vec<f64> = runs.iter().filter_map(|r| stage_time(r, stage)).collect();
    (!v.is_empty()).then(|| median_f64(&v) * 1000.0)
}

/// Measures one program of `edit_run`: its section of the report and its
/// row of the summary. A wrong output is added to `failed`; an error that
/// stops the measurement is returned.
fn edit_case(
    case: &EditCase,
    bin: &Path,
    native: bool,
    failed: &mut Vec<String>,
) -> Result<(String, String), String> {
    let dir = cirka_testkit::work_dir("bench", &format!("edit-run-{}", case.name));
    let _ = std::fs::remove_dir_all(&dir);
    let failures_before = failed.len();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Writes the files for edit `n` and returns its marker.
    let write = |n: usize| -> Result<String, String> {
        let marker = format!("edit {n}");
        for (i, (file, text)) in case.files.iter().enumerate() {
            let written = if i == 0 {
                std::fs::write(dir.join(file), text.replace("EDIT", &marker))
            } else if n == 0 {
                std::fs::write(dir.join(file), text)
            } else {
                Ok(())
            };
            written.map_err(|e| format!("cannot write {file}: {e}"))?;
        }
        Ok(marker)
    };
    // The outputs of each edit, by who ran it; they must agree.
    let mut outputs: Vec<Vec<(&str, String)>> = vec![Vec::new(); EDIT_RUNS + 1];
    // In this process: the first compile, then the edits (warm). One
    // cache for the whole loop, as `--watch` and the REPL keep one.
    let build_in = dir.join("_build-in-process");
    let mut cache = cirka_driver::cache::FrontendCache::new(match case.lang {
        Lang::Cirka => cirka::cache_spec(),
        Lang::Achc => achc::cache_spec(),
    });
    let (mut in_first, mut in_warm) = (Vec::new(), Vec::new());
    for (n, outs) in outputs.iter_mut().enumerate() {
        write(n)?;
        let (st, out) = edit_run_in_process(case, &dir, &build_in, &mut cache, 2)?;
        outs.push(("in process", out));
        if n == 0 {
            in_first.push(st);
        } else {
            in_warm.push(st);
        }
    }
    // Run again without an edit: the cache answers.
    let mut in_hit = Vec::new();
    for _ in 0..EDIT_RUNS {
        let (st, out) = edit_run_in_process(case, &dir, &build_in, &mut cache, 2)?;
        outputs[EDIT_RUNS].push(("in process, unchanged", out));
        in_hit.push(st);
    }
    let cache_stats = cache.stats();
    if cache_stats.hits != EDIT_RUNS as u64 {
        failed.push(format!(
            "{}: the cache answered {} of the {EDIT_RUNS} unchanged runs ({cache_stats:?})",
            case.name, cache_stats.hits
        ));
    }
    // One process per run. The first run of each command starts from an
    // empty build directory (the SMT cache too); the edits keep it. One
    // untimed `--version` first; `--interp` and the native build
    // alternate, the order too.
    let _ = std::process::Command::new(bin).arg("--version").output();
    let (mut i_cold, mut i_warm, mut n_cold, mut n_warm) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (n, outs) in outputs.iter_mut().enumerate() {
        write(n)?;
        let order: &[bool] = match (native, n % 2) {
            (false, _) => &[true],
            (true, 0) => &[true, false],
            (true, _) => &[false, true],
        };
        for &interp in order {
            if n == 0 {
                let _ = std::fs::remove_dir_all(dir.join("_build"));
            }
            let (st, out) = edit_run_cli(bin, interp, case, &dir)?;
            outs.push((if interp { "run --interp" } else { "run" }, out));
            match (interp, n) {
                (true, 0) => i_cold.push(st),
                (true, _) => i_warm.push(st),
                (false, 0) => n_cold.push(st),
                (false, _) => n_warm.push(st),
            }
        }
    }
    for (n, outs) in outputs.iter().enumerate() {
        let marker = format!("hello, edit {n}");
        let (first, want) = &outs[0];
        if !want.lines().any(|l| l == marker) {
            failed.push(format!(
                "{} edit {n}: `{marker}` not printed ({first}):\n{want}",
                case.name
            ));
        }
        for (who, out) in &outs[1..] {
            if out != want {
                failed.push(format!(
                    "{} edit {n}: {who} printed differently from {first}:\n{}",
                    case.name,
                    cirka_testkit::line_diff(want, out)
                ));
            }
        }
    }
    // The start-up of the command alone.
    let mut startup = Vec::new();
    for _ in 0..EDIT_RUNS {
        let t = std::time::Instant::now();
        let _ = std::process::Command::new(bin).arg("--version").output();
        startup.push(t.elapsed().as_secs_f64());
    }
    let tool = match case.lang {
        Lang::Cirka => "cirka",
        Lang::Achc => "achc",
    };
    let mut section = format!(
        "### {} ({} files, `{tool}`)\n\n\
         In this process (the frontend, `compile_core` without LLVM IR and the VM, as \
         `run --interp` does them, through one `FrontendCache`): first is the first compile \
         of the program in this process (one run; after the first program, the work done \
         once per process, such as reading aCHC's `prims.core`, is already done), warm the \
         {EDIT_RUNS} edits of the main file after it (each a miss), unchanged {EDIT_RUNS} \
         runs without an edit (each a hit).\n\n",
        case.name,
        case.files.len()
    );
    section.push_str(&stage_table(&[
        ("first", &in_first[..]),
        ("warm: median (min - max)", &in_warm[..]),
        ("unchanged (cache hit)", &in_hit[..]),
    ]));
    section.push_str(&format!(
        "\nOne process per run (`{tool} run --interp` and `{tool} run` with `--time-passes`; \
         the stages it prints and the wall time). Start-up of `{tool} --version`: {} ms.\n\n",
        time_cell(&startup)
    ));
    section.push_str(&stage_table(&[
        ("--interp cold", &i_cold[..]),
        ("--interp warm", &i_warm[..]),
        ("native cold", &n_cold[..]),
        ("native warm", &n_warm[..]),
    ]));
    section.push('\n');
    let cell = |x: Option<f64>| x.map_or_else(|| "-".to_string(), |x| format!("{x:.1}"));
    let in_warm_ms = stage_median(&in_warm, EDIT_TO_RUN);
    let i_warm_ms = stage_median(&i_warm, WALL);
    let n_warm_ms = stage_median(&n_warm, WALL);
    let ratio = match (n_warm_ms, i_warm_ms) {
        (Some(n), Some(i)) if i > 0.0 => format!("{:.1}", n / i),
        _ => "-".to_string(),
    };
    let row = format!(
        "| {} | {} | {} | {} | {} | {} | {} | {ratio} |\n",
        case.name,
        cell(stage_median(&in_first, EDIT_TO_RUN)),
        cell(in_warm_ms),
        cell(stage_median(&in_hit, EDIT_TO_RUN)),
        cell(stage_median(&i_cold, WALL)),
        cell(i_warm_ms),
        cell(n_warm_ms),
    );
    // Kept when this case failed: its files explain the failure.
    if failed.len() == failures_before {
        let _ = std::fs::remove_dir_all(&dir);
    }
    Ok((section, row))
}

/// The edit-run loop (FEAT-0309, 10-testing.md §5): each program is
/// compiled and run, then its main file is edited and it is compiled and
/// run again, `EDIT_RUNS` times; in this process (the stages of
/// `--time-passes` through `Options::timings`, plus the translation and
/// the execution) and through the commands (`run --interp` and the
/// native `run`, one process each). The outputs of an edit must agree
/// and show the edit. Run:
/// `cargo test --release --test bench -- --ignored --nocapture edit_run`.
/// No assertion on speed.
#[test]
#[ignore]
fn edit_run() {
    cirka_testkit::init();
    let bins = build_in_profile(&["-p", "achc", "-p", "cirka"]);
    let mut failed = Vec::new();
    // Without the runtime only `--interp` is measured; the report says
    // why.
    let (native, native_note) = match cirka_driver::native::ensure_runtime_built() {
        Ok(()) => (true, String::new()),
        Err(e) => (
            false,
            format!("no native runs (the runtime cannot be built: {e})\n\n"),
        ),
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut report = format!(
        "## edit_run\n\nprofile: {profile}, edits after the first run: {EDIT_RUNS}, times in ms \
         (this summary: medians; the tables below give the minimum and maximum too)\n\n\
         {native_note}\
         | program | in process first | in process warm | in process unchanged (cache hit) \
         | `run --interp` cold | `run --interp` warm | `run` (native) warm \
         | native / `--interp` (warm) |\n\
         |---|---|---|---|---|---|---|---|\n"
    );
    let mut sections = String::new();
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, || {
                for case in EDIT_CASES {
                    let bin = bins.join(match case.lang {
                        Lang::Cirka => "cirka",
                        Lang::Achc => "achc",
                    });
                    match edit_case(case, &bin, native, &mut failed) {
                        Ok((section, row)) => {
                            report.push_str(&row);
                            sections.push_str(&section);
                            sections.push('\n');
                        }
                        Err(e) => failed.push(format!("{}: {e}", case.name)),
                    }
                }
            })
            .unwrap();
        h.join().unwrap();
    });
    report.push('\n');
    report.push_str(&sections);
    println!("{report}");
    if let Ok(out) = std::env::var("CIRKA_BENCH_OUT")
        && !out.is_empty()
    {
        std::fs::write(&out, &report).unwrap();
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

// ---------------------------------------------------------------------
// The optimization level of `--interp` and a profile of the front ends
// (FEAT-0309, round 3: measurements only)

/// The levels `interp_levels` compares. -O1 runs the same Core pipeline as
/// -O2 (`compile_core` optimizes when `opt_level > 0`; the levels differ
/// only in clang's level, which `--interp` does not use), so `--interp` at
/// -O1 is -O2.
const INTERP_LEVELS: [u8; 2] = [0, 2];

/// Writes the files of `case` for edit `n` into `dir` (the main file with
/// `edit <n>`; the others at the first edit only).
fn write_edit(case: &EditCase, dir: &Path, n: usize) -> Result<(), String> {
    for (i, (file, text)) in case.files.iter().enumerate() {
        let written = if i == 0 {
            std::fs::write(dir.join(file), text.replace("EDIT", &format!("edit {n}")))
        } else if n == 0 {
            std::fs::write(dir.join(file), text)
        } else {
            Ok(())
        };
        written.map_err(|e| format!("cannot write {file}: {e}"))?;
    }
    Ok(())
}

/// A fresh, empty work directory of the bench.
fn fresh_dir(case: &str) -> Result<PathBuf, String> {
    let dir = cirka_testkit::work_dir("bench", case);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// The edit-run loop of `case` at each of [`INTERP_LEVELS`], in this
/// process through a `FrontendCache` (as `edit_run`): its row of the
/// table. The outputs of an edit must agree between the levels.
fn level_edit_runs(case: &EditCase) -> Result<String, String> {
    let mut row = format!("| {} |", case.name);
    let mut core_cells = String::new();
    let mut first: Vec<String> = Vec::new();
    for level in INTERP_LEVELS {
        let dir = fresh_dir(&format!("interp-levels-{}-O{level}", case.name))?;
        let build = dir.join("_build-in-process");
        let mut cache = cirka_driver::cache::FrontendCache::new(match case.lang {
            Lang::Cirka => cirka::cache_spec(),
            Lang::Achc => achc::cache_spec(),
        });
        let mut warm = Vec::new();
        for n in 0..=EDIT_RUNS {
            write_edit(case, &dir, n)?;
            let (st, out) = edit_run_in_process(case, &dir, &build, &mut cache, level)?;
            let marker = format!("hello, edit {n}");
            if !out.lines().any(|l| l == marker) {
                return Err(format!(
                    "-O{level} edit {n}: `{marker}` not printed:\n{out}"
                ));
            }
            match first.get(n) {
                None => first.push(out),
                Some(want) if *want == out => {}
                Some(want) => {
                    return Err(format!(
                        "-O{level} edit {n} printed differently from -O{}:\n{}",
                        INTERP_LEVELS[0],
                        cirka_testkit::line_diff(want, &out)
                    ));
                }
            }
            if n > 0 {
                warm.push(st);
            }
        }
        let cell = |x: Option<f64>| x.map_or_else(|| "-".to_string(), |x| format!("{x:.1}"));
        row.push_str(&format!(" {} |", cell(stage_median(&warm, EDIT_TO_RUN))));
        // -O0 has no optimizations, only the state token of IO actions.
        let core =
            stage_median(&warm, "Core optimizations").or_else(|| stage_median(&warm, "IO actions"));
        core_cells.push_str(&format!(" {} |", cell(core)));
        let _ = std::fs::remove_dir_all(&dir);
    }
    row.push_str(&core_cells);
    row.push('\n');
    Ok(row)
}

/// The trade-off of the optimization level of `--interp` (FEAT-0309):
/// the warm edit-to-run time of the `edit_run` programs, and the run time
/// on the VM of the `vm_speed` programs, at each of [`INTERP_LEVELS`].
/// The outputs must agree between the levels. Run:
/// `cargo test --release --test bench -- --ignored --nocapture interp_levels`.
/// No assertion on speed.
#[test]
#[ignore]
fn interp_levels() {
    use cirka_mir::interp::RunMode;
    cirka_testkit::init();
    let runs = 3;
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let levels: Vec<String> = INTERP_LEVELS.iter().map(|l| format!("-O{l}")).collect();
    let mut report = format!(
        "## interp_levels\n\nprofile: {profile}, levels: {} (-O1 runs the Core pipeline of -O2), \
         times in ms\n\n### Warm edit to run (in process, through the cache; median of the \
         {EDIT_RUNS} edits)\n\n| program |{}{}\n|---|{}\n",
        levels.join(", "),
        levels
            .iter()
            .map(|l| format!(" {l} edit to run |"))
            .collect::<String>(),
        levels
            .iter()
            .map(|l| format!(" {l} Core optimizations (-O0: IO actions) |"))
            .collect::<String>(),
        "---|".repeat(2 * levels.len()),
    );
    let mut failed = Vec::new();
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, || {
                for case in EDIT_CASES {
                    match level_edit_runs(case) {
                        Ok(row) => report.push_str(&row),
                        Err(e) => failed.push(format!("{}: {e}", case.name)),
                    }
                }
                report.push_str(&format!(
                    "\n### Run time on the VM (execution only, median of {runs}; one untimed \
                     warm-up round first; the levels alternate, the order too)\n\n\
                     | program | argument |{} ratio (-O0 / -O2) |\n|---|---|{}---|\n",
                    levels.iter().map(|l| format!(" {l} |")).collect::<String>(),
                    "---|".repeat(levels.len()),
                ));
                for (name, arg) in VM_SPEED_PROGRAMS {
                    let path = repo_root().join("bench").join(name).join("main.cirka");
                    let one = || -> Result<String, String> {
                        let mut mods = Vec::new();
                        for level in INTERP_LEVELS {
                            let work = format!("interp-levels-{name}-O{level}");
                            mods.push(compile_mir_at(&work, &path, level)?);
                            let _ =
                                std::fs::remove_dir_all(cirka_testkit::work_dir("bench", &work));
                        }
                        let mut times = vec![Vec::new(); mods.len()];
                        let mut want: Option<(String, i32)> = None;
                        for i in 0..=runs {
                            let mut order: Vec<usize> = (0..mods.len()).collect();
                            if i % 2 == 1 {
                                order.reverse();
                            }
                            for k in order {
                                let (d, out, code) = timed_run(&mods[k], RunMode::Fast, arg)?;
                                match &want {
                                    None => want = Some((out, code)),
                                    Some((o, c)) if *o == out && *c == code => {}
                                    Some((o, _)) => {
                                        return Err(format!(
                                            "-O{} printed differently:\n{}",
                                            INTERP_LEVELS[k],
                                            cirka_testkit::line_diff(o, &out)
                                        ));
                                    }
                                }
                                if i > 0 {
                                    times[k].push(d);
                                }
                            }
                        }
                        let medians: Vec<std::time::Duration> =
                            times.iter().map(|t| median(t.as_slice())).collect();
                        let ratio = medians[0].as_secs_f64()
                            / medians[medians.len() - 1].as_secs_f64().max(1e-9);
                        Ok(format!(
                            "| {name} | {arg} |{} {ratio:.2} |\n",
                            medians
                                .iter()
                                .map(|m| format!(" {} |", ms(*m)))
                                .collect::<String>()
                        ))
                    };
                    match one() {
                        Ok(row) => report.push_str(&row),
                        Err(e) => failed.push(format!("{name} {arg}: {e}")),
                    }
                }
            })
            .unwrap();
        h.join().unwrap();
    });
    println!("{report}");
    if let Ok(out) = std::env::var("CIRKA_BENCH_OUT")
        && !out.is_empty()
    {
        std::fs::write(&out, &report).unwrap();
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// A profile of the front ends (FEAT-0309): callgrind on
/// `cirka run --interp` of the `edit_run` program `cirka-std` and on
/// `achc run --interp` of `achc-small` (the front end and `compile_core`
/// at -O2; the run itself is trivial, and the Z3 processes are not
/// traced), built in the profile of this test; `callgrind_annotate`'s top
/// 25 functions by self cost and by inclusive cost. Without valgrind or
/// `callgrind_annotate` it says so and passes. Run:
/// `cargo test --release --test bench -- --ignored --nocapture frontend_profile`.
#[test]
#[ignore]
fn frontend_profile() {
    cirka_testkit::init();
    let valgrind = std::env::var("CIRKA_VALGRIND_BIN")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "valgrind".into());
    if !tool_runs(&valgrind) {
        println!("frontend_profile: skipped, `{valgrind} --version` does not run (no valgrind)");
        return;
    }
    if std::process::Command::new("callgrind_annotate")
        .arg("--help")
        .output()
        .is_err()
    {
        println!("frontend_profile: skipped, `callgrind_annotate` cannot be started");
        return;
    }
    let bins = build_in_profile(&["-p", "achc", "-p", "cirka"]);
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut report = format!("## frontend_profile ({profile} build, callgrind Ir)\n\n");
    let mut failed = Vec::new();
    for (case_name, tool) in [("cirka-std", "cirka"), ("achc-small", "achc")] {
        let Some(case) = EDIT_CASES.iter().find(|c| c.name == case_name) else {
            failed.push(format!("no edit_run program {case_name}"));
            continue;
        };
        let one = || -> Result<String, String> {
            let dir = fresh_dir(&format!("frontend-profile-{case_name}"))?;
            write_edit(case, &dir, 0)?;
            let cg = dir.join("callgrind.out");
            let out = std::process::Command::new(&valgrind)
                .arg("--tool=callgrind")
                .arg(format!("--callgrind-out-file={}", cg.display()))
                .arg(bins.join(tool))
                .args(["run", "--interp", case.files[0].0])
                .current_dir(&dir)
                .env("NO_COLOR", "1")
                // The thread of the run reserves less under valgrind.
                .env("CIRKA_STACK_SIZE", "256M")
                .output()
                .map_err(|e| format!("cannot run {valgrind}: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                let tail: Vec<&str> = err.lines().rev().take(30).collect();
                return Err(format!(
                    "`{tool} run --interp` under callgrind ended with {}:\n{}",
                    out.status,
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n")
                ));
            }
            let mut s = format!(
                "### {case_name}: `{tool} run --interp {}`\n\n",
                case.files[0].0
            );
            for inclusive in ["no", "yes"] {
                let a = std::process::Command::new("callgrind_annotate")
                    .arg(format!("--inclusive={inclusive}"))
                    .arg("--threshold=100")
                    .arg("--auto=no")
                    .arg(&cg)
                    .output()
                    .map_err(|e| format!("cannot run callgrind_annotate: {e}"))?;
                if !a.status.success() {
                    return Err(format!(
                        "callgrind_annotate --inclusive={inclusive} failed:\n{}",
                        String::from_utf8_lossy(&a.stderr)
                    ));
                }
                let what = if inclusive == "no" {
                    "self cost"
                } else {
                    "inclusive cost"
                };
                s.push_str(&format!(
                    "#### top 25 by {what}\n\n```\n{}```\n\n",
                    annotate_top(&String::from_utf8_lossy(&a.stdout), 25)
                ));
            }
            // The work directory holds the callgrind output (tens of MB).
            let _ = std::fs::remove_dir_all(&dir);
            Ok(s)
        };
        match one() {
            Ok(s) => report.push_str(&s),
            Err(e) => failed.push(format!("{case_name}: {e}")),
        }
    }
    println!("{report}");
    if let Ok(out) = std::env::var("CIRKA_BENCH_OUT")
        && !out.is_empty()
    {
        std::fs::write(&out, &report).unwrap();
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The number of `test` blocks in bench/bullet-hell/src/Main.cirka (BUG-0337): a change that
/// adds or removes one must update it here.
const BULLET_HELL_ARGUMENT_TESTS: usize = 29;

/// The reading of bench/bullet-hell's arguments (BUG-0337): `cirka test` on the package runs
/// the `test` blocks of its `Main.cirka`, each in its own process with the leak check, and all
/// [`BULLET_HELL_ARGUMENT_TESTS`] of them pass. The package's run also holds the `test` blocks
/// of the modules it imports (the bullet-hell's core and GUI library: 44 when this was
/// written), so the count is of the lines `test Main "..." ... ok`, and the summary must say
/// that nothing failed.
#[test]
fn bench_bullet_hell_argument_tests() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (_, cirka) = cirka_integration::cli_bins();
    let pkg = repo_root().join("bench/bullet-hell");
    let work = cirka_testkit::work_dir("bench", "bullet-hell-tests");
    let bd = format!("--build-dir={}", work.display());
    let out = std::process::Command::new(cirka)
        .args(["test", bd.as_str(), pkg.to_str().unwrap()])
        .current_dir(&work)
        .env("CIRKA_LEAK_CHECK", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let main_ok = stdout
        .lines()
        .filter(|l| l.starts_with("test Main \"") && l.ends_with(" ... ok"))
        .count();
    let summary_ok = stdout
        .lines()
        .any(|l| l.starts_with("test result: ok. ") && l.contains(" passed; 0 failed"));
    assert!(
        out.status.success() && summary_ok && main_ok == BULLET_HELL_ARGUMENT_TESTS,
        "cirka test bench/bullet-hell: expected {BULLET_HELL_ARGUMENT_TESTS} lines `test Main \
         \"...\" ... ok` (found {main_ok}) and a summary with 0 failed\n{stdout}{stderr}"
    );
}

/// The names of the standard error's lines of a bench/bullet-hell run without GPU (`cpu`).
const BULLET_HELL_CPU: &[&str] = &["cell", "step", "scene", "total (no GPU)"];
/// ... with `setSprites`.
const BULLET_HELL_GPU: &[&str] = &["cell", "step", "scene", "setSprites", "total"];
/// ... with `split`.
const BULLET_HELL_SPLIT: &[&str] = &[
    "cell",
    "step",
    "scene",
    "setSprites",
    "total",
    "split vertices",
    "split write",
    "split submit",
    "split wait",
];
/// ... with `bare`.
const BULLET_HELL_BARE: &[&str] = &["cell", "step", "scene", "total (no setSprites)"];

/// The cells of [`bench_bullet_hell_runs_its_words`]: the arguments, whether the cell opens
/// the GPU, the names of its standard error's lines in order (without the lines that depend
/// on the machine's speed: `over 8000` and `split`'s frames with more than 1034 sprites) and
/// the least wall-clock time of the run in milliseconds (0 for none). `21 cpu interval 50000`
/// waits 20 times 50 ms, more than the start and the 200 unmeasured steps take.
const BULLET_HELL_CELLS: [(&str, bool, &[&str], u64); 8] = [
    ("3 cpu interval 50000 trace", false, BULLET_HELL_CPU, 100),
    ("3 cpu interval 50000 sleep", false, BULLET_HELL_CPU, 100),
    ("5 split interval 16667 trace", true, BULLET_HELL_SPLIT, 0),
    ("5 nopresent", true, BULLET_HELL_GPU, 0),
    ("5 split nopresent", true, BULLET_HELL_SPLIT, 0),
    ("5 bare", true, BULLET_HELL_BARE, 0),
    ("5 sprites 256", true, BULLET_HELL_GPU, 0),
    ("21 cpu interval 50000", false, BULLET_HELL_CPU, 1000),
];

/// The name of a line of bench/bullet-hell's standard error: the part between
/// `bench: bullet-hell ` and ` (us):` of a timing line, else the word before the first `:`
/// (`cell`). `None` for the lines that may or may not appear (`over 8000` and `split`'s count
/// of the frames it cut); any other line is named as unexpected.
fn bullet_hell_line_name(line: &str) -> Option<String> {
    let Some(rest) = line.strip_prefix("bench: bullet-hell ") else {
        return Some(format!("unexpected line `{line}`"));
    };
    let cut = rest.starts_with("split: ") && rest.ends_with(" frames had more than 1034 sprites");
    if rest.starts_with("over 8000: ") || cut {
        return None;
    }
    if let Some((name, _)) = rest.split_once(" (us): ") {
        return Some(name.to_string());
    }
    Some(
        rest.split_once(':')
            .map_or(rest, |(name, _)| name)
            .to_string(),
    )
}

/// One run of a cell of [`BULLET_HELL_CELLS`]: what differs, if anything.
fn run_bullet_hell_cell(
    exe: &Path,
    args: &str,
    expect: &str,
    names: &[&str],
    floor_ms: u64,
) -> Result<(), String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args.split(' '))
        .env("CIRKA_LEAK_CHECK", "1")
        .env_remove("CIRKA_GAME_FRAMES")
        .env_remove("CIRKA_GAME_PNG");
    let started = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(300);
    let out = cirka_testkit::run_with_stdin_timeout(cmd, None, limit)
        .map_err(|e| format!("cannot run it: {e}"))?;
    let ms = started.elapsed().as_millis();
    let mut problems = Vec::new();
    if out.code != 0 {
        problems.push(format!("exit code {}", out.code));
    }
    if out.stdout != expect {
        problems.push(format!(
            "standard output is not bench/bullet-hell/expect:\n{}",
            cirka_testkit::line_diff(expect, &out.stdout)
        ));
    }
    if out
        .stderr
        .lines()
        .any(|l| l.contains("objects leaked") || l.contains("caf_held mismatch"))
    {
        problems.push("the debug runtime reports a leak".to_string());
    }
    let mut validation = cirka_testkit::validation_errors(out.stdout.as_bytes());
    validation.extend(cirka_testkit::validation_errors(out.stderr.as_bytes()));
    if !validation.is_empty() {
        problems.push(format!(
            "the validation layer reported:\n{}",
            validation.join("\n")
        ));
    }
    let got: Vec<String> = out
        .stderr
        .lines()
        .filter_map(bullet_hell_line_name)
        .collect();
    if got != names {
        problems.push(format!(
            "the lines of standard error are {got:?}, expected {names:?}"
        ));
    }
    if ms < u128::from(floor_ms) {
        problems.push(format!("it took {ms} ms, less than {floor_ms} ms"));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{}\n-- standard error\n{}",
            problems.join("\n"),
            out.stderr
        ))
    }
}

/// The words of bench/bullet-hell (BUG-0337), which CI's bench job does not run: each cell of
/// [`BULLET_HELL_CELLS`] on a build at -O0 with the debug runtime and one at -O2 with the
/// release runtime (`interval`'s spin calls itself at the end of an `IO` `do` hundreds of
/// thousands of times, which must not grow the stack in either), with the leak check: exit
/// code 0, the standard output of `expect`, no leak, nothing from the validation layer, the
/// names of the standard error's lines (never the numbers) and the least time of the waits.
/// The cells that open the GPU fail when there is no Vulkan device: CI's image has one.
#[test]
fn bench_bullet_hell_runs_its_words() {
    cirka_testkit::init();
    cirka_driver::native::ensure_runtime_built().unwrap();
    let (_, cirka) = cirka_integration::cli_bins();
    let pkg = repo_root().join("bench/bullet-hell");
    let expect = std::fs::read_to_string(pkg.join("expect")).unwrap();
    let vulkan = cirka_integration::vulkan_missing();
    let mut failed = Vec::new();
    for (opt, runtime) in [("-O0", "debug"), ("-O2", "release")] {
        let build = format!("{opt} --runtime={runtime}");
        let work = cirka_testkit::work_dir("bench", &format!("bullet-hell-words{opt}"));
        let exe = work.join("bullet-hell-bench");
        let _ = std::fs::remove_file(&exe);
        let mut cmd = std::process::Command::new(cirka);
        cmd.current_dir(repo_root())
            .arg("build")
            .arg(opt)
            .arg(format!("--runtime={runtime}"))
            .arg(format!("--build-dir={}", work.join("obj").display()))
            .arg("-o")
            .arg(&exe)
            .arg(&pkg);
        let limit = std::time::Duration::from_secs(900);
        match cirka_testkit::run_group_with_timeout(cmd, None, limit) {
            Err(e) => {
                failed.push(format!("cirka build {build}: cannot run it: {e}"));
                continue;
            }
            Ok(r) if r.code != 0 || !exe.is_file() => {
                failed.push(format!(
                    "cirka build {build} exited with {} (an executable: {}):\n{}{}",
                    r.code,
                    exe.is_file(),
                    r.stdout,
                    r.stderr
                ));
                continue;
            }
            Ok(_) => {}
        }
        for &(args, gpu, names, floor_ms) in &BULLET_HELL_CELLS {
            let what = format!("{build}, `{args}`");
            if gpu && let Some(why) = &vulkan {
                failed.push(format!("{what}: no Vulkan device: {why}"));
                continue;
            }
            if let Err(e) = run_bullet_hell_cell(&exe, args, &expect, names, floor_ms) {
                failed.push(format!("{what}: {e}"));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}
