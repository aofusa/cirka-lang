//! The library of the selfhost compiler (FEAT-0314, docs/design/17-selfhost.md
//! §2): `selfhost/lib/Prelude.names` is the list of the real Prelude's public
//! names, and the modules of `selfhost/lib/` only define names that the real
//! library defines too. The MIR inputs of the code generator's cases
//! (FEAT-0317) agree with the Rust MIR tools.
//!
//! The oracle of the lowering to MIR (FEAT-0316, 17-selfhost.md §5, §10.1):
//! each program of `selfhost/tests/run/` runs on Stage 0 (`cirka run`) and,
//! lowered by the selfhost compiler (`cirkas emit-mir`), on the MIR
//! interpreter of `cirka-mir`; both must give the expected output.

use cirka_diagnostics::FileId;
use cirka_testkit::{RunOutput, repo_root};
use cirkalang_syntax::ast::{DeclKind, Module};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// The public names a module defines: functions, primitives, types,
/// constructors, traits and their methods.
fn public_names(m: &Module) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for d in &m.decls {
        if d.private {
            continue;
        }
        match &d.kind {
            DeclKind::Sig { names, .. } => {
                out.extend(names.iter().map(|(n, _)| n.clone()));
            }
            DeclKind::Prim { name, .. } => {
                out.insert(name.clone());
            }
            DeclKind::Data(data) => {
                out.insert(data.name.clone());
                out.extend(
                    data.cons
                        .iter()
                        .filter(|c| !c.private)
                        .map(|c| c.name.clone()),
                );
            }
            DeclKind::Trait(t) => {
                out.insert(t.name.clone());
                for item in &t.items {
                    if let DeclKind::Sig { names, .. } = &item.kind {
                        out.extend(names.iter().map(|(n, _)| n.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Parses the v2 module at `path`; any syntax error fails the test.
fn parse(path: &Path) -> Module {
    let src = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (m, errs) = cirkalang_syntax::parse_v2(FileId(0), &src);
    let messages: Vec<&str> = errs.iter().map(|d| d.message.as_str()).collect();
    assert!(
        errs.is_empty(),
        "{} has syntax errors: {messages:?}",
        path.display()
    );
    m
}

#[test]
fn prelude_names_is_the_list_of_the_real_prelude() {
    let root = repo_root();
    let real = public_names(&parse(&root.join("lib/cirkalang/core/Prelude.cirka")));
    let file = root.join("selfhost/lib/Prelude.names");
    let text = std::fs::read_to_string(&file).unwrap();
    let listed: Vec<&str> = text.lines().collect();
    let listed_set: BTreeSet<String> = listed.iter().map(|s| s.to_string()).collect();
    let missing: Vec<&String> = real.difference(&listed_set).collect();
    let gone: Vec<&String> = listed_set.difference(&real).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "selfhost/lib/Prelude.names is out of date with lib/cirkalang/core/Prelude.cirka: \
         names to add: {missing:?}; names to remove: {gone:?}"
    );
    // One name per line, in the order of the bytes, each once, so that a
    // change of the Prelude is a small diff.
    let ordered: Vec<&str> = real.iter().map(String::as_str).collect();
    assert_eq!(
        listed, ordered,
        "Prelude.names must be sorted, without duplicates"
    );
}

/// The `.cirka` files under `dir`, in sorted order.
fn cirka_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            cirka_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "cirka") {
            out.push(p);
        }
    }
}

/// The module of the real library that `lib/<rel>` is the subset of.
fn real_counterpart(rel: &Path) -> PathBuf {
    let root = repo_root().join("lib/cirkalang");
    if rel.starts_with("Std") {
        root.join("std").join(rel)
    } else {
        root.join("core").join(rel)
    }
}

#[test]
fn selfhost_library_reads_with_the_real_parser_and_defines_real_names() {
    let lib = repo_root().join("selfhost/lib");
    let mut files = Vec::new();
    cirka_files(&lib, &mut files);
    assert!(
        files.len() >= 6,
        "the library of the selfhost compiler is missing: {files:?}"
    );
    for file in files {
        let rel = file.strip_prefix(&lib).unwrap();
        let ours = public_names(&parse(&file));
        let real = public_names(&parse(&real_counterpart(rel)));
        let extra: Vec<&String> = ours.difference(&real).collect();
        assert!(
            extra.is_empty(),
            "{} defines public names that the real module does not: {extra:?}",
            rel.display()
        );
    }
}

/// The oracle of the code generator's cases (FEAT-0317, 17-selfhost.md §5):
/// every hand-written MIR input that a `codegen_*` case runs passes the Rust
/// ownership verifier (`cirka-mir check`), and the Rust interpreter
/// (`cirka-mir interp`) prints the case's expected standard output, ends
/// with its exit code and, when it returns, leaks nothing. So the inputs and
/// the expectations are right independently of the selfhost compiler.
#[test]
fn codegen_cases_agree_with_the_rust_mir_tools() {
    let project = repo_root().join("selfhost");
    let project_text = project.to_str().unwrap().to_string();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(project.join("tests/cases"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|x| x == "args")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("codegen_"))
        })
        .collect();
    cases.sort();
    let mut checked = 0;
    for case in &cases {
        let text = std::fs::read_to_string(case).unwrap();
        let args: Vec<&str> = text.lines().collect();
        if args.first() != Some(&"run") {
            continue;
        }
        let none: &[&str] = &[];
        let (options, program_args) = match args.iter().position(|a| *a == "--") {
            Some(i) => (&args[..i], &args[i + 1..]),
            None => (&args[..], none),
        };
        // Only the cases that run their program; a usage error such as a
        // missing `--runtime-dir` stops before it.
        if !options.contains(&"--runtime-dir") {
            continue;
        }
        // The input is the last option: a path under `${PROJECT}`, or a
        // relative one into the case's `.setup` directory (the working
        // directory of the run).
        let Some(input) = options.last() else {
            panic!("{}: no input", case.display());
        };
        let input = input.replace("${PROJECT}", &project_text);
        let path = if Path::new(&input).is_absolute() {
            PathBuf::from(&input)
        } else {
            case.with_extension("setup").join(&input)
        };
        let src =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let m = cirka_mir::parse(FileId(0), &src)
            .unwrap_or_else(|d| panic!("{}: {}", path.display(), d.message));
        let errs = cirka_mir::verify::verify_module(&m);
        let messages: Vec<&str> = errs.iter().map(|d| d.message.as_str()).collect();
        assert!(
            errs.is_empty(),
            "{} fails `cirka-mir check`: {messages:?}",
            path.display()
        );
        let r = cirka_mir::interp::run_with_args(&m, program_args, b"", u64::MAX)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let expected = |ext: &str| std::fs::read_to_string(case.with_extension(ext)).ok();
        assert_eq!(
            r.stdout,
            expected("stdout").unwrap_or_default(),
            "{}: the standard output of `cirka-mir interp`",
            path.display()
        );
        let code: i32 = expected("exitcode")
            .map(|c| c.trim().parse().unwrap())
            .unwrap_or(0);
        assert_eq!(
            r.exit_code,
            code,
            "{}: the exit code of `cirka-mir interp`",
            path.display()
        );
        assert!(
            !r.orderly || r.leaked == 0,
            "{}: `cirka-mir interp` leaked {} objects",
            path.display(),
            r.leaked
        );
        checked += 1;
    }
    assert!(checked >= 6, "only {checked} codegen cases were checked");
}

/// The `run` cases (with `--runtime-dir`) whose names start with `prefix`:
/// for each, the `.args` file, the `.mir` input (with `${PROJECT}`
/// replaced) and the program's arguments (after `--`).
fn mir_run_cases(prefix: &str) -> Vec<(PathBuf, PathBuf, Vec<String>)> {
    let project = repo_root().join("selfhost");
    let project_text = project.to_str().unwrap().to_string();
    let mut cases: Vec<PathBuf> = std::fs::read_dir(project.join("tests/cases"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension().is_some_and(|x| x == "args")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(prefix))
        })
        .collect();
    cases.sort();
    let mut out = Vec::new();
    for case in cases {
        let text = std::fs::read_to_string(&case).unwrap();
        let args: Vec<&str> = text.lines().collect();
        // A usage-error case (no `--runtime-dir`) runs no program.
        if args.first() != Some(&"run") || !args.contains(&"--runtime-dir") {
            continue;
        }
        let (options, program_args) = match args.iter().position(|a| *a == "--") {
            Some(i) => (&args[..i], &args[i + 1..]),
            None => (&args[..], &[][..]),
        };
        let Some(input) = options.iter().find(|a| a.ends_with(".mir")) else {
            panic!("{}: no `.mir` input", case.display());
        };
        let path = PathBuf::from(input.replace("${PROJECT}", &project_text));
        let program_args = program_args.iter().map(|a| a.to_string()).collect();
        out.push((case, path, program_args));
    }
    out
}

/// Runs `m` on the Rust interpreter and checks the standard output and the
/// exit code that the case `case` expects and, with `leaks_checked`, that no
/// object is alive at the end. The interpreter counts the live objects also
/// when the program ends in `panic`. Both Perceus drop everything the
/// panicking function owns before its `panic`, so a case whose `panic` is in
/// `main` is checked for leaks too; a `panic` in a callee would leave its
/// callers' owned values alive, so such a case must not check leaks. `what` names
/// the MIR in the messages.
fn interp_agrees(
    m: &cirka_mir::Module,
    case: &Path,
    args: &[String],
    what: &str,
    leaks_checked: bool,
) {
    let r = cirka_mir::interp::run_with_args(m, args, b"", u64::MAX)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let expected = |ext: &str| std::fs::read_to_string(case.with_extension(ext)).ok();
    assert_eq!(
        r.stdout,
        expected("stdout").unwrap_or_default(),
        "{what}: the standard output of `cirka-mir interp`"
    );
    let code: i32 = expected("exitcode")
        .map(|c| c.trim().parse().unwrap())
        .unwrap_or(0);
    assert_eq!(
        r.exit_code, code,
        "{what}: the exit code of `cirka-mir interp`"
    );
    assert!(
        !leaks_checked || r.leaked == 0,
        "{what}: `cirka-mir interp` leaked {} objects",
        r.leaked
    );
}

/// How long one command of the oracle may run.
const COMMAND_LIMIT: Duration = Duration::from_secs(600);

/// How long Stage 0 may take to build the selfhost (Stage 1), the largest
/// program the tests build. BUG-0281: it took 460 to 500 s at -O2 before the
/// MIR verifier became about linear (ADR-355, 356) and case-of-case stopped
/// copying chains of tests (ADR-358 to 360); since then about 70 s with the
/// release build and 85 to 100 s in CI's `apps` shard. If it is reached,
/// look for the slow step (a pass whose work grows faster than the program)
/// instead of raising it.
const STAGE1_BUILD_LIMIT: Duration = Duration::from_secs(300);

/// `cirka build` of the selfhost compiler: the executable `cirkas`. It is
/// built once per test binary, since the tests run in parallel and share
/// the executable. A failed build is kept too, so that it is reported
/// once, not built again by each test.
fn build_selfhost() -> PathBuf {
    static CIRKAS: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    CIRKAS
        .get_or_init(build_selfhost_once)
        .clone()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn build_selfhost_once() -> Result<PathBuf, String> {
    cirka_driver::native::ensure_runtime_built()?;
    let (_, cirka) = cirka_integration::cli_bins();
    let out = cirka_testkit::work_dir("selfhost", "build");
    let exe = out.join("cirkas");
    let _ = std::fs::remove_file(&exe);
    let opt = stage1_opt()?;
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .arg("build")
        .arg(&opt)
        .arg("--runtime=release")
        .arg(format!("--build-dir={}", out.join("obj").display()))
        .arg("-o")
        .arg(&exe)
        .arg(repo_root().join("selfhost"));
    let r = cirka_testkit::run_with_stdin_timeout(cmd, None, STAGE1_BUILD_LIMIT).map_err(|e| {
        format!(
            "cirka build {opt} selfhost: {e} (the bound is {} s, BUG-0281)",
            STAGE1_BUILD_LIMIT.as_secs()
        )
    })?;
    if r.code != 0 || !exe.is_file() {
        return Err(format!(
            "cirka build {opt} selfhost exited with {}:\n{}{}",
            r.code, r.stdout, r.stderr
        ));
    }
    Ok(exe)
}

/// Stage 0's optimization level for Stage 1 (ADR-349): `CIRKA_STAGE1_OPT`,
/// one of -O0 to -O3, else -O2. -O0 is the way around a Stage 0 whose -O2
/// is slow on the selfhost (BUG-0255); bootstrap/build.sh reads the same
/// variable.
fn stage1_opt() -> Result<String, String> {
    match std::env::var("CIRKA_STAGE1_OPT") {
        Ok(v) if !v.is_empty() => {
            if matches!(v.as_str(), "-O0" | "-O1" | "-O2" | "-O3") {
                Ok(v)
            } else {
                Err(format!("CIRKA_STAGE1_OPT={v}: one of -O0, -O1, -O2, -O3"))
            }
        }
        _ => Ok("-O2".to_string()),
    }
}

/// The oracle of the selfhost's Perceus (FEAT-0316, 17-selfhost.md §6):
/// for every MIR input without `dup`/`drop` that a `perceus_*` case runs,
/// (a) the Rust pipeline (`cirka-mir`'s Perceus, then its interpreter)
/// prints the case's expected standard output, so the expectations are
/// right independently of the selfhost compiler; (b) the MIR that the
/// selfhost prints after its own Perceus (`emit-mir --mir --perceus`)
/// passes the Rust ownership verifier, and the Rust interpreter runs it
/// with the same output and no leak. So the selfhost's Perceus is checked
/// independently of its own checker.
#[test]
fn perceus_cases_agree_with_the_rust_mir_tools() {
    let cases = mir_run_cases("perceus_");
    assert!(
        cases.len() >= 9,
        "only {} perceus run cases were found",
        cases.len()
    );
    let cirkas = build_selfhost();
    for (case, path, args) in &cases {
        let src =
            std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        // (a) The Rust pipeline.
        let mut m = cirka_mir::parse(FileId(0), &src)
            .unwrap_or_else(|d| panic!("{}: {}", path.display(), d.message));
        cirka_mir::perceus::run(&mut m);
        let what = format!("{} after the Rust Perceus", path.display());
        interp_agrees(&m, case, args, &what, true);
        // (b) The selfhost's Perceus.
        let r = std::process::Command::new(&cirkas)
            .args(["emit-mir", "--mir", "--perceus"])
            .arg(path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&r.stdout).into_owned();
        assert!(
            r.status.success(),
            "cirkas emit-mir --mir --perceus {} failed:\n{}",
            path.display(),
            String::from_utf8_lossy(&r.stderr)
        );
        let what = format!("{} after the selfhost's Perceus", path.display());
        let m = cirka_mir::parse(FileId(0), &stdout)
            .unwrap_or_else(|d| panic!("{what}: {}\n{stdout}", d.message));
        let errs = cirka_mir::verify::verify_module(&m);
        let messages: Vec<&str> = errs.iter().map(|d| d.message.as_str()).collect();
        assert!(
            errs.is_empty(),
            "{what} fails `cirka-mir check`: {messages:?}\n{stdout}"
        );
        interp_agrees(&m, case, args, &what, true);
    }
}

/// The file next to `src` with the extension `ext`, if there is one.
fn sibling(src: &Path, ext: &str) -> Result<Option<Vec<u8>>, String> {
    let path = src.with_extension(ext);
    match std::fs::read(&path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// What a program of the common tests is given and must give.
struct Expected {
    stdin: Vec<u8>,
    args: Vec<String>,
    stdout: String,
    code: i32,
}

fn expected_of(src: &Path) -> Result<Expected, String> {
    let text = |b: Option<Vec<u8>>| String::from_utf8_lossy(&b.unwrap_or_default()).into_owned();
    let code = text(sibling(src, "exitcode")?);
    let code = if code.trim().is_empty() {
        0
    } else {
        code.trim()
            .parse()
            .map_err(|e| format!("bad .exitcode `{}`: {e}", code.trim()))?
    };
    Ok(Expected {
        stdin: sibling(src, "stdin")?.unwrap_or_default(),
        args: text(sibling(src, "args")?)
            .lines()
            .map(str::to_string)
            .collect(),
        stdout: text(sibling(src, "stdout")?),
        code,
    })
}

/// Stage 0: `cirka run --runtime=debug` with the leak check. With
/// `CIRKA_BLESS=1` its output becomes the expected one.
fn run_stage0(src: &Path, exp: &mut Expected) -> Result<(), String> {
    let (_, cirka) = cirka_integration::cli_bins();
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .env("CIRKA_LEAK_CHECK", "1")
        .env("NO_COLOR", "1")
        .arg("run")
        .arg("--runtime=debug")
        .arg(src)
        .arg("--")
        .args(&exp.args);
    let r = cirka_testkit::run_with_stdin_timeout(cmd, Some(&exp.stdin), COMMAND_LIMIT)
        .map_err(|e| format!("cannot run cirka: {e}"))?;
    if r.stderr.contains("objects leaked") || r.stderr.contains("caf_held mismatch") {
        return Err(format!("Stage 0 leaks:\n{}", r.stderr));
    }
    if cirka_testkit::bless() {
        std::fs::write(src.with_extension("stdout"), &r.stdout).unwrap();
        let code = src.with_extension("exitcode");
        if r.code == 0 {
            let _ = std::fs::remove_file(&code);
        } else {
            std::fs::write(&code, format!("{}\n", r.code)).unwrap();
        }
        exp.stdout = r.stdout;
        exp.code = r.code;
        return Ok(());
    }
    if r.stdout != exp.stdout || r.code != exp.code {
        return Err(format!(
            "Stage 0 exited with {} (expected {}):\n{}\nstderr:\n{}",
            r.code,
            exp.code,
            cirka_testkit::line_diff(&exp.stdout, &r.stdout),
            r.stderr
        ));
    }
    Ok(())
}

/// The selfhost compiler: `cirkas emit-mir`, then the MIR with Perceus,
/// checked by the ownership verifier and run by the reference interpreter
/// (which counts the leaks).
fn run_selfhost_mir(cirkas: &Path, src: &Path, exp: &Expected) -> Result<(), String> {
    let mut cmd = Command::new(cirkas);
    cmd.current_dir(repo_root())
        .arg("emit-mir")
        .arg("--lib")
        .arg(repo_root().join("selfhost/lib"))
        .arg(src);
    let r = cirka_testkit::run_with_stdin_timeout(cmd, None, COMMAND_LIMIT)
        .map_err(|e| format!("cannot run cirkas: {e}"))?;
    if r.code != 0 {
        return Err(format!(
            "cirkas emit-mir exited with {}:\n{}",
            r.code, r.stderr
        ));
    }
    let mut m = cirka_mir::parse(FileId(0), &r.stdout).map_err(|d| {
        format!(
            "cirka-mir cannot read the MIR of cirkas: {}\n{}",
            d.message,
            numbered(&r.stdout)
        )
    })?;
    cirka_mir::perceus::run(&mut m);
    let errs = cirka_mir::verify::verify_module(&m);
    if !errs.is_empty() {
        let msgs: Vec<&str> = errs.iter().map(|d| d.message.as_str()).collect();
        return Err(format!("the MIR of cirkas does not verify: {msgs:?}"));
    }
    let run = cirka_mir::execute(
        &m,
        cirka_mir::RunMode::Safe,
        exp.args.as_slice(),
        cirka_mir::Io::Captured(&exp.stdin),
        u64::MAX,
    )
    .map_err(|e| format!("the MIR of cirkas failed to run: {e}"))?;
    if run.stdout != exp.stdout || run.exit_code != exp.code {
        return Err(format!(
            "the MIR of cirkas exited with {} (expected {}):\n{}\nstderr:\n{}",
            run.exit_code,
            exp.code,
            cirka_testkit::line_diff(&exp.stdout, &run.stdout),
            run.stderr
        ));
    }
    // Also after `exit`: the selfhost's `main` calls it once, as its last
    // action, after everything else is dropped (17-selfhost.md §4.2,
    // ADR-336), so nothing is alive then but statics. (A program that
    // stops with `panic` would leak its live values; the common tests have
    // none.)
    if run.leaked != 0 {
        return Err(format!("the MIR of cirkas leaks {} objects", run.leaked));
    }
    Ok(())
}

/// `cirkas emit-mir` of the selfhost compiler itself, read by `cirka-mir`
/// and checked by its Perceus and ownership verifier (Stage 0's tools).
fn check_selfhost_own_mir(cirkas: &Path) -> Result<(), String> {
    let out = cirka_testkit::work_dir("selfhost", "own-mir").join("self.mir");
    let _ = std::fs::remove_file(&out);
    let mut cmd = Command::new(cirkas);
    cmd.current_dir(repo_root())
        .arg("emit-mir")
        .arg("--lib")
        .arg(repo_root().join("selfhost/lib"))
        .arg("-o")
        .arg(&out)
        .arg(repo_root().join("selfhost"));
    let r = cirka_testkit::run_with_stdin_timeout(cmd, None, COMMAND_LIMIT)
        .map_err(|e| format!("cannot run cirkas: {e}"))?;
    if r.code != 0 || !r.stdout.is_empty() {
        return Err(format!(
            "cirkas emit-mir of itself exited with {}:\n{}{}",
            r.code, r.stdout, r.stderr
        ));
    }
    let text =
        std::fs::read_to_string(&out).map_err(|e| format!("cannot read {}: {e}", out.display()))?;
    let mut m = cirka_mir::parse(FileId(0), &text).map_err(|d| {
        format!(
            "cirka-mir cannot read the selfhost's own MIR ({}): {}",
            out.display(),
            d.message
        )
    })?;
    cirka_mir::perceus::run(&mut m);
    let errs = cirka_mir::verify::verify_module(&m);
    if !errs.is_empty() {
        let msgs: Vec<&str> = errs.iter().take(20).map(|d| d.message.as_str()).collect();
        return Err(format!(
            "the selfhost's own MIR does not verify ({} errors): {msgs:?}",
            errs.len()
        ));
    }
    Ok(())
}

/// The text with line numbers, for a message about a line of it.
fn numbered(text: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(i, l)| format!("{:5} {l}\n", i + 1))
        .collect()
}

/// The common tests (17-selfhost.md §10.1): Stage 0 and the MIR of the
/// selfhost compiler give the expected output of each program, without
/// leaks; and the selfhost's own MIR passes Stage 0's Perceus and verifier.
#[test]
fn selfhost_mir_runs_the_common_tests_as_stage0() {
    cirka_testkit::init();
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the selfhost compiler is built and run on Linux only");
        return;
    }
    cirka_driver::native::ensure_runtime_built().unwrap();
    let cirkas = build_selfhost();
    let dir = repo_root().join("selfhost/tests/run");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cirka"))
        .collect();
    programs.sort();
    assert!(
        programs.len() >= 15,
        "the common tests are missing: {programs:?}"
    );
    let mut failures = Vec::new();
    for src in &programs {
        let name = src.file_stem().unwrap().to_string_lossy().into_owned();
        let r = expected_of(src).and_then(|mut exp| {
            run_stage0(src, &mut exp)?;
            run_selfhost_mir(&cirkas, src, &exp)
        });
        if let Err(e) = r {
            failures.push(format!("{name}: {e}"));
        }
    }
    if let Err(e) = check_selfhost_own_mir(&cirkas) {
        failures.push(format!("the selfhost itself: {e}"));
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

// ---------------------------------------------------------------------
// Stage 1 and Stage 2 (FEAT-0317, 17-selfhost.md §10)
// ---------------------------------------------------------------------

/// The runtime libraries in the layout of `cirkas --runtime-dir` (ADR-332):
/// `CIRKA_RUNTIME_DIR`, else a directory of copies of the libraries that
/// Stage 0 finds (the release one at the top, the debug one in `debug/`).
fn runtime_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        cirka_driver::native::ensure_runtime_built().unwrap();
        let cfg = cirka_driver::Config::from_env();
        if let Some(d) = &cfg.runtime_dir {
            return std::fs::canonicalize(d).unwrap();
        }
        use cirka_driver::native::{RuntimeKind, find_runtime};
        let dir = cirka_testkit::work_dir("selfhost", "runtime");
        std::fs::create_dir_all(dir.join("debug")).unwrap();
        for (kind, to) in [
            (RuntimeKind::Release, dir.join("libcirka_rt.a")),
            (RuntimeKind::Debug, dir.join("debug/libcirka_rt.a")),
        ] {
            let from = find_runtime(&cfg, kind).unwrap();
            std::fs::copy(&from, &to).unwrap_or_else(|e| {
                panic!("cannot copy {} to {}: {e}", from.display(), to.display())
            });
        }
        dir
    })
    .clone()
}

/// The clang that `cirkas` links with: Stage 0's (`CIRKA_CLANG`, else its
/// default), as a path found through `PATH` (as the cases' `${CLANG}`).
fn clang() -> String {
    let name = cirka_driver::Config::from_env().clang;
    if name.contains('/') {
        return name;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join(&name))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or(name)
}

/// The programs of the common tests, `selfhost/tests/run/*.cirka`.
fn common_programs() -> Vec<PathBuf> {
    let dir = repo_root().join("selfhost/tests/run");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cirka"))
        .collect();
    programs.sort();
    assert!(
        programs.len() >= 15,
        "the common tests are missing: {programs:?}"
    );
    programs
}

/// `cirkas run --runtime=debug` of the program `src` with the leak check,
/// the executable in `build_dir`: what it printed and returned, or an error
/// when it could not run or leaked.
fn cirkas_run(
    cirkas: &Path,
    src: &Path,
    exp: &Expected,
    build_dir: &Path,
    limit: Duration,
) -> Result<RunOutput, String> {
    std::fs::create_dir_all(build_dir)
        .map_err(|e| format!("cannot create {}: {e}", build_dir.display()))?;
    let mut cmd = Command::new(cirkas);
    cmd.current_dir(repo_root())
        .env("CIRKA_LEAK_CHECK", "1")
        .arg("run")
        .arg("--lib")
        .arg(repo_root().join("selfhost/lib"))
        .arg("--runtime-dir")
        .arg(runtime_dir())
        .arg("--runtime=debug")
        .arg("--clang")
        .arg(clang())
        .arg("--build-dir")
        .arg(build_dir)
        .arg(src)
        .arg("--")
        .args(&exp.args);
    let r = cirka_testkit::run_group_with_timeout(cmd, Some(&exp.stdin), limit)
        .map_err(|e| format!("cannot run {}: {e}", cirkas.display()))?;
    if r.stderr.contains("objects leaked") || r.stderr.contains("caf_held mismatch") {
        return Err(format!("the program leaks:\n{}", r.stderr));
    }
    Ok(r)
}

/// Stage 0's own native build and run of `src` (17-selfhost.md §10.1):
/// `cirka run --runtime=debug` with the leak check, the executable in
/// `build_dir` (not the shared `_build/<name>`, which another test may be
/// writing).
fn cirka_run(
    src: &Path,
    exp: &Expected,
    build_dir: &Path,
    limit: Duration,
) -> Result<RunOutput, String> {
    std::fs::create_dir_all(build_dir)
        .map_err(|e| format!("cannot create {}: {e}", build_dir.display()))?;
    let (_, cirka) = cirka_integration::cli_bins();
    let mut cmd = Command::new(cirka);
    cmd.current_dir(repo_root())
        .env("CIRKA_LEAK_CHECK", "1")
        .env("NO_COLOR", "1")
        .arg("run")
        .arg("--runtime=debug")
        .arg(format!("--build-dir={}", build_dir.display()))
        .arg(src)
        .arg("--")
        .args(&exp.args);
    let r = cirka_testkit::run_group_with_timeout(cmd, Some(&exp.stdin), limit)
        .map_err(|e| format!("cannot run cirka: {e}"))?;
    if r.stderr.contains("objects leaked") || r.stderr.contains("caf_held mismatch") {
        return Err(format!("Stage 0's program leaks:\n{}", r.stderr));
    }
    Ok(r)
}

/// The run `r` printed the standard output and returned the exit code that
/// `exp` says.
fn check_expected(r: &RunOutput, exp: &Expected) -> Result<(), String> {
    if r.stdout != exp.stdout || r.code != exp.code {
        return Err(format!(
            "exited with {} (expected {}):\n{}\nstderr:\n{}",
            r.code,
            exp.code,
            cirka_testkit::line_diff(&exp.stdout, &r.stdout),
            r.stderr
        ));
    }
    Ok(())
}

/// Stage 0 and Stage 1 agree on a program: the same standard output and the
/// same exit code.
fn same_run(stage0: &RunOutput, stage1: &RunOutput) -> Result<(), String> {
    if stage0.stdout == stage1.stdout && stage0.code == stage1.code {
        return Ok(());
    }
    Err(format!(
        "Stage 0 exited with {} and Stage 1 with {}; the standard output of Stage 0 (-) and Stage 1 (+):\n{}",
        stage0.code,
        stage1.code,
        cirka_testkit::line_diff(&stage0.stdout, &stage1.stdout)
    ))
}

/// `cirkas run --runtime=debug` of the program `src` with the leak check:
/// the standard output and the exit code that `exp` says, and no leak.
/// The executable goes to `build_dir`.
fn run_native(
    cirkas: &Path,
    src: &Path,
    exp: &Expected,
    build_dir: &Path,
    limit: Duration,
) -> Result<(), String> {
    let r = cirkas_run(cirkas, src, exp, build_dir, limit)?;
    check_expected(&r, exp)
}

/// Runs every program of the common tests with `cirkas` (`stage` names it
/// in the work directory); the result is the failures.
fn run_common_tests(cirkas: &Path, stage: &str, deadline: Instant) -> Vec<String> {
    let mut failures = Vec::new();
    for src in common_programs() {
        let name = src.file_stem().unwrap().to_string_lossy().into_owned();
        let Some(limit) = remaining(deadline) else {
            failures.push(format!("{name}: no time left"));
            continue;
        };
        let build_dir = cirka_testkit::work_dir(&format!("selfhost-{stage}"), &name);
        let r = expected_of(&src).and_then(|exp| run_native(cirkas, &src, &exp, &build_dir, limit));
        if let Err(e) = r {
            failures.push(format!("{stage} {name}: {e}"));
        }
    }
    failures
}

/// The time left until `deadline`, bounded by [`COMMAND_LIMIT`], or `None`
/// when it has passed.
fn remaining(deadline: Instant) -> Option<Duration> {
    let left = deadline.checked_duration_since(Instant::now())?;
    Some(left.min(COMMAND_LIMIT))
}

/// Stage 1 (the selfhost built by Stage 0) runs the common tests natively
/// (17-selfhost.md §10.1): `cirkas run` with the debug runtime and the leak
/// check gives each program's expected output and exit code, without
/// leaks. And Stage 0 and Stage 1 agree (FEAT-0318): Stage 0's own native
/// build (`cirka run --runtime=debug`, leak 0) of each program gives the
/// same standard output and exit code as Stage 1's. Stage 0 against the
/// expected output is checked by
/// `selfhost_mir_runs_the_common_tests_as_stage0`.
#[test]
fn stage1_runs_the_common_tests() {
    cirka_testkit::init();
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the selfhost compiler is built and run on Linux only");
        return;
    }
    let cirkas = build_selfhost();
    let deadline = Instant::now() + STAGE_LIMIT;
    let mut failures = Vec::new();
    for src in common_programs() {
        let name = src.file_stem().unwrap().to_string_lossy().into_owned();
        let Some(limit) = remaining(deadline) else {
            failures.push(format!("{name}: no time left"));
            continue;
        };
        let r = expected_of(&src).and_then(|exp| {
            let stage1_dir = cirka_testkit::work_dir("selfhost-stage1", &name);
            let stage1 = cirkas_run(&cirkas, &src, &exp, &stage1_dir, limit)?;
            check_expected(&stage1, &exp)?;
            let limit = remaining(deadline).ok_or("no time left for Stage 0")?;
            let stage0_dir = cirka_testkit::work_dir("selfhost-stage0", &name);
            let stage0 = cirka_run(&src, &exp, &stage0_dir, limit)?;
            same_run(&stage0, &stage1)
        });
        if let Err(e) = r {
            failures.push(format!("stage1 {name}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// `cirkas build` of a program with a type error reports it (exit code 1)
/// and writes neither the executable nor its LLVM IR.
#[test]
fn stage1_build_of_a_type_error_writes_nothing() {
    cirka_testkit::init();
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the selfhost compiler is built and run on Linux only");
        return;
    }
    let cirkas = build_selfhost();
    let work = cirka_testkit::work_dir("selfhost", "type-error");
    let exe = work.join("prog");
    let ll = work.join("prog.ll");
    let _ = std::fs::remove_file(&exe);
    let _ = std::fs::remove_file(&ll);
    let mut cmd = Command::new(&cirkas);
    cmd.current_dir(&work)
        .arg("build")
        .arg("--lib")
        .arg(repo_root().join("selfhost/lib"))
        .arg("--runtime-dir")
        .arg(runtime_dir())
        .arg("--clang")
        .arg(clang())
        .arg("-o")
        .arg(&exe)
        .arg(repo_root().join("selfhost/tests/inputs/check/err_compare.cirka"));
    let r = cirka_testkit::run_group_with_timeout(cmd, None, COMMAND_LIMIT).unwrap();
    assert_eq!(r.code, 1, "cirkas build of a type error:\n{}", r.stderr);
    assert!(
        r.stderr
            .contains("cannot compare values of type `List Int`"),
        "{}",
        r.stderr
    );
    assert!(!exe.exists() && !ll.exists(), "cirkas build wrote output");
}

/// The bound of `bootstrap_reaches_a_fixed_point` and of each stage's run
/// of the common tests, well under the CI job's timeout (the `apps` shard
/// has 60 minutes). If it is reached, look for the slow (quadratic) step
/// instead of raising it.
const STAGE_LIMIT: Duration = Duration::from_secs(1800);

/// The bootstrap (17-selfhost.md §10.2, ADR-349): `bootstrap/build.sh`
/// with this test binary's Stage 0 (`cirka`), its shared Stage 1, runtime
/// and clang builds Stage 2 and Stage 3 and checks the fixed point: the IR
/// of the selfhost written by Stage 1, Stage 2 and Stage 3 is the same, and
/// the executables Stage 2 and Stage 3 are byte-identical. Then Stage 2
/// runs the common tests with the same results as Stage 1. The time of each
/// step is printed.
#[test]
fn bootstrap_reaches_a_fixed_point() {
    cirka_testkit::init();
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the selfhost compiler is built and run on Linux only");
        return;
    }
    const TAG: &str = "[bootstrap_reaches_a_fixed_point]";
    let start = Instant::now();
    let deadline = start + STAGE_LIMIT;
    let t = Instant::now();
    let stage1 = build_selfhost();
    eprintln!(
        "{TAG} Stage 0 builds Stage 1 ({}, shared with the other tests): {:.1} s",
        stage1_opt().unwrap_or_else(|e| panic!("{e}")),
        t.elapsed().as_secs_f64()
    );

    let (_, cirka) = cirka_integration::cli_bins();
    let out = cirka_testkit::work_dir("selfhost", "bootstrap");
    let mut cmd = Command::new("bash");
    cmd.current_dir(repo_root())
        .arg(repo_root().join("bootstrap/build.sh"))
        .env("CIRKA_ROOT", repo_root())
        .env("CIRKA_STAGE0", cirka)
        .env("CIRKA_BOOTSTRAP_STAGE1", &stage1)
        .env("CIRKA_BOOTSTRAP_OUT", &out)
        .env("CIRKA_RUNTIME_DIR", runtime_dir())
        .env("CIRKA_CLANG", clang())
        .env_remove("CIRKA_LEAK_CHECK");
    let limit = deadline
        .checked_duration_since(Instant::now())
        .expect("the build of Stage 1 used up the time; none is left for the bootstrap");
    let t = Instant::now();
    let r = cirka_testkit::run_group_with_timeout(cmd, None, limit)
        .unwrap_or_else(|e| panic!("bootstrap/build.sh: {e}"));
    eprintln!(
        "{TAG} bootstrap/build.sh: {:.1} s, exit code {}\n{}{}",
        t.elapsed().as_secs_f64(),
        r.code,
        r.stdout,
        r.stderr
    );
    let summary = std::fs::read_to_string(out.join("summary.txt")).unwrap_or_default();
    eprintln!("{TAG} summary.txt:\n{summary}");
    assert_eq!(
        r.code,
        0,
        "bootstrap/build.sh found no fixed point (1) or failed (2); see the output above and {}",
        out.display()
    );
    assert!(
        summary.contains("result: fixed point"),
        "bootstrap/build.sh exited with 0 but its summary says otherwise:\n{summary}"
    );

    let t = Instant::now();
    let failures = run_common_tests(&out.join("stage2/cirkas"), "stage2", deadline);
    eprintln!(
        "{TAG} Stage 2 runs the common tests: {:.1} s",
        t.elapsed().as_secs_f64()
    );
    eprintln!("{TAG} total: {:.1} s", start.elapsed().as_secs_f64());
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
