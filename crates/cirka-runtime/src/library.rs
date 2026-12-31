//! The C API of a library's runtime (ADR-238, 05-runtime.md §7.1):
//! `cirka_rt_init` and `cirka_rt_shutdown`, declared in
//! `include/cirka_lib.h`. Only the library flavours have them
//! (`--cfg cirka_lib`, ADR-236); the reference counting below is also
//! compiled for the unit tests.
//!
//! - Both are reference counted and thread-safe: the first init sets the
//!   runtime up, the last shutdown tears it down, and init may start it
//!   again afterwards, any number of times. A shutdown without an init is
//!   a no-op that returns [`NOT_INITIALIZED`]. On a thread the runtime
//!   started (a C callback on a Cirka thread or a pool worker), both are
//!   no-ops that return [`ON_RUNTIME_THREAD`]: such a thread already runs
//!   inside an initialized runtime.
//! - The set-up makes the process multithreaded at once (`become_mt`):
//!   the host may call Cirka code from any of its threads, which the
//!   runtime cannot see being created. A host thread calls Cirka code only
//!   after an init that happens before it; calling `cirka_rt_init` itself
//!   suffices (the count is under a lock).
//! - The tear-down flushes the standard output and reports the statistics,
//!   as the exit of an executable does, then returns instead of ending the
//!   process. When no thread the Cirka code started still runs, it also
//!   stops the thread pool and (debug flavour, `CIRKA_LEAK_CHECK=1`)
//!   reports the leaks, and returns [`OK`]. Otherwise it waits for nothing
//!   (as `start::finish`): the pool and the leak report are left alone,
//!   since those threads use any object, and it returns
//!   [`THREADS_RUNNING`]. The heap, the evaluated CAFs and the TLS blocks
//!   stay for the next init.
//! - A host thread is numbered on its first use of its block (an init, a
//!   shutdown or an export, `tls::assign_id`), which registers the end of
//!   the thread with glibc ([`watch_host_thread`], Linux): when the thread
//!   ends, [`host_thread_end`] gives its free lists to the pool and its
//!   statistics to the totals, as a thread the runtime started does
//!   (`alloc::thread_exit`).
//! - Each report of a tear-down (`CIRKA_STATS=1`) counts the cycle since
//!   the previous report (`alloc::take_stats`), not the whole process.
//! - No signal handler is installed and no thread with a big stack is
//!   started: Cirka code runs on the caller's stack. The fatal paths
//!   (`io::fatal`, a panic of the runtime, an uncaught Cirka exception)
//!   still end the process; P2B-2 decides the policy at the C boundary.

use crate::Global;
use crate::sync::Mutex;
use core::ffi::c_int;
#[cfg(target_os = "linux")]
use core::ffi::c_void;

/// The results of `cirka_rt_init` and `cirka_rt_shutdown`
/// (`include/cirka_lib.h`: `CIRKA_RT_*`).
pub const OK: c_int = 0;
/// A shutdown without an init: nothing done.
pub const NOT_INITIALIZED: c_int = -1;
/// A shutdown on a thread the runtime started: nothing done.
pub const ON_RUNTIME_THREAD: c_int = -2;
/// The last shutdown while threads the Cirka code started still run: the
/// count is 0 and the output flushed, but the thread pool still runs and
/// no leak report was made.
pub const THREADS_RUNNING: c_int = 1;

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

    /// One more user; the first runs `setup`. Returns [`OK`], or
    /// [`ON_RUNTIME_THREAD`] without doing anything on a thread the
    /// runtime started (`runtime_thread`): it already runs inside an
    /// initialized runtime, and its shutdown could not end the use.
    pub(crate) fn init(&self, runtime_thread: bool, setup: impl FnOnce()) -> c_int {
        if runtime_thread {
            return ON_RUNTIME_THREAD;
        }
        let _g = self.lock.lock();
        // SAFETY: the count under the lock.
        let n = unsafe { self.count.get() };
        if *n == 0 {
            setup();
        }
        *n += 1;
        OK
    }

    /// One user fewer; the last runs `teardown` and returns its result.
    /// Returns [`OK`], or without doing anything [`ON_RUNTIME_THREAD`] on
    /// a thread the runtime started (`runtime_thread`: it is counted in
    /// `thread::running` and runs on the runtime's state, so it cannot
    /// tear the runtime down) and [`NOT_INITIALIZED`] when there is no
    /// user.
    pub(crate) fn shutdown(&self, runtime_thread: bool, teardown: impl FnOnce() -> c_int) -> c_int {
        if runtime_thread {
            return ON_RUNTIME_THREAD;
        }
        let _g = self.lock.lock();
        // SAFETY: the count under the lock.
        let n = unsafe { self.count.get() };
        match *n {
            0 => NOT_INITIALIZED,
            1 => {
                let r = teardown();
                *n = 0;
                r
            }
            _ => {
                *n -= 1;
                OK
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

/// Starts using the runtime (the first call sets it up). Returns [`OK`],
/// or [`ON_RUNTIME_THREAD`].
#[cfg(cirka_lib)]
#[unsafe(no_mangle)]
pub extern "C" fn cirka_rt_init() -> c_int {
    RUNTIME.init(on_runtime_thread(), setup)
}

/// Stops using the runtime (the last call tears it down and returns).
/// Returns [`OK`], [`THREADS_RUNNING`], [`NOT_INITIALIZED`] or
/// [`ON_RUNTIME_THREAD`].
#[cfg(cirka_lib)]
#[unsafe(no_mangle)]
pub extern "C" fn cirka_rt_shutdown() -> c_int {
    RUNTIME.shutdown(on_runtime_thread(), teardown)
}

/// Whether the calling thread is one the runtime started (`spawn`, the
/// thread pool): `Tls::runtime_thread`, which a host thread's block
/// leaves at 0. A host thread is numbered here on its first init or
/// shutdown, which registers the end of the thread (`tls::assign_id`).
#[cfg(cirka_lib)]
fn on_runtime_thread() -> bool {
    crate::tls::thread_id();
    // SAFETY: the calling thread's own block.
    unsafe { (*crate::tls::tls()).runtime_thread != 0 }
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    /// glibc's registration of a destructor of the calling thread (since
    /// 2.18; Rust's std and C++'s `thread_local` use it): `dtor(arg)` runs
    /// when the thread ends, or calls `exit`, before glibc frees the
    /// thread's TLS (static and dynamic) and before the `pthread_key`
    /// destructors. Each registration holds a reference to the object that
    /// `dso_symbol` names, so a `dlclose` of the library does not unmap it
    /// while one is pending (glibc then unmaps it at a later `dlclose` or
    /// at exit, not when the destructor has run). Returns 0, or -1 when
    /// out of memory.
    fn __cxa_thread_atexit_impl(
        dtor: unsafe extern "C" fn(*mut c_void),
        arg: *mut c_void,
        dso_symbol: *mut c_void,
    ) -> c_int;
    /// The handle of the object this code is linked into: the shared
    /// library, or the host's executable for a static link. The C
    /// compiler's `crtbegin*.o` defines it (hidden) in every link.
    static __dso_handle: u8;
}

/// Registers [`host_thread_end`] for the calling thread, a host thread on
/// its first use of its block (`tls::assign_id`, once per thread; never on
/// a thread the runtime started, which exits through `thread::thread_main`
/// or the pool's worker). If glibc runs out of memory, the thread keeps its
/// free lists and statistics at its end, as before the hook.
#[cfg(target_os = "linux")]
pub(crate) fn watch_host_thread() {
    // SAFETY: registers a destructor of this thread with glibc; the handle
    // is only passed by address.
    unsafe {
        __cxa_thread_atexit_impl(
            host_thread_end,
            core::ptr::null_mut(),
            (&raw const __dso_handle).cast_mut().cast::<c_void>(),
        );
    }
}

/// The end of a host thread (glibc runs it, [`watch_host_thread`]): what
/// a thread the runtime started does before it exits. Its free lists go
/// to the pool and its statistics to the totals (`alloc::thread_exit`),
/// and its receive buffer is freed (`net::thread_exit`). It runs no Cirka
/// code and allocates nothing; the thread's block is still there (glibc
/// frees the TLS after these destructors). It may run at any time: also
/// after the last `cirka_rt_shutdown`, since the heap and the pool stay
/// from one cycle to the next, and on the host's main thread inside
/// `exit`.
///
/// It also clears the thread's number. A destructor that glibc runs after
/// this one (registered before the thread's first Cirka call: glibc runs
/// them in the reverse order) may call Cirka code again; that call then
/// numbers the thread again and registers its end once more, and glibc
/// runs a destructor registered while it runs them, so those free lists
/// and counts are given back too. A first call from a `pthread_key`
/// destructor, which glibc runs after these, is not covered: its free
/// lists stay with the thread (05-runtime.md §7.1).
///
/// # Safety
/// Called by glibc on the ending thread, after the thread ran its last
/// Cirka code.
#[cfg(target_os = "linux")]
unsafe extern "C" fn host_thread_end(_: *mut c_void) {
    crate::net::thread_exit();
    crate::alloc::thread_exit();
    // SAFETY: the ending thread's own block, which glibc frees only after
    // these destructors; both calls above left it empty.
    unsafe { (*crate::tls::tls()).id = 0 };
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
    // The host's threads may call exported functions (ADR-249).
    crate::export::set_ready(true);
}

/// The tear-down of the last shutdown: the end of an executable
/// (`start::finish`) without the end of the process. It does not wait
/// for the threads the Cirka code started (one may never end): while one
/// runs, the pool and the leak report are left alone.
#[cfg(cirka_lib)]
fn teardown() -> c_int {
    crate::export::set_ready(false);
    crate::thread::wait_finishing();
    let idle = crate::thread::running() == 0;
    if idle {
        crate::evloop::stop_pool();
    }
    crate::io::flush();
    crate::cycles::finish();
    report(idle);
    if idle { OK } else { THREADS_RUNNING }
}

/// The statistics (`CIRKA_STATS=1`) and, when no thread of the runtime
/// runs (`leak_check`), the leak report (debug flavour,
/// `CIRKA_LEAK_CHECK=1`) of a tear-down, as `start::finish` prints them.
/// The statistics are those of the cycle since the previous report
/// (`alloc::take_stats`): the threads that ended since then, this one, and
/// not the host threads still running, which reach a later report.
#[cfg(cirka_lib)]
fn report(leak_check: bool) {
    use crate::{alloc, io, sys};
    if matches!(sys::env(c"CIRKA_STATS"), Some(b"1")) {
        let s = alloc::take_stats();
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
    if leak_check
        && cfg!(feature = "debug-rt")
        && matches!(sys::env(c"CIRKA_LEAK_CHECK"), Some(b"1"))
    {
        // SAFETY: no thread of the runtime runs (`leak_check`); the host
        // calls no Cirka code during the last shutdown.
        let n = unsafe {
            crate::debug::clear_marks();
            crate::debug::leak_report(crate::start::caf_roots(), true)
        };
        if n > 0 {
            io::ewrite(b"cirka: ");
            io::ewrite_u64(n);
            io::ewrite(b" objects leaked\n");
        } else {
            // The walk of `caf_held` against the live objects, as at the
            // end of an executable. The statistics line has no `caf_held`
            // here: its counts are those of the cycle, while the CAFs hold
            // objects of every cycle so far (05-runtime.md §7.1, §8).
            // SAFETY: as for the leak report.
            unsafe { crate::debug::check_caf_held(crate::start::caf_roots(), None) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Lifecycle, NOT_INITIALIZED, OK, ON_RUNTIME_THREAD, THREADS_RUNNING};
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// The first init sets up and the last shutdown tears down, for
    /// several cycles; a shutdown too many does nothing and returns -1.
    #[test]
    fn first_init_sets_up_and_last_shutdown_tears_down() {
        let l = Lifecycle::new();
        let (ups, downs) = (Cell::new(0), Cell::new(0));
        let up = || ups.set(ups.get() + 1);
        let down = || {
            downs.set(downs.get() + 1);
            OK
        };
        assert_eq!(l.shutdown(false, down), NOT_INITIALIZED);
        assert_eq!(downs.get(), 0);
        for cycle in 1..=3 {
            assert_eq!(l.init(false, up), 0);
            assert_eq!(l.init(false, up), 0);
            assert_eq!(l.init(false, up), 0);
            assert_eq!((ups.get(), l.count()), (cycle, 3));
            assert_eq!(l.shutdown(false, down), 0);
            assert_eq!(l.shutdown(false, down), 0);
            assert_eq!((downs.get(), l.count()), (cycle - 1, 1));
            assert_eq!(l.shutdown(false, down), 0);
            assert_eq!((downs.get(), l.count()), (cycle, 0));
            assert_eq!(l.shutdown(false, down), NOT_INITIALIZED);
            assert_eq!((ups.get(), downs.get()), (cycle, cycle));
        }
    }

    /// The last shutdown returns what the tear-down returns
    /// ([`THREADS_RUNNING`] while threads of the runtime run), and the
    /// count is 0 all the same: the next init sets up again.
    #[test]
    fn the_last_shutdown_returns_the_teardowns_result() {
        let l = Lifecycle::new();
        let ups = Cell::new(0);
        let up = || ups.set(ups.get() + 1);
        assert_eq!(l.init(false, up), OK);
        assert_eq!(l.init(false, up), OK);
        assert_eq!(l.shutdown(false, || -> i32 { unreachable!() }), OK);
        assert_eq!(l.shutdown(false, || THREADS_RUNNING), THREADS_RUNNING);
        assert_eq!(l.count(), 0);
        assert_eq!(l.shutdown(false, || OK), NOT_INITIALIZED);
        assert_eq!(l.init(false, up), OK);
        assert_eq!(ups.get(), 2);
        assert_eq!(l.shutdown(false, || OK), OK);
    }

    /// On a thread the runtime started, init and shutdown do nothing and
    /// return [`ON_RUNTIME_THREAD`], whatever the count: a pair of them
    /// there leaves the host's count as it was.
    #[test]
    fn runtime_threads_neither_init_nor_shut_down() {
        let l = Lifecycle::new();
        let ups = Cell::new(0);
        let up = || ups.set(ups.get() + 1);
        let never = || -> i32 { unreachable!() };
        assert_eq!(l.init(true, || unreachable!()), ON_RUNTIME_THREAD);
        assert_eq!(l.shutdown(true, never), ON_RUNTIME_THREAD);
        assert_eq!((l.count(), ups.get()), (0, 0));
        assert_eq!(l.init(false, up), OK);
        for _ in 0..3 {
            assert_eq!(l.init(true, up), ON_RUNTIME_THREAD);
            assert_eq!(l.shutdown(true, never), ON_RUNTIME_THREAD);
        }
        assert_eq!((l.count(), ups.get()), (1, 1));
        assert_eq!(l.shutdown(false, || THREADS_RUNNING), THREADS_RUNNING);
        // After a shutdown that left Cirka threads running, one of them
        // does not set the runtime up again.
        assert_eq!(l.init(true, || unreachable!()), ON_RUNTIME_THREAD);
        assert_eq!((l.count(), ups.get()), (0, 1));
    }

    /// The codes of `include/cirka_lib.h` are those of this module.
    #[test]
    fn header_codes_are_the_modules() {
        let h = include_str!("../include/cirka_lib.h");
        for (name, v) in [
            ("OK", OK),
            ("NOT_INITIALIZED", NOT_INITIALIZED),
            ("ON_RUNTIME_THREAD", ON_RUNTIME_THREAD),
            ("THREADS_RUNNING", THREADS_RUNNING),
        ] {
            let line = h
                .lines()
                .find(|l| l.starts_with(&format!("#define CIRKA_RT_{name} ")))
                .unwrap_or_else(|| panic!("CIRKA_RT_{name} is not in cirka_lib.h"));
            let n: i32 = line
                .split_whitespace()
                .last()
                .unwrap()
                .trim_matches(['(', ')'])
                .parse()
                .unwrap();
            assert_eq!(n, v, "{name}");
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
            OK
        };
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(move || {
                    for _ in 0..500 {
                        assert_eq!(L.init(false, up), 0);
                        assert!(UP.load(Ordering::SeqCst), "used before the set-up");
                        assert_eq!(L.shutdown(false, down), 0);
                    }
                });
            }
        });
        assert_eq!(L.count(), 0);
        assert!(!UP.load(Ordering::SeqCst));
        assert_eq!(UPS.load(Ordering::SeqCst), DOWNS.load(Ordering::SeqCst));
        assert!(UPS.load(Ordering::SeqCst) >= 1);
    }

    /// The end of a host thread (ADR-238, 05-runtime.md §7.1): a thread
    /// that registered the hook gives its statistics to the totals and its
    /// free lists to the pool when it ends, before `join` returns, without
    /// calling `alloc::thread_exit` itself.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_threads_end_returns_its_lists_and_counts() {
        use crate::alloc;
        let _g = crate::test_lock();
        let before = alloc::exited_stats();
        // The class of 248-byte objects (30), which other tests leave alone.
        let last = std::thread::spawn(|| {
            super::watch_host_thread();
            // SAFETY: test of allocator internals; every object is freed
            // on this thread, as `release` frees one (counted, then given
            // back).
            unsafe {
                let objs: Vec<usize> = (0..100).map(|_| alloc::cirka_alloc(248) as usize).collect();
                for &o in &objs {
                    alloc::stat_free();
                    alloc::dealloc(o as crate::object::Obj);
                }
                objs[99]
            }
        })
        .join()
        .unwrap();
        let after = alloc::exited_stats();
        assert!(after.allocs - before.allocs >= 100, "allocations counted");
        assert!(after.frees - before.frees >= 100, "frees counted");
        if alloc::region_in_use() {
            // The last object freed headed the thread's list of the class.
            assert!(alloc::pool_holds(30, last as *mut u8), "lists pooled");
        }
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
