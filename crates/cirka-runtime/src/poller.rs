//! The event loop's backend (05-runtime.md §10.1 and §12, ADR-270): the
//! registration of descriptors, asking again for their state, the wait,
//! and the wake-up from other threads. `evloop` keeps the logic; this
//! module is the only part of it that knows the OS's interface.
//!
//! - Linux: epoll, edge-triggered, and an eventfd that wakes the loop.
//! - macOS: a kqueue with one `EVFILT_READ` and one `EVFILT_WRITE` per
//!   descriptor (`EV_CLEAR`: edge-triggered), and an `EVFILT_USER` event
//!   of the same kqueue that wakes the loop (`NOTE_TRIGGER`).
//!
//! The events reach `evloop` in epoll's bits on every OS ([`IN`], [`OUT`],
//! [`PRI`], [`ERR`], [`HUP`], [`RDHUP`]); macOS's are translated by
//! [`kevent_bits`].

#[cfg(target_os = "macos")]
use crate::sys;

/// Events fetched by one wait.
pub(crate) const BATCH: usize = 256;

/// Data to read (epoll's `EPOLLIN`).
pub(crate) const IN: u32 = 0x001;
/// Urgent data (`EPOLLPRI`).
pub(crate) const PRI: u32 = 0x002;
/// Room to write (`EPOLLOUT`).
pub(crate) const OUT: u32 = 0x004;
/// An error (`EPOLLERR`).
pub(crate) const ERR: u32 = 0x008;
/// Hang-up: neither direction goes on (`EPOLLHUP`).
pub(crate) const HUP: u32 = 0x010;
/// The peer ended its stream (`EPOLLRDHUP`).
pub(crate) const RDHUP: u32 = 0x2000;

/// The kqueue values that [`kevent_bits`] reads (`sys/event.h`), here so
/// that its tests run on every OS.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod kq {
    pub const EVFILT_READ: i16 = -1;
    pub const EVFILT_WRITE: i16 = -2;
    pub const EV_OOBAND: u16 = 0x2000;
    pub const EV_ERROR: u16 = 0x4000;
    pub const EV_EOF: u16 = 0x8000;
}

#[cfg(target_os = "linux")]
const _: () = {
    use crate::sys;
    assert!(IN == sys::EPOLLIN && PRI == sys::EPOLLPRI && OUT == sys::EPOLLOUT);
    assert!(ERR == sys::EPOLLERR && HUP == sys::EPOLLHUP && RDHUP == sys::EPOLLRDHUP);
};

#[cfg(target_os = "macos")]
const _: () = {
    assert!(kq::EVFILT_READ == sys::EVFILT_READ && kq::EVFILT_WRITE == sys::EVFILT_WRITE);
    assert!(kq::EV_OOBAND == sys::EV_OOBAND && kq::EV_ERROR == sys::EV_ERROR);
    assert!(kq::EV_EOF == sys::EV_EOF);
};

/// The bits of a kqueue event (`filter`, `flags`, `fflags`) in the terms
/// of epoll that `evloop::dispatch` reads (ADR-270):
///
/// - `EVFILT_READ` is [`IN`]; with `EV_EOF` the peer ended its stream
///   ([`RDHUP`], as `EPOLLRDHUP`); `EV_OOBAND` is urgent data ([`PRI`]).
/// - `EVFILT_WRITE` is [`OUT`]; with `EV_EOF` nothing more can be written
///   (the peer is gone or reset the connection, a pipe's reader closed):
///   [`HUP`], which epoll reports in these cases with or without
///   `EPOLLERR`.
/// - With `EV_EOF`, a non-zero `fflags` is the socket's pending error
///   (`so_error`): [`ERR`], as `EPOLLERR`.
/// - `EV_ERROR` (`data` holds the errno) is [`ERR`].
/// - Any other filter (the wake-up's `EVFILT_USER`) is [`IN`]: only its
///   data matters.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn kevent_bits(filter: i16, flags: u16, fflags: u32) -> u32 {
    let write = filter == kq::EVFILT_WRITE;
    let mut e = if write { OUT } else { IN };
    if flags & kq::EV_ERROR != 0 {
        return e | ERR;
    }
    if flags & kq::EV_EOF != 0 {
        e |= if write { HUP } else { RDHUP };
        if fflags != 0 {
            e |= ERR;
        }
    }
    if filter == kq::EVFILT_READ && flags & kq::EV_OOBAND != 0 {
        e |= PRI;
    }
    e
}

#[cfg(target_os = "linux")]
pub(crate) use linux::*;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;

#[cfg(target_os = "linux")]
mod linux {
    use super::BATCH;
    use crate::{io, sys};
    use core::ffi::c_void;

    const ENOENT: i32 = 2;
    const EEXIST: i32 = 17;

    /// An event as the wait returns it.
    pub(crate) type Event = sys::epoll_event;

    /// An empty event (the wait's buffer).
    pub(crate) const NO_EVENT: Event = sys::epoll_event { events: 0, data: 0 };

    /// The message of a wait that failed.
    pub(crate) const WAIT_FAILED: &[u8] = b"epoll_wait failed";

    /// The events of the registration of a watched descriptor: both
    /// directions, edge-triggered, with the end of the peer's stream and
    /// urgent data (`Slot::sticky`).
    const WATCH_MASK: u32 =
        sys::EPOLLIN | sys::EPOLLOUT | sys::EPOLLRDHUP | sys::EPOLLPRI | sys::EPOLLET;

    /// A new set of descriptors to wait on (an epoll instance).
    ///
    /// # Safety
    /// A plain system call.
    #[inline(always)]
    pub(crate) unsafe fn poller_new() -> i32 {
        // SAFETY: plain system call.
        let p = unsafe { sys::epoll_create1(sys::EPOLL_CLOEXEC) };
        if p < 0 {
            io::fatal(b"cannot create an epoll instance", 2);
        }
        p
    }

    /// Closes the set of a loop that ends.
    ///
    /// # Safety
    /// `p` is the loop's set, not used afterwards.
    #[inline(always)]
    pub(crate) unsafe fn poller_close(p: i32) {
        // SAFETY: guaranteed by the caller.
        unsafe { sys::close(p) };
    }

    /// The descriptor through which other threads wake the loop of the set
    /// `p` (an eventfd; the inbox owns it).
    ///
    /// # Safety
    /// A plain system call.
    #[inline(always)]
    pub(crate) unsafe fn waker_new(_p: i32) -> i32 {
        // SAFETY: plain system call.
        let w = unsafe { sys::eventfd(0, sys::EFD_NONBLOCK | sys::EFD_CLOEXEC) };
        if w < 0 {
            io::fatal(b"cannot create an eventfd", 2);
        }
        w
    }

    /// Adds the wake-up `w` to the set `p`: its events carry `data`.
    ///
    /// # Safety
    /// `p` and `w` from `poller_new` and `waker_new`.
    #[inline(always)]
    pub(crate) unsafe fn poller_add_waker(p: i32, w: i32, data: u64) {
        let mut ev = sys::epoll_event {
            events: sys::EPOLLIN,
            data,
        };
        // SAFETY: guaranteed by the caller.
        if unsafe { sys::epoll_ctl(p, sys::EPOLL_CTL_ADD, w, &mut ev) } < 0 {
            io::fatal(b"cannot watch the eventfd", 2);
        }
    }

    /// Closes the wake-up (the inbox's last reference).
    ///
    /// # Safety
    /// `w` from `waker_new`, not used afterwards.
    #[inline(always)]
    pub(crate) unsafe fn waker_close(w: i32) {
        // SAFETY: guaranteed by the caller.
        unsafe { sys::close(w) };
    }

    /// Wakes the loop (from any thread).
    ///
    /// # Safety
    /// `w` from `waker_new`, still open.
    #[inline(always)]
    pub(crate) unsafe fn wake(w: i32) {
        let one: u64 = 1;
        // SAFETY: guaranteed by the caller.
        unsafe { sys::write(w, &one as *const u64 as *const c_void, 8) };
    }

    /// Takes the wake-up's event (on the loop's thread), so that it is
    /// reported again only by the next wake.
    ///
    /// # Safety
    /// `w` from `waker_new`, still open.
    #[inline(always)]
    pub(crate) unsafe fn waker_drain(w: i32) {
        let mut n: u64 = 0;
        // SAFETY: guaranteed by the caller.
        unsafe { sys::read(w, &mut n as *mut u64 as *mut c_void, 8) };
    }

    /// Adds `fd` to the set (both directions, edge-triggered), or asks
    /// again for its state when `registered`: the next wait reports what
    /// it is ready for, with `data`. 0, a mask of the directions (1 read,
    /// 2 write) other than `want` that could not be registered (never on
    /// Linux), or `-1` with `errno`.
    ///
    /// # Safety
    /// `p` from `poller_new`.
    #[inline(always)]
    pub(crate) unsafe fn watch(p: i32, fd: i32, data: u64, registered: bool, _want: u8) -> i32 {
        let mut ev = sys::epoll_event {
            events: WATCH_MASK,
            data,
        };
        let op = if registered {
            sys::EPOLL_CTL_MOD
        } else {
            sys::EPOLL_CTL_ADD
        };
        // SAFETY: guaranteed by the caller; a valid event.
        unsafe {
            let mut r = sys::epoll_ctl(p, op, fd, &mut ev);
            if r < 0 {
                // The descriptor was closed and its number reused, or was
                // added by an earlier watch that failed half-way.
                let e = crate::tls::errno();
                if op == sys::EPOLL_CTL_MOD && e == ENOENT {
                    r = sys::epoll_ctl(p, sys::EPOLL_CTL_ADD, fd, &mut ev);
                } else if op == sys::EPOLL_CTL_ADD && e == EEXIST {
                    r = sys::epoll_ctl(p, sys::EPOLL_CTL_MOD, fd, &mut ev);
                }
            }
            r
        }
    }

    /// Takes `fd` out of the set.
    ///
    /// # Safety
    /// `p` from `poller_new`.
    #[inline(always)]
    pub(crate) unsafe fn unwatch(p: i32, fd: i32) {
        // SAFETY: guaranteed by the caller.
        unsafe { sys::epoll_ctl(p, sys::EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
    }

    /// Waits at most `timeout` milliseconds (for ever if negative) for
    /// events of the set: their number, or `-1` with `errno`.
    ///
    /// # Safety
    /// `p` from `poller_new`.
    #[inline(always)]
    pub(crate) unsafe fn wait(p: i32, evs: &mut [Event; BATCH], timeout: i32) -> i32 {
        // SAFETY: guaranteed by the caller; room for BATCH events.
        unsafe { sys::epoll_wait(p, evs.as_mut_ptr(), BATCH as i32, timeout) }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{BATCH, kevent_bits};
    use crate::sys::kevent_t;
    use crate::{io, sys};

    /// An event as the wait returns it, translated into epoll's bits.
    #[derive(Clone, Copy)]
    pub(crate) struct Event {
        pub events: u32,
        pub data: u64,
    }

    /// An empty event (the wait's buffer).
    pub(crate) const NO_EVENT: Event = Event { events: 0, data: 0 };

    /// The message of a wait that failed.
    pub(crate) const WAIT_FAILED: &[u8] = b"kevent failed";

    /// The identifier of the wake-up's `EVFILT_USER` event.
    const WAKE_IDENT: usize = 0;

    /// A new set of descriptors to wait on (a kqueue). It is also the
    /// loop's wake-up (`waker_new`), which the inbox owns and closes.
    ///
    /// # Safety
    /// A plain system call.
    pub(crate) unsafe fn poller_new() -> i32 {
        // SAFETY: plain system call.
        let p = unsafe { sys::kqueue_cloexec() };
        if p < 0 {
            io::fatal(b"cannot create a kqueue", 2);
        }
        p
    }

    /// Nothing: the kqueue is the wake-up too, which the inbox closes with
    /// its last reference (a remote may still wake it).
    ///
    /// # Safety
    /// None.
    pub(crate) unsafe fn poller_close(_p: i32) {}

    /// The descriptor through which other threads wake the loop: its own
    /// kqueue, which they trigger (`NOTE_TRIGGER`).
    ///
    /// # Safety
    /// None.
    pub(crate) unsafe fn waker_new(p: i32) -> i32 {
        p
    }

    /// Adds the wake-up to the kqueue: an `EVFILT_USER` event with
    /// `EV_CLEAR`, reported once per trigger, with `data`.
    ///
    /// # Safety
    /// `p` from `poller_new`, `w` the same.
    pub(crate) unsafe fn poller_add_waker(p: i32, w: i32, data: u64) {
        debug_assert_eq!(p, w);
        let mut ch = [kevent_t::new(
            WAKE_IDENT,
            sys::EVFILT_USER,
            sys::EV_ADD | sys::EV_CLEAR,
            0,
            data,
        )];
        let mut out = [kevent_t::EMPTY];
        // SAFETY: guaranteed by the caller.
        if unsafe { sys::kevent_apply(p, &mut ch, &mut out) } < 0 || out[0].data != 0 {
            io::fatal(b"cannot set up the wake-up of a kqueue", 2);
        }
    }

    /// Closes the wake-up, the loop's kqueue (the inbox's last reference).
    ///
    /// # Safety
    /// `w` from `waker_new`, not used afterwards.
    pub(crate) unsafe fn waker_close(w: i32) {
        // SAFETY: guaranteed by the caller.
        unsafe { sys::close(w) };
    }

    /// Wakes the loop (from any thread): triggers the `EVFILT_USER` event.
    ///
    /// # Safety
    /// `w` from `waker_new`, still open.
    pub(crate) unsafe fn wake(w: i32) {
        let ch = kevent_t::new(WAKE_IDENT, sys::EVFILT_USER, 0, sys::NOTE_TRIGGER, 0);
        // SAFETY: guaranteed by the caller; no event list: nothing waits.
        unsafe { sys::kevent(w, &ch, 1, core::ptr::null_mut(), 0, core::ptr::null()) };
    }

    /// Nothing: `EV_CLEAR` resets the event when the wait reports it.
    ///
    /// # Safety
    /// None.
    pub(crate) unsafe fn waker_drain(_w: i32) {}

    /// The direction (1 read, 2 write) of a filter.
    fn direction(filter: i16) -> i32 {
        if filter == sys::EVFILT_WRITE { 2 } else { 1 }
    }

    /// Adds `fd` to the kqueue, or asks again for its state (`EV_ADD` does
    /// both: an existing filter takes the new data and reports the state
    /// it finds): one `EVFILT_READ` and one `EVFILT_WRITE`, `EV_CLEAR`,
    /// with `data`. A filter the descriptor does not have (`EVFILT_WRITE`
    /// on a kqueue, a pipe's other end) fails alone: if it is one of
    /// `want`, the watch fails with its errno; otherwise its direction
    /// comes back in the mask, and `evloop` treats it as ready, so that a
    /// later watch for it asks again and fails (ADR-270). 0, the mask of
    /// the directions not registered, or `-1` with `errno`.
    ///
    /// # Safety
    /// `p` from `poller_new`.
    pub(crate) unsafe fn watch(p: i32, fd: i32, data: u64, _registered: bool, want: u8) -> i32 {
        let flags = sys::EV_ADD | sys::EV_CLEAR;
        let mut ch = [
            kevent_t::new(fd as usize, sys::EVFILT_READ, flags, 0, data),
            kevent_t::new(fd as usize, sys::EVFILT_WRITE, flags, 0, data),
        ];
        let mut out = [kevent_t::EMPTY; 2];
        // SAFETY: guaranteed by the caller.
        if unsafe { sys::kevent_apply(p, &mut ch, &mut out) } < 0 {
            return -1;
        }
        let mut missing = 0;
        let mut err = 0;
        for o in &out {
            if o.data != 0 {
                missing |= direction(o.filter);
                err = o.data as i32;
            }
        }
        if missing == 3 || missing & i32::from(want) != 0 {
            // SAFETY: this thread's errno.
            unsafe { *sys::errno_location() = err };
            return -1;
        }
        missing
    }

    /// Takes `fd` out of the kqueue (both filters; one that is not there
    /// is no error).
    ///
    /// # Safety
    /// `p` from `poller_new`.
    pub(crate) unsafe fn unwatch(p: i32, fd: i32) {
        let mut ch = [
            kevent_t::new(fd as usize, sys::EVFILT_READ, sys::EV_DELETE, 0, 0),
            kevent_t::new(fd as usize, sys::EVFILT_WRITE, sys::EV_DELETE, 0, 0),
        ];
        let mut out = [kevent_t::EMPTY; 2];
        // SAFETY: guaranteed by the caller.
        unsafe { sys::kevent_apply(p, &mut ch, &mut out) };
    }

    /// Waits at most `timeout` milliseconds (for ever if negative) for
    /// events of the kqueue, translated into epoll's bits (`kevent_bits`):
    /// their number, or `-1` with `errno`.
    ///
    /// # Safety
    /// `p` from `poller_new`.
    pub(crate) unsafe fn wait(p: i32, evs: &mut [Event; BATCH], timeout: i32) -> i32 {
        let mut kevs = [kevent_t::EMPTY; BATCH];
        let ts = sys::timespec {
            tv_sec: i64::from(timeout.max(0) / 1000),
            tv_nsec: i64::from(timeout.max(0) % 1000) * 1_000_000,
        };
        let limit: *const sys::timespec = if timeout < 0 { core::ptr::null() } else { &ts };
        // SAFETY: guaranteed by the caller; room for BATCH events.
        let n = unsafe {
            sys::kevent(
                p,
                core::ptr::null(),
                0,
                kevs.as_mut_ptr(),
                BATCH as i32,
                limit,
            )
        };
        for (e, k) in evs.iter_mut().zip(&kevs[..n.max(0) as usize]) {
            *e = Event {
                events: kevent_bits(k.filter, k.flags, k.fflags),
                data: k.udata,
            };
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kqueue events in epoll's bits (ADR-270), checked on every OS.
    #[test]
    fn kevent_bits_follow_epoll() {
        let (r, w) = (kq::EVFILT_READ, kq::EVFILT_WRITE);
        assert_eq!(kevent_bits(r, 0, 0), IN);
        assert_eq!(kevent_bits(w, 0, 0), OUT);
        // The peer ended its stream: sticky, still readable.
        assert_eq!(kevent_bits(r, kq::EV_EOF, 0), IN | RDHUP);
        // With the socket's error (a reset): an error too.
        assert_eq!(kevent_bits(r, kq::EV_EOF, 54), IN | RDHUP | ERR);
        // Nothing more can be written: a hang-up, with the error if any
        // (a refused connection).
        assert_eq!(kevent_bits(w, kq::EV_EOF, 0), OUT | HUP);
        assert_eq!(kevent_bits(w, kq::EV_EOF, 61), OUT | HUP | ERR);
        // Urgent data.
        assert_eq!(kevent_bits(r, kq::EV_OOBAND, 0), IN | PRI);
        assert_eq!(kevent_bits(w, kq::EV_OOBAND, 0), OUT);
        // A failed event.
        assert_eq!(kevent_bits(r, kq::EV_ERROR, 0), IN | ERR);
        assert_eq!(kevent_bits(w, kq::EV_ERROR | kq::EV_EOF, 0), OUT | ERR);
        // The wake-up (EVFILT_USER, -10).
        assert_eq!(kevent_bits(-10, 0, 0), IN);
    }

    /// What `evloop::dispatch` derives from the bits: an error or hang-up
    /// makes both directions ready and is reported (`failed`); the end of
    /// the peer's stream and urgent data are sticky only.
    #[test]
    fn kevent_bits_keep_the_dispatch_invariants() {
        let failed = |e: u32| e & (ERR | HUP) != 0;
        let sticky = |e: u32| failed(e) || e & (RDHUP | PRI) != 0;
        let half_closed = kevent_bits(kq::EVFILT_READ, kq::EV_EOF, 0);
        assert!(!failed(half_closed) && sticky(half_closed));
        let reset = kevent_bits(kq::EVFILT_WRITE, kq::EV_EOF, 0);
        assert!(failed(reset) && sticky(reset));
        let plain = kevent_bits(kq::EVFILT_READ, 0, 0);
        assert!(!failed(plain) && !sticky(plain));
    }
}
