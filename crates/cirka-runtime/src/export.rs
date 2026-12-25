//! The C entries of exported functions (`export "C" fn`, 08-ffi.md §10,
//! ADR-248, ADR-249): available in the executables and the libraries.
//!
//! - `cirka_export_enter(sym)`, first in every entry: the runtime must be
//!   able to run Cirka code, on a thread the runtime started or after a
//!   library's `cirka_rt_init` (and before its last `cirka_rt_shutdown`).
//!   Otherwise it prints `cirka: <sym> was called before cirka_rt_init` and
//!   aborts: Cirka code never runs on a runtime that is not set up. It
//!   records `sym` as the export the thread runs (the thread block's
//!   `export`) and returns the previous one, which `cirka_export_leave`
//!   restores when the entry returns (exports nest through C callbacks).
//! - An exception, a panic or a runtime error never crosses into C: in a
//!   program that unwinds exceptions, the entry catches it and calls
//!   `cirka_export_uncaught` (exception.rs); otherwise the fatal paths
//!   (`cirka_raise_abort`, `start::panic_msg`) see the thread's export
//!   ([`current`]). Both print `cirka: uncaught exception in exported
//!   function <sym>: <text>` and abort ([`abort_uncaught`]).
//! - In a library, a host thread needs no set-up of its own: its thread
//!   block starts at zero and gets its number on its first call, which
//!   registers the end of the thread (05-runtime.md §7.1). It has no
//!   stack bounds and no alternate signal stack, though,
//!   so a stack overflow there is the host's crash, not the runtime's
//!   report. In an executable, only the runtime's threads run exported
//!   functions: `cirka_export_enter` aborts with a message on another
//!   thread (ADR-249).

use crate::{io, tls};
use core::sync::atomic::{AtomicBool, Ordering};

/// Whether a library's runtime is set up for the host's threads: set at
/// the end of the first `cirka_rt_init`'s set-up, cleared at the start of
/// the last `cirka_rt_shutdown`'s tear-down (`library.rs`). Never set in
/// an executable, where only the runtime's threads call exports.
static READY: AtomicBool = AtomicBool::new(false);

/// Marks a library's runtime as set up (or not) for the host's threads.
#[cfg_attr(not(cirka_lib), allow(dead_code))]
pub(crate) fn set_ready(ready: bool) {
    READY.store(ready, Ordering::Release);
}

/// The bytes of the NUL-terminated string `s` (without the NUL).
///
/// # Safety
/// `s` must point to a NUL-terminated string that outlives the result.
unsafe fn c_bytes<'a>(s: *const u8) -> &'a [u8] {
    let mut n = 0;
    // SAFETY: guaranteed by the caller.
    unsafe {
        while *s.add(n) != 0 {
            n += 1;
        }
        core::slice::from_raw_parts(s, n)
    }
}

/// The first call of the C entry of the export `sym` (a NUL-terminated
/// string of the module): checks that the runtime can run Cirka code on
/// this thread (aborting otherwise), records `sym` as the export the
/// thread runs, and returns the previous one.
///
/// # Safety
/// `sym` must be a NUL-terminated string that lives as long as the module.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_export_enter(sym: *const u8) -> *const u8 {
    // One lookup of the block on the way in (a call in a library, whose
    // block is local-dynamic TLS).
    let p = tls::tls();
    // In a library, a host thread is numbered on its first call, which
    // registers the end of the thread (`tls::assign_id`, ADR-238).
    #[cfg(cirka_lib)]
    // SAFETY: a field of the calling thread's own block, read before any
    // reference to the block exists.
    if unsafe { (*p).id } == 0 {
        tls::thread_id();
    }
    // SAFETY: the calling thread's own block.
    let t = unsafe { &mut *p };
    if t.runtime_thread == 0 && !READY.load(Ordering::Acquire) {
        // SAFETY: guaranteed by the caller.
        let name = unsafe { c_bytes(sym) };
        if cfg!(cirka_lib) {
            io::fatal_abort(&[b"cirka: ", name, b" was called before cirka_rt_init"]);
        }
        // An executable runs Cirka code on its own threads only: a thread
        // that C started there is not set up for it (no stack bounds, the
        // runtime still single-threaded), ADR-249.
        io::fatal_abort(&[
            b"cirka: ",
            name,
            b" was called on a thread that the Cirka runtime did not start \
              (an executable runs exported functions on its own threads only)",
        ]);
    }
    core::mem::replace(&mut t.export, sym)
}

/// The last call of the C entry of an export before it returns: restores
/// the export the thread ran before (`cirka_export_enter`'s result).
///
/// # Safety
/// `prev` must be the result of the matching `cirka_export_enter`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_export_leave(prev: *const u8) {
    // SAFETY: the calling thread's own block.
    unsafe { (*tls::tls()).export = prev };
}

/// The symbol of the innermost export running on this thread, or null.
pub(crate) fn current() -> *const u8 {
    // SAFETY: the calling thread's own block.
    unsafe { (*tls::tls()).export }
}

/// Ends the process for an exception, a panic or a runtime error that
/// would leave the export `sym` (non-null) into C: prints `cirka:
/// uncaught exception in exported function <sym>: <text>` and aborts.
///
/// # Safety
/// `sym` must be a symbol that `cirka_export_enter` recorded.
pub(crate) unsafe fn abort_uncaught(sym: *const u8, text: &[u8]) -> ! {
    // SAFETY: guaranteed by the caller.
    let name = unsafe { c_bytes(sym) };
    io::fatal_abort(&[
        b"cirka: uncaught exception in exported function ",
        name,
        b": ",
        text,
    ])
}

/// [`abort_uncaught`] when the thread runs an export; returns otherwise.
pub(crate) fn abort_if_exporting(text: &[u8]) {
    let sym = current();
    if !sym.is_null() {
        // SAFETY: a symbol that `cirka_export_enter` recorded.
        unsafe { abort_uncaught(sym, text) }
    }
}
