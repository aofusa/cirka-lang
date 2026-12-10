//! Minimal libc bindings (the runtime depends only on libc).

#![allow(non_camel_case_types)]

use core::ffi::{c_char, c_int, c_long, c_uint, c_void};

pub type size_t = usize;
pub type ssize_t = isize;
pub type pthread_t = u64;

pub const PROT_NONE: c_int = 0;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const MAP_PRIVATE: c_int = 0x02;
pub const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_NORESERVE: c_int = 0x4000;
pub const MADV_HUGEPAGE: c_int = 14;
pub const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

pub const SIGSEGV: c_int = 11;
pub const SIGBUS: c_int = 7;
pub const SA_SIGINFO: c_int = 4;
pub const SA_ONSTACK: c_int = 0x0800_0000;
pub const SS_DISABLE: c_int = 2;

#[repr(C)]
pub struct pthread_attr_t {
    _data: [u64; 7],
}

/// glibc's `pthread_mutex_t` on x86-64 (40 bytes; all zero is
/// `PTHREAD_MUTEX_INITIALIZER`).
#[repr(C)]
pub struct pthread_mutex_t {
    _data: [u64; 5],
}

impl pthread_mutex_t {
    pub const INIT: pthread_mutex_t = pthread_mutex_t { _data: [0; 5] };
}

/// glibc's `pthread_cond_t` on x86-64 (48 bytes; all zero is
/// `PTHREAD_COND_INITIALIZER`).
#[repr(C)]
pub struct pthread_cond_t {
    _data: [u64; 6],
}

impl pthread_cond_t {
    pub const INIT: pthread_cond_t = pthread_cond_t { _data: [0; 6] };
}

pub const PTHREAD_CREATE_DETACHED: c_int = 1;
pub const SC_NPROCESSORS_ONLN: c_int = 84;

#[repr(C)]
pub struct stack_t {
    pub ss_sp: *mut c_void,
    pub ss_flags: c_int,
    pub ss_size: size_t,
}

#[repr(C)]
pub struct sigaction_t {
    pub sa_sigaction: usize,
    pub sa_mask: [u64; 16],
    pub sa_flags: c_int,
    pub sa_restorer: usize,
}

#[repr(C)]
pub struct timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

// ---- epoll, eventfd, sockets, resource limits (05-runtime.md §10) ----

pub const EPOLL_CLOEXEC: c_int = 0o2000000;
pub const EPOLL_CTL_ADD: c_int = 1;
pub const EPOLL_CTL_DEL: c_int = 2;
pub const EPOLL_CTL_MOD: c_int = 3;
pub const EPOLLIN: u32 = 0x001;
pub const EPOLLPRI: u32 = 0x002;
pub const EPOLLOUT: u32 = 0x004;
pub const EPOLLERR: u32 = 0x008;
pub const EPOLLHUP: u32 = 0x010;
pub const EPOLLRDHUP: u32 = 0x2000;
pub const EPOLLONESHOT: u32 = 1 << 30;
pub const EPOLLET: u32 = 1 << 31;

/// `struct epoll_event`, packed on x86-64 (12 bytes).
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct epoll_event {
    pub events: u32,
    pub data: u64,
}

pub const EFD_CLOEXEC: c_int = 0o2000000;
pub const EFD_NONBLOCK: c_int = 0o4000;

pub const AF_INET: c_int = 2;
pub const AF_INET6: c_int = 10;
pub const SOCK_STREAM: c_int = 1;
pub const SOCK_DGRAM: c_int = 2;
pub const SOCK_NONBLOCK: c_int = 0o4000;
pub const SOCK_CLOEXEC: c_int = 0o2000000;
pub const SOL_SOCKET: c_int = 1;
pub const SO_REUSEADDR: c_int = 2;
pub const SO_ERROR: c_int = 4;
pub const SO_REUSEPORT: c_int = 15;
pub const IPPROTO_TCP: c_int = 6;
pub const TCP_NODELAY: c_int = 1;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const O_NONBLOCK: c_int = 0o4000;
pub const RLIMIT_NOFILE: c_int = 7;

/// Large enough for any socket address (`struct sockaddr_storage`).
#[repr(C, align(8))]
pub struct sockaddr_storage {
    pub family: u16,
    pub data: [u8; 126],
}

#[repr(C)]
pub struct sockaddr_in {
    pub sin_family: u16,
    /// Network byte order.
    pub sin_port: u16,
    pub sin_addr: [u8; 4],
    pub sin_zero: [u8; 8],
}

#[repr(C)]
pub struct sockaddr_in6 {
    pub sin6_family: u16,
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

#[repr(C)]
pub struct addrinfo {
    pub ai_flags: c_int,
    pub ai_family: c_int,
    pub ai_socktype: c_int,
    pub ai_protocol: c_int,
    pub ai_addrlen: u32,
    pub ai_addr: *mut sockaddr_storage,
    pub ai_canonname: *mut c_char,
    pub ai_next: *mut addrinfo,
}

/// `siginfo_t` (128 bytes).
#[repr(C)]
pub struct siginfo_t {
    pub si_signo: c_int,
    pub si_errno: c_int,
    pub si_code: c_int,
    _pad: c_int,
    pub si_addr: *mut c_void,
    _rest: [u64; 13],
}

unsafe extern "C" {
    pub fn malloc(size: size_t) -> *mut c_void;
    pub fn calloc(n: size_t, size: size_t) -> *mut c_void;
    pub fn free(p: *mut c_void);
    pub fn mmap(
        addr: *mut c_void,
        len: size_t,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        off: c_long,
    ) -> *mut c_void;
    pub fn madvise(addr: *mut c_void, len: size_t, advice: c_int) -> c_int;
    pub fn mprotect(addr: *mut c_void, len: size_t, prot: c_int) -> c_int;
    pub fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    pub fn close(fd: c_int) -> c_int;
    pub fn unlink(path: *const c_char) -> c_int;
    pub fn __errno_location() -> *mut c_int;
    pub fn getenv(name: *const c_char) -> *const c_char;
    pub fn isatty(fd: c_int) -> c_int;
    pub fn clock_gettime(clock: c_int, ts: *mut timespec) -> c_int;
    pub fn getrandom(buf: *mut c_void, n: size_t, flags: c_uint) -> ssize_t;
    pub fn _exit(code: c_int) -> !;
    pub fn abort() -> !;
    pub fn memset(p: *mut c_void, c: c_int, n: size_t) -> *mut c_void;
    pub fn pthread_attr_init(a: *mut pthread_attr_t) -> c_int;
    pub fn pthread_attr_setstacksize(a: *mut pthread_attr_t, size: size_t) -> c_int;
    pub fn pthread_attr_setguardsize(a: *mut pthread_attr_t, size: size_t) -> c_int;
    pub fn pthread_create(
        t: *mut pthread_t,
        a: *const pthread_attr_t,
        f: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
    pub fn pthread_join(t: pthread_t, ret: *mut *mut c_void) -> c_int;
    pub fn pthread_attr_setdetachstate(a: *mut pthread_attr_t, state: c_int) -> c_int;
    pub fn pthread_attr_destroy(a: *mut pthread_attr_t) -> c_int;
    pub fn pthread_mutex_init(m: *mut pthread_mutex_t, attr: *const c_void) -> c_int;
    pub fn pthread_mutex_destroy(m: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_lock(m: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_unlock(m: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_mutex_trylock(m: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_cond_init(c: *mut pthread_cond_t, attr: *const c_void) -> c_int;
    pub fn pthread_cond_destroy(c: *mut pthread_cond_t) -> c_int;
    pub fn pthread_cond_wait(c: *mut pthread_cond_t, m: *mut pthread_mutex_t) -> c_int;
    pub fn pthread_cond_broadcast(c: *mut pthread_cond_t) -> c_int;
    pub fn sched_yield() -> c_int;
    pub fn sysconf(name: c_int) -> c_long;
    pub fn realloc(p: *mut c_void, size: size_t) -> *mut c_void;
    pub fn sigaltstack(ss: *const stack_t, old: *mut stack_t) -> c_int;
    pub fn sigaction(sig: c_int, act: *const sigaction_t, old: *mut sigaction_t) -> c_int;
    pub fn pthread_cond_signal(c: *mut pthread_cond_t) -> c_int;
    pub fn epoll_create1(flags: c_int) -> c_int;
    pub fn eventfd(init: u32, flags: c_int) -> c_int;
    pub fn socket(domain: c_int, ty: c_int, proto: c_int) -> c_int;
    pub fn setsockopt(fd: c_int, level: c_int, name: c_int, val: *const c_void, len: u32) -> c_int;
    pub fn getsockopt(
        fd: c_int,
        level: c_int,
        name: c_int,
        val: *mut c_void,
        len: *mut u32,
    ) -> c_int;
    pub fn bind(fd: c_int, addr: *const sockaddr_storage, len: u32) -> c_int;
    pub fn listen(fd: c_int, backlog: c_int) -> c_int;
    pub fn connect(fd: c_int, addr: *const sockaddr_storage, len: u32) -> c_int;
    pub fn getsockname(fd: c_int, addr: *mut sockaddr_storage, len: *mut u32) -> c_int;
    pub fn shutdown(fd: c_int, how: c_int) -> c_int;
    pub fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    pub fn getrlimit(res: c_int, rl: *mut rlimit) -> c_int;
    pub fn setrlimit(res: c_int, rl: *const rlimit) -> c_int;
    pub fn inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int;
    pub fn inet_ntop(af: c_int, src: *const c_void, dst: *mut c_char, size: u32) -> *const c_char;
    pub fn getaddrinfo(
        node: *const c_char,
        service: *const c_char,
        hints: *const addrinfo,
        res: *mut *mut addrinfo,
    ) -> c_int;
    pub fn freeaddrinfo(res: *mut addrinfo);
}

// ---- the I/O system calls of descriptors (FEAT-1007, 05-runtime.md §10.3) ----

// With ThreadSanitizer, the libc functions: their interceptors give the
// happens-before edges between threads that pass data through descriptors.
#[cfg(cirka_tsan)]
unsafe extern "C" {
    pub fn write(fd: c_int, buf: *const c_void, n: size_t) -> ssize_t;
    pub fn read(fd: c_int, buf: *mut c_void, n: size_t) -> ssize_t;
    pub fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, ev: *mut epoll_event) -> c_int;
    pub fn epoll_wait(epfd: c_int, evs: *mut epoll_event, max: c_int, timeout: c_int) -> c_int;
    pub fn accept4(fd: c_int, addr: *mut sockaddr_storage, len: *mut u32, flags: c_int) -> c_int;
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
}

#[cfg(not(cirka_tsan))]
pub use raw::*;

/// The I/O calls of descriptors as `syscall` instructions, with the
/// results of the libc functions (`-1` and `errno` on failure). glibc's
/// functions are cancellation points: in a process with more than one
/// thread (the program runs on a thread of its own, 05-runtime.md §7),
/// each call turns asynchronous cancellation on and off around the system
/// call with two atomic operations. The runtime never cancels threads.
#[cfg(not(cirka_tsan))]
mod raw {
    use super::{epoll_event, size_t, sockaddr_storage, ssize_t};
    use core::ffi::{c_int, c_void};

    const SYS_READ: usize = 0;
    const SYS_WRITE: usize = 1;
    const SYS_SENDTO: usize = 44;
    const SYS_RECVFROM: usize = 45;
    const SYS_EPOLL_WAIT: usize = 232;
    const SYS_EPOLL_CTL: usize = 233;
    const SYS_ACCEPT4: usize = 288;

    /// A system call with up to six arguments (the kernel's result: a
    /// negative error number on failure).
    ///
    /// # Safety
    /// The arguments must be valid for system call `nr`.
    #[inline(always)]
    unsafe fn syscall6(nr: usize, a: [usize; 6]) -> isize {
        let r: isize;
        // SAFETY: the x86-64 Linux system call convention: the kernel
        // clobbers rcx and r11 and reads or writes only the memory the
        // arguments give it.
        unsafe {
            core::arch::asm!(
                "syscall",
                inlateout("rax") nr as isize => r,
                in("rdi") a[0],
                in("rsi") a[1],
                in("rdx") a[2],
                in("r10") a[3],
                in("r8") a[4],
                in("r9") a[5],
                lateout("rcx") _,
                lateout("r11") _,
                options(nostack),
            );
        }
        r
    }

    /// The libc convention: `-1` with `errno` on failure.
    #[inline(always)]
    fn libc_result(r: isize) -> isize {
        if r < 0 {
            crate::tls::set_errno(-r as c_int);
            -1
        } else {
            r
        }
    }

    /// An `int` argument as the kernel reads it (sign-extended).
    #[inline(always)]
    fn int(x: c_int) -> usize {
        x as isize as usize
    }

    /// # Safety
    /// As `read(2)`.
    #[inline]
    pub unsafe fn read(fd: c_int, buf: *mut c_void, n: size_t) -> ssize_t {
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_READ, [int(fd), buf as usize, n, 0, 0, 0]) })
    }

    /// # Safety
    /// As `write(2)`.
    #[inline]
    pub unsafe fn write(fd: c_int, buf: *const c_void, n: size_t) -> ssize_t {
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_WRITE, [int(fd), buf as usize, n, 0, 0, 0]) })
    }

    /// # Safety
    /// As `send(2)`.
    #[inline]
    pub unsafe fn send(fd: c_int, buf: *const c_void, n: size_t, flags: c_int) -> ssize_t {
        // SAFETY: forwarded (`sendto` without an address).
        libc_result(unsafe { syscall6(SYS_SENDTO, [int(fd), buf as usize, n, int(flags), 0, 0]) })
    }

    /// # Safety
    /// As `sendto(2)`.
    #[inline]
    pub unsafe fn sendto(
        fd: c_int,
        buf: *const c_void,
        n: size_t,
        flags: c_int,
        addr: *const sockaddr_storage,
        len: u32,
    ) -> ssize_t {
        let a = [
            int(fd),
            buf as usize,
            n,
            int(flags),
            addr as usize,
            len as usize,
        ];
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_SENDTO, a) })
    }

    /// # Safety
    /// As `recvfrom(2)`.
    #[inline]
    pub unsafe fn recvfrom(
        fd: c_int,
        buf: *mut c_void,
        n: size_t,
        flags: c_int,
        addr: *mut sockaddr_storage,
        len: *mut u32,
    ) -> ssize_t {
        let a = [
            int(fd),
            buf as usize,
            n,
            int(flags),
            addr as usize,
            len as usize,
        ];
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_RECVFROM, a) })
    }

    /// # Safety
    /// As `accept4(2)`.
    #[inline]
    pub unsafe fn accept4(
        fd: c_int,
        addr: *mut sockaddr_storage,
        len: *mut u32,
        flags: c_int,
    ) -> c_int {
        let a = [int(fd), addr as usize, len as usize, int(flags), 0, 0];
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_ACCEPT4, a) }) as c_int
    }

    /// # Safety
    /// As `epoll_wait(2)`.
    #[inline]
    pub unsafe fn epoll_wait(
        epfd: c_int,
        evs: *mut epoll_event,
        max: c_int,
        timeout: c_int,
    ) -> c_int {
        let a = [int(epfd), evs as usize, int(max), int(timeout), 0, 0];
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_EPOLL_WAIT, a) }) as c_int
    }

    /// # Safety
    /// As `epoll_ctl(2)`.
    #[inline]
    pub unsafe fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, ev: *mut epoll_event) -> c_int {
        let a = [int(epfd), int(op), int(fd), ev as usize, 0, 0];
        // SAFETY: forwarded.
        libc_result(unsafe { syscall6(SYS_EPOLL_CTL, a) }) as c_int
    }
}

// ---- processes, signals, mappings, directories (05-runtime.md §11) ----

pub const O_RDONLY: c_int = 0;
pub const O_RDWR: c_int = 2;
pub const O_CLOEXEC: c_int = 0o2000000;
pub const WNOHANG: c_int = 1;
pub const SIG_BLOCK: c_int = 0;
pub const SIG_UNBLOCK: c_int = 1;
pub const SIG_SETMASK: c_int = 2;
pub const SFD_NONBLOCK: c_int = 0o4000;
pub const SFD_CLOEXEC: c_int = 0o2000000;
pub const POSIX_SPAWN_SETSIGDEF: i16 = 0x04;
pub const POSIX_SPAWN_SETSIGMASK: i16 = 0x08;
pub const POLLIN: i16 = 0x001;
pub const POLLOUT: i16 = 0x004;
pub const POLLERR: i16 = 0x008;
pub const POLLHUP: i16 = 0x010;
pub const S_IFMT: u32 = 0o170000;
pub const S_IFREG: u32 = 0o100000;
pub const S_IFDIR: u32 = 0o040000;
pub const S_IFLNK: u32 = 0o120000;

/// glibc's `sigset_t` (1024 bits; signal `s` is bit `s - 1`).
#[repr(C)]
pub struct sigset_t {
    pub bits: [u64; 16],
}

/// glibc's `posix_spawn_file_actions_t` on x86-64 (80 bytes).
#[repr(C)]
pub struct posix_spawn_file_actions_t {
    _data: [u64; 10],
}

/// glibc's `posix_spawnattr_t` on x86-64 (336 bytes).
#[repr(C)]
pub struct posix_spawnattr_t {
    _data: [u64; 42],
}

/// `struct stat` on x86-64 (144 bytes).
#[repr(C)]
pub struct stat_t {
    pub st_dev: u64,
    pub st_ino: u64,
    pub st_nlink: u64,
    pub st_mode: u32,
    pub st_uid: u32,
    pub st_gid: u32,
    _pad0: i32,
    pub st_rdev: u64,
    pub st_size: i64,
    pub st_blksize: i64,
    pub st_blocks: i64,
    pub st_atime: i64,
    pub st_atime_nsec: i64,
    pub st_mtime: i64,
    pub st_mtime_nsec: i64,
    pub st_ctime: i64,
    pub st_ctime_nsec: i64,
    _unused: [i64; 3],
}

/// `struct dirent` on x86-64 (the name starts at byte 19).
#[repr(C)]
pub struct dirent {
    pub d_ino: u64,
    pub d_off: i64,
    pub d_reclen: u16,
    pub d_type: u8,
    pub d_name: [c_char; 256],
}

#[repr(C)]
pub struct pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

/// `struct signalfd_siginfo` (128 bytes).
#[repr(C)]
pub struct signalfd_siginfo {
    pub ssi_signo: u32,
    _rest: [u8; 124],
}

// The structures have the sizes of glibc's on x86-64: the C library reads
// and writes whole structures, so a shorter one lets it overrun the
// runtime's buffer (BUG-0025).
const _: () = {
    use core::mem::size_of;
    assert!(size_of::<pthread_attr_t>() == 56);
    assert!(size_of::<pthread_mutex_t>() == 40);
    assert!(size_of::<pthread_cond_t>() == 48);
    assert!(size_of::<stack_t>() == 24);
    assert!(size_of::<sigaction_t>() == 152);
    assert!(size_of::<timespec>() == 16);
    assert!(size_of::<epoll_event>() == 12);
    assert!(size_of::<sockaddr_storage>() == 128);
    assert!(size_of::<sockaddr_in>() == 16);
    assert!(size_of::<sockaddr_in6>() == 28);
    assert!(size_of::<rlimit>() == 16);
    assert!(size_of::<addrinfo>() == 48);
    assert!(size_of::<siginfo_t>() == 128);
    assert!(size_of::<sigset_t>() == 128);
    assert!(size_of::<posix_spawn_file_actions_t>() == 80);
    assert!(size_of::<posix_spawnattr_t>() == 336);
    assert!(size_of::<stat_t>() == 144);
    assert!(size_of::<dirent>() == 280);
    assert!(size_of::<pollfd>() == 8);
    assert!(size_of::<signalfd_siginfo>() == 128);
};

unsafe extern "C" {
    pub static environ: *const *const c_char;
    pub fn pipe2(fds: *mut c_int, flags: c_int) -> c_int;
    pub fn posix_spawnp(
        pid: *mut c_int,
        file: *const c_char,
        actions: *const posix_spawn_file_actions_t,
        attr: *const posix_spawnattr_t,
        argv: *const *const c_char,
        envp: *const *const c_char,
    ) -> c_int;
    pub fn posix_spawn_file_actions_init(a: *mut posix_spawn_file_actions_t) -> c_int;
    pub fn posix_spawn_file_actions_destroy(a: *mut posix_spawn_file_actions_t) -> c_int;
    pub fn posix_spawn_file_actions_adddup2(
        a: *mut posix_spawn_file_actions_t,
        fd: c_int,
        newfd: c_int,
    ) -> c_int;
    pub fn posix_spawn_file_actions_addopen(
        a: *mut posix_spawn_file_actions_t,
        fd: c_int,
        path: *const c_char,
        flags: c_int,
        mode: u32,
    ) -> c_int;
    pub fn posix_spawnattr_init(a: *mut posix_spawnattr_t) -> c_int;
    pub fn posix_spawnattr_destroy(a: *mut posix_spawnattr_t) -> c_int;
    pub fn posix_spawnattr_setflags(a: *mut posix_spawnattr_t, flags: i16) -> c_int;
    pub fn posix_spawnattr_setsigmask(a: *mut posix_spawnattr_t, set: *const sigset_t) -> c_int;
    pub fn posix_spawnattr_setsigdefault(a: *mut posix_spawnattr_t, set: *const sigset_t) -> c_int;
    pub fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    pub fn kill(pid: c_int, sig: c_int) -> c_int;
    pub fn raise(sig: c_int) -> c_int;
    pub fn pthread_sigmask(how: c_int, set: *const sigset_t, old: *mut sigset_t) -> c_int;
    pub fn sigtimedwait(
        set: *const sigset_t,
        info: *mut siginfo_t,
        timeout: *const timespec,
    ) -> c_int;
    pub fn signalfd(fd: c_int, mask: *const sigset_t, flags: c_int) -> c_int;
    pub fn munmap(addr: *mut c_void, len: size_t) -> c_int;
    pub fn fstat(fd: c_int, st: *mut stat_t) -> c_int;
    pub fn stat(path: *const c_char, st: *mut stat_t) -> c_int;
    pub fn lstat(path: *const c_char, st: *mut stat_t) -> c_int;
    pub fn opendir(path: *const c_char) -> *mut c_void;
    pub fn readdir(dir: *mut c_void) -> *mut dirent;
    pub fn closedir(dir: *mut c_void) -> c_int;
    pub fn mkdir(path: *const c_char, mode: u32) -> c_int;
    pub fn rmdir(path: *const c_char) -> c_int;
    pub fn rename(from: *const c_char, to: *const c_char) -> c_int;
    pub fn getcwd(buf: *mut c_char, size: size_t) -> *mut c_char;
    pub fn chdir(path: *const c_char) -> c_int;
    pub fn gethostname(name: *mut c_char, len: size_t) -> c_int;
    pub fn poll(fds: *mut pollfd, n: u64, timeout: c_int) -> c_int;
}

/// Reads an environment variable as a byte slice (without the NUL).
pub fn env(name: &core::ffi::CStr) -> Option<&'static [u8]> {
    // SAFETY: getenv returns NULL or a NUL-terminated string that lives as
    // long as the environment is not modified (the runtime never modifies it).
    unsafe {
        let p = getenv(name.as_ptr());
        if p.is_null() {
            return None;
        }
        Some(core::ffi::CStr::from_ptr(p).to_bytes())
    }
}

/// Parses sizes such as `512M`, `64k`, `1G` or plain bytes.
pub fn parse_size(s: &[u8]) -> Option<usize> {
    let (digits, mult) = match s.last()? {
        b'k' | b'K' => (&s[..s.len() - 1], 1usize << 10),
        b'm' | b'M' => (&s[..s.len() - 1], 1 << 20),
        b'g' | b'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    if digits.is_empty() {
        return None;
    }
    let mut n: usize = 0;
    for &d in digits {
        if !d.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add((d - b'0') as usize)?;
    }
    n.checked_mul(mult)
}
