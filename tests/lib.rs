//! Shared helpers for the integration tests.

pub mod diag_json;
pub mod markdown;

use cirka_testkit::{Case, Outcome, repo_root};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Builds both CLIs (`achc`, `cirka`) once and returns their paths.
pub fn cli_bins() -> &'static (PathBuf, PathBuf) {
    static BINS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    BINS.get_or_init(|| {
        let st = std::process::Command::new(env!("CARGO"))
            .args(["build", "-q", "-p", "achc", "-p", "cirka"])
            .current_dir(repo_root())
            .status()
            .unwrap();
        assert!(st.success(), "building achc/cirka failed");
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| repo_root().join("target"));
        let target = if target.is_relative() {
            repo_root().join(target)
        } else {
            target
        };
        let dir = target.join("debug");
        (dir.join("achc"), dir.join("cirka"))
    })
}

/// Writes `text` to `path` as an executable file with the permission bits
/// `mode` (0o755, 0o700), so that the file can be started at once (BUG-0355).
///
/// A test that writes a script with `std::fs::write` holds it open for
/// writing for a moment; a child that another thread of the test process
/// forks in that moment keeps a copy of the descriptor until it execs, and
/// while any copy is open Linux refuses to start the file (ETXTBSY, errno
/// 26). So this process never opens `path`: it gives the text to the
/// standard input of a child `sh`, which writes it to a temporary name next
/// to `path`, sets the mode and renames it onto `path`. The file is complete
/// and closed everywhere when it gets its name. The function returns after
/// the child has ended, and panics, with the path and the child's standard
/// error, if the child fails.
///
/// `path` is a regular file or does not exist. A symbolic link at `path` is
/// replaced by the new file, not written through; a directory at `path` is
/// refused (the function panics, with the path).
pub fn write_executable(path: &std::path::Path, text: impl AsRef<[u8]>, mode: u32) {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    // `$1` is the path, `$2` the mode in octal; `$$` (the shell's pid) makes
    // the temporary name unique. The trap removes the temporary file if a
    // step fails; after the rename there is nothing left to remove.
    const SCRIPT: &str = r#"set -e
if [ -d "$1" ]; then echo "$1 is a directory" >&2; exit 1; fi
t="$1.tmp.$$"
trap 'rm -f -- "$t"' EXIT
cat > "$t"
chmod -- "$2" "$t"
mv -f -- "$t" "$1""#;
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(SCRIPT)
        .arg("sh")
        .arg(path)
        .arg(format!("{mode:o}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("write_executable {}: cannot start sh: {e}", path.display()));
    let mut stdin = child.stdin.take().expect("piped standard input");
    let wrote = stdin.write_all(text.as_ref());
    drop(stdin);
    let out = child
        .wait_with_output()
        .unwrap_or_else(|e| panic!("write_executable {}: waiting for sh: {e}", path.display()));
    if !out.status.success() {
        panic!(
            "write_executable {}: sh failed ({}): {}",
            path.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim_end()
        );
    }
    if let Err(e) = wrote {
        panic!("write_executable {}: writing the text: {e}", path.display());
    }
}

/// The flag `--syntax=<name>` that the header `-- syntax: <name>` of the
/// CirkaLang source at `path` asks for, if it has one (FEAT-0307). `cirka`
/// reads no headers: a test that passes a source to it passes this flag
/// too, so that the source is read in the syntax it is written in, not in
/// the default syntax of the compiler.
pub fn syntax_flag(path: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    cirka_testkit::Header::parse(&text)
        .get("syntax")
        .map(|s| format!("--syntax={s}"))
}

/// Compiles a CirkaLang program to Core with the frontend of `cirka`, with
/// `flags`. Without `--syntax=` among them, the program is read in the
/// syntax that the header `-- syntax:` of its file names ([`syntax_flag`]),
/// else in the default syntax (FEAT-0307). The result is the Core and the
/// rendered warnings, or the rendered diagnostics; the JSON of every
/// diagnostic is checked too ([`diag_json::check_in_process`], FEAT-0306):
/// a failure of that check is part of the error.
pub fn compile_cirka_with(
    path: &std::path::Path,
    tests: cirka_driver::pipeline::SourceTests,
    flags: &[&str],
) -> Result<(cirka_core::Program, String), String> {
    use cirka_diagnostics::{Diagnostic, SourceMap, Style, render};
    let mut sm = SourceMap::new();
    let mut roots = vec![path.parent().unwrap().to_path_buf()];
    roots.extend(cirka::lib_roots());
    let mut opts = cirka_driver::pipeline::Options::new("test");
    opts.tests = tests;
    opts.frontend_flags = flags.iter().map(|f| f.to_string()).collect();
    if !flags.iter().any(|f| f.starts_with("--syntax=")) {
        opts.frontend_flags.extend(syntax_flag(path));
    }
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    opts.build_dir = cirka_testkit::work_dir("cirkalang-compile", &name);
    let render_diags = |sm: &SourceMap, ds: &[Diagnostic]| {
        let root = repo_root().display().to_string() + "/";
        let human = ds
            .iter()
            .map(|d| render(d, sm, Style::Plain))
            .collect::<String>()
            .replace(&root, "");
        diag_json::check_in_process(ds, sm)
            .map(|()| human.clone())
            .map_err(|e| format!("{human}\nJSON: {e}"))
    };
    match cirka::compile(&mut sm, path, &roots, &opts, &name) {
        Ok(c) => {
            let w = render_diags(&sm, &c.warnings)?;
            Ok((c.core, w))
        }
        Err(ds) => Err(render_diags(&sm, &ds).unwrap_or_else(|e| e)),
    }
}

/// Parses `cirka-stats: allocs=N frees=M ...` from stderr.
pub fn parse_stats(stderr: &str) -> Option<(u64, u64)> {
    Some((stat(stderr, "allocs")?, stat(stderr, "frees")?))
}

/// One counter (`allocs`, `frees`, `max_live`, `forced`, `array_copies`,
/// `caf_held`) of the `cirka-stats:` line. The line may follow the program's own output to
/// stderr when that does not end with a newline.
pub fn stat(stderr: &str, key: &str) -> Option<u64> {
    let line = stderr
        .lines()
        .find_map(|l| l.find("cirka-stats:").map(|i| &l[i..]))?;
    let k = format!("{key}=");
    line.split_whitespace()
        .find_map(|w| w.strip_prefix(k.as_str()))
        .and_then(|v| v.parse().ok())
}

/// The `-- max-allocs: N`, `-- max-forced: N`, `-- max-array-copies: N`
/// and `-- max-live: N` headers (allocations, evaluated thunks, copies of
/// shared arrays by in-place updates and the most objects live at once of a
/// native run).
fn check_limits(c: &Case, name: &str, stderr: &str) -> Result<(), String> {
    for (h, key) in [
        ("max-allocs", "allocs"),
        ("max-forced", "forced"),
        ("max-array-copies", "array_copies"),
        ("max-live", "max_live"),
    ] {
        let Some(limit) = c.header.get(h) else {
            continue;
        };
        let limit: u64 = limit
            .trim()
            .parse()
            .map_err(|_| format!("bad `{h}` header"))?;
        match stat(stderr, key) {
            Some(n) if n <= limit => {}
            n => return Err(format!("[{name}] {key} = {n:?}, more than {h}: {limit}")),
        }
    }
    Ok(())
}

/// How many lines of a native run's stderr the message of a stdout that
/// differs shows, and the most characters of each (a longer line is cut).
const STDERR_TAIL_LINES: usize = 20;
const STDERR_TAIL_WIDTH: usize = 200;

/// The exit code and the last lines of a native run's stderr, for the
/// message of a run whose stdout differs: a crash (`stack overflow`, a
/// signal) leaves stdout short, and the diff alone does not say why
/// (BUG-0338).
fn exit_and_stderr_tail(code: i32, stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().collect();
    let from = lines.len().saturating_sub(STDERR_TAIL_LINES);
    let mut out = format!(
        "exit code {code}; stderr, its last {} of {} lines:\n",
        lines.len() - from,
        lines.len()
    );
    for line in &lines[from..] {
        match line.char_indices().nth(STDERR_TAIL_WIDTH) {
            Some((i, _)) => {
                out.push_str(&line[..i]);
                out.push_str(" [cut]\n");
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out
}

/// `--interp` (FEAT-0309): the bytecode VM (`RunMode::Fast`) prints what the
/// reference interpreter printed (`r`), writes the same to stderr and exits
/// with the same code, and it leaves as many objects alive (`leaked`) after
/// an orderly end or not (`orderly`). The program must be one the interpreter
/// ran, with the same C libraries `libs` ([`helper_libraries`]).
pub fn check_vm_agrees(
    m: &cirka_mir::Module,
    libs: &[PathBuf],
    stdin: &[u8],
    r: &cirka_mir::interp::RunResult,
) -> Result<(), String> {
    let v = cirka_mir::vm::run_linked(m, libs, stdin, u64::MAX).map_err(|e| format!("VM: {e}"))?;
    if v.stdout != r.stdout {
        return Err(format!(
            "VM: stdout differs from the interpreter's:\n{}",
            cirka_testkit::line_diff(&r.stdout, &v.stdout)
        ));
    }
    if v.stderr != r.stderr {
        return Err(format!(
            "VM: stderr differs from the interpreter's:\n{}",
            cirka_testkit::line_diff(&r.stderr, &v.stderr)
        ));
    }
    if v.exit_code != r.exit_code {
        return Err(format!(
            "VM: exit code {} (the interpreter's: {})",
            v.exit_code, r.exit_code
        ));
    }
    // The leak report and the failure of a test depend on these two.
    if (v.leaked, v.orderly) != (r.leaked, r.orderly) {
        return Err(format!(
            "VM: {} objects leaked, orderly end: {} (the interpreter's: {}, {})",
            v.leaked, v.orderly, r.leaked, r.orderly
        ));
    }
    Ok(())
}

/// The `-- max-rc-ops: N` header (FEAT-0092): the reference count operations
/// (`dup`, `drop` and the fields dropped with an object) of the interpreter's
/// run of the -O2 program.
pub fn check_max_rc_ops(c: &Case, r: &cirka_mir::interp::RunResult) -> Result<(), String> {
    let Some(limit) = c.header.get("max-rc-ops") else {
        return Ok(());
    };
    let limit: u64 = limit
        .trim()
        .parse()
        .map_err(|_| "bad `max-rc-ops` header".to_string())?;
    if r.stats.rc_ops <= limit {
        Ok(())
    } else {
        Err(format!(
            "rc_ops = {}, more than max-rc-ops: {limit}",
            r.stats.rc_ops
        ))
    }
}

/// Builds `m` natively with the debug and release runtimes, runs it and
/// compares stdout, exit code and allocation counts with the interpreter's
/// `reference` result (when `interp_ok`; otherwise the stdout and exit code
/// of `reference`, and in each run as many objects left unfreed as the CAFs
/// hold at exit, `caf_held`), checking for leaks.
pub fn check_native(
    cfg: &cirka_driver::Config,
    c: &Case,
    suite: &str,
    m: &cirka_mir::Module,
    stdin: &[u8],
    reference: &cirka_mir::interp::RunResult,
    interp_ok: bool,
) -> Outcome {
    check_native_with(cfg, c, suite, m, stdin, reference, interp_ok, true)
}

/// [`check_native`]; with `leak_check` off (a program ending by `panic` or
/// `exit`, which do not unwind) live objects and allocation counts are not
/// checked.
#[allow(clippy::too_many_arguments)]
pub fn check_native_with(
    cfg: &cirka_driver::Config,
    c: &Case,
    suite: &str,
    m: &cirka_mir::Module,
    stdin: &[u8],
    reference: &cirka_mir::interp::RunResult,
    interp_ok: bool,
    leak_check: bool,
) -> Outcome {
    check_native_linked(
        cfg,
        c,
        suite,
        m,
        stdin,
        reference,
        interp_ok,
        leak_check,
        &[],
    )
}

/// The C helper of a test (FEAT-0047): `<name>.c` next to it, compiled into
/// a shared library that native programs link with the returned linker
/// flags (none without a `.c` file), which the CLIs also take. The
/// in-process runs of the interpreter and the VM are given it with
/// [`helper_libraries`]; it is never loaded for the whole process, where
/// the runs of other tests would find its symbols (BUG-0290). The C
/// libraries that the case requires (`-- requires: lib:<name>`) are in the
/// helper's own link flags: the interpreter opens every library local
/// (08-ffi.md §7.3), so a helper that uses one of them must depend on it.
pub fn c_helper(cfg: &cirka_driver::Config, c: &Case, suite: &str) -> Result<Vec<String>, String> {
    let src = c.sibling("c");
    if !src.exists() {
        return Ok(Vec::new());
    }
    let dir = cirka_testkit::work_dir(suite, &c.name);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    shaders(c, &dir)?;
    let (name, lib) = helper_library(c, suite);
    let needs = c
        .header
        .get("requires")
        .unwrap_or("")
        .split_whitespace()
        .filter_map(|r| r.strip_prefix("lib:"))
        .map(|l| format!("-l{l}"));
    let out = std::process::Command::new(&cfg.clang)
        .args(["-O2", "-shared", "-fPIC", "-Wall", "-Werror"])
        .arg(format!("-I{}", dir.display()))
        .arg("-o")
        .arg(&lib)
        .arg(&src)
        .args(needs)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "compiling {} failed:\n{}",
            src.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(vec![
        format!("-L{}", dir.display()),
        format!("-l{name}"),
        format!("-Wl,-rpath,{}", dir.display()),
    ])
}

/// The name of the C helper's library of a test in `suite` (`-l<name>`)
/// and its path: cases in directories have `/` in their names.
fn helper_library(c: &Case, suite: &str) -> (String, PathBuf) {
    let name = c.name.replace('/', "__");
    let lib = cirka_testkit::work_dir(suite, &c.name).join(format!("lib{name}.so"));
    (name, lib)
}

/// The C helper's library of a test that [`c_helper`] built for `suite`
/// (none without a `.c` file), for the in-process runs: each run that is
/// given it (`cirka_mir::interp::run_linked`, `cirka_mir::vm::run_linked`)
/// looks its foreign names up there first (08-ffi.md §7.3, ADR-357).
pub fn helper_libraries(c: &Case, suite: &str) -> Vec<PathBuf> {
    if c.sibling("c").exists() {
        vec![helper_library(c, suite).1]
    } else {
        Vec::new()
    }
}

/// `glslc` (`CIRKA_GLSLC`), which compiles GLSL shaders to SPIR-V.
pub fn glslc() -> String {
    std::env::var("CIRKA_GLSLC")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "glslc".into())
}

/// Why a case cannot run here, from its `-- requires:` (words separated by
/// spaces): `vulkan` needs glslc and a Vulkan device ([`vulkan_missing`]),
/// `lib:<name>` the C library `lib<name>.so` (spec-v0.0.6.md §4). The
/// Docker image has them all, and scripts/ci.sh checks so.
pub fn missing_requirement(c: &Case) -> Option<String> {
    let reqs = c.header.get("requires")?;
    reqs.split_whitespace().find_map(|r| {
        if r == "vulkan" {
            vulkan_missing()
        } else if r == "z3" {
            // Proofs that need Z3 (spec-v0.0.4.md §3.2); without it they
            // are errors.
            cirka_smt::Solver::from_env()
                .is_none()
                .then(|| "z3 not found (CIRKA_Z3)".to_string())
        } else if let Some(lib) = r.strip_prefix("lib:") {
            library_missing(lib)
        } else {
            panic!("{}: unknown requirement `{r}`", c.name)
        }
    })
}

/// Whether the case needs Vulkan (`-- requires: vulkan`): its program turns
/// the validation layer on.
pub fn uses_vulkan(c: &Case) -> bool {
    c.header
        .get("requires")
        .is_some_and(|r| r.split_whitespace().any(|w| w == "vulkan"))
}

/// Runs `f`, an in-process run of the program of `c` (the interpreter or the
/// VM; `stage` names it in a message), and fails when the Vulkan validation
/// layer wrote errors meanwhile (BUG-0287). The layer writes to the
/// process's fd 1, which no `RunResult` holds, so for a case with
/// `requires: vulkan` fd 1 is captured during `f` ([`cirka_testkit::capture_stdout_fd`],
/// one lock for the whole process). Other cases run `f` as it is, without
/// the lock. Hold nothing else while it runs: compile and link before.
pub fn run_watching_validation<T>(
    c: &Case,
    stage: &str,
    f: impl FnOnce() -> T,
) -> Result<T, String> {
    if !uses_vulkan(c) {
        return Ok(f());
    }
    let (v, bytes) = cirka_testkit::capture_stdout_fd(f);
    let lines = cirka_testkit::validation_errors(&bytes);
    if lines.is_empty() {
        return Ok(v);
    }
    const SHOWN: usize = 20;
    let mut msg = format!(
        "{stage}: the Vulkan validation layer reported {} line(s):\n{}",
        lines.len(),
        lines[..lines.len().min(SHOWN)].join("\n")
    );
    if lines.len() > SHOWN {
        msg.push_str(&format!("\n... and {} more", lines.len() - SHOWN));
    }
    Err(msg)
}

/// Why `lib<name>.so` cannot be used: it is opened as a run of the
/// interpreter opens the libraries of `link` (local, so that no other run
/// finds its symbols).
fn library_missing(name: &str) -> Option<String> {
    cirka_mir::ffi::Libraries::open(&[format!("lib{name}.so")]).err()
}

/// Why a case with `-- requires: vulkan` (spec-v0.0.6.md §3) cannot run
/// here: it needs `glslc` and a Vulkan device (`vulkaninfo` lists one). In
/// the Docker image both are installed (Mesa lavapipe), and
/// scripts/ci.sh checks so.
pub fn vulkan_missing() -> Option<String> {
    static MISSING: OnceLock<Option<String>> = OnceLock::new();
    MISSING
        .get_or_init(|| {
            let runs = |cmd: &str, args: &[&str]| {
                std::process::Command::new(cmd)
                    .args(args)
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            };
            if !runs(&glslc(), &["--version"]) {
                Some(format!("{} (CIRKA_GLSLC) is not installed", glslc()))
            } else if !runs("vulkaninfo", &["--summary"]) {
                Some("no Vulkan device (vulkaninfo --summary failed)".into())
            } else {
                None
            }
        })
        .clone()
}

/// The GLSL shaders of a case, next to it (spec-v0.0.6.md §3): compute
/// shaders `<case>.<name>.comp` are compiled with glslc to
/// `<dir>/<name>.spv.inc`, vertex and fragment shaders
/// `<case>.<name>.vert` / `.frag` to `<dir>/<name>.vert.spv.inc` /
/// `<name>.frag.spv.inc` (FEAT-0332): the SPIR-V words as a C
/// initializer, which the case's C helper includes
/// (`const uint32_t name_spv[] = #include "name.spv.inc";`).
fn shaders(c: &Case, dir: &std::path::Path) -> Result<(), String> {
    let (Some(parent), Some(stem)) = (c.path.parent(), c.path.file_stem()) else {
        return Ok(());
    };
    let prefix = format!("{}.", stem.to_string_lossy());
    let entries =
        std::fs::read_dir(parent).map_err(|e| format!("cannot read {}: {e}", parent.display()))?;
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let rest = file.strip_prefix(&prefix)?;
            let out = if let Some(name) = rest.strip_suffix(".comp") {
                format!("{name}.spv.inc")
            } else if let Some(name) = rest.strip_suffix(".vert") {
                format!("{name}.vert.spv.inc")
            } else {
                format!("{}.frag.spv.inc", rest.strip_suffix(".frag")?)
            };
            Some((out, e.path()))
        })
        .collect();
    found.sort();
    for (name, path) in found {
        let out = std::process::Command::new(glslc())
            .args(["--target-env=vulkan1.0", "-O", "-Werror", "-mfmt=c", "-o"])
            .arg(dir.join(name))
            .arg(&path)
            .output()
            .map_err(|e| format!("cannot run {}: {e}", glslc()))?;
        if !out.status.success() {
            return Err(format!(
                "compiling {} failed:\n{}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    Ok(())
}

/// Whether a native run goes through valgrind: under scripts/memcheck.sh
/// (BUG-0038), except with ThreadSanitizer, which instruments the program
/// itself, and for a test that says `memcheck: skip` (with its reason on
/// the following comment lines).
fn memcheck_run(
    valgrind: bool,
    rt: cirka_driver::native::RuntimeKind,
    header: &cirka_testkit::Header,
) -> bool {
    valgrind
        && rt != cirka_driver::native::RuntimeKind::Tsan
        && header.get("memcheck") != Some("skip")
}

/// The native configurations of a case (runtime, name in messages,
/// `CIRKA_ALLOC`): the debug and release runtimes and, with `-- tsan: 1`
/// where it can run (05-runtime.md §9.7), ThreadSanitizer with both
/// allocators.
pub type NativeRuns = Vec<(
    cirka_driver::native::RuntimeKind,
    &'static str,
    Option<&'static str>,
)>;

/// The configurations that [`check_native_linked`] builds and runs for `c`.
pub fn native_runs(cfg: &cirka_driver::Config, c: &Case) -> Result<NativeRuns, String> {
    use cirka_driver::native::RuntimeKind;
    let mut runs = vec![
        (RuntimeKind::Debug, "debug", None),
        (RuntimeKind::Release, "release", None),
    ];
    // `-- tsan: 1`: also under ThreadSanitizer, with both allocators, where
    // it can run (05-runtime.md §9.7).
    if c.header.get("tsan") == Some("1") && cirka_driver::native::tsan_usable(cfg) {
        cirka_driver::native::ensure_tsan_runtime_built()?;
        runs.push((RuntimeKind::Tsan, "tsan", None));
        runs.push((RuntimeKind::Tsan, "tsan-system", Some("system")));
    }
    Ok(runs)
}

/// Builds `m` for one configuration of [`native_runs`], linking with
/// `link_args`, and verifies its IR (a failure saves the IR). Returns the
/// executable and the IR.
pub fn build_native(
    cfg: &cirka_driver::Config,
    c: &Case,
    suite: &str,
    m: &cirka_mir::Module,
    link_args: &[String],
    rt: cirka_driver::native::RuntimeKind,
    name: &str,
) -> Result<(PathBuf, String), String> {
    let work = cirka_testkit::work_dir(suite, &c.name);
    let exe = work.join(format!("prog-{name}"));
    let opts = cirka_driver::native::NativeOptions {
        runtime: rt,
        link_args: link_args.to_vec(),
        ..Default::default()
    };
    let ir = cirka_driver::native::build_mir(cfg, m, &work, &exe, &opts)?;
    if let Err(e) = cirka_driver::native::verify_ir(cfg, &work.join("out.ll")) {
        cirka_testkit::save_failure(suite, &c.name, &[("out.ll", &ir)]);
        return Err(format!("opt -passes=verify failed:\n{e}"));
    }
    Ok((exe, ir))
}

/// The command of one native run: the program (through valgrind with
/// `memcheck`), with the statistics and the leak check on, the allocator
/// and the ThreadSanitizer options of the configuration, and the case's
/// `runtime-env`.
pub fn native_command(
    exe: &std::path::Path,
    c: &Case,
    rt: cirka_driver::native::RuntimeKind,
    alloc: Option<&str>,
    memcheck: bool,
) -> std::process::Command {
    let mut cmd = if memcheck {
        cirka_testkit::valgrind_command(exe)
    } else {
        std::process::Command::new(exe)
    };
    cmd.env("CIRKA_STATS", "1").env("CIRKA_LEAK_CHECK", "1");
    if let Some(a) = alloc {
        cmd.env("CIRKA_ALLOC", a);
    }
    if rt == cirka_driver::native::RuntimeKind::Tsan {
        cmd.env("TSAN_OPTIONS", "halt_on_error=1");
    }
    for (k, v) in c.header.runtime_env() {
        cmd.env(k, v);
    }
    cmd
}

/// The checks of one native run `out` (`name` is its configuration): no
/// ThreadSanitizer report, no valgrind error (when it ran with `memcheck`),
/// the stdout and exit code of `reference`, the case's limits and, with
/// `leak_check`, no leak and the counts of allocations: the interpreter's
/// (`interp_ok`) or, without it, `allocs − frees == caf_held` of this run
/// alone (BUG-0345). `ir` is saved with a stdout that differs.
#[allow(clippy::too_many_arguments)]
pub fn check_native_output(
    c: &Case,
    suite: &str,
    name: &str,
    memcheck: bool,
    ir: &str,
    reference: &cirka_mir::interp::RunResult,
    interp_ok: bool,
    leak_check: bool,
    out: &cirka_testkit::RunOutput,
) -> Result<(), String> {
    if out.stderr.contains("ThreadSanitizer") {
        return Err(format!("[{name}] ThreadSanitizer report:\n{}", out.stderr));
    }
    if memcheck && let Some(report) = cirka_testkit::valgrind_errors(out) {
        // The whole report also goes with the failure artifacts (ci-memcheck).
        cirka_testkit::save_failure(suite, &c.name, &[("valgrind.txt", report)]);
        return Err(format!("[{name}] valgrind reported errors:\n{report}"));
    }
    if out.stdout != reference.stdout {
        cirka_testkit::save_failure(suite, &c.name, &[("out.ll", ir)]);
        return Err(format!(
            "[{name}] native stdout differs from the interpreter\n{}{}",
            cirka_testkit::line_diff(&reference.stdout, &out.stdout),
            exit_and_stderr_tail(out.code, &out.stderr)
        ));
    }
    if out.code != reference.exit_code {
        return Err(format!(
            "[{name}] exit code {} (interpreter: {})\n{}",
            out.code, reference.exit_code, out.stderr
        ));
    }
    check_limits(c, name, &out.stderr)?;
    if !leak_check {
        return Ok(());
    }
    if out.stderr.contains("objects leaked")
        || out.stderr.contains("debug runtime")
        || out.stderr.contains("leak check skipped")
        || out.stderr.contains("caf_held mismatch")
    {
        return Err(format!("[{name}] runtime report:\n{}", out.stderr));
    }
    let s = parse_stats(&out.stderr);
    if interp_ok {
        if s != Some((reference.stats.allocs, reference.stats.frees)) {
            return Err(format!(
                "[{name}] allocs/frees {s:?}: expected the interpreter's ({}, {})",
                reference.stats.allocs, reference.stats.frees
            ));
        }
        return Ok(());
    }
    // Without the interpreter, each run checks its own counts: what it
    // did not free is what the CAFs hold at exit (`caf_held`,
    // 05-runtime.md §8). The CAFs a run evaluates may depend on the
    // timing of its threads, so runs are not compared with each other
    // (BUG-0345, 10-testing.md §2).
    let Some(held) = stat(&out.stderr, "caf_held") else {
        return Err(format!(
            "[{name}] allocs/frees {s:?}: no caf_held\n{}",
            out.stderr
        ));
    };
    if !matches!(s, Some((a, f)) if a >= f && a - f == held) {
        return Err(format!(
            "[{name}] allocs/frees {s:?}: expected allocs − frees == caf_held ({held})"
        ));
    }
    Ok(())
}

/// [`check_native_with`], linking native programs with `link_args` (the
/// libraries of [`c_helper`]).
#[allow(clippy::too_many_arguments)]
pub fn check_native_linked(
    cfg: &cirka_driver::Config,
    c: &Case,
    suite: &str,
    m: &cirka_mir::Module,
    stdin: &[u8],
    reference: &cirka_mir::interp::RunResult,
    interp_ok: bool,
    leak_check: bool,
    link_args: &[String],
) -> Outcome {
    use cirka_driver::native::RuntimeKind;
    let runs = match native_runs(cfg, c) {
        Ok(r) => r,
        Err(e) => return Outcome::Fail(e),
    };
    for (rt, name, alloc) in runs {
        let (exe, ir) = match build_native(cfg, c, suite, m, link_args, rt, name) {
            Ok(x) => x,
            Err(e) => return Outcome::Fail(e),
        };
        let memcheck = memcheck_run(cirka_testkit::under_valgrind(), rt, &c.header);
        if memcheck {
            cirka_testkit::note_valgrind_run();
        } else if cirka_testkit::under_valgrind() {
            cirka_testkit::note_left_out_of_valgrind(if rt == RuntimeKind::Tsan {
                "ThreadSanitizer build"
            } else {
                "memcheck: skip"
            });
        }
        let cmd = native_command(&exe, c, rt, alloc, memcheck);
        let out = match cirka_testkit::run_with_stdin(cmd, Some(stdin)) {
            Ok(o) => o,
            Err(e) => return Outcome::Fail(e.to_string()),
        };
        if let Err(e) = check_native_output(
            c, suite, name, memcheck, &ir, reference, interp_ok, leak_check, &out,
        ) {
            return Outcome::Fail(e);
        }
    }
    Outcome::Pass
}

/// What a program costs at -O2, for the zero-cost tests (FEAT-0061).
#[derive(Clone, Copy, Debug)]
pub struct Cost {
    pub allocs: u64,
    pub rc_ops: u64,
    /// Executed MIR instructions and terminators.
    pub steps: u64,
    /// Instructions and terminators of the optimized MIR.
    pub size: u64,
}

impl Cost {
    pub fn of(m: &cirka_mir::Module, r: &cirka_mir::interp::RunResult) -> Cost {
        Cost {
            allocs: r.stats.allocs,
            rc_ops: r.stats.rc_ops,
            steps: r.stats.steps,
            size: m
                .funcs
                .iter()
                .flat_map(|f| &f.blocks)
                .map(|b| b.instrs.len() as u64 + 1)
                .sum(),
        }
    }
}

/// Compiles `core` at -O2 and returns its cost on `stdin` (the hand-written
/// side of `same-cost-as`).
pub fn cost_at_o2(core: cirka_core::Program, case: &str, stdin: &[u8]) -> Result<Cost, String> {
    let mut opts = cirka_driver::pipeline::Options::new("hand");
    opts.opt_level = 2;
    opts.build_dir = cirka_testkit::work_dir("same-cost", case);
    let out = cirka_driver::pipeline::compile_core(core, "hand", &opts, false).map_err(|ds| {
        ds.iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let r = cirka_mir::interp::run(&out.mir, stdin, u64::MAX)?;
    Ok(Cost::of(&out.mir, &r))
}

/// `-- same-cost-as: FILE [+N]` (FEAT-0061): the program, which uses an
/// abstraction (a newtype, a type class, a higher-order function, a
/// borrow), costs no more at -O2 than FILE, the same program written by
/// hand in the same directory: it allocates no more, executes no more
/// instructions and reference-count operations, and its optimized MIR is
/// no larger (each up to `N`, a constant cost such as entering a borrow).
/// `hand` compiles and runs FILE at -O2.
pub fn check_same_cost(
    c: &Case,
    mine: Cost,
    hand: impl FnOnce(&std::path::Path) -> Result<Cost, String>,
) -> Result<(), String> {
    let Some(h) = c.header.get("same-cost-as") else {
        return Ok(());
    };
    let mut words = h.split_whitespace();
    let file = words.next().ok_or("`same-cost-as` needs a file")?;
    let slack: u64 = match words.next() {
        Some(w) => w
            .strip_prefix('+')
            .and_then(|n| n.parse().ok())
            .ok_or("bad slack in `same-cost-as` (expected `+N`)")?,
        None => 0,
    };
    let path = c.path.parent().unwrap().join(file);
    let other = hand(&path).map_err(|e| format!("same-cost-as {file}: {e}"))?;
    let worse: Vec<&str> = [
        ("allocs", mine.allocs, other.allocs),
        ("rc_ops", mine.rc_ops, other.rc_ops),
        ("steps", mine.steps, other.steps),
        ("size", mine.size, other.size),
    ]
    .into_iter()
    .filter(|(_, a, b)| *a > b + slack)
    .map(|(k, _, _)| k)
    .collect();
    if worse.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "costs more than {file} ({}):\n  this: {mine:?}\n  hand: {other:?}",
            worse.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::memcheck_run;
    use cirka_driver::native::RuntimeKind;
    use cirka_testkit::Header;

    /// The runs that go through valgrind (BUG-0038).
    #[test]
    fn memcheck_skips_tsan_and_opted_out_tests() {
        let plain = Header::parse("-- tsan: 1\n");
        let skip = Header::parse("-- memcheck: skip\n-- (Not under valgrind: why.)\n");
        assert!(memcheck_run(true, RuntimeKind::Debug, &plain));
        assert!(memcheck_run(true, RuntimeKind::Release, &plain));
        assert!(!memcheck_run(true, RuntimeKind::Tsan, &plain));
        assert!(!memcheck_run(true, RuntimeKind::Debug, &skip));
        assert!(!memcheck_run(true, RuntimeKind::Release, &skip));
        assert!(!memcheck_run(false, RuntimeKind::Debug, &plain));
    }

    /// The message of a native stdout that differs ends with the exit code
    /// and the last 20 lines of stderr, each cut at 200 characters (BUG-0338).
    #[test]
    fn a_stdout_that_differs_shows_the_exit_code_and_the_end_of_stderr() {
        assert_eq!(
            super::exit_and_stderr_tail(2, "stack overflow\n"),
            "exit code 2; stderr, its last 1 of 1 lines:\nstack overflow\n"
        );
        assert_eq!(
            super::exit_and_stderr_tail(0, ""),
            "exit code 0; stderr, its last 0 of 0 lines:\n"
        );
        let many: String = (1..=25).map(|i| format!("line {i}\n")).collect();
        let tail = super::exit_and_stderr_tail(134, &many);
        assert!(tail.starts_with("exit code 134; stderr, its last 20 of 25 lines:\nline 6\n"));
        assert!(tail.ends_with("line 24\nline 25\n"));
        let wide = "\u{e9}".repeat(250);
        assert_eq!(
            super::exit_and_stderr_tail(1, &wide),
            format!(
                "exit code 1; stderr, its last 1 of 1 lines:\n{} [cut]\n",
                "\u{e9}".repeat(200)
            )
        );
    }
}
