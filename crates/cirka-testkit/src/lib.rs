//! cirka-testkit: the shared integration test harness (10-testing.md §2).
//!
//! - discovers test files and parses their header comments,
//! - compares output with expectation files (`ACHC_BLESS=1` / `CIRKA_BLESS=1`
//!   rewrites them),
//! - runs cases in parallel (`CIRKA_TEST_JOBS`),
//! - keeps artifacts of failing cases under `_build/test-failures/<name>/`,
//! - caches the reference outputs of GHC for differential tests.
//!
//! This crate deliberately has no dependencies on the compiler crates so that
//! every crate can use it as a dev-dependency.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Root of the repository (the workspace directory).
pub fn repo_root() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.parent().unwrap().parent().unwrap().to_path_buf()
}

/// Options given in the leading comment lines of a test file, e.g.
///
/// ```text
/// -- flags: -O2 --ownership=strict
/// -- expect-leak: 1
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub entries: BTreeMap<String, String>,
}

impl Header {
    /// Parses `key: value` pairs from leading comment lines. Comment markers
    /// `--`, `//`, `;` and `#` are accepted. Parsing stops at the first line
    /// that is not a comment.
    pub fn parse(text: &str) -> Header {
        let mut entries = BTreeMap::new();
        for line in text.lines() {
            let t = line.trim();
            // Haskell `{-# LANGUAGE ... #-}` pragmas may precede the header.
            if t.is_empty() || (t.starts_with("{-#") && t.ends_with("#-}")) {
                continue;
            }
            let body = ["--", "//", ";", "#"]
                .iter()
                .find_map(|m| t.strip_prefix(m));
            let Some(body) = body else { break };
            let body = body.trim();
            if let Some((k, v)) = body.split_once(':') {
                let k = k.trim();
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    entries.insert(k.to_string(), v.trim().to_string());
                }
            }
        }
        Header { entries }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(|s| s.as_str())
    }

    /// Whitespace separated `flags:` value.
    pub fn flags(&self) -> Vec<String> {
        self.get("flags")
            .map(|f| f.split_whitespace().map(String::from).collect())
            .unwrap_or_default()
    }

    /// `KEY=VALUE` pairs from `runtime-env:`.
    pub fn runtime_env(&self) -> Vec<(String, String)> {
        self.get("runtime-env")
            .map(|f| {
                f.split_whitespace()
                    .filter_map(|kv| kv.split_once('='))
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// One discovered test case.
#[derive(Clone, Debug)]
pub struct Case {
    pub path: PathBuf,
    /// Path relative to the suite directory, without extension, using `/`.
    pub name: String,
    pub header: Header,
}

impl Case {
    /// Path of a sibling expectation file such as `foo.stdout`.
    pub fn sibling(&self, ext: &str) -> PathBuf {
        self.path.with_extension(ext)
    }

    /// Path of the expectation file `ext` on the host OS: `foo.<os>.<ext>`
    /// when the host is macOS or Windows and that file exists, else
    /// `foo.<ext>` (10-testing.md §1). Bless mode rewrites the file this
    /// returns, so a per-OS file is only made by hand.
    pub fn expect_file(&self, ext: &str) -> PathBuf {
        os_expect_file(&self.path, std::env::consts::OS, ext)
    }

    pub fn source(&self) -> String {
        std::fs::read_to_string(&self.path).unwrap_or_default()
    }
}

/// The expectation file `ext` of the test `path` for the OS `os` (the
/// value of `std::env::consts::OS`): see [`Case::expect_file`]. Linux has
/// no per-OS files.
pub fn os_expect_file(path: &Path, os: &str, ext: &str) -> PathBuf {
    if matches!(os, "macos" | "windows") {
        let own = path.with_extension(format!("{os}.{ext}"));
        if own.exists() {
            return own;
        }
    }
    path.with_extension(ext)
}

/// Recursively collects files under `dir` with one of `exts`, sorted by path.
pub fn discover(dir: &Path, exts: &[&str]) -> Vec<Case> {
    let mut files = Vec::new();
    walk(dir, exts, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let rel = path.strip_prefix(dir).unwrap_or(&path).with_extension("");
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let header = Header::parse(&std::fs::read_to_string(&path).unwrap_or_default());
            Case { path, name, header }
        })
        .collect()
}

fn walk(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, exts, out);
        } else if p
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| exts.contains(&e))
        {
            out.push(p);
        }
    }
}

/// True when expectation files should be rewritten.
pub fn bless() -> bool {
    ["CIRKA_BLESS", "ACHC_BLESS"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty() && v != "0"))
}

/// Compares `actual` with the contents of `expected_path`.
///
/// In bless mode the file is (re)written and the comparison succeeds. An
/// empty `actual` with a missing file counts as a match (so most tests need
/// no `.stderr` file).
pub fn check_expect(expected_path: &Path, actual: &str) -> Result<(), String> {
    check_expect_with(expected_path, actual, bless())
}

pub fn check_expect_with(expected_path: &Path, actual: &str, bless: bool) -> Result<(), String> {
    let expected = std::fs::read_to_string(expected_path).ok();
    if bless {
        match (&expected, actual.is_empty()) {
            (None, true) => {}
            (Some(_), true) => {
                let _ = std::fs::remove_file(expected_path);
            }
            _ => {
                if expected.as_deref() != Some(actual) {
                    std::fs::write(expected_path, actual)
                        .map_err(|e| format!("cannot write {}: {e}", expected_path.display()))?;
                }
            }
        }
        return Ok(());
    }
    let expected = expected.unwrap_or_default();
    if expected == actual {
        Ok(())
    } else {
        Err(format!(
            "output differs from {} (set CIRKA_BLESS=1 to update)\n{}",
            expected_path.display(),
            line_diff(&expected, actual)
        ))
    }
}

/// A small line diff (`-` expected, `+` actual) for failure messages.
pub fn line_diff(expected: &str, actual: &str) -> String {
    let a: Vec<&str> = expected.lines().collect();
    let b: Vec<&str> = actual.lines().collect();
    // LCS table (inputs are small).
    let n = a.len();
    let m = b.len();
    if n * m > 4_000_000 {
        return format!("--- expected ({n} lines)\n+++ actual ({m} lines)\n");
    }
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let mut out = String::new();
    let (mut i, mut j) = (0, 0);
    let mut shown = 0;
    while (i < n || j < m) && shown < 200 {
        if i < n && j < m && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j < m && (i == n || t[i][j + 1] >= t[i + 1][j]) {
            out.push_str(&format!("+{}\n", b[j]));
            j += 1;
            shown += 1;
        } else {
            out.push_str(&format!("-{}\n", a[i]));
            i += 1;
            shown += 1;
        }
    }
    if expected.ends_with('\n') != actual.ends_with('\n') {
        out.push_str("(trailing newline differs)\n");
    }
    out
}

/// Result of a single case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
    Skip(String),
}

/// Number of worker threads (`CIRKA_TEST_JOBS`, 0 = number of CPUs).
pub fn jobs() -> usize {
    let n = std::env::var("CIRKA_TEST_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if n > 0 {
        n
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    }
}

/// Summary of a suite run.
#[derive(Debug, Default)]
pub struct Report {
    pub passed: Vec<String>,
    pub failed: Vec<(String, String)>,
    pub skipped: Vec<(String, String)>,
    /// Native runs of the passed cases that went through valgrind
    /// (`CIRKA_VALGRIND=1`; see [`note_valgrind_run`]).
    pub valgrind_runs: usize,
    /// The passed cases that had no native run under valgrind, with why
    /// (see [`note_left_out_of_valgrind`]).
    pub left_out: Vec<(String, String)>,
}

thread_local! {
    /// What the case running on this thread did about valgrind: the number
    /// of runs through it and the reasons runs were left out.
    static VALGRIND_NOTE: std::cell::RefCell<(usize, Vec<String>)> =
        const { std::cell::RefCell::new((0, Vec::new())) };
}

/// Records that the current case ran a native program under valgrind.
pub fn note_valgrind_run() {
    VALGRIND_NOTE.with(|n| n.borrow_mut().0 += 1);
}

/// Records why the current case ran a native program without valgrind
/// although `CIRKA_VALGRIND=1` (`memcheck: skip`, a ThreadSanitizer build).
pub fn note_left_out_of_valgrind(why: &str) {
    VALGRIND_NOTE.with(|n| {
        let v = &mut n.borrow_mut().1;
        if !v.iter().any(|w| w == why) {
            v.push(why.to_string());
        }
    });
}

fn take_valgrind_note() -> (usize, Vec<String>) {
    VALGRIND_NOTE.with(|n| std::mem::take(&mut *n.borrow_mut()))
}

impl Report {
    pub fn summary(&self) -> String {
        let mut s = format!(
            "{} passed, {} failed, {} skipped\n",
            self.passed.len(),
            self.failed.len(),
            self.skipped.len()
        );
        for (n, m) in &self.failed {
            s.push_str(&format!("\n=== FAIL {n}\n{m}\n"));
        }
        s
    }
}

/// Stack size of the threads that run compilers (tests and CLIs; the same
/// as `cirka_driver::cli::STACK_SIZE`, reserved lazily).
pub const COMPILER_STACK: usize = 512 << 20;

/// Spawns `f` on a scoped thread with the compiler's stack ([`COMPILER_STACK`])
/// and stack budget: the one place that knows `COMPILER_STACK` plus
/// `set_budget`.
fn spawn_compiler_thread<'scope, 'env, T, F>(
    s: &'scope std::thread::Scope<'scope, 'env>,
    f: F,
) -> std::thread::ScopedJoinHandle<'scope, T>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    std::thread::Builder::new()
        .stack_size(COMPILER_STACK)
        .spawn_scoped(s, move || {
            cirka_diagnostics::stack::set_budget(COMPILER_STACK);
            f()
        })
        .expect("cannot spawn a test thread")
}

/// Runs `f` on a new thread with [`COMPILER_STACK`] and the stack budget set,
/// and returns its value. A panic in `f` is resumed on the caller's thread,
/// so a test fails with the original message.
///
/// Compilers recurse over deeply nested terms, and libtest's threads have
/// std's default stack (2 MiB unless `RUST_MIN_STACK` is set): a test that
/// compiles a large program on its own thread overflows it (BUG-0343).
pub fn on_compiler_stack<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send,
    T: Send,
{
    std::thread::scope(|s| match spawn_compiler_thread(s, f).join() {
        Ok(v) => v,
        Err(e) => std::panic::resume_unwind(e),
    })
}

/// The limits of a run of cases (BUG-0041). The compilers and the MIR
/// interpreter run in the test process: a case where one of them does not
/// terminate would hold its thread, and the memory it takes, forever.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// The longest a case may run (`CIRKA_TEST_CASE_TIMEOUT`, seconds).
    case_timeout: Duration,
    /// The most memory the test process may hold (`CIRKA_TEST_MAX_RSS_MB`).
    max_rss_mb: u64,
}

impl Limits {
    /// From the environment: `CIRKA_TEST_CASE_TIMEOUT` (1800 seconds when
    /// unset) and `CIRKA_TEST_MAX_RSS_MB` (three quarters of the memory
    /// the process may use, [`memory_mb`], when unset).
    fn from_env() -> Limits {
        let num = |key: &str| {
            std::env::var(key)
                .ok()
                .and_then(|v| v.trim().parse::<u64>().ok())
                .filter(|&n| n > 0)
        };
        Limits {
            case_timeout: Duration::from_secs(num("CIRKA_TEST_CASE_TIMEOUT").unwrap_or(1800)),
            max_rss_mb: num("CIRKA_TEST_MAX_RSS_MB")
                .unwrap_or_else(|| memory_mb().map_or(6144, |mb| mb / 4 * 3)),
        }
    }
}

/// The memory this process may use in megabytes: the machine's
/// (`MemTotal`), or its cgroup's limit (`memory.max`, a container's) when
/// smaller.
fn memory_mb() -> Option<u64> {
    let total = proc_kb("/proc/meminfo", "MemTotal:").map(|kb| kb / 1024);
    let cgroup = std::fs::read_to_string("/sys/fs/cgroup/memory.max")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .map(|bytes| bytes >> 20);
    total.into_iter().chain(cgroup).min()
}

/// The number of kilobytes on the line `key` of a file such as
/// `/proc/self/status`.
fn proc_kb(path: &str, key: &str) -> Option<u64> {
    std::fs::read_to_string(path)
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix(key))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()
}

/// The resident memory of this process in megabytes (`VmRSS`).
fn rss_mb() -> Option<u64> {
    proc_kb("/proc/self/status", "VmRSS:").map(|kb| kb / 1024)
}

/// The case each thread of [`run_cases`] runs, with its start.
type Running = Mutex<Vec<Option<(String, Instant)>>>;

/// Watches the cases running until every thread of [`run_cases`] has
/// dropped its sender of `alive`: a case over [`Limits::case_timeout`], or
/// the process over [`Limits::max_rss_mb`], ends the process with the
/// names of the cases running (BUG-0041).
fn watch(limits: Limits, running: &Running, alive: std::sync::mpsc::Receiver<()>) {
    use std::sync::mpsc::RecvTimeoutError;
    while let Err(RecvTimeoutError::Timeout) = alive.recv_timeout(Duration::from_millis(250)) {
        let r = running.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let late = r
            .iter()
            .flatten()
            .find(|(_, t)| t.elapsed() > limits.case_timeout);
        let why = if let Some((n, _)) = late {
            format!(
                "the case `{n}` has run for more than {} s (CIRKA_TEST_CASE_TIMEOUT)",
                limits.case_timeout.as_secs()
            )
        } else if let Some(mb) = rss_mb().filter(|&mb| mb > limits.max_rss_mb) {
            format!(
                "the test process holds {mb} MB, more than {} MB (CIRKA_TEST_MAX_RSS_MB)",
                limits.max_rss_mb
            )
        } else {
            continue;
        };
        let names: Vec<String> = r
            .iter()
            .flatten()
            .map(|(n, t)| format!("`{n}` ({} s)", t.elapsed().as_secs()))
            .collect();
        // Straight to the standard error: the test harness keeps what
        // `eprintln!` prints until the test ends, which this one does not.
        use std::io::Write as _;
        let _ = writeln!(
            std::io::stderr(),
            "cirka-testkit: {why}; running: {}. Stopping the tests (BUG-0041).",
            names.join(", ")
        );
        std::process::exit(1);
    }
}

/// Runs `f` for every case on `jobs()` threads. An optional filter can be
/// given with `CIRKA_TEST_FILTER=<substring>`. A case over the [`Limits`]
/// stops the process.
pub fn run_cases<F>(cases: &[Case], f: F) -> Report
where
    F: Fn(&Case) -> Outcome + Sync,
{
    let filter = std::env::var("CIRKA_TEST_FILTER").ok();
    let cases: Vec<&Case> = cases
        .iter()
        .filter(|c| filter.as_deref().is_none_or(|p| c.name.contains(p)))
        .collect();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Outcome, (usize, Vec<String>))>> = Mutex::new(Vec::new());
    let n = jobs().min(cases.len().max(1));
    let running: Running = Mutex::new(vec![None; n]);
    let limits = Limits::from_env();
    // Each thread holds a sender until it ends (also by unwinding); the
    // watch ends when none is left.
    let (alive, threads_alive) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        s.spawn(|| watch(limits, &running, threads_alive));
        for w in 0..n {
            let alive = alive.clone();
            let (next, cases, results, f, running) = (&next, &cases, &results, &f, &running);
            // Compilers recurse over deeply nested terms; use large stacks
            // (reserved lazily) like the CLIs do.
            spawn_compiler_thread(s, move || {
                let _alive = alive;
                let set = |v: Option<(String, Instant)>| {
                    running.lock().unwrap_or_else(|e| e.into_inner())[w] = v;
                };
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= cases.len() {
                        break;
                    }
                    let c = cases[i];
                    set(Some((c.name.clone(), Instant::now())));
                    take_valgrind_note();
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(c)))
                        .unwrap_or_else(|e| {
                            let msg = e
                                .downcast_ref::<String>()
                                .cloned()
                                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                                .unwrap_or_default();
                            Outcome::Fail(format!("panicked: {msg}"))
                        });
                    set(None);
                    let note = take_valgrind_note();
                    results.lock().unwrap().push((i, r, note));
                }
            });
        }
        drop(alive);
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    let mut rep = Report::default();
    for (i, r, (runs, why)) in results {
        let name = cases[i].name.clone();
        match r {
            Outcome::Pass => {
                rep.valgrind_runs += runs;
                if under_valgrind() && runs == 0 {
                    let why = if why.is_empty() {
                        "no counted native run (interpreter only, or the suite runs its own programs)"
                            .to_string()
                    } else {
                        why.join("; ")
                    };
                    rep.left_out.push((name.clone(), why));
                }
                rep.passed.push(name)
            }
            Outcome::Fail(m) => rep.failed.push((name, m)),
            Outcome::Skip(m) => rep.skipped.push((name, m)),
        }
    }
    rep
}

/// Runs a suite and panics with a summary if any case failed.
pub fn run_suite<F>(suite: &str, cases: &[Case], f: F)
where
    F: Fn(&Case) -> Outcome + Sync,
{
    let rep = run_cases(cases, f);
    // Each line in one write: `eprintln!` writes the pieces of its format
    // separately, and with `--nocapture` libtest's lines of other tests can
    // land between them (scripts/test-counts.py reads these lines).
    let line = format!("[{suite}] {}\n", rep.summary().lines().next().unwrap_or(""));
    eprint!("{line}");
    for (n, m) in &rep.skipped {
        let line = format!("[{suite}] skipped {n}: {m}\n");
        eprint!("{line}");
    }
    // Under memcheck (FEAT-1047): which cases had no native run through
    // valgrind and why, and how many runs went through it. One write each;
    // scripts/test-counts.py reads the count. No line says `skipped`: these
    // are not skips of a required configuration.
    if under_valgrind() {
        // A suite with no run under valgrind (the syntax-only suites) says
        // so once, unless a case filter is set: then each case is named.
        if rep.valgrind_runs == 0
            && !rep.left_out.is_empty()
            && std::env::var_os("CIRKA_TEST_FILTER").is_none_or(|f| f.is_empty())
        {
            let mut whys: Vec<&str> = Vec::new();
            for (_, why) in &rep.left_out {
                if !whys.contains(&why.as_str()) {
                    whys.push(why);
                }
            }
            let line = format!(
                "[{suite}] memcheck: left out all {} cases: {}\n",
                rep.left_out.len(),
                whys.join("; ")
            );
            eprint!("{line}");
        } else {
            for (n, why) in &rep.left_out {
                let line = format!("[{suite}] memcheck: left out {n}: {why}\n");
                eprint!("{line}");
            }
        }
        let line = format!(
            "[{suite}] memcheck: {} native runs under valgrind\n",
            rep.valgrind_runs
        );
        eprint!("{line}");
    }
    if !rep.failed.is_empty() {
        panic!("[{suite}] {}", rep.summary());
    }
}

/// Directory where artifacts of a failed case are kept.
pub fn failure_dir(suite: &str, case: &str) -> PathBuf {
    repo_root()
        .join("_build")
        .join("test-failures")
        .join(suite)
        .join(case.replace('/', "__"))
}

/// Saves named artifacts (e.g. generated `.ll`, dumps) of a failed case.
pub fn save_failure(suite: &str, case: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = failure_dir(suite, case);
    let _ = std::fs::create_dir_all(&dir);
    for (name, content) in files {
        let _ = std::fs::write(dir.join(name), content);
    }
    dir
}

/// A per-case scratch directory under `_build/test-work/`.
pub fn work_dir(suite: &str, case: &str) -> PathBuf {
    let dir = repo_root()
        .join("_build")
        .join("test-work")
        .join(suite)
        .join(case.replace('/', "__"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// The CPU time this thread has used (user and system), from
/// `/proc/thread-self/stat` (in units of `USER_HZ`, 1/100 s on Linux).
/// Unlike the wall-clock time, it hardly grows when other tests or
/// processes load the machine (BUG-0064); work done in other threads or
/// in child processes is not counted.
pub fn thread_cpu_time() -> Option<std::time::Duration> {
    let stat = std::fs::read_to_string("/proc/thread-self/stat").ok()?;
    stat_cpu_time(&stat)
}

/// `utime + stime` of a `stat` line: fields 14 and 15, counted after the
/// command name in parentheses (which may hold spaces).
fn stat_cpu_time(stat: &str) -> Option<std::time::Duration> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    let ticks = |i: usize| fields.get(i)?.parse::<u64>().ok();
    // `rest` starts at field 3 (the state).
    let total = ticks(14 - 3)? + ticks(15 - 3)?;
    Some(std::time::Duration::from_millis(total * 10))
}

/// FNV-1a 64-bit hash (stable across runs; used for caches).
pub fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Output of running a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOutput {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

/// The exit code of a program run by [`valgrind_command`] when valgrind
/// found errors (no test expects it: they exit with 0, 1 or 3).
pub const VALGRIND_ERROR_CODE: i32 = 97;

/// Whether the native programs of the tests run under valgrind's memcheck
/// (`CIRKA_VALGRIND=1`, set by `scripts/memcheck.sh`: BUG-0038).
pub fn under_valgrind() -> bool {
    std::env::var("CIRKA_VALGRIND").is_ok_and(|v| v == "1")
}

/// A command running `exe` under valgrind's memcheck (`CIRKA_VALGRIND_BIN`):
/// errors (invalid reads and writes, uses of uninitialized values, bad
/// frees) make it exit with [`VALGRIND_ERROR_CODE`]. Leaks are left to
/// the runtime's own check (`CIRKA_LEAK_CHECK=1`).
///
/// Valgrind fixes the program's limit of open descriptors (soft and hard)
/// at the soft limit it starts with, keeping the ones above for itself, so
/// a program could no longer raise it to the hard limit as it does natively
/// (`cirka_fd_limit_raise`). A shell raises the soft limit to the hard one
/// before starting valgrind (BUG-0038).
pub fn valgrind_command(exe: &Path) -> Command {
    let bin = std::env::var("CIRKA_VALGRIND_BIN")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "valgrind".into());
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        r#"ulimit -S -n "$(ulimit -H -n)" 2>/dev/null; exec "$@""#,
        "sh",
        &bin,
        "-q",
        &format!("--error-exitcode={VALGRIND_ERROR_CODE}"),
        "--leak-check=no",
    ])
    .arg(exe);
    cmd
}

/// The report of a run by [`valgrind_command`] in which valgrind found
/// errors.
pub fn valgrind_errors(out: &RunOutput) -> Option<&str> {
    (out.code == VALGRIND_ERROR_CODE && out.stderr.contains("==")).then_some(out.stderr.as_str())
}

/// Runs `cmd` with optional stdin, capturing output.
pub fn run_with_stdin(mut cmd: Command, stdin: Option<&[u8]>) -> std::io::Result<RunOutput> {
    use std::io::Write;
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    let out = child.wait_with_output()?;
    Ok(RunOutput {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: exit_code(out.status),
    })
}

/// How long the readers of a process's pipes may go on after the process
/// has ended. Longer means a process it started (a background job) still
/// holds the write end of a pipe (BUG-0215).
pub const PIPE_GRACE: Duration = Duration::from_secs(5);

/// [`run_with_stdin`] with a bound: a process that has not ended after
/// `limit` is killed and the result is an error of kind `TimedOut`, so a
/// hung command fails its test instead of hanging the job.
///
/// The command runs in a process group of its own (Unix), and the group is
/// killed at the timeout and when the command has ended, so nothing it
/// started is left running. If a process of the group still holds the
/// output pipes [`PIPE_GRACE`] after the command ended, the group is killed
/// and the result is an error of kind `ResourceBusy` that shows what was
/// read.
pub fn run_with_stdin_timeout(
    cmd: Command,
    stdin: Option<&[u8]>,
    limit: Duration,
) -> std::io::Result<RunOutput> {
    run_bounded(cmd, stdin, limit)
}

/// [`run_with_stdin_timeout`] for a command that starts other processes (a
/// compiler that runs clang, or the program it built). Both now run the
/// command in a process group of its own.
pub fn run_group_with_timeout(
    cmd: Command,
    stdin: Option<&[u8]>,
    limit: Duration,
) -> std::io::Result<RunOutput> {
    run_bounded(cmd, stdin, limit)
}

/// Kills the process group `pgid` (Unix only), with `kill`, which needs no
/// binding to libc. A group with no process left is no error. If `kill`
/// cannot be run, or fails for another reason, that is said on standard
/// error (nothing was killed then).
///
/// Trade-offs (BUG-0215): (a) The group is killed after its leader has been
/// reaped. If the group is already empty, its pgid could in theory be
/// reused by another process within milliseconds; std cannot observe an
/// exit without reaping, and libc is not a dependency. (b) The runners put
/// the command in a group of its own, so Ctrl-C on `cargo test` no longer
/// reaches it; it ends when it exits by itself or when its stdin closes.
pub fn kill_group(pgid: u32) {
    if !cfg!(unix) {
        return;
    }
    let result = Command::new("kill")
        .arg("-KILL")
        .arg("--")
        .arg(format!("-{pgid}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    match result {
        Err(e) => eprintln!("cirka-testkit: cannot run `kill` for process group {pgid}: {e}"),
        Ok(o) if !o.status.success() => {
            let text = String::from_utf8_lossy(&o.stderr);
            if !text.to_lowercase().contains("no such") {
                eprintln!(
                    "cirka-testkit: `kill` of process group {pgid} failed: {}",
                    text.trim()
                );
            }
        }
        Ok(_) => {}
    }
}

/// Waits until every thread of `handles` has finished, for at most `limit`.
/// Tells whether they all have.
pub fn wait_threads(handles: &[&std::thread::JoinHandle<()>], limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if handles.iter().all(|h| h.is_finished()) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// What a reader thread has read so far.
type Captured = std::sync::Arc<Mutex<Vec<u8>>>;

/// Reads `pipe` to its end on a thread of its own. What it has read is in
/// the returned buffer even if the thread has not finished.
fn spawn_reader(
    mut pipe: impl std::io::Read + Send + 'static,
) -> (Captured, std::thread::JoinHandle<()>) {
    let buf: Captured = Captured::default();
    let shared = buf.clone();
    let handle = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => shared
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    (buf, handle)
}

fn take_captured(buf: &Captured) -> Vec<u8> {
    std::mem::take(&mut *buf.lock().unwrap_or_else(|p| p.into_inner()))
}

fn run_bounded(
    mut cmd: Command,
    stdin: Option<&[u8]>,
    limit: Duration,
) -> std::io::Result<RunOutput> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    let pgid = child.id();
    if let Some(data) = stdin {
        let mut si = child.stdin.take().unwrap();
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = si.write_all(&data);
        });
    }
    // The pipes are read while the process runs, so that a full pipe
    // cannot block it.
    let (buf_out, read_out) = spawn_reader(child.stdout.take().unwrap());
    let (buf_err, read_err) = spawn_reader(child.stderr.take().unwrap());
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {}
            Err(e) => {
                // The process is not left running.
                kill_group(pgid);
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        if Instant::now() >= deadline {
            kill_group(pgid);
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("the process did not end in {limit:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // The command has ended; a process it started may still hold the pipes.
    let readers = [&read_out, &read_err];
    let all_read = wait_threads(&readers, PIPE_GRACE);
    // Nothing the command started is left running. What is in the pipes
    // stays there for the readers.
    kill_group(pgid);
    if !all_read {
        wait_threads(&readers, PIPE_GRACE);
    }
    let stdout = take_captured(&buf_out);
    let stderr = take_captured(&buf_err);
    if !all_read {
        return Err(std::io::Error::new(
            std::io::ErrorKind::ResourceBusy,
            format!(
                "a process started by the command still holds its output (it was killed); \
                 read so far:\nstdout:\n{}\nstderr:\n{}",
                String::from_utf8_lossy(&stdout),
                String::from_utf8_lossy(&stderr)
            ),
        ));
    }
    Ok(RunOutput {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        code: exit_code(status),
    })
}

/// The exit code of a process, a signal that ended it shown as a shell
/// shows it: 128 + the signal (the MIR interpreter's code for
/// `cirka_exit_signal`, 05-runtime.md §7).
pub fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(unix)]
    let signal = status.signal().unwrap_or(9);
    // Windows has no signals: an exit code is always there.
    #[cfg(not(unix))]
    let signal = 9;
    status.code().unwrap_or_else(|| 128 + signal)
}

/// The GHC program named by the value of `CIRKA_GHC`: `ghc` when unset, none
/// when empty, the value otherwise (the rule of `CIRKA_Z3`; BUG-0341). A
/// container started without the variable must still compare with GHC.
pub fn ghc_program(var: Option<OsString>) -> Option<OsString> {
    match var {
        None => Some(OsString::from("ghc")),
        Some(s) if s.is_empty() => None,
        Some(s) => Some(s),
    }
}

/// The GHC of this process: the program named by `CIRKA_GHC` and its
/// version, or why GHC cannot be used (`CIRKA_GHC` is empty, or the program
/// cannot run). Probed once with `<program> --numeric-version`.
pub fn ghc_probe() -> &'static Result<(String, String), String> {
    static PROBE: OnceLock<Result<(String, String), String>> = OnceLock::new();
    PROBE.get_or_init(|| {
        let Some(program) = ghc_program(std::env::var_os("CIRKA_GHC")) else {
            return Err("CIRKA_GHC is empty".to_string());
        };
        let name = program.to_string_lossy().into_owned();
        match Command::new(&program).arg("--numeric-version").output() {
            Ok(o) if o.status.success() => {
                let version = String::from_utf8_lossy(&o.stdout).trim().to_string();
                Ok((name, version))
            }
            Ok(o) => Err(format!(
                "{name} --numeric-version failed: {}",
                String::from_utf8_lossy(&o.stderr).trim()
            )),
            Err(e) => Err(format!("cannot run {name}: {e}")),
        }
    })
}

/// The line a suite prints before its cases to say whether it compares with
/// GHC (ending in a newline, so that it can be written in one piece).
pub fn ghc_probe_line(suite: &str, probe: &Result<(String, String), String>) -> String {
    match probe {
        Ok((program, version)) => {
            format!("[{suite}] GHC comparisons with {program} {version}\n")
        }
        Err(why) => format!("[{suite}] skipped the GHC comparisons: {why}\n"),
    }
}

/// Prints [`ghc_probe_line`] for `suite`, in one write (see [`run_suite`]).
/// `scripts/test-counts.py` reads the `skipped` line, and CI forbids it.
pub fn announce_ghc_comparisons(suite: &str) {
    let line = ghc_probe_line(suite, ghc_probe());
    eprint!("{line}");
}

/// Whether a suite compared with GHC fewer times than it should: GHC can be
/// used, no case filter (`CIRKA_TEST_FILTER`, `ci-cases`) narrows the run,
/// and not one case was compared. With GHC skipped, 0 is expected (CI
/// forbids the skip line on its own).
pub fn ghc_compared_nothing(usable: bool, filtered: bool, compared: usize) -> bool {
    usable && !filtered && compared == 0
}

/// The line a suite prints at its end: how many cases it compared with GHC
/// (`[suite] compared <n> with GHC<extra>`; `extra` is e.g. `, 3 marked`).
/// It does not say `skipped`, so it is no skip line.
pub fn ghc_compared_line(suite: &str, compared: usize, extra: &str) -> String {
    format!("[{suite}] compared {compared} with GHC{extra}\n")
}

/// Prints [`ghc_compared_line`] in one write, even when cases failed, and
/// returns the failure for a suite that could compare with GHC but did not
/// compare one case (BUG-0341). `compared` counts the cases where GHC
/// produced a result, whether it matched or not.
pub fn report_ghc_compared(suite: &str, compared: usize, extra: &str) -> Result<(), String> {
    let line = ghc_compared_line(suite, compared, extra);
    eprint!("{line}");
    let filtered = std::env::var_os("CIRKA_TEST_FILTER").is_some_and(|f| !f.is_empty());
    if ghc_compared_nothing(ghc_probe().is_ok(), filtered, compared) {
        return Err("GHC can be used but no case was compared with it".to_string());
    }
    Ok(())
}

/// Runs a Haskell program with GHC (`CIRKA_GHC`, see [`ghc_program`]) and
/// caches the result under `_build/ghc-cache/`. Returns `None` when
/// `CIRKA_GHC` is empty.
pub fn ghc_reference(
    src: &Path,
    stdin: Option<&[u8]>,
    args: &[String],
) -> Option<Result<RunOutput, String>> {
    ghc_reference_with(src, stdin, args, &[])
}

/// [`ghc_reference`] with more arguments for GHC (`ghc_args`: C sources to
/// compile with the program, `-l` flags). The contents of the files among
/// them are part of the cache key.
pub fn ghc_reference_with(
    src: &Path,
    stdin: Option<&[u8]>,
    args: &[String],
    ghc_args: &[String],
) -> Option<Result<RunOutput, String>> {
    let ghc = ghc_program(std::env::var_os("CIRKA_GHC"))?;
    let text = std::fs::read(src).ok()?;
    let mut key = text.clone();
    // A `Main.hs` is a program of several modules: the other modules of
    // its directory take part in the cache key.
    let dir = src.parent().unwrap_or(Path::new("."));
    if src.file_name().is_some_and(|n| n == "Main.hs") {
        let mut mods = Vec::new();
        walk(dir, &["hs"], &mut mods);
        mods.sort();
        for m in mods.iter().filter(|m| m.as_path() != src) {
            key.extend_from_slice(
                m.strip_prefix(dir)
                    .unwrap_or(m)
                    .to_string_lossy()
                    .as_bytes(),
            );
            key.extend_from_slice(&std::fs::read(m).unwrap_or_default());
        }
    }
    key.extend_from_slice(stdin.unwrap_or_default());
    for a in args {
        key.extend_from_slice(a.as_bytes());
        key.push(0);
    }
    for a in ghc_args {
        key.extend_from_slice(a.as_bytes());
        key.push(1);
        if let Ok(text) = std::fs::read(a) {
            key.extend_from_slice(&text);
        }
    }
    let h = fnv64(&key);
    let cache = repo_root().join("_build").join("ghc-cache");
    let _ = std::fs::create_dir_all(&cache);
    let cfile = cache.join(format!("{h:016x}.out"));
    if let Ok(s) = std::fs::read_to_string(&cfile)
        && let Some(r) = decode_cached(&s)
    {
        return Some(Ok(r));
    }
    let work = cache.join(format!("{h:016x}.d"));
    let _ = std::fs::create_dir_all(&work);
    let exe = work.join("prog");
    let out = Command::new(&ghc)
        .arg("-O0")
        .arg("-v0")
        .arg("-outputdir")
        .arg(&work)
        .arg("-o")
        .arg(&exe)
        .arg(format!("-i{}", dir.display()))
        .args(ghc_args)
        .arg(src)
        .output();
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            return Some(Err(format!("cannot run {}: {e}", ghc.to_string_lossy())));
        }
    };
    if !out.status.success() {
        return Some(Err(format!(
            "ghc failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    let mut cmd = Command::new(&exe);
    cmd.args(args);
    let r = match run_with_stdin(cmd, stdin) {
        Ok(r) => r,
        Err(e) => return Some(Err(e.to_string())),
    };
    let _ = std::fs::write(&cfile, encode_cached(&r));
    let _ = std::fs::remove_dir_all(&work);
    Some(Ok(r))
}

fn encode_cached(r: &RunOutput) -> String {
    format!("{}\n{}\n{}{}", r.code, r.stdout.len(), r.stdout, r.stderr)
}

fn decode_cached(s: &str) -> Option<RunOutput> {
    let (code, rest) = s.split_once('\n')?;
    let (len, rest) = rest.split_once('\n')?;
    let len: usize = len.parse().ok()?;
    if rest.len() < len || !rest.is_char_boundary(len) {
        return None;
    }
    Some(RunOutput {
        code: code.parse().ok()?,
        stdout: rest[..len].to_string(),
        stderr: rest[len..].to_string(),
    })
}

/// Loads `.env` (or `.env.sample`) from the repository root into the
/// process environment for keys that are not already set. Used by tests so
/// that `cargo test` outside of `scripts/` sees the same settings.
pub fn load_dotenv() {
    let root = repo_root();
    let text = std::fs::read_to_string(root.join(".env"))
        .or_else(|_| std::fs::read_to_string(root.join(".env.sample")))
        .unwrap_or_default();
    for (k, v) in parse_dotenv(&text) {
        if std::env::var_os(&k).is_none() {
            set_env(&k, &v);
        }
    }
}

#[allow(unsafe_code)]
fn set_env(k: &str, v: &str) {
    // SAFETY: called once at test start-up, before any worker threads that
    // read the environment are spawned (guarded by `std::sync::Once`).
    unsafe { std::env::set_var(k, v) }
}

/// Parses `KEY=VALUE` lines (comments and blank lines ignored, optional quotes).
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let t = t.strip_prefix("export ").unwrap_or(t);
        if let Some((k, v)) = t.split_once('=') {
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(v);
            out.push((k.trim().to_string(), v.to_string()));
        }
    }
    out
}

/// Calls [`load_dotenv`] once per process.
pub fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(load_dotenv);
}

/// The C library calls the capture needs, with no crate: the C library is
/// always linked.
#[cfg(unix)]
#[allow(unsafe_code)]
mod fdio {
    use std::ffi::c_void;
    use std::io;

    unsafe extern "C" {
        fn dup2(old: i32, new: i32) -> i32;
        fn fflush(stream: *mut c_void) -> i32;
        /// The C library's `stdout` stream (a `FILE *`).
        #[cfg(target_os = "linux")]
        #[link_name = "stdout"]
        static C_STDOUT: *mut c_void;
        #[cfg(target_vendor = "apple")]
        #[link_name = "__stdoutp"]
        static C_STDOUT: *mut c_void;
    }

    pub fn dup2_fd(old: i32, new: i32) -> io::Result<()> {
        // SAFETY: `dup2` takes plain integers and touches no memory of ours.
        let r = unsafe { dup2(old, new) };
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Flushes C's `stdout` stream: the Vulkan layer writes with C stdio,
    /// which buffers when fd 1 is a file. Only `stdout`: `fflush(NULL)`
    /// takes the lock of every open stream in turn, and would wait for a
    /// thread blocked in a C stdio read.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    pub fn flush_c_stdout() {
        // SAFETY: `C_STDOUT` is the C library's `stdout`, set up before
        // `main` and never closed by this process; this is C's
        // `fflush(stdout)`.
        unsafe {
            fflush(C_STDOUT);
        }
    }

    /// Elsewhere every C output stream is flushed (`fflush(NULL)`).
    #[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
    pub fn flush_c_stdout() {
        // SAFETY: `fflush(NULL)` is defined by C: it flushes every output
        // stream and reads no pointer.
        unsafe {
            fflush(std::ptr::null_mut());
        }
    }
}

/// The window of a capture: puts fd 1 back and writes out what the file
/// holds, when finished or dropped, a panic of the captured code included.
#[cfg(unix)]
struct Window {
    saved: std::os::fd::OwnedFd,
    file: std::fs::File,
    done: bool,
}

#[cfg(unix)]
impl Window {
    /// Ends the window once: restores fd 1, then writes what was captured to
    /// it, so that the lines of other threads still appear. Returns the bytes
    /// (none the second time).
    fn finish(&mut self) -> Vec<u8> {
        use std::io::{Read, Seek, SeekFrom, Write};
        use std::os::fd::AsRawFd;
        if self.done {
            return Vec::new();
        }
        self.done = true;
        let _ = std::io::stdout().flush();
        fdio::flush_c_stdout();
        // `saved` itself closes when the window is dropped.
        let _ = fdio::dup2_fd(self.saved.as_raw_fd(), 1);
        let mut bytes = Vec::new();
        // fd 1 shared the file's offset: read from the start.
        if self.file.seek(SeekFrom::Start(0)).is_ok() {
            let _ = self.file.read_to_end(&mut bytes);
        }
        let mut out = std::io::stdout();
        let _ = out.write_all(&bytes);
        let _ = out.flush();
        bytes
    }
}

#[cfg(unix)]
impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

/// Runs `f` with the process's fd 1 (standard output) pointed at a
/// temporary file, and returns what `f` and everything else in the process
/// wrote to fd 1 meanwhile (BUG-0287): the Vulkan validation layer writes
/// there, not into the output the interpreter captures. The captured bytes
/// are also written to the restored fd 1, so lines of other threads (the
/// test harness among them) still appear.
///
/// One lock covers the whole duration: two captures never overlap. Only fd 1
/// is taken: Rust's stderr is unbuffered and one `eprintln!` can make several
/// writes, which a window could split between suites; the layer writes to
/// standard output. Elsewhere than Unix `f` just runs and no bytes return.
pub fn capture_stdout_fd<T>(f: impl FnOnce() -> T) -> (T, Vec<u8>) {
    #[cfg(unix)]
    {
        capture_unix(f)
    }
    #[cfg(not(unix))]
    {
        (f(), Vec::new())
    }
}

#[cfg(unix)]
fn capture_unix<T>(f: impl FnOnce() -> T) -> (T, Vec<u8>) {
    use std::io::Write;
    use std::os::fd::{AsFd, AsRawFd};
    // One capture of fd 1 at a time: fd 1 belongs to the whole process.
    static CAPTURE_LOCK: Mutex<()> = Mutex::new(());
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let _lock = CAPTURE_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    // What was buffered before the window is not part of it.
    let _ = std::io::stdout().flush();
    fdio::flush_c_stdout();
    let path = std::env::temp_dir().join(format!(
        "cirka-capture-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap_or_else(|e| panic!("cannot create {}: {e}", path.display()));
    // The open file stays usable; nothing is left behind if the run ends badly.
    let _ = std::fs::remove_file(&path);
    // std duplicates with CLOEXEC: a child that another thread starts
    // during the window does not inherit the saved fd 1 (in CI a pipe to
    // `tee`) and cannot keep it open after the tests end.
    let saved = std::io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .unwrap_or_else(|e| panic!("cannot duplicate fd 1: {e}"));
    if let Err(e) = fdio::dup2_fd(file.as_raw_fd(), 1) {
        panic!("cannot point fd 1 at the capture file: {e}");
    }
    let mut window = Window {
        saved,
        file,
        done: false,
    };
    let result = f();
    let bytes = window.finish();
    (result, bytes)
}

/// The lines of `captured` that the Vulkan validation layer wrote: those
/// with `Validation Error` or `VUID-` (BUG-0287).
pub fn validation_errors(captured: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(captured)
        .lines()
        .filter(|l| l.contains("Validation Error") || l.contains("VUID-"))
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Non-tail recursion that needs `depth * 64 KiB` of stack.
    fn deep(depth: usize) -> usize {
        let frame = std::hint::black_box([depth as u8; 64 << 10]);
        if depth == 0 {
            return frame[0] as usize;
        }
        // The result is used after the call, so this cannot become a loop.
        deep(depth - 1) + frame[depth % frame.len()] as usize + 1
    }

    #[test]
    fn on_compiler_stack_runs_a_recursion_deeper_than_the_default_stack() {
        // 512 frames of 64 KiB are 32 MiB: on a default thread (2 MiB) this
        // overflows the stack and aborts the process (BUG-0343).
        let r = on_compiler_stack(|| deep(512));
        assert!(r >= 512);
    }

    #[test]
    #[should_panic(expected = "boom in the compiler's thread")]
    fn on_compiler_stack_resumes_a_panic_on_the_caller() {
        on_compiler_stack(|| {
            panic!("boom in the compiler's thread");
        });
    }

    #[test]
    fn ghc_program_follows_the_rule_of_cirka_z3() {
        // Unset: `ghc`. Empty: none. Otherwise the value (BUG-0341).
        assert_eq!(ghc_program(None), Some(OsString::from("ghc")));
        assert_eq!(ghc_program(Some(OsString::new())), None);
        assert_eq!(
            ghc_program(Some(OsString::from("/opt/ghc/bin/ghc"))),
            Some(OsString::from("/opt/ghc/bin/ghc"))
        );
    }

    #[test]
    fn ghc_compared_count_line_and_rule() {
        assert_eq!(
            ghc_compared_line("bench", 7, ""),
            "[bench] compared 7 with GHC\n"
        );
        assert_eq!(
            ghc_compared_line("achc-run", 2, ", 1 marked ghc: skip, 3 .chs"),
            "[achc-run] compared 2 with GHC, 1 marked ghc: skip, 3 .chs\n"
        );
        // Usable, unfiltered, nothing compared: the suite fails.
        assert!(ghc_compared_nothing(true, false, 0));
        assert!(!ghc_compared_nothing(true, false, 1));
        assert!(!ghc_compared_nothing(true, true, 0));
        assert!(!ghc_compared_nothing(false, false, 0));
    }

    #[test]
    fn ghc_probe_lines_end_in_a_newline_and_say_why() {
        let ok = Ok(("ghc".to_string(), "9.4.7".to_string()));
        assert_eq!(
            ghc_probe_line("achc-diff", &ok),
            "[achc-diff] GHC comparisons with ghc 9.4.7\n"
        );
        let no = Err("CIRKA_GHC is empty".to_string());
        assert_eq!(
            ghc_probe_line("achc-diff", &no),
            "[achc-diff] skipped the GHC comparisons: CIRKA_GHC is empty\n"
        );
    }

    #[test]
    fn thread_cpu_time_reads_the_stat_line() {
        // pid (comm with spaces) state ppid pgrp session tty tpgid flags
        // minflt cminflt majflt cmajflt utime stime ...
        let stat = "123 (a) b (c) S 1 2 3 4 5 6 7 8 9 10 250 37 0 0 20 0 1 0";
        assert_eq!(
            stat_cpu_time(stat),
            Some(std::time::Duration::from_millis(2870))
        );
        assert_eq!(stat_cpu_time("123 (x"), None);
        // The time of this thread grows with work, and is there.
        let t0 = thread_cpu_time().unwrap();
        let mut x = 0u64;
        while thread_cpu_time().unwrap() < t0 + std::time::Duration::from_millis(30) {
            x = x.wrapping_add(fnv64(&x.to_le_bytes()));
        }
        assert!(x != 1);
    }

    /// A background job started by a test, killed when the guard drops, so
    /// that a failing assertion does not leave it running.
    #[cfg(target_os = "linux")]
    struct Job(String);

    #[cfg(target_os = "linux")]
    impl Job {
        /// The first line of `text` that is only digits is the pid.
        fn find(text: &str) -> Job {
            let pid = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or_else(|| panic!("no pid in {text:?}"));
            Job(pid.to_string())
        }

        /// The job is gone, or a zombie not yet reaped by its new parent.
        fn gone(&self) -> bool {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(50));
                match std::fs::read_to_string(format!("/proc/{}/stat", self.0)) {
                    Ok(s) => s
                        .rsplit(')')
                        .next()
                        .unwrap_or("")
                        .trim_start()
                        .starts_with('Z'),
                    Err(_) => true,
                }
            })
        }
    }

    #[cfg(target_os = "linux")]
    impl Drop for Job {
        fn drop(&mut self) {
            let _ = Command::new("kill")
                .args(["-KILL", &self.0])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    /// BUG-0215: a background job that holds the pipes does not make the
    /// runner wait for it; the runner reports it and kills it.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_background_job_holding_the_pipes_is_bounded_and_killed() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo marker-7f3a; sleep 1000 & echo $!"]);
        let result = run_with_stdin_timeout(cmd, None, Duration::from_secs(60));
        let text = match &result {
            Ok(o) => o.stdout.clone(),
            Err(e) => e.to_string(),
        };
        let job = Job::find(&text);
        let e = result.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::ResourceBusy, "{e}");
        let msg = e.to_string();
        assert!(msg.contains("still holds its output"), "{msg}");
        assert!(msg.contains("marker-7f3a"), "what was read is shown: {msg}");
        assert!(
            start.elapsed() < Duration::from_secs(40),
            "{:?}",
            start.elapsed()
        );
        assert!(job.gone(), "the background job {} is still running", job.0);
    }

    /// A job that closed its pipes does not fail the run, but is killed too.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_quiet_background_job_is_killed_without_an_error() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 1000 >/dev/null 2>&1 & echo $!; echo ok"]);
        let out = run_with_stdin_timeout(cmd, None, Duration::from_secs(60)).unwrap();
        let job = Job::find(&out.stdout);
        assert!(out.stdout.ends_with("ok\n"), "{:?}", out.stdout);
        assert_eq!(out.code, 0);
        assert!(job.gone(), "the quiet job {} is still running", job.0);
    }

    #[test]
    fn header_parsing() {
        let h = Header::parse(
            "-- flags: -O2 --ownership=strict\n-- runtime-env: CIRKA_STACK_SIZE=64M\n-- expect-leak: 1\nmodule Main where\n-- flags: ignored\n",
        );
        assert_eq!(h.flags(), vec!["-O2", "--ownership=strict"]);
        assert_eq!(h.get("expect-leak"), Some("1"));
        assert_eq!(
            h.runtime_env(),
            vec![("CIRKA_STACK_SIZE".into(), "64M".into())]
        );
        assert_eq!(h.entries.len(), 3);
        let h =
            Header::parse("{-# LANGUAGE LinearTypes #-}\n-- max-allocs: 3\nmodule Main where\n");
        assert_eq!(h.get("max-allocs"), Some("3"));
        let h = Header::parse("// skip-backend: llvm\nfn main() {}");
        assert_eq!(h.get("skip-backend"), Some("llvm"));
    }

    #[test]
    fn expect_pass_fail_bless() {
        let dir = std::env::temp_dir().join(format!("cirka-testkit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("a.stdout");
        // missing file + empty output = ok
        assert!(check_expect_with(&p, "", false).is_ok());
        // missing file + output = fail
        assert!(check_expect_with(&p, "hi\n", false).is_err());
        // bless writes
        assert!(check_expect_with(&p, "hi\n", true).is_ok());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "hi\n");
        assert!(check_expect_with(&p, "hi\n", false).is_ok());
        let e = check_expect_with(&p, "ho\n", false).unwrap_err();
        assert!(e.contains("-hi") && e.contains("+ho"), "{e}");
        // bless with empty output removes the file
        assert!(check_expect_with(&p, "", true).is_ok());
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_os_expectation_files() {
        let dir = std::env::temp_dir().join(format!("cirka-testkit-os-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.cirka");
        std::fs::write(dir.join("a.stdout"), "linux\n").unwrap();
        std::fs::write(dir.join("a.macos.stdout"), "macos\n").unwrap();
        assert_eq!(
            os_expect_file(&src, "linux", "stdout"),
            dir.join("a.stdout")
        );
        assert_eq!(
            os_expect_file(&src, "macos", "stdout"),
            dir.join("a.macos.stdout")
        );
        // No Windows file: the common one.
        assert_eq!(
            os_expect_file(&src, "windows", "stdout"),
            dir.join("a.stdout")
        );
        assert_eq!(
            os_expect_file(&src, "macos", "exitcode"),
            dir.join("a.exitcode")
        );
        // Linux never reads another OS's file, even one named after it.
        std::fs::write(dir.join("a.linux.stdout"), "x\n").unwrap();
        assert_eq!(
            os_expect_file(&src, "linux", "stdout"),
            dir.join("a.stdout")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parallel_runner_reports() {
        let cases: Vec<Case> = (0..20)
            .map(|i| Case {
                path: PathBuf::from(format!("{i}.t")),
                name: format!("c{i:02}"),
                header: Header::default(),
            })
            .collect();
        let rep = run_cases(&cases, |c| match c.name.as_str() {
            "c03" => Outcome::Fail("bad".into()),
            "c05" => Outcome::Skip("no ghc".into()),
            "c07" => panic!("boom"),
            _ => Outcome::Pass,
        });
        assert_eq!(rep.passed.len(), 17);
        assert_eq!(rep.failed.len(), 2);
        assert_eq!(rep.failed[0].0, "c03");
        assert!(rep.failed[1].1.contains("boom"));
        assert_eq!(rep.skipped.len(), 1);
    }

    #[test]
    fn diff_and_cache_encoding() {
        let d = line_diff("a\nb\nc\n", "a\nx\nc\n");
        assert_eq!(d, "+x\n-b\n");
        let r = RunOutput {
            stdout: "1\n2\n".into(),
            stderr: "err\n".into(),
            code: 3,
        };
        assert_eq!(decode_cached(&encode_cached(&r)), Some(r));
    }

    #[test]
    fn dotenv() {
        let v = parse_dotenv("# c\nA=1\nexport B=\"x y\"\n\nC=\n");
        assert_eq!(
            v,
            vec![
                ("A".into(), "1".into()),
                ("B".into(), "x y".into()),
                ("C".into(), "".into())
            ]
        );
    }

    #[test]
    fn discover_files() {
        let dir = std::env::temp_dir().join(format!("cirka-testkit-d-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("b.mir"), "// flags: -O1\n").unwrap();
        std::fs::write(dir.join("sub/a.mir"), "").unwrap();
        std::fs::write(dir.join("c.txt"), "").unwrap();
        let cs = discover(&dir, &["mir"]);
        let names: Vec<_> = cs.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["b", "sub/a"]);
        assert_eq!(cs[0].header.flags(), vec!["-O1"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn write_fd1(text: &str) {
        use std::io::Write;
        let mut out = std::io::stdout();
        out.write_all(text.as_bytes()).unwrap();
        out.flush().unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn capture_finds_validation_lines() {
        let fake = "Validation Error: [ VUID-fake-00000 ] test";
        let (v, bytes) = capture_stdout_fd(|| {
            write_fd1(&format!("{fake}\n"));
            write_fd1("an ordinary line\n");
            7
        });
        assert_eq!(v, 7);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains(fake) && text.contains("an ordinary line\n"));
        // Other threads (the harness) may have written lines meanwhile.
        assert_eq!(validation_errors(&bytes), vec![fake.to_string()]);
        assert!(validation_errors(b"nothing to see\nVUIDs\n").is_empty());
        assert_eq!(
            validation_errors(b"x\nVUID-a\ny\n"),
            vec!["VUID-a".to_string()]
        );
    }

    #[test]
    #[cfg(unix)]
    fn capture_restores_fd1_after_a_panic() {
        let r = std::panic::catch_unwind(|| {
            capture_stdout_fd(|| {
                write_fd1("written before the panic\n");
                panic!("inside the capture");
            })
        });
        assert!(r.is_err());
        let ((), bytes) = capture_stdout_fd(|| write_fd1("written after\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("written after\n"));
        assert!(!text.contains("written before the panic"));
    }
}
