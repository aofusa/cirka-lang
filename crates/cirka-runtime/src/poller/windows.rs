//! The event loop's backend on Windows: not ported yet (FEAT-1043, an
//! I/O completion port or `WSAPoll`). Every function ends the program with
//! `sys::unsupported`, so that a program that starts an event loop, the
//! thread pool or a socket says so clearly (05-runtime.md §12).

use super::{BATCH, Kind};
use crate::sys;

/// What is not supported.
const WHAT: &str = "the event loop";

/// An event as the wait returns it, in epoll's bits.
#[derive(Clone, Copy)]
pub(crate) struct Event {
    pub events: u32,
    pub data: u64,
}

/// An empty event (the wait's buffer).
pub(crate) const NO_EVENT: Event = Event { events: 0, data: 0 };

/// The message of a failed wait.
pub(crate) const WAIT_FAILED: &[u8] = b"the event loop's wait failed";

pub(crate) unsafe fn poller_new() -> i32 {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn poller_close(_p: i32) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn waker_new(_p: i32) -> i32 {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn poller_add_waker(_p: i32, _w: i32, _data: u64) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn waker_close(_w: i32) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn wake(_w: i32) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn waker_drain(_w: i32) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn watch(
    _p: i32,
    _fd: i32,
    _data: u64,
    _registered: bool,
    _want: u8,
    _kind: Kind,
) -> i32 {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn unwatch(_p: i32, _fd: i32) {
    sys::unsupported(WHAT)
}

pub(crate) unsafe fn fd_kind(_fd: i32) -> Kind {
    sys::unsupported(WHAT)
}

/// The event's bits (epoll's).
pub(crate) fn event_bits(ev: &Event, _kind: &mut Kind) -> u32 {
    ev.events
}

pub(crate) unsafe fn wait(_p: i32, _evs: &mut [Event; BATCH], _timeout: i32) -> i32 {
    sys::unsupported(WHAT)
}
