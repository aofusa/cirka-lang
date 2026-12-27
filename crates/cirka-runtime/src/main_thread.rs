//! Calls on the process's first thread (21-gui-input-audio.md §6.1,
//! ADR-387).
//!
//! The runtime runs `main` on a thread made for its big stack, and the
//! first thread of the process only waits (05-runtime.md §7). Some C
//! libraries must be called on the first thread (Cocoa's windows and
//! events on macOS). A [`Queue`] lets other threads hand such calls to a
//! thread that serves it:
//!
//! - A request is a frame on the caller's stack (the function, its
//!   arguments, the result and a done flag), queued by pointer. The
//!   serving thread runs one request at a time with no lock held, then
//!   writes the result and the done flag into that frame under the lock
//!   and wakes the waiters. Each caller waits for its own frame's flag
//!   only, so requests and results never mix.
//! - A call never hangs: it runs in place, on the calling thread, when no
//!   thread serves (the runtime did not start the program, the unit
//!   tests, before the loop starts, or after a unit test stopped it) or
//!   when the caller
//!   is the serving thread itself. The serving flag is set and cleared by
//!   the serving thread under the queue's lock, and a caller checks it and
//!   queues its request under the same lock. Before the flag is cleared,
//!   the loop serves every request already queued.
//!
//! - A request may also copy a string that its function's thread owns
//!   (returned by the function, or in a field of a tagged record that the
//!   function wrote) into the caller's memory, on the same thread and
//!   within the same request ([`Queue::call_cstr`], [`Queue::call_copy`]):
//!   another request run in between could free that string, so the caller
//!   never reads it after the round trip (BUG-0322).
//!
//! The queue is portable and compiled everywhere, so that the unit tests
//! run it on Linux with a thread that plays the first thread. Only on
//! macOS does the start-up make the first thread serve [`FIRST`]
//! (`start.rs`), from before `main`'s thread starts until the process
//! ends: nothing stops it, so calls made during the exit sequence still
//! run on the first thread. Elsewhere nothing serves it, and every call
//! runs in place.

use crate::sync::Mutex;
use crate::sys;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

/// A C function taking up to 4 integer or pointer arguments and returning
/// an integer, a pointer or a `bool` (in the low bits of the result; the
/// upper bits are unspecified).
pub type CFn = unsafe extern "C" fn(u64, u64, u64, u64) -> u64;

/// Calls `f` with `args` on the calling thread: the one place the runtime
/// calls such a function.
///
/// # Safety
/// `f` must be a C function whose parameters are 4 or fewer integers or
/// pointers and whose result is an integer, a pointer or a `bool`, and
/// calling it with `args` on the thread running this must be sound (the
/// pointers valid for what `f` does with them).
unsafe fn invoke(f: CFn, args: [u64; 4]) -> u64 {
    // SAFETY: guaranteed by the caller. Integer and pointer arguments go
    // in the same registers whatever their C width, so a function with
    // fewer or narrower parameters ignores the rest; its result's upper
    // bits are unspecified, and the caller truncates it to the C type.
    unsafe { f(args[0], args[1], args[2], args[3]) }
}

/// What a request does after its function returned, on the same thread
/// and within the same request.
#[derive(Clone, Copy)]
enum Then {
    /// Nothing: the request's result is the function's.
    Return,
    /// Copies the NUL-terminated string that the function returned (null
    /// for none) into `dst` ([`copy_string`]); the request's result is the
    /// number of bytes written, without the NUL.
    CopyResult { dst: *mut u8, cap: u64 },
    /// [`TaggedCopy`]; the request's result is the function's.
    CopyTagged(TaggedCopy),
}

/// The string field of a tagged record that a function writes (an event
/// with a text, valid only for some tags): after the function, the string
/// at `*slot` is copied into `dst` ([`copy_string`]) when `*tag == want`,
/// and the empty string is written otherwise.
///
/// - `tag` points to 4 bytes aligned to 4, and `slot` to 8 bytes aligned
///   to 8 (a pointer); both stay valid until the request ends. A null
///   `tag` or `slot` counts as a tag that does not match.
/// - When `*tag == want` after the function, `*slot` is null or points to
///   a NUL-terminated string.
/// - `dst` has room for `cap` bytes (or is null) and does not overlap the
///   record that the function writes, `*tag`, `*slot` or the string.
/// - The caller makes `*tag` differ from `want` before the call, so that
///   a call that writes no record copies nothing.
#[derive(Clone, Copy)]
pub struct TaggedCopy {
    pub tag: *const u32,
    pub want: u32,
    pub slot: *const *const u8,
    pub dst: *mut u8,
    pub cap: u64,
}

/// Calls `f` with `args`, then does `then`, on the calling thread.
///
/// # Safety
/// As for [`invoke`]; for [`Then::CopyResult`], `f`'s result is null or a
/// NUL-terminated string and `dst` is as in [`copy_string`]; for
/// [`Then::CopyTagged`], the rules of [`TaggedCopy`] hold.
unsafe fn run(f: CFn, args: [u64; 4], then: Then) -> u64 {
    // SAFETY: guaranteed by the caller.
    let r = unsafe { invoke(f, args) };
    match then {
        Then::Return => r,
        // SAFETY: guaranteed by the caller; a pointer result has all 64
        // bits.
        Then::CopyResult { dst, cap } => unsafe { copy_string(r as *const u8, dst, cap) },
        Then::CopyTagged(c) => {
            let src = if c.tag.is_null() || c.slot.is_null() {
                core::ptr::null()
            } else {
                // SAFETY: guaranteed by the caller: `tag` and `slot` are
                // valid and aligned, and `*slot` is a string or null when
                // the tag matches.
                unsafe {
                    if c.tag.read() == c.want {
                        c.slot.read()
                    } else {
                        core::ptr::null()
                    }
                }
            };
            // SAFETY: guaranteed by the caller.
            unsafe { copy_string(src, c.dst, c.cap) };
            r
        }
    }
}

/// Copies the NUL-terminated string at `src` (the empty string when null)
/// into `dst`, which has room for `cap` bytes, and returns the number of
/// bytes written without the NUL. `dst` is always NUL-terminated; a null
/// `dst` or a `cap` of 0 writes nothing and gives 0.
///
/// A string longer than `cap - 1` bytes is cut at `cap - 1`, or before
/// the UTF-8 character that the cut would split ([`cut_at`]). The copy
/// reads at most `cap` bytes of `src` (never the whole string, which can
/// be long).
///
/// # Safety
/// `src` is null or points to a NUL-terminated string; `dst` is null or
/// valid for writing `cap` bytes.
unsafe fn copy_string(src: *const u8, dst: *mut u8, cap: u64) -> u64 {
    if dst.is_null() || cap == 0 {
        return 0;
    }
    let max = usize::try_from(cap - 1).unwrap_or(usize::MAX);
    let mut n = 0;
    if !src.is_null() {
        // SAFETY: the scan stops at the string's NUL and reads at most
        // `cap` bytes (`src[0..=max]`); `dst` has room for `n <= max`
        // bytes. `copy` allows an overlap, which the callers rule out.
        unsafe {
            while n < max && *src.add(n) != 0 {
                n += 1;
            }
            if n == max && *src.add(n) != 0 {
                n = cut_at(src, n);
            }
            core::ptr::copy(src, dst, n);
        }
    }
    // SAFETY: `n <= cap - 1`, so the NUL is within `dst`'s `cap` bytes.
    unsafe { *dst.add(n) = 0 };
    n as u64
}

/// Whether `b` is a UTF-8 continuation byte (`10xxxxxx`).
fn is_continuation(b: u8) -> bool {
    b & 0xc0 == 0x80
}

/// The length of the UTF-8 sequence that starts with `b0` and `b1`, when
/// the two are a well-formed start (Unicode's table 3-7: no overlong
/// form, no surrogate, nothing above U+10FFFF); `None` otherwise.
fn sequence_len(b0: u8, b1: u8) -> Option<usize> {
    let (len, lo, hi) = match b0 {
        0xc2..=0xdf => (2, 0x80, 0xbf),
        0xe0 => (3, 0xa0, 0xbf),
        0xe1..=0xec | 0xee..=0xef => (3, 0x80, 0xbf),
        0xed => (3, 0x80, 0x9f),
        0xf0 => (4, 0x90, 0xbf),
        0xf1..=0xf3 => (4, 0x80, 0xbf),
        0xf4 => (4, 0x80, 0x8f),
        _ => return None,
    };
    (lo..=hi).contains(&b1).then_some(len)
}

/// Where to cut a string that goes on past its first `n` bytes: before
/// the character that byte `n` continues, when the bytes from that
/// character's start through byte `n` are a well-formed start of one
/// UTF-8 sequence that byte `n` belongs to; at `n` otherwise (byte `n`
/// starts a character, or the input is not valid UTF-8 there). Reads only
/// `s[n - 3..=n]`.
///
/// # Safety
/// `s` is valid for reading `n + 1` bytes.
unsafe fn cut_at(s: *const u8, n: usize) -> usize {
    // SAFETY: guaranteed by the caller for every index up to `n`, the
    // only ones read.
    let at = |i: usize| unsafe { *s.add(i) };
    if !is_continuation(at(n)) {
        return n;
    }
    // The character's start: the nearest byte before `n` that is not a
    // continuation byte, at most 3 back (a sequence has at most 4 bytes).
    let mut i = n;
    loop {
        if i == 0 || n - i == 3 {
            return n;
        }
        i -= 1;
        if !is_continuation(at(i)) {
            break;
        }
    }
    // The bytes after the start through `n` are continuation bytes (the
    // search went past them); the second is checked against the first.
    match sequence_len(at(i), at(i + 1)) {
        Some(len) if i + len > n => i,
        _ => n,
    }
}

/// The identity of the calling thread: the address of its runtime block,
/// unique among the running threads (05-runtime.md §9.5).
fn thread_token() -> usize {
    crate::tls::tls() as usize
}

/// A request: a frame on the caller's stack, queued by pointer. Written
/// by the caller before it is queued, and then only under the queue's
/// lock (`result`, `done`, `next`).
struct Request {
    f: CFn,
    args: [u64; 4],
    then: Then,
    result: u64,
    done: bool,
    next: *mut Request,
}

/// The state behind the lock.
struct State {
    /// The queued requests, oldest first (null when empty).
    head: *mut Request,
    tail: *mut Request,
    /// The serving thread's [`thread_token`] (0 when none).
    server: usize,
    /// Set by [`Queue::stop`] and never cleared: the loop ends once the
    /// queue is empty, and a thread that has not started serving yet
    /// never does.
    stop: bool,
}

/// A queue of calls for one serving thread.
pub struct Queue {
    lock: Mutex,
    /// Signalled when a request is queued or a stop is asked: the serving
    /// thread waits on it.
    work: UnsafeCell<sys::pthread_cond_t>,
    /// Broadcast when a request is done: the callers wait on it.
    done: UnsafeCell<sys::pthread_cond_t>,
    state: UnsafeCell<State>,
    /// Whether a thread serves the queue. Set and cleared only under the
    /// lock; read without it only to call in place at once when no thread
    /// serves (a caller that sees it set checks it again under the lock).
    serving: AtomicBool,
}

// SAFETY: `state` and the condition variables are touched only under the
// lock; the requests it points to stay alive until their done flag is set
// under the lock.
unsafe impl Sync for Queue {}
// SAFETY: as above; the raw pointers are only followed under the lock.
unsafe impl Send for Queue {}

/// The queue the process's first thread serves on macOS (`start.rs`).
pub static FIRST: Queue = Queue::new();

impl Queue {
    pub const fn new() -> Queue {
        Queue {
            lock: Mutex::new(),
            work: UnsafeCell::new(sys::pthread_cond_t::INIT),
            done: UnsafeCell::new(sys::pthread_cond_t::INIT),
            state: UnsafeCell::new(State {
                head: core::ptr::null_mut(),
                tail: core::ptr::null_mut(),
                server: 0,
                stop: false,
            }),
            serving: AtomicBool::new(false),
        }
    }

    /// The state; exclusive while the lock is held (callers keep one such
    /// reference at a time).
    ///
    /// # Safety
    /// The calling thread holds the lock.
    #[allow(clippy::mut_from_ref)]
    unsafe fn state(&self) -> &mut State {
        // SAFETY: guaranteed by the caller.
        unsafe { &mut *self.state.get() }
    }

    /// Whether a thread serves the queue now.
    pub fn is_serving(&self) -> bool {
        self.serving.load(Ordering::Acquire)
    }

    /// Calls `f` with `args` on the serving thread, waits for it to end
    /// and returns its result; in place when no thread serves or the
    /// caller is the serving thread.
    ///
    /// # Safety
    /// As for [`invoke`], on the serving thread or the calling thread.
    pub unsafe fn call(&self, f: CFn, args: [u64; 4]) -> u64 {
        // SAFETY: guaranteed by the caller.
        unsafe { self.request(f, args, Then::Return) }
    }

    /// As [`Queue::call`] for a function without arguments that returns a
    /// string (or null) which its thread owns: copies the string into
    /// `dst` on that thread, within the same request ([`copy_string`]:
    /// always NUL-terminated, cut at `cap - 1` bytes before a UTF-8
    /// character it would split, null as the empty string), and returns
    /// the number of bytes written without the NUL.
    ///
    /// # Safety
    /// As for [`invoke`]; `f`'s result is null or a NUL-terminated string
    /// valid until `f`'s thread makes another call; `dst` is null or valid
    /// for writing `cap` bytes and does not overlap the string.
    pub unsafe fn call_cstr(&self, f: CFn, dst: *mut u8, cap: u64) -> u64 {
        // SAFETY: guaranteed by the caller.
        unsafe { self.request(f, [0; 4], Then::CopyResult { dst, cap }) }
    }

    /// As [`Queue::call`], then copies the string field of the tagged
    /// record that `f` wrote, on the same thread within the same request
    /// ([`TaggedCopy`]). Returns `f`'s result.
    ///
    /// # Safety
    /// As for [`invoke`], and the rules of [`TaggedCopy`] hold.
    pub unsafe fn call_copy(&self, f: CFn, args: [u64; 4], copy: TaggedCopy) -> u64 {
        // SAFETY: guaranteed by the caller.
        unsafe { self.request(f, args, Then::CopyTagged(copy)) }
    }

    /// The one implementation of the calls: runs `f` with `args`, then
    /// `then` ([`run`]), on the serving thread, or in place when no thread
    /// serves or the caller is the serving thread.
    ///
    /// # Safety
    /// As for [`run`], on the serving thread or the calling thread.
    unsafe fn request(&self, f: CFn, args: [u64; 4], then: Then) -> u64 {
        if !self.is_serving() {
            // SAFETY: guaranteed by the caller.
            return unsafe { run(f, args, then) };
        }
        let mut req = Request {
            f,
            args,
            then,
            result: 0,
            done: false,
            next: core::ptr::null_mut(),
        };
        let r = &raw mut req;
        let g = self.lock.lock();
        // SAFETY: the lock is held.
        let st = unsafe { self.state() };
        if !self.serving.load(Ordering::Relaxed) || st.server == thread_token() {
            drop(g);
            // SAFETY: guaranteed by the caller.
            return unsafe { run(f, args, then) };
        }
        // SAFETY: the lock is held; `req` outlives its stay in the queue,
        // as this waits for its done flag, which the serving thread sets
        // after it took the request out (and never touches it again).
        unsafe {
            if st.tail.is_null() {
                st.head = r;
            } else {
                (*st.tail).next = r;
            }
            st.tail = r;
            sys::pthread_cond_signal(self.work.get());
            // The serving thread sets `done` through the queued pointer,
            // under the lock that `pthread_cond_wait` releases and takes
            // again, so the flag is read afresh on each round.
            loop {
                if (*r).done {
                    break;
                }
                sys::pthread_cond_wait(self.done.get(), self.lock.raw());
            }
            let result = (*r).result;
            drop(g);
            result
        }
    }

    /// Makes the calling thread the serving thread, unless a stop was
    /// asked: calls from other threads queue from now on. Lets a thread
    /// start serving before it enters [`Queue::serve`] (before it starts
    /// the threads that call).
    pub fn begin(&self) {
        let _g = self.lock.lock();
        // SAFETY: the lock is held.
        let st = unsafe { self.state() };
        if !st.stop && !self.serving.load(Ordering::Relaxed) {
            st.server = thread_token();
            self.serving.store(true, Ordering::Release);
        }
    }

    /// Serves the queue on the calling thread until a stop is asked
    /// ([`Queue::stop`]), then serves the requests still queued, clears the
    /// serving flag and returns. Returns at once if a stop was asked
    /// before this thread started serving. Waits on the condition
    /// variable with the thread's signal mask unchanged.
    pub fn serve(&self) {
        let me = thread_token();
        let mut g = self.lock.lock();
        // SAFETY: the lock is held whenever the state is touched; it is
        // released only around the call of a request.
        unsafe {
            if !self.serving.load(Ordering::Relaxed) {
                if self.state().stop {
                    return;
                }
                self.state().server = me;
                self.serving.store(true, Ordering::Release);
            } else if self.state().server != me {
                // Another thread serves the queue: nothing to do here.
                return;
            }
            loop {
                let st = self.state();
                let r = st.head;
                if !r.is_null() {
                    st.head = (*r).next;
                    if st.head.is_null() {
                        st.tail = core::ptr::null_mut();
                    }
                    let (f, args, then) = ((*r).f, (*r).args, (*r).then);
                    drop(g);
                    // The copy of `then` runs here too, before the next
                    // request: the string it copies is still alive.
                    let result = run(f, args, then);
                    g = self.lock.lock();
                    // The caller waits for the flag under the lock: its
                    // frame is alive until then, and not touched after.
                    (*r).result = result;
                    (*r).done = true;
                    sys::pthread_cond_broadcast(self.done.get());
                } else if st.stop {
                    break;
                } else {
                    sys::pthread_cond_wait(self.work.get(), self.lock.raw());
                }
            }
            let st = self.state();
            st.server = 0;
            self.serving.store(false, Ordering::Release);
        }
        drop(g);
    }

    /// Asks the serving thread to stop once the queue is empty (for good:
    /// a thread that has not started serving yet never does). Only the
    /// unit tests stop a queue: the first thread serves [`FIRST`] until the
    /// process ends (`start.rs`).
    pub fn stop(&self) {
        let _g = self.lock.lock();
        // SAFETY: the lock is held.
        unsafe {
            self.state().stop = true;
            sys::pthread_cond_signal(self.work.get());
        }
    }
}

impl Default for Queue {
    fn default() -> Queue {
        Queue::new()
    }
}

/// Calls the C function `f` with `a0` to `a3` on the process's first
/// thread, waits for it to end and returns its result
/// (21-gui-input-audio.md §6.1). For C libraries that must be called on
/// the first thread (Cocoa's windows and events on macOS).
///
/// - On macOS, when the runtime started the program, the first thread
///   serves the calls from before `main`'s thread starts until the
///   process ends, including the exit sequence ([`FIRST`], `start.rs`).
/// - Everywhere else (Linux, Windows, a library's outputs whose `main` is
///   the host's, the unit tests), and when the first thread itself calls,
///   `f` runs in place on the calling thread: the call never hangs.
///
/// `f` takes up to 4 integer or pointer arguments (no floating-point
/// arguments, no structures); unused arguments are ignored. Its result is
/// an integer, a pointer or a `bool`. **The upper bits of the result are
/// unspecified**: the caller truncates it to the width of `f`'s C result
/// type (the low 8 bits of a `bool`, the low 32 bits of an `int`).
///
/// # Safety
/// `f` must be a C function of that shape, and calling it with these
/// arguments on the first thread (or on the calling thread) must be sound.
/// A null `f` ends the program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_main_thread_call(
    f: Option<CFn>,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
) -> u64 {
    let Some(f) = f else {
        crate::io::fatal(b"cirka: cirka_main_thread_call: null function", 2)
    };
    // SAFETY: guaranteed by the caller.
    unsafe { FIRST.call(f, [a0, a1, a2, a3]) }
}

/// Calls the C function `f`, which takes no arguments and returns a
/// string, as [`cirka_main_thread_call`] does (on the first thread when it
/// serves, in place otherwise; never hangs), and copies that string into
/// `dst` within the same request, on the same thread: a string that the
/// first thread owns (its last error text) may be freed by the next
/// request, so it is never read after the round trip (BUG-0322,
/// 21-gui-input-audio.md §6.1). Returns the number of bytes written,
/// without the NUL.
///
/// The copy: `dst` is always NUL-terminated; a null string gives the empty
/// string; a string longer than `cap - 1` bytes is cut at `cap - 1`, moved
/// back to the start of a well-formed UTF-8 character that the cut would
/// split (input that is not valid UTF-8 there is cut as it is); at most
/// `cap` bytes of the string are read. A null `dst` or a `cap` of 0 writes
/// nothing and gives 0.
///
/// # Safety
/// `f` is a C function without parameters whose result is null or a
/// NUL-terminated string valid until its thread makes another call, and
/// calling it on the first thread (or on the calling thread) is sound.
/// `dst` is null or valid for writing `cap` bytes, and does not overlap
/// the string. A null `f` ends the program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_main_thread_call_cstr(
    f: Option<CFn>,
    dst: *mut u8,
    cap: u64,
) -> u64 {
    let Some(f) = f else {
        crate::io::fatal(b"cirka: cirka_main_thread_call_cstr: null function", 2)
    };
    // SAFETY: guaranteed by the caller.
    unsafe { FIRST.call_cstr(f, dst, cap) }
}

/// Calls `f(a0, a1, a2, a3)` as [`cirka_main_thread_call`] does, then,
/// within the same request on the same thread, copies the string at
/// `*slot` into `dst` when `*tag == want`, and writes the empty string
/// otherwise (the copy rules of [`cirka_main_thread_call_cstr`]). For a
/// tagged record that `f` writes whose string field is valid only for some
/// tags and only until the thread's next call (the text of an event).
/// Returns `f`'s result (upper bits unspecified, as for
/// [`cirka_main_thread_call`]).
///
/// The caller makes `*tag` differ from `want` before the call, so that a
/// call that writes no record copies nothing.
///
/// # Safety
/// `f` and its arguments are as for [`cirka_main_thread_call`]. `tag`
/// points to 4 bytes aligned to 4 and `slot` to 8 bytes aligned to 8, both
/// valid until the call returns (a null one counts as a tag that does not
/// match); when `*tag == want` after `f`, `*slot` is null or a
/// NUL-terminated string. `dst` is null or valid for writing `cap` bytes,
/// and does not overlap the record that `f` writes, `*tag`, `*slot` or the
/// string. A null `f` ends the program.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_main_thread_call_copy(
    f: Option<CFn>,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    tag: *const u32,
    want: u32,
    slot: *const *const u8,
    dst: *mut u8,
    cap: u64,
) -> u64 {
    let Some(f) = f else {
        crate::io::fatal(b"cirka: cirka_main_thread_call_copy: null function", 2)
    };
    let copy = TaggedCopy {
        tag,
        want,
        slot,
        dst,
        cap,
    };
    // SAFETY: guaranteed by the caller.
    unsafe { FIRST.call_copy(f, [a0, a1, a2, a3], copy) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::AtomicU64;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    /// How long a test waits for anything before it fails.
    const TIMEOUT: Duration = Duration::from_secs(60);

    /// A number for each thread, for comparing where a function ran.
    fn thread_no() -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        std::thread_local!(static NO: u64 = NEXT.fetch_add(1, Ordering::Relaxed));
        NO.with(|n| *n)
    }

    /// Runs `f` on a new thread and returns its result, failing the test
    /// when it takes longer than [`TIMEOUT`] (instead of hanging).
    fn within<T: Send + 'static>(what: &str, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        match rx.recv_timeout(TIMEOUT) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("{what}: no result within {TIMEOUT:?}"),
            Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{what}: failed"),
        }
    }

    /// A thread playing the first thread: it begins serving `q`, says so,
    /// then serves until a stop. Returns its thread number and the join
    /// handle.
    fn start_server(q: &Arc<Queue>) -> (u64, std::thread::JoinHandle<()>) {
        let (tx, rx) = mpsc::channel();
        let q2 = Arc::clone(q);
        let h = std::thread::spawn(move || {
            q2.begin();
            tx.send(thread_no()).unwrap();
            q2.serve();
        });
        let no = rx.recv_timeout(TIMEOUT).expect("the server did not start");
        assert!(q.is_serving());
        (no, h)
    }

    /// Stops the server and waits for its end.
    fn stop_server(q: &Arc<Queue>, h: std::thread::JoinHandle<()>) {
        q.stop();
        within("stopping the server", move || h.join().unwrap());
        assert!(!q.is_serving());
    }

    /// The thread number it runs on.
    unsafe extern "C" fn where_am_i(_: u64, _: u64, _: u64, _: u64) -> u64 {
        thread_no()
    }

    /// Writes the thread number it runs on to `*a2` and returns its first
    /// two arguments packed.
    unsafe extern "C" fn pack(a0: u64, a1: u64, a2: u64, _: u64) -> u64 {
        // SAFETY: the tests pass a pointer to their own slot.
        unsafe { *(a2 as *mut u64) = thread_no() };
        (a0 << 32) | a1
    }

    #[test]
    fn a_call_from_another_thread_runs_on_the_serving_thread() {
        let q = Arc::new(Queue::new());
        let (server, h) = start_server(&q);
        let q2 = Arc::clone(&q);
        let (caller, ran) = within("the call", move || {
            // SAFETY: `where_am_i` takes and returns integers.
            (thread_no(), unsafe { q2.call(where_am_i, [0; 4]) })
        });
        assert_eq!(ran, server);
        assert_ne!(caller, server);
        stop_server(&q, h);
    }

    #[test]
    fn concurrent_calls_get_their_own_results() {
        const N: u64 = 8;
        const M: u64 = 200;
        let q = Arc::new(Queue::new());
        let (server, h) = start_server(&q);
        let callers: Vec<_> = (0..N)
            .map(|t| {
                let q = Arc::clone(&q);
                std::thread::spawn(move || {
                    for i in 0..M {
                        let mut ran = 0u64;
                        let p: *mut u64 = &raw mut ran;
                        let p = p as u64;
                        // SAFETY: `pack` writes the slot `p`, alive here.
                        let r = unsafe { q.call(pack, [t, i, p, 0]) };
                        assert_eq!(r, (t << 32) | i, "thread {t}, call {i}");
                        assert_eq!(ran, server, "thread {t}, call {i}");
                    }
                })
            })
            .collect();
        within("the callers", move || {
            for c in callers {
                c.join().unwrap();
            }
        });
        stop_server(&q, h);
    }

    #[test]
    fn a_call_when_nothing_serves_runs_in_place() {
        let q = Arc::new(Queue::new());
        let q2 = Arc::clone(&q);
        let (caller, ran) = within("the call", move || {
            // SAFETY: as above.
            (thread_no(), unsafe { q2.call(where_am_i, [0; 4]) })
        });
        assert_eq!(ran, caller);
        // After the loop ended, too.
        let (_, h) = start_server(&q);
        stop_server(&q, h);
        let q2 = Arc::clone(&q);
        let (caller, ran) = within("the call after the end", move || {
            // SAFETY: as above.
            (thread_no(), unsafe { q2.call(where_am_i, [0; 4]) })
        });
        assert_eq!(ran, caller);
        // A stop before a thread serves: it never does.
        let q = Arc::new(Queue::new());
        q.stop();
        let q2 = Arc::clone(&q);
        within("serving after a stop", move || {
            q2.begin();
            q2.serve();
        });
        assert!(!q.is_serving());
    }

    /// Calls `where_am_i` through the queue `*a0` (from the serving
    /// thread) and returns where it ran.
    unsafe extern "C" fn call_again(a0: u64, _: u64, _: u64, _: u64) -> u64 {
        // SAFETY: the test passes a pointer to its live queue.
        unsafe { (*(a0 as *const Queue)).call(where_am_i, [0; 4]) }
    }

    #[test]
    fn a_call_from_the_serving_thread_runs_in_place() {
        let q = Arc::new(Queue::new());
        let (server, h) = start_server(&q);
        let q2 = Arc::clone(&q);
        let ran = within("the nested call", move || {
            let p = Arc::as_ptr(&q2) as u64;
            // SAFETY: `call_again` gets the queue, alive meanwhile.
            unsafe { q2.call(call_again, [p, 0, 0, 0]) }
        });
        assert_eq!(ran, server);
        stop_server(&q, h);
    }

    #[test]
    fn requests_queued_while_stopping_are_all_served() {
        const N: u64 = 8;
        const M: u64 = 500;
        let mut served_rounds = Vec::new();
        for round in 0..20 {
            let q = Arc::new(Queue::new());
            let (server, h) = start_server(&q);
            let served = Arc::new(AtomicU64::new(0));
            served_rounds.push(Arc::clone(&served));
            let callers: Vec<_> = (0..N)
                .map(|t| {
                    let q = Arc::clone(&q);
                    let served = Arc::clone(&served);
                    std::thread::spawn(move || {
                        for i in 0..M {
                            let mut ran = 0u64;
                            let p: *mut u64 = &raw mut ran;
                            let p = p as u64;
                            // SAFETY: as above.
                            let r = unsafe { q.call(pack, [t, i, p, 0]) };
                            assert_eq!(r, (t << 32) | i, "round {round}");
                            if ran == server {
                                served.fetch_add(1, Ordering::Relaxed);
                            } else {
                                assert_eq!(ran, thread_no(), "round {round}");
                            }
                        }
                    })
                })
                .collect();
            // Stop while the callers queue (later rounds sooner).
            std::thread::sleep(Duration::from_micros(50 * (20 - round)));
            q.stop();
            within("the callers while stopping", move || {
                for c in callers {
                    c.join().unwrap();
                }
            });
            within("the server's end", move || h.join().unwrap());
            assert!(!q.is_serving());
            assert!(served.load(Ordering::Relaxed) <= N * M);
        }
        // Requests did go through the serving thread, not all in place.
        let total: u64 = served_rounds
            .iter()
            .map(|s| s.load(Ordering::Relaxed))
            .sum();
        assert_ne!(total, 0, "no call went through the serving thread");
    }

    /// Returns a full 64-bit value: the low 56 bits made from its
    /// arguments, the top 8 the number of the thread it runs on.
    unsafe extern "C" fn mix(a0: u64, a1: u64, a2: u64, a3: u64) -> u64 {
        let low =
            (a0 ^ a1.rotate_left(16) ^ a2.rotate_left(32) ^ a3.rotate_left(48)) & !(0xff << 56);
        low | (thread_no() << 56)
    }

    #[test]
    fn main_thread_call_runs_in_place_with_the_full_result() {
        // Nothing serves the first thread's queue in the unit tests (on
        // Linux and Windows, nothing ever does): the call runs here.
        assert!(!FIRST.is_serving());
        let (caller, ran) = within("the call", || {
            // SAFETY: `where_am_i` takes and returns integers.
            (thread_no(), unsafe {
                cirka_main_thread_call(Some(where_am_i), 0, 0, 0, 0)
            })
        });
        assert_eq!(ran, caller);
        let args = [
            0x0123_4567_89ab_cdef,
            0xfedc_ba98_7654_3210,
            u64::MAX,
            0x8000_0000_0000_0001,
        ];
        let (caller, r) = within("the call with arguments", move || {
            // SAFETY: `mix` takes and returns integers.
            (thread_no(), unsafe {
                cirka_main_thread_call(Some(mix), args[0], args[1], args[2], args[3])
            })
        });
        // SAFETY: as above.
        let want = unsafe { mix(args[0], args[1], args[2], args[3]) } & !(0xff << 56);
        assert_eq!(r & !(0xff << 56), want);
        assert_eq!(r >> 56, caller & 0xff);
    }

    /// Stands for a C function returning `bool` (true): the ABI returns it
    /// in the low 8 bits of the register and leaves the upper bits
    /// unspecified, here made non-zero. (Calling a Rust function declared
    /// with a `bool` result through a `u64` pointer would be undefined
    /// behaviour in Rust, so the test writes the register's bits itself.)
    unsafe extern "C" fn c_bool_true(_: u64, _: u64, _: u64, _: u64) -> u64 {
        0x5a5a_5a5a_5a5a_5a01
    }

    /// As [`c_bool_true`], for false.
    unsafe extern "C" fn c_bool_false(_: u64, _: u64, _: u64, _: u64) -> u64 {
        0xa5a5_a5a5_a5a5_a500
    }

    #[test]
    fn main_thread_call_results_are_truncated_by_the_caller() {
        // SAFETY: both take and return integers.
        let (t, f) = unsafe {
            (
                cirka_main_thread_call(Some(c_bool_true), 0, 0, 0, 0),
                cirka_main_thread_call(Some(c_bool_false), 0, 0, 0, 0),
            )
        };
        // The upper bits come back as they were: only the low 8 bits are
        // the `bool`.
        assert_ne!(t >> 8, 0);
        assert_ne!(f, 0);
        assert_eq!(t as u8, 1);
        assert_eq!(f as u8, 0);
    }

    // ---- the copies within a request (BUG-0322) ----

    /// A heap string that only the serving thread touches, as a C library's
    /// last error text or an event's text may be. It is
    /// allocated and freed with the system allocator (`malloc` and `free`),
    /// which ThreadSanitizer watches.
    struct Owned(UnsafeCell<(*mut u8, usize)>);

    // SAFETY: only the functions below touch it, and the tests run them on
    // one serving thread.
    unsafe impl Sync for Owned {}

    impl Owned {
        const fn new() -> Owned {
            Owned(UnsafeCell::new((core::ptr::null_mut(), 0)))
        }
    }

    /// The two strings that an [`Owned`] holds in turn: different sizes, so
    /// that each replacement frees a block and takes another.
    const SHORT: &[u8] = b"a short sentence.";
    const LONG: &[u8] = b"a much longer sentence, long enough to need another block of \
        memory than the short one, so that a copy made after the free reads freed \
        memory or a mix of the two.";

    /// The room the race tests copy into: more than [`LONG`] needs.
    const ROOM: usize = 256;

    /// Frees the string of the [`Owned`] at `a0` (overwritten first, so that
    /// a late read sees a mix) and allocates the other sentence.
    unsafe extern "C" fn owned_replace(a0: u64, _: u64, _: u64, _: u64) -> u64 {
        // SAFETY: the tests pass a live `Owned`, touched only on this
        // thread; the block is freed with the layout it was allocated with.
        unsafe {
            let o = (*(a0 as *const Owned)).0.get();
            let (_, size) = *o;
            let next = if size == SHORT.len() + 1 { LONG } else { SHORT };
            owned_free(a0, 0, 0, 0);
            let layout = Layout::from_size_align(next.len() + 1, 1).unwrap();
            let q = System.alloc(layout);
            if q.is_null() {
                std::process::abort();
            }
            core::ptr::copy_nonoverlapping(next.as_ptr(), q, next.len());
            *q.add(next.len()) = 0;
            *o = (q, next.len() + 1);
        }
        0
    }

    /// Frees the string of the [`Owned`] at `a0`, if any.
    unsafe extern "C" fn owned_free(a0: u64, _: u64, _: u64, _: u64) -> u64 {
        // SAFETY: as for `owned_replace`.
        unsafe {
            let o = (*(a0 as *const Owned)).0.get();
            let (p, size) = *o;
            if !p.is_null() {
                core::ptr::write_bytes(p, b'#', size - 1);
                System.dealloc(p, Layout::from_size_align(size, 1).unwrap());
            }
            *o = (core::ptr::null_mut(), 0);
        }
        0
    }

    /// The string of the race test of `call_cstr` (only that test uses it).
    static CSTR_TEXT: Owned = Owned::new();

    /// The string of [`CSTR_TEXT`] (null before the first replacement).
    unsafe extern "C" fn cstr_text(_: u64, _: u64, _: u64, _: u64) -> u64 {
        // SAFETY: read on the serving thread, the only one touching it.
        unsafe { (*CSTR_TEXT.0.get()).0 as u64 }
    }

    /// Checks a copy of the race tests: exactly one of the two sentences.
    fn check_sentence(buf: &[u8], n: usize, what: &str) {
        let got = &buf[..n];
        assert!(
            got == SHORT || got == LONG,
            "{what}: {:?}",
            String::from_utf8_lossy(got)
        );
        assert_eq!(buf[n], 0, "{what}: no NUL");
    }

    /// The regression test for BUG-0322: a string that the serving thread
    /// owns is copied there, within the request that got it. One thread
    /// copies the string through the queue while another frees it and
    /// allocates the other sentence through the queue, alternating many
    /// times. Every copy is exactly one sentence; a copy made on the
    /// calling thread after the round trip would read freed memory or a
    /// mix, and ThreadSanitizer would report it.
    #[test]
    fn a_copied_string_is_copied_within_its_request() {
        const M: usize = 2000;
        let q = Arc::new(Queue::new());
        let (_, h) = start_server(&q);
        let owned = &CSTR_TEXT as *const Owned as u64;
        // SAFETY: `owned_replace` gets the live `CSTR_TEXT`.
        unsafe { q.call(owned_replace, [owned, 0, 0, 0]) };
        let q1 = Arc::clone(&q);
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; ROOM];
            for i in 0..M {
                // SAFETY: `cstr_text` returns a string owned by the
                // serving thread; `buf` has `ROOM` bytes.
                let n = unsafe { q1.call_cstr(cstr_text, buf.as_mut_ptr(), ROOM as u64) };
                check_sentence(&buf, n as usize, &format!("copy {i}"));
            }
        });
        let q2 = Arc::clone(&q);
        let writer = std::thread::spawn(move || {
            for _ in 0..M {
                // SAFETY: as above.
                unsafe { q2.call(owned_replace, [owned, 0, 0, 0]) };
            }
        });
        within("the copies and the replacements", move || {
            reader.join().unwrap();
            writer.join().unwrap();
        });
        // SAFETY: as above.
        unsafe { q.call(owned_free, [owned, 0, 0, 0]) };
        stop_server(&q, h);
    }

    /// The tag of a record with a text.
    const WANT: u32 = 771;

    /// A tagged record with a string field valid only for [`WANT`], as an
    /// event: the tag in 4 bytes aligned to 4, the text pointer in 8 bytes
    /// aligned to 8.
    #[repr(C)]
    struct Record {
        tag: u32,
        text: *const u8,
    }

    impl Record {
        fn new() -> Record {
            Record {
                tag: 0,
                text: core::ptr::null(),
            }
        }
    }

    /// The copy of the text of the record at `rec` into `dst`: every
    /// pointer comes from `rec`, which the called function writes through.
    fn copy_of(rec: *mut Record, dst: *mut u8, cap: usize) -> TaggedCopy {
        // SAFETY: only the fields' addresses are taken; the tests pass a
        // live record.
        let (tag, slot) = unsafe { (&raw const (*rec).tag, &raw const (*rec).text) };
        TaggedCopy {
            tag,
            want: WANT,
            slot,
            dst,
            cap: cap as u64,
        }
    }

    /// Writes the record at `a0` as a poll writes an event: the tag
    /// [`WANT`] and the string of the [`Owned`] at `a1`. Returns 1.
    unsafe extern "C" fn fill(a0: u64, a1: u64, _: u64, _: u64) -> u64 {
        // SAFETY: the tests pass their live record and `Owned`, the latter
        // touched only on this thread.
        unsafe {
            let r = a0 as *mut Record;
            (*r).tag = WANT;
            (*r).text = (*(*(a1 as *const Owned)).0.get()).0;
        }
        1
    }

    /// As [`a_copied_string_is_copied_within_its_request`], for the string
    /// field of a tagged record (BUG-0322).
    #[test]
    fn a_tagged_string_is_copied_within_its_request() {
        const M: usize = 2000;
        let q = Arc::new(Queue::new());
        let (_, h) = start_server(&q);
        // A box, not an `Arc`: `Owned` is not `Send`, and other threads only
        // get its address (clippy's `arc_with_non_send_sync`, CI run
        // 52150014118).
        let owned = Box::new(Owned::new());
        let o = (&raw const *owned) as u64;
        // SAFETY: `owned_replace` gets the live `Owned`.
        unsafe { q.call(owned_replace, [o, 0, 0, 0]) };
        let q1 = Arc::clone(&q);
        let reader = std::thread::spawn(move || {
            let mut buf = [0u8; ROOM];
            let mut rec = Record::new();
            for i in 0..M {
                rec.tag = 0;
                let r: *mut Record = &raw mut rec;
                let copy = copy_of(r, buf.as_mut_ptr(), ROOM);
                // SAFETY: `fill` writes the live `rec`; the tag and slot
                // are its fields and `buf` has `ROOM` bytes apart from it.
                let got = unsafe { q1.call_copy(fill, [r as u64, o, 0, 0], copy) };
                assert_eq!(got, 1, "copy {i}");
                let n = buf.iter().position(|&b| b == 0).unwrap();
                check_sentence(&buf, n, &format!("copy {i}"));
            }
        });
        let q2 = Arc::clone(&q);
        let writer = std::thread::spawn(move || {
            for _ in 0..M {
                // SAFETY: as above.
                unsafe { q2.call(owned_replace, [o, 0, 0, 0]) };
            }
        });
        within("the copies and the replacements", move || {
            reader.join().unwrap();
            writer.join().unwrap();
        });
        // SAFETY: as above.
        unsafe { q.call(owned_free, [o, 0, 0, 0]) };
        stop_server(&q, h);
        drop(owned);
    }

    /// The string of the copy-rule test of `call_cstr` (only that test
    /// uses it, on one thread).
    struct Case(UnsafeCell<*const u8>);

    // SAFETY: only `copy_rules` touches it, on one thread.
    unsafe impl Sync for Case {}

    static CASE: Case = Case(UnsafeCell::new(core::ptr::null()));

    /// The string of [`CASE`].
    unsafe extern "C" fn case_text(_: u64, _: u64, _: u64, _: u64) -> u64 {
        // SAFETY: see `Case`.
        unsafe { *CASE.0.get() as u64 }
    }

    /// Writes the record at `a0`: the tag `a2` and the string `a1`.
    /// Returns `a2`.
    unsafe extern "C" fn put(a0: u64, a1: u64, a2: u64, _: u64) -> u64 {
        // SAFETY: the tests pass their live record.
        unsafe {
            let r = a0 as *mut Record;
            (*r).tag = a2 as u32;
            (*r).text = a1 as *const u8;
        }
        a2
    }

    /// The byte a copy must never write: past `cap`, and anywhere when it
    /// writes nothing.
    const GUARD: u8 = 0xee;

    /// What a copy wrote into `dst`: the bytes before its NUL, or `None`
    /// when it wrote nothing. Checks that nothing past `cap` was written.
    fn written(dst: &[u8], cap: usize) -> Option<Vec<u8>> {
        assert!(dst[cap..].iter().all(|&b| b == GUARD), "written past cap");
        let nul = dst[..cap].iter().position(|&b| b == 0)?;
        assert!(dst[nul + 1..cap].iter().all(|&b| b == GUARD));
        Some(dst[..nul].to_vec())
    }

    /// Copies `s` (null when `None`) into `cap` bytes through both entries
    /// of a queue that nothing serves, with the record's tag `tag`; checks
    /// that they agree and that `call_cstr` returns the length it wrote.
    /// `None` when nothing was written.
    fn copied(s: Option<&[u8]>, tag: u32, cap: usize) -> Option<Vec<u8>> {
        let q = Queue::new();
        let src = s.map(|s| {
            let mut v = s.to_vec();
            v.push(0);
            v
        });
        let text = src.as_ref().map_or(core::ptr::null(), |v| v.as_ptr());
        // Through `call_copy`.
        let mut rec = Record::new();
        let mut dst = vec![GUARD; cap + 4];
        let r: *mut Record = &raw mut rec;
        let copy = copy_of(r, dst.as_mut_ptr(), cap);
        let args = [r as u64, text as u64, u64::from(tag), 0];
        // SAFETY: `put` writes the live `rec`; `dst` has `cap` bytes.
        let got = unsafe { q.call_copy(put, args, copy) };
        assert_eq!(got, u64::from(tag));
        let tagged = written(&dst, cap);
        // Through `call_cstr` (the tag does not apply).
        if tag == WANT {
            // SAFETY: only this test touches `CASE`, on this thread.
            unsafe { *CASE.0.get() = text };
            let mut dst = vec![GUARD; cap + 4];
            // SAFETY: `case_text` returns `text`; `dst` has `cap` bytes.
            let n = unsafe { q.call_cstr(case_text, dst.as_mut_ptr(), cap as u64) };
            // SAFETY: as above.
            unsafe { *CASE.0.get() = core::ptr::null() };
            let plain = written(&dst, cap);
            assert_eq!(plain, tagged);
            assert_eq!(n as usize, plain.as_ref().map_or(0, |v| v.len()));
        }
        tagged
    }

    fn some(s: &[u8]) -> Option<Vec<u8>> {
        Some(s.to_vec())
    }

    #[test]
    fn copy_rules() {
        // Null and empty give the empty string.
        assert_eq!(copied(None, WANT, 8), some(b""));
        assert_eq!(copied(Some(b""), WANT, 8), some(b""));
        // Exactly `cap - 1` bytes fit; `cap` bytes are cut.
        assert_eq!(copied(Some(b"abcdefg"), WANT, 8), some(b"abcdefg"));
        assert_eq!(copied(Some(b"abcdefgh"), WANT, 8), some(b"abcdefg"));
        assert_eq!(copied(Some(b"abc"), WANT, 1), some(b""));
        // A 2-byte character at the cut moves it back; one that fits stays.
        let e2 = "abcde\u{e9}".as_bytes();
        assert_eq!(copied(Some(e2), WANT, 7), some(b"abcde"));
        assert_eq!(copied(Some(e2), WANT, 8), some(e2));
        // A 4-byte character, cut after each of its first 3 bytes.
        let e4 = "ab\u{1f600}c".as_bytes();
        assert_eq!(copied(Some(e4), WANT, 4), some(b"ab"));
        assert_eq!(copied(Some(e4), WANT, 5), some(b"ab"));
        assert_eq!(copied(Some(e4), WANT, 6), some(b"ab"));
        assert_eq!(copied(Some(e4), WANT, 7), some("ab\u{1f600}".as_bytes()));
        // Invalid UTF-8 at the cut is cut there as it is: stray
        // continuation bytes, an overlong start, a bad second byte.
        let stray = b"ab\xa9\xa9\xa9\xa9";
        assert_eq!(copied(Some(stray), WANT, 5), some(b"ab\xa9\xa9"));
        assert_eq!(copied(Some(b"a\xc0\x80b"), WANT, 3), some(b"a\xc0"));
        assert_eq!(copied(Some(b"a\xe0\x80\x80"), WANT, 3), some(b"a\xe0"));
        // `cap == 0` writes nothing.
        assert_eq!(copied(Some(b"abc"), WANT, 0), None);
        assert_eq!(copied(None, WANT, 0), None);
        // A tag that does not match gives the empty string.
        assert_eq!(copied(Some(b"abc"), WANT + 1, 8), some(b""));
        assert_eq!(copied(Some(b"abc"), 0, 0), None);
        let q = Queue::new();
        // A null `dst` writes nothing and gives 0.
        // SAFETY: `case_text` returns null outside `copied`; nothing is
        // written.
        let n = unsafe { q.call_cstr(case_text, core::ptr::null_mut(), 8) };
        assert_eq!(n, 0);
        // A null tag or slot counts as a tag that does not match.
        let s = c"abc";
        for no_tag in [true, false] {
            let mut rec = Record::new();
            let mut dst = vec![GUARD; 8 + 4];
            let r: *mut Record = &raw mut rec;
            let mut copy = copy_of(r, dst.as_mut_ptr(), 8);
            if no_tag {
                copy.tag = core::ptr::null();
            } else {
                copy.slot = core::ptr::null();
            }
            let args = [r as u64, s.as_ptr() as u64, u64::from(WANT), 0];
            // SAFETY: as in `copied`.
            unsafe { q.call_copy(put, args, copy) };
            assert_eq!(written(&dst, 8), some(b""));
        }
    }

    /// The text of the in-place test of `cirka_main_thread_call_cstr`.
    unsafe extern "C" fn hello(_: u64, _: u64, _: u64, _: u64) -> u64 {
        c"hello".as_ptr() as u64
    }

    #[test]
    fn copy_calls_run_in_place_when_nothing_serves() {
        assert!(!FIRST.is_serving());
        let (n, buf) = within("the string call", || {
            let mut buf = [GUARD; 16];
            // SAFETY: `hello` returns a static string; `buf` has 16 bytes.
            let n = unsafe { cirka_main_thread_call_cstr(Some(hello), buf.as_mut_ptr(), 16) };
            (n, buf)
        });
        assert_eq!(n, 5);
        assert_eq!(&buf[..6], b"hello\0");
        // The copy entry: `pack` reports the thread it ran on.
        let (caller, ran, r, buf) = within("the tagged call", || {
            let mut ran = 0u64;
            let mut buf = [GUARD; 16];
            let mut rec = Record {
                tag: WANT,
                text: c"world".as_ptr().cast(),
            };
            let copy = copy_of(&raw mut rec, buf.as_mut_ptr(), 16);
            let p = &raw mut ran as u64;
            // SAFETY: `pack` writes the slot `p`; the record is static
            // text with a matching tag; `buf` has 16 bytes.
            let r = unsafe {
                cirka_main_thread_call_copy(
                    Some(pack),
                    3,
                    4,
                    p,
                    0,
                    copy.tag,
                    copy.want,
                    copy.slot,
                    copy.dst,
                    copy.cap,
                )
            };
            (thread_no(), ran, r, buf)
        });
        assert_eq!(ran, caller);
        assert_eq!(r, (3 << 32) | 4);
        assert_eq!(&buf[..6], b"world\0");
    }
}
