//! Debug runtime checks (05-runtime.md §8), enabled by the `debug-rt`
//! feature:
//!
//! - every object has a 48-byte prefix with a magic value, allocation number
//!   and links in a list of live objects,
//! - freed objects are poisoned and quarantined (not reused immediately),
//! - dup/drop check that the object is alive,
//! - at exit, `CIRKA_LEAK_CHECK=1` reports objects that are still alive and
//!   not reachable from a CAF.

#![cfg_attr(feature = "debug-rt", allow(dead_code, unused_imports))]

use crate::object::Obj;

#[cfg(feature = "debug-rt")]
pub use imp::*;

/// Checks that `o` is a valid live object (no-op in the release runtime).
#[cfg(not(feature = "debug-rt"))]
#[inline(always)]
pub unsafe fn check_live(_o: Obj, _what: &str) {}

/// Number of live objects not reachable from CAFs (release runtime: unknown).
#[cfg(not(feature = "debug-rt"))]
pub unsafe fn leak_report(_roots: &[Obj], _print: bool) -> u64 {
    0
}

/// The self-check of the `caf_held` walk (`held::caf_held`) after a leak
/// report that found nothing (release runtime: none).
#[cfg(not(feature = "debug-rt"))]
pub unsafe fn check_caf_held(_roots: &[Obj], _held: Option<u64>) {}

#[cfg(feature = "debug-rt")]
mod imp {
    use crate::Global;
    use crate::io;
    use crate::object::{Obj, ptr_fields, word};
    use crate::sys;
    use core::ffi::c_void;

    const MAGIC: u64 = 0xC1_4C_A0_B1_EC_7A_11_7E;
    const DEAD: u64 = 0xDEAD_0B1E_C7DE_AD00;
    const PREFIX: usize = 48;
    const QUARANTINE: usize = 4096;

    #[repr(C)]
    struct Prefix {
        magic: u64,
        id: u64,
        size: u64,
        prev: *mut Prefix,
        next: *mut Prefix,
        mark: u64,
    }

    struct State {
        live: *mut Prefix,
        next_id: u64,
        quarantine: [*mut Prefix; QUARANTINE],
        qpos: usize,
    }

    static STATE: Global<State> = Global::new(State {
        live: core::ptr::null_mut(),
        next_id: 1,
        quarantine: [core::ptr::null_mut(); QUARANTINE],
        qpos: 0,
    });

    /// Guards `STATE` in a multithreaded process.
    static LOCK: crate::sync::SpinLock = crate::sync::SpinLock::new();

    /// Holds [`LOCK`] for a test that forks while other threads run, so
    /// that the child does not find it held by a thread it lacks
    /// (FEAT-0053).
    #[cfg(test)]
    pub fn lock_for_fork() -> crate::sync::SpinGuard<'static> {
        LOCK.lock()
    }

    fn prefix(o: Obj) -> *mut Prefix {
        (o as usize - PREFIX) as *mut Prefix
    }

    pub unsafe fn debug_alloc(size: usize) -> *mut u8 {
        // SAFETY: the list of live objects is touched by one thread, or
        // under LOCK.
        unsafe {
            let p = sys::malloc(PREFIX + size.max(8)) as *mut Prefix;
            if p.is_null() {
                io::fatal(b"out of memory", 2);
            }
            let _g = LOCK.lock_if_mt();
            let st = STATE.get();
            (*p).magic = MAGIC;
            (*p).id = st.next_id;
            st.next_id += 1;
            (*p).size = size as u64;
            (*p).prev = core::ptr::null_mut();
            (*p).next = st.live;
            (*p).mark = 0;
            if !st.live.is_null() {
                (*st.live).prev = p;
            }
            st.live = p;
            (p as *mut u8).add(PREFIX)
        }
    }

    pub unsafe fn debug_free(o: *mut u8) {
        // SAFETY: o was returned by debug_alloc and is dead.
        unsafe {
            let p = prefix(o as Obj);
            if (*p).magic != MAGIC {
                io::fatal(b"cirka debug runtime: double free or corrupted object", 3);
            }
            let _g = LOCK.lock_if_mt();
            let st = STATE.get();
            if !(*p).prev.is_null() {
                (*(*p).prev).next = (*p).next;
            } else {
                st.live = (*p).next;
            }
            if !(*p).next.is_null() {
                (*(*p).next).prev = (*p).prev;
            }
            (*p).magic = DEAD;
            sys::memset(o as *mut c_void, 0xDE, (*p).size as usize);
            let old = st.quarantine[st.qpos];
            st.quarantine[st.qpos] = p;
            st.qpos = (st.qpos + 1) % QUARANTINE;
            if !old.is_null() {
                sys::free(old as *mut c_void);
            }
        }
    }

    pub unsafe fn check_live(o: Obj, what: &str) {
        // SAFETY: reading the header and prefix of a (supposedly) live object.
        unsafe {
            if o.is_null() {
                fail(what, b"null object");
            }
            if crate::object::rc(o) == 0 {
                return; // static / immortal
            }
            let p = prefix(o);
            if (*p).magic == DEAD {
                fail(
                    what,
                    b"object was already freed (use after free / double drop)",
                );
            }
            if (*p).magic != MAGIC {
                fail(what, b"not a heap object or corrupted header");
            }
        }
    }

    fn fail(what: &str, msg: &[u8]) -> ! {
        io::ewrite(b"cirka debug runtime: ");
        io::ewrite(what.as_bytes());
        io::ewrite(b": ");
        io::fatal(msg, 3)
    }

    unsafe fn mark(o: Obj) {
        // SAFETY: traversal of live objects reachable from CAFs.
        unsafe {
            let mut stack = [core::ptr::null_mut::<crate::object::Header>(); 256];
            let mut sp = 1;
            stack[0] = o;
            while sp > 0 {
                sp -= 1;
                let x = stack[sp];
                if x.is_null() {
                    continue;
                }
                if crate::object::rc(x) != 0 {
                    let p = prefix(x);
                    if (*p).magic != MAGIC || (*p).mark != 0 {
                        continue;
                    }
                    (*p).mark = 1;
                }
                let mut push = |c: Obj| {
                    if sp < stack.len() {
                        stack[sp] = c;
                        sp += 1;
                    } else {
                        mark(c);
                    }
                };
                if crate::sync::is_sync(x) {
                    // The values a synchronization object holds.
                    crate::sync::for_each_value(x, &mut push);
                    continue;
                }
                let (start, count) = ptr_fields(x, (*x).kind, (*x).nptr);
                for i in start..start + count {
                    push(*word(x, i) as Obj);
                }
            }
        }
    }

    /// Counts (and optionally prints) live objects not reachable from `roots`.
    pub unsafe fn leak_report(roots: &[Obj], print: bool) -> u64 {
        // SAFETY: single-threaded at exit.
        unsafe {
            for r in roots {
                mark(*r);
            }
            let mut n = 0;
            let mut p = STATE.get().live;
            while !p.is_null() {
                if (*p).mark == 0 {
                    n += 1;
                    if print && n <= 20 {
                        let o = (p as *mut u8).add(PREFIX) as Obj;
                        io::ewrite(b"cirka: leaked object #");
                        io::ewrite_u64((*p).id);
                        io::ewrite(b" kind=");
                        io::ewrite_u64((*o).kind as u64);
                        io::ewrite(b" tag=");
                        io::ewrite_u64((*o).tag as u64);
                        io::ewrite(b" size=");
                        io::ewrite_u64((*p).size);
                        io::ewrite(b"\n");
                    }
                }
                p = (*p).next;
            }
            n
        }
    }

    /// Number of live objects (the blocks of the list of live objects).
    ///
    /// # Safety
    /// No other thread allocates or frees (as for `leak_report`).
    pub unsafe fn live_blocks() -> u64 {
        // SAFETY: single-threaded at exit; the live list's prefixes.
        unsafe {
            let mut n = 0;
            let mut p = STATE.get().live;
            while !p.is_null() {
                n += 1;
                p = (*p).next;
            }
            n
        }
    }

    /// The self-check of the `caf_held` walk (`held::caf_held`), after a
    /// leak report that found nothing: every live object is then
    /// reachable from a CAF, so the walk must count each of them, and
    /// nothing else (BUG-0345). `held` is the walk's count when the
    /// statistics line printed it. A mismatch is printed as
    /// `cirka: caf_held mismatch`, which the tests fail on.
    ///
    /// # Safety
    /// No other thread runs Cirka code (as for `leak_report`).
    pub unsafe fn check_caf_held(roots: &[Obj], held: Option<u64>) {
        // SAFETY: forwarded; single-threaded.
        unsafe {
            let live = live_blocks();
            let held = match held {
                Some(h) => h,
                None => crate::held::caf_held(roots, live),
            };
            if held != live {
                io::ewrite(b"cirka: caf_held mismatch: walk ");
                io::ewrite_u64(held);
                io::ewrite(b", live objects ");
                io::ewrite_u64(live);
                io::ewrite(b"\n");
            }
        }
    }

    /// Clears the marks of the last leak report: a library's runtime
    /// reports at each last `cirka_rt_shutdown`, and an object marked then
    /// may be unreachable at the next one (ADR-238).
    ///
    /// # Safety
    /// No other thread runs Cirka code (as for `leak_report`).
    #[cfg(cirka_lib)]
    pub unsafe fn clear_marks() {
        // SAFETY: single-threaded at shutdown; the live list's prefixes.
        unsafe {
            let mut p = STATE.get().live;
            while !p.is_null() {
                (*p).mark = 0;
                p = (*p).next;
            }
        }
    }
}

/// Clears the marks of the last leak report (release runtime: none).
#[cfg(all(cirka_lib, not(feature = "debug-rt")))]
pub unsafe fn clear_marks() {}
