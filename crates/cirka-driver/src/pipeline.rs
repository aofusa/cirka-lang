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
            unwind: false,
            error_format: ErrorFormat::Human,
            max_stack: MAX_STACK,
        }
    }
}

/// Runs the stage `what`; with `--time-passes`, prints how long it took
/// to stderr (a `timing` record with `--error-format=json`).
pub fn timed<T>(opts: &Options, what: &str, f: impl FnOnce() -> T) -> T {
    if !opts.time_passes {
        return f();
    }
    let start = std::time::Instant::now();
    let r = f();
    let secs = start.elapsed().as_secs_f64();
    match opts.error_format {
        ErrorFormat::Human => eprintln!("time: {secs:>9.3} s  {what}"),
        ErrorFormat::Json => eprintln!("{}", cirka_diagnostics::json::timing_json(what, secs)),
    }
    r
}

/// Result of a successful compilation.
pub struct Output {
    pub mir: cirka_mir::Module,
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
            cirka_core::opt::optimize_with_stats(&mut p)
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
    let llvm = timed(opts, "LLVM IR", || {
        cirka_codegen_llvm::emit(
            &m,
            cirka_codegen_llvm::Options {
                unwind: opts.unwind,
                ..opts.runtime.codegen_options()
            },
        )
    });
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

/// Links the LLVM IR of `out` into `exe`.
pub fn link(cfg: &Config, out: &Output, opts: &Options, exe: &Path) -> Result<(), Vec<Diagnostic>> {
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
        link_ir(cfg, &out.llvm, &opts.build_dir, exe, &nopts)
    })
    .map_err(|e| vec![Diagnostic::error(e)])
}
