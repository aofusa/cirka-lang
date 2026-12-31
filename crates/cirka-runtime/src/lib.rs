//! cirka-runtime: the shared runtime of aCHC and CirkaLang (`libcirka_rt.a`).
//!
//! A `no_std` static library depending only on libc. Generated code calls
//! it through the C ABI; the public functions are declared in
//! `include/cirka_rt.h`. See docs/design/05-runtime.md.
//!
//! The functions that run for each operation of a program (allocating and
//! freeing, the slow paths of reference counting, forcing, closures, the
//! event loop and the socket I/O it drives) are placed in `.text.hot.*`
//! sections, which the linker puts together at the start of the text, with
//! the generated closure calls (`hot`): a program then runs its runtime
//! code from a few pages instead of pages spread over the whole runtime
//! (FEAT-1023, 07-backend.md §4).
#![cfg_attr(not(test), no_std)]
#![allow(unsafe_code)]
#![allow(clippy::missing_safety_doc)]
#![cfg_attr(any(test, cirka_lib), allow(dead_code))]

pub mod alloc;
pub mod bigint;
pub mod bytes;
pub mod callback;
pub mod cycles;
pub mod debug;
pub mod errno_text;
pub mod evloop;
pub mod exception;
pub mod held;
pub mod io;
pub mod main_thread;
pub mod mem;
pub mod mutvar;
pub mod net;
pub mod object;
pub mod os;
mod poller;
pub mod region;
pub mod start;
pub mod stdio;
pub mod sync;
pub mod sys;
pub mod thread;
pub mod tls;
pub mod utf8;

use core::cell::UnsafeCell;

/// A global mutable cell. Per-thread state lives in the TLS block
/// (`tls.rs`); a global is touched by one thread at a time: before the
/// process becomes multithreaded, under a lock, or only at start-up and
/// exit (05-runtime.md §9.2).
#[repr(transparent)]
pub struct Global<T>(UnsafeCell<T>);

// SAFETY: all accesses go through `get`, whose callers guarantee exclusive
// access (see above).
unsafe impl<T> Sync for Global<T> {}

impl<T> Global<T> {
    pub const fn new(v: T) -> Global<T> {
        Global(UnsafeCell::new(v))
    }

    /// A raw pointer to the value (for C functions that take one).
    #[inline(always)]
    pub const fn ptr(&self) -> *mut T {
        self.0.get()
    }

    /// # Safety
    /// The caller must guarantee that no other reference to the value is
    /// alive (no other thread touches it meanwhile).
    #[allow(clippy::mut_from_ref)]
    #[inline(always)]
    pub unsafe fn get(&self) -> &mut T {
        // SAFETY: guaranteed by the caller.
        unsafe { &mut *self.0.get() }
    }
}

/// The runtime's static immortal objects (`rc` 0, like the static objects
/// of the generated code). Nothing writes to an immortal object: reference
/// counting skips it and in-place updates copy it, so they are read-only
/// data (as the generated ones since FEAT-1020), in one cache line
/// (FEAT-1026).
#[repr(C, align(32))]
struct StaticObjects {
    /// The empty string: a BYTES object of length 0, returned for every
    /// empty result instead of a new object (FEAT-1002).
    empty_bytes: [u64; 2],
    /// The token an IO action is applied to (a boxed `Unit#`), so that
    /// running a callback or starting a thread allocates nothing for it,
    /// and the action's `drop` of it does nothing (FEAT-1014). The header
    /// word 0 is a `CON` of tag 0 without pointer fields; its one field
    /// is 0.
    io_token: [u64; 2],
}

static STATIC_OBJECTS: StaticObjects = StaticObjects {
    empty_bytes: [(object::BYTES as u64) << 56, 0],
    io_token: [0, 0],
};

/// The static empty string (see [`StaticObjects::empty_bytes`]).
pub fn empty_bytes() -> object::Obj {
    (&raw const STATIC_OBJECTS.empty_bytes).cast_mut().cast()
}

/// The IO token (see [`StaticObjects::io_token`]): an owned reference,
/// which costs nothing.
pub fn io_token() -> object::Obj {
    (&raw const STATIC_OBJECTS.io_token).cast_mut().cast()
}

/// A BYTES object holding a copy of the `len` bytes at `p`: the static
/// empty string when `len` is 0, otherwise a new one.
///
/// # Safety
/// `p` must point to `len` readable bytes.
#[unsafe(no_mangle)]
#[cfg_attr(
    target_os = "linux",
    unsafe(link_section = ".text.hot.cirka_bytes_from")
)]
pub unsafe extern "C" fn cirka_bytes_from(p: *const u8, len: usize) -> object::Obj {
    // SAFETY: guaranteed by the caller.
    unsafe { bytes_from(p, len) }
}

/// `cirka_bytes_from`, inlined into the runtime's own callers that run
/// for each operation (a receive, FEAT-1028): the allocation and the copy
/// then follow the system call in one function.
///
/// # Safety
/// As for `cirka_bytes_from`.
#[inline(always)]
pub(crate) unsafe fn bytes_from(p: *const u8, len: usize) -> object::Obj {
    if len == 0 {
        return empty_bytes();
    }
    // SAFETY: fresh allocation large enough for header, length and data.
    unsafe {
        let o = alloc::cirka_alloc(16 + len.div_ceil(8) * 8) as object::Obj;
        (*o).rc = 1;
        (*o).tag = 0;
        (*o).nptr = 0;
        (*o).kind = object::BYTES;
        *object::word(o, 0) = len;
        copy_bytes(p, object::word(o, 1) as *mut u8, len);
        o
    }
}

/// Copies `len` bytes from `src` to `dst` (not overlapping). Up to 64
/// bytes (most strings made from a buffer: a received request, a number,
/// a word) are copied inline with at most four loads and four stores of 16
/// (or 8, 4, 1) bytes, overlapping in the middle and staying inside the
/// `len` bytes of both sides; a longer copy calls `memcpy`. The C library's
/// function is as quick for short copies, but its code lies on a page of
/// its own (FEAT-1022).
///
/// # Safety
/// `src` must be readable and `dst` writable for `len` bytes; they must not
/// overlap.
#[inline(always)]
pub(crate) unsafe fn copy_bytes(src: *const u8, dst: *mut u8, len: usize) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: every access below is inside the `len` bytes of `src` or
    // `dst` (the overlapping pairs start at 0 and end at `len`); SSE2 is
    // part of x86-64.
    unsafe {
        use core::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_storeu_si128};
        let ld = |o: usize| _mm_loadu_si128(src.add(o) as *const __m128i);
        let st = |o: usize, v| _mm_storeu_si128(dst.add(o) as *mut __m128i, v);
        if len >= 16 {
            if len <= 64 {
                // The first and the last 16 bytes, and beyond 32 the second
                // and the last but one: one path for 16 to 64 bytes.
                let (a, z) = (ld(0), ld(len - 16));
                if len > 32 {
                    let (b, y) = (ld(16), ld(len - 32));
                    st(16, b);
                    st(len - 32, y);
                }
                st(0, a);
                st(len - 16, z);
            } else {
                core::ptr::copy_nonoverlapping(src, dst, len);
            }
        } else if len >= 8 {
            let (a, b) = (
                (src as *const u64).read_unaligned(),
                (src.add(len - 8) as *const u64).read_unaligned(),
            );
            (dst as *mut u64).write_unaligned(a);
            (dst.add(len - 8) as *mut u64).write_unaligned(b);
        } else if len >= 4 {
            let (a, b) = (
                (src as *const u32).read_unaligned(),
                (src.add(len - 4) as *const u32).read_unaligned(),
            );
            (dst as *mut u32).write_unaligned(a);
            (dst.add(len - 4) as *mut u32).write_unaligned(b);
        } else if len > 0 {
            let (a, m, z) = (*src, *src.add(len / 2), *src.add(len - 1));
            *dst = a;
            *dst.add(len / 2) = m;
            *dst.add(len - 1) = z;
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    // SAFETY: as documented.
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst, len);
    }
}

#[cfg(not(test))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    io::fatal(b"cirka runtime: internal error", 3)
}

// The runtime's own tests use the C library's Unix calls (pipes, sockets,
// epoll, `dup2`): the Windows test build leaves them out (FEAT-0054).
#[cfg(all(test, unix))]
mod tests;

/// The runtime state is single-threaded; every unit test touching it, or
/// opening descriptors (some tests expect the number of a closed
/// descriptor to be the next one opened), takes this lock (BUG-0024).
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Takes [`TEST_LOCK`]. A test that fails while holding it does not make
/// the others fail too: the lock is taken even when poisoned.
#[cfg(test)]
pub(crate) fn test_lock() -> TestGuard {
    let g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let late = core::mem::take(&mut *CALLBACK_FAILURES.lock().unwrap_or_else(|e| e.into_inner()));
    // A callback of an earlier test that failed after its test ended
    // (its guard saw it running and failed that test too).
    assert!(
        late.is_empty(),
        "a callback of an earlier test failed after that test ended: {late:?}"
    );
    TestGuard(g)
}

/// The guard of [`TEST_LOCK`]. When it is dropped at the end of a test
/// that did not fail otherwise, it fails the test if a callback did
/// ([`guard`]), or if a callback is still running: its failure would come
/// after the test, and the next test would report it.
#[cfg(test)]
pub(crate) struct TestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for TestGuard {
    fn drop(&mut self) {
        let failed =
            core::mem::take(&mut *CALLBACK_FAILURES.lock().unwrap_or_else(|e| e.into_inner()));
        if std::thread::panicking() {
            return;
        }
        if !failed.is_empty() {
            panic!("a callback failed: {failed:?}");
        }
        let live = LIVE_CALLBACKS.load(core::sync::atomic::Ordering::Acquire);
        if live != 0 {
            panic!("{live} callback(s) still running at the end of the test");
        }
    }
}

/// The failures of assertions in the tests' callbacks.
#[cfg(test)]
static CALLBACK_FAILURES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// The number of callbacks running in [`guard`].
#[cfg(test)]
static LIVE_CALLBACKS: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// Runs the body of a test's callback, which the runtime calls as an
/// `extern "C"` function: a panic there cannot unwind and would abort the
/// whole test binary. A failed assertion is recorded instead, the running
/// loop (if any) is asked to stop, and the callback returns `t`; the test
/// fails when its [`TestGuard`] is dropped. A body that consumes `t`
/// (`work` and `done` of the loop's tests) does so after its last
/// assertion, so that `t` is still alive when it is returned. Used by
/// Unix-only tests.
#[cfg(all(test, unix))]
pub(crate) fn guard(t: object::Obj, body: impl FnOnce(object::Obj) -> object::Obj) -> object::Obj {
    use core::sync::atomic::Ordering;
    LIVE_CALLBACKS.fetch_add(1, Ordering::AcqRel);
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(t)));
    LIVE_CALLBACKS.fetch_sub(1, Ordering::AcqRel);
    match r {
        Ok(r) => r,
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "a panic".to_string());
            CALLBACK_FAILURES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(msg);
            // SAFETY: this thread's block; a running loop of this thread.
            unsafe {
                let l = (*tls::tls()).cur_loop;
                if !l.is_null() {
                    evloop::cirka_loop_stop(l);
                }
            }
            t
        }
    }
}

/// The precompiled `core` references the Rust personality routine from its
/// unwind tables even with `panic = "abort"`; the runtime never unwinds
/// through Rust frames, so a stub suffices.
#[cfg(not(test))]
#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() {}

/// A fresh zero-filled BYTES object of `len` bytes.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_bytes_new(len: i64) -> object::Obj {
    let len = len.max(0) as usize;
    // SAFETY: fresh allocation large enough for header, length and data.
    unsafe {
        let o = alloc::alloc_zeroed(16 + len.div_ceil(8) * 8) as object::Obj;
        (*o).rc = 1;
        (*o).tag = 0;
        (*o).nptr = 0;
        (*o).kind = object::BYTES;
        *object::word(o, 0) = len;
        o
    }
}

/// A fresh ARRAY of `len` elements all equal to `init` (consumed; it is
/// dup'ed `len - 1` times, or dropped when `len == 0`).
///
/// # Safety
/// `init` must be a live object owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_array_new(len: i64, init: object::Obj) -> object::Obj {
    let len = len.max(0) as usize;
    // SAFETY: fresh allocation; init is live.
    unsafe {
        if len == 0 {
            object::cirka_drop(init);
        } else {
            for _ in 1..len {
                object::cirka_dup(init);
            }
        }
        let o = alloc::cirka_alloc(16 + 8 * len) as object::Obj;
        alloc::advise_huge(o as *mut u8, 16 + 8 * len);
        (*o).rc = 1;
        (*o).tag = 0;
        (*o).nptr = 0;
        (*o).kind = object::ARRAY;
        *object::word(o, 0) = len;
        for i in 0..len {
            *object::word(o, 1 + i) = init as usize;
        }
        o
    }
}

/// `b` itself when it is unique (rc == 1), otherwise a fresh copy; `b` is
/// consumed (dropped when copied). In-place updates of unboxed arrays go
/// through this (FEAT-0123).
///
/// # Safety
/// `b` must be a live BYTES object owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_bytes_unique(b: object::Obj) -> object::Obj {
    // SAFETY: b is a live BYTES object of `len` bytes after its length word;
    // the copy has the same size.
    unsafe {
        if object::rc(b) == 1 {
            return b;
        }
        alloc::stats().array_copies += 1;
        let len = *object::word(b, 0) as i64;
        let o = cirka_bytes_new(len);
        core::ptr::copy_nonoverlapping(
            object::word(b, 1) as *const u8,
            object::word(o, 1) as *mut u8,
            len as usize,
        );
        object::cirka_drop(b);
        o
    }
}

/// `a` itself when it is unique (rc == 1), otherwise a fresh copy whose
/// elements are dup'ed; `a` is consumed (dropped when copied). In-place
/// updates of `Unique (Array e)` go through this (FEAT-0123).
///
/// # Safety
/// `a` must be a live ARRAY owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_array_unique(a: object::Obj) -> object::Obj {
    // SAFETY: a is a live array; the copy is a fresh allocation of the
    // same length.
    unsafe {
        if object::rc(a) == 1 {
            return a;
        }
        alloc::stats().array_copies += 1;
        let len = *object::word(a, 0);
        let o = alloc::cirka_alloc(16 + 8 * len) as object::Obj;
        alloc::advise_huge(o as *mut u8, 16 + 8 * len);
        (*o).rc = 1;
        (*o).tag = 0;
        (*o).nptr = 0;
        (*o).kind = object::ARRAY;
        *object::word(o, 0) = len;
        for i in 0..len {
            let e = *object::word(a, 1 + i) as object::Obj;
            if !e.is_null() {
                object::cirka_dup(e);
            }
            *object::word(o, 1 + i) = e as usize;
        }
        object::cirka_drop(a);
        o
    }
}

/// Dense numeric arrays (`DENSE`, 19-dense-simd.md): the objects and the
/// `cirka_dense_*` entry points, which alone call the kernels.
pub mod dense;
/// The C entries of exported functions (ADR-248): in every flavour.
pub mod export;
/// The C API of a library's runtime (ADR-238): `cirka_rt_init` and
/// `cirka_rt_shutdown`, in the library flavours only (`--cfg cirka_lib`;
/// the reference counting is unit-tested). Declared last, so that the
/// executable's flavours keep their code as it was.
#[cfg(any(cirka_lib, test))]
pub mod library;
