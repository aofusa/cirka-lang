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

/// What a watched descriptor is, as far as its events need: kept with the
/// watch (`evloop::Slot`), found once per registration ([`fd_kind`]). Only
/// macOS uses it: kqueue reports an end of stream the same way for every
/// kind of descriptor, where epoll reports what the kind's `poll` does.
pub(crate) type Kind = u8;

/// A socket (`S_IFSOCK`): `tcp_poll`'s events.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const KIND_SOCKET: Kind = 1;
/// A pipe or FIFO (`S_IFIFO`) or a character device (`S_IFCHR`, a
/// terminal): `pipe_poll`'s events.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const KIND_PIPE: Kind = 2;
/// A regular file, a directory or a block device, which epoll refuses
/// (`EPERM`: they have no `poll`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const KIND_FILE: Kind = 3;
/// Anything else: read as a socket. A kqueue is not one: XNU's `fstat`
/// reports it as `S_IFIFO`, so it is read as a pipe, which is harmless
/// (a kqueue only becomes readable).
pub(crate) const KIND_OTHER: Kind = 0;
/// A socket's end of the peer's stream was reported (`EV_EOF` on
/// `EVFILT_READ`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SEEN_READ_EOF: Kind = 0x10;
/// A socket's sending side was shut down (`EV_EOF` on `EVFILT_WRITE`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SEEN_WRITE_EOF: Kind = 0x20;

/// The kind of a file mode (`st_mode`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn mode_kind(mode: u32) -> Kind {
    match mode & 0o170000 {
        0o140000 => KIND_SOCKET,
        0o010000 | 0o020000 => KIND_PIPE,
        0o100000 | 0o040000 | 0o060000 => KIND_FILE,
        _ => KIND_OTHER,
    }
}

/// The bits of a kqueue event (`filter`, `flags`, `fflags`) of a descriptor
/// of kind `kind` in the terms of epoll that `evloop::dispatch` reads:
/// what Linux's epoll reports in the same situation (ADR-270, ADR-275).
///
/// - `EVFILT_READ` is [`IN`], `EVFILT_WRITE` [`OUT`]; `EV_OOBAND` on a read
///   is urgent data ([`PRI`]); `EV_ERROR` (`data` holds the errno) is
///   [`ERR`].
/// - A pipe, FIFO or terminal (`pipe_poll`): the end of the input (the
///   writers are gone) is [`HUP`] with readable; a write end whose readers
///   are gone is [`ERR`].
/// - A socket (`tcp_poll`): the peer's end of stream is [`RDHUP`] with
///   readable; our own `shutdown(SHUT_WR)` changes nothing (epoll still
///   reports [`OUT`]); both directions ended is [`HUP`] (remembered in
///   `kind`, as each filter reports its own); a pending error (`fflags`
///   with `EV_EOF`: a reset, a refused connection) is [`ERR`].
/// - Any other filter (the wake-up's `EVFILT_USER`) is [`IN`]: only its
///   data matters.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn kevent_bits(filter: i16, flags: u16, fflags: u32, kind: &mut Kind) -> u32 {
    let write = filter == kq::EVFILT_WRITE;
    let mut e = if write { OUT } else { IN };
    if flags & kq::EV_ERROR != 0 {
        return e | ERR;
    }
    if filter == kq::EVFILT_READ && flags & kq::EV_OOBAND != 0 {
        e |= PRI;
    }
    if flags & kq::EV_EOF == 0 {
        return e;
    }
    if *kind & 0x0f == KIND_PIPE {
        return e | if write { ERR } else { HUP };
    }
    if write {
        *kind |= SEEN_WRITE_EOF;
    } else {
        *kind |= SEEN_READ_EOF;
        e |= RDHUP;
    }
    if *kind & (SEEN_READ_EOF | SEEN_WRITE_EOF) == SEEN_READ_EOF | SEEN_WRITE_EOF {
        e |= HUP;
    }
    if fflags != 0 {
        e |= ERR;
    }
    e
}

#[cfg(target_os = "linux")]
pub(crate) use linux::*;
#[cfg(target_os = "macos")]
pub(crate) use macos::*;
#[cfg(target_os = "windows")]
pub(crate) use windows::*;

// Windows: not ported yet; every call ends the program (FEAT-1043).
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
mod linux {
    use super::{BATCH, Kind};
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
    pub(crate) unsafe fn watch(
        p: i32,
        fd: i32,
        data: u64,
        registered: bool,
        _want: u8,
        _kind: Kind,
    ) -> i32 {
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

    /// Nothing: epoll's events need no kind.
    ///
    /// # Safety
    /// None.
    #[inline(always)]
    pub(crate) unsafe fn fd_kind(_fd: i32) -> Kind {
        super::KIND_OTHER
    }

    /// The events of `ev` in epoll's bits: its own.
    #[inline(always)]
    pub(crate) fn event_bits(ev: &Event, _kind: &mut Kind) -> u32 {
        ev.events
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
    use super::{BATCH, KIND_FILE, KIND_PIPE, Kind, kevent_bits, mode_kind};
    use crate::sys::kevent_t;
    use crate::{io, sys};

    /// An event as the wait returns it: the kevent's filter and flags,
    /// translated into epoll's bits by [`event_bits`] with the watch's kind.
    #[derive(Clone, Copy)]
    pub(crate) struct Event {
        pub filter: i16,
        pub flags: u16,
        pub fflags: u32,
        pub data: u64,
    }

    /// An empty event (the wait's buffer).
    pub(crate) const NO_EVENT: Event = Event {
        filter: 0,
        flags: 0,
        fflags: 0,
        data: 0,
    };

    /// The events of `ev` in epoll's bits, for a descriptor of kind `kind`
    /// (which remembers a socket's ends: `kevent_bits`).
    #[inline]
    pub(crate) fn event_bits(ev: &Event, kind: &mut Kind) -> u32 {
        kevent_bits(ev.filter, ev.flags, ev.fflags, kind)
    }

    /// The kind of `fd` (`fstat`): what its end of stream means.
    ///
    /// # Safety
    /// A plain system call.
    pub(crate) unsafe fn fd_kind(fd: i32) -> Kind {
        // SAFETY: `st` is written by fstat.
        unsafe {
            let mut st: sys::stat_t = core::mem::zeroed();
            if sys::fstat(fd, &mut st) < 0 {
                return super::KIND_OTHER;
            }
            mode_kind(u32::from(st.st_mode))
        }
    }

    /// The message of a wait that failed.
    pub(crate) const WAIT_FAILED: &[u8] = b"kevent failed";

    /// The identifier of the wake-up's `EVFILT_USER` event.
    const WAKE_IDENT: usize = 0;

    /// The data of the wake-up's events: `evloop`'s `INBOX_DATA`.
    const WAKE_DATA: u64 = u64::MAX;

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
        debug_assert_eq!(data, WAKE_DATA);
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
        // The trigger carries the wake-up's data: a change without
        // `EV_ADD` sets the event's `udata` too (review item C).
        let ch = kevent_t::new(
            WAKE_IDENT,
            sys::EVFILT_USER,
            0,
            sys::NOTE_TRIGGER,
            WAKE_DATA,
        );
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
    pub(crate) unsafe fn watch(
        p: i32,
        fd: i32,
        data: u64,
        _registered: bool,
        want: u8,
        kind: Kind,
    ) -> i32 {
        if kind == KIND_FILE {
            // epoll refuses regular files and directories (they are always
            // ready); kqueue would watch them.
            // SAFETY: this thread's errno.
            unsafe { *sys::errno_location() = 1 }; // EPERM
            return -1;
        }
        let flags = sys::EV_ADD | sys::EV_CLEAR;
        // The write filter first: the kqueue reports filters that are ready
        // when added in this order, so that a socket whose sending side
        // was shut down has that noted (`kind`) before the read filter
        // reports the peer's end, which together are a hang-up.
        let mut ch = [
            kevent_t::new(fd as usize, sys::EVFILT_WRITE, flags, 0, data),
            kevent_t::new(fd as usize, sys::EVFILT_READ, flags, 0, data),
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
            // XNU's kqueue refuses a character device without a filter of
            // its own (`/dev/null`, `/dev/zero`) with EINVAL, where epoll
            // refuses a file without `poll` with EPERM.
            if err == 22 && kind & 0x0f == KIND_PIPE {
                err = 1;
            }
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
        // Not zeroed: the kernel writes the first `n` (8 KiB a turn).
        let mut kevs = core::mem::MaybeUninit::<[kevent_t; BATCH]>::uninit();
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
                kevs.as_mut_ptr() as *mut kevent_t,
                BATCH as i32,
                limit,
            )
        };
        let base = kevs.as_ptr() as *const kevent_t;
        for (i, e) in evs.iter_mut().enumerate().take(n.max(0) as usize) {
            // SAFETY: the kernel wrote the first `n` entries.
            let k = unsafe { &*base.add(i) };
            *e = Event {
                filter: k.filter,
                flags: k.flags,
                fflags: k.fflags,
                data: k.udata,
            };
        }
        n
    }
}

// Unix only (epoll and kqueue over pipes): the Windows test build leaves
// them out (FEAT-0054, FEAT-1043).
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn bits(filter: i16, flags: u16, fflags: u32, kind: Kind) -> u32 {
        let mut k = kind;
        kevent_bits(filter, flags, fflags, &mut k)
    }

    /// The kqueue events in epoll's bits (ADR-270, ADR-275), checked on
    /// every OS.
    #[test]
    fn kevent_bits_follow_epoll() {
        let (r, w) = (kq::EVFILT_READ, kq::EVFILT_WRITE);
        for kind in [KIND_SOCKET, KIND_PIPE, KIND_OTHER] {
            assert_eq!(bits(r, 0, 0, kind), IN);
            assert_eq!(bits(w, 0, 0, kind), OUT);
            // Urgent data.
            assert_eq!(bits(r, kq::EV_OOBAND, 0, kind), IN | PRI);
            assert_eq!(bits(w, kq::EV_OOBAND, 0, kind), OUT);
            // A failed event.
            assert_eq!(bits(r, kq::EV_ERROR, 0, kind), IN | ERR);
            assert_eq!(bits(w, kq::EV_ERROR | kq::EV_EOF, 0, kind), OUT | ERR);
            // The wake-up (EVFILT_USER, -10).
            assert_eq!(bits(-10, 0, 0, kind), IN);
        }
        // pipe_poll: the writers are gone, a hang-up with readable; the
        // readers are gone, an error.
        assert_eq!(bits(r, kq::EV_EOF, 0, KIND_PIPE), IN | HUP);
        assert_eq!(bits(w, kq::EV_EOF, 0, KIND_PIPE), OUT | ERR);
        // tcp_poll: the peer ended its stream, still readable.
        assert_eq!(bits(r, kq::EV_EOF, 0, KIND_SOCKET), IN | RDHUP);
        // Our own shutdown(SHUT_WR): still writable, nothing else
        // (review item F).
        assert_eq!(bits(w, kq::EV_EOF, 0, KIND_SOCKET), OUT);
        // With the socket's error (a reset, a refused connection).
        assert_eq!(bits(r, kq::EV_EOF, 54, KIND_SOCKET), IN | RDHUP | ERR);
        assert_eq!(bits(w, kq::EV_EOF, 61, KIND_SOCKET), OUT | ERR);
    }

    /// A socket hangs up when both directions ended, whichever filter
    /// reports its end first; a new registration starts afresh.
    #[test]
    fn a_socket_hangs_up_when_both_directions_ended() {
        let (r, w) = (kq::EVFILT_READ, kq::EVFILT_WRITE);
        let mut k = KIND_SOCKET;
        assert_eq!(kevent_bits(w, kq::EV_EOF, 0, &mut k), OUT);
        assert_eq!(kevent_bits(r, kq::EV_EOF, 0, &mut k), IN | RDHUP | HUP);
        assert_eq!(kevent_bits(w, kq::EV_EOF, 0, &mut k), OUT | HUP);
        let mut k = KIND_SOCKET;
        assert_eq!(kevent_bits(r, kq::EV_EOF, 0, &mut k), IN | RDHUP);
        assert_eq!(kevent_bits(r, 0, 0, &mut k), IN, "no end in this event");
        assert_eq!(kevent_bits(w, kq::EV_EOF, 0, &mut k), OUT | HUP);
    }

    /// The kinds of the file modes (`S_IF*` are the same on Linux and
    /// macOS).
    #[test]
    fn file_modes_give_kinds() {
        assert_eq!(mode_kind(0o140777), KIND_SOCKET);
        assert_eq!(mode_kind(0o010600), KIND_PIPE);
        assert_eq!(mode_kind(0o020620), KIND_PIPE);
        assert_eq!(mode_kind(0o100644), KIND_FILE);
        assert_eq!(mode_kind(0o040755), KIND_FILE);
        assert_eq!(mode_kind(0o060660), KIND_FILE, "a block device");
        assert_eq!(mode_kind(0), KIND_OTHER);
    }

    /// What `evloop::dispatch` derives from the bits: an error or hang-up
    /// makes both directions ready and is reported (`failed`); the end of
    /// the peer's stream and urgent data are sticky only.
    #[test]
    fn kevent_bits_keep_the_dispatch_invariants() {
        let failed = |e: u32| e & (ERR | HUP) != 0;
        let sticky = |e: u32| failed(e) || e & (RDHUP | PRI) != 0;
        let half_closed = bits(kq::EVFILT_READ, kq::EV_EOF, 0, KIND_SOCKET);
        assert!(!failed(half_closed) && sticky(half_closed));
        let pipe_end = bits(kq::EVFILT_READ, kq::EV_EOF, 0, KIND_PIPE);
        assert!(failed(pipe_end) && sticky(pipe_end));
        let own_shutdown = bits(kq::EVFILT_WRITE, kq::EV_EOF, 0, KIND_SOCKET);
        assert!(!failed(own_shutdown) && !sticky(own_shutdown));
        let plain = bits(kq::EVFILT_READ, 0, 0, KIND_SOCKET);
        assert!(!failed(plain) && !sticky(plain));
    }
}
