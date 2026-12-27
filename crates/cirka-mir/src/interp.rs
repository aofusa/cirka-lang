//! MIR reference interpreter (06-ir.md §2.4).
//!
//! It mirrors the native runtime's semantics exactly (allocation, RC,
//! eval/apply, thunk update) so that native runs can be compared with it:
//! the program output *and* the number of allocations / frees must match.
//! It detects use after free, double free and leaks.

use crate::ir::*;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

/// The bytecode VM (06-ir.md §2.6, FEAT-1035): a child of this module, so
/// that it shares the machine (heap, object model, reference counting,
/// eval/apply, exceptions and runtime functions) and replaces only the
/// execution of function bodies.
#[path = "vm.rs"]
pub mod vm;

/// The operating system layer of the standard library (directories,
/// metadata, the working directory, child processes; FEAT-1035), a child
/// of this module as `vm` is.
#[cfg(unix)]
#[path = "os.rs"]
mod os;

/// Where there is no `os.rs` (Windows): the same names, unsupported.
#[cfg(not(unix))]
#[path = "os_stub.rs"]
mod os;

/// The runtime functions of the dense arrays (19-dense-simd.md §8.7), a
/// child of this module as `vm` is.
#[path = "interp_dense.rs"]
mod dense;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    I(i64),
    F(f64),
    P(u32),
    /// A null pointer (an unused reuse token).
    Null,
}

impl Val {
    fn int(self) -> i64 {
        match self {
            Val::I(i) => i,
            Val::F(f) => f.to_bits() as i64,
            Val::P(p) => p as i64 + 1,
            Val::Null => 0,
        }
    }
    fn float(self) -> f64 {
        match self {
            Val::F(f) => f,
            Val::I(i) => f64::from_bits(i as u64),
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug)]
enum Payload {
    Con,
    Bytes(Vec<u8>),
    /// Closure / thunk code.
    Code(usize),
    Array,
    /// A thunk whose evaluation raised: its one field is the exception,
    /// raised again when it is forced (05-runtime.md §6.4).
    Raised,
    /// A dense array (`DENSE`, 19-dense-simd.md §5): its element code and
    /// its data in stored form (`interp_dense.rs`).
    Dense {
        code: u16,
        data: Vec<u8>,
    },
}

#[derive(Clone, Debug)]
struct Obj {
    /// 0 = immortal (static).
    rc: i64,
    kind: u8,
    tag: u32,
    fields: Vec<Val>,
    payload: Payload,
    freed: bool,
    /// Size in bytes as the native runtime would allocate it.
    size: usize,
}

/// Allocation statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub allocs: u64,
    pub frees: u64,
    pub max_live: u64,
    pub reuses: u64,
    /// Executed dup/drop operations (on pointers).
    pub rc_ops: u64,
    /// Executed instructions (a machine-independent measure of the work
    /// done, compared by the zero-cost tests of FEAT-0061).
    pub steps: u64,
    /// Copies of shared arrays made by in-place updates (`bytes_unique`,
    /// `array_unique`): the native runtime's `array_copies`.
    pub array_copies: u64,
}

/// Result of running a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub stdout: String,
    pub stderr: String,
    /// The exit status, by the runtime's rule (05-runtime.md §7): an exit
    /// code outside 0..=255 is 255, and a signal that ended the program
    /// (`cirka_exit_signal`) is 128 + its number.
    pub exit_code: i32,
    pub stats: Stats,
    /// Objects still alive at exit (excluding statics and CAF results).
    pub leaked: u64,
    /// Whether the program ended with everything cleaned up: `main`
    /// returned, or an uncaught exception unwound to it (FEAT-0040). Not
    /// after `exit`, nor after an error that ends the program where it
    /// happens (05-runtime.md §6.1): then live objects are not leaks.
    pub orderly: bool,
}

/// Why a run ended without an exit code (FEAT-0309): what [`execute_with`]
/// returns instead of a [`RunResult`]. The text of each is what
/// [`execute`] gives as its error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunError {
    /// The program needs what only a native build has (a thread, the event
    /// loop, a C callback, ...): the message names the native build.
    Unsupported(String),
    /// A memory error of the program that the machine detected (use after
    /// free, double free, a null pointer given to C). `stdout` and `stderr`
    /// are the output so far when the run kept its output (a captured
    /// run); a streamed run has written it already.
    Fault {
        what: String,
        stdout: Option<String>,
        stderr: Option<String>,
    },
    /// A library that the program's `extern` blocks link cannot be
    /// loaded: an error of the environment (the message names the
    /// library).
    Library(String),
    /// The program recursed deeper than the machine's stack allows
    /// (native code: `stack overflow`, exit status 2). The output before
    /// it, when the run kept it (captured; empty when streamed).
    StackOverflow { stdout: String, stderr: String },
    /// The host refused the memory the program asked for (`malloc` of a C
    /// string failed): native code says `out of memory` and exits with 2.
    /// The output before it, when the run kept it.
    OutOfMemory { stdout: String, stderr: String },
    /// The thread of the run cannot be created (the stack size, from
    /// `CIRKA_STACK_SIZE`, is more than the host gives): native code says
    /// `cannot create the main thread` and exits with 2.
    Thread(String),
    /// The machine itself failed: malformed MIR (an unknown function, a
    /// wrong operand), no `main`, a panic of the host.
    Internal(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Unsupported(m)
            | RunError::Library(m)
            | RunError::Thread(m)
            | RunError::Internal(m) => f.write_str(m),
            RunError::OutOfMemory { .. } => f.write_str("out of memory"),
            RunError::Fault { what, stdout, .. } => {
                write!(f, "memory fault: {what}")?;
                match stdout {
                    Some(out) => write!(f, "\nstdout so far:\n{out}"),
                    None => Ok(()),
                }
            }
            RunError::StackOverflow { .. } => f.write_str("stack overflow"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<RunError> for String {
    fn from(e: RunError) -> String {
        e.to_string()
    }
}

/// The default size of the stack of the thread that runs a program: twice
/// the native runtime's (512M), as the machine's frames are larger.
/// `CIRKA_STACK_SIZE` sets it, as it does for a native program.
const RUN_STACK: usize = 1 << 30;

/// The stack size of a run: `CIRKA_STACK_SIZE` (a number with an optional
/// `k`, `m` or `g`, as the native runtime reads it, at least 1M), else
/// [`RUN_STACK`].
fn run_stack_size() -> usize {
    std::env::var("CIRKA_STACK_SIZE")
        .ok()
        .and_then(|v| parse_size(&v))
        .unwrap_or(RUN_STACK)
        .max(1 << 20)
}

/// A size such as `512M` (the native runtime's `parse_size`).
fn parse_size(s: &str) -> Option<usize> {
    let (digits, mult) = match s.as_bytes().last()? {
        b'k' | b'K' => (&s[..s.len() - 1], 1usize << 10),
        b'm' | b'M' => (&s[..s.len() - 1], 1 << 20),
        b'g' | b'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()?.checked_mul(mult)
}

/// What is left unused of a stack of `size` bytes when the program
/// recurses too deep: the machine stops that far from its end
/// (`Interp::check_stack`), so that what a call does between two checks
/// (runtime functions, the clean-up after the error) still fits.
fn stack_margin(size: usize) -> usize {
    (64 << 20).min(size / 4)
}

/// The fault of a `malloc` that failed or returned NULL
/// (`RunError::OutOfMemory`).
const OUT_OF_MEMORY: &str = "malloc failed";

/// Whether the fault message `msg` is a memory error of the program (use
/// after free, double free, a null pointer given to C) and not an error
/// of the machine (malformed MIR).
fn is_memory_error(msg: &str) -> bool {
    msg.starts_with("use after free")
        || msg.starts_with("double free")
        || msg.starts_with("cycle root")
        || crate::ffi::is_memory_error(msg)
}

/// The standard streams of a streamed run (06-ir.md §2.7, FEAT-1035):
/// the program reads its input from `stdin` as it asks for it and writes
/// its output to `stdout` and `stderr` as the native runtime would, for
/// interactive programs and the REPL.
pub struct Streams {
    pub stdin: Box<dyn std::io::Read + Send>,
    pub stdout: Box<dyn std::io::Write + Send>,
    pub stderr: Box<dyn std::io::Write + Send>,
    /// Whether stdin, stdout and stderr are terminals: the buffering modes
    /// of aCHC's handles start as the native runtime's (`cirka_std_mode`:
    /// line for a terminal, else block; none for stderr).
    pub terminal: [bool; 3],
}

/// Where the standard streams of a run go.
pub enum Io<'a> {
    /// The input is these bytes, and the output is kept in the
    /// [`RunResult`] (the tests compare it).
    Captured(&'a [u8]),
    /// Streamed: the output reaches the writers when the native runtime
    /// would write it, and the [`RunResult`]'s `stdout` and `stderr` are
    /// empty.
    Streamed(Streams),
}

/// How a program runs without a native build (06-ir.md §2.7, FEAT-1035).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunMode {
    /// The bytecode VM (`vm`): fast; freed heap slots are used again, so a
    /// use after free is not always detected.
    #[default]
    Fast,
    /// The reference interpreter: every check (use after free, double
    /// free, leaks, allocation counts).
    Safe,
}

impl RunMode {
    /// The mode named `s` (`fast` or `safe`).
    pub fn parse(s: &str) -> Option<RunMode> {
        match s {
            "fast" => Some(RunMode::Fast),
            "safe" => Some(RunMode::Safe),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            RunMode::Fast => "fast",
            RunMode::Safe => "safe",
        }
    }
}

/// The size of the native runtime's stdout buffer: a streamed run writes
/// the output out when this much is pending (`io.rs` of `cirka-runtime`).
const OUT_BUF: usize = 1 << 16;

/// The `errno` of a write whose reader is gone.
const EPIPE: i64 = 32;

/// A runtime error detected by the interpreter (memory safety violation).
#[derive(Debug)]
struct Fault(String);

/// A synchronization operation that would wait forever (GHC's
/// `BlockedIndefinitelyOnMVar`; the native runtime's message).
const BLOCKED: &str = "thread blocked indefinitely in an MVar operation";

/// Whether two values are the same object (`cirka_mutvar_cas`).
fn same_ptr(a: Val, b: Val) -> bool {
    matches!((a, b), (Val::P(x), Val::P(y)) if x == y)
}

enum Exit {
    Fault(Fault),
    /// An error that ends the program where it happens: any error when
    /// the program does not catch exceptions, and internal errors.
    Panic(String),
    /// An exception being raised (FEAT-0040): its value, owned.
    Raise(Val),
    /// An exception raised in a program that does not unwind them, when
    /// the program has an uncaught-exception hook and the value (owned) is
    /// not a message of the runtime: the program ends there, as for
    /// `Panic`, once `run_main` has called the hook with it (natively the
    /// hook runs where the exception is raised, `cirka_raise_abort`,
    /// 05-runtime.md §6.5).
    Abort(Val),
    /// `cirka_exit` with its code, as it was given (05-runtime.md §7).
    Code(i64),
    /// `cirka_exit_signal` with its signal number.
    Signal(i64),
}

/// The exit status of the exit code `code`, as the runtime's: the code in
/// 0..=255, else 255 (05-runtime.md §7, BUG-0050).
fn exit_status(code: i64) -> i32 {
    if (0..=255).contains(&code) {
        code as i32
    } else {
        255
    }
}

/// The exit code of a program that `cirka_exit_signal(sig)` ended, as the
/// runtime ends it: by the signal when its default action ends the process
/// (the runtime's table, `cirka_runtime::start::ends_process`), shown as a
/// shell and the test harness show it (128 + the signal), else 255
/// (05-runtime.md §7).
pub(crate) fn signal_status(sig: i64) -> i32 {
    if matches!(sig, 1..=16 | 24..=27 | 29..=31 | 34..=64) {
        128 + sig as i32
    } else {
        255
    }
}

impl From<Fault> for Exit {
    fn from(f: Fault) -> Exit {
        Exit::Fault(f)
    }
}

type R<T> = Result<T, Exit>;

/// The fault of an operation whose only failure is one (`drop_val`, `obj`).
fn faulted(e: Exit) -> Fault {
    match e {
        Exit::Fault(f) => f,
        _ => Fault("an unexpected exit".into()),
    }
}

pub struct Interp<'m> {
    m: &'m Module,
    funcs: HashMap<&'m str, usize>,
    heap: Vec<Obj>,
    live: u64,
    stats: Stats,
    out: Vec<u8>,
    err: Vec<u8>,
    statics: HashMap<(u32, u32), u32>,
    strings: HashMap<Vec<u8>, u32>,
    globals: HashMap<String, u32>,
    /// The globals that are static constructor objects (FEAT-1006).
    static_globals: HashMap<String, StaticCon>,
    /// Total executed steps (to stop runaway programs in tests).
    pub fuel: u64,
    /// Count of dup/drop operations performed (for borrow inference stats).
    pub rc_ops: u64,
    stdin: Vec<u8>,
    stdin_pos: usize,
    args: Vec<Vec<u8>>,
    /// Files opened by `cirka_fs_open` (the standard library, FEAT-0213),
    /// by descriptor.
    files: HashMap<i64, std::fs::File>,
    /// `errno` as the runtime leaves it.
    errno: i64,
    /// The C libraries of this run, where its foreign names are looked up
    /// before the process's own symbols (08-ffi.md §7.3, ADR-357).
    libs: crate::ffi::Libraries,
    /// The buffering modes of the standard descriptors that aCHC's handles
    /// keep (`cirka_std_mode`): the captured streams are not terminals.
    std_mode: [i64; 3],
    /// Per function: variables that hold reuse tokens.
    tokens: Vec<Vec<bool>>,
    /// Roots of the cycle collector (each holds a reference), and the
    /// buffer length that triggers a collection (04-memory-model.md §5).
    cycle_roots: Vec<u32>,
    cycle_limit: usize,
    /// Whether exceptions unwind (`Module::catches`); otherwise errors end
    /// the program at once (05-runtime.md §6.1).
    unwinding: bool,
    /// Per function: whether it may raise (`unwind::may_raise`).
    raises: Vec<bool>,
    /// Per function: its cleanup sets, computed on first need.
    cleanups: Vec<Option<std::rc::Rc<crate::unwind::Cleanups>>>,
    /// Whether the uncaught-exception hook runs: an exception it raises
    /// is reported as in a program without a hook (05-runtime.md §6.5).
    in_hook: bool,
    /// The bytecode of the program when the VM runs it (`vm::run`): every
    /// call of a function then runs its bytecode.
    vm: Option<std::rc::Rc<vm::Image>>,
    /// The VM's registers: the frames of the active calls, one after the
    /// other, up to `vm_top`; past it, what older frames left.
    regs: Vec<Val>,
    /// The end of the top frame of the VM in `regs`.
    vm_top: usize,
    /// Scratch values of the VM (the arguments of a tail call or extern).
    vm_tmp: Vec<Val>,
    /// Whether freed slots of the heap are used again (the VM): then a use
    /// after free is no longer always detected.
    recycle: bool,
    /// The freed slots that `alloc` uses again when `recycle` is set.
    free_slots: Vec<u32>,
    /// The work list of `drop_val`, kept between calls so that freeing an
    /// object allocates nothing (FEAT-1035).
    drop_work: Vec<u32>,
    /// The streams of a streamed run (`Io::Streamed`): `out` and `err`
    /// then hold only what is not written out yet, and `stdin` what was
    /// read ahead.
    io: Option<Streams>,
    /// Whether the streamed input has ended (or failed).
    stdin_end: bool,
    /// The program's working directory once it changed it
    /// (`cirka_os_chdir`): the interpreter keeps it for itself, so that
    /// the process that runs it (the test harness, the REPL) keeps its own.
    cwd: Option<std::path::PathBuf>,
    /// The extra results of the last call of the operating system layer
    /// (`cirka_os_result`).
    os_result: [i64; 6],
    /// The child processes started by `cirka_os_spawn` and not waited
    /// for, by process id.
    children: HashMap<i64, os::Child>,
    /// Why the program cannot run here (a C callback, a runtime function
    /// the interpreter lacks): the run ends with this message instead of
    /// a memory fault.
    unsupported: Option<String>,
    /// The pipes that collect what children write to the streams they
    /// inherit (`os.rs`).
    collectors: Vec<os::Collector>,
    /// Whether a write found its reader gone (`EPIPE`): the native runtime
    /// does not ignore `SIGPIPE`, so the program ends by signal 13 after
    /// the runtime function that wrote.
    broken: bool,
    /// In a captured run: how much of `out` the native runtime would have
    /// written out by now, and the length of `err` at the last runtime
    /// function (a write to stderr flushes stdout).
    out_mark: usize,
    err_seen: usize,
    /// The program's name (`<prog>: <message>` for uncaught errors, and
    /// `getProgName`); `None`: `panic` and `prog` (FEAT-0309).
    prog_name: Option<String>,
    /// The lowest address of the host stack the run may reach (0: no
    /// limit): below it the run ends with a stack overflow.
    stack_limit: usize,
    /// Whether the run ended because of `stack_limit`.
    overflow: bool,
}

const STATIC: i64 = 0;

/// The largest buffer of fields (in values) that a freed slot keeps for
/// the next object of the slot when slots are used again (the VM): a
/// larger one (an array's) is given back, so that a small object does not
/// hold it for its whole life (FEAT-1035).
const KEEP_FIELDS: usize = 16;

/// Initial number of cycle collector roots that triggers a collection
/// (the same as the native runtime).
const CYCLE_BUFFER: usize = 1024;

impl<'m> Interp<'m> {
    pub fn new(m: &'m Module) -> Interp<'m> {
        Interp {
            m,
            funcs: m.func_index(),
            heap: Vec::new(),
            live: 0,
            stats: Stats::default(),
            out: Vec::new(),
            err: Vec::new(),
            statics: HashMap::new(),
            strings: HashMap::new(),
            globals: HashMap::new(),
            static_globals: m.static_globals(),
            fuel: u64::MAX,
            rc_ops: 0,
            stdin: Vec::new(),
            stdin_pos: 0,
            args: Vec::new(),
            files: HashMap::new(),
            errno: 0,
            libs: crate::ffi::Libraries::default(),
            std_mode: [2, 2, 0],
            tokens: m.funcs.iter().map(token_vars).collect(),
            cycle_roots: Vec::new(),
            cycle_limit: CYCLE_BUFFER,
            unwinding: m.catches(),
            raises: crate::unwind::may_raise(m),
            cleanups: vec![None; m.funcs.len()],
            in_hook: false,
            vm: None,
            regs: Vec::new(),
            vm_top: 0,
            vm_tmp: Vec::new(),
            recycle: false,
            free_slots: Vec::new(),
            drop_work: Vec::new(),
            io: None,
            stdin_end: false,
            cwd: None,
            os_result: [0; 6],
            children: HashMap::new(),
            unsupported: None,
            collectors: Vec::new(),
            broken: false,
            out_mark: 0,
            err_seen: 0,
            prog_name: None,
            stack_limit: 0,
            overflow: false,
        }
    }

    /// Ends the run with a stack overflow when the host stack is used up
    /// to `stack_limit`: every call that recurses on the host stack
    /// (`call_rets`, the VM's `vm_call`) comes here first. The address of a
    /// local stands for the stack pointer.
    ///
    /// This is not `cirka_diagnostics::stack`, which the compilers use: its
    /// budget is a thread-local and half of the stack, and the check sits
    /// in the call path of every function of a program, where a field
    /// compared with an address is cheaper; the run also needs the margin
    /// of [`stack_margin`] and a flag that tells the overflow from other
    /// faults.
    #[inline(always)]
    fn check_stack(&mut self) -> R<()> {
        let here = 0u8;
        if (std::ptr::addr_of!(here) as usize) < self.stack_limit {
            return self.stack_overflow();
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn stack_overflow(&mut self) -> R<()> {
        self.overflow = true;
        Err(Exit::Fault(Fault("stack overflow".into())))
    }

    /// What uncaught errors are written after: `<prog>` natively, `panic`
    /// when the program has no name.
    fn error_prefix(&self) -> &str {
        self.prog_name.as_deref().unwrap_or("panic")
    }

    /// Ends the run because the program needs what only a native build
    /// has: `what` (an extern) cannot be called here, for the reason `why`.
    fn unsupported(&mut self, what: &str, why: &str) -> Exit {
        let msg = format!(
            "`{what}` cannot be called without a native build: {why}; \
             build the program natively (`cirka build` / `achc build`)"
        );
        if self.unsupported.is_none() {
            self.unsupported = Some(msg.clone());
        }
        Exit::Fault(Fault(msg))
    }

    /// Whether the program changed its working directory away from the
    /// process's (`cirka_os_chdir`), which C still uses.
    fn cwd_moved(&self) -> bool {
        let Some(d) = &self.cwd else {
            return false;
        };
        std::env::current_dir().ok().as_ref() != Some(d)
    }

    // ---- streamed I/O (06-ir.md §2.7) ----

    /// Writes the pending stdout out (a streamed run), as the native
    /// runtime flushes its buffer.
    fn flush_out(&mut self) {
        use std::io::Write;
        if let Some(io) = self.io.as_mut()
            && !self.out.is_empty()
        {
            // The native runtime ignores failed writes, but a reader that
            // is gone ends it by `SIGPIPE`.
            let r = io
                .stdout
                .write_all(&self.out)
                .and_then(|()| io.stdout.flush());
            if r.is_err_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) {
                self.broken = true;
            }
            self.out.clear();
        }
    }

    /// Writes the pending stderr out after the pending stdout (a streamed
    /// run): the native stderr is not buffered, and writing to it flushes
    /// stdout first.
    fn flush_err(&mut self) {
        use std::io::Write;
        if self.io.is_none() || self.err.is_empty() {
            return;
        }
        self.flush_out();
        if let Some(io) = self.io.as_mut() {
            let r = io
                .stderr
                .write_all(&self.err)
                .and_then(|()| io.stderr.flush());
            if r.is_err_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) {
                self.broken = true;
            }
            self.err.clear();
        }
    }

    /// After the runtime function `name` (arguments `a`) in a streamed
    /// run: writes out what the native runtime would have written by now.
    /// Stdout is flushed when its buffer fills, by `cirka_flush`, by a
    /// write to descriptor 1 (`cirka_fd_write`), by the flushing writes of
    /// aCHC's handles (`how & 1`, an unbuffered handle, a newline on a
    /// line-buffered one) and before stderr; a newline alone does not
    /// flush it (`io.rs`).
    ///
    /// A captured run only marks how much of `out` would be written out
    /// (`out_mark`): an end by `SIGPIPE` loses the rest, as natively.
    fn pump(&mut self, name: &str, a: &[Val]) {
        if self.io.is_none() {
            if self.err.len() != self.err_seen
                || self.out.len() - self.out_mark >= OUT_BUF
                || self.flushes(name, a)
            {
                // What children wrote meanwhile comes before the flush.
                if !self.collectors.is_empty() {
                    self.drain_collectors();
                }
                self.out_mark = self.out.len();
            }
            self.err_seen = self.err.len();
            return;
        }
        let flush = self.flushes(name, a) || self.out.len() >= OUT_BUF;
        // Children's output is read at the flush points only (and by waits
        // and the end of the run), not after every runtime call.
        if !self.collectors.is_empty() && (flush || !self.err.is_empty()) {
            self.drain_collectors();
        }
        self.flush_err();
        if flush {
            self.flush_out();
        }
    }

    /// Whether the runtime function `name` with the arguments `a` flushes
    /// stdout natively (besides a full buffer and a write to stderr).
    fn flushes(&self, name: &str, a: &[Val]) -> bool {
        let arg = |i: usize| a.get(i).map_or(0, |v| v.int());
        let line_flush = |mode: i64, c: i64| mode == 0 || (mode == 1 && c == 10);
        match name {
            "cirka_flush" => true,
            "cirka_fd_write" => arg(0) == 1,
            "cirka_put_commit" | "cirka_put_word" => arg(0) == 1 && arg(3) & 1 != 0,
            "cirka_put_char" => arg(0) == 1 && line_flush(arg(1), arg(2)),
            "cirka_std_put_char" => arg(0) == 1 && line_flush(self.std_mode[1], arg(1)),
            _ => false,
        }
    }

    /// Reads more of the streamed input after the unread bytes: false at
    /// its end (and always when the input is captured). Stdout is flushed
    /// first, as the native runtime does before it reads, so that a prompt
    /// is out before the program waits for the answer.
    fn more_stdin(&mut self) -> bool {
        use std::io::Read;
        if self.io.is_none() || self.stdin_end {
            return false;
        }
        if !self.collectors.is_empty() {
            self.drain_collectors();
        }
        self.flush_out();
        if self.stdin_pos > 0 {
            self.stdin.drain(..self.stdin_pos);
            self.stdin_pos = 0;
        }
        let Some(io) = self.io.as_mut() else {
            return false;
        };
        let old = self.stdin.len();
        self.stdin.resize(old + OUT_BUF, 0);
        let n = loop {
            match io.stdin.read(&mut self.stdin[old..]) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break 0,
            }
        };
        self.stdin.truncate(old + n);
        if n == 0 {
            self.stdin_end = true;
        }
        n > 0
    }

    /// Reads the streamed input until `n` bytes are unread or it ends.
    fn want_stdin(&mut self, n: usize) {
        while self.stdin.len() - self.stdin_pos < n && self.more_stdin() {}
    }

    /// Reads the streamed input until a whole line is unread or it ends.
    fn want_line(&mut self) {
        while !self.stdin[self.stdin_pos..].contains(&b'\n') && self.more_stdin() {}
    }

    /// A catchable error with message `msg`: an exception when the program
    /// unwinds (a static string, or one allocated as the runtime does for
    /// the messages it formats), else the end of the program.
    fn error(&mut self, msg: &str, allocated: bool) -> Exit {
        if !self.unwinding {
            return Exit::Panic(msg.to_string());
        }
        Exit::Raise(if allocated {
            self.new_bytes(msg.as_bytes().to_vec())
        } else {
            Val::P(self.string(msg.as_bytes()))
        })
    }

    /// Whether the exception `v` is a message of the runtime (a byte
    /// string, `cirka_exception_is_message`).
    fn is_message(&self, v: Val) -> R<bool> {
        Ok(match v {
            Val::P(p) => self.obj(p)?.kind == kind::BYTES,
            _ => false,
        })
    }

    /// The message an uncaught exception `v` prints: its bytes, or
    /// `uncaught exception` for a value that is not a byte string.
    fn exception_message(&self, v: Val) -> R<String> {
        Ok(match v {
            Val::P(p) => match &self.obj(p)?.payload {
                Payload::Bytes(b) => String::from_utf8_lossy(&message_text(b)).into_owned(),
                _ => "uncaught exception".to_string(),
            },
            _ => "uncaught exception".to_string(),
        })
    }

    /// Drops what function `fi` holds at instruction `ii` of block `bi`
    /// when an exception leaves it there (`unwind::cleanups`).
    fn clean_up(&mut self, fi: usize, frame: &[Val], bi: usize, ii: usize) -> R<()> {
        let cs = match &self.cleanups[fi] {
            Some(c) => c.clone(),
            None => {
                let c = std::rc::Rc::new(crate::unwind::cleanups(
                    self.m,
                    &self.m.funcs[fi],
                    &self.raises,
                ));
                self.cleanups[fi] = Some(c.clone());
                c
            }
        };
        let Some(held) = cs.get(&(bi, ii)) else {
            return Ok(());
        };
        for h in held {
            let v = frame[h.var.0 as usize];
            if h.token {
                if let Val::P(p) = v {
                    self.obj(p)?;
                    self.free_raw(p);
                }
                continue;
            }
            for _ in 0..h.count {
                self.drop_val(v)?;
            }
        }
        Ok(())
    }

    /// Drops `vals` when `r` is an exception passing through (the
    /// arguments the eval/apply machinery holds across a call).
    fn drop_on_raise<T>(&mut self, r: R<T>, vals: &[Val]) -> R<T> {
        if let Err(Exit::Raise(_)) = &r {
            for v in vals {
                self.drop_val(*v)?;
            }
        }
        r
    }

    /// Program arguments returned by `cirka_argc` / `cirka_arg` (any bytes,
    /// as those of a process).
    pub fn with_args<A: AsRef<[u8]>>(mut self, args: &[A]) -> Self {
        self.args = args.iter().map(|a| a.as_ref().to_vec()).collect();
        self
    }

    pub fn with_stdin(mut self, input: &[u8]) -> Self {
        self.stdin = input.to_vec();
        self
    }

    fn obj(&self, p: u32) -> R<&Obj> {
        let o = &self.heap[p as usize];
        if o.freed {
            return fault(format!("use after free of object #{p}"));
        }
        Ok(o)
    }

    fn obj_mut(&mut self, p: u32) -> R<&mut Obj> {
        if self.heap[p as usize].freed {
            return fault(format!("use after free of object #{p}"));
        }
        Ok(&mut self.heap[p as usize])
    }

    fn alloc(
        &mut self,
        kind: u8,
        tag: u32,
        fields: Vec<Val>,
        payload: Payload,
        size: usize,
    ) -> u32 {
        self.stats.allocs += 1;
        self.live += 1;
        self.stats.max_live = self.stats.max_live.max(self.live);
        let o = Obj {
            rc: 1,
            kind,
            tag,
            fields,
            payload,
            freed: false,
            size,
        };
        if let Some(p) = self.free_slots.pop() {
            self.heap[p as usize] = o;
            return p;
        }
        self.heap.push(o);
        self.heap.len() as u32 - 1
    }

    fn static_obj(&mut self, kind: u8, tag: u32, payload: Payload) -> u32 {
        self.heap.push(Obj {
            rc: STATIC,
            kind,
            tag,
            fields: Vec::new(),
            payload,
            freed: false,
            size: 8,
        });
        self.heap.len() as u32 - 1
    }

    /// The static object of a constructor without fields.
    fn fieldless(&mut self, c: CtorRef) -> u32 {
        let key = (c.ty, c.ctor);
        if let Some(p) = self.statics.get(&key) {
            return *p;
        }
        let p = self.static_obj(kind::CON, self.m.ctor(c).tag, Payload::Con);
        self.statics.insert(key, p);
        p
    }

    /// The object of a global, made on first use: a CAF's static thunk, or
    /// a static constructor object (FEAT-1006), which is no allocation
    /// (as in native code, where it is static data).
    fn global(&mut self, g: &str) -> R<u32> {
        if let Some(p) = self.globals.get(g) {
            return Ok(*p);
        }
        let m = self.m;
        let Some(decl) = m.globals.iter().find(|x| x.name == g) else {
            return fault(format!("unknown global {g}"));
        };
        if let Some(sc) = self.static_globals.get(g).cloned() {
            let def = m.ctor(sc.ctor);
            let p = self.static_obj(kind::CON, def.tag, Payload::Con);
            // Before the fields: a field may be the global itself.
            self.globals.insert(g.to_string(), p);
            let mut fields = Vec::with_capacity(sc.fields.len());
            for f in &sc.fields {
                fields.push(match f {
                    StaticField::Const(Const::Int(i, _)) => Val::I(*i),
                    StaticField::Const(Const::Float(x)) => Val::F(*x),
                    StaticField::Const(Const::Str(b)) => Val::P(self.string(b)),
                    StaticField::Global(h) => Val::P(self.global(h)?),
                    StaticField::Fieldless(c) => Val::P(self.fieldless(*c)),
                });
            }
            let o = self.obj_mut(p)?;
            o.fields = fields;
            o.size = def.size();
            return Ok(p);
        }
        let Some(&gi) = self.funcs.get(decl.init.as_str()) else {
            return fault(format!("unknown function {}", decl.init));
        };
        let p = self.static_obj(kind::THUNK, 0, Payload::Code(gi));
        self.globals.insert(g.to_string(), p);
        Ok(p)
    }

    fn string(&mut self, s: &[u8]) -> u32 {
        if let Some(p) = self.strings.get(s) {
            return *p;
        }
        let p = self.static_obj(kind::BYTES, 0, Payload::Bytes(s.to_vec()));
        self.strings.insert(s.to_vec(), p);
        p
    }

    fn dup(&mut self, v: Val) -> R<()> {
        if let Val::P(p) = v {
            self.rc_ops += 1;
            let o = self.obj_mut(p)?;
            if o.rc != STATIC {
                o.rc += 1;
            }
        }
        Ok(())
    }

    fn drop_val(&mut self, v: Val) -> R<()> {
        let Val::P(p) = v else { return Ok(()) };
        self.rc_ops += 1;
        // A static or shared object only loses a reference: no work list.
        let o = &mut self.heap[p as usize];
        if o.freed {
            return fault(format!("double free of object #{p}"));
        }
        if o.rc == STATIC {
            return Ok(());
        }
        if o.rc > 1 {
            o.rc -= 1;
            return Ok(());
        }
        let mut work = std::mem::take(&mut self.drop_work);
        work.clear();
        work.push(p);
        let r = self.drop_list(&mut work);
        self.drop_work = work;
        r
    }

    /// Releases a reference to each object of `work` and frees the objects
    /// whose count reaches 0, their fields in turn. When freed slots are
    /// used again (the VM), a freed object keeps the buffer of its fields
    /// for the next object of the slot.
    fn drop_list(&mut self, work: &mut Vec<u32>) -> R<()> {
        while let Some(p) = work.pop() {
            let o = &mut self.heap[p as usize];
            if o.freed {
                return fault(format!("double free of object #{p}"));
            }
            if o.rc == STATIC {
                continue;
            }
            o.rc -= 1;
            if o.rc > 0 {
                continue;
            }
            o.freed = true;
            self.live -= 1;
            self.stats.frees += 1;
            if self.recycle && o.fields.capacity() <= KEEP_FIELDS {
                for f in o.fields.drain(..) {
                    if let Val::P(c) = f {
                        work.push(c);
                    }
                }
            } else {
                for f in std::mem::take(&mut o.fields) {
                    if let Val::P(c) = f {
                        work.push(c);
                    }
                }
            }
            if self.recycle {
                self.free_slots.push(p);
            }
        }
        Ok(())
    }

    /// The synchronization object `v` (an `MVAR`).
    fn sync_obj(&self, v: Val) -> R<u32> {
        match v {
            Val::P(p) if self.obj(p)?.kind == kind::MVAR => Ok(p),
            _ => fault("expected an MVar or a channel"),
        }
    }

    /// Frees an object's memory without touching its fields.
    fn free_raw(&mut self, p: u32) {
        let o = &mut self.heap[p as usize];
        o.freed = true;
        o.fields.clear();
        self.live -= 1;
        self.stats.frees += 1;
        if self.recycle {
            self.free_slots.push(p);
        }
    }

    /// Runs `main` (no parameters, returns the exit code as i64).
    pub fn run_main(mut self) -> Result<RunResult, RunError> {
        let r = match self.funcs.get("main") {
            None => return Err(RunError::Internal("no `main` function".into())),
            Some(&i) => self.call(i, vec![]),
        };
        let mut orderly = true;
        let code = match self.exit_code(r, &mut orderly) {
            Ok(c) => c,
            Err(Fault(f)) => {
                self.finish_children();
                self.flush_err();
                self.flush_out();
                // A streamed run has written its output out; a captured
                // one still holds it.
                let kept = self.io.is_none();
                let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                if self.overflow {
                    return Err(RunError::StackOverflow {
                        stdout: text(&self.out),
                        stderr: text(&self.err),
                    });
                }
                if let Some(msg) = self.unsupported.take() {
                    return Err(RunError::Unsupported(msg));
                }
                if f == OUT_OF_MEMORY {
                    return Err(RunError::OutOfMemory {
                        stdout: text(&self.out),
                        stderr: text(&self.err),
                    });
                }
                if !is_memory_error(&f) {
                    return Err(RunError::Internal(f));
                }
                return Err(RunError::Fault {
                    what: f,
                    stdout: kept.then(|| text(&self.out)),
                    stderr: kept.then(|| text(&self.err)),
                });
            }
        };
        if self.m.collect_cycles
            && (self.collect_cycles().is_err() || self.release_cycle_roots().is_err())
        {
            return Err(RunError::Internal(
                "memory fault in the cycle collector".into(),
            ));
        }
        let leaked = self.count_leaks();
        // What children wrote to the streams they inherit, and in a
        // streamed run the rest of the output, as the runtime's exit
        // writes it; a reader that is gone ends the program by `SIGPIPE`.
        self.finish_children();
        self.flush_err();
        self.flush_out();
        let code = if self.broken {
            orderly = false;
            signal_status(13)
        } else {
            code
        };
        Ok(RunResult {
            stdout: String::from_utf8_lossy(&self.out).into_owned(),
            stderr: String::from_utf8_lossy(&self.err).into_owned(),
            exit_code: code,
            stats: Stats {
                rc_ops: self.rc_ops,
                ..self.stats
            },
            leaked,
            orderly,
        })
    }

    /// The exit code of a run of `main`, or of the uncaught-exception
    /// hook, that ended with `r`, once the way it ended is reported as the
    /// runtime reports it, with the runtime's rule for codes outside
    /// 0..=255 (05-runtime.md §7). `orderly` becomes false when the program
    /// ended where it was, its frames still holding what they held.
    fn exit_code(&mut self, r: R<Val>, orderly: &mut bool) -> Result<i32, Fault> {
        match r {
            Ok(v) => Ok(exit_status(v.int())),
            Err(Exit::Code(c)) => {
                *orderly = false;
                Ok(exit_status(c))
            }
            Err(Exit::Signal(sig)) => {
                *orderly = false;
                Ok(signal_status(sig))
            }
            Err(Exit::Panic(msg)) => {
                *orderly = false;
                let line = format!("{}: {msg}\n", self.error_prefix());
                self.err.extend_from_slice(line.as_bytes());
                Ok(1)
            }
            Err(Exit::Abort(e)) => {
                // Nothing was cleaned up: the hook runs where the exception
                // was raised (`cirka_raise_abort`).
                *orderly = false;
                self.uncaught(e, orderly)
            }
            // Everything was cleaned up on the way here (`cirka_uncaught`).
            Err(Exit::Raise(e)) => self.uncaught(e, orderly),
            Err(Exit::Fault(f)) => Err(f),
        }
    }

    /// Reports the exception `e` (owned) that nothing caught and returns
    /// the exit code, as the runtime's `report` (05-runtime.md §6.5): the
    /// result of the uncaught-exception hook for a value that is not a
    /// message of the runtime, else 1 after `<prog>: <message>`. What the
    /// hook raises is reported as in a program without a hook, with exit
    /// code 1 (its entry's `cirka_uncaught_nested`).
    fn uncaught(&mut self, e: Val, orderly: &mut bool) -> Result<i32, Fault> {
        let hook = match &self.m.uncaught_hook {
            Some(h) if !self.in_hook && !self.is_message(e).map_err(faulted)? => {
                self.funcs.get(h.as_str()).copied()
            }
            _ => None,
        };
        let Some(hi) = hook else {
            let msg = self.exception_message(e).map_err(faulted)?;
            let line = format!("{}: {msg}\n", self.error_prefix());
            self.err.extend_from_slice(line.as_bytes());
            self.drop_val(e).map_err(faulted)?;
            return Ok(1);
        };
        // The runtime passes the exception to the hook's entry, which drops
        // it after a hook that borrows it, unless the program ends inside.
        let borrowed = self.m.funcs[hi]
            .params
            .first()
            .is_some_and(|x| x.own == Own::Borrowed);
        self.in_hook = true;
        let r = self.call(hi, vec![e]);
        if borrowed && matches!(r, Ok(_) | Err(Exit::Raise(_))) {
            self.drop_val(e).map_err(faulted)?;
        }
        let code = self.exit_code(r, orderly);
        self.in_hook = false;
        code
    }

    /// Records a root of the cycle collector (`cycle_candidate`).
    fn cycle_candidate(&mut self, v: Val) -> R<()> {
        let Val::P(p) = v else { return Ok(()) };
        if !self.m.collect_cycles || self.heap[p as usize].rc == STATIC {
            return Ok(());
        }
        self.heap[p as usize].rc += 1;
        self.cycle_roots.push(p);
        if self.cycle_roots.len() >= self.cycle_limit {
            self.collect_cycles()?;
            self.cycle_limit = CYCLE_BUFFER.max(2 * self.cycle_roots.len());
        }
        Ok(())
    }

    /// Trial deletion (Bacon–Rajan) over the subgraph reachable from the
    /// roots: frees the garbage cycles; the surviving roots stay roots
    /// (the same algorithm as `cirka-runtime`'s `cycles.rs`).
    fn collect_cycles(&mut self) -> R<()> {
        #[derive(Clone, Copy, PartialEq)]
        enum C {
            Gray,
            White,
            Black,
        }
        let roots = std::mem::take(&mut self.cycle_roots);
        let mut color: HashMap<u32, C> = HashMap::new();
        // Static objects (count 0, never colored) take no part; a colored
        // object may reach count 0 while marking.
        let children = |h: &Vec<Obj>, color: &HashMap<u32, C>, p: u32| -> Vec<u32> {
            h[p as usize]
                .fields
                .iter()
                .filter_map(|f| match f {
                    Val::P(c) if color.contains_key(c) || h[*c as usize].rc != STATIC => Some(*c),
                    _ => None,
                })
                .collect()
        };
        // The roots' own references.
        for &r in &roots {
            if self.heap[r as usize].freed {
                return fault(format!("cycle root #{r} was freed"));
            }
            self.heap[r as usize].rc -= 1;
        }
        // Mark gray: remove the internal references.
        let mut work: Vec<u32> = Vec::new();
        for &r in &roots {
            if color.insert(r, C::Gray).is_none() {
                work.push(r);
            }
        }
        while let Some(p) = work.pop() {
            for c in children(&self.heap, &color, p) {
                self.heap[c as usize].rc -= 1;
                if color.insert(c, C::Gray).is_none() {
                    work.push(c);
                }
            }
        }
        // Scan: externally referenced objects (and all they reach) are
        // black with their counts restored; the rest is white.
        let mut scan: Vec<u32> = roots.clone();
        while let Some(p) = scan.pop() {
            if color[&p] != C::Gray {
                continue;
            }
            if self.heap[p as usize].rc > 0 {
                let mut black = vec![p];
                color.insert(p, C::Black);
                while let Some(b) = black.pop() {
                    for c in children(&self.heap, &color, b) {
                        self.heap[c as usize].rc += 1;
                        if color[&c] != C::Black {
                            color.insert(c, C::Black);
                            black.push(c);
                        }
                    }
                }
            } else {
                color.insert(p, C::White);
                let cs = children(&self.heap, &color, p);
                scan.extend(cs);
            }
        }
        // Free the white objects; their references to black objects were
        // removed when marking.
        for (&p, &c) in &color {
            if c == C::White {
                self.free_raw(p);
            }
        }
        for r in roots {
            if !self.heap[r as usize].freed {
                self.heap[r as usize].rc += 1;
                self.cycle_roots.push(r);
            }
        }
        Ok(())
    }

    /// Releases the collector's references to the surviving roots (at exit,
    /// after the last collection).
    fn release_cycle_roots(&mut self) -> R<()> {
        for r in std::mem::take(&mut self.cycle_roots) {
            self.drop_val(Val::P(r))?;
        }
        Ok(())
    }

    fn count_leaks(&self) -> u64 {
        // Objects reachable from globals (CAF results) are not leaks.
        let mut reach = vec![false; self.heap.len()];
        let mut work: Vec<u32> = self.globals.values().copied().collect();
        while let Some(p) = work.pop() {
            if reach[p as usize] {
                continue;
            }
            reach[p as usize] = true;
            for f in &self.heap[p as usize].fields {
                if let Val::P(c) = f {
                    work.push(*c);
                }
            }
        }
        self.heap
            .iter()
            .enumerate()
            .filter(|(i, o)| !o.freed && o.rc != STATIC && !reach[*i])
            .count() as u64
    }

    fn operand(&mut self, frame: &[Val], o: &Operand) -> Val {
        match o {
            Operand::Var(v) => frame[v.0 as usize],
            Operand::Const(Const::Int(i, _)) => Val::I(*i),
            Operand::Const(Const::Float(f)) => Val::F(*f),
            Operand::Const(Const::Str(s)) => Val::P(self.string(s)),
        }
    }

    fn operands(&mut self, frame: &[Val], os: &[Operand]) -> Vec<Val> {
        os.iter().map(|o| self.operand(frame, o)).collect()
    }

    fn call(&mut self, fi: usize, args: Vec<Val>) -> R<Val> {
        match self.call_rets(fi, args)? {
            Rets::One(v) => Ok(v),
            Rets::Many(_) => fault("a call of a function with multiple results needs `let (..)`"),
        }
    }

    /// Runs a function; it returns one value or several (FEAT-0065).
    fn call_rets(&mut self, fi: usize, args: Vec<Val>) -> R<Rets> {
        self.check_stack()?;
        if let Some(img) = self.vm.clone() {
            return self.vm_enter(&img, fi, args);
        }
        let m = self.m;
        let mut cur = fi;
        let mut f = &m.funcs[fi];
        let mut frame = vec![Val::I(0); f.var_names.len()];
        for (p, a) in f.params.iter().zip(args) {
            frame[p.var.0 as usize] = a;
        }
        let mut bb = 0usize;
        loop {
            let block = &f.blocks[bb];
            let n = block.instrs.len();
            let mut tail: Option<(usize, Vec<Val>)> = None;
            for (ii, ins) in block.instrs.iter().enumerate() {
                if self.fuel == 0 {
                    return Err(Exit::Panic("interpreter fuel exhausted".into()));
                }
                self.fuel -= 1;
                self.stats.steps += 1;
                // `let (r1, ..) = call g(..); ret (r1, ..)` is a tail call.
                if ii + 1 == n
                    && let (Instr::LetMulti { vars, func, args }, Terminator::RetMulti(os)) =
                        (ins, &block.term)
                    && vars.len() == os.len()
                    && vars.iter().zip(os).all(|(v, o)| o.var() == Some(*v))
                {
                    let vals = self.operands(&frame, args);
                    match self.funcs.get(func.as_str()) {
                        Some(&gi) => tail = Some((gi, vals)),
                        None => return fault(format!("unknown function {func}")),
                    }
                    break;
                }
                // `let r = call/apply ...; ret r` is a tail call.
                if ii + 1 == n
                    && let (Instr::Let { var: Some(r), rhs }, Terminator::Ret(Operand::Var(rv))) =
                        (ins, &block.term)
                    && r == rv
                {
                    match rhs {
                        Rhs::Call { func, args } => {
                            let vals = self.operands(&frame, args);
                            match self.funcs.get(func.as_str()) {
                                Some(&gi) => tail = Some((gi, vals)),
                                None => return fault(format!("unknown function {func}")),
                            }
                            break;
                        }
                        Rhs::Apply { clo, args } => {
                            let c = frame[clo.0 as usize];
                            let vals = self.operands(&frame, args);
                            match self.apply_step(c, vals)? {
                                Step::Value(v) => return Ok(Rets::One(v)),
                                Step::Call(gi, all, None) => tail = Some((gi, all)),
                                Step::Call(gi, all, Some(p)) => {
                                    let r = self.call(gi, all);
                                    let r = self.drop_on_raise(r, &[Val::P(p)])?;
                                    self.drop_val(Val::P(p))?;
                                    return Ok(Rets::One(r));
                                }
                            }
                            break;
                        }
                        _ => {}
                    }
                }
                if let Err(e) = self.instr(cur, f, &mut frame, ins) {
                    if let Exit::Raise(_) = e {
                        self.clean_up(cur, &frame, bb, ii)?;
                    }
                    return Err(e);
                }
            }
            if let Some((gi, vals)) = tail {
                cur = gi;
                f = &m.funcs[gi];
                frame = vec![Val::I(0); f.var_names.len()];
                for (p, a) in f.params.iter().zip(vals) {
                    frame[p.var.0 as usize] = a;
                }
                bb = 0;
                continue;
            }
            self.stats.steps += 1;
            match &block.term {
                Terminator::Ret(o) => return Ok(Rets::One(self.operand(&frame, o))),
                Terminator::RetMulti(os) => return Ok(Rets::Many(self.operands(&frame, os))),
                Terminator::Jump(b, args) => {
                    let vals = self.operands(&frame, args);
                    let target = &f.blocks[b.0 as usize];
                    for (p, v) in target.params.iter().zip(vals) {
                        frame[p.0 as usize] = v;
                    }
                    bb = b.0 as usize;
                }
                Terminator::Switch {
                    scrut,
                    arms,
                    default,
                } => {
                    let v = frame[scrut.0 as usize];
                    let mut next = *default;
                    match v {
                        Val::P(p) => {
                            let tag = {
                                let o = self.obj(p)?;
                                if o.kind != kind::CON {
                                    return fault(format!(
                                        "switch on a non-constructor object (kind {})",
                                        o.kind
                                    ));
                                }
                                o.tag
                            };
                            for (c, b) in arms {
                                if let Case::Ctor(c) = c
                                    && m.ctor(*c).tag == tag
                                {
                                    next = Some(*b);
                                    break;
                                }
                            }
                        }
                        v => {
                            let i = v.int();
                            for (c, b) in arms {
                                if let Case::Int(k) = c
                                    && *k == i
                                {
                                    next = Some(*b);
                                    break;
                                }
                            }
                        }
                    }
                    match next {
                        Some(b) => bb = b.0 as usize,
                        None => return Err(Exit::Panic("no matching switch arm".into())),
                    }
                }
                Terminator::TailCall { func, args } => {
                    let vals = self.operands(&frame, args);
                    let Some(&gi) = self.funcs.get(func.as_str()) else {
                        return fault(format!("unknown function {func}"));
                    };
                    cur = gi;
                    f = &m.funcs[gi];
                    frame = vec![Val::I(0); f.var_names.len()];
                    for (p, a) in f.params.iter().zip(vals) {
                        frame[p.var.0 as usize] = a;
                    }
                    bb = 0;
                }
                Terminator::Panic(msg) => return Err(self.error(msg, false)),
                Terminator::Raise(x) => {
                    let v = frame[x.0 as usize];
                    if !self.unwinding {
                        // Nothing catches it: the program ends here, after
                        // the value is consumed (`cirka_raise_abort`), by
                        // the hook when it reports it (05-runtime.md §6.5).
                        if self.m.uncaught_hook.is_some() && !self.in_hook && !self.is_message(v)? {
                            return Err(Exit::Abort(v));
                        }
                        let msg = self.exception_message(v)?;
                        self.drop_val(v)?;
                        return Err(Exit::Panic(msg));
                    }
                    return Err(Exit::Raise(v));
                }
                Terminator::Unreachable => return fault("reached `unreachable`"),
            }
        }
    }

    fn call_named(&mut self, name: &str, args: Vec<Val>) -> R<Val> {
        match self.funcs.get(name) {
            Some(&i) => self.call(i, args),
            None => fault(format!("unknown function {name}")),
        }
    }

    fn instr(&mut self, fi: usize, f: &Function, frame: &mut [Val], ins: &Instr) -> R<()> {
        match ins {
            Instr::Dup(v) => self.dup(frame[v.0 as usize]),
            Instr::Drop(v) => {
                let val = frame[v.0 as usize];
                if self.tokens[fi][v.0 as usize] {
                    if let Val::P(p) = val {
                        self.obj(p)?;
                        self.free_raw(p);
                    }
                    Ok(())
                } else {
                    self.drop_val(val)
                }
            }
            Instr::Set {
                obj,
                ctor: _,
                field,
                val,
            } => {
                let v = self.operand(frame, val);
                let Val::P(p) = frame[obj.0 as usize] else {
                    return fault("set on a non-pointer");
                };
                let o = self.obj_mut(p)?;
                if o.rc != 1 {
                    return fault(format!("set on a shared object (rc={})", o.rc));
                }
                o.fields[*field as usize] = v;
                Ok(())
            }
            Instr::Catch { vars, clo, args } => {
                let c = frame[clo.0 as usize];
                let vals = self.operands(frame, args);
                let (st, v) = match self.apply(c, vals) {
                    Ok(v) => (0, v),
                    Err(Exit::Raise(e)) => (1, e),
                    Err(e) => return Err(e),
                };
                frame[vars[0].0 as usize] = Val::I(st);
                frame[vars[1].0 as usize] = v;
                Ok(())
            }
            Instr::LetMulti { vars, func, args } => {
                let vals = self.operands(frame, args);
                let Some(&gi) = self.funcs.get(func.as_str()) else {
                    return fault(format!("unknown function {func}"));
                };
                match self.call_rets(gi, vals)? {
                    Rets::Many(vs) if vs.len() == vars.len() => {
                        for (x, v) in vars.iter().zip(vs) {
                            frame[x.0 as usize] = v;
                        }
                        Ok(())
                    }
                    _ => fault(format!("`{func}` returned the wrong number of values")),
                }
            }
            Instr::Let { var, rhs } => {
                let v = self.rhs(f, frame, rhs)?;
                if let Some(x) = var {
                    frame[x.0 as usize] = v;
                }
                Ok(())
            }
        }
    }

    fn rhs(&mut self, _f: &Function, frame: &mut [Val], rhs: &Rhs) -> R<Val> {
        let m = self.m;
        Ok(match rhs {
            Rhs::Lit(c) => self.operand(frame, &Operand::Const(c.clone())),
            Rhs::Prim(p, args) => {
                let a = self.operands(frame, args);
                self.prim(*p, &a)?
            }
            Rhs::Alloc { ctor, args, reuse } => {
                let def = m.ctor(*ctor);
                let vals = self.operands(frame, args);
                if def.fields.is_empty() {
                    return Ok(Val::P(self.fieldless(*ctor)));
                }
                if let Some(tok) = reuse
                    && let Val::P(t) = frame[tok.0 as usize]
                {
                    let size = def.size();
                    let o = self.obj_mut(t)?;
                    if o.size != size {
                        return fault("reuse token size mismatch");
                    }
                    o.rc = 1;
                    o.kind = kind::CON;
                    o.tag = def.tag;
                    o.fields = vals;
                    o.payload = Payload::Con;
                    self.stats.reuses += 1;
                    return Ok(Val::P(t));
                }
                Val::P(self.alloc(kind::CON, def.tag, vals, Payload::Con, def.size()))
            }
            Rhs::Proj { obj, ctor, field } => {
                let Val::P(p) = frame[obj.0 as usize] else {
                    return fault("proj on a non-pointer");
                };
                let o = self.obj(p)?;
                let tag = m.ctor(*ctor).tag;
                if o.kind != kind::CON || o.tag != tag {
                    return fault(format!(
                        "proj {} on an object with tag {}",
                        m.ctor_name(*ctor),
                        o.tag
                    ));
                }
                o.fields[*field as usize]
            }
            Rhs::Call { func, args } => {
                let vals = self.operands(frame, args);
                self.call_named(func, vals)?
            }
            Rhs::Apply { clo, args } => {
                let c = frame[clo.0 as usize];
                let vals = self.operands(frame, args);
                self.apply(c, vals)?
            }
            Rhs::MkClosure { func, args } => {
                let vals = self.operands(frame, args);
                let Some(&gi) = self.funcs.get(func.as_str()) else {
                    return fault(format!("unknown function {func}"));
                };
                let arity = m.funcs[gi].params.len() - vals.len();
                let size = 16 + 8 * vals.len();
                Val::P(self.alloc(kind::FUN, arity as u32, vals, Payload::Code(gi), size))
            }
            Rhs::MkThunk { func, args } => {
                let vals = self.operands(frame, args);
                let Some(&gi) = self.funcs.get(func.as_str()) else {
                    return fault(format!("unknown function {func}"));
                };
                // A thunk that raised keeps the exception in word 1: with
                // exceptions, a thunk without captures has room for it.
                let min = if self.unwinding { 24 } else { 16 };
                let size = (16 + 8 * vals.len()).max(min);
                Val::P(self.alloc(kind::THUNK, 0, vals, Payload::Code(gi), size))
            }
            Rhs::Force(v) => {
                let val = frame[v.0 as usize];
                self.force(val)?
            }
            Rhs::DropReuse(v) => {
                let Val::P(p) = frame[v.0 as usize] else {
                    return Ok(Val::Null);
                };
                let o = self.obj(p)?;
                if o.rc == 1 {
                    let fields = std::mem::take(&mut self.heap[p as usize].fields);
                    for fv in fields {
                        self.drop_val(fv)?;
                    }
                    self.rc_ops += 1;
                    Val::P(p)
                } else {
                    self.drop_val(Val::P(p))?;
                    Val::Null
                }
            }
            Rhs::Extern { func, args } => {
                let vals = self.operands(frame, args);
                let Some(d) = m.extern_decl(func) else {
                    return fault(format!("undeclared extern {func}"));
                };
                self.call_extern(d, &vals)?
            }
            Rhs::Global(g) => Val::P(self.global(g)?),
        })
    }

    /// Calls the extern `d` with `vals` (the interpreter's runtime
    /// functions, an address, or a C function through the FFI).
    fn call_extern(&mut self, d: &ExternDecl, vals: &[Val]) -> R<Val> {
        use cirka_core::ExternKind;
        let m = self.m;
        Ok(match (&d.kind, &d.c_sig) {
            (ExternKind::Call, None) => {
                let r = self.external(&d.name, vals);
                self.pump(&d.name, vals);
                // The program ends where it is, as natively by the signal
                // (live objects are not leaks then).
                if self.broken {
                    self.broken = false;
                    // The signal loses what stdout still buffers.
                    self.out.truncate(self.out_mark);
                    return Err(Exit::Signal(13));
                }
                match r {
                    // The runtime's byte operations report a range
                    // out of bounds as a catchable error.
                    Err(Exit::Panic(msg)) if d.raises() => {
                        return Err(self.error(&msg, false));
                    }
                    r => r?,
                }
            }
            (ExternKind::Addr, _) => match self.libs.symbol(d.symbol()) {
                Ok(a) => Val::I(a),
                Err(e) => return Err(self.unsupported(&d.name, &e)),
            },
            // C would have to call back into the interpreter, which has no
            // code to give it (06-ir.md §2.7).
            (ExternKind::Callback(_), _) => {
                return Err(self.unsupported(
                    &d.name,
                    "C callbacks are not available in the interpreter and the VM",
                ));
            }
            (_, None) => return fault(format!("extern {} without a C signature", d.name)),
            // C sees the process's working directory, which the program's
            // is no longer (06-ir.md §2.7): a relative path would reach the
            // host's files.
            (_, Some(_)) if self.cwd_moved() => {
                return Err(self.unsupported(
                    &d.name,
                    "after `cirka_os_chdir`, C would use the working directory of the process \
                     that runs the interpreter",
                ));
            }
            (kind, Some(sig)) => {
                let a: Vec<crate::ffi::Arg> = vals
                    .iter()
                    .zip(&d.params)
                    .map(|(v, (t, _))| {
                        if *t == Ty::F64 {
                            crate::ffi::Arg::F(v.float())
                        } else {
                            crate::ffi::Arg::I(v.int())
                        }
                    })
                    .collect();
                let ct = m.ctypes();
                // A name is looked up among the libraries of this run, then
                // in the process (08-ffi.md §7.3); one that is in neither
                // is an error that names it.
                let (f, a) = if *kind == ExternKind::Dynamic {
                    (vals.first().map_or(0, |v| v.int()), &a[1..])
                } else {
                    match self.libs.symbol(d.symbol()) {
                        Ok(f) => (f, &a[..]),
                        Err(e) => return Err(self.unsupported(&d.name, &e)),
                    }
                };
                // The C function sees and leaves the thread's
                // `errno` as in a native program (`cirka_errno`).
                crate::ffi::set_errno(self.errno);
                let r = crate::ffi::call_at(f, &d.name, ct, sig, a);
                self.errno = crate::ffi::errno();
                match r {
                    Ok(crate::ffi::Ret::I(i)) => Val::I(i),
                    Ok(crate::ffi::Ret::F(x)) => Val::F(x),
                    // A null pointer is the program's error, as natively.
                    Err(e) if crate::ffi::is_memory_error(&e) => return fault(e),
                    // A signature or symbol the dynamic path cannot reach.
                    Err(e) => return Err(self.unsupported(&d.name, &e)),
                }
            }
        })
    }

    /// `force`: consumes the reference and returns an owned value.
    fn force(&mut self, v: Val) -> R<Val> {
        let Val::P(p) = v else { return Ok(v) };
        let (k, rc) = {
            let o = self.obj(p)?;
            (o.kind, o.rc)
        };
        match k {
            kind::IND => {
                let r = self.heap[p as usize].fields[0];
                self.dup(r)?;
                self.drop_val(Val::P(p))?;
                Ok(r)
            }
            kind::BLACKHOLE => {
                if !self.unwinding {
                    return Err(Exit::Panic("<<loop>>".into()));
                }
                // The forcing reference was consumed (the thunk is still
                // held by the evaluation in progress).
                self.drop_val(Val::P(p))?;
                Err(self.error("<<loop>>", false))
            }
            kind::THUNK if matches!(self.heap[p as usize].payload, Payload::Raised) => {
                // A thunk whose evaluation raised raises again.
                let e = self.heap[p as usize].fields[0];
                self.dup(e)?;
                self.drop_val(Val::P(p))?;
                Err(Exit::Raise(e))
            }
            kind::THUNK => {
                let Payload::Code(gi) = self.heap[p as usize].payload else {
                    return fault("thunk without code");
                };
                self.heap[p as usize].kind = kind::BLACKHOLE;
                let captured = self.heap[p as usize].fields.clone();
                // The thunk entry stub passes captured values: owned
                // parameters are moved out of the thunk (it is evaluated
                // once), leaving null slots that the update skips.
                let g = &self.m.funcs[gi];
                for (i, c) in captured.iter().enumerate() {
                    if g.params[i].own == Own::Owned && matches!(c, Val::P(_)) {
                        self.heap[p as usize].fields[i] = Val::Null;
                    }
                }
                let r = match self.call(gi, captured) {
                    Ok(r) => r,
                    Err(Exit::Raise(e)) => {
                        // The thunk remembers the exception (05-runtime.md
                        // §6.4): the captured values it still holds go, and
                        // the forcing reference is consumed.
                        self.dup(e)?;
                        let o = &mut self.heap[p as usize];
                        let old = std::mem::replace(&mut o.fields, vec![e]);
                        o.kind = kind::THUNK;
                        o.payload = Payload::Raised;
                        for c in old {
                            self.drop_val(c)?;
                        }
                        if rc != STATIC {
                            self.drop_val(Val::P(p))?;
                        }
                        return Err(Exit::Raise(e));
                    }
                    Err(e) => return Err(e),
                };
                // Update: drop captured values, become an indirection.
                let o = &mut self.heap[p as usize];
                let old = std::mem::replace(&mut o.fields, vec![r]);
                o.kind = kind::IND;
                for c in old {
                    self.drop_val(c)?;
                }
                if rc == STATIC {
                    self.dup(r)?;
                    return Ok(r);
                }
                self.dup(r)?;
                self.drop_val(Val::P(p))?;
                Ok(r)
            }
            _ => Ok(v),
        }
    }

    /// Generic eval/apply (05-runtime.md §4). Consumes `f` and `args`.
    fn apply(&mut self, f: Val, args: Vec<Val>) -> R<Val> {
        match self.apply_step(f, args)? {
            Step::Value(v) => Ok(v),
            Step::Call(gi, all, post) => {
                let r = self.call(gi, all);
                let post: Vec<Val> = post.map(Val::P).into_iter().collect();
                let r = self.drop_on_raise(r, &post)?;
                for p in post {
                    self.drop_val(p)?;
                }
                Ok(r)
            }
        }
    }

    /// One step of eval/apply: either a value, or the final (tail) call of
    /// a closure's code, so that callers in tail position can reuse their
    /// frame (mirrors `musttail` in the native code).
    fn apply_step(&mut self, f: Val, args: Vec<Val>) -> R<Step> {
        let Val::P(p) = f else {
            return fault("apply of a non-pointer");
        };
        let (k, arity) = {
            let o = self.obj(p)?;
            (o.kind, o.tag as usize)
        };
        match k {
            kind::FUN => {
                let n = args.len();
                if n == arity {
                    self.enter_closure(p, args)
                } else if n < arity {
                    let mut fields = vec![Val::P(p)];
                    fields.extend(args);
                    let size = 8 + 8 * fields.len();
                    let tag = n as u32;
                    Ok(Step::Value(Val::P(self.alloc(
                        kind::PAP,
                        tag,
                        fields,
                        Payload::Con,
                        size,
                    ))))
                } else {
                    // Over-application: the remaining arguments are held
                    // across the call (and cleaned up if it raises).
                    let rest = args[arity..].to_vec();
                    let first = args[..arity].to_vec();
                    let r = match self.enter_closure(p, first)? {
                        Step::Value(v) => v,
                        Step::Call(gi, all, post) => {
                            let r = self.call(gi, all);
                            let mut held = rest.clone();
                            held.extend(post.map(Val::P));
                            let r = self.drop_on_raise(r, &held)?;
                            if let Some(p) = post {
                                self.drop_val(Val::P(p))?;
                            }
                            r
                        }
                    };
                    self.apply_step(r, rest)
                }
            }
            kind::PAP => {
                let fields = self.heap[p as usize].fields.clone();
                let g = fields[0];
                let m = fields.len() - 1;
                let g_arity = match g {
                    Val::P(q) => self.obj(q)?.tag as usize,
                    _ => return fault("PAP without a function"),
                };
                let rem = g_arity.saturating_sub(m);
                if rem >= 1 && args.len() > rem {
                    // Over-application of a PAP: saturate first, then apply
                    // the result to the remaining arguments.
                    let first = args[..rem].to_vec();
                    let rest = args[rem..].to_vec();
                    let r = self.apply(f, first);
                    let r = self.drop_on_raise(r, &rest)?;
                    return self.apply_step(r, rest);
                }
                if self.heap[p as usize].rc == 1 {
                    self.free_raw(p);
                } else {
                    for v in &fields {
                        self.dup(*v)?;
                    }
                    self.drop_val(Val::P(p))?;
                }
                let mut all = fields[1..].to_vec();
                all.extend(args);
                self.apply_step(g, all)
            }
            kind::THUNK | kind::IND => {
                let v = self.force(f);
                let v = self.drop_on_raise(v, &args)?;
                self.apply_step(v, args)
            }
            _ => fault(format!("apply of a non-function object (kind {k})")),
        }
    }

    /// The closure entry stub: moves (or dups) captured values out of the
    /// closure and calls the code with captured ++ args.
    fn enter_closure(&mut self, p: u32, args: Vec<Val>) -> R<Step> {
        let Payload::Code(gi) = self.heap[p as usize].payload else {
            return fault("closure without code");
        };
        let captured = self.heap[p as usize].fields.clone();
        let g = &self.m.funcs[gi];
        let unique = self.heap[p as usize].rc == 1;
        // Borrowed captured parameters must stay alive during the call.
        let any_borrowed = g.params[..captured.len()]
            .iter()
            .any(|q| q.own == Own::Borrowed);
        if unique && !any_borrowed {
            self.free_raw(p);
        } else {
            for (i, c) in captured.iter().enumerate() {
                if g.params[i].own == Own::Owned {
                    self.dup(*c)?;
                }
            }
            if !any_borrowed {
                self.drop_val(Val::P(p))?;
            }
        }
        let mut all = captured;
        all.extend(args);
        Ok(Step::Call(
            gi,
            all,
            if any_borrowed { Some(p) } else { None },
        ))
    }

    /// A new BYTES object (one allocation, as in the runtime).
    fn new_bytes(&mut self, b: Vec<u8>) -> Val {
        let size = 16 + b.len().div_ceil(8) * 8;
        Val::P(self.alloc(kind::BYTES, 0, vec![], Payload::Bytes(b), size))
    }

    /// A byte string as the runtime's `cirka_bytes_from` makes it: no bytes
    /// give a static empty string, which is not an allocation (FEAT-1002).
    fn bytes_from(&mut self, b: Vec<u8>) -> Val {
        if b.is_empty() {
            return Val::P(self.string(b""));
        }
        self.new_bytes(b)
    }

    fn bytes(&self, v: Val) -> R<&Vec<u8>> {
        let Val::P(p) = v else {
            return fault("expected a bytes object");
        };
        match &self.obj(p)?.payload {
            Payload::Bytes(b) => Ok(b),
            _ => fault("expected a bytes object"),
        }
    }

    fn prim(&mut self, p: Prim, a: &[Val]) -> R<Val> {
        if !p.is_unchecked() {
            // A failed check (an index out of bounds) is catchable.
            return match self.checked_prim(p, a) {
                Err(Exit::Panic(m)) => Err(self.error(&m, false)),
                r => r,
            };
        }
        // An unchecked access (FEAT-0069) out of bounds is a compiler bug:
        // the index was proved to be in bounds (never an exception).
        let unwinding = std::mem::replace(&mut self.unwinding, false);
        let r = self.checked_prim(p.checked(), a);
        self.unwinding = unwinding;
        match r {
            Err(Exit::Panic(m)) => fault(format!("{}: unchecked access failed: {m}", p.name())),
            r => r,
        }
    }

    fn checked_prim(&mut self, p: Prim, a: &[Val]) -> R<Val> {
        use Prim::*;
        let i = |k: usize| a[k].int();
        let fl = |k: usize| a[k].float();
        let b = |x: bool| Val::I(x as i64);
        Ok(match p {
            Add => Val::I(i(0).wrapping_add(i(1))),
            Sub => Val::I(i(0).wrapping_sub(i(1))),
            Mul => Val::I(i(0).wrapping_mul(i(1))),
            Div => {
                if i(1) == 0 {
                    return Err(self.error("divide by zero", false));
                }
                Val::I(i(0).wrapping_div(i(1)))
            }
            Rem => {
                if i(1) == 0 {
                    return Err(self.error("divide by zero", false));
                }
                Val::I(i(0).wrapping_rem(i(1)))
            }
            Neg => Val::I(i(0).wrapping_neg()),
            And => Val::I(i(0) & i(1)),
            Or => Val::I(i(0) | i(1)),
            Xor => Val::I(i(0) ^ i(1)),
            Shl => Val::I(i(0).wrapping_shl(i(1) as u32)),
            Shr => Val::I(i(0).wrapping_shr(i(1) as u32)),
            LShr => Val::I(((i(0) as u64).wrapping_shr(i(1) as u32)) as i64),
            Eq => b(i(0) == i(1)),
            Ne => b(i(0) != i(1)),
            Lt => b(i(0) < i(1)),
            Le => b(i(0) <= i(1)),
            Gt => b(i(0) > i(1)),
            Ge => b(i(0) >= i(1)),
            FAdd => Val::F(fl(0) + fl(1)),
            FSub => Val::F(fl(0) - fl(1)),
            FMul => Val::F(fl(0) * fl(1)),
            FDiv => Val::F(fl(0) / fl(1)),
            FNeg => Val::F(-fl(0)),
            FEq => b(fl(0) == fl(1)),
            FNe => b(fl(0) != fl(1)),
            FLt => b(fl(0) < fl(1)),
            FLe => b(fl(0) <= fl(1)),
            FGt => b(fl(0) > fl(1)),
            FGe => b(fl(0) >= fl(1)),
            I64ToF64 => Val::F(i(0) as f64),
            F64ToI64 => Val::I(fl(0) as i64),
            I64ToI32 => Val::I(i(0) as i32 as i64),
            I32ToI64 => Val::I(i(0) as i32 as i64),
            I64ToI8 => Val::I(i(0) as i8 as i64),
            I8ToI64 => Val::I(i(0) as i8 as i64),
            F64Bits => Val::I(fl(0).to_bits() as i64),
            BitsF64 => Val::F(f64::from_bits(i(0) as u64)),
            PtrEq => b(a[0] == a[1]),
            IsUnique => match a[0] {
                Val::P(p) => b(self.obj(p)?.rc == 1),
                _ => b(false),
            },
            // As `force`: anything but a heap thunk is a value.
            IsValue => match a[0] {
                Val::P(p) => b(!matches!(
                    self.obj(p)?.kind,
                    kind::THUNK | kind::BLACKHOLE | kind::IND
                )),
                _ => b(true),
            },
            BytesNew => {
                let n = i(0).max(0) as usize;
                let size = 16 + n.div_ceil(8) * 8;
                Val::P(self.alloc(kind::BYTES, 0, vec![], Payload::Bytes(vec![0; n]), size))
            }
            BytesLen => Val::I(self.bytes(a[0])?.len() as i64),
            BytesGet => {
                let bs = self.bytes(a[0])?;
                let k = i(1);
                if k < 0 || k as usize >= bs.len() {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                Val::I(bs[k as usize] as i64)
            }
            BytesSet => {
                let Val::P(p) = a[0] else {
                    return fault("bytes_set on a non-pointer");
                };
                let k = i(1);
                let v = i(2) as u8;
                let o = self.obj_mut(p)?;
                if o.rc != 1 {
                    return fault("bytes_set on a shared object");
                }
                match &mut o.payload {
                    Payload::Bytes(bs) if k >= 0 && (k as usize) < bs.len() => bs[k as usize] = v,
                    Payload::Bytes(_) => return Err(Exit::Panic("index out of bounds".into())),
                    _ => return fault("bytes_set on a non-bytes object"),
                }
                Val::I(0)
            }
            BytesData => Val::I(0),
            ArrayNew => {
                let n = i(0).max(0) as usize;
                let init = a[1];
                if n == 0 {
                    self.drop_val(init)?;
                } else {
                    for _ in 1..n {
                        self.dup(init)?;
                    }
                }
                Val::P(self.alloc(kind::ARRAY, 0, vec![init; n], Payload::Array, 16 + 8 * n))
            }
            ArrayLen => {
                let Val::P(p) = a[0] else {
                    return fault("array_len on a non-pointer");
                };
                Val::I(self.obj(p)?.fields.len() as i64)
            }
            ArrayGet => {
                let Val::P(p) = a[0] else {
                    return fault("array_get on a non-pointer");
                };
                let o = self.obj(p)?;
                let k = i(1);
                if k < 0 || k as usize >= o.fields.len() {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                o.fields[k as usize]
            }
            ThunkInit => {
                let Val::P(t) = a[0] else {
                    return fault("thunk_init on a non-pointer");
                };
                let k = i(1) as usize;
                let o = self.obj_mut(t)?;
                if o.kind != kind::THUNK || k >= o.fields.len() {
                    return fault("thunk_init on a bad thunk slot");
                }
                let old = std::mem::replace(&mut o.fields[k], a[2]);
                self.drop_val(old)?;
                Val::I(0)
            }
            CycleCandidate => {
                self.cycle_candidate(a[0])?;
                Val::I(0)
            }
            ArraySet | ArraySetShared => {
                let shared_ok = p == ArraySetShared;
                let Val::P(p) = a[0] else {
                    return fault("array_set on a non-pointer");
                };
                let k = i(1);
                let o = self.obj_mut(p)?;
                if o.rc != 1 && !shared_ok {
                    return fault("array_set on a shared object");
                }
                if k < 0 || k as usize >= o.fields.len() {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                let old = std::mem::replace(&mut o.fields[k as usize], a[2]);
                self.drop_val(old)?;
                Val::I(0)
            }
            BytesGetI64 | BytesGetF64 => {
                let bs = self.bytes(a[0])?;
                let k = i(1);
                if k < 0 || (k as usize) >= bs.len() / 8 {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                let w: [u8; 8] = bs[8 * k as usize..8 * k as usize + 8].try_into().unwrap();
                let w = i64::from_le_bytes(w);
                if p == BytesGetI64 {
                    Val::I(w)
                } else {
                    Val::F(f64::from_bits(w as u64))
                }
            }
            BytesSetI64 | BytesSetF64 | BytesSetI64Shared | BytesSetF64Shared => {
                let shared_ok = matches!(p, BytesSetI64Shared | BytesSetF64Shared);
                let Val::P(ptr) = a[0] else {
                    return fault("bytes_set on a non-pointer");
                };
                let k = i(1);
                let w = if matches!(p, BytesSetI64 | BytesSetI64Shared) {
                    i(2)
                } else {
                    fl(2).to_bits() as i64
                };
                let o = self.obj_mut(ptr)?;
                if o.rc != 1 && !shared_ok {
                    return fault("bytes_set on a shared object");
                }
                match &mut o.payload {
                    Payload::Bytes(bs) if k >= 0 && (k as usize) < bs.len() / 8 => {
                        let at = 8 * k as usize;
                        bs[at..at + 8].copy_from_slice(&w.to_le_bytes());
                    }
                    Payload::Bytes(_) => return Err(Exit::Panic("index out of bounds".into())),
                    _ => return fault("bytes_set on a non-bytes object"),
                }
                Val::I(0)
            }
            BytesUnique => {
                let Val::P(ptr) = a[0] else {
                    return fault("bytes_unique on a non-pointer");
                };
                let o = self.obj(ptr)?;
                if o.rc == 1 {
                    a[0]
                } else {
                    let Payload::Bytes(bs) = &o.payload else {
                        return fault("bytes_unique on a non-bytes object");
                    };
                    let bs = bs.clone();
                    let size = 16 + bs.len().div_ceil(8) * 8;
                    self.stats.array_copies += 1;
                    self.drop_val(a[0])?;
                    Val::P(self.alloc(kind::BYTES, 0, vec![], Payload::Bytes(bs), size))
                }
            }
            BytesResize => {
                let Val::P(ptr) = a[0] else {
                    return fault("bytes_resize on a non-pointer");
                };
                let n = i(1).max(0) as usize;
                let size = 16 + n.div_ceil(8) * 8;
                let o = self.obj_mut(ptr)?;
                let Payload::Bytes(bs) = &mut o.payload else {
                    return fault("bytes_resize on a non-bytes object");
                };
                if o.rc == 1 {
                    // In place, counted as a new object and the old one
                    // freed (as the native runtime counts it, whether it
                    // reallocates or copies).
                    bs.resize(n, 0);
                    o.size = size;
                    self.stats.allocs += 1;
                    self.stats.max_live = self.stats.max_live.max(self.live + 1);
                    self.stats.frees += 1;
                    a[0]
                } else {
                    let mut bs = bs.clone();
                    bs.resize(n, 0);
                    self.stats.array_copies += 1;
                    self.drop_val(a[0])?;
                    Val::P(self.alloc(kind::BYTES, 0, vec![], Payload::Bytes(bs), size))
                }
            }
            ArrayUnique => {
                let Val::P(p) = a[0] else {
                    return fault("array_unique on a non-pointer");
                };
                let o = self.obj(p)?;
                if o.rc == 1 {
                    a[0]
                } else {
                    let fields = o.fields.clone();
                    let n = fields.len();
                    for &f in &fields {
                        self.dup(f)?;
                    }
                    self.stats.array_copies += 1;
                    self.drop_val(a[0])?;
                    Val::P(self.alloc(kind::ARRAY, 0, fields, Payload::Array, 16 + 8 * n))
                }
            }
            BytesGetUnchecked
            | BytesSetUnchecked
            | ArrayGetUnchecked
            | ArraySetUnchecked
            | BytesGetI64Unchecked
            | BytesSetI64Unchecked
            | BytesGetF64Unchecked
            | BytesSetF64Unchecked
            | ArraySetSharedUnchecked
            | BytesSetI64SharedUnchecked
            | BytesSetF64SharedUnchecked
            | DivNz
            | RemNz => return fault("unchecked access not normalized"),
        })
    }

    /// Runtime functions callable through `extern` in the interpreter.
    fn external(&mut self, name: &str, a: &[Val]) -> R<Val> {
        if let Some(r) = self.std_extern(name, a) {
            return r;
        }
        if let Some(r) = self.os_extern(name, a) {
            return r;
        }
        if let Some(r) = self.dense_extern(name, a) {
            return r;
        }
        let unit = Val::I(0);
        match name {
            "cirka_write_i64" => {
                let _ = write!(StrW(&mut self.out), "{}", a[0].int());
                Ok(unit)
            }
            "cirka_write_f64" => {
                let s = crate::interp::format_f64(a[0].float());
                self.out.extend_from_slice(s.as_bytes());
                Ok(unit)
            }
            "cirka_write_char" => {
                let c = char::from_u32(a[0].int() as u32).unwrap_or('\u{fffd}');
                let mut buf = [0u8; 4];
                self.out
                    .extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                Ok(unit)
            }
            "cirka_write_bytes" => {
                let b = self.bytes(a[0])?.clone();
                self.out.extend_from_slice(&b);
                Ok(unit)
            }
            "cirka_ewrite_bytes" => {
                let b = self.bytes(a[0])?.clone();
                self.err.extend_from_slice(&b);
                Ok(unit)
            }
            // `<prog>: <msg>`, which the interpreter writes as its own
            // errors (05-runtime.md §6.5).
            "cirka_report_error" => {
                let b = message_text(self.bytes(a[0])?);
                let prefix = format!("{}: ", self.error_prefix());
                self.err.extend_from_slice(prefix.as_bytes());
                self.err.extend_from_slice(&b);
                self.err.push(b'\n');
                Ok(unit)
            }
            "cirka_exception_is_message" => Ok(Val::I(self.is_message(a[0])? as i64)),
            "cirka_f64_to_bytes" => {
                let b = crate::interp::format_f64(a[0].float()).into_bytes();
                let size = 16 + b.len().div_ceil(8) * 8;
                Ok(Val::P(self.alloc(
                    kind::BYTES,
                    0,
                    vec![],
                    Payload::Bytes(b),
                    size,
                )))
            }
            "sqrt" => Ok(Val::F(a[0].float().sqrt())),
            "trunc" => Ok(Val::F(a[0].float().trunc())),
            "exp" => Ok(Val::F(a[0].float().exp())),
            "log" => Ok(Val::F(a[0].float().ln())),
            "sin" => Ok(Val::F(a[0].float().sin())),
            "cos" => Ok(Val::F(a[0].float().cos())),
            "tan" => Ok(Val::F(a[0].float().tan())),
            "asin" => Ok(Val::F(a[0].float().asin())),
            "acos" => Ok(Val::F(a[0].float().acos())),
            "atan" => Ok(Val::F(a[0].float().atan())),
            "sinh" => Ok(Val::F(a[0].float().sinh())),
            "cosh" => Ok(Val::F(a[0].float().cosh())),
            "tanh" => Ok(Val::F(a[0].float().tanh())),
            "atan2" => Ok(Val::F(a[0].float().atan2(a[1].float()))),
            "pow" => Ok(Val::F(a[0].float().powf(a[1].float()))),
            "cirka_f32_show_hs" => Ok(self.bytes_from(show_hs(a[0].float(), true).into_bytes())),
            "cirka_f32_round" => Ok(Val::F(a[0].float() as f32 as f64)),
            "cirka_f64_bits" => Ok(Val::I(a[0].float().to_bits() as i64)),
            "cirka_f64_from_bits" => Ok(Val::F(f64::from_bits(a[0].int() as u64))),
            "cirka_big_from_int" => Ok(self.bytes_from(crate::big::from_int(a[0].int()))),
            "cirka_big_from_double" => Ok(self.bytes_from(crate::big::from_double(a[0].float()))),
            "cirka_big_fits_int" => Ok(Val::I(crate::big::fits_int(self.bytes(a[0])?))),
            "cirka_big_to_int" => Ok(Val::I(crate::big::to_int(self.bytes(a[0])?))),
            "cirka_big_to_double" => Ok(Val::F(crate::big::to_double(self.bytes(a[0])?))),
            "cirka_big_cmp" => {
                let x = self.bytes(a[0])?.clone();
                Ok(Val::I(crate::big::cmp(&x, self.bytes(a[1])?)))
            }
            "cirka_big_op" => {
                let x = self.bytes(a[1])?.clone();
                let r = crate::big::op(a[0].int(), &x, self.bytes(a[2])?);
                Ok(self.bytes_from(r))
            }
            "cirka_big_show" => {
                let r = crate::big::show(self.bytes(a[0])?);
                Ok(self.bytes_from(r))
            }
            "cirka_big_read" => {
                let r = crate::big::read(self.bytes(a[0])?, a[1].int() != 0);
                Ok(self.bytes_from(r))
            }
            "cirka_f64_show_hs" => {
                let b = show_hs(a[0].float(), false).into_bytes();
                let size = 16 + b.len().div_ceil(8) * 8;
                Ok(Val::P(self.alloc(
                    kind::BYTES,
                    0,
                    vec![],
                    Payload::Bytes(b),
                    size,
                )))
            }
            "cirka_parse_f64" => {
                let b = self.bytes(a[0])?.clone();
                Ok(Val::F(
                    std::str::from_utf8(&b)
                        .ok()
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(f64::NAN),
                ))
            }
            "cirka_flush" => Ok(unit),
            "cirka_exit" => Err(Exit::Code(a[0].int())),
            "cirka_exit_signal" => Err(Exit::Signal(a[0].int())),
            "cirka_peek_byte" => {
                self.want_stdin(1);
                Ok(Val::I(
                    self.stdin.get(self.stdin_pos).map_or(-1, |b| *b as i64),
                ))
            }
            "cirka_read_byte" => {
                self.want_stdin(1);
                let r = match self.stdin.get(self.stdin_pos) {
                    Some(b) => {
                        self.stdin_pos += 1;
                        *b as i64
                    }
                    None => -1,
                };
                Ok(Val::I(r))
            }
            // The text of stdin for the Haskell handles (BUG-0061), as the
            // runtime's: a malformed sequence stays unread.
            "cirka_read_char" => {
                // A streamed input is read until the character is whole.
                self.want_stdin(1);
                while self.stdin.len() > self.stdin_pos
                    && matches!(
                        utf8::first(&self.stdin[self.stdin_pos..]),
                        utf8::Seq::Short(_)
                    )
                    && self.more_stdin()
                {}
                let rest = &self.stdin[self.stdin_pos..];
                Ok(Val::I(match rest.first() {
                    None => -1,
                    Some(&c) => match utf8::first(rest) {
                        utf8::Seq::Char(ch, k) => {
                            self.stdin_pos += k;
                            i64::from(ch)
                        }
                        _ => -1 - i64::from(c),
                    },
                }))
            }
            "cirka_read_text_line" => {
                self.want_line();
                let rest = &self.stdin[self.stdin_pos..];
                let mut i = 0;
                let line = loop {
                    let Some(&c) = rest.get(i) else {
                        break Ok(i);
                    };
                    if c == b'\n' {
                        break Ok(i + 1);
                    }
                    match utf8::first(&rest[i..]) {
                        utf8::Seq::Char(_, k) => i += k,
                        _ => break Err(c),
                    }
                };
                let b = match line {
                    Ok(n) => {
                        let b = rest[..n].to_vec();
                        self.stdin_pos += n;
                        b
                    }
                    Err(c) => vec![c],
                };
                Ok(self.bytes_from(b))
            }
            "cirka_utf8_decode" => {
                let s = self.bytes(a[0])?;
                let n = (a[2].int().max(0) as usize).min(s.len());
                let i = a[1].int().max(0) as usize;
                let r = match s.get(i..n).filter(|r| !r.is_empty()).map(utf8::first) {
                    Some(utf8::Seq::Char(c, k)) => (i64::from(c) << 3) | k as i64,
                    _ => -1,
                };
                Ok(Val::I(r))
            }
            "cirka_argc" => Ok(Val::I(self.args.len() as i64)),
            "cirka_arg" => {
                let k = a[0].int();
                let Some(b) = usize::try_from(k)
                    .ok()
                    .and_then(|k| self.args.get(k))
                    .cloned()
                else {
                    return Err(Exit::Panic("argument index out of range".into()));
                };
                Ok(self.bytes_from(b))
            }
            "cirka_prog_name" => {
                // GHC's test binaries are named `prog` too.
                let b = self
                    .prog_name
                    .as_deref()
                    .unwrap_or("prog")
                    .as_bytes()
                    .to_vec();
                Ok(Val::P(self.alloc(
                    kind::BYTES,
                    0,
                    vec![],
                    Payload::Bytes(b),
                    24,
                )))
            }
            "cirka_mutvar_new" => {
                self.dup(a[0])?;
                let r = Val::P(self.alloc(kind::MUTVAR, 0, vec![a[0]], Payload::Con, 16));
                // A reference may come to point to itself.
                self.cycle_candidate(r)?;
                Ok(r)
            }
            // Regions (FEAT-0049): a FOREIGN object whose fields are the
            // cells; a cell is addressed by (region << 32) | index.
            "cirka_region_new" => Ok(Val::P(self.alloc(
                kind::FOREIGN,
                0,
                vec![],
                Payload::Con,
                24,
            ))),
            "cirka_region_free" => {
                let Val::P(r) = a[0] else {
                    return fault("expected a region");
                };
                let o = self.obj_mut(r)?;
                o.tag = 1;
                for v in std::mem::take(&mut o.fields) {
                    self.drop_val(v)?;
                }
                Ok(Val::I(0))
            }
            "cirka_region_cell" => {
                let Val::P(r) = a[0] else {
                    return fault("expected a region");
                };
                self.dup(a[1])?;
                let o = self.obj_mut(r)?;
                if o.tag != 0 {
                    return fault("a cell of an ended region");
                }
                o.fields.push(a[1]);
                Ok(Val::I(((r as i64) << 32) | (o.fields.len() as i64 - 1)))
            }
            "cirka_region_get" | "cirka_region_set" => {
                let h = a[0].int();
                let (r, i) = ((h >> 32) as u32, (h & 0xffff_ffff) as usize);
                let o = self.obj(r)?;
                if o.kind != kind::FOREIGN || o.tag != 0 || i >= o.fields.len() {
                    return fault("a cell of an ended region");
                }
                if name == "cirka_region_get" {
                    let v = o.fields[i];
                    self.dup(v)?;
                    return Ok(v);
                }
                self.dup(a[1])?;
                let old = std::mem::replace(&mut self.obj_mut(r)?.fields[i], a[1]);
                self.drop_val(old)?;
                Ok(Val::I(0))
            }
            "cirka_mutvar_read" => {
                let Val::P(r) = a[0] else {
                    return fault("expected a mutvar");
                };
                let v = self.obj(r)?.fields[0];
                self.dup(v)?;
                Ok(v)
            }
            "cirka_mutvar_write" => {
                let Val::P(r) = a[0] else {
                    return fault("expected a mutvar");
                };
                self.dup(a[1])?;
                let old = std::mem::replace(&mut self.obj_mut(r)?.fields[0], a[1]);
                self.drop_val(old)?;
                Ok(unit)
            }
            "cirka_mutvar_cas" => {
                let Val::P(r) = a[0] else {
                    return fault("expected a mutvar");
                };
                if !same_ptr(self.obj(r)?.fields[0], a[1]) {
                    return Ok(Val::I(0));
                }
                self.dup(a[2])?;
                let old = std::mem::replace(&mut self.obj_mut(r)?.fields[0], a[2]);
                self.drop_val(old)?;
                Ok(Val::I(1))
            }
            // Synchronization objects (05-runtime.md §9.4) with one thread:
            // the fields are the values held (an MVar has 0 or 1, a channel
            // is a FIFO). Waiting would wait forever, as in GHC.
            "cirka_mvar_new" | "cirka_mvar_new_empty" | "cirka_chan_new" => {
                let mut fields = vec![];
                if name == "cirka_mvar_new" {
                    self.dup(a[0])?;
                    fields.push(a[0]);
                }
                let tag = u32::from(name == "cirka_chan_new");
                Ok(Val::P(self.alloc(
                    kind::MVAR,
                    tag,
                    fields,
                    Payload::Con,
                    16,
                )))
            }
            "cirka_mvar_take" | "cirka_mvar_read" | "cirka_chan_recv" => {
                let p = self.sync_obj(a[0])?;
                if self.obj(p)?.fields.is_empty() {
                    return Err(Exit::Panic(BLOCKED.into()));
                }
                if name == "cirka_mvar_read" {
                    let v = self.obj(p)?.fields[0];
                    self.dup(v)?;
                    return Ok(v);
                }
                Ok(self.obj_mut(p)?.fields.remove(0))
            }
            "cirka_mvar_try_take" | "cirka_chan_try_recv" => {
                let p = self.sync_obj(a[0])?;
                if self.obj(p)?.fields.is_empty() {
                    self.dup(a[1])?;
                    return Ok(a[1]);
                }
                Ok(self.obj_mut(p)?.fields.remove(0))
            }
            "cirka_mvar_put" | "cirka_mvar_try_put" | "cirka_chan_send" => {
                let p = self.sync_obj(a[0])?;
                if name != "cirka_chan_send" && !self.obj(p)?.fields.is_empty() {
                    if name == "cirka_mvar_put" {
                        return Err(Exit::Panic(BLOCKED.into()));
                    }
                    return Ok(Val::I(0));
                }
                self.dup(a[1])?;
                self.obj_mut(p)?.fields.push(a[1]);
                Ok(Val::I(i64::from(name == "cirka_mvar_try_put")))
            }
            "cirka_chan_len" => {
                let p = self.sync_obj(a[0])?;
                Ok(Val::I(self.obj(p)?.fields.len() as i64))
            }
            // The interpreter runs one thread (05-runtime.md §9.7).
            "cirka_thread_spawn" | "cirka_thread_join" => {
                Err(self.unsupported(name, "the interpreter and the VM run on one thread"))
            }
            "cirka_thread_id" | "cirka_cpu_count" => Ok(Val::I(1)),
            "cirka_thread_yield" => Ok(Val::I(0)),
            // Byte string operations of the support library (FEAT-0095).
            "cirka_bytes_copy" => {
                let (off, i, n) = (a[1].int(), a[3].int(), a[4].int());
                if n <= 0 {
                    return Ok(Val::I(0));
                }
                let fits = |i: i64, len: usize| i >= 0 && n <= len as i64 - i;
                let src = self.bytes(a[2])?;
                if !fits(i, src.len()) {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                let chunk = src[i as usize..(i + n) as usize].to_vec();
                let Val::P(p) = a[0] else {
                    return fault("expected a bytes object");
                };
                match &mut self.obj_mut(p)?.payload {
                    Payload::Bytes(d) if fits(off, d.len()) => {
                        d[off as usize..(off + n) as usize].copy_from_slice(&chunk);
                        Ok(Val::I(0))
                    }
                    Payload::Bytes(_) => Err(Exit::Panic("index out of bounds".into())),
                    _ => fault("expected a bytes object"),
                }
            }
            "cirka_bytes_index" => {
                let (b, i, j) = (a[1].int(), a[2].int(), a[3].int());
                if i >= j {
                    return Ok(Val::I(-1));
                }
                let s = self.bytes(a[0])?;
                if i < 0 || j > s.len() as i64 {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                let found = s[i as usize..j as usize]
                    .iter()
                    .position(|&x| i64::from(x) == b);
                Ok(Val::I(found.map_or(-1, |k| i + k as i64)))
            }
            "cirka_bytes_eq" => {
                let (i, j, n) = (a[1].int(), a[3].int(), a[4].int());
                if n <= 0 {
                    return Ok(Val::I(1));
                }
                let fits = |i: i64, len: usize| i >= 0 && n <= len as i64 - i;
                let (s, t) = (self.bytes(a[0])?, self.bytes(a[2])?);
                if !fits(i, s.len()) || !fits(j, t.len()) {
                    return Err(Exit::Panic("index out of bounds".into()));
                }
                let eq = s[i as usize..(i + n) as usize] == t[j as usize..(j + n) as usize];
                Ok(Val::I(eq as i64))
            }
            "cirka_bytes_store" => {
                let b = self.bytes(a[0])?.clone();
                crate::ffi::bytes_store(a[1].int(), &b)
                    .map(|_| Val::I(0))
                    .or_else(fault)
            }
            "cirka_bytes_fill" => {
                let Val::P(p) = a[0] else {
                    return fault("expected a bytes object");
                };
                let n = self.bytes(a[0])?.len();
                let b = crate::ffi::bytes_load(a[1].int(), n).or_else(fault)?;
                match &mut self.obj_mut(p)?.payload {
                    Payload::Bytes(d) => d.copy_from_slice(&b),
                    _ => return fault("expected a bytes object"),
                }
                Ok(Val::I(0))
            }
            "cirka_bytes_addr" => {
                let Val::P(p) = a[0] else {
                    return fault("expected a bytes object");
                };
                match &mut self.obj_mut(p)?.payload {
                    Payload::Bytes(d) => Ok(Val::I(d.as_mut_ptr() as i64)),
                    _ => fault("expected a bytes object"),
                }
            }
            "cirka_bytes_touch" => {
                self.bytes(a[0])?;
                Ok(Val::I(0))
            }
            "cirka_bytes_load" => {
                let b = crate::ffi::bytes_load(a[1].int(), a[0].int().max(0) as usize);
                match b {
                    Ok(b) => Ok(self.new_bytes(b)),
                    Err(e) => fault(e),
                }
            }
            "cirka_mem_read" => crate::ffi::mem_read(a[0].int(), a[1].int())
                .map(Val::I)
                .or_else(fault),
            "cirka_mem_write" => crate::ffi::mem_write(a[0].int(), a[1].int(), a[2].int())
                .map(|_| unit)
                .or_else(fault),
            "cirka_mem_read_f" => crate::ffi::mem_read_f(a[0].int(), a[1].int())
                .map(Val::F)
                .or_else(fault),
            "cirka_mem_write_f" => crate::ffi::mem_write_f(a[0].int(), a[1].int(), a[2].float())
                .map(|_| unit)
                .or_else(fault),
            "cirka_panic_bytes" => {
                if self.unwinding {
                    // The message (borrowed) is the exception.
                    self.dup(a[0])?;
                    return Err(Exit::Raise(a[0]));
                }
                // Printed as the runtime's `report_error` (BUG-0062).
                let b = message_text(self.bytes(a[0])?);
                Err(Exit::Panic(String::from_utf8_lossy(&b).into_owned()))
            }
            _ => Err(self.unsupported(
                name,
                "the interpreter and the VM do not have this runtime function",
            )),
        }
    }
}

/// The bytes of a message as the runtime prints it: without the
/// surrogates that aCHC's messages keep in generalized UTF-8 (`report_error`
/// in `start.rs`, BUG-0062).
fn message_text(b: &[u8]) -> Vec<u8> {
    let mut t = Vec::with_capacity(b.len());
    utf8::without_surrogates(b, |p| t.extend_from_slice(p));
    t
}

impl Interp<'_> {
    /// Committed output of aCHC's handles (`put_bytes` in `io.rs`): the
    /// captured stdout or stderr, or a file. 0, or `-errno`.
    fn put_bytes(&mut self, fd: i64, d: &[u8]) -> i64 {
        use std::io::Write;
        match fd {
            1 => {
                self.out.extend_from_slice(d);
                0
            }
            2 => {
                self.err.extend_from_slice(d);
                0
            }
            _ => {
                let r = match self.files.get_mut(&fd) {
                    None => -9,
                    Some(f) => f
                        .write_all(d)
                        .map_or_else(|e| -i64::from(e.raw_os_error().unwrap_or(5)), |_| 0),
                };
                self.broken |= r == -EPIPE;
                r
            }
        }
    }

    /// The runtime functions of the standard library (`stdio.rs` in
    /// `cirka-runtime`), with files of this process and the captured
    /// standard streams. `None` for other names.
    fn std_extern(&mut self, name: &str, a: &[Val]) -> Option<R<Val>> {
        use std::io::{Read, Write};
        let os = |e: &std::io::Error| i64::from(e.raw_os_error().unwrap_or(5));
        Some(match name {
            "cirka_errno" => Ok(Val::I(self.errno)),
            "cirka_strerror" => {
                let t = strerror(a[0].int()).into_bytes();
                Ok(self.bytes_from(t))
            }
            "cirka_fs_open" => (|| {
                let path = self.c_path(a[0])?;
                let mut o = std::fs::OpenOptions::new();
                match a[1].int() {
                    0 => o.read(true),
                    1 => o.write(true).create(true).truncate(true),
                    _ => o.append(true).create(true),
                };
                Ok(Val::I(match o.open(&path) {
                    // A directory opens for reading (as with open(2)), and
                    // the descriptor is the lowest free one, as open(2)'s
                    // (a closed file's number is used again, FEAT-0148).
                    Ok(f) => {
                        let fd = (3..).find(|n| !self.files.contains_key(n)).unwrap_or(3);
                        self.files.insert(fd, f);
                        fd
                    }
                    Err(e) => -os(&e),
                }))
            })(),
            "cirka_fs_remove" => (|| {
                let path = self.c_path(a[0])?;
                Ok(Val::I(
                    std::fs::remove_file(&path).map_or_else(|e| -os(&e), |_| 0),
                ))
            })(),
            "cirka_fd_read" => {
                let (fd, max) = (a[0].int(), a[1].int());
                let mut buf = Vec::new();
                let r = if fd == 0 {
                    // A streamed input, as the runtime's `stdin_read`: one
                    // read for a bounded request with nothing read ahead,
                    // else up to the end.
                    if max < 0 {
                        while self.more_stdin() {}
                    } else if max > 0 {
                        self.want_stdin(1);
                    }
                    let rest = &self.stdin[self.stdin_pos..];
                    let n = if max < 0 {
                        rest.len()
                    } else {
                        rest.len().min(max as usize)
                    };
                    buf.extend_from_slice(&rest[..n]);
                    self.stdin_pos += n;
                    Ok(())
                } else {
                    match self.files.get_mut(&fd) {
                        None => Err(9),
                        Some(f) if max < 0 => {
                            f.read_to_end(&mut buf).map(|_| ()).map_err(|e| os(&e))
                        }
                        Some(f) => {
                            buf.resize(max.max(1) as usize, 0);
                            match f.read(&mut buf) {
                                Ok(n) => {
                                    buf.truncate(n);
                                    Ok(())
                                }
                                Err(e) => Err(os(&e)),
                            }
                        }
                    }
                };
                self.errno = match r {
                    Ok(()) => 0,
                    Err(e) => {
                        buf.clear();
                        e
                    }
                };
                Ok(self.bytes_from(buf))
            }
            "cirka_fd_read_text" => {
                let (fd, max) = (a[0].int(), a[1].int().clamp(4, 1 << 30) as usize);
                let mut buf = Vec::new();
                let r = match self.files.get_mut(&fd) {
                    None => Err(9),
                    Some(f) => read_text(f, max, &mut buf).map_err(|e| os(&e)),
                };
                self.errno = match r {
                    Ok(()) => 0,
                    Err(e) => {
                        buf.clear();
                        e
                    }
                };
                Ok(self.bytes_from(buf))
            }
            "cirka_fd_kind" => Ok(Val::I(match self.files.get(&a[0].int()) {
                None => -9,
                Some(f) => match f.metadata() {
                    Ok(m) if m.is_file() => 1,
                    Ok(m) if m.is_dir() => 2,
                    Ok(_) => 0,
                    Err(e) => -os(&e),
                },
            })),
            // The output of aCHC's handles (`io.rs`, BUG-0062, BUG-0063).
            "cirka_std_mode" => Ok(Val::I(match a[0].int() {
                fd @ 0..=2 => self.std_mode[fd as usize],
                _ => 2,
            })),
            "cirka_set_std_mode" => {
                if let fd @ 0..=2 = a[0].int() {
                    self.std_mode[fd as usize] = a[1].int();
                }
                Ok(Val::I(0))
            }
            "cirka_put_commit" => (|| {
                let b = self.bytes(a[1])?;
                let mut d = b[..usize::try_from(a[2].int()).unwrap_or(0).min(b.len())].to_vec();
                let mut bad = 0;
                if a[3].int() & 4 != 0
                    && let Some((i, c)) = utf8::first_surrogate(&d)
                {
                    d.truncate(i);
                    bad = i64::from(c) + 1;
                }
                Ok(Val::I(match self.put_bytes(a[0].int(), &d) {
                    0 => bad,
                    e => e,
                }))
            })(),
            "cirka_put_word" => {
                let b = a[1].int().to_le_bytes();
                let k = usize::try_from(a[2].int()).unwrap_or(0).min(8);
                Ok(Val::I(self.put_bytes(a[0].int(), &b[..k])))
            }
            "cirka_bytes_of_word" => {
                let mut b = vec![0u8; usize::try_from(a[1].int()).unwrap_or(0).max(8)];
                b[..8].copy_from_slice(&a[0].int().to_le_bytes());
                Ok(self.new_bytes(b))
            }
            "cirka_std_put_char" => {
                let fd = a[0].int();
                let mode = match fd {
                    0..=2 => self.std_mode[fd as usize],
                    _ => 2,
                };
                self.std_extern("cirka_put_char", &[Val::I(fd), Val::I(mode), a[1]])
                    .expect("cirka_put_char is a runtime function")
            }
            "cirka_std_put_message" => Ok(self.new_bytes(
                format!(
                    "{}: {}: invalid argument (cannot encode character '\\{}')",
                    if a[0].int() == 2 {
                        "<stderr>"
                    } else {
                        "<stdout>"
                    },
                    if a[1].int() == 0 {
                        "hPutChar"
                    } else {
                        "commitBuffer"
                    },
                    a[2].int() - 1
                )
                .into_bytes(),
            )),
            "cirka_put_char" => {
                let c = a[2].int();
                Ok(Val::I(
                    match u32::try_from(c).ok().and_then(char::from_u32) {
                        None => c + 1,
                        Some(ch) => {
                            let mut buf = [0u8; 4];
                            self.put_bytes(a[0].int(), ch.encode_utf8(&mut buf).as_bytes())
                        }
                    },
                ))
            }
            "cirka_fd_write" => (|| {
                let fd = a[0].int();
                let b = self.bytes(a[1])?.clone();
                let r = match fd {
                    1 => {
                        self.out.extend_from_slice(&b);
                        0
                    }
                    2 => {
                        self.err.extend_from_slice(&b);
                        0
                    }
                    _ => match self.files.get_mut(&fd) {
                        None => -9,
                        Some(f) => f.write_all(&b).map_or_else(|e| -os(&e), |_| 0),
                    },
                };
                // Natively `SIGPIPE` ends the program (05-runtime.md §7).
                self.broken |= r == -EPIPE;
                Ok(Val::I(r))
            })(),
            "cirka_fd_close" => Ok(Val::I(match self.files.remove(&a[0].int()) {
                Some(_) => 0,
                None => -9,
            })),
            "cirka_stdin_eof" => {
                self.want_stdin(1);
                Ok(Val::I(i64::from(self.stdin_pos >= self.stdin.len())))
            }
            "cirka_read_line" => {
                self.want_line();
                let rest = &self.stdin[self.stdin_pos..];
                let n = rest.iter().position(|&b| b == 10).unwrap_or(rest.len());
                let mut line = rest[..n].to_vec();
                self.stdin_pos += (n + 1).min(rest.len());
                if line.last() == Some(&13) {
                    line.pop();
                }
                Ok(self.bytes_from(line))
            }
            "cirka_getenv" | "cirka_env_has" => (|| {
                let n = String::from_utf8_lossy(self.bytes(a[0])?).into_owned();
                let v = std::env::var_os(&n);
                Ok(if name == "cirka_env_has" {
                    Val::I(i64::from(v.is_some()))
                } else {
                    #[cfg(unix)]
                    let b = {
                        use std::os::unix::ffi::OsStrExt;
                        v.map(|v| v.as_bytes().to_vec()).unwrap_or_default()
                    };
                    // Windows' environment is UTF-16: the bytes of its UTF-8.
                    #[cfg(not(unix))]
                    let b = v
                        .map(|v| v.to_string_lossy().into_owned().into_bytes())
                        .unwrap_or_default();
                    self.bytes_from(b)
                })
            })(),
            "cirka_clock_ns" => {
                let ns = if a[0].int() == 0 {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos() as i64)
                } else {
                    static START: std::sync::OnceLock<std::time::Instant> =
                        std::sync::OnceLock::new();
                    START
                        .get_or_init(std::time::Instant::now)
                        .elapsed()
                        .as_nanos() as i64
                };
                Ok(Val::I(ns))
            }
            "cirka_random_u64" => (|| {
                #[cfg(unix)]
                let b = {
                    use std::io::Read;
                    let mut b = [0u8; 8];
                    std::fs::File::open("/dev/urandom")
                        .and_then(|mut f| f.read_exact(&mut b))
                        .map_err(|e| Exit::Panic(format!("getrandom failed: {e}")))?;
                    b
                };
                // No `/dev/urandom`: the system's generator
                // (`BCryptGenRandom`).
                #[cfg(not(unix))]
                let b = crate::ffi::random_u64()
                    .map_err(|e| Exit::Panic(format!("getrandom failed: {e}")))?
                    .to_ne_bytes();
                Ok(Val::I(i64::from_ne_bytes(b)))
            })(),
            "cirka_cstring_new" => (|| {
                let mut b = self.bytes(a[0])?.clone();
                b.push(0);
                let p = match crate::ffi::call(
                    "malloc",
                    cirka_core::CTypes(&[]),
                    &cirka_core::CSig::scalars(&[crate::CTy::U64], crate::CTy::Ptr),
                    &[crate::ffi::Arg::I(b.len() as i64)],
                ) {
                    Ok(crate::ffi::Ret::I(p)) if p != 0 => p,
                    _ => return fault(OUT_OF_MEMORY),
                };
                for (i, x) in b.iter().enumerate() {
                    crate::ffi::mem_write(p + i as i64, 1, i64::from(*x)).or_else(fault)?;
                }
                Ok(Val::I(p))
            })(),
            "cirka_cstring_peek" => (|| {
                let (p, n) = (a[0].int(), a[1].int().max(0));
                let mut b = Vec::with_capacity(n as usize);
                for i in 0..n {
                    b.push(crate::ffi::mem_read(p + i, 1).or_else(fault)? as u8);
                }
                Ok(self.bytes_from(b))
            })(),
            _ => return None,
        })
    }
}

/// The runtime's table of error texts (`cirka_strerror`): one file for both.
#[path = "../../cirka-runtime/src/errno_text.rs"]
mod errno_text;

/// The runtime's UTF-8 sequences: the text of the Haskell handles (cut
/// sequences of `cirka_fd_read_text`, the decoders of BUG-0061).
#[path = "../../cirka-runtime/src/utf8.rs"]
mod utf8;

/// `cirka_fd_read_text` on a file of the interpreter: one read of up to
/// `max` bytes and the rest of a UTF-8 sequence that it cut (within
/// `utf8::ROOM`; FEAT-0148).
fn read_text(f: &mut std::fs::File, max: usize, buf: &mut Vec<u8>) -> std::io::Result<()> {
    use std::io::{ErrorKind, Read};
    use utf8::{ROOM, cut};
    let mut read = |b: &mut [u8]| loop {
        match f.read(b) {
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            r => break r,
        }
    };
    buf.resize(max, 0);
    let n = read(buf)?;
    buf.truncate(n);
    let mut end = n == 0;
    while !end {
        let Some((_, lack)) = cut(buf) else { break };
        if buf.len() + lack > max + ROOM {
            break;
        }
        let mut more = [0; 4];
        let mut got = 0;
        while got < lack {
            match read(&mut more[got..lack])? {
                0 => {
                    end = true;
                    break;
                }
                k => got += k,
            }
        }
        buf.extend_from_slice(&more[..got]);
    }
    Ok(())
}

/// The runtime's text for an error number (`cirka_strerror`).
fn strerror(e: i64) -> String {
    // The table is glibc's; macOS numbers differ above 34, so its own
    // text is used (a number it rejects falls back to the table).
    #[cfg(target_os = "macos")]
    if let Some(t) = crate::ffi::strerror(e) {
        return t;
    }
    match usize::try_from(e)
        .ok()
        .and_then(|i| errno_text::ERRNO_TEXT.get(i))
    {
        Some(t) if !t.is_empty() => (*t).to_string(),
        _ => format!("Unknown error {e}"),
    }
}

/// The result of a function call.
enum Rets {
    One(Val),
    Many(Vec<Val>),
}

enum Step {
    Value(Val),
    /// Call function `.0` with `.1`; drop object `.2` afterwards.
    Call(usize, Vec<Val>, Option<u32>),
}

fn fault<T>(msg: impl Into<String>) -> R<T> {
    Err(Exit::Fault(Fault(msg.into())))
}

struct StrW<'a>(&'a mut Vec<u8>);
impl std::fmt::Write for StrW<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

/// Formatting of `cirka_write_f64` (shared with the runtime: Rust's
/// shortest round-trip `Display`).
/// `show` of a `Double` in Haskell's format (same as the runtime's
/// `cirka_f64_show_hs`).
pub fn show_hs(x: f64, single: bool) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    let sign = if x.is_sign_negative() { "-" } else { "" };
    if x.is_infinite() {
        return format!("{sign}Infinity");
    }
    if x == 0.0 {
        return format!("{sign}0.0");
    }
    let s = if single {
        format!("{:e}", x.abs() as f32)
    } else {
        format!("{:e}", x.abs())
    };
    let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
    let digits: String = m.chars().filter(|c| c.is_ascii_digit()).collect();
    let e: i32 = e.parse::<i32>().unwrap_or(0) + 1;
    if (0..=7).contains(&e) {
        let e = e as usize;
        if e == 0 {
            return format!("{sign}0.{digits}");
        }
        let int: String = (0..e)
            .map(|i| digits.as_bytes().get(i).map(|b| *b as char).unwrap_or('0'))
            .collect();
        let frac = if digits.len() > e { &digits[e..] } else { "0" };
        format!("{sign}{int}.{frac}")
    } else {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{sign}{}.{rest}e{}", &digits[..1], e - 1)
    }
}

pub fn format_f64(x: f64) -> String {
    format!("{x}")
}

fn token_vars(f: &Function) -> Vec<bool> {
    let mut t = vec![false; f.var_names.len()];
    for b in &f.blocks {
        for i in &b.instrs {
            if let Instr::Let {
                var: Some(x),
                rhs: Rhs::DropReuse(_),
            } = i
            {
                t[x.0 as usize] = true;
            }
        }
    }
    t
}

/// Opens the C libraries of a run (08-ffi.md §7.3, ADR-357): `extra`,
/// the libraries the program does not name (the C helper of a test),
/// then the program's own (`link`), in the order a native program finds
/// them (the helper's `-l` comes before them on the linker's command
/// line). The C library's own parts are in the interpreter already (and
/// their `.so` files are linker scripts); its names are found as the
/// process's own.
fn load_libs(m: &Module, extra: &[PathBuf]) -> Result<crate::ffi::Libraries, String> {
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    };
    let mut paths = extra.to_vec();
    paths.extend(
        m.libs
            .iter()
            .filter(|l| !matches!(l.as_str(), "c" | "m" | "pthread" | "dl" | "rt"))
            .map(|l| PathBuf::from(format!("lib{l}.{ext}"))),
    );
    crate::ffi::Libraries::open(&paths[..])
}

/// Runs `main` on the reference interpreter, on a thread with a large
/// stack (deep non-tail recursion).
pub fn run(m: &Module, stdin: &[u8], fuel: u64) -> Result<RunResult, String> {
    run_with_args::<&str>(m, &[], stdin, fuel)
}

/// Like [`run`], with program arguments.
pub fn run_with_args<A: AsRef<[u8]> + Sync>(
    m: &Module,
    args: &[A],
    stdin: &[u8],
    fuel: u64,
) -> Result<RunResult, String> {
    execute(m, RunMode::Safe, args, Io::Captured(stdin), fuel)
}

/// Like [`run`], with the C libraries `libraries` that the program does
/// not name (the C helper of a test, which a native build links with
/// `-l`): the run looks its foreign names up in them first, then in the
/// program's `link` libraries, then in the process (08-ffi.md §7.3,
/// ADR-357).
pub fn run_linked(
    m: &Module,
    libraries: &[PathBuf],
    stdin: &[u8],
    fuel: u64,
) -> Result<RunResult, String> {
    execute_linked::<&str>(m, RunMode::Safe, &[], Io::Captured(stdin), fuel, libraries)
}

/// Runs `main` without a native build (06-ir.md §2.7, FEAT-1035): on the
/// bytecode VM (`RunMode::Fast`) or the reference interpreter
/// (`RunMode::Safe`), with the standard streams `io` (captured, or
/// streamed as the program reads and writes), the program arguments `args`
/// and at most `fuel` steps. The one entry point of both modes: `run`,
/// `vm::run` and the `cirka-mir` command use it.
///
/// The module must pass the verifier (`verify::verify_module`), as every
/// build checks it: the two modes agree only on verified MIR (for
/// example, the VM reuses the frame of a tail call, 06-ir.md §2.6).
pub fn execute<A: AsRef<[u8]> + Sync>(
    m: &Module,
    mode: RunMode,
    args: &[A],
    io: Io<'_>,
    fuel: u64,
) -> Result<RunResult, String> {
    // The in-process runs of the tests do not read `CIRKA_STACK_SIZE`
    // (a `.env` of a developer would change them): the default size.
    execute_with_stack(m, mode, args, io, fuel, None, RUN_STACK).map_err(String::from)
}

/// [`execute`] with the C libraries `libraries` that the program does not
/// name (the C helper of a test): see [`run_linked`].
pub fn execute_linked<A: AsRef<[u8]> + Sync>(
    m: &Module,
    mode: RunMode,
    args: &[A],
    io: Io<'_>,
    fuel: u64,
    libraries: &[PathBuf],
) -> Result<RunResult, String> {
    execute_in(m, mode, args, io, fuel, None, RUN_STACK, libraries).map_err(String::from)
}

/// [`execute`] with a typed error and the program's name (FEAT-0309):
/// uncaught errors are written as `<prog_name>: <message>` and
/// `getProgName` returns it, as a native program does with its file name;
/// `None` keeps `panic: ` and `prog`. A program that recurses too deep
/// ends with [`RunError::StackOverflow`] (the thread's stack is
/// `CIRKA_STACK_SIZE`, default 1 GiB, of which all but 64 MiB, or a
/// quarter of a small stack, may be used).
pub fn execute_with<A: AsRef<[u8]> + Sync>(
    m: &Module,
    mode: RunMode,
    args: &[A],
    io: Io<'_>,
    fuel: u64,
    prog_name: Option<&str>,
) -> Result<RunResult, RunError> {
    execute_with_stack(m, mode, args, io, fuel, prog_name, run_stack_size())
}

/// [`execute_with`] on a thread whose stack has `stack` bytes (the default
/// is `CIRKA_STACK_SIZE`, else 1 GiB): the program ends with a stack
/// overflow when it has used all but [`stack_margin`] of it.
pub fn execute_with_stack<A: AsRef<[u8]> + Sync>(
    m: &Module,
    mode: RunMode,
    args: &[A],
    io: Io<'_>,
    fuel: u64,
    prog_name: Option<&str>,
    stack: usize,
) -> Result<RunResult, RunError> {
    execute_in(m, mode, args, io, fuel, prog_name, stack, &[])
}

/// [`execute_with_stack`] with the C libraries `extra` that the program
/// does not name ([`load_libs`]).
#[allow(clippy::too_many_arguments)]
fn execute_in<A: AsRef<[u8]> + Sync>(
    m: &Module,
    mode: RunMode,
    args: &[A],
    io: Io<'_>,
    fuel: u64,
    prog_name: Option<&str>,
    stack: usize,
    extra: &[PathBuf],
) -> Result<RunResult, RunError> {
    let prog = match mode {
        RunMode::Fast => Some(crate::bytecode::compile(m).map_err(RunError::Internal)?),
        RunMode::Safe => None,
    };
    let libs = load_libs(m, extra).map_err(RunError::Library)?;
    let what = match mode {
        RunMode::Fast => "VM",
        RunMode::Safe => "interpreter",
    };
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .stack_size(stack)
            .spawn_scoped(s, move || {
                // The address of a local at the top of the stack.
                let top = 0u8;
                let top = std::ptr::addr_of!(top) as usize;
                let mut it = Interp::new(m).with_args(args);
                it.libs = libs;
                it.stack_limit = top.saturating_sub(stack - stack_margin(stack));
                it.prog_name = prog_name.map(str::to_string);
                match io {
                    Io::Captured(stdin) => it.stdin = stdin.to_vec(),
                    Io::Streamed(st) => {
                        let mode = |tty: bool| if tty { 1 } else { 2 };
                        it.std_mode = [mode(st.terminal[0]), mode(st.terminal[1]), 0];
                        it.io = Some(st);
                    }
                }
                it.fuel = fuel;
                if let Some(p) = prog {
                    vm::attach(&mut it, p).map_err(RunError::Internal)?;
                }
                it.run_main()
            });
        match spawned {
            Ok(h) => h
                .join()
                .unwrap_or_else(|_| Err(RunError::Internal(format!("{what} panicked")))),
            // The size may come from the user (`CIRKA_STACK_SIZE`): the
            // host can refuse it.
            Err(e) => Err(RunError::Thread(format!(
                "cannot create the thread of the run (a stack of {stack} bytes, \
                 `CIRKA_STACK_SIZE`): {e}"
            ))),
        }
    })
}

#[cfg(test)]
mod read_text_tests {
    /// The chunks of `bytes` that `read_text` gives, 4 bytes at a time.
    fn chunks(bytes: &[u8]) -> Vec<Vec<u8>> {
        let path = std::env::temp_dir().join(format!("cirka-interp-text-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let mut f = std::fs::File::open(&path).unwrap();
        let mut out = Vec::new();
        loop {
            let mut buf = Vec::new();
            super::read_text(&mut f, 4, &mut buf).unwrap();
            if buf.is_empty() {
                break;
            }
            out.push(buf);
        }
        std::fs::remove_file(&path).unwrap();
        out
    }

    /// As the runtime's `cirka_fd_read_text` (its test in
    /// cirka-runtime/src/tests.rs).
    #[test]
    fn text_chunks_end_with_whole_characters() {
        assert_eq!(
            chunks("aéあ😀".as_bytes()),
            ["aéあ".as_bytes(), "😀".as_bytes()]
        );
        assert_eq!(
            chunks(b"abc\xE3A\xE3\x81\x82xyz"),
            [&b"abc\xE3A\xE3\x81\x82"[..], b"xyz"]
        );
        assert_eq!(chunks(b"ab\xF0\x9F"), [&b"ab\xF0\x9F"[..]]);
        assert_eq!(chunks(b"abc\xC0\x80"), [&b"abc\xC0"[..], b"\x80"]);
        let c = chunks(&b"\xF0AA".repeat(30));
        assert_eq!(c[0].len(), 4 + 3 * 21);
        assert!(c[0].ends_with(b"\xF0"));
    }
}

/// Streamed runs, the two modes, the operating system layer and the
/// diagnostic of what needs a native build (FEAT-1035).
#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;
