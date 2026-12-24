//! The C API of a library's runtime (ADR-238, 05-runtime.md §7.1):
//! `cirka_rt_init` and `cirka_rt_shutdown`, declared in
//! `include/cirka_lib.h`. Only the library flavours have them
//! (`--cfg cirka_lib`, ADR-236); the reference counting below is also
//! compiled for the unit tests.
//!
//! - Both are reference counted and thread-safe: the first init sets the
//!   runtime up, the last shutdown tears it down, and init may start it
//!   again afterwards, any number of times. A shutdown without an init is
//!   a no-op that returns -1.
//! - The set-up makes the process multithreaded at once (`become_mt`):
//!   the host may call Cirka code from any of its threads, which the
//!   runtime cannot see being created. A host thread calls Cirka code only
//!   after an init that happens before it; calling `cirka_rt_init` itself
//!   suffices (the count is under a lock).
//! - The tear-down waits for the threads the Cirka code started, stops the
//!   thread pool, flushes the standard output and reports the statistics
//!   and (debug flavour, `CIRKA_LEAK_CHECK=1`) the leaks, as the exit of an
//!   executable does; then it returns instead of ending the process. The
//!   heap, the evaluated CAFs and the TLS blocks stay for the next init.
//! - No signal handler is installed and no thread with a big stack is
//!   started: Cirka code runs on the caller's stack. The fatal paths
//!   (`io::fatal`, a panic of the runtime, an uncaught Cirka exception)
//!   still end the process; P2B-2 decides the policy at the C boundary.

use crate::Global;
use crate::sync::Mutex;
use core::ffi::c_int;

/// The number of users of the runtime (inits not yet shut down), under a
/// lock that also orders the set-up and tear-down before every later init
/// or shutdown.
pub(crate) struct Lifecycle {
    lock: Mutex,
    count: Global<u64>,
}

impl Lifecycle {
    pub(crate) const fn new() -> Lifecycle {
        Lifecycle {
            lock: Mutex::new(),
            count: Global::new(0),
        }
    }

    /// One more user; the first runs `setup`. Returns 0.
    pub(crate) fn init(&self, setup: impl FnOnce()) -> c_int {
        let _g = self.lock.lock();
        // SAFETY: the count under the lock.
        let n = unsafe { self.count.get() };
        if *n == 0 {
            setup();
        }
        *n += 1;
        0
    }

    /// One user fewer; the last runs `teardown`. Returns 0, or -1 without
    /// doing anything when there is no user.
    pub(crate) fn shutdown(&self, teardown: impl FnOnce()) -> c_int {
        let _g = self.lock.lock();
        // SAFETY: the count under the lock.
        let n = unsafe { self.count.get() };
        match *n {
            0 => -1,
            1 => {
                teardown();
                *n = 0;
                0
            }
            _ => {
                *n -= 1;
                0
            }
        }
    }

    /// The number of users.
    pub(crate) fn count(&self) -> u64 {
        let _g = self.lock.lock();
        // SAFETY: the count under the lock.
        unsafe { *self.count.get() }
    }
}

/// The users of this runtime.
#[cfg(cirka_lib)]
static RUNTIME: Lifecycle = Lifecycle::new();

#[cfg(cirka_lib)]
unsafe extern "C" {
    /// Generated in library mode (`cirka-codegen-llvm`): what `cirka_main`
    /// does before `main` (the uncaught-exception hook, the unwinding mode,
    /// the cycle collector).
    fn cirka_module_init();
}

/// Starts using the runtime (the first call sets it up). Returns 0.
#[cfg(cirka_lib)]
#[unsafe(no_mangle)]
pub extern "C" fn cirka_rt_init() -> c_int {
    RUNTIME.init(setup)
}

/// Stops using the runtime (the last call tears it down and returns).
/// Returns 0, or -1 when the runtime is not initialized.
#[cfg(cirka_lib)]
#[unsafe(no_mangle)]
pub extern "C" fn cirka_rt_shutdown() -> c_int {
    RUNTIME.shutdown(teardown)
}

/// The set-up of the first init: multithreaded from the start (a host
/// thread may call Cirka code at any time), then the module's own.
#[cfg(cirka_lib)]
fn setup() {
    if !crate::sync::is_mt() {
        crate::thread::become_mt();
    }
    // SAFETY: the generated set-up only registers the module's hook and
    // modes with the runtime.
    unsafe { cirka_module_init() };
}

/// The tear-down of the last shutdown: the end of an executable
/// (`start::finish`) without the end of the process.
#[cfg(cirka_lib)]
fn teardown() {
    let mut spins = 0;
    while crate::thread::running() > 0 {
        crate::sync::backoff(&mut spins);
    }
    crate::evloop::stop_pool();
    crate::thread::wait_finishing();
    crate::io::flush();
    crate::cycles::finish();
    report();
}

/// The statistics (`CIRKA_STATS=1`) and the leak report (debug flavour,
/// `CIRKA_LEAK_CHECK=1`) of a tear-down, as `start::finish` prints them.
#[cfg(cirka_lib)]
fn report() {
    use crate::{alloc, io, sys};
    if matches!(sys::env(c"CIRKA_STATS"), Some(b"1")) {
        let s = alloc::total_stats();
        io::ewrite(b"cirka-stats: allocs=");
        io::ewrite_u64(s.allocs);
        io::ewrite(b" frees=");
        io::ewrite_u64(s.frees);
        io::ewrite(b" max_live=");
        io::ewrite_u64(s.max_live);
        io::ewrite(b" forced=");
        io::ewrite_u64(s.forced);
        io::ewrite(b" array_copies=");
        io::ewrite_u64(s.array_copies);
        io::ewrite(b"\n");
    }
    if cfg!(feature = "debug-rt") && matches!(sys::env(c"CIRKA_LEAK_CHECK"), Some(b"1")) {
        // SAFETY: no thread of the runtime runs (waited for above); the
        // host calls no Cirka code during the last shutdown.
        let n = unsafe {
            crate::debug::clear_marks();
            crate::debug::leak_report(crate::start::caf_roots(), true)
        };
        if n > 0 {
            io::ewrite(b"cirka: ");
            io::ewrite_u64(n);
            io::ewrite(b" objects leaked\n");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lifecycle;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// The first init sets up and the last shutdown tears down, for
    /// several cycles; a shutdown too many does nothing and returns -1.
    #[test]
    fn first_init_sets_up_and_last_shutdown_tears_down() {
        let l = Lifecycle::new();
        let (ups, downs) = (Cell::new(0), Cell::new(0));
        let up = || ups.set(ups.get() + 1);
        let down = || downs.set(downs.get() + 1);
        assert_eq!(l.shutdown(down), -1);
        assert_eq!(downs.get(), 0);
        for cycle in 1..=3 {
            assert_eq!(l.init(up), 0);
            assert_eq!(l.init(up), 0);
            assert_eq!(l.init(up), 0);
            assert_eq!((ups.get(), l.count()), (cycle, 3));
            assert_eq!(l.shutdown(down), 0);
            assert_eq!(l.shutdown(down), 0);
            assert_eq!((downs.get(), l.count()), (cycle - 1, 1));
            assert_eq!(l.shutdown(down), 0);
            assert_eq!((downs.get(), l.count()), (cycle, 0));
            assert_eq!(l.shutdown(down), -1);
            assert_eq!((ups.get(), downs.get()), (cycle, cycle));
        }
    }

    /// Inits and shutdowns from several threads at once: set-ups and
    /// tear-downs alternate (never two set-ups without a tear-down between
    /// them), and the count ends at 0. Touches no runtime state.
    #[test]
    fn init_and_shutdown_are_thread_safe() {
        static L: Lifecycle = Lifecycle::new();
        static UP: AtomicBool = AtomicBool::new(false);
        static UPS: AtomicU32 = AtomicU32::new(0);
        static DOWNS: AtomicU32 = AtomicU32::new(0);
        let up = || {
            assert!(!UP.swap(true, Ordering::SeqCst), "set up twice");
            UPS.fetch_add(1, Ordering::SeqCst);
        };
        let down = || {
            assert!(UP.swap(false, Ordering::SeqCst), "torn down twice");
            DOWNS.fetch_add(1, Ordering::SeqCst);
        };
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(move || {
                    for _ in 0..500 {
                        assert_eq!(L.init(up), 0);
                        assert!(UP.load(Ordering::SeqCst), "used before the set-up");
                        assert_eq!(L.shutdown(down), 0);
                    }
                });
            }
        });
        assert_eq!(L.count(), 0);
        assert!(!UP.load(Ordering::SeqCst));
        assert_eq!(UPS.load(Ordering::SeqCst), DOWNS.load(Ordering::SeqCst));
        assert!(UPS.load(Ordering::SeqCst) >= 1);
    }

    /// The C header declares the functions of this module (ADR-238).
    #[test]
    fn header_declares_the_api() {
        let h = include_str!("../include/cirka_lib.h");
        let src = include_str!("library.rs");
        let mut lines = src.lines();
        let mut n = 0;
        while let Some(l) = lines.next() {
            if l.trim() != "#[unsafe(no_mangle)]" {
                continue;
            }
            let sig = lines.find(|l| !l.trim().starts_with("#[")).unwrap();
            let name = sig.split("fn ").nth(1).unwrap().split('(').next().unwrap();
            assert!(
                h.contains(&format!("int {name}(void);")),
                "`{name}` is not declared in cirka_lib.h"
            );
            n += 1;
        }
        assert_eq!(n, 2);
    }
}
