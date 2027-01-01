//! Command-line handling shared by `achc` and `cirka` (01-architecture.md
//! §5): `build`, `run`, `check`, common flags and `.core` input.
//!
//! ```text
//! <tool> build [-o out] [flags] FILE
//! <tool> run [flags] FILE [-- args...]
//! <tool> run --interp[=fast|safe] [flags] FILE [-- args...]   (no build, 06-ir.md §2.7)
//! <tool> check [flags] FILE
//! <tool> test [flags] [--filter=S] FILE   (frontends with tests in sources)
//!                                          (also with --interp[=fast|safe])
//! <tool> run|test --interp --watch ...      (again at each change of a source)
//! flags: -O0|-O1|-O2  --release (= -O2)  --runtime=release|debug|tsan
//!        --dump=core,core-opt,mir,mir-opt,llvm (+ frontend stages)  --build-dir=DIR
//!        --emit=llvm|exe  -l<lib> / -L<dir> / -Wl,<args> (passed to the linker)
//!        build --emit=obj|staticlib|cdylib  (a library: <stem>.o, lib<stem>.a,
//!        lib<stem>.so; release or debug runtime, ADR-236)
//!        --target=TRIPLE | --target TRIPLE (over CIRKA_TARGET; ADR-242)
//!        build --emit-header <path.h>  (also the C header of the exports)
//!        --unwind (the unwinding mode's code without a `catch`: measurements)
//!        --error-format=human|json (diagnostics as text or JSON lines)
//!        --NAME=VALUE (other options, checked by the frontend)
//! ```

use crate::Config;
use crate::native::{Emit, RuntimeKind};
use crate::pipeline::{self, Options, SourceTests, Stage};
use cirka_core::Program;
use cirka_diagnostics::json::{Emitter, ErrorFormat};
use cirka_diagnostics::{Diagnostic, SourceMap};
use cirka_mir::RunMode;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// What a frontend gives the driver for a program without errors: its
/// Core and the warnings, which the driver reports (in the format of
/// `--error-format`).
pub struct FrontendOutput {
    pub program: Program,
    pub warnings: Vec<Diagnostic>,
    /// The C header of the program's exports, made when
    /// [`Options::emit_header`] asks for it (`None`: the frontend makes
    /// none, and `--emit-header` is refused).
    pub header: Option<String>,
}

/// A frontend turns a source file into Core. It returns `None` when it does
/// not handle the file's extension. Errors come with the warnings found
/// before them.
pub type Frontend<'a> = &'a (
        dyn Fn(&mut SourceMap, &Path, &Options) -> Option<Result<FrontendOutput, Vec<Diagnostic>>>
            + Sync
    );

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Build,
    Run,
    Check,
    Test,
}

#[derive(Debug)]
pub struct Args {
    pub command: Command,
    pub file: PathBuf,
    pub output: Option<PathBuf>,
    pub prog_args: Vec<String>,
    pub opts: Options,
    /// `test --filter=S`: run only the tests whose name contains `S`.
    pub filter: Option<String>,
    /// `run` and `test` with `--interp[=fast|safe]`: run the MIR on the
    /// bytecode VM or the reference interpreter, with no link (FEAT-0309).
    pub interp: Option<RunMode>,
    /// `--watch` (with `--interp`): check and run again each time a source
    /// file changes ([`crate::watch`], FEAT-0309).
    pub watch: bool,
}

/// Parses the common arguments (after the tool name).
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let (cmd, rest) = args.split_first().ok_or("missing command")?;
    let command = match cmd.as_str() {
        "build" => Command::Build,
        "run" => Command::Run,
        "check" => Command::Check,
        "test" => Command::Test,
        c => return Err(format!("unknown command `{c}`")),
    };
    let mut file = None;
    let mut output = None;
    let mut prog_args = Vec::new();
    let mut opts = Options::new("out");
    let mut build_dir = None;
    let mut filter = None;
    let mut interp = None;
    let mut watch = false;
    let mut runtime_set = false;
    let mut opt_set = false;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-O0" | "-O1" | "-O2" | "-O3" | "--release" => {
                opts.opt_level = match a.as_str() {
                    "-O0" => 0,
                    "-O1" => 1,
                    _ => 2,
                };
                opt_set = true;
            }
            "--runtime=release" => {
                opts.runtime = RuntimeKind::Release;
                runtime_set = true;
            }
            "--runtime=debug" => {
                opts.runtime = RuntimeKind::Debug;
                runtime_set = true;
            }
            "--runtime=tsan" => {
                opts.runtime = RuntimeKind::Tsan;
                runtime_set = true;
            }
            s if command == Command::Test && s.starts_with("--filter=") => {
                filter = Some(s["--filter=".len()..].to_string())
            }
            "--time-passes" => opts.time_passes = true,
            "--watch" => watch = true,
            "--interp" => interp = Some(RunMode::Fast),
            s if s.starts_with("--interp=") => {
                let v = &s["--interp=".len()..];
                interp = Some(RunMode::parse(v).ok_or_else(|| {
                    format!("unknown interpreter mode `{v}` (expected `fast` or `safe`)")
                })?);
            }
            s if s.starts_with("--error-format=") => {
                let v = &s["--error-format=".len()..];
                opts.error_format = ErrorFormat::from_name(v)
                    .ok_or_else(|| cirka_diagnostics::json::unknown_format(v))?;
            }
            "--unwind" => opts.unwind = true,
            s if s.starts_with("--emit=") && Emit::from_name(&s["--emit=".len()..]).is_some() => {
                opts.emit = Emit::from_name(&s["--emit=".len()..]).unwrap_or_default()
            }
            "--target" => {
                opts.target = Some(parse_target(
                    it.next().ok_or("`--target` needs a target triple")?,
                )?)
            }
            s if s.starts_with("--target=") => {
                opts.target = Some(parse_target(&s["--target=".len()..])?)
            }
            "-o" => output = Some(PathBuf::from(it.next().ok_or("`-o` needs a file name")?)),
            "--emit-header" => {
                let p = it.next().ok_or("`--emit-header` needs a file name")?;
                opts.emit_header = Some(PathBuf::from(p));
            }
            s if s.starts_with("--emit-header=") => {
                opts.emit_header = Some(PathBuf::from(&s["--emit-header=".len()..]))
            }
            "--" => prog_args.extend(it.by_ref().cloned()),
            s if s.starts_with("--dump=") => {
                for st in s["--dump=".len()..].split(',') {
                    if st == "all" {
                        opts.dumps.extend(Stage::ALL);
                        opts.frontend_dumps.push(st.to_string());
                        continue;
                    }
                    match Stage::from_name(st) {
                        Some(x) => opts.dumps.push(x),
                        // Frontend stages are checked by the frontend.
                        None => opts.frontend_dumps.push(st.to_string()),
                    }
                }
            }
            s if s.starts_with("--build-dir=") => {
                build_dir = Some(PathBuf::from(&s["--build-dir=".len()..]))
            }
            s if s.starts_with("-l") || s.starts_with("-L") || s.starts_with("-Wl,") => {
                opts.link_args.push(s.to_string())
            }
            // Frontend options are checked by the frontend.
            s if s.starts_with("--") && s.contains('=') => opts.frontend_flags.push(s.to_string()),
            s if s.starts_with('-') => return Err(format!("unknown option `{s}`")),
            s => {
                if file.is_some() {
                    return Err(format!("unexpected argument `{s}`"));
                }
                file = Some(PathBuf::from(s));
            }
        }
    }
    if interp.is_some() {
        if !matches!(command, Command::Run | Command::Test) {
            return Err(format!(
                "`--interp` is an option of `run` and `test`, not of `{cmd}`"
            ));
        }
        if output.is_some() || opts.emit != Emit::Exe {
            return Err("`--interp` builds nothing: it cannot be used with `-o` or \
                `--emit=llvm|obj|staticlib|cdylib`"
                .into());
        }
        // These choose how native code is linked or made; nothing is.
        if !opts.link_args.is_empty() || runtime_set || opts.unwind {
            return Err(
                "`--interp` builds nothing: it cannot be used with `-l`, `-L`, \
                `-Wl,`, `--runtime=` or `--unwind`"
                    .into(),
            );
        }
        if opts.target.is_some() {
            return Err(interp_target_error());
        }
    }
    if watch && (interp.is_none() || !matches!(command, Command::Run | Command::Test)) {
        return Err("`--watch` is an option of `run --interp` and `test --interp`".into());
    }
    check_library_emit(cmd, command, &opts)?;
    if opts.emit_header.is_some() && command != Command::Build {
        return Err(format!(
            "`--emit-header` writes a C header alongside a build: it is an option of `build`, \
            not of `{cmd}`"
        ));
    }
    if opts
        .emit_header
        .as_ref()
        .is_some_and(|p| p.as_os_str().is_empty())
    {
        return Err("`--emit-header` needs a file name".into());
    }
    let file = file.ok_or("no input file")?;
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out")
        .to_string();
    opts.build_dir = build_dir.unwrap_or_else(|| PathBuf::from("_build").join(&stem));
    // The program runs on the MIR: no LLVM IR is made (unless dumped).
    opts.skip_llvm = interp.is_some();
    opts.tests = match command {
        Command::Check => SourceTests::Check,
        Command::Test => SourceTests::Run,
        _ => SourceTests::Strip,
    };
    // Tests check for leaks, which needs the debug runtime.
    if command == Command::Test && !runtime_set {
        opts.runtime = RuntimeKind::Debug;
    }
    // `check` generates no code: the Core is not optimized unless asked
    // (FEAT-0255).
    if command == Command::Check && !opt_set {
        opts.opt_level = 0;
    }
    Ok(Args {
        command,
        file,
        output,
        prog_args,
        opts,
        filter,
        interp,
        watch,
    })
}

/// The error of `--interp` with `--target`: the program runs on this
/// machine, so another target would be ignored.
fn interp_target_error() -> String {
    "`--interp` runs the program on this machine: it cannot be used with `--target`".into()
}

/// The target of `--target=<triple>` (ADR-242): one of the table of
/// `cirka_codegen_llvm::target`, else an error that lists them.
fn parse_target(triple: &str) -> Result<&'static cirka_codegen_llvm::Target, String> {
    cirka_codegen_llvm::target::lookup(triple).map_err(|e| format!("--target: {e}"))
}

/// The library outputs (`--emit=obj|staticlib|cdylib`, ADR-236) are made
/// by `build` only, with the release or the debug runtime: they have no
/// ThreadSanitizer flavour.
fn check_library_emit(cmd: &str, command: Command, opts: &Options) -> Result<(), String> {
    if !opts.emit.is_library() {
        return Ok(());
    }
    let emit = opts.emit.name();
    if command != Command::Build {
        return Err(format!(
            "`--emit={emit}` makes a library: it is an option of `build`, not of `{cmd}`"
        ));
    }
    if opts.runtime == RuntimeKind::Tsan {
        return Err(format!(
            "`--emit={emit}` cannot be used with `--runtime=tsan`: libraries have \
            the release and the debug runtime"
        ));
    }
    Ok(())
}

/// Stack of the compiling thread: the compilers recurse over deeply nested
/// terms (reserved lazily, so this costs nothing when unused). The front
/// ends stop at half of it with E0003 (`cirka_diagnostics::stack`).
pub const STACK_SIZE: usize = 512 << 20;

/// Entry point of a CLI: `tool` is the program name used in messages.
pub fn main(tool: &'static str, usage: &str, frontend: Frontend) -> ExitCode {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(s, || {
                // Deeply nested programs get a diagnostic, not an
                // overflow (BUG-0070). Without this thread nothing is
                // checked.
                cirka_diagnostics::stack::set_budget(STACK_SIZE);
                main_inner(tool, usage, frontend)
            })
            .map(|h| h.join().unwrap_or(ExitCode::from(101)))
            .unwrap_or_else(|_| main_inner(tool, usage, frontend))
    })
}

fn main_inner(tool: &'static str, usage: &str, frontend: Frontend) -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let format = cirka_diagnostics::json::error_format_in(&argv);
    cirka_diagnostics::install_ice_hook_with(tool, format);
    let mut em = Emitter::new(format);
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            em.tool_error(tool, &e, &[], &[usage]);
            em.finish();
            return ExitCode::from(2);
        }
    };
    if args.watch {
        return crate::watch::watch(tool, usage, frontend, &args, format);
    }
    let code = compile_and_run(tool, usage, frontend, &args, &mut em, &mut Vec::new());
    em.finish();
    code
}

/// The work of [`main_inner`] for the arguments `args`: the report goes
/// to `em`, whose summary (JSON) is written before the program or the
/// tests run. The files the front end read that are not in `sources` yet
/// are added with their times when it is done (before the program runs),
/// for `--watch`; those in it were stamped before the front end started.
pub(crate) fn compile_and_run(
    tool: &'static str,
    usage: &str,
    frontend: Frontend,
    args: &Args,
    em: &mut Emitter,
    sources: &mut Vec<(PathBuf, crate::watch::Stamp)>,
) -> ExitCode {
    let mut sm = SourceMap::new();
    let stem = args
        .file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out")
        .to_string();
    let is_core = args.file.extension().is_some_and(|e| e == "core");
    if is_core && let Some(st) = args.opts.frontend_dumps.iter().find(|s| *s != "all") {
        em.tool_error(tool, &format!("unknown dump stage `{st}`"), &[], &[usage]);
        return ExitCode::from(2);
    }
    if is_core && let Some(f) = args.opts.frontend_flags.first() {
        em.tool_error(tool, &format!("unknown option `{f}`"), &[], &[usage]);
        return ExitCode::from(2);
    }
    let mut header = None;
    let program = if is_core {
        load_core(&mut sm, &args.file)
    } else {
        match pipeline::timed(&args.opts, "frontend (total)", || {
            frontend(&mut sm, &args.file, &args.opts)
        }) {
            // The warnings are reported when the frontend is done, as
            // before the driver reported them.
            Some(r) => r.map(|out| {
                em.emit_all(&out.warnings, &sm);
                header = out.header;
                out.program
            }),
            None => {
                em.tool_error(
                    tool,
                    &format!("unsupported input file `{}`", args.file.display()),
                    &[],
                    &[],
                );
                return ExitCode::from(2);
            }
        }
    };
    crate::watch::record(&sm, sources);
    let program = match program {
        Ok(p) => p,
        Err(ds) => {
            em.emit_all(&ds, &sm);
            return ExitCode::from(1);
        }
    };
    if args.opts.emit_header.is_some() && header.is_none() {
        em.tool_error(
            tool,
            &format!(
                "`--emit-header`: {tool} writes no C header for `{}` (only CirkaLang \
                programs export functions to C)",
                args.file.display()
            ),
            &[],
            &[usage],
        );
        return ExitCode::from(2);
    }
    let out = match pipeline::compile_core(program, &stem, &args.opts, is_core) {
        Ok(o) => o,
        Err(ds) => {
            em.emit_all(&ds, &sm);
            return ExitCode::from(1);
        }
    };
    // That the program was compiled without the Core optimizations
    // (BUG-0069).
    em.emit_all(&out.warnings, &sm);
    // The header, once the program compiled (a user error, such as a
    // directory that does not exist, is reported, never a panic).
    if let (Some(path), Some(text)) = (&args.opts.emit_header, &header)
        && let Err(e) = std::fs::write(path, text)
    {
        em.tool_error(
            tool,
            &format!("cannot write the C header {}: {e}", path.display()),
            &[],
            &[],
        );
        return ExitCode::from(1);
    }
    if args.command == Command::Check {
        return ExitCode::SUCCESS;
    }
    if let Some(mode) = args.interp {
        // `run` and `test` only (`parse_args`): no link, no process.
        return if args.command == Command::Test {
            crate::interp::run_tests(tool, &out.mir, mode, args.filter.as_deref(), &stem, em)
        } else {
            crate::interp::run_program(tool, &out.mir, mode, &args.prog_args, &stem, em)
        };
    }
    if args.opts.emit == Emit::Llvm {
        let p = args
            .output
            .clone()
            .unwrap_or_else(|| PathBuf::from(format!("{stem}.ll")));
        if let Err(e) = std::fs::write(&p, &out.llvm) {
            em.tool_error(
                tool,
                &format!("cannot write {}: {e}", p.display()),
                &[],
                &[],
            );
            return ExitCode::from(1);
        }
        return ExitCode::SUCCESS;
    }
    // A Windows executable linked here does not run here (ADR-283).
    if matches!(args.command, Command::Run | Command::Test)
        && let Err(e) = args.opts.target().and_then(pipeline::check_runnable)
    {
        em.emit(&Diagnostic::error(e), &sm);
        return ExitCode::from(1);
    }
    let cfg = Config::from_env();
    let exe = match (&args.output, args.command) {
        (Some(o), _) => o.clone(),
        (None, Command::Build) => pipeline::default_output(&args.opts, &stem),
        (None, _) => args.opts.build_dir.join(&stem),
    };
    match pipeline::link(&cfg, &out, &args.opts, &exe) {
        // What the Windows link said while it succeeded (BUG-0352).
        Ok(warnings) => em.emit_all(&warnings, &sm),
        Err(ds) => {
            em.emit_all(&ds, &sm);
            return ExitCode::from(1);
        }
    }
    if let Some(note) = pipeline::host_link_note(&cfg, &out, &args.opts, &exe) {
        em.emit(
            &Diagnostic::new(cirka_diagnostics::Severity::Note, note),
            &sm,
        );
    }
    if args.command == Command::Build {
        return ExitCode::SUCCESS;
    }
    if args.command == Command::Test {
        return run_tests(tool, &exe, args.filter.as_deref(), em);
    }
    let exe = if exe.is_relative() && exe.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        Path::new(".").join(&exe)
    } else {
        exe
    };
    // The report ends before the program writes to stderr.
    em.finish();
    match std::process::Command::new(&exe)
        .args(&args.prog_args)
        .status()
    {
        Ok(st) => ExitCode::from(program_status(st)),
        Err(e) => {
            em.tool_error(
                tool,
                &format!("cannot run {}: {e}", exe.display()),
                &[],
                &[],
            );
            ExitCode::from(1)
        }
    }
}

/// The exit status that `run` passes on for a program that ended with
/// `st`, as a shell shows it: its exit code, or 128 + the signal that
/// ended it (`cirka_exit_signal`, aCHC's `exitWith (ExitFailure (-n))`;
/// the MIR interpreter's code, 05-runtime.md §7, BUG-0050).
pub fn program_status(st: std::process::ExitStatus) -> u8 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        match (st.code(), st.signal()) {
            (Some(c), _) => c as u8,
            (None, Some(s)) => (128 + s) as u8,
            (None, None) => 1,
        }
    }
    // Windows has no signals: a process always ends with a code.
    #[cfg(not(unix))]
    {
        st.code().map_or(1, |c| c as u8)
    }
}

/// Runs the tests of a test executable (`exe --list`, then `exe N` for
/// each test in its own process, with the leak check on) and prints the
/// results like `cargo test` (on stdout). The report of `em` ends before
/// the tests run.
fn run_tests(tool: &str, exe: &Path, filter: Option<&str>, em: &mut Emitter) -> ExitCode {
    let exe = if exe.is_relative() {
        Path::new(".").join(exe)
    } else {
        exe.to_path_buf()
    };
    let list = match std::process::Command::new(&exe).arg("--list").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        Ok(o) => {
            em.tool_error(
                tool,
                &format!("cannot list the tests of {}", exe.display()),
                &[&String::from_utf8_lossy(&o.stderr)],
                &[],
            );
            return ExitCode::from(1);
        }
        Err(e) => {
            em.tool_error(
                tool,
                &format!("cannot run {}: {e}", exe.display()),
                &[],
                &[],
            );
            return ExitCode::from(1);
        }
    };
    em.finish();
    let tests: Vec<(usize, &str, &str)> = list
        .lines()
        .enumerate()
        .filter_map(|(i, l)| l.split_once('\t').map(|(m, n)| (i, m, n)))
        .filter(|(_, _, n)| filter.is_none_or(|f| n.contains(f)))
        .collect();
    let total = list.lines().count();
    println!("running {} tests", tests.len());
    let mut failed = Vec::new();
    for (i, m, n) in &tests {
        let out = std::process::Command::new(&exe)
            .arg(i.to_string())
            .env("CIRKA_LEAK_CHECK", "1")
            .output();
        let detail = match &out {
            Ok(o) => test_failure(
                o.status.code(),
                &String::from_utf8_lossy(&o.stdout),
                &String::from_utf8_lossy(&o.stderr),
            ),
            Err(e) => Some(format!("cannot run: {e}\n")),
        };
        println!(
            "test {m} {n:?} ... {}",
            if detail.is_none() { "ok" } else { "FAILED" }
        );
        if let Some(detail) = detail {
            failed.push((format!("{m} {n:?}"), detail));
        }
    }
    if !failed.is_empty() {
        println!("\nfailures:");
        for (n, d) in &failed {
            print!("\n---- {n} ----\n{d}");
        }
    }
    let passed = tests.len() - failed.len();
    println!(
        "\ntest result: {}. {passed} passed; {} failed; {} filtered out",
        if failed.is_empty() { "ok" } else { "FAILED" },
        failed.len(),
        total - tests.len()
    );
    if failed.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// Why a test run failed (its output), or `None` when it passed: it must
/// exit with 0 (`code` is `None` for a signal) and leak nothing.
pub(crate) fn test_failure(code: Option<i32>, stdout: &str, stderr: &str) -> Option<String> {
    let leaked = stderr.contains(" objects leaked");
    if code == Some(0) && !leaked {
        return None;
    }
    // Objects alive at a panic or `exit` are not leaks (05-runtime.md):
    // report them only for runs that otherwise passed.
    let stderr: String = if code == Some(0) {
        stderr.to_string()
    } else {
        stderr
            .lines()
            .filter(|l| !l.starts_with("cirka: leaked object") && !l.ends_with(" objects leaked"))
            .map(|l| format!("{l}\n"))
            .collect()
    };
    let end = match code {
        Some(0) => String::new(),
        Some(c) => format!("exit code {c}\n"),
        None => "terminated by a signal\n".to_string(),
    };
    Some(format!("{stdout}{stderr}{end}"))
}

fn load_core(sm: &mut SourceMap, path: &Path) -> Result<Program, Vec<Diagnostic>> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        vec![Diagnostic::error(format!(
            "cannot read {}: {e}",
            path.display()
        ))]
    })?;
    let fid = sm.add(path.display().to_string(), text.clone());
    cirka_core::parse_program(fid, &text).map_err(|d| vec![d])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Result<Args, String> {
        parse_args(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    /// `--target <triple>` and `--target=<triple>` choose a target of the
    /// table (ADR-242); without them `Options::target` is `None`
    /// (`CIRKA_TARGET`). An unknown triple, or none, is an error that
    /// lists the supported targets.
    #[test]
    fn target_option() {
        let triple = |a: &Args| a.opts.target.map(|t| t.triple);
        assert_eq!(triple(&args("build Main.cirka").unwrap()), None);
        for t in &cirka_codegen_llvm::target::TARGETS {
            let a = args(&format!(
                "build --emit=llvm --target={} Main.cirka",
                t.triple
            ))
            .unwrap();
            assert_eq!(triple(&a), Some(t.triple));
            assert_eq!(a.file, PathBuf::from("Main.cirka"));
            let a = args(&format!("build --target {} Main.cirka", t.triple)).unwrap();
            assert_eq!(triple(&a), Some(t.triple));
            assert!(a.opts.frontend_flags.is_empty());
        }
        // The last one wins, as with the other options.
        let a = args("build --target=x86_64-apple-darwin --target aarch64-apple-darwin M.cirka");
        assert_eq!(triple(&a.unwrap()), Some("aarch64-apple-darwin"));
        let e = args("build --target=riscv64gc-unknown-linux-gnu Main.cirka").unwrap_err();
        assert!(
            e.starts_with("--target: unknown target `riscv64gc-unknown-linux-gnu`"),
            "{e}"
        );
        for t in &cirka_codegen_llvm::target::TARGETS {
            assert!(e.contains(t.triple), "{e}");
        }
        assert!(
            args("build --target=")
                .unwrap_err()
                .contains("unknown target ``")
        );
        assert_eq!(
            args("build Main.cirka --target").unwrap_err(),
            "`--target` needs a target triple"
        );
        // `--interp` runs on this machine.
        for cmd in ["run", "test"] {
            let e = args(&format!(
                "{cmd} --interp --target=aarch64-apple-darwin M.cirka"
            ));
            assert_eq!(e.unwrap_err(), interp_target_error());
        }
    }

    /// A build for a target other than x86_64-unknown-linux-gnu cannot
    /// link yet (the runtime runs on Linux only): the error says so and
    /// points to `--emit=llvm`.
    #[test]
    fn other_targets_do_not_link_yet() {
        use cirka_codegen_llvm::target::{TARGETS, host_target};
        // Only the machine's own target links, besides Windows with its SDK
        // and macOS with one (ADR-262, ADR-283).
        let host = host_target().map(|h| h.triple);
        let none = Config::default();
        let sdk = Config {
            windows_sdk_dir: Some(PathBuf::from("/xwin")),
            ..Config::default()
        };
        let mingw = Config {
            mingw_sysroot: Some(PathBuf::from("/sysroot")),
            ..Config::default()
        };
        for t in &TARGETS {
            let r = pipeline::check_linkable(&none, t);
            assert_eq!(pipeline::linkable(&none, t), r.is_ok(), "{t}");
            // Windows links from any machine with the SDK (ADR-283); the
            // variable changes nothing for the other targets.
            let windows = t.triple == "x86_64-pc-windows-msvc";
            assert_eq!(
                pipeline::linkable(&sdk, t),
                windows || Some(t.triple) == host,
                "{t}"
            );
            // The mingw-w64 sysroot of the layout makes Windows link too
            // (the mingw form, ADR-426), and no other target.
            assert_eq!(
                pipeline::linkable(&mingw, t),
                windows || Some(t.triple) == host,
                "{t}"
            );
            assert_eq!(
                pipeline::check_runnable(t).is_ok(),
                Some(t.triple) == host,
                "{t}"
            );
            if Some(t.triple) == host {
                assert_eq!(r, Ok(()));
                continue;
            }
            let e = r.clone().unwrap_err();
            assert!(e.contains(&format!("`{}`", t.triple)), "{e}");
            assert!(e.contains("`--emit=llvm` and `--emit=obj`"), "{e}");
            // A macOS target links from any machine that has a macOS SDK
            // (`SDKROOT` or the Open SDK of the layout, ADR-262); without
            // one the error names what is missing.
            let mac = t.os == cirka_codegen_llvm::target::Os::MacOs;
            assert_eq!(e.contains("without a macOS SDK"), mac, "{e}");
            assert_eq!(e.contains("SDKROOT"), mac, "{e}");
            assert_eq!(
                e.contains("only for the target of this machine"),
                !mac,
                "{e}"
            );
            if mac {
                let with_sdk = Config {
                    macos_sdk: Some(PathBuf::from("/sdk")),
                    ..Config::default()
                };
                assert!(pipeline::linkable(&with_sdk, t), "{t}");
                assert_eq!(pipeline::check_linkable(&with_sdk, t), Ok(()), "{t}");
            }
            assert_eq!(e.contains("CIRKA_WINDOWS_SDK_DIR"), windows, "{e}");
            if !windows {
                assert_eq!(pipeline::check_linkable(&sdk, t), r);
            }
            let e = pipeline::check_runnable(t).unwrap_err();
            assert!(
                e.contains(&format!("`{}` do not run on this machine", t.triple)),
                "{e}"
            );
        }
        let cfg = |t: &str| Config {
            target: t.to_string(),
            ..Config::default()
        };
        assert_eq!(
            pipeline::configured_target(&cfg("x86_64-pc-windows-msvc")).map(|t| t.triple),
            Ok("x86_64-pc-windows-msvc")
        );
        let e = pipeline::configured_target(&cfg("i686-pc-windows-msvc")).unwrap_err();
        assert!(e.starts_with("CIRKA_TARGET: unknown target"), "{e}");
    }

    /// The emit kinds by target (ADR-236, ADR-242): the IR and an object
    /// for every target; an executable where it links; the libraries for
    /// the default target only, with their own message. Only the default
    /// target's objects are compiled in library mode, and the object of
    /// another target takes its suffix.
    #[test]
    fn emit_kinds_by_target() {
        use cirka_codegen_llvm::target::{TARGETS, default_target};
        for t in &TARGETS {
            for e in Emit::ALL {
                let cfg = Config::default();
                let r = pipeline::check_emit(&cfg, t, e);
                match e {
                    Emit::Llvm | Emit::Obj => assert_eq!(r, Ok(()), "{t} {e:?}"),
                    Emit::Exe => assert_eq!(r, pipeline::check_linkable(&cfg, t), "{t} {e:?}"),
                    Emit::Staticlib | Emit::Cdylib if t.is_default() => {
                        assert_eq!(r, Ok(()), "{t} {e:?}")
                    }
                    Emit::Staticlib | Emit::Cdylib => {
                        let m = r.unwrap_err();
                        assert!(m.starts_with(&format!("`--emit={}`", e.name())), "{m}");
                        assert!(
                            m.contains("for x86_64-unknown-linux-gnu only, not for target"),
                            "{m}"
                        );
                        assert!(m.contains(&format!("`{t}`")), "{m}");
                        assert!(m.contains("`--emit=obj`"), "{m}");
                    }
                }
                assert_eq!(
                    pipeline::library_mode(e, t),
                    e.is_library() && t.is_default(),
                    "{t} {e:?}"
                );
            }
        }
        let a = args("build --emit=obj --target=x86_64-pc-windows-msvc Main.cirka").unwrap();
        assert_eq!(
            pipeline::default_output(&a.opts, "Main"),
            PathBuf::from("Main.obj")
        );
        let a = args("build --emit=obj --target=aarch64-apple-darwin Main.cirka").unwrap();
        assert_eq!(
            pipeline::default_output(&a.opts, "Main"),
            PathBuf::from("Main.o")
        );
        // A Windows executable is `<stem>.exe` without `-o` (ADR-283).
        let a = args("build --target=x86_64-pc-windows-msvc Main.cirka").unwrap();
        assert_eq!(
            pipeline::default_output(&a.opts, "Main"),
            PathBuf::from("Main.exe")
        );
        let a = args("build --target=aarch64-apple-darwin Main.cirka").unwrap();
        assert_eq!(
            pipeline::default_output(&a.opts, "Main"),
            PathBuf::from("Main")
        );
        for e in Emit::ALL {
            let mut o = Options::new("x");
            o.emit = e;
            o.target = Some(default_target());
            assert_eq!(
                pipeline::default_output(&o, "Main"),
                e.default_output("Main")
            );
        }
    }

    #[test]
    fn test_command_defaults_to_the_debug_runtime() {
        let a = args("test --filter=abc Main.cirka").unwrap();
        assert_eq!(a.command, Command::Test);
        assert_eq!(a.filter.as_deref(), Some("abc"));
        assert_eq!(a.opts.runtime, RuntimeKind::Debug);
        assert_eq!(a.opts.tests, SourceTests::Run);
        let a = args("test --runtime=release Main.cirka").unwrap();
        assert_eq!(a.opts.runtime, RuntimeKind::Release);
        let a = args("run --runtime=tsan Main.cirka").unwrap();
        assert_eq!(a.opts.runtime, RuntimeKind::Tsan);
        assert_eq!(
            args("check Main.cirka").unwrap().opts.tests,
            SourceTests::Check
        );
        assert_eq!(
            args("build Main.cirka").unwrap().opts.tests,
            SourceTests::Strip
        );
        // `--filter=` is an option of `test` only.
        assert_eq!(
            args("build --filter=x Main.cirka")
                .unwrap()
                .opts
                .frontend_flags,
            vec!["--filter=x"]
        );
    }

    #[test]
    fn tests_fail_on_exit_codes_signals_and_leaks() {
        assert_eq!(test_failure(Some(0), "hidden\n", ""), None);
        let leak = "cirka: leaked object #9 kind=0 tag=0 size=16\ncirka: 1 objects leaked\n";
        // A leak fails a test that otherwise passed, and is shown.
        assert_eq!(test_failure(Some(0), "", leak).unwrap(), leak);
        // After a panic, live objects are not leaks and are not shown.
        assert_eq!(
            test_failure(Some(1), "", &format!("t: boom\n{leak}")).unwrap(),
            "t: boom\nexit code 1\n"
        );
        assert_eq!(
            test_failure(None, "out\n", "").unwrap(),
            "out\nterminated by a signal\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn run_passes_signals_on_as_a_shell_shows_them() {
        // Raw wait statuses: an exit code in bits 8..16, a signal in the low
        // 7 bits (0x80: it dumped core). BUG-0050, 05-runtime.md §7.
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;
        assert_eq!(program_status(ExitStatus::from_raw(0)), 0);
        assert_eq!(program_status(ExitStatus::from_raw(3 << 8)), 3);
        assert_eq!(program_status(ExitStatus::from_raw(255 << 8)), 255);
        assert_eq!(program_status(ExitStatus::from_raw(1)), 129);
        assert_eq!(program_status(ExitStatus::from_raw(15)), 143);
        assert_eq!(program_status(ExitStatus::from_raw(6 | 0x80)), 134);
    }

    /// `--emit-header <path.h>` (or `=path.h`) is an option of `build`,
    /// with every `--emit` (FEAT-0313).
    #[test]
    fn emit_header_is_an_option_of_build() {
        let a = args("build --emit-header out/api.h --emit=staticlib Main.cirka").unwrap();
        assert_eq!(a.opts.emit_header, Some(PathBuf::from("out/api.h")));
        assert_eq!(a.file, PathBuf::from("Main.cirka"));
        assert!(a.opts.frontend_flags.is_empty());
        let a = args("build --emit-header=api.h Main.cirka").unwrap();
        assert_eq!(a.opts.emit_header, Some(PathBuf::from("api.h")));
        for emit in ["exe", "llvm", "obj", "cdylib"] {
            let a = args(&format!(
                "build --emit={emit} --emit-header api.h Main.cirka"
            ))
            .unwrap();
            assert!(a.opts.emit_header.is_some(), "{emit}");
        }
        assert_eq!(args("build Main.cirka").unwrap().opts.emit_header, None);
        for cmd in ["run", "check", "test"] {
            let e = args(&format!("{cmd} --emit-header api.h Main.cirka")).unwrap_err();
            assert!(e.contains("option of `build`"), "{cmd}: {e}");
        }
        let e = args("build Main.cirka --emit-header").unwrap_err();
        assert!(e.contains("needs a file name"), "{e}");
        let e = args("build --emit-header= Main.cirka").unwrap_err();
        assert!(e.contains("needs a file name"), "{e}");
    }

    #[test]
    fn frontend_flags_are_passed_through() {
        let a = args("check --ownership=off -O0 --ownership=strict Main.hs").unwrap();
        assert_eq!(a.command, Command::Check);
        assert_eq!(a.opts.opt_level, 0);
        assert_eq!(
            a.opts.frontend_flags,
            vec!["--ownership=off", "--ownership=strict"]
        );
        assert!(args("check --bogus Main.hs").is_err());
        assert!(args("check -x Main.hs").is_err());
    }

    #[test]
    fn linker_flags_are_passed_through_in_order() {
        let a = args("run -L/opt/z/lib -lz -Wl,-rpath,/opt/z/lib Main.cirka").unwrap();
        assert_eq!(
            a.opts.link_args,
            vec!["-L/opt/z/lib", "-lz", "-Wl,-rpath,/opt/z/lib"]
        );
        // Other compiler flags are not taken for linker flags.
        assert!(args("run -Wall Main.cirka").is_err());
    }

    #[test]
    fn time_passes_is_a_driver_flag() {
        assert!(
            args("check --time-passes Main.cirka")
                .unwrap()
                .opts
                .time_passes
        );
        assert!(!args("check Main.cirka").unwrap().opts.time_passes);
    }

    /// `--error-format=` is the driver's (not passed to the frontend), for
    /// every command; its value is checked (FEAT-0306).
    #[test]
    fn error_format_is_a_driver_flag() {
        for cmd in ["build", "run", "check", "test"] {
            let a = args(&format!("{cmd} --error-format=json Main.cirka")).unwrap();
            assert_eq!(a.opts.error_format, ErrorFormat::Json, "{cmd}");
            assert!(a.opts.frontend_flags.is_empty(), "{cmd}");
        }
        assert_eq!(
            args("check Main.cirka").unwrap().opts.error_format,
            ErrorFormat::Human
        );
        assert_eq!(
            args("check --error-format=json --error-format=human Main.cirka")
                .unwrap()
                .opts
                .error_format,
            ErrorFormat::Human
        );
        let e = args("check --error-format=xml Main.cirka").unwrap_err();
        assert_eq!(e, "unknown error format `xml` (expected `human` or `json`)");
        // After `--`, the arguments are the program's.
        let a = args("run Main.cirka -- --error-format=json").unwrap();
        assert_eq!(a.opts.error_format, ErrorFormat::Human);
        assert_eq!(a.prog_args, ["--error-format=json"]);
    }

    /// `--interp[=fast|safe]` belongs to `run` and `test` (FEAT-0309).
    #[test]
    fn interp_is_an_option_of_run_and_test() {
        assert_eq!(args("run Main.cirka").unwrap().interp, None);
        let a = args("run --interp Main.cirka -- x").unwrap();
        assert_eq!(a.interp, Some(RunMode::Fast));
        assert!(a.opts.skip_llvm);
        assert_eq!(a.prog_args, ["x"]);
        assert_eq!(
            args("run --interp=fast Main.cirka").unwrap().interp,
            Some(RunMode::Fast)
        );
        assert_eq!(
            args("run --interp=safe Main.cirka").unwrap().interp,
            Some(RunMode::Safe)
        );
        let a = args("test --interp=safe --filter=a Main.cirka").unwrap();
        assert_eq!(a.interp, Some(RunMode::Safe));
        assert_eq!(a.filter.as_deref(), Some("a"));
        // Not the program's option, and nothing is skipped without it.
        let a = args("run Main.cirka -- --interp=safe").unwrap();
        assert_eq!((a.interp, a.opts.skip_llvm), (None, false));
        assert_eq!(
            args("run --interp=slow Main.cirka").unwrap_err(),
            "unknown interpreter mode `slow` (expected `fast` or `safe`)"
        );
        for cmd in ["build", "check"] {
            let e = args(&format!("{cmd} --interp Main.cirka")).unwrap_err();
            assert!(e.contains("option of `run` and `test`"), "{cmd}: {e}");
        }
        for flags in [
            "-o out",
            "--emit=llvm",
            "--emit=obj",
            "--emit=staticlib",
            "--emit=cdylib",
        ] {
            for cmd in ["run", "test"] {
                let e = args(&format!("{cmd} --interp {flags} Main.cirka")).unwrap_err();
                assert!(
                    e.contains("`-o` or `--emit=llvm|obj|staticlib|cdylib`"),
                    "{cmd} {flags}: {e}"
                );
            }
        }
        assert!(args("run --interp --emit=exe Main.cirka").is_ok());
        // Linking and the runtime are for native code.
        for flags in [
            "-lz",
            "-L/opt/z/lib",
            "-Wl,-rpath,/x",
            "--runtime=debug",
            "--unwind",
        ] {
            let e = args(&format!("run --interp=safe {flags} Main.cirka")).unwrap_err();
            assert!(e.contains("`--runtime=` or `--unwind`"), "{flags}: {e}");
            // The same flags are accepted without `--interp`.
            assert!(args(&format!("run {flags} Main.cirka")).is_ok(), "{flags}");
        }
        // Optimization and the diagnostics' options are not rejected.
        assert!(args("run --interp -O0 --error-format=json --ownership=off Main.cirka").is_ok());
    }

    /// `--watch` belongs to `run --interp` and `test --interp` (FEAT-0309).
    #[test]
    fn watch_is_an_option_of_interp_runs() {
        assert!(!args("run --interp Main.cirka").unwrap().watch);
        assert!(args("run --interp --watch Main.cirka").unwrap().watch);
        assert!(args("test --watch --interp=safe Main.cirka").unwrap().watch);
        for cmd in [
            "run --watch Main.cirka",
            "test --watch Main.cirka",
            "build --watch Main.cirka",
            "check --watch Main.cirka",
            "build --interp --watch Main.cirka",
        ] {
            let e = args(cmd).unwrap_err();
            assert!(
                e.contains("option of `run --interp` and `test --interp`")
                    || e.contains("option of `run` and `test`"),
                "{cmd}: {e}"
            );
        }
        // After `--`, it is the program's.
        let a = args("run --interp Main.cirka -- --watch").unwrap();
        assert!(!a.watch);
        assert_eq!(a.prog_args, ["--watch"]);
    }

    /// `--emit=`: the executable by default, the LLVM IR, and the library
    /// outputs of `build` (ADR-236), which `run`, `test` and `check` reject,
    /// as `--runtime=tsan` with them.
    #[test]
    fn emit_kinds_and_where_they_are_accepted() {
        assert_eq!(args("build Main.cirka").unwrap().opts.emit, Emit::Exe);
        for (flag, emit) in [
            ("exe", Emit::Exe),
            ("llvm", Emit::Llvm),
            ("obj", Emit::Obj),
            ("staticlib", Emit::Staticlib),
            ("cdylib", Emit::Cdylib),
        ] {
            let a = args(&format!("build --emit={flag} Main.cirka")).unwrap();
            assert_eq!(a.opts.emit, emit, "{flag}");
            assert!(a.opts.frontend_flags.is_empty(), "{flag}");
        }
        // The last one counts.
        let a = args("build --emit=cdylib --emit=exe Main.cirka").unwrap();
        assert_eq!(a.opts.emit, Emit::Exe);
        // Others are the frontend's (it rejects them).
        let a = args("build --emit=dylib Main.cirka").unwrap();
        assert_eq!(a.opts.frontend_flags, ["--emit=dylib"]);
        for lib in ["obj", "staticlib", "cdylib"] {
            for cmd in ["run", "test", "check"] {
                let e = args(&format!("{cmd} --emit={lib} Main.cirka")).unwrap_err();
                assert_eq!(
                    e,
                    format!(
                        "`--emit={lib}` makes a library: it is an option of `build`, not of `{cmd}`"
                    )
                );
            }
            let e = args(&format!("build --emit={lib} --runtime=tsan Main.cirka")).unwrap_err();
            assert!(
                e.contains("cannot be used with `--runtime=tsan`"),
                "{lib}: {e}"
            );
            for rt in ["release", "debug"] {
                let a = args(&format!(
                    "build --emit={lib} --runtime={rt} -o x Main.cirka"
                ));
                assert!(a.is_ok(), "{lib} {rt}");
            }
        }
        // `--emit=llvm` and `exe` keep their commands.
        assert!(args("run --emit=llvm Main.cirka").is_ok());
        assert!(args("test --emit=exe Main.cirka").is_ok());
        assert!(args("build --emit=llvm --runtime=tsan Main.cirka").is_ok());
    }

    #[test]
    fn check_does_not_optimize_unless_asked() {
        assert_eq!(args("check Main.cirka").unwrap().opts.opt_level, 0);
        assert_eq!(args("check -O2 Main.cirka").unwrap().opts.opt_level, 2);
        assert_eq!(args("build Main.cirka").unwrap().opts.opt_level, 2);
        assert_eq!(args("build -O1 Main.cirka").unwrap().opts.opt_level, 1);
    }
}
