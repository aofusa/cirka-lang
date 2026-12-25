//! The platform layer on macOS, x86-64 and arm64, with libSystem
//! (05-runtime.md §12, ADR-258): its constants and structure layouts, the
//! functions only it has, and the portable functions of `sys` (`mod.rs`)
//! in their macOS form. Both architectures are LP64 and share every value
//! below. The values come from the SDK's headers, named at each group
//! (xnu `bsd/sys/*.h`, Libc and libpthread headers).
//!
//! What macOS does not have keeps its Linux name where the runtime asks
//! the same of it (`sigtimedwait`, `signalfd`: in kqueue's terms, ADR-269).

use core::ffi::{c_char, c_int, c_uint, c_void};

pub type size_t = usize;
pub type ssize_t = isize;
/// `pthread_t` is a pointer (`struct _opaque_pthread_t *`): the runtime
/// only stores and passes it.
pub type pthread_t = u64;
/// `sa_family_t` (`sys/_types/_sa_family_t.h`): one byte, after `sa_len`.
pub type sa_family_t = u8;
/// `mode_t` (`sys/_types/_mode_t.h`).
pub type mode_t = u16;

// ---- sys/mman.h ----
pub const PROT_NONE: c_int = 0;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const MAP_PRIVATE: c_int = 0x0002;
pub const MAP_ANONYMOUS: c_int = 0x1000;
/// Accepted and ignored by xnu: address space is never reserved.
pub const MAP_NORESERVE: c_int = 0x0040;
pub const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

// ---- sys/signal.h ----
pub const SIGILL: c_int = 4;
pub const SIGTRAP: c_int = 5;
pub const SIGFPE: c_int = 8;
pub const SIGBUS: c_int = 10;
pub const SIGSEGV: c_int = 11;
pub const SIGSYS: c_int = 12;
pub const SIGPIPE: c_int = 13;
pub const SIGUSR1: c_int = 30;
pub const SIGUSR2: c_int = 31;
pub const SA_ONSTACK: c_int = 0x0001;
pub const SA_SIGINFO: c_int = 0x0040;
pub const SS_DISABLE: c_int = 0x0004;
pub const SIG_BLOCK: c_int = 1;
pub const SIG_UNBLOCK: c_int = 2;
pub const SIG_SETMASK: c_int = 3;

// ---- pthread/pthread.h, unistd.h, time.h ----
pub const PTHREAD_CREATE_DETACHED: c_int = 2;
pub const SC_NPROCESSORS_ONLN: c_int = 58;
pub const CLOCK_REALTIME: c_int = 0;
pub const CLOCK_MONOTONIC: c_int = 6;

/// `pthread_attr_t` (`sys/_pthread/_pthread_types.h`, LP64: 8 + 56 bytes).
#[repr(C)]
pub struct pthread_attr_t {
    _sig: i64,
    _opaque: [u8; 56],
}

/// `pthread_mutex_t` (LP64: 8 + 56 bytes). Not all zero when
/// initialized: `PTHREAD_MUTEX_INITIALIZER` holds its signature.
#[repr(C)]
pub struct pthread_mutex_t {
    _sig: i64,
    _opaque: [u8; 56],
}

impl pthread_mutex_t {
    /// `PTHREAD_MUTEX_INITIALIZER` (`_PTHREAD_MUTEX_SIG_init`).
    pub const INIT: pthread_mutex_t = pthread_mutex_t {
        _sig: 0x32AA_ABA7,
        _opaque: [0; 56],
    };
}

/// `pthread_cond_t` (LP64: 8 + 40 bytes).
#[repr(C)]
pub struct pthread_cond_t {
    _sig: i64,
    _opaque: [u8; 40],
}

impl pthread_cond_t {
    /// `PTHREAD_COND_INITIALIZER` (`_PTHREAD_COND_SIG_init`).
    pub const INIT: pthread_cond_t = pthread_cond_t {
        _sig: 0x3CB0_B1BB,
        _opaque: [0; 40],
    };
}

/// `stack_t` (`sys/_types/_sigaltstack.h`): the size before the flags.
#[repr(C)]
pub struct stack_t {
    pub ss_sp: *mut c_void,
    pub ss_size: size_t,
    pub ss_flags: c_int,
}

/// `sigset_t` (`sys/_types/_sigset_t.h`): 32 bits, signal `s` is bit
/// `s - 1`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct sigset_t {
    pub bits: u32,
}

/// `struct sigaction` of the C library (`sys/signal.h`): the handler, the
/// mask, the flags (16 bytes; the kernel's `__sigaction` with its
/// trampoline is libSystem's business).
#[repr(C)]
pub struct sigaction_t {
    pub sa_sigaction: usize,
    pub sa_mask: sigset_t,
    pub sa_flags: c_int,
}

#[repr(C)]
pub struct timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

/// `siginfo_t` (`sys/signal.h`, 104 bytes): `si_addr` at offset 24.
#[repr(C)]
pub struct siginfo_t {
    pub si_signo: c_int,
    pub si_errno: c_int,
    pub si_code: c_int,
    pub si_pid: i32,
    pub si_uid: u32,
    pub si_status: c_int,
    pub si_addr: *mut c_void,
    _value: usize,
    _band: i64,
    _pad: [u64; 7],
}

// ---- sys/socket.h, netinet/in.h, netinet/tcp.h, sys/resource.h, fcntl.h ----
pub const AF_INET: c_int = 2;
pub const AF_INET6: c_int = 30;
pub const SOCK_STREAM: c_int = 1;
pub const SOCK_DGRAM: c_int = 2;
pub const SOL_SOCKET: c_int = 0xffff;
pub const SO_REUSEADDR: c_int = 0x0004;
pub const SO_REUSEPORT: c_int = 0x0200;
pub const SO_ERROR: c_int = 0x1007;
/// No `SIGPIPE` on a write to a closed socket (in place of Linux's
/// `MSG_NOSIGNAL`, set on every socket the runtime makes).
pub const SO_NOSIGPIPE: c_int = 0x1022;
/// No such flag: [`SO_NOSIGPIPE`] is set on the socket instead.
pub const MSG_NOSIGNAL: c_int = 0;
pub const MSG_PEEK: c_int = 0x2;
pub const MSG_DONTWAIT: c_int = 0x80;
pub const IPPROTO_TCP: c_int = 6;
pub const TCP_NODELAY: c_int = 0x01;
pub const F_GETFD: c_int = 1;
pub const F_SETFD: c_int = 2;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const FD_CLOEXEC: c_int = 1;
pub const O_RDONLY: c_int = 0x0000;
pub const O_WRONLY: c_int = 0x0001;
pub const O_RDWR: c_int = 0x0002;
pub const O_NONBLOCK: c_int = 0x0004;
pub const O_APPEND: c_int = 0x0008;
pub const O_CREAT: c_int = 0x0200;
pub const O_TRUNC: c_int = 0x0400;
pub const O_CLOEXEC: c_int = 0x0100_0000;
pub const RLIMIT_NOFILE: c_int = 8;
/// `OPEN_MAX` (`sys/syslimits.h`): `setrlimit(RLIMIT_NOFILE)` rejects a
/// larger soft limit with `EINVAL`.
pub const FD_LIMIT_CAP: u64 = 10240;

/// `struct sockaddr_storage` (128 bytes): the length byte, the family
/// byte, then the rest.
#[repr(C, align(8))]
pub struct sockaddr_storage {
    pub len: u8,
    pub family: sa_family_t,
    pub data: [u8; 126],
}

#[repr(C)]
pub struct sockaddr_in {
    pub sin_len: u8,
    pub sin_family: sa_family_t,
    /// Network byte order.
    pub sin_port: u16,
    pub sin_addr: [u8; 4],
    pub sin_zero: [u8; 8],
}

#[repr(C)]
pub struct sockaddr_in6 {
    pub sin6_len: u8,
    pub sin6_family: sa_family_t,
    /// Network byte order.
    pub sin6_port: u16,
    pub sin6_flowinfo: u32,
    pub sin6_addr: [u8; 16],
    pub sin6_scope_id: u32,
}

#[repr(C)]
pub struct rlimit {
    pub rlim_cur: u64,
    pub rlim_max: u64,
}

/// `struct addrinfo` (`netdb.h`): on BSD the canonical name comes before
/// the address.
#[repr(C)]
pub struct addrinfo {
    pub ai_flags: c_int,
    pub ai_family: c_int,
    pub ai_socktype: c_int,
    pub ai_protocol: c_int,
    pub ai_addrlen: u32,
    pub ai_canonname: *mut c_char,
    pub ai_addr: *mut sockaddr_storage,
    pub ai_next: *mut addrinfo,
}

// ---- processes, signals, files (sys/wait.h, spawn.h, poll.h, sys/stat.h) ----
pub const WNOHANG: c_int = 1;
pub const POSIX_SPAWN_SETSIGDEF: i16 = 0x04;
pub const POSIX_SPAWN_SETSIGMASK: i16 = 0x08;
/// The child keeps only the descriptors the file actions name (`spawn.h`,
/// Apple's extension).
pub const POSIX_SPAWN_CLOEXEC_DEFAULT: i16 = 0x4000;
pub const POLLIN: i16 = 0x001;
pub const POLLOUT: i16 = 0x004;
pub const POLLERR: i16 = 0x008;
pub const POLLHUP: i16 = 0x010;
pub const S_IFMT: mode_t = 0o170000;
pub const S_IFREG: mode_t = 0o100000;
pub const S_IFDIR: mode_t = 0o040000;
pub const S_IFLNK: mode_t = 0o120000;

/// `posix_spawn_file_actions_t` is a pointer that `_init` allocates.
#[repr(C)]
pub struct posix_spawn_file_actions_t {
    _p: *mut c_void,
}

/// `posix_spawnattr_t` is a pointer that `_init` allocates.
#[repr(C)]
pub struct posix_spawnattr_t {
    _p: *mut c_void,
}

/// `struct stat` with 64-bit inodes (`sys/stat.h`,
/// `__DARWIN_STRUCT_STAT64`, 144 bytes). The time fields keep the names
/// of Linux's (`st_mtime`, `st_mtime_nsec`): a `timespec` is two words.
#[repr(C)]
pub struct stat_t {
    pub st_dev: i32,
    pub st_mode: mode_t,
    pub st_nlink: u16,
    pub st_ino: u64,
    pub st_uid: u32,
    pub st_gid: u32,
    pub st_rdev: i32,
    _pad0: i32,
    pub st_atime: i64,
    pub st_atime_nsec: i64,
    pub st_mtime: i64,
    pub st_mtime_nsec: i64,
    pub st_ctime: i64,
    pub st_ctime_nsec: i64,
    pub st_birthtime: i64,
    pub st_birthtime_nsec: i64,
    pub st_size: i64,
    pub st_blocks: i64,
    pub st_blksize: i32,
    pub st_flags: u32,
    pub st_gen: u32,
    _lspare: i32,
    _qspare: [i64; 2],
}

/// `struct dirent` with 64-bit inodes (`sys/dirent.h`,
/// `__DARWIN_STRUCT_DIRENTRY`: the name starts at byte 21).
#[repr(C)]
pub struct dirent {
    pub d_ino: u64,
    pub d_seekoff: u64,
    pub d_reclen: u16,
    pub d_namlen: u16,
    pub d_type: u8,
    pub d_name: [c_char; 1024],
}

#[repr(C)]
pub struct pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

// The sizes and the offsets the C library depends on (BUG-0025).
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<pthread_attr_t>() == 64);
    assert!(size_of::<pthread_mutex_t>() == 64);
    assert!(size_of::<pthread_cond_t>() == 48);
    assert!(size_of::<stack_t>() == 24);
    assert!(size_of::<sigaction_t>() == 16);
    assert!(size_of::<sigset_t>() == 4);
    assert!(size_of::<timespec>() == 16);
    assert!(size_of::<siginfo_t>() == 104);
    assert!(offset_of!(siginfo_t, si_addr) == 24);
    assert!(size_of::<sockaddr_storage>() == 128);
    assert!(size_of::<sockaddr_in>() == 16);
    assert!(size_of::<sockaddr_in6>() == 28);
    assert!(size_of::<rlimit>() == 16);
    assert!(size_of::<addrinfo>() == 48);
    assert!(offset_of!(addrinfo, ai_canonname) == 24);
    assert!(offset_of!(addrinfo, ai_addr) == 32);
    assert!(size_of::<posix_spawn_file_actions_t>() == 8);
    assert!(size_of::<posix_spawnattr_t>() == 8);
    assert!(size_of::<stat_t>() == 144);
    assert!(offset_of!(stat_t, st_ino) == 8);
    assert!(offset_of!(stat_t, st_mtime) == 48);
    assert!(offset_of!(stat_t, st_size) == 96);
    assert!(size_of::<dirent>() == 1048);
    assert!(offset_of!(dirent, d_name) == 21);
    assert!(size_of::<pollfd>() == 8);
};

unsafe extern "C" {
    fn __error() -> *mut c_int;
    fn getentropy(buf: *mut c_void, n: size_t) -> c_int;
    fn _NSGetEnviron() -> *mut *const *const c_char;
    fn pipe(fds: *mut c_int) -> c_int;
    fn accept(fd: c_int, addr: *mut sockaddr_storage, len: *mut u32) -> c_int;
    fn sigpending(set: *mut sigset_t) -> c_int;
    fn sigwait(set: *const sigset_t, sig: *mut c_int) -> c_int;
    pub fn read(fd: c_int, buf: *mut c_void, n: size_t) -> ssize_t;
    pub fn write(fd: c_int, buf: *const c_void, n: size_t) -> ssize_t;
    pub fn send(fd: c_int, buf: *const c_void, n: size_t, flags: c_int) -> ssize_t;
    pub fn sendto(
        fd: c_int,
        buf: *const c_void,
        n: size_t,
        flags: c_int,
        addr: *const sockaddr_storage,
        len: u32,
    ) -> ssize_t;
    pub fn recvfrom(
        fd: c_int,
        buf: *mut c_void,
        n: size_t,
        flags: c_int,
        addr: *mut sockaddr_storage,
        len: *mut u32,
    ) -> ssize_t;
    pub fn poll(fds: *mut pollfd, n: c_uint, timeout: c_int) -> c_int;
    /// Names `fd` for a child of `POSIX_SPAWN_CLOEXEC_DEFAULT`, which then
    /// keeps it as it is (`spawn.h`).
    pub fn posix_spawn_file_actions_addinherit_np(
        a: *mut posix_spawn_file_actions_t,
        fd: c_int,
    ) -> c_int;
}

// The functions of `struct stat` and `struct dirent`: on x86-64 the
// 64-bit inode variants have their own symbols (`$INODE64`), on arm64
// they are the only ones.
#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    #[link_name = "fstat$INODE64"]
    pub fn fstat(fd: c_int, st: *mut stat_t) -> c_int;
    #[link_name = "stat$INODE64"]
    pub fn stat(path: *const c_char, st: *mut stat_t) -> c_int;
    #[link_name = "lstat$INODE64"]
    pub fn lstat(path: *const c_char, st: *mut stat_t) -> c_int;
    #[link_name = "opendir$INODE64"]
    pub fn opendir(path: *const c_char) -> *mut c_void;
    #[link_name = "readdir$INODE64"]
    pub fn readdir(dir: *mut c_void) -> *mut dirent;
}

#[cfg(not(target_arch = "x86_64"))]
unsafe extern "C" {
    pub fn fstat(fd: c_int, st: *mut stat_t) -> c_int;
    pub fn stat(path: *const c_char, st: *mut stat_t) -> c_int;
    pub fn lstat(path: *const c_char, st: *mut stat_t) -> c_int;
    pub fn opendir(path: *const c_char) -> *mut c_void;
    pub fn readdir(dir: *mut c_void) -> *mut dirent;
}

// ---- the portable surface of `sys` in its macOS form (mod.rs) ----

impl sigset_t {
    /// No signal.
    pub const EMPTY: sigset_t = sigset_t { bits: 0 };
    /// Every signal.
    pub const FULL: sigset_t = sigset_t { bits: !0 };

    /// The signals of `mask`: bit `s - 1` for the signal `s` (macOS has
    /// signals 1 to 31; the higher bits are dropped).
    pub fn from_mask(mask: u64) -> sigset_t {
        sigset_t { bits: mask as u32 }
    }

    /// Adds the signal `sig` (1 to 31).
    pub fn add(&mut self, sig: c_int) {
        self.bits |= 1 << (sig - 1);
    }

    /// Removes the signal `sig` (1 to 31).
    pub fn remove(&mut self, sig: c_int) {
        self.bits &= !(1u32 << (sig - 1));
    }

    /// Whether the set holds the signal `sig` (1 to 31).
    pub fn contains(&self, sig: c_int) -> bool {
        self.bits & (1 << (sig - 1)) != 0
    }
}

impl sigaction_t {
    /// The action `handler` (an address, or `SIG_DFL` 0 / `SIG_IGN` 1)
    /// with `flags` and an empty mask.
    pub fn new(handler: usize, flags: c_int) -> sigaction_t {
        sigaction_t {
            sa_sigaction: handler,
            sa_mask: sigset_t::EMPTY,
            sa_flags: flags,
        }
    }
}

/// The address of the calling thread's `errno` (`__error`).
#[inline(always)]
pub fn errno_location() -> *mut c_int {
    // SAFETY: always valid in a thread of the process.
    unsafe { __error() }
}

/// The error number `e` of macOS in the numbering the runtime and the
/// programs use, Linux's (ADR-259): a permutation of all values
/// (`darwin_errno.rs`, ADR-273), so that [`os_errno`] undoes it exactly.
#[inline]
pub fn linux_errno(e: c_int) -> c_int {
    super::darwin_errno::to_linux(e)
}

/// The inverse of [`linux_errno`]: a Linux error number as macOS's.
#[inline]
pub fn os_errno(e: c_int) -> c_int {
    super::darwin_errno::to_darwin(e)
}

/// Fills `n` bytes at `buf` from the kernel's generator (`getentropy`,
/// at most 256 bytes a call): `n`, or `-1` with `errno`.
///
/// # Safety
/// `buf` must be writable for `n` bytes.
pub unsafe fn random_bytes(buf: *mut c_void, n: size_t) -> ssize_t {
    let mut done = 0;
    while done < n {
        let k = (n - done).min(256);
        // SAFETY: inside the caller's buffer.
        if unsafe { getentropy((buf as *mut u8).add(done) as *mut c_void, k) } != 0 {
            return -1;
        }
        done += k;
    }
    n as ssize_t
}

/// Makes `fd` close-on-exec and, with `nonblock`, non-blocking: 0, or
/// `-1` with `errno`.
///
/// # Safety
/// A plain system call on the caller's descriptor.
unsafe fn set_flags(fd: c_int, nonblock: bool) -> c_int {
    // SAFETY: fcntl on the caller's descriptor.
    unsafe {
        if super::fcntl(fd, F_SETFD, FD_CLOEXEC) < 0 {
            return -1;
        }
        if nonblock {
            let fl = super::fcntl(fd, F_GETFL);
            if fl < 0 || super::fcntl(fd, F_SETFL, fl | O_NONBLOCK) < 0 {
                return -1;
            }
        }
    }
    0
}

/// A pipe whose two ends are close-on-exec (`pipe`, then `fcntl`: macOS
/// has no `pipe2`). A process spawned by another thread between the two
/// calls would inherit the ends, but the runtime spawns with
/// `POSIX_SPAWN_CLOEXEC_DEFAULT` (`os.rs`, ADR-268): its children keep only
/// the descriptors they are given. (C code that forks may still see them.)
///
/// # Safety
/// `fds` must be writable for two descriptors.
pub unsafe fn pipe_cloexec(fds: *mut c_int) -> c_int {
    // SAFETY: forwarded; the two new descriptors are ours.
    unsafe {
        if pipe(fds) < 0 {
            return -1;
        }
        if set_flags(*fds, false) < 0 || set_flags(*fds.add(1), false) < 0 {
            let e = *errno_location();
            super::close(*fds);
            super::close(*fds.add(1));
            *errno_location() = e;
            return -1;
        }
    }
    0
}

/// Sets up a new socket as Linux's `SOCK_NONBLOCK | SOCK_CLOEXEC` and
/// `MSG_NOSIGNAL` would: the descriptor, or `-1` with `errno` (and the
/// descriptor closed).
///
/// # Safety
/// `fd` must be a new socket of the caller's.
unsafe fn setup_socket(fd: c_int) -> c_int {
    if fd < 0 {
        return fd;
    }
    let one: c_int = 1;
    // SAFETY: calls on the caller's new socket.
    unsafe {
        if set_flags(fd, true) < 0
            || super::setsockopt(
                fd,
                SOL_SOCKET,
                SO_NOSIGPIPE,
                &one as *const c_int as *const c_void,
                4,
            ) < 0
        {
            let e = *errno_location();
            super::close(fd);
            *errno_location() = e;
            return -1;
        }
    }
    fd
}

/// A non-blocking, close-on-exec socket without `SIGPIPE`: the
/// descriptor, or `-1` with `errno`.
///
/// # Safety
/// A plain system call.
pub unsafe fn socket_nonblock(domain: c_int, ty: c_int, proto: c_int) -> c_int {
    // SAFETY: forwarded.
    unsafe { setup_socket(super::socket(domain, ty, proto)) }
}

/// Accepts a connection as a non-blocking, close-on-exec socket without
/// `SIGPIPE`, without its address: the descriptor, or `-1` with `errno`.
///
/// # Safety
/// A plain system call.
pub unsafe fn accept_nonblock(fd: c_int) -> c_int {
    // SAFETY: forwarded; no address is returned.
    unsafe { setup_socket(accept(fd, core::ptr::null_mut(), core::ptr::null_mut())) }
}

/// Transparent huge pages: nothing to ask for on macOS.
///
/// # Safety
/// None (the range is not touched).
pub unsafe fn advise_hugepage(_p: *mut c_void, _len: size_t) {}

/// The environment of the process (`_NSGetEnviron`).
pub fn environ_ptr() -> *const *const c_char {
    // SAFETY: libSystem's pointer to `environ`, always valid.
    unsafe { *_NSGetEnviron() }
}

/// The size of a thread's stack as `pthread_attr_setstacksize` takes it:
/// a multiple of the page size (16 KiB on arm64), else the call fails.
pub const fn stack_size(size: usize) -> usize {
    (size + 0x3fff) & !0x3fff
}

// ---- sys/event.h: kqueue ----
pub const EVFILT_READ: i16 = -1;
pub const EVFILT_WRITE: i16 = -2;
pub const EVFILT_SIGNAL: i16 = -6;
pub const EVFILT_USER: i16 = -10;
pub const EV_ADD: u16 = 0x0001;
pub const EV_DELETE: u16 = 0x0002;
pub const EV_ONESHOT: u16 = 0x0010;
pub const EV_CLEAR: u16 = 0x0020;
pub const EV_RECEIPT: u16 = 0x0040;
pub const EV_OOBAND: u16 = 0x2000;
pub const EV_ERROR: u16 = 0x4000;
pub const EV_EOF: u16 = 0x8000;
/// `EVFILT_USER`: trigger the event.
pub const NOTE_TRIGGER: u32 = 0x0100_0000;
/// `fcntl`: no `SIGPIPE` on a write to this pipe whose reader is gone
/// (`fcntl.h`), `EPIPE` instead.
pub const F_SETNOSIGPIPE: c_int = 73;

/// `struct kevent` (`sys/event.h`, LP64: 32 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct kevent_t {
    pub ident: usize,
    pub filter: i16,
    pub flags: u16,
    pub fflags: u32,
    pub data: isize,
    pub udata: u64,
}

impl kevent_t {
    /// An entry of a change list.
    pub const fn new(ident: usize, filter: i16, flags: u16, fflags: u32, udata: u64) -> kevent_t {
        kevent_t {
            ident,
            filter,
            flags,
            fflags,
            data: 0,
            udata,
        }
    }

    /// An empty entry of an event list.
    pub const EMPTY: kevent_t = kevent_t::new(0, 0, 0, 0, 0);
}

const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<kevent_t>() == 32);
    assert!(offset_of!(kevent_t, fflags) == 12);
    assert!(offset_of!(kevent_t, udata) == 24);
};

unsafe extern "C" {
    pub fn kqueue() -> c_int;
    pub fn kevent(
        kq: c_int,
        changes: *const kevent_t,
        nchanges: c_int,
        events: *mut kevent_t,
        nevents: c_int,
        timeout: *const timespec,
    ) -> c_int;
}

/// A new kqueue, close-on-exec: the descriptor, or `-1` with `errno`.
///
/// # Safety
/// A plain system call.
pub unsafe fn kqueue_cloexec() -> c_int {
    // SAFETY: plain system calls on the new descriptor.
    unsafe {
        let kq = kqueue();
        if kq >= 0 && set_flags(kq, false) < 0 {
            let e = *errno_location();
            super::close(kq);
            *errno_location() = e;
            return -1;
        }
        kq
    }
}

/// Applies the changes `ch` to the kqueue `kq` with a receipt for each
/// (`EV_RECEIPT`), so that no pending event is taken and nothing waits:
/// the result of each change goes to `out` (`data` 0, or its `errno`).
/// 0, or `-1` with `errno` when the call itself failed.
///
/// # Safety
/// `kq` must be a kqueue; `out` as long as `ch`.
pub unsafe fn kevent_apply(kq: c_int, ch: &mut [kevent_t], out: &mut [kevent_t]) -> c_int {
    for c in ch.iter_mut() {
        c.flags |= EV_RECEIPT;
    }
    let zero = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: valid lists of their lengths; a zero timeout.
    let n = unsafe {
        kevent(
            kq,
            ch.as_ptr(),
            ch.len() as c_int,
            out.as_mut_ptr(),
            out.len() as c_int,
            &zero,
        )
    };
    if n < 0 { -1 } else { 0 }
}

/// The signal of `set` that `sigpending` shows for the calling thread, if
/// any (the lowest). XNU keeps pending signals per thread and `sigpending`
/// shows only the caller's: a signal sent to the process may be pending on
/// another thread (BUG-0181), so this only finds what is surely there.
fn pending_of(set: &sigset_t) -> Option<c_int> {
    let mut pending = sigset_t::EMPTY;
    // SAFETY: a valid out pointer.
    if unsafe { sigpending(&mut pending) } < 0 {
        return None;
    }
    let both = pending.bits & set.bits;
    if both == 0 {
        None
    } else {
        Some(both.trailing_zeros() as c_int + 1)
    }
}

/// Takes one signal of `set` with `sigwait`: the signal, or `-1` with
/// `errno`. XNU's `sigwait` takes a signal of `set` pending on any thread
/// of the process (`__sigwait` in bsd/kern/kern_sig.c scans `p_uthlist`),
/// and waits only if none is. A handler that ran meanwhile (the no-op one
/// of [`watch_ignored`] on a thread that does not block the signal, for
/// one) ends the wait with EINTR, which Darwin's `sigwait` turns into 0
/// with no signal: the wait is made again (round 2a-5).
///
/// # Safety
/// The signals of `set` blocked in the calling thread.
pub unsafe fn sigwait_one(set: &sigset_t) -> c_int {
    loop {
        let mut sig: c_int = 0;
        // SAFETY: valid pointers.
        let r = unsafe { sigwait(set, &mut sig) };
        if r == 4 || (r == 0 && sig == 0) {
            continue; // EINTR
        }
        if r != 0 {
            // SAFETY: this thread's errno.
            unsafe { *errno_location() = r };
            return -1;
        }
        return sig;
    }
}

/// Darwin's signals whose default action is to ignore them (`sigprop` of
/// kern_sig.c: SIGURG, SIGCHLD, SIGIO, SIGWINCH, SIGINFO; not SIGCONT,
/// which XNU keeps pending).
const DEFAULT_IGNORED: u32 = (1 << 15) | (1 << 19) | (1 << 22) | (1 << 27) | (1 << 28);

/// `SA_RESTART` (`sys/signal.h`).
const SA_RESTART: c_int = 0x0002;

/// Serializes the runtime's changes of signal actions: [`take_reported`],
/// the watches of [`watch_ignored`] and [`set_signal_action`].
static ACTIONS: crate::sync::SpinLock = crate::sync::SpinLock::new();

/// Holds [`ACTIONS`] for a test that forks while other threads run, so
/// that the child does not find it held by a thread it lacks (FEAT-0053).
#[cfg(test)]
pub fn lock_signal_actions() -> crate::sync::SpinGuard<'static> {
    ACTIONS.lock()
}

/// Per signal, the number of watches of a signal of [`DEFAULT_IGNORED`]
/// ([`watch_ignored`]).
static KEEP_COUNT: [core::sync::atomic::AtomicU32; 32] =
    [const { core::sync::atomic::AtomicU32::new(0) }; 32];

/// The signals whose `SIG_DFL` [`keep_pending`] stands in for.
static KEEP_INSTALLED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// The no-op handler that stands in for `SIG_DFL` of a watched signal
/// ignored by default: XNU discards such a signal when it is sent, even
/// while it is blocked (`p_sigignore`), where Linux keeps a blocked one
/// pending. It runs on a thread that does not block the signal (one made
/// before the watch, for one), and then does nothing; a wait it ends with
/// EINTR is made again (round 2a-5).
extern "C" fn keep_pending(_sig: c_int) {}

/// Starts a watch of the signals of `set`, so that XNU keeps those ignored
/// by default pending, as Linux keeps them while they are blocked: the
/// first watch of one whose action is `SIG_DFL` installs [`keep_pending`]
/// (`SA_RESTART`) (05-runtime.md §12, ADR-276). Returns the signals it
/// counted, for [`unwatch_ignored`].
fn watch_ignored(set: &sigset_t) -> u32 {
    use core::sync::atomic::Ordering::Relaxed;
    let mask = set.bits & DEFAULT_IGNORED;
    if mask == 0 {
        return 0;
    }
    let _g = ACTIONS.lock();
    for sig in 1..32 {
        let bit = 1u32 << (sig - 1);
        if mask & bit == 0 || KEEP_COUNT[sig as usize].fetch_add(1, Relaxed) != 0 {
            continue;
        }
        // SAFETY: `old` is written by sigaction; the action installed is a
        // handler that does nothing.
        unsafe {
            let mut old: sigaction_t = core::mem::zeroed();
            if super::sigaction(sig, core::ptr::null(), &mut old) == 0 && old.sa_sigaction == 0 {
                let act = sigaction_t::new(keep_pending as *const () as usize, SA_RESTART);
                if super::sigaction(sig, &act, core::ptr::null_mut()) == 0 {
                    KEEP_INSTALLED.fetch_or(bit, Relaxed);
                }
            }
        }
    }
    mask
}

/// `cirka_os_signal_action` on macOS: sets the action of `sig` to
/// `handler` (`SIG_DFL` 0 or `SIG_IGN` 1) under the lock of the runtime's
/// changes of actions ([`ACTIONS`]), so that a take ([`take_reported`])
/// cannot put the old action back over the new one. `SIG_DFL` of a
/// watched signal ignored by default installs [`keep_pending`] in its
/// place, as the watch did ([`watch_ignored`]), and the last watch puts
/// `SIG_DFL` back. 0, or `-1` with `errno`.
///
/// # Safety
/// `handler` must be `SIG_DFL` or `SIG_IGN`.
pub unsafe fn set_signal_action(sig: c_int, handler: usize) -> c_int {
    use core::sync::atomic::Ordering::Relaxed;
    let _g = ACTIONS.lock();
    let bit = if (1..32).contains(&sig) {
        1u32 << (sig - 1)
    } else {
        0
    };
    let keep =
        handler == 0 && bit & DEFAULT_IGNORED != 0 && KEEP_COUNT[sig as usize].load(Relaxed) != 0;
    let act = if keep {
        sigaction_t::new(keep_pending as *const () as usize, SA_RESTART)
    } else {
        sigaction_t::new(handler, 0)
    };
    // SAFETY: guaranteed by the caller.
    let r = unsafe { super::sigaction(sig, &act, core::ptr::null_mut()) };
    if r == 0 && bit != 0 {
        if keep {
            KEEP_INSTALLED.fetch_or(bit, Relaxed);
        } else {
            KEEP_INSTALLED.fetch_and(!bit, Relaxed);
        }
    }
    r
}

/// Ends the watches that [`watch_ignored`] returned `mask` for: the last
/// watch of a signal puts `SIG_DFL` back where [`keep_pending`] still
/// stands in for it.
fn unwatch_ignored(mask: u32) {
    use core::sync::atomic::Ordering::Relaxed;
    if mask == 0 {
        return;
    }
    let _g = ACTIONS.lock();
    for sig in 1..32 {
        let bit = 1u32 << (sig - 1);
        if mask & bit == 0 || KEEP_COUNT[sig as usize].fetch_sub(1, Relaxed) != 1 {
            continue;
        }
        if KEEP_INSTALLED.fetch_and(!bit, Relaxed) & bit == 0 {
            continue;
        }
        // SAFETY: `old` is written by sigaction; `SIG_DFL` is put back only
        // over the runtime's own handler.
        unsafe {
            let mut old: sigaction_t = core::mem::zeroed();
            if super::sigaction(sig, core::ptr::null(), &mut old) == 0
                && old.sa_sigaction == keep_pending as *const () as usize
            {
                let dfl = sigaction_t::new(0, 0);
                super::sigaction(sig, &dfl, core::ptr::null_mut());
            }
        }
    }
}

/// The signal descriptors ([`signalfd`]) that watch a signal ignored by
/// default: the kqueue in the high half, the signals of
/// [`watch_ignored`] in the low half; 0 is a free entry. [`fd_closing`]
/// ends their watches.
static WATCHING_FDS: [core::sync::atomic::AtomicU64; 64] =
    [const { core::sync::atomic::AtomicU64::new(0) }; 64];

/// Records that the signal descriptor `kq` holds the watches `mask`. With
/// no free entry the watches are kept for good (the no-op handler stays).
fn remember_watches(kq: c_int, mask: u32) {
    use core::sync::atomic::Ordering::AcqRel;
    if mask == 0 {
        return;
    }
    let word = ((kq as u64) << 32) | u64::from(mask);
    for e in &WATCHING_FDS {
        if e.compare_exchange(0, word, AcqRel, core::sync::atomic::Ordering::Relaxed)
            .is_ok()
        {
            return;
        }
    }
}

/// Called before the runtime closes the descriptor `fd` (`net.rs`): when it
/// is a signal descriptor that watches signals ignored by default, their
/// watches end ([`unwatch_ignored`]).
pub fn fd_closing(fd: c_int) {
    use core::sync::atomic::Ordering::{AcqRel, Acquire, Relaxed};
    if fd < 0 {
        return;
    }
    for e in &WATCHING_FDS {
        let w = e.load(Acquire);
        if w != 0 && (w >> 32) as c_int == fd && e.compare_exchange(w, 0, AcqRel, Relaxed).is_ok() {
            unwatch_ignored(w as u32);
            return;
        }
    }
}

/// `SA_NOCLDSTOP` and `SA_NOCLDWAIT` (`sys/signal.h`): the flags of an
/// action that XNU reads for `SIGCHLD` only.
const SA_NOCLDSTOP: c_int = 0x0008;
const SA_NOCLDWAIT: c_int = 0x0020;

/// The signals that [`take_reported`] takes with `SIG_DFL` rather than
/// `SIG_IGN`: those whose default action is to ignore them
/// ([`DEFAULT_IGNORED`]), and SIGCONT. For them `SIG_DFL` discards the
/// pending instances too (`sigprop` `SA_IGNORE`), and kills nothing.
/// `SIG_IGN` on SIGCHLD would set `P_NOCLDWAIT` (`setsigvec`), and a child
/// that ends meanwhile would be reaped by the system (`kern_exit.c`): its
/// `waitpid` would fail with ECHILD (round 2a-5, ADR-276).
const TAKE_WITH_DFL: u32 = DEFAULT_IGNORED | (1 << 18);

/// Takes the pending instances of `sig`, which a kqueue reported as sent to
/// the process (`EVFILT_SIGNAL`), so that they do not act once unblocked,
/// as a read of Linux's signal descriptor takes its pending signal. XNU
/// discards the pending instances of a signal, on every thread, when its
/// action becomes one that ignores it (`setsigvec` and `clear_procsiglist`
/// in bsd/kern/kern_sig.c, as POSIX asks), so the action is set to one and
/// put back at once: `SIG_DFL` for the signals of [`TAKE_WITH_DFL`],
/// `SIG_IGN` for the others, which `SIG_DFL` would let kill the process.
/// The `SIGCHLD` flags stay as they were, so that `P_NOCLDWAIT` does not
/// change. A signal whose action is already `SIG_IGN` has no pending
/// instance, and is left alone. It never waits, and needs no `sigpending`,
/// which shows only the calling thread's signals (BUG-0181, ADR-276). A
/// signal sent in between is discarded and reported by the kqueue, as if
/// it were sent before the take.
///
/// # Safety
/// `sig` blocked in the calling thread.
unsafe fn take_reported(sig: c_int) {
    if !(1..32).contains(&sig) {
        return;
    }
    let handler = if TAKE_WITH_DFL & (1u32 << (sig - 1)) != 0 {
        0
    } else {
        1
    };
    let _g = ACTIONS.lock();
    // SAFETY: `old` is written by sigaction and put back as it was.
    unsafe {
        let mut old: sigaction_t = core::mem::zeroed();
        if super::sigaction(sig, core::ptr::null(), &mut old) != 0 || old.sa_sigaction == 1 {
            return;
        }
        let tmp = sigaction_t::new(handler, old.sa_flags & (SA_NOCLDSTOP | SA_NOCLDWAIT));
        if super::sigaction(sig, &tmp, core::ptr::null_mut()) == 0 {
            super::sigaction(sig, &old, core::ptr::null_mut());
        }
    }
}

/// Nanoseconds of the monotonic clock.
fn now_ns() -> i64 {
    let mut ts = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid out pointer.
    unsafe { super::clock_gettime(CLOCK_MONOTONIC, &mut ts) };
    ts.tv_sec * 1_000_000_000 + ts.tv_nsec
}

/// A kqueue that reports every signal of `set` sent to the process from
/// now on (`EVFILT_SIGNAL`, also for a blocked signal): the descriptor,
/// or `-1` with `errno`. One `kevent` call adds them all.
///
/// # Safety
/// A plain system call.
pub unsafe fn signal_kqueue(set: &sigset_t) -> c_int {
    // SAFETY: the new kqueue; lists of their lengths.
    unsafe {
        let kq = kqueue_cloexec();
        if kq < 0 {
            return -1;
        }
        let mut ch = [kevent_t::EMPTY; 31];
        let mut n = 0;
        for sig in 1..32 {
            if set.contains(sig) {
                ch[n] = kevent_t::new(sig as usize, EVFILT_SIGNAL, EV_ADD | EV_CLEAR, 0, 0);
                n += 1;
            }
        }
        let mut out = [kevent_t::EMPTY; 31];
        let mut failed = 0;
        if kevent_apply(kq, &mut ch[..n], &mut out[..n]) < 0 {
            failed = *errno_location();
        } else if let Some(o) = out[..n].iter().find(|o| o.data != 0) {
            failed = o.data as c_int;
        }
        if failed != 0 {
            super::close(kq);
            *errno_location() = failed;
            return -1;
        }
        kq
    }
}

/// `sigtimedwait` for what the runtime asks of it (macOS has none):
/// takes a signal of `set` and returns its number (`info` gets it), or
/// fails with `EAGAIN` once `timeout` passed (null: waits for ever).
///
/// With a time limit, a kqueue reports the signals of `set` sent from
/// before the first look at the calling thread's pending ones; a reported
/// signal is taken with [`take_reported`]. No wait without a time limit
/// stands in for one with it (ADR-269, ADR-273). While it waits, the
/// signals of `set` ignored by default stay pending ([`watch_ignored`]):
/// a plain `sigwait` would never see them otherwise.
///
/// # Safety
/// Valid pointers; the signals of `set` blocked in the calling thread.
pub unsafe fn sigtimedwait(
    set: *const sigset_t,
    info: *mut siginfo_t,
    timeout: *const timespec,
) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let set = &*set;
        let watched = watch_ignored(set);
        let sig = if timeout.is_null() {
            sigwait_one(set)
        } else {
            timed_wait(set, &*timeout)
        };
        let e = *errno_location();
        unwatch_ignored(watched);
        *errno_location() = e;
        if sig > 0 && !info.is_null() {
            (*info).si_signo = sig;
        }
        sig
    }
}

/// The wait of `sigtimedwait` with a time limit.
///
/// # Safety
/// As for `sigtimedwait`.
unsafe fn timed_wait(set: &sigset_t, timeout: &timespec) -> c_int {
    // SAFETY: the kqueue is ours and closed before returning.
    unsafe {
        let kq = signal_kqueue(set);
        if kq < 0 {
            return -1;
        }
        let deadline = now_ns()
            .saturating_add(timeout.tv_sec.saturating_mul(1_000_000_000))
            .saturating_add(timeout.tv_nsec);
        // A signal pending on this thread (`raise`, `pthread_kill`) from
        // before the kqueue: `sigwait` returns at once.
        let r = if pending_of(set).is_some() {
            sigwait_one(set)
        } else {
            loop {
                let left = deadline - now_ns();
                if left <= 0 {
                    *errno_location() = 35; // EAGAIN
                    break -1;
                }
                let ts = timespec {
                    tv_sec: left / 1_000_000_000,
                    tv_nsec: left % 1_000_000_000,
                };
                let mut ev = kevent_t::EMPTY;
                let n = kevent(kq, core::ptr::null(), 0, &mut ev, 1, &ts);
                if n < 0 {
                    if *errno_location() == 4 {
                        continue; // EINTR
                    }
                    break -1;
                }
                if n == 0 {
                    *errno_location() = 35; // EAGAIN
                    break -1;
                }
                if ev.filter == EVFILT_SIGNAL {
                    let sig = ev.ident as c_int;
                    take_reported(sig);
                    break sig;
                }
            }
        };
        let e = *errno_location();
        super::close(kq);
        *errno_location() = e;
        r
    }
}

// ---- signalfd in kqueue's terms (ADR-269) ----

/// No flags: the descriptor of [`signalfd`] is always close-on-exec, and
/// its reads never wait.
pub const SFD_NONBLOCK: c_int = 0;
pub const SFD_CLOEXEC: c_int = 0;

/// The identifier of the `EVFILT_USER` event that stands for signal `sig`
/// pending when a [`signalfd`] starts.
const PENDING_IDENT: usize = 0x5100;

/// Linux's `signalfd` for what the runtime asks of it (`os.rs`): a kqueue
/// that reports the signals of `mask` sent to the process
/// ([`signal_kqueue`]), read with [`signalfd_read`]. The signals stay
/// blocked, as with Linux's, and those ignored by default stay pending
/// until the descriptor is closed ([`watch_ignored`], [`fd_closing`]).
///
/// A signal already pending on the calling thread when it starts is taken
/// at once ([`take_reported`]) and reported by a one-shot `EVFILT_USER`
/// event of the kqueue: no signal is sent again, which could leave a
/// second instance pending on another thread (review item E). The kqueue
/// is made before the look at the pending signals, so that a signal sent
/// in between is not lost: it is reported twice then, and the read drops
/// the second report ([`signalfd_read`]). The descriptor, or `-1` with
/// `errno`.
///
/// # Safety
/// `mask` must be valid; its signals blocked in the calling thread.
pub unsafe fn signalfd(_fd: c_int, mask: *const sigset_t, _flags: c_int) -> c_int {
    // SAFETY: guaranteed by the caller; the new kqueue is ours.
    unsafe {
        let set = &*mask;
        let watched = watch_ignored(set);
        let kq = signal_kqueue(set);
        if kq < 0 {
            let e = *errno_location();
            unwatch_ignored(watched);
            *errno_location() = e;
            return -1;
        }
        let mut pending = sigset_t::EMPTY;
        if sigpending(&mut pending) < 0 {
            pending = sigset_t::EMPTY;
        }
        let mut ch = [kevent_t::EMPTY; 31];
        let mut n = 0;
        for sig in 1..32 {
            if set.contains(sig) && pending.contains(sig) {
                take_reported(sig);
                ch[n] = kevent_t::new(
                    PENDING_IDENT + sig as usize,
                    EVFILT_USER,
                    EV_ADD | EV_ONESHOT,
                    NOTE_TRIGGER,
                    0,
                );
                n += 1;
            }
        }
        let mut out = [kevent_t::EMPTY; 31];
        if n > 0 {
            kevent_apply(kq, &mut ch[..n], &mut out[..n]);
        }
        remember_watches(kq, watched);
        kq
    }
}

/// Takes one signal that the kqueue `kq` of [`signalfd`] reported, without
/// waiting: the signal, or `-1` with `errno` (`EAGAIN` when there is
/// none). Every read takes the signal's pending instances
/// ([`take_reported`]), as a read of Linux's descriptor takes its pending
/// signal: also the read of the report of a signal pending at the start,
/// which [`signalfd`] took then, since a send after the start may have
/// left another instance pending (round 2a-5). Sends of a signal before a
/// read are one report, as on Linux (`EV_CLEAR`). The signal's
/// `EVFILT_SIGNAL` knote is never removed, so no later send loses its
/// report. The read of a send drops the unread report of the same signal
/// pending at the start, which it accounts for: on Linux that pending
/// signal and the sends before the read are one. Read in the other order,
/// the two are two reads, where Linux has one (ADR-276).
///
/// # Safety
/// `kq` must be a kqueue of [`signalfd`].
pub unsafe fn signalfd_read(kq: c_int) -> c_int {
    let zero = timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let mut ev = kevent_t::EMPTY;
    // SAFETY: guaranteed by the caller; room for one event, no wait.
    unsafe {
        let n = kevent(kq, core::ptr::null(), 0, &mut ev, 1, &zero);
        if n < 0 {
            return -1;
        }
        let sig = match ev.filter {
            _ if n == 0 => 0,
            EVFILT_SIGNAL => ev.ident as c_int,
            EVFILT_USER if ev.ident > PENDING_IDENT && ev.ident < PENDING_IDENT + 32 => {
                (ev.ident - PENDING_IDENT) as c_int
            }
            _ => 0,
        };
        if sig == 0 {
            *errno_location() = 35; // EAGAIN
            return -1;
        }
        take_reported(sig);
        if ev.filter == EVFILT_SIGNAL {
            let mut ch = [kevent_t::new(
                PENDING_IDENT + sig as usize,
                EVFILT_USER,
                EV_DELETE,
                0,
                0,
            )];
            let mut out = [kevent_t::EMPTY; 1];
            kevent_apply(kq, &mut ch, &mut out);
        }
        sig
    }
}
