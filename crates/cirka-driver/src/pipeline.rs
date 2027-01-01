//! The shared pipeline from common Core to an executable (01-architecture.md
//! §1): Core Lint → dead code and cleanups → Core optimizations → Core→MIR
//! → Perceus → MIR verifier → LLVM IR → clang + runtime. Intermediate
//! results go to `_build/`.

use crate::Config;
use crate::native::{NativeOptions, RuntimeKind, link_ir};
use cirka_core::Program;
use cirka_diagnostics::Diagnostic;
use cirka_diagnostics::json::ErrorFormat;
use std::path::{Path, PathBuf};

/// Stages that can be dumped with `--dump=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Core,
    CoreOpt,
    Mir,
    MirOpt,
    Llvm,
}

impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::Core,
        Stage::CoreOpt,
        Stage::Mir,
        Stage::MirOpt,
        Stage::Llvm,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Stage::Core => "core",
            Stage::CoreOpt => "core-opt",
            Stage::Mir => "mir",
            Stage::MirOpt => "mir-opt",
            Stage::Llvm => "llvm",
        }
    }

    /// File extension of the dump.
    pub fn ext(self) -> &'static str {
        match self {
            Stage::Core => "core",
            Stage::CoreOpt => "opt.core",
            Stage::Mir => "mir",
            Stage::MirOpt => "opt.mir",
            Stage::Llvm => "ll",
        }
    }

    pub fn from_name(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// What the frontend does with tests written in source files
/// (CirkaLang: 12-cirkalang.md §11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SourceTests {
    /// Remove them (`build`, `run`).
    #[default]
    Strip,
    /// Keep and check them (`check`).
    Check,
    /// Build a test executable (`test`): its `main` lists the tests with
    /// `--list` and runs test number N given as the argument `N`.
    Run,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub tests: SourceTests,
    /// 0: no Core optimizations, clang -O0; 1 / 2: optimizations.
    pub opt_level: u8,
    pub runtime: RuntimeKind,
    pub dumps: Vec<Stage>,
    /// Dumps of frontend stages (e.g. `rn`, `tt`), checked by the frontend;
    /// `all` requests every stage.
    pub frontend_dumps: Vec<String>,
    /// Options of the form `--name=value` that the common driver does not
    /// know (e.g. aCHC's `--ownership=`), in order; checked by the frontend.
    pub frontend_flags: Vec<String>,
    /// Directory for intermediate files (default `_build/<name>`).
    pub build_dir: PathBuf,
    pub link_args: Vec<String>,
    /// `--time-passes`: print how long each stage takes (stderr).
    pub time_passes: bool,
    /// Where the stage times are also kept, in the process, for a caller
    /// that measures the stages itself (the edit-run benchmark,
    /// FEAT-0309). `None` (the CLI): only `time_passes` prints them.
    pub timings: Option<Timings>,
    /// `--unwind`: the unwinding mode's code also without a `catch`
    /// (measuring its cost and testing it, 07-backend.md §2).
    pub unwind: bool,
    /// `--error-format=human|json`: diagnostics (and `--time-passes`) as
    /// text or as JSON lines on stderr (FEAT-0306, ADR-161).
    pub error_format: ErrorFormat,
    /// The largest stack that the Core optimizations and the passes after
    /// them may get when the program nests too deeply for the compiling
    /// thread ([`compile_core`], BUG-0069). A program that would need more
    /// is compiled without the Core optimizations, with a warning. Tests
    /// set it lower.
    pub max_stack: usize,
    /// `--interp`: the program runs on the MIR, so no LLVM IR is made
    /// ([`Output::llvm`] is empty) unless `--dump=llvm` asks for it
    /// (FEAT-0309).
    pub skip_llvm: bool,
    /// `--target=<triple>`: the target of the code (ADR-242). `None`:
    /// `CIRKA_TARGET`, else x86_64-unknown-linux-gnu ([`Options::target`]).
    pub target: Option<&'static cirka_codegen_llvm::Target>,
    /// `--emit=`: what `build` makes. A library (`obj`, `staticlib`,
    /// `cdylib`) is compiled in library mode (ADR-236).
    pub emit: crate::native::Emit,
    /// `build --emit-header <path.h>`: also write the C header of the
    /// program's exports there (FEAT-0313). The frontend makes the text
    /// ([`crate::cli::FrontendOutput::header`]); the driver writes it
    /// after the program compiled.
    pub emit_header: Option<PathBuf>,
}

/// The default of [`Options::max_stack`]: 8 GiB of address space, reserved
/// and not committed (the optimizations recurse over about 65,000 levels
/// of nesting on it).
pub const MAX_STACK: usize = 8 << 30;

impl Options {
    pub fn new(name: &str) -> Options {
        Options {
            tests: SourceTests::Strip,
            opt_level: 2,
            runtime: RuntimeKind::Release,
            dumps: Vec::new(),
            frontend_dumps: Vec::new(),
            frontend_flags: Vec::new(),
            build_dir: PathBuf::from("_build").join(name),
            link_args: Vec::new(),
            time_passes: false,
            timings: None,
            unwind: false,
            error_format: ErrorFormat::Human,
            max_stack: MAX_STACK,
            skip_llvm: false,
            target: None,
            emit: crate::native::Emit::Exe,
            emit_header: None,
        }
    }

    /// The target of the code: `--target`, else `CIRKA_TARGET`, else
    /// x86_64-unknown-linux-gnu (ADR-242). An unknown `CIRKA_TARGET` is an
    /// error that lists the supported targets.
    pub fn target(&self) -> Result<&'static cirka_codegen_llvm::Target, String> {
        match self.target {
            Some(t) => Ok(t),
            None => configured_target(&Config::from_env()),
        }
    }
}

/// The target `CIRKA_TARGET` names (`Config::target`).
pub fn configured_target(cfg: &Config) -> Result<&'static cirka_codegen_llvm::Target, String> {
    cirka_codegen_llvm::target::lookup(&cfg.target).map_err(|e| format!("CIRKA_TARGET: {e}"))
}

/// The diagnostics of the features of a program that the code generator
/// does not support for its target yet (FEAT-0053, FEAT-0054).
fn unsupported(us: Vec<cirka_codegen_llvm::Unsupported>) -> Vec<Diagnostic> {
    us.iter()
        .map(|u| Diagnostic::error(u.to_string()))
        .collect()
}

/// Whether a program can be linked for `target`: the target of this
/// machine (`host_target`, ADR-262), whose runtime and C library are here,
/// or x86_64-pc-windows-msvc when `CIRKA_WINDOWS_SDK_DIR` names the MSVC
/// CRT and the Windows SDK (clang and lld-link, ADR-283) or the layout has
/// the mingw-w64 sysroot (`Config::mingw_sysroot`, the mingw form, ADR-426:
/// clang and `ld.lld`), or a macOS target
/// when there is a macOS SDK (`SDKROOT` or the Open SDK of the installed
/// layout, `Config::macos_sdk`), whatever the machine: clang and `ld64.lld`
/// link it against the SDK's stubs (ADR-262, 23-distribution.md §5). Other
/// cross-linking needs a runtime and an SDK of the target: not yet.
pub fn linkable(cfg: &Config, target: &cirka_codegen_llvm::Target) -> bool {
    cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == target.triple)
        || (target.triple == crate::native::WINDOWS_TRIPLE
            && (cfg.windows_sdk_dir.is_some() || cfg.mingw_sysroot.is_some()))
        || (target.os == cirka_codegen_llvm::target::Os::MacOs && cfg.macos_sdk.is_some())
}

/// The error of a build that would link for a target without a runtime
/// ([`linkable`]): an executable (`--emit=exe`, `run`, `test`).
/// `--emit=llvm` and `--emit=obj` make the code of every target.
pub fn check_linkable(cfg: &Config, target: &cirka_codegen_llvm::Target) -> Result<(), String> {
    if linkable(cfg, target) {
        return Ok(());
    }
    if target.os == cirka_codegen_llvm::target::Os::MacOs {
        return Err(format!(
            "cannot link for target `{target}` without a macOS SDK: set SDKROOT to the \
             directory of one, or use an installation that has the Open SDK \
             (`lib/cirka/sysroot/macos/{sdk}`: the cross image, the Linux or macOS archive; \
             ADR-262); `--emit=llvm` and `--emit=obj` make its code without linking",
            sdk = crate::layout::OPEN_SDK_DIR
        ));
    }
    let windows = if target.triple == crate::native::WINDOWS_TRIPLE {
        " or, for this target, with an installation that has the mingw-w64 sysroot \
         (`lib/cirka/sysroot/x86_64-w64-mingw32`: the cross image or the Linux archive; \
         ADR-426), or with CIRKA_WINDOWS_SDK_DIR set to the MSVC CRT and Windows SDK \
         libraries (xwin's layout) and CIRKA_RUNTIME_DIR to the runtime of \
         `scripts/build-cross.sh windows --runtime` (ADR-283)"
    } else {
        ""
    };
    Err(format!(
        "cannot link for target `{target}` yet: programs link only for the target \
         of this machine ({host}; FEAT-0053, FEAT-0054){windows}; `--emit=llvm` and \
         `--emit=obj` make its code without linking",
        host = cirka_codegen_llvm::target::host_target().map_or("none", |h| h.triple)
    ))
}

/// The error of `run` and `test` for a target whose programs do not run on
/// this machine (a Windows executable linked on Linux, ADR-283): they are
/// built with `build` and run where they belong.
pub fn check_runnable(target: &cirka_codegen_llvm::Target) -> Result<(), String> {
    if cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == target.triple) {
        return Ok(());
    }
    Err(format!(
        "the programs of target `{target}` do not run on this machine: `build` makes \
         the executable, which runs on its own system"
    ))
}

/// Whether the outputs of `emit` can be made for `target` (ADR-242,
/// ADR-236): the LLVM IR and an object for every target, an executable
/// where it links ([`check_linkable`]), and the libraries (`staticlib`,
/// `cdylib`) for x86_64-unknown-linux-gnu only, also once other targets
/// link (libraries for them are outside Phase 2C).
pub fn check_emit(
    cfg: &Config,
    target: &cirka_codegen_llvm::Target,
    emit: crate::native::Emit,
) -> Result<(), String> {
    use crate::native::Emit;
    match emit {
        Emit::Llvm | Emit::Obj => Ok(()),
        Emit::Exe => check_linkable(cfg, target),
        Emit::Staticlib | Emit::Cdylib if target.is_default() => Ok(()),
        Emit::Staticlib | Emit::Cdylib => Err(format!(
            "`--emit={}` makes a library for x86_64-unknown-linux-gnu only, not for \
             target `{target}`: libraries for other targets are not supported \
             (`--emit=obj` makes an object of the program for it)",
            emit.name()
        )),
    }
}

/// Whether `emit` compiles the program in library mode for `target`
/// (ADR-236): a library on x86_64-unknown-linux-gnu only. On another
/// target `--emit=obj` is the object of the program's IR as for an
/// executable, which clang compiles for the target (ADR-242); the library
/// pipeline (the PIC runtime, `cirka_module_init`, `cirka_tls_addr`) is
/// the default target's.
pub fn library_mode(emit: crate::native::Emit, target: &cirka_codegen_llvm::Target) -> bool {
    emit.is_library() && target.is_default()
}

/// The output of `build` without `-o`: [`crate::native::Emit::default_output`],
/// with the object suffix of the target (`.obj` on Windows) for
/// `--emit=obj` on another target, and the executable's suffix of the
/// target (`<stem>.exe` on Windows, ADR-283). A name given with `-o` is
/// used as it is, also on Windows.
pub fn default_output(opts: &Options, stem: &str) -> PathBuf {
    match opts.target() {
        Ok(t) if opts.emit == crate::native::Emit::Obj && !t.is_default() => {
            PathBuf::from(t.obj_name(stem))
        }
        Ok(t) if opts.emit == crate::native::Emit::Exe => PathBuf::from(t.exe_name(stem)),
        _ => opts.emit.default_output(stem),
    }
}

/// The object of the IR `ir` for the target `target` (`--emit=obj` on a
/// target other than the default): `clang --target=<triple> -c`, with no
/// runtime and no link.
fn cross_object(
    cfg: &Config,
    ir: &str,
    work: &Path,
    obj: &Path,
    opt_level: u8,
    target: &cirka_codegen_llvm::Target,
) -> Result<(), String> {
    std::fs::create_dir_all(work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    let ll = work.join("out.ll");
    std::fs::write(&ll, ir).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
    crate::native::check_clang_version(&cfg.clang)?;
    let out = std::process::Command::new(&cfg.clang)
        .args(crate::native::llvm_opt_args(opt_level))
        .args(crate::native::clang_target_args(&cfg.clang, target.triple))
        .arg("-c")
        .arg(&ll)
        .arg("-o")
        .arg(obj)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed:\n{}",
            cfg.clang,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// Stage times kept in the process ([`Options::timings`]), in the order
/// the stages ended: what `--time-passes` prints, for a caller that reads
/// them (FEAT-0309). Clones share one record.
#[derive(Clone, Debug, Default)]
pub struct Timings(std::sync::Arc<std::sync::Mutex<Vec<(String, f64)>>>);

impl Timings {
    pub fn new() -> Timings {
        Timings::default()
    }

    /// Adds that the stage `stage` took `seconds`.
    pub fn record(&self, stage: &str, seconds: f64) {
        if let Ok(mut v) = self.0.lock() {
            v.push((stage.to_string(), seconds));
        }
    }

    /// The stages recorded so far (stage, seconds), emptying the record.
    pub fn take(&self) -> Vec<(String, f64)> {
        self.0
            .lock()
            .map(|mut v| std::mem::take(&mut *v))
            .unwrap_or_default()
    }
}

/// Reports that the stage `what` took `secs` seconds: with
/// `--time-passes`, on stderr (a `timing` record with
/// `--error-format=json`); in [`Options::timings`] when it is set.
pub fn report_time(opts: &Options, what: &str, secs: f64) {
    if let Some(t) = &opts.timings {
        t.record(what, secs);
    }
    if !opts.time_passes {
        return;
    }
    match opts.error_format {
        ErrorFormat::Human => eprintln!("time: {secs:>9.3} s  {what}"),
        ErrorFormat::Json => eprintln!("{}", cirka_diagnostics::json::timing_json(what, secs)),
    }
}

/// Runs the stage `what` and reports how long it took ([`report_time`]).
pub fn timed<T>(opts: &Options, what: &str, f: impl FnOnce() -> T) -> T {
    if !opts.time_passes && opts.timings.is_none() {
        return f();
    }
    let start = std::time::Instant::now();
    let r = f();
    report_time(opts, what, start.elapsed().as_secs_f64());
    r
}

/// Result of a successful compilation.
#[derive(Clone)]
pub struct Output {
    pub mir: cirka_mir::Module,
    /// Empty when the options skip it (`Options::skip_llvm`).
    pub llvm: String,
    /// Warnings of the passes after the front end (the program was
    /// compiled without the Core optimizations, [`compile_core`]).
    pub warnings: Vec<Diagnostic>,
    /// What the Core optimizations did; `None` without them (`-O0`).
    pub core_stats: Option<cirka_core::opt::Stats>,
    /// The stack of the thread that the Core optimizations and the passes
    /// after them ran on, when the program nested too deeply for the
    /// compiling thread ([`compile_core`]); `None` when they ran on it.
    pub stack: Option<usize>,
}

fn to_ice(d: Diagnostic) -> Diagnostic {
    Diagnostic::ice(d.message)
}

/// Writes the dump of `stage` when it was requested (`text` is only
/// printed then).
fn dump(
    opts: &Options,
    stage: Stage,
    name: &str,
    text: impl FnOnce() -> String,
) -> Result<(), Vec<Diagnostic>> {
    if !opts.dumps.contains(&stage) {
        return Ok(());
    }
    let p = opts.build_dir.join(format!("{name}.{}", stage.ext()));
    write_file(&p, &text())
}

/// Writes the dump of a frontend stage to `<build_dir>/<name>.<ext>` when
/// it was requested with `--dump=<stage>` (or `--dump=all`).
pub fn dump_frontend(
    opts: &Options,
    stage: &str,
    name: &str,
    ext: &str,
    text: impl FnOnce() -> String,
) -> Result<(), Vec<Diagnostic>> {
    if !opts.frontend_dumps.iter().any(|s| s == stage || s == "all") {
        return Ok(());
    }
    write_file(&opts.build_dir.join(format!("{name}.{ext}")), &text())
}

fn write_file(p: &Path, text: &str) -> Result<(), Vec<Diagnostic>> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| {
            vec![Diagnostic::error(format!(
                "cannot create {}: {e}",
                d.display()
            ))]
        })?;
    }
    std::fs::write(p, text).map_err(|e| {
        vec![Diagnostic::error(format!(
            "cannot write {}: {e}",
            p.display()
        ))]
    })
}

/// Where the Core a front end made is linted (ADR-214). A failure is an
/// ICE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrontendLints {
    /// The whole program, the libraries included, by the front end right
    /// after making it (`Core lint (whole program)`).
    pub whole_program: bool,
    /// What can run, by [`compile_core`] after `Core cleanups`
    /// (`Core lint (after cleanups)`).
    pub after_cleanups: bool,
}

/// [`FrontendLints`] of a build with or without `debug_assertions`: a
/// debug build lints both, a release build only what can run.
pub fn frontend_lints(debug_assertions: bool) -> FrontendLints {
    FrontendLints {
        whole_program: debug_assertions,
        after_cleanups: true,
    }
}

/// [`frontend_lints`] of this build.
pub fn build_frontend_lints() -> FrontendLints {
    frontend_lints(cfg!(debug_assertions))
}

/// Core → LLVM IR. `user_core` is true when the Core came from a `.core`
/// file: it is linted here (Lint errors are user errors). A frontend lints
/// the Core it produces itself (a failure is an ICE), so it is not linted
/// twice (FEAT-0255). The Core optimizations and the passes after them
/// run on a thread with a stack sized for the program when it nests too
/// deeply for the stack the current thread has left (BUG-0069,
/// 01-architecture.md §4).
pub fn compile_core(
    p: Program,
    name: &str,
    opts: &Options,
    user_core: bool,
) -> Result<Output, Vec<Diagnostic>> {
    let mut p = p;
    dump(opts, Stage::Core, name, || cirka_core::print_program(&p))?;
    if user_core {
        let errs = timed(opts, "Core lint", || cirka_core::lint::lint_program(&p));
        if !errs.is_empty() {
            return Err(errs);
        }
    }
    // Every build, unoptimized ones too, drops the library code `main`
    // never uses, then replaces each `cleanup` (MIR has none) by what the
    // rest of the program needs (06-ir.md §1.8).
    timed(opts, "Core cleanups", || {
        cirka_core::opt::resolve_cleanups(&mut p)
    })
    .map_err(|e| vec![to_ice(e)])?;
    // A frontend lints its whole Core in debug builds only; what runs is
    // linted here in every build (ADR-214). A failure is an ICE.
    if !user_core && build_frontend_lints().after_cleanups {
        let errs = timed(opts, "Core lint (after cleanups)", || {
            cirka_core::lint::lint_program(&p)
        });
        if !errs.is_empty() {
            return Err(errs
                .into_iter()
                .map(|d| Diagnostic::ice(format!("Core Lint after cleanups: {}", d.message)))
                .collect());
        }
    }
    // One level less than the optimizations will find left in their
    // frame below this one.
    let deep = match cirka_core::opt::levels_in_place() {
        Some(l) if opts.opt_level > 0 => cirka_core::opt::deeper_than(&p, l.saturating_sub(1)),
        _ => None,
    };
    if let Some(deep) = deep {
        // The optimizations recurse over expressions unguarded and need
        // more stack per level than the front end (BUG-0069): a program
        // too deep for this thread goes on to a thread with a stack sized
        // for its depth (reserved, not committed), which keeps the
        // optimizations and gives the passes after them the same room.
        let size = cirka_core::opt::stack_for_depth(deep.depth);
        if size <= opts.max_stack {
            let mut slot = Some(p);
            let ran = std::thread::scope(|s| {
                let h = std::thread::Builder::new()
                    .stack_size(size)
                    .spawn_scoped(s, || {
                        cirka_diagnostics::stack::set_budget(size);
                        let p = slot.take().expect("the program is moved once");
                        optimize_and_emit(p, name, opts)
                    })
                    .ok()?;
                Some(h.join())
            });
            match ran {
                Some(Ok(out)) => {
                    return out.map(|o| Output {
                        stack: Some(size),
                        ..o
                    });
                }
                // An ICE; the hook has reported it on that thread.
                Some(Err(panic)) => std::panic::resume_unwind(panic),
                // The thread could not be made: below, without the
                // optimizations if the program is still too deep.
                None => p = slot.take().expect("the thread did not start"),
            }
        }
    }
    optimize_and_emit(p, name, opts)
}

/// The Core optimizations (or, at `-O0`, what replaces them) and the
/// passes after them, on the current thread. A program that nests too
/// deeply for the optimizations to recurse over within the stack left
/// is compiled without them, with a warning (BUG-0069).
fn optimize_and_emit(
    mut p: Program,
    name: &str,
    opts: &Options,
) -> Result<Output, Vec<Diagnostic>> {
    let mut warnings = Vec::new();
    let core_stats = if opts.opt_level > 0 {
        let st = timed(opts, "Core optimizations", || {
            if opts.time_passes || opts.timings.is_some() {
                cirka_core::opt::optimize_reporting(&mut p, &mut |pass: &str, secs: f64| {
                    report_time(opts, &format!("Core opt: {pass}"), secs)
                })
            } else {
                cirka_core::opt::optimize_with_stats(&mut p)
            }
        })
        .map_err(|e| vec![to_ice(e)])?;
        if let Some(deep) = &st.too_deep {
            warnings.push(too_deep_warning(deep));
        }
        Some(st)
    } else {
        // The optimizations give every top-level action the state token;
        // without them, those without parameters still get it: as CAFs
        // they would keep the actions they have run (BUG-0067).
        timed(opts, "IO actions", || cirka_core::io::split_actions(&mut p))
            .map_err(|e| vec![to_ice(e)])?;
        None
    };
    dump(opts, Stage::CoreOpt, name, || cirka_core::print_program(&p))?;
    let mut m = timed(opts, "Core to MIR", || cirka_mir::lower::lower_program(&p))?;
    dump(opts, Stage::Mir, name, || cirka_mir::print_module(&m))?;
    timed(opts, "Perceus", || cirka_mir::perceus::run(&mut m));
    dump(opts, Stage::MirOpt, name, || cirka_mir::print_module(&m))?;
    let errs = timed(opts, "MIR verifier", || {
        cirka_mir::verify::verify_module(&m)
    });
    if !errs.is_empty() {
        return Err(errs.into_iter().map(to_ice).collect());
    }
    let llvm = if opts.skip_llvm && !opts.dumps.contains(&Stage::Llvm) {
        String::new()
    } else {
        let target = opts.target().map_err(|e| vec![Diagnostic::error(e)])?;
        check_emit(&Config::from_env(), target, opts.emit)
            .map_err(|e| vec![Diagnostic::error(e)])?;
        timed(opts, "LLVM IR", || {
            cirka_codegen_llvm::emit_for(
                &m,
                cirka_codegen_llvm::Options {
                    unwind: opts.unwind,
                    library: library_mode(opts.emit, target),
                    ..opts.runtime.codegen_options()
                },
                target,
            )
        })
        .map_err(unsupported)?
    };
    dump(opts, Stage::Llvm, name, || llvm.clone())?;
    Ok(Output {
        mir: m,
        llvm,
        warnings,
        core_stats,
        stack: None,
    })
}

/// The warning that the program was compiled without the Core
/// optimizations because `deep` nests too deeply (BUG-0069). Uncoded: the
/// shared base has no range of diagnostic codes.
pub fn too_deep_warning(deep: &cirka_core::opt::Deepest) -> Diagnostic {
    Diagnostic::warning(format!(
        "the program was compiled without the Core optimizations: `{}` nests {} levels deep, \
         more than they can recurse over on the stack the compiler could get",
        deep.binding, deep.depth
    ))
    .with_note(
        "a long list literal, chain of operators or `do` block nests as deeply as it is long; \
         splitting it into definitions of their own keeps the optimizations",
    )
}

/// Links the LLVM IR of `out` into `exe`, or into the library of
/// `opts.emit` (ADR-236), for the target of `opts` (which must link here:
/// [`check_linkable`]). `Ok` holds the warnings of the Windows link (what its
/// tools said while they succeeded, BUG-0352): empty for the other targets.
pub fn link(
    cfg: &Config,
    out: &Output,
    opts: &Options,
    exe: &Path,
) -> Result<Vec<Diagnostic>, Vec<Diagnostic>> {
    let target = opts.target().map_err(|e| vec![Diagnostic::error(e)])?;
    check_emit(cfg, target, opts.emit).map_err(|e| vec![Diagnostic::error(e)])?;
    // `--emit=obj` for another target: round 1's path (the program's IR
    // compiled by clang for the target) wins over the library pipeline,
    // which is the default target's ([`library_mode`]).
    if opts.emit == crate::native::Emit::Obj && !library_mode(opts.emit, target) {
        return timed(opts, "LLVM", || {
            cross_object(
                cfg,
                &out.llvm,
                &opts.build_dir,
                exe,
                opts.opt_level.min(3),
                target,
            )
            .map(|()| Vec::new())
        })
        .map_err(|e| vec![Diagnostic::error(e)]);
    }
    // The parts of the target (runtime, sysroot, linker) are checked before
    // the link, which would fail without saying why (23-distribution.md §7).
    // The host triple is skipped; a macOS target off a Mac reaches it with
    // the SDK ([`linkable`]) and needs its runtime in `CIRKA_RUNTIME_DIR` or
    // the layout; Windows needs its runtime (what `find_runtime` finds, from
    // `CIRKA_RUNTIME_DIR` or the layout, of the build's runtime kind) and,
    // without `CIRKA_WINDOWS_SDK_DIR`, the mingw-w64 sysroot (FEAT-0351); the
    // msvc form is not checked.
    crate::layout::check_target_parts(
        cfg,
        crate::layout::Layout::current().as_ref(),
        target.triple,
        opts.runtime,
    )
    .map_err(|e| vec![Diagnostic::error(e)])?;
    // clang gets the triple of the IR (`--target` over `CIRKA_TARGET`).
    let cfg = &Config {
        target: target.triple.to_string(),
        ..cfg.clone()
    };
    let nopts = NativeOptions {
        opt_level: opts.opt_level.min(3),
        runtime: opts.runtime,
        link_args: opts
            .link_args
            .iter()
            .cloned()
            .chain(crate::native::lib_args(&out.mir.libs))
            .collect(),
        unwind: opts.unwind,
    };
    timed(opts, "LLVM and linking", || {
        if opts.emit.is_library() {
            let exports: Vec<String> = out.mir.exports.iter().map(|x| x.symbol.clone()).collect();
            crate::native::link_library(
                cfg,
                &out.llvm,
                &opts.build_dir,
                exe,
                opts.emit,
                &nopts,
                &exports,
            )
            .map(|()| Vec::new())
        } else {
            link_ir(cfg, &out.llvm, &opts.build_dir, exe, &nopts)
        }
    })
    .map(link_warnings)
    .map_err(|e| vec![Diagnostic::error(e)])
}

/// What the Windows link said ([`crate::native::linker_said`]) as warning
/// diagnostics: no code, no source span, and no effect on the exit code
/// (BUG-0352). Both error formats report them like any warning.
pub fn link_warnings(said: Vec<String>) -> Vec<Diagnostic> {
    said.into_iter().map(Diagnostic::warning).collect()
}

/// What the link of a C host needs besides the library (ADR-236,
/// 08-ffi.md §10): `--emit=obj` and `staticlib` do not link the program's
/// C libraries or the linker arguments (a `cdylib` does), and libm comes
/// before the Cirka object or archive too (BUG-0154). `None` for the other
/// outputs.
pub fn host_link_note(cfg: &Config, out: &Output, opts: &Options, lib: &Path) -> Option<String> {
    // The object of another target has no runtime to name (`library_mode`).
    if !opts.target().is_ok_and(|t| library_mode(opts.emit, t)) {
        return None;
    }
    let mut flags = vec!["-lm".to_string(), lib.display().to_string()];
    match opts.emit {
        crate::native::Emit::Obj => flags.push(
            crate::native::find_pic_runtime(cfg, opts.runtime)
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| {
                    // Not built yet: where `scripts/build-runtime.sh` puts
                    // the flavour (the debug one for `--runtime=debug`).
                    let (target, _) = opts.runtime.pic_dirs().unwrap_or(("target/rt-pic", "pic"));
                    format!("<{target}/release/libcirka_rt.a>")
                }),
        ),
        crate::native::Emit::Staticlib => {}
        _ => return None,
    }
    flags.extend(opts.link_args.iter().cloned());
    flags.extend(crate::native::lib_args(&out.mir.libs));
    flags.extend(["-lm".to_string(), "-lpthread".to_string()]);
    Some(format!("link the host with: {}", flags.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The warnings of the Windows link have no span and no code, and are
    /// reported as any warning in both error formats (BUG-0352).
    #[test]
    fn the_windows_link_warnings_are_reported_in_both_formats() {
        use cirka_diagnostics::json::{Emitter, ErrorFormat};
        let said = crate::native::linker_said(
            "mingw form, run 3 of 3, linking",
            "ld.lld: warning: too narrow\n",
        );
        let ds = link_warnings(said);
        assert_eq!(ds.len(), 1);
        assert!(!ds[0].is_error());
        assert!(ds[0].primary_span().is_none());
        assert!(ds[0].code.is_none());
        let sm = cirka_diagnostics::SourceMap::new();
        let mut human = Emitter::buffered(ErrorFormat::Human, cirka_diagnostics::Style::Plain);
        human.emit_all(&ds, &sm);
        assert_eq!(
            human.take_output(),
            "warning: the Windows link (mingw form, run 3 of 3, linking) said: \
             ld.lld: warning: too narrow\n"
        );
        let mut json = Emitter::buffered(ErrorFormat::Json, cirka_diagnostics::Style::Plain);
        json.emit_all(&ds, &sm);
        assert_eq!(
            json.take_output(),
            "{\"type\":\"diagnostic\",\"code\":null,\"severity\":\"warning\",\"message\":\
             \"the Windows link (mingw form, run 3 of 3, linking) said: ld.lld: warning: too narrow\",\
             \"labels\":[],\"notes\":[],\"help\":[],\"suggestions\":[]}\n"
        );
    }

    /// `Options::timings` keeps the stage times without `--time-passes`,
    /// in the order the stages ran, and clones of it share the record.
    #[test]
    fn stage_times_are_kept_in_the_process() {
        let p =
            cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)").unwrap();
        let mut opts = Options::new("timings");
        opts.skip_llvm = true;
        let t = Timings::new();
        opts.timings = Some(t.clone());
        let out = compile_core(p, "timings", &opts, true).unwrap();
        assert!(out.llvm.is_empty());
        let stages: Vec<String> = t
            .take()
            .into_iter()
            .map(|(s, _)| s)
            .filter(|s| !s.starts_with("Core opt: "))
            .collect();
        assert_eq!(
            stages,
            [
                "Core lint",
                "Core cleanups",
                "Core optimizations",
                "Core to MIR",
                "Perceus",
                "MIR verifier"
            ]
        );
        assert!(t.take().is_empty());
        report_time(&opts, "elsewhere", 0.5);
        assert_eq!(t.take(), [("elsewhere".to_string(), 0.5)]);
    }

    /// The note of `--emit=staticlib` names what the host's link needs:
    /// libm first, the archive, the program's linker arguments, libm and
    /// pthread (ADR-236, BUG-0154); that of `obj` also the runtime of its
    /// flavour; none for the other outputs.
    #[test]
    fn host_link_note_of_a_staticlib() {
        let p =
            cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)").unwrap();
        let mut opts = Options::new("note");
        opts.skip_llvm = true;
        let out = compile_core(p, "note", &opts, true).unwrap();
        opts.link_args = vec!["-L/opt/z".into(), "-lz".into()];
        let cfg = Config::default();
        let lib = Path::new("libnote.a");
        for e in [
            crate::native::Emit::Exe,
            crate::native::Emit::Llvm,
            crate::native::Emit::Cdylib,
        ] {
            opts.emit = e;
            assert_eq!(host_link_note(&cfg, &out, &opts, lib), None, "{e:?}");
        }
        opts.emit = crate::native::Emit::Staticlib;
        assert_eq!(
            host_link_note(&cfg, &out, &opts, lib).as_deref(),
            Some("link the host with: -lm libnote.a -L/opt/z -lz -lm -lpthread")
        );
        // `obj` also names the runtime's library flavour of `--runtime=`,
        // built or not.
        opts.emit = crate::native::Emit::Obj;
        for (kind, debug) in [(RuntimeKind::Release, false), (RuntimeKind::Debug, true)] {
            opts.runtime = kind;
            let note = host_link_note(&cfg, &out, &opts, lib).unwrap();
            assert!(
                note.starts_with("link the host with: -lm libnote.a "),
                "{note}"
            );
            assert_eq!(note.contains("pic-debug"), debug, "{note}");
            assert!(note.ends_with(" -L/opt/z -lz -lm -lpthread"), "{note}");
        }
        // The object of another target is not a library: no runtime to
        // name (`library_mode`).
        opts.target = cirka_codegen_llvm::target::find("x86_64-apple-darwin");
        assert_eq!(host_link_note(&cfg, &out, &opts, lib), None);
    }

    /// ADR-214: a debug build lints the front end's whole Core and what
    /// can run; a release build only what can run.
    #[test]
    fn frontend_core_lints_by_build() {
        assert_eq!(
            frontend_lints(true),
            FrontendLints {
                whole_program: true,
                after_cleanups: true,
            }
        );
        assert_eq!(
            frontend_lints(false),
            FrontendLints {
                whole_program: false,
                after_cleanups: true,
            }
        );
        assert_eq!(
            build_frontend_lints(),
            frontend_lints(cfg!(debug_assertions))
        );
    }

    /// The Core of a front end is linted right after `Core cleanups`, in
    /// every build; a `.core` input before them instead.
    #[test]
    fn frontend_core_is_linted_after_cleanups() {
        let stages = |user_core: bool| {
            let p = cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)")
                .unwrap();
            let mut opts = Options::new("lints");
            opts.skip_llvm = true;
            let t = Timings::new();
            opts.timings = Some(t.clone());
            compile_core(p, "lints", &opts, user_core).unwrap();
            t.take()
                .into_iter()
                .map(|(s, _)| s)
                .take(2)
                .collect::<Vec<String>>()
        };
        assert_eq!(
            stages(false),
            ["Core cleanups", "Core lint (after cleanups)"]
        );
        assert_eq!(stages(true), ["Core lint", "Core cleanups"]);
    }

    /// The check of the target's parts before the link (FEAT-0351): for
    /// Windows without `CIRKA_WINDOWS_SDK_DIR` it needs the mingw-w64
    /// sysroot of the installation and counts a runtime from
    /// `CIRKA_RUNTIME_DIR` as present; with the SDK directory it checks no
    /// parts (the msvc form keeps its own errors), and the link goes on (here
    /// it stops at a clang that is not there, which no test runs).
    #[test]
    fn the_windows_link_counts_the_runtime_of_the_environment() {
        let win = cirka_codegen_llvm::target::lookup(crate::native::WINDOWS_TRIPLE).unwrap();
        if cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == win.triple) {
            return;
        }
        let p =
            cirka_core::parse_program(cirka_diagnostics::FileId(0), "(def main Int# 7)").unwrap();
        let mut opts = Options::new("win-parts");
        opts.skip_llvm = true;
        opts.target = Some(win);
        // The msvc case below writes `out.ll` before its clang fails to run.
        let dir = std::env::temp_dir().join(format!("cirka-win-parts-{}", std::process::id()));
        opts.build_dir = dir.clone();
        let out = compile_core(p, "win-parts", &opts, true).unwrap();
        let exe = Path::new("/nonexistent/cirka-win-parts.exe");
        let base = Config {
            clang: "/nonexistent/cirka-test-clang".to_string(),
            runtime_dir: Some(PathBuf::from("/nonexistent/cirka-rt")),
            ..Config::default()
        };
        let messages = |r: Result<Vec<Diagnostic>, Vec<Diagnostic>>| {
            r.unwrap_err()
                .into_iter()
                .map(|d| d.message)
                .collect::<Vec<_>>()
                .join("\n")
        };
        // The mingw form: the runtime is named, the sysroot of the
        // installation (this test binary is in none) is not there.
        let mingw = Config {
            mingw_sysroot: Some(PathBuf::from("/nonexistent/sysroot")),
            ..base.clone()
        };
        let e = messages(link(&mingw, &out, &opts, exe));
        assert!(
            e.contains("contain: lib/cirka/sysroot/x86_64-w64-mingw32 (or CIRKA_WINDOWS_SDK_DIR"),
            "{e}"
        );
        assert!(!e.contains("lib/cirka/rt/"), "{e}");
        // The msvc form: no parts are checked, so the link goes on past the check.
        let msvc = Config {
            windows_sdk_dir: Some(PathBuf::from("/nonexistent/xwin")),
            ..base
        };
        let e = messages(link(&msvc, &out, &opts, exe));
        assert!(!e.contains("needs parts"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
