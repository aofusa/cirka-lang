//! Exceptions (05-runtime.md §6, FEAT-0040, ADR-123..127).
//!
//! A program that catches exceptions (a `catch apply`) unwinds them with
//! the unwinder of the Itanium C++ ABI (libgcc's `_Unwind_RaiseException`):
//! the generated code raises them, its landing pads drop what each frame
//! holds, and `catch apply` stops them. This module has the personality
//! routine the generated code names, the thread's exception state, and the
//! functions the generated code calls to begin, take and report an
//! exception. Rust frames are never unwound (the runtime is built with
//! panic=abort, whose frames abort an unwinding that reaches them): a
//! runtime function reports an exception through the thread's pending slot
//! instead and returns, and the generated code that called it raises it.
//!
//! A program without `catch` does not unwind (it is not told to,
//! `cirka_exception_enable`): an error ends it where it happens.
//!
//! An exception nothing caught that is not a message of the runtime goes
//! to the program's uncaught-exception hook, which reports it and gives
//! the exit code (`cirka_exception_hook`, 05-runtime.md §6.5).

use crate::object::*;
use crate::{io, sys, tls};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

/// The exception header of the unwinder (`struct _Unwind_Exception`).
#[repr(C, align(16))]
pub struct UnwindException {
    pub class: u64,
    pub cleanup: Option<unsafe extern "C" fn(u32, *mut UnwindException)>,
    pub private: [usize; 2],
}

/// The exception state of a thread (in its TLS block, `tls::Tls::exc`).
/// Landing pads only drop objects, and dropping an object runs no
/// generated code (the finalizers of `FOREIGN` objects are the runtime's),
/// so at most one exception is being raised on a thread at a time: its
/// header and value live here, and raising allocates nothing.
#[repr(C)]
pub struct ExcState {
    /// The header of the exception being raised.
    pub ue: UnwindException,
    /// The value of the exception being raised (owned; null when none).
    pub value: Obj,
    /// The exception a runtime function reports to the generated code that
    /// called it (owned; null when none): §6.2 of 05-runtime.md.
    pub pending: Obj,
    /// Whether the uncaught-exception hook runs on this thread: what it
    /// raises and does not catch is reported as in a program without a
    /// hook (05-runtime.md §6.5).
    pub in_hook: bool,
}

/// The class of this runtime's exceptions.
const CLASS: u64 = u64::from_be_bytes(*b"CIRKCIRK");

/// Whether the program unwinds exceptions: set by the generated
/// `cirka_main` first, before any other thread exists.
static UNWINDING: AtomicBool = AtomicBool::new(false);

/// Whether the program unwinds exceptions (it has a `catch`): a runtime
/// error is then reported to the generated code (`fail_static`);
/// otherwise it ends the program.
#[inline(always)]
pub fn unwinding() -> bool {
    UNWINDING.load(Ordering::Relaxed)
}

/// Called by the generated `cirka_main` of a program that catches
/// exceptions, before anything else (05-runtime.md §6.1).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_exception_enable() {
    UNWINDING.store(true, Ordering::Relaxed);
}

/// Turns unwinding off again, at the end of a test of another module that
/// turned it on with [`cirka_exception_enable`] (under the test lock).
#[cfg(test)]
pub(crate) fn stop_unwinding_for_test() {
    UNWINDING.store(false, Ordering::Relaxed);
}

/// The uncaught-exception hook: the generated `@cirka.uncaught_hook`,
/// which calls the program's hook with an exception (owned) and returns
/// the exit code.
pub type Hook = unsafe extern "C" fn(Obj) -> i64;

/// The program's [`Hook`] (null without one): set by the generated
/// `cirka_main` first, before any other thread exists.
static HOOK: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Registers the uncaught-exception hook (05-runtime.md §6.5). The
/// generated `cirka_main` of a program that has one calls it first; a
/// program whose exceptions are all messages of the runtime has none.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_exception_hook(hook: Hook) {
    HOOK.store(hook as *mut (), Ordering::Release);
}

/// The registered hook.
fn hook() -> Option<Hook> {
    let h = HOOK.load(Ordering::Acquire);
    // SAFETY: a non-null value is a `Hook` that `cirka_exception_hook`
    // stored.
    (!h.is_null()).then(|| unsafe { core::mem::transmute::<*mut (), Hook>(h) })
}

/// Whether the exception `v` is a message of the runtime: a byte string
/// (05-runtime.md §6.5).
///
/// # Safety
/// `v` must be a live object or null.
unsafe fn is_message(v: Obj) -> bool {
    // SAFETY: guaranteed by the caller.
    !v.is_null() && unsafe { (*v).kind } == BYTES
}

/// `(extern cirka_exception_is_message (Any) Int#)`: 1 when the exception
/// `v` (borrowed, evaluated) is a message of the runtime, else 0. Pure
/// (06-ir.md §1.8): a frontend tells its own exceptions from the
/// runtime's with it.
///
/// # Safety
/// `v` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_exception_is_message(v: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    unsafe { is_message(v) as i64 }
}

/// `(extern cirka_report_error (Bytes) Unit#)`: prints `<prog>: <msg>`
/// (`msg` borrowed) to stderr, after what was written to stdout, as the
/// runtime reports its own errors. The hook of a frontend reports with it
/// (05-runtime.md §6.5).
///
/// # Safety
/// `msg` must be a live BYTES object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_report_error(msg: Obj) {
    // SAFETY: guaranteed by the caller.
    crate::start::report_error(unsafe { io::bytes_of(msg) });
}

/// This thread's exception state.
#[inline(always)]
fn state() -> *mut ExcState {
    // SAFETY: a field of this thread's block.
    unsafe { &raw mut (*tls::tls()).exc }
}

/// A static byte string object of the runtime (`rc` 0, read-only).
#[repr(C, align(8))]
pub(crate) struct StaticBytes<const N: usize> {
    header: u64,
    len: u64,
    data: [u8; N],
}

impl<const N: usize> StaticBytes<N> {
    pub(crate) const fn new(s: &[u8; N]) -> Self {
        StaticBytes {
            header: (BYTES as u64) << 56,
            len: N as u64,
            data: *s,
        }
    }

    pub(crate) fn obj(&'static self) -> Obj {
        (self as *const Self).cast_mut().cast()
    }
}

/// Makes `v` (owned) the thread's pending exception.
///
/// # Safety
/// `v` must be a live object owned by the caller.
pub(crate) unsafe fn pend(v: Obj) {
    let e = state();
    // SAFETY: this thread's state; a pending exception is raised by the
    // generated code before it calls the runtime again, so there is none
    // (one left behind is dropped).
    unsafe {
        let old = (*e).pending;
        (*e).pending = v;
        if !old.is_null() {
            cirka_drop(old);
        }
    }
}

/// A runtime error with the static message `msg`: the pending exception
/// when the program unwinds exceptions (the caller then returns to the
/// generated code), else the end of the program.
pub(crate) fn fail_static<const N: usize>(msg: &'static StaticBytes<N>) {
    if !unwinding() {
        crate::start::panic_msg(&msg.data);
    }
    // SAFETY: a static object.
    unsafe { pend(msg.obj()) }
}

/// Does nothing: an exception's header lives in its thread's state.
unsafe extern "C" fn exception_cleanup(_reason: u32, _ue: *mut UnwindException) {}

/// The header to raise `v` (owned) with: the generated `cirka.raise`
/// passes it to `_Unwind_RaiseException`.
///
/// # Safety
/// `v` must be a live object owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_exception_begin(v: Obj) -> *mut UnwindException {
    let e = state();
    // SAFETY: this thread's state.
    unsafe {
        if !(*e).value.is_null() {
            // Only possible if dropping an object ran generated code that
            // raised (see `ExcState`).
            io::fatal(b"internal error: exception raised while unwinding", 3);
        }
        (*e).value = v;
        (*e).ue = UnwindException {
            class: CLASS,
            cleanup: Some(exception_cleanup),
            private: [0; 2],
        };
        &raw mut (*e).ue
    }
}

/// The value (owned) of the exception `ue` that a landing pad caught,
/// which ends its unwinding.
///
/// # Safety
/// `ue` must be the header of the exception being raised on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_exception_take(ue: *mut UnwindException) -> Obj {
    let e = state();
    // SAFETY: this thread's state.
    unsafe {
        debug_assert!(core::ptr::eq(ue, &raw mut (*e).ue));
        let v = (*e).value;
        (*e).value = core::ptr::null_mut();
        v
    }
}

/// The entry stub of a thunk caught the exception `ue` that its code
/// raised: it becomes the pending exception, and the stub returns null to
/// `evaluate` (05-runtime.md §6.4).
///
/// # Safety
/// As for `cirka_exception_take`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_exception_pend(ue: *mut UnwindException) {
    // SAFETY: guaranteed by the caller.
    unsafe { pend(cirka_exception_take(ue)) }
}

/// The pending exception, or null: the generated code asks after calling a
/// runtime function that reports errors through it (`ir::raising_extern`).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_exception_pending() -> Obj {
    // SAFETY: this thread's state.
    unsafe { (*state()).pending }
}

/// Takes the pending exception (owned), to raise it.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_exception_take_pending() -> Obj {
    let e = state();
    // SAFETY: this thread's state.
    unsafe {
        let v = (*e).pending;
        (*e).pending = core::ptr::null_mut();
        v
    }
}

/// Prints the message of an exception as the runtime reports it:
/// `<prog>: <bytes>` for a byte string, else `<prog>: uncaught exception`.
///
/// # Safety
/// `v` must be a live object or null.
unsafe fn print_message(v: Obj) {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if is_message(v) {
            crate::start::report_error(io::bytes_of(v));
        } else {
            crate::start::report_error(b"uncaught exception");
        }
    }
}

/// Reports the exception `v` (owned) that nothing caught and returns the
/// exit code (05-runtime.md §6.5). A value that is not a message of the
/// runtime goes to the uncaught-exception hook, which consumes it, and
/// the code is its result. Otherwise (a message, no hook, or a value
/// raised by the hook itself) the message is printed (`print_message`),
/// `v` is dropped and the code is 1. Allocates nothing: an exception
/// raised deep in a program that does not unwind exceptions leaves the
/// objects `exit` would leave there (risk R4 of FEAT-0145).
///
/// # Safety
/// `v` must be a live object owned by the caller, or null.
unsafe fn report(v: Obj) -> i64 {
    let e = state();
    // SAFETY: guaranteed by the caller; this thread's state.
    unsafe {
        if let Some(h) = hook()
            && !is_message(v)
            && !(*e).in_hook
        {
            (*e).in_hook = true;
            let code = call_hook(h, v);
            (*e).in_hook = false;
            return code;
        }
        print_message(v);
        if !v.is_null() {
            cirka_drop(v);
        }
    }
    1
}

/// The size of the guard below a stack of [`call_hook`] (as below the
/// stacks of the runtime's threads).
const HOOK_GUARD: usize = 1 << 16;

/// Calls the hook `h` with `v` (owned) and returns its result. In a
/// program that does not unwind exceptions, the hook runs where the
/// exception was raised, maybe deep in a recursion (05-runtime.md §6.5):
/// when less than half of the thread's stack is left, the hook runs on a
/// new stack of the thread's size (reserved, not committed), with a guard
/// below it, so that it has at least what it would have on a thread of
/// its own, and a raise near the end of the stack still reports its
/// exception instead of a stack overflow (risk R3 of FEAT-0145). The new
/// stack is a mapping on Linux and macOS, and a fiber's on Windows
/// (ADR-282). If it cannot be made, the hook runs where it is.
///
/// # Safety
/// `h` must be a [`Hook`] of the program; `v` as for [`report`].
unsafe fn call_hook(h: Hook, v: Obj) -> i64 {
    let here = 0u8;
    let sp = core::ptr::addr_of!(here) as usize;
    let t = tls::tls();
    // SAFETY: this thread's block.
    let (lo, hi) = unsafe { ((*t).stack_lo, (*t).stack_hi) };
    let size = hi.saturating_sub(lo);
    // Unknown bounds (a thread the runtime did not start), or at least
    // half of the stack left. Anywhere else (deeper, or on a stack that is
    // not the thread's), a new stack.
    if lo == 0 || (lo < sp && sp <= hi && sp - lo >= size / 2) {
        // SAFETY: guaranteed by the caller.
        return unsafe { h(v) };
    }
    // SAFETY: guaranteed by the caller.
    unsafe { hook_on_new_stack(h, v, size) }
}

/// Calls the hook `h` with `v` on a new stack of `size` bytes (a private
/// mapping with a guard below it), or where it is when the mapping cannot
/// be made; the thread's stack bounds name the new stack while the hook
/// runs on it (for the report of a stack overflow, `start::on_segv`).
///
/// # Safety
/// As for [`call_hook`].
#[cfg(not(windows))]
unsafe fn hook_on_new_stack(h: Hook, v: Obj, size: usize) -> i64 {
    let t = tls::tls();
    // SAFETY: a new private mapping, owned here until it is unmapped; this
    // thread's block.
    unsafe {
        let (lo, hi) = ((*t).stack_lo, (*t).stack_hi);
        let len = HOOK_GUARD + size;
        let mem = sys::mmap(
            core::ptr::null_mut(),
            len,
            sys::PROT_READ | sys::PROT_WRITE,
            sys::MAP_PRIVATE | sys::MAP_ANONYMOUS | sys::MAP_NORESERVE,
            -1,
            0,
        );
        if mem == sys::MAP_FAILED {
            return h(v);
        }
        if sys::mprotect(mem, HOOK_GUARD, sys::PROT_NONE) != 0 {
            sys::munmap(mem, len);
            return h(v);
        }
        let base = mem as usize + HOOK_GUARD;
        (*t).stack_lo = base;
        (*t).stack_hi = base + size;
        let r = call_on_stack(h, v, (base + size) & !15);
        (*t).stack_lo = lo;
        (*t).stack_hi = hi;
        sys::munmap(mem, len);
        r
    }
}

/// What the fiber of [`hook_on_new_stack`] runs on Windows: the hook, its
/// value, the size of the stack it is given, and its result.
#[cfg(windows)]
struct FiberHook {
    h: Hook,
    v: Obj,
    size: usize,
    r: i64,
}

/// The body of the hook's fiber: the thread's stack bounds name the
/// fiber's stack (its top, and `size` below it), then the hook runs.
///
/// # Safety
/// `p` must be the [`FiberHook`] of [`hook_on_new_stack`].
#[cfg(windows)]
unsafe extern "C" fn hook_on_fiber(p: *mut c_void) {
    let c = p as *mut FiberHook;
    let top = 0u8;
    // SAFETY: guaranteed by the caller; the FiberHook lives in the frame of
    // `hook_on_new_stack`, which waits for this fiber; this thread's block
    // (a fiber shares its thread's TLS).
    unsafe {
        let t = tls::tls();
        (*t).stack_hi = core::ptr::addr_of!(top) as usize;
        (*t).stack_lo = (*t).stack_hi.saturating_sub((*c).size);
        (*c).r = ((*c).h)((*c).v);
    }
}

/// Windows (ADR-282): calls the hook `h` with `v` on a fiber whose stack
/// reserves `size` bytes and a guard, or where it is when the fiber cannot
/// be made (`sys::run_on_fiber`). The OS switches the TEB's stack fields
/// and the stack guarantee with the fiber, so a stack overflow on it is an
/// ordinary `EXCEPTION_STACK_OVERFLOW` (`start::on_exception`). Nothing
/// unwinds across the fiber's boundary: the generated code does not catch
/// on Windows (ADR-244), the runtime aborts on a panic, a hook ends the
/// program or returns, and the runtime's exception handlers end the
/// process or pass the exception on, never unwinding.
///
/// # Safety
/// As for [`call_hook`].
#[cfg(windows)]
unsafe fn hook_on_new_stack(h: Hook, v: Obj, size: usize) -> i64 {
    let t = tls::tls();
    let mut c = FiberHook { h, v, size, r: 0 };
    // SAFETY: guaranteed by the caller; `c` outlives the fiber, which has
    // ended when `run_on_fiber` returns true, and was never started when
    // it returns false (`v` is still the caller's); this thread's block.
    unsafe {
        let (lo, hi) = ((*t).stack_lo, (*t).stack_hi);
        if sys::run_on_fiber(hook_on_fiber, &raw mut c as *mut c_void, HOOK_GUARD + size) {
            (*t).stack_lo = lo;
            (*t).stack_hi = hi;
            c.r
        } else {
            h(v)
        }
    }
}

/// Calls `f(arg)` with the stack pointer at `top`, and returns its
/// result.
///
/// # Safety
/// `top` must be 16-byte aligned, the end of writable memory with room for
/// what `f` uses; `f` must return normally (it does not unwind: the frames
/// of the new stack end with it).
#[cfg(not(windows))]
unsafe fn call_on_stack(f: Hook, arg: Obj, top: usize) -> i64 {
    let r: i64;
    // SAFETY (x86-64): guaranteed by the caller. The old stack pointer
    // stays in r12, which `f` preserves (the C calling convention, as every
    // register the block does not declare clobbered), and is restored
    // before the block ends; the call is aligned as the convention wants
    // (`top`).
    #[cfg(target_arch = "x86_64")]
    unsafe {
        core::arch::asm!(
            "mov r12, rsp",
            "mov rsp, {top}",
            "call {f}",
            "mov rsp, r12",
            top = in(reg) top,
            f = in(reg) f,
            in("rdi") arg,
            out("r12") _,
            lateout("rax") r,
            clobber_abi("C"),
        );
    }
    // SAFETY (AArch64, ADR-261): guaranteed by the caller. The old stack
    // pointer stays in x20, which `f` preserves (callee-saved in AAPCS64;
    // x19 is LLVM's own), and is restored before the block ends; `top` is
    // 16-byte aligned as AAPCS64 wants of `sp`; the argument and the result
    // are in x0, and `blr` overwrites x30, which `clobber_abi("C")`
    // declares. The block writes no frame record and no CFI: an unwinder
    // cannot walk from the new stack back to the old one, so `f` must not
    // unwind (the caller's contract).
    #[cfg(target_arch = "aarch64")]
    unsafe {
        core::arch::asm!(
            "mov x20, sp",
            "mov sp, {top}",
            "blr {f}",
            "mov sp, x20",
            top = in(reg) top,
            f = in(reg) f,
            in("x0") arg,
            out("x20") _,
            lateout("x0") r,
            clobber_abi("C"),
        );
    }
    r
}

/// An exception nothing caught reached `cirka_main` (every frame dropped
/// what it held): reports it (`report`). `cirka_main` returns the result,
/// 1 for a message, as the exit code (05-runtime.md §6.3).
///
/// # Safety
/// As for `cirka_exception_take`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_uncaught(ue: *mut UnwindException) -> i64 {
    // SAFETY: guaranteed by the caller.
    unsafe { report(cirka_exception_take(ue)) }
}

/// An exception nothing caught reached the entry of a thread, a callback
/// of the event loop or a job of the pool (`cirka_call_1`), or a callback
/// from C: reports it (`report`) and ends the process with the exit code.
/// Other threads may still hold objects, so there is no leak check.
///
/// # Safety
/// As for `cirka_exception_take`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_uncaught_exit(ue: *mut UnwindException) -> ! {
    // SAFETY: guaranteed by the caller.
    let code = unsafe { report(cirka_exception_take(ue)) };
    crate::start::exit_unchecked(code)
}

/// The text of the exception `v` for a report that does not run the
/// hook: a message of the runtime, or "uncaught exception".
///
/// # Safety
/// `v` must be a live object or null.
unsafe fn message_text<'a>(v: Obj) -> &'a [u8] {
    // SAFETY: guaranteed by the caller.
    unsafe {
        if is_message(v) {
            io::bytes_of(v)
        } else {
            b"uncaught exception"
        }
    }
}

/// An exception reached the C entry of the exported function `sym`, in a
/// program that unwinds exceptions (its landing pad): reported with the
/// symbol, and the process aborts, never returning into C (ADR-248).
///
/// # Safety
/// As for `cirka_exception_take`; `sym` as for `cirka_export_enter`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_export_uncaught(sym: *const u8, ue: *mut UnwindException) -> ! {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let v = cirka_exception_take(ue);
        crate::export::abort_uncaught(sym, message_text(v))
    }
}

/// An exception the uncaught-exception hook raised and did not catch, in
/// a program that unwinds exceptions (the landing pad of the generated
/// `@cirka.uncaught_hook`): printed as in a program without a hook
/// (`print_message`) and dropped; the hook's result is 1 (05-runtime.md
/// §6.5).
///
/// # Safety
/// As for `cirka_exception_take`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_uncaught_nested(ue: *mut UnwindException) -> i64 {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let v = cirka_exception_take(ue);
        print_message(v);
        if !v.is_null() {
            cirka_drop(v);
        }
    }
    1
}

/// `raise x` in a program that does not unwind exceptions: reports `x`
/// (`report`, which consumes it) where it was raised, and ends the program
/// with the exit code, as `exit` (05-runtime.md §6.1, 6.5).
///
/// # Safety
/// `v` must be a live object owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_raise_abort(v: Obj) -> ! {
    // Never back into C through an exported function (ADR-248).
    let sym = crate::export::current();
    if !sym.is_null() {
        // SAFETY: guaranteed by the caller; a recorded symbol.
        unsafe { crate::export::abort_uncaught(sym, message_text(v)) }
    }
    // SAFETY: guaranteed by the caller.
    let code = unsafe { report(v) };
    crate::start::exit_sequence(code)
}

/// `_Unwind_RaiseException` returned: no frame catches the exception, or
/// the stack cannot be unwound. Every entry of the generated code catches
/// (05-runtime.md §6.3), so this is an internal error.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_exception_fatal(_code: i32) -> ! {
    io::fatal(b"internal error: an exception could not be unwound", 3)
}

/// The code of a thunk whose evaluation raised (05-runtime.md §6.4): makes
/// the exception in word 1 pending again, and returns null (to
/// `evaluate`).
///
/// # Safety
/// `t` must be such a thunk, being evaluated by this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_thunk_reraise(t: Obj) -> Obj {
    // SAFETY: word 1 of the thunk holds the exception.
    unsafe {
        let v = *word(t, 1) as Obj;
        cirka_dup(v);
        pend(v);
    }
    core::ptr::null_mut()
}

// ---- the personality routine ----------------------------------------------

#[cfg(not(windows))]
type Context = c_void;

#[cfg(not(windows))]
unsafe extern "C" {
    fn _Unwind_GetLanguageSpecificData(ctx: *mut Context) -> *const u8;
    fn _Unwind_GetIPInfo(ctx: *mut Context, before: *mut i32) -> usize;
    fn _Unwind_GetRegionStart(ctx: *mut Context) -> usize;
    fn _Unwind_SetGR(ctx: *mut Context, reg: i32, value: usize);
    fn _Unwind_SetIP(ctx: *mut Context, value: usize);
}

/// Actions (`_UA_*`) and results (`_URC_*`) of a personality routine.
#[cfg(not(windows))]
const UA_SEARCH_PHASE: i32 = 1;
#[cfg(not(windows))]
const UA_FORCE_UNWIND: i32 = 8;
#[cfg(not(windows))]
const URC_FATAL_PHASE2_ERROR: i32 = 2;
#[cfg(not(windows))]
const URC_FATAL_PHASE1_ERROR: i32 = 3;
#[cfg(not(windows))]
const URC_HANDLER_FOUND: i32 = 6;
#[cfg(not(windows))]
const URC_INSTALL_CONTEXT: i32 = 7;
#[cfg(not(windows))]
const URC_CONTINUE_UNWIND: i32 = 8;

/// A reader of the language-specific data area (`.gcc_except_table`).
#[cfg(not(windows))]
struct Reader(*const u8);

#[cfg(not(windows))]
impl Reader {
    unsafe fn u8(&mut self) -> u8 {
        // SAFETY: guaranteed by the caller (inside the LSDA).
        unsafe {
            let v = *self.0;
            self.0 = self.0.add(1);
            v
        }
    }

    unsafe fn read<T: Copy>(&mut self) -> T {
        // SAFETY: as for u8.
        unsafe {
            let v = (self.0 as *const T).read_unaligned();
            self.0 = self.0.add(core::mem::size_of::<T>());
            v
        }
    }

    unsafe fn uleb(&mut self) -> u64 {
        let (mut r, mut shift) = (0u64, 0u32);
        loop {
            // SAFETY: as for u8.
            let b = unsafe { self.u8() };
            if shift < 64 {
                r |= ((b & 0x7f) as u64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                return r;
            }
        }
    }

    unsafe fn sleb(&mut self) -> i64 {
        let (mut r, mut shift) = (0i64, 0u32);
        loop {
            // SAFETY: as for u8.
            let b = unsafe { self.u8() };
            if shift < 64 {
                r |= ((b & 0x7f) as i64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                if shift < 64 && b & 0x40 != 0 {
                    r |= -1i64 << shift;
                }
                return r;
            }
        }
    }

    /// A value in the pointer encoding `enc` (`DW_EH_PE_*`: absolute,
    /// pc-relative or relative to the function, possibly indirect).
    unsafe fn encoded(&mut self, enc: u8, func: usize) -> Option<usize> {
        if enc == 0xff {
            return None;
        }
        let at = self.0 as usize;
        // SAFETY: as for u8.
        let v = unsafe {
            match enc & 0x0f {
                0x00 => self.read::<usize>(),
                0x01 => self.uleb() as usize,
                0x02 => self.read::<u16>() as usize,
                0x03 => self.read::<u32>() as usize,
                0x04 => self.read::<u64>() as usize,
                0x09 => self.sleb() as usize,
                0x0a => self.read::<i16>() as usize,
                0x0b => self.read::<i32>() as usize,
                0x0c => self.read::<i64>() as usize,
                _ => return None,
            }
        };
        let base = match enc & 0x70 {
            0x00 => 0,
            0x10 => at,
            0x40 => func,
            _ => return None,
        };
        let mut v = v.wrapping_add(base);
        if enc & 0x80 != 0 {
            // SAFETY: an indirect pointer of the LSDA.
            v = unsafe { *(v as *const usize) };
        }
        Some(v)
    }
}

/// What a frame does with an exception at its call site.
#[cfg(not(windows))]
enum Action {
    /// Nothing: no landing pad for the call.
    None,
    /// A landing pad that drops what the frame holds and resumes.
    Cleanup(usize),
    /// A landing pad that catches (`catch apply`, an entry).
    Catch(usize),
    /// The call has no entry in the table: it cannot raise.
    Terminate,
}

/// The action of the frame of `ctx` (the LSDA's table of call sites, as
/// LLVM writes it; the generated landing pads either clean up, or catch
/// everything with a `catch ptr null` clause, perhaps also cleaning up
/// after inlining).
///
/// # Safety
/// `ctx` must be an unwinder context.
#[cfg(not(windows))]
unsafe fn find_action(ctx: *mut Context) -> Action {
    // SAFETY: the unwinder's context and the LSDA it points to.
    unsafe {
        let lsda = _Unwind_GetLanguageSpecificData(ctx);
        if lsda.is_null() {
            return Action::None;
        }
        let func = _Unwind_GetRegionStart(ctx);
        let mut before = 0;
        let mut ip = _Unwind_GetIPInfo(ctx, &mut before);
        if before == 0 {
            // The return address: the call is the instruction before.
            ip -= 1;
        }
        let mut r = Reader(lsda);
        let lp_enc = r.u8();
        let lpstart = r.encoded(lp_enc, func).unwrap_or(func);
        let tt_enc = r.u8();
        if tt_enc != 0xff {
            r.uleb();
        }
        let cs_enc = r.u8();
        let cs_len = r.uleb() as usize;
        let end = r.0.add(cs_len);
        let actions = end;
        while r.0 < end {
            let start = r.encoded(cs_enc, 0).unwrap_or(0);
            let len = r.encoded(cs_enc, 0).unwrap_or(0);
            let lpad = r.encoded(cs_enc, 0).unwrap_or(0);
            let action = r.uleb();
            if ip < func + start {
                break;
            }
            if ip < func + start + len {
                if lpad == 0 {
                    return Action::None;
                }
                let lpad = lpstart + lpad;
                if action == 0 {
                    return Action::Cleanup(lpad);
                }
                // The first action record: a catch clause (a positive
                // index into the table of types; the generated code has
                // only `catch ptr null`, which catches everything) or a
                // cleanup (0).
                let mut a = Reader(actions.add(action as usize - 1));
                return if a.sleb() > 0 {
                    Action::Catch(lpad)
                } else {
                    Action::Cleanup(lpad)
                };
            }
        }
        Action::Terminate
    }
}

/// The personality routine of the generated code (`personality ptr
/// @cirka_personality`). In the search phase it stops this runtime's
/// exceptions at a landing pad that catches; in the cleanup phase it
/// enters the frame's landing pad with the exception's header (and a
/// selector of 0, which the generated code does not look at). Exceptions
/// of other languages are cleaned up after but never caught.
///
/// # Safety
/// Called by the unwinder only.
#[cfg(not(windows))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_personality(
    version: i32,
    actions: i32,
    class: u64,
    ue: *mut UnwindException,
    ctx: *mut Context,
) -> i32 {
    if version != 1 {
        return URC_FATAL_PHASE1_ERROR;
    }
    let ours = class == CLASS;
    // SAFETY: the unwinder's context.
    unsafe {
        let a = find_action(ctx);
        if actions & UA_SEARCH_PHASE != 0 {
            return match a {
                Action::Catch(_) if ours => URC_HANDLER_FOUND,
                Action::Terminate => URC_FATAL_PHASE1_ERROR,
                _ => URC_CONTINUE_UNWIND,
            };
        }
        let lpad = match a {
            Action::None => return URC_CONTINUE_UNWIND,
            Action::Catch(_) if !ours || actions & UA_FORCE_UNWIND != 0 => {
                return URC_CONTINUE_UNWIND;
            }
            Action::Cleanup(l) | Action::Catch(l) => l,
            Action::Terminate => return URC_FATAL_PHASE2_ERROR,
        };
        // rax: the header; rdx: the selector.
        _Unwind_SetGR(ctx, 0, ue as usize);
        _Unwind_SetGR(ctx, 1, 0);
        _Unwind_SetIP(ctx, lpad);
        URC_INSTALL_CONTEXT
    }
}

/// Windows: the generated code does not catch exceptions there yet
/// (ADR-244), so nothing names this routine; a call ends the program.
///
/// # Safety
/// None: ends the program.
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_personality(
    _version: i32,
    _actions: i32,
    _class: u64,
    _ue: *mut UnwindException,
    _ctx: *mut c_void,
) -> i32 {
    sys::unsupported("catching an exception")
}

// Linux only until the macOS port covers what they use (FEAT-0053).
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::start::cirka_force;
    use core::sync::atomic::AtomicUsize;

    unsafe fn con(v: usize) -> Obj {
        // SAFETY: a fresh object of one unboxed field.
        unsafe {
            let o = crate::alloc::cirka_alloc(16) as Obj;
            (*o).rc = 1;
            (*o).tag = 0;
            (*o).nptr = 0;
            (*o).kind = CON;
            *word(o, 0) = v;
            o
        }
    }

    /// A thunk of 24 bytes (room for the exception) with `code` and one
    /// captured value (borrowed by the code, so it stays in the thunk).
    unsafe fn thunk(code: unsafe extern "C" fn(Obj) -> Obj, cap: Obj) -> Obj {
        // SAFETY: a fresh object.
        unsafe {
            let t = crate::alloc::cirka_alloc(24) as Obj;
            (*t).rc = 1;
            (*t).tag = 0;
            (*t).nptr = 1;
            (*t).kind = THUNK;
            *word(t, 0) = code as usize;
            *word(t, 1) = cap as usize;
            t
        }
    }

    fn live() -> u64 {
        // SAFETY: this thread's statistics.
        let s = unsafe { crate::alloc::stats() };
        s.allocs - s.frees
    }

    /// The code of a thunk that raises a new object holding its capture's
    /// number plus one, as a generated entry stub does: the exception is
    /// pending and the result null.
    unsafe extern "C" fn raising(t: Obj) -> Obj {
        // SAFETY: the thunk's captured CON.
        unsafe {
            let c = *word(t, 1) as Obj;
            pend(con(*word(c, 0) + 1));
        }
        core::ptr::null_mut()
    }

    /// A thunk whose evaluation raised remembers the exception: forcing it
    /// again raises the same object, its capture is dropped at once, and
    /// nothing is left once the thunk and the exception are dropped
    /// (05-runtime.md §6.4).
    #[test]
    fn a_raised_thunk_raises_again() {
        let _g = crate::test_lock();
        let before = live();
        // SAFETY: objects of this test, each reference consumed once.
        unsafe {
            let cap = con(41);
            let t = thunk(raising, cap);
            cirka_dup(t);
            assert!(cirka_force(t).is_null());
            let e1 = cirka_exception_take_pending();
            assert_eq!(*word(e1, 0), 42);
            assert_eq!((*t).kind, THUNK);
            assert_eq!(((*t).nptr, *word(t, 1)), (1, e1 as usize));
            // The capture is gone: the thunk, the exception and its copy
            // in the thunk are what is left.
            assert_eq!(live(), before + 2);
            assert_eq!(rc(e1), 2);
            assert!(cirka_force(t).is_null());
            let e2 = cirka_exception_take_pending();
            assert_eq!(e1, e2);
            // The thunk died with the last reference.
            assert_eq!(live(), before + 1);
            cirka_drop(e1);
            cirka_drop(e2);
        }
        assert_eq!(live(), before);
    }

    /// A CAF (an immortal thunk) whose evaluation raised before the first
    /// thread keeps an exception that nothing has shared; making the
    /// process multithreaded shares it, as the value of an evaluated CAF
    /// (05-runtime.md §6.4). The state is built by hand: another test may
    /// have made the process multithreaded already, and then the raise
    /// itself shares the exception.
    #[test]
    fn a_raised_caf_shares_its_exception() {
        let _g = crate::test_lock();
        let before = live();
        // SAFETY: objects of this test, each reference consumed once; the
        // CAF is freed by hand (it is immortal).
        unsafe {
            let e = con(7);
            cirka_dup(e);
            let caf = thunk(cirka_thunk_reraise, e);
            (*caf).rc = 0;
            assert!(rc(e) > 0, "not shared yet");
            crate::thread::share_caf(caf);
            assert!(rc(e) < 0, "shared");
            // Forced again, it raises the same (shared) exception.
            assert!(cirka_force(caf).is_null());
            let e2 = cirka_exception_take_pending();
            assert_eq!(e2, e);
            cirka_drop(e2);
            cirka_drop(e);
            cirka_drop(*word(caf, 1) as Obj);
            cirka_free_object(caf);
        }
        assert_eq!(live(), before);
    }

    /// The code of a thunk that forces itself.
    unsafe extern "C" fn self_forcing(t: Obj) -> Obj {
        // SAFETY: the thunk being evaluated, with a new reference.
        unsafe {
            cirka_dup(t);
            let r = cirka_force(t);
            assert!(r.is_null());
        }
        core::ptr::null_mut()
    }

    /// With exceptions, a thunk that needs its own value raises `<<loop>>`
    /// (and remembers it); runtime errors of the byte operations and
    /// `cirka_panic_bytes` are pending exceptions, and the functions
    /// return.
    #[test]
    fn runtime_errors_are_pending_when_unwinding() {
        let _g = crate::test_lock();
        cirka_exception_enable();
        let before = live();
        // SAFETY: objects of this test, each reference consumed once.
        unsafe {
            let cap = con(0);
            let t = thunk(self_forcing, cap);
            assert!(cirka_force(t).is_null());
            let e = cirka_exception_take_pending();
            assert_eq!(io::bytes_of(e), b"<<loop>>");
            assert_eq!(rc(e), 0, "a static message");
            assert_eq!(live(), before);

            let s = crate::cirka_bytes_from(b"hello".as_ptr(), 5);
            assert_eq!(crate::bytes::cirka_bytes_index(s, 108, 0, 9), -1);
            let e = cirka_exception_take_pending();
            assert_eq!(io::bytes_of(e), b"index out of bounds");
            assert_eq!(crate::bytes::cirka_bytes_eq(s, 3, s, 0, 4), 0);
            assert_eq!(
                io::bytes_of(cirka_exception_take_pending()),
                b"index out of bounds"
            );
            assert!(cirka_exception_pending().is_null());

            crate::start::cirka_panic_bytes(s);
            assert_eq!(cirka_exception_take_pending(), s);
            assert_eq!(rc(s), 2, "the exception is a copy of the reference");
            cirka_drop(s);
            cirka_drop(s);
        }
        assert_eq!(live(), before);
        UNWINDING.store(false, Ordering::Relaxed);
    }

    /// The exception being raised lives in the thread's state: `begin`
    /// puts the value there, and `take` (a `catch`) or `pend` (a thunk's
    /// entry stub) ends it.
    #[test]
    fn begin_take_and_pend() {
        let _g = crate::test_lock();
        // SAFETY: objects of this test.
        unsafe {
            let v = con(5);
            let ue = cirka_exception_begin(v);
            assert_eq!((*ue).class, CLASS);
            assert_eq!(cirka_exception_take(ue), v);
            assert!((*state()).value.is_null());
            let ue = cirka_exception_begin(v);
            cirka_exception_pend(ue);
            assert!((*state()).value.is_null());
            assert_eq!(cirka_exception_pending(), v);
            assert_eq!(cirka_exception_take_pending(), v);
            assert!(cirka_exception_pending().is_null());
            cirka_drop(v);
        }
    }

    /// The calls of [`counting_hook`] and what it saw.
    static HOOK_CALLS: AtomicUsize = AtomicUsize::new(0);
    static HOOK_FLAG: AtomicUsize = AtomicUsize::new(0);
    static HOOK_NESTED: AtomicUsize = AtomicUsize::new(0);

    /// A hook that reports a value of its own while it runs (as an
    /// exception it raised and did not catch), consumes its argument and
    /// returns the number in it. It records what it saw (a panic could not
    /// leave a C function).
    unsafe extern "C" fn counting_hook(v: Obj) -> i64 {
        HOOK_CALLS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: this thread's state; objects of the test.
        unsafe {
            HOOK_FLAG.store((*state()).in_hook as usize, Ordering::Relaxed);
            HOOK_NESTED.store(report(con(9)) as usize, Ordering::Relaxed);
            let n = *word(v, 0) as i64;
            cirka_drop(v);
            n
        }
    }

    /// Without a hook, `report` prints the message of every exception, and
    /// the code is 1; with one, a value that is not a message goes to the
    /// hook, whose result is the code, and a message does not. What the
    /// hook raises is reported without it (the re-entrancy flag). The
    /// value is consumed either way (05-runtime.md §6.5).
    #[test]
    fn report_with_and_without_a_hook() {
        let _g = crate::test_lock();
        let before = live();
        // SAFETY: objects of this test, each reference consumed once; the
        // hook is removed before the lock is released.
        unsafe {
            let msg = crate::cirka_bytes_from(b"boom".as_ptr(), 4);
            assert_eq!(cirka_exception_is_message(msg), 1);
            let v = con(5);
            assert_eq!(cirka_exception_is_message(v), 0);
            assert_eq!(report(msg), 1);
            assert_eq!(report(v), 1);
            assert_eq!(report(core::ptr::null_mut()), 1);
            assert_eq!(live(), before);

            HOOK_CALLS.store(0, Ordering::Relaxed);
            cirka_exception_hook(counting_hook);
            assert_eq!(report(con(42)), 42);
            assert_eq!(HOOK_CALLS.load(Ordering::Relaxed), 1);
            assert_eq!(HOOK_FLAG.load(Ordering::Relaxed), 1, "in the hook");
            assert_eq!(HOOK_NESTED.load(Ordering::Relaxed), 1, "not to the hook");
            assert!(!(*state()).in_hook);
            assert_eq!(live(), before);
            // A message does not go to the hook.
            let msg = crate::cirka_bytes_from(b"boom".as_ptr(), 4);
            assert_eq!(report(msg), 1);
            assert_eq!(HOOK_CALLS.load(Ordering::Relaxed), 1);
            // `cirka_main` reports through the hook; the landing pad of the
            // hook's entry reports without it.
            assert_eq!(cirka_uncaught(cirka_exception_begin(con(3))), 3);
            assert_eq!(HOOK_CALLS.load(Ordering::Relaxed), 2);
            // The hook's result is the code as it is, not cut to 32 bits
            // (BUG-0050): the exit sequence makes it 255.
            assert_eq!(report(con(1 << 32)), 1 << 32);
            assert_eq!(HOOK_CALLS.load(Ordering::Relaxed), 3);
            assert_eq!(cirka_uncaught_nested(cirka_exception_begin(con(4))), 1);
            assert_eq!(HOOK_CALLS.load(Ordering::Relaxed), 3);
            HOOK.store(core::ptr::null_mut(), Ordering::Release);
        }
        assert_eq!(live(), before);
    }

    /// The stack the hook of [`stack_hook`] found: its own address and the
    /// thread's bounds.
    static SEEN_SP: AtomicUsize = AtomicUsize::new(0);
    static SEEN_LO: AtomicUsize = AtomicUsize::new(0);
    static SEEN_HI: AtomicUsize = AtomicUsize::new(0);

    /// Calls `f` once the stack reaches down to `target`.
    #[inline(never)]
    fn below(target: usize, f: &mut dyn FnMut()) -> u8 {
        let buf = core::hint::black_box([0u8; 1000]);
        if (core::ptr::addr_of!(buf) as usize) <= target {
            f();
            buf[1]
        } else {
            below(target, f).wrapping_add(buf[2])
        }
    }

    /// A hook that records where it runs and, on a stack whose bounds
    /// leave room, uses 1 MiB of it.
    unsafe extern "C" fn stack_hook(v: Obj) -> i64 {
        let here = 0u8;
        let sp = core::ptr::addr_of!(here) as usize;
        // SAFETY: this thread's block; the object of the test.
        unsafe {
            let t = tls::tls();
            let (lo, hi) = ((*t).stack_lo, (*t).stack_hi);
            SEEN_SP.store(sp, Ordering::Relaxed);
            SEEN_LO.store(lo, Ordering::Relaxed);
            SEEN_HI.store(hi, Ordering::Relaxed);
            if lo + (5 << 18) < sp && sp <= hi {
                below(sp - (1 << 20), &mut || {});
            }
            cirka_drop(v);
        }
        6
    }

    /// The memory of the calling thread's stack, `[lo, hi)`: its whole
    /// mapping but the guard (`pthread_getattr_np`).
    fn thread_stack() -> (usize, usize) {
        unsafe extern "C" {
            fn pthread_self() -> sys::pthread_t;
            fn pthread_getattr_np(t: sys::pthread_t, a: *mut sys::pthread_attr_t) -> i32;
            fn pthread_attr_getstack(
                a: *const sys::pthread_attr_t,
                addr: *mut *mut core::ffi::c_void,
                size: *mut usize,
            ) -> i32;
        }
        let mut a = core::mem::MaybeUninit::<sys::pthread_attr_t>::uninit();
        let mut addr = core::ptr::null_mut();
        let mut size = 0;
        // SAFETY: the attributes are initialized by `pthread_getattr_np`
        // before they are read, and destroyed once.
        unsafe {
            assert_eq!(pthread_getattr_np(pthread_self(), a.as_mut_ptr()), 0);
            assert_eq!(pthread_attr_getstack(a.as_ptr(), &mut addr, &mut size), 0);
            sys::pthread_attr_destroy(a.as_mut_ptr());
        }
        (addr as usize, addr as usize + size)
    }

    /// The hook runs on the stack where the exception was raised while at
    /// least half of the thread's stack is left, else on a new stack of the
    /// thread's size, which the thread's bounds name meanwhile (for the
    /// report of a stack overflow); the bounds come back after (risk R3 of
    /// FEAT-0145, 05-runtime.md §6.5). The thread's bounds are set by hand
    /// (a thread of the tests is not one of the runtime's) to the upper
    /// 3 MiB of a stack of 8 MiB. Where the hook ran is judged by the
    /// thread's real stack: the 8 MiB below `hi` reach past its guard, and
    /// the new stack can be mapped right there.
    #[test]
    fn the_hook_gets_a_new_stack_deep_in_one() {
        const STACK: usize = 8 << 20;
        const BOUNDS: usize = 3 << 20;
        let _g = crate::test_lock();
        let t = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(|| {
                let top = 0u8;
                let hi = core::ptr::addr_of!(top) as usize;
                let lo = hi - BOUNDS;
                let stack = thread_stack();
                let t = tls::tls();
                let before = live();
                let mut seen = Vec::new();
                // SAFETY: this thread's block; the objects of the test,
                // each consumed once; the hook is removed before the
                // thread ends.
                unsafe {
                    (*t).stack_hi = hi;
                    (*t).stack_lo = lo;
                    cirka_exception_hook(stack_hook);
                    // 64 KiB down, then 2.25 MiB down (0.75 MiB left).
                    for target in [hi - (64 << 10), lo + BOUNDS / 4] {
                        below(target, &mut || {
                            let here = 0u8;
                            let sp = core::ptr::addr_of!(here) as usize;
                            let code = report(con(1));
                            seen.push((
                                sp,
                                code,
                                SEEN_SP.load(Ordering::Relaxed),
                                SEEN_LO.load(Ordering::Relaxed),
                                SEEN_HI.load(Ordering::Relaxed),
                                ((*t).stack_lo, (*t).stack_hi),
                            ));
                        });
                    }
                    HOOK.store(core::ptr::null_mut(), Ordering::Release);
                    (*t).stack_hi = 0;
                    (*t).stack_lo = 0;
                }
                (hi, lo, stack, before, live(), seen)
            })
            .unwrap();
        let (hi, lo, stack, before, after, seen) = t.join().unwrap();
        assert_eq!(after, before);
        assert!(stack.1 - stack.0 >= STACK, "{stack:x?}");
        assert!(stack.0 < lo && hi < stack.1, "{stack:x?} {lo:x} {hi:x}");
        let on_thread = |sp: usize| stack.0 <= sp && sp < stack.1;
        // Near the top: on the thread's stack, with its bounds.
        let (sp, code, hook_sp, hook_lo, hook_hi, bounds) = seen[0];
        assert!(sp - lo > BOUNDS / 2, "{seen:x?}");
        assert_eq!(code, 6);
        assert!(on_thread(hook_sp) && hook_sp < sp, "{seen:x?}");
        assert_eq!((hook_lo, hook_hi), (lo, hi));
        assert_eq!(bounds, (lo, hi));
        // Deep: on a new stack of 3 MiB, named by the bounds.
        let (sp, code, hook_sp, hook_lo, hook_hi, bounds) = seen[1];
        assert!(sp > lo && sp - lo < BOUNDS / 2, "{seen:x?}");
        assert_eq!(code, 6);
        assert!(!on_thread(hook_sp), "{seen:x?}");
        assert_eq!(hook_hi - hook_lo, BOUNDS);
        assert!(hook_lo < hook_sp && hook_sp <= hook_hi, "{seen:x?}");
        assert_eq!(bounds, (lo, hi), "restored");
    }

    /// The thread block keeps the offsets the generated code uses, with
    /// the exception state at its end, aligned for the unwinder.
    #[test]
    fn exception_state_in_the_thread_block() {
        use core::mem::offset_of;
        let at = offset_of!(tls::Tls, exc);
        assert_eq!(at % 16, 0);
        assert_eq!(core::mem::size_of::<UnwindException>(), 32);
        assert_eq!(offset_of!(ExcState, value), 32);
        assert_eq!(offset_of!(ExcState, pending), 40);
    }
}

// The hook's fiber on Windows itself (ADR-282): it first runs on the
// remote Windows host (round 2b-2, FEAT-0054).
#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use core::sync::atomic::AtomicUsize;

    /// What [`deep_hook`] saw: its own address and the thread's bounds.
    static SEEN_SP: AtomicUsize = AtomicUsize::new(0);
    static SEEN_LO: AtomicUsize = AtomicUsize::new(0);
    static SEEN_HI: AtomicUsize = AtomicUsize::new(0);

    /// Calls `f` once the stack reaches down to `target`.
    #[inline(never)]
    fn below(target: usize, f: &mut dyn FnMut()) -> u8 {
        let buf = core::hint::black_box([0u8; 1000]);
        if (core::ptr::addr_of!(buf) as usize) <= target {
            f();
            buf[1]
        } else {
            below(target, f).wrapping_add(buf[2])
        }
    }

    /// A hook that records where it runs and uses 1 MiB of its stack when
    /// the bounds leave room: more than the thread has left where the
    /// exception is raised.
    unsafe extern "C" fn deep_hook(_v: Obj) -> i64 {
        let here = 0u8;
        let sp = core::ptr::addr_of!(here) as usize;
        // SAFETY: this thread's block.
        let (lo, hi) = unsafe { ((*tls::tls()).stack_lo, (*tls::tls()).stack_hi) };
        SEEN_SP.store(sp, Ordering::Relaxed);
        SEEN_LO.store(lo, Ordering::Relaxed);
        SEEN_HI.store(hi, Ordering::Relaxed);
        if lo + (5 << 18) < sp && sp <= hi {
            below(sp - (1 << 20), &mut || {});
        }
        6
    }

    /// A raise near the end of a thread's stack reports its exception
    /// through the hook, which runs on a fiber with a stack of the
    /// thread's size, instead of ending in a stack overflow (risk R3 of
    /// FEAT-0145). The thread's bounds are set by hand (a thread of the
    /// tests is not one of the runtime's) to all of its 4 MiB stack but
    /// 512 KiB; the raise is 64 KiB above their low end, about 576 KiB
    /// above the real end of the stack, less than the hook uses.
    #[test]
    fn windows_a_raise_near_the_end_of_the_stack_reports_through_the_hook() {
        const STACK: usize = 4 << 20;
        const BOUNDS: usize = STACK - (512 << 10);
        crate::sys::process_setup();
        let _g = crate::test_lock();
        let t = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(|| {
                let top = 0u8;
                let hi = core::ptr::addr_of!(top) as usize;
                let lo = hi - BOUNDS;
                let t = tls::tls();
                let mut seen = (0, 0, 0, 0, (0, 0));
                // SAFETY: this thread's block; the hook is removed before
                // the thread ends; the exception is null (no object).
                unsafe {
                    (*t).stack_hi = hi;
                    (*t).stack_lo = lo;
                    cirka_exception_hook(deep_hook);
                    below(lo + (64 << 10), &mut || {
                        let here = 0u8;
                        let sp = core::ptr::addr_of!(here) as usize;
                        let code = report(core::ptr::null_mut());
                        seen = (
                            sp,
                            code,
                            SEEN_SP.load(Ordering::Relaxed),
                            SEEN_HI.load(Ordering::Relaxed) - SEEN_LO.load(Ordering::Relaxed),
                            ((*t).stack_lo, (*t).stack_hi),
                        );
                    });
                    HOOK.store(core::ptr::null_mut(), Ordering::Release);
                    (*t).stack_hi = 0;
                    (*t).stack_lo = 0;
                }
                (hi, lo, seen)
            })
            .unwrap();
        let (hi, lo, (sp, code, hook_sp, hook_size, bounds)) = t.join().unwrap();
        assert!(sp > lo && sp - lo < BOUNDS / 2, "{sp:x} {lo:x}");
        assert_eq!(code, 6, "the hook's result, not a stack overflow");
        assert_eq!(hook_size, BOUNDS, "a stack of the thread's size");
        assert!(
            !(hi - STACK..=hi).contains(&hook_sp),
            "not on the thread's stack: {hook_sp:x}"
        );
        assert_eq!(bounds, (lo, hi), "restored");
    }
}
