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
        if !self.is_serving() {
            // SAFETY: guaranteed by the caller.
            return unsafe { invoke(f, args) };
        }
        let mut req = Request {
            f,
            args,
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
            return unsafe { invoke(f, args) };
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
                    let (f, args) = ((*r).f, (*r).args);
                    drop(g);
                    let result = invoke(f, args);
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

#[cfg(test)]
mod tests {
    use super::*;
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
}
