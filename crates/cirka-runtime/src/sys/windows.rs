//! The platform layer on x86-64 Windows with the Universal CRT
//! (05-runtime.md §12, ADR-278 to ADR-280): a POSIX-shaped facade over the
//! UCRT and documented Win32 functions (kernel32, bcrypt), declared by
//! hand. The rest of the runtime keeps its `sys::` names and types; what
//! a program can see matches Linux for what is ported: error numbers in
//! Linux's numbering, the bytes of the output, the exit codes.
//!
//! - Memory: `VirtualAlloc` with the pages committed (Windows does not
//!   overcommit), `VirtualProtect`, `VirtualFree`; files mapped read-only
//!   with `CreateFileMappingW`.
//! - Threads: `CreateThread` with the stack size as a reservation; locks
//!   and condition variables are `SRWLOCK` and `CONDITION_VARIABLE`.
//! - Files: the UCRT's descriptors, always binary and not inherited;
//!   paths and text cross to the OS as UTF-16 (`windows_util.rs`).
//! - Not ported yet (FEAT-1043): sockets, the event loop, processes and
//!   signals. Their stand-ins keep the POSIX names and end the program
//!   with [`super::unsupported`].

#![allow(non_snake_case)]

use super::windows_errno;
use super::windows_util::{self as util, Arg};
use crate::Global;
use core::ffi::{c_char, c_int, c_long, c_uint, c_void};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicIsize, AtomicPtr, AtomicU8, AtomicU64, Ordering};

pub type size_t = usize;
pub type ssize_t = isize;
/// A thread of [`pthread_create`]: the address of its [`ThreadBox`], 0
/// for a detached thread.
pub type pthread_t = u64;
pub type sa_family_t = u16;
/// A Win32 `HANDLE` as an integer (`INVALID_HANDLE_VALUE` is -1).
pub type Handle = isize;

// ---- memory (the runtime's own values; VirtualAlloc's below) ----
pub const PROT_NONE: c_int = 0;
pub const PROT_READ: c_int = 1;
pub const PROT_WRITE: c_int = 2;
pub const MAP_PRIVATE: c_int = 0x02;
pub const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_NORESERVE: c_int = 0x4000;
pub const MAP_FAILED: *mut c_void = !0usize as *mut c_void;
/// The largest anonymous mapping with `MAP_NORESERVE` that [`mmap`]
/// commits. Windows commits what it maps (no overcommit): a larger one
/// fails with `ENOMEM`, and the caller takes its fallback (the allocator's
/// `malloc`; 05-runtime.md §12.1). The uncaught-exception hook's stack is
/// a fiber's ([`run_on_fiber`]).
pub const NORESERVE_LIMIT: usize = 256 << 20;

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_MAPPED: u32 = 0x40000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_READONLY: u32 = 0x02;
const PAGE_READWRITE: u32 = 0x04;
const FILE_MAP_READ: u32 = 0x0004;

// ---- signals: no POSIX signals on Windows; the numbers are Linux's ----
pub const SIGILL: c_int = 4;
pub const SIGTRAP: c_int = 5;
pub const SIGBUS: c_int = 7;
pub const SIGFPE: c_int = 8;
pub const SIGUSR1: c_int = 10;
pub const SIGSEGV: c_int = 11;
pub const SIGUSR2: c_int = 12;
pub const SIGPIPE: c_int = 13;
pub const SIGSYS: c_int = 31;
pub const SA_SIGINFO: c_int = 4;
pub const SA_ONSTACK: c_int = 0x0800_0000;
pub const SS_DISABLE: c_int = 2;
pub const SIG_BLOCK: c_int = 0;
pub const SIG_UNBLOCK: c_int = 1;
pub const SIG_SETMASK: c_int = 2;
pub const SFD_NONBLOCK: c_int = 0;
pub const SFD_CLOEXEC: c_int = 0;

// ---- threads, clocks ----
pub const PTHREAD_CREATE_DETACHED: c_int = 1;
pub const SC_NPROCESSORS_ONLN: c_int = 84;
pub const CLOCK_REALTIME: c_int = 0;
pub const CLOCK_MONOTONIC: c_int = 1;
const STACK_SIZE_PARAM_IS_A_RESERVATION: u32 = 0x0001_0000;
const INFINITE: u32 = 0xFFFF_FFFF;
/// What every runtime thread keeps for the handler of a stack overflow
/// (`SetThreadStackGuarantee`).
const STACK_GUARANTEE: u32 = 64 << 10;

// ---- files: the UCRT's values (fcntl.h, sys/stat.h) ----
pub const O_RDONLY: c_int = 0x0000;
pub const O_WRONLY: c_int = 0x0001;
pub const O_RDWR: c_int = 0x0002;
pub const O_APPEND: c_int = 0x0008;
pub const O_CREAT: c_int = 0x0100;
pub const O_TRUNC: c_int = 0x0200;
pub const O_EXCL: c_int = 0x0400;
/// `_O_NOINHERIT`: a child process does not inherit the descriptor.
pub const O_CLOEXEC: c_int = 0x0080;
/// `_O_BINARY`: no translation of line ends.
pub const O_BINARY: c_int = 0x8000;
/// No such flag in the UCRT: [`open`] drops it, and [`fcntl`] is not
/// ported.
pub const O_NONBLOCK: c_int = 0x0100_0000;
pub const S_IFMT: u16 = 0xF000;
pub const S_IFDIR: u16 = 0x4000;
pub const S_IFREG: u16 = 0x8000;
/// Linux's value: the UCRT never reports a symbolic link.
pub const S_IFLNK: u16 = 0xA000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const INVALID_FILE_ATTRIBUTES: u32 = 0xFFFF_FFFF;
const INVALID_HANDLE: Handle = -1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_NO_MORE_FILES: u32 = 18;
const COMPUTER_NAME_DNS_HOSTNAME: c_int = 1;

// ---- sockets, processes, polling (stand-ins; Winsock's values) ----
pub const AF_INET: c_int = 2;
pub const AF_INET6: c_int = 23;
pub const SOCK_STREAM: c_int = 1;
pub const SOCK_DGRAM: c_int = 2;
pub const SOL_SOCKET: c_int = 0xffff;
pub const SO_REUSEADDR: c_int = 0x0004;
pub const SO_ERROR: c_int = 0x1007;
pub const IPPROTO_TCP: c_int = 6;
pub const TCP_NODELAY: c_int = 0x0001;
pub const MSG_NOSIGNAL: c_int = 0;
pub const MSG_PEEK: c_int = 0x2;
pub const MSG_DONTWAIT: c_int = 0;
pub const F_GETFD: c_int = 1;
pub const F_GETFL: c_int = 3;
pub const F_SETFL: c_int = 4;
pub const RLIMIT_NOFILE: c_int = 7;
/// The UCRT's most descriptors (`_setmaxstdio`).
pub const FD_LIMIT_CAP: u64 = 8192;
pub const WNOHANG: c_int = 1;
pub const POSIX_SPAWN_SETSIGDEF: i16 = 0x04;
pub const POSIX_SPAWN_SETSIGMASK: i16 = 0x08;
pub const POLLIN: i16 = 0x001;
pub const POLLOUT: i16 = 0x004;

// ---- exceptions (winnt.h) ----
pub const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC000_0005;
pub const EXCEPTION_STACK_OVERFLOW: u32 = 0xC000_00FD;
pub const EXCEPTION_CONTINUE_SEARCH: c_int = 0;
const SEM_FAILCRITICALERRORS: u32 = 0x0001;
const SEM_NOGPFAULTERRORBOX: u32 = 0x0002;

// Linux's error numbers the shims report (stored in the UCRT's numbering).
const EAGAIN: c_int = 11;
const ENOMEM: c_int = 12;
const ENOTDIR: c_int = 20;
const EINVAL: c_int = 22;
const ERANGE: c_int = 34;
const ENAMETOOLONG: c_int = 36;
const EILSEQ: c_int = 84;

/// The attributes of [`pthread_create`]: the stack size and whether the
/// thread is detached (the guard size is the OS's).
#[repr(C)]
pub struct pthread_attr_t {
    pub stack: usize,
    pub detached: c_int,
}

/// An `SRWLOCK`: zero is unlocked, and it needs no destruction.
#[repr(C)]
pub struct pthread_mutex_t {
    pub lock: usize,
}

impl pthread_mutex_t {
    /// `SRWLOCK_INIT`.
    pub const INIT: pthread_mutex_t = pthread_mutex_t { lock: 0 };
}

/// A `CONDITION_VARIABLE`: zero is ready, and it needs no destruction.
#[repr(C)]
pub struct pthread_cond_t {
    pub cond: usize,
}

impl pthread_cond_t {
    /// `CONDITION_VARIABLE_INIT`.
    pub const INIT: pthread_cond_t = pthread_cond_t { cond: 0 };
}

#[repr(C)]
pub struct stack_t {
    pub ss_sp: *mut c_void,
    pub ss_flags: c_int,
    pub ss_size: size_t,
}

/// A set of Linux's signal numbers 1 to 64 (bit `s - 1`): kept, never
/// given to the OS.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct sigset_t {
    pub bits: u64,
}

#[repr(C)]
pub struct sigaction_t {
    pub sa_sigaction: usize,
    pub sa_mask: sigset_t,
    pub sa_flags: c_int,
}

#[repr(C)]
pub struct siginfo_t {
    pub si_signo: c_int,
    pub si_errno: c_int,
    pub si_code: c_int,
    pub si_addr: *mut c_void,
}

#[repr(C)]
pub struct timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

/// `struct _stat64` of the UCRT (`sys/stat.h`, 56 bytes); the time fields
/// keep the names of Linux's.
#[repr(C)]
pub struct stat_t {
    pub st_dev: u32,
    pub st_ino: u16,
    pub st_mode: u16,
    pub st_nlink: i16,
    pub st_uid: i16,
    pub st_gid: i16,
    pub st_rdev: u32,
    pub st_size: i64,
    pub st_atime: i64,
    pub st_mtime: i64,
    pub st_ctime: i64,
}

/// An entry of [`readdir`]: the name as UTF-8 (at most 260 UTF-16 units,
/// so at most 780 bytes) and its NUL.
#[repr(C)]
pub struct dirent {
    pub d_name: [c_char; 1024],
}

/// `struct sockaddr_storage` in the layout of Linux's in the runtime (the
/// thread block holds one, whose size the code generator knows).
#[repr(C)]
pub struct sockaddr_storage {
    pub family: u16,
    pub data: [u8; 126],
}

#[repr(C)]
pub struct sockaddr_in {
    pub sin_family: u16,
    pub sin_port: u16,
    pub sin_addr: [u8; 4],
    pub sin_zero: [u8; 8],
}

#[repr(C)]
pub struct sockaddr_in6 {
    pub sin6_family: u16,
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

/// `ADDRINFOA` (`ws2def.h`).
#[repr(C)]
pub struct addrinfo {
    pub ai_flags: c_int,
    pub ai_family: c_int,
    pub ai_socktype: c_int,
    pub ai_protocol: c_int,
    pub ai_addrlen: usize,
    pub ai_canonname: *mut c_char,
    pub ai_addr: *mut sockaddr_storage,
    pub ai_next: *mut addrinfo,
}

#[repr(C)]
pub struct posix_spawn_file_actions_t {
    pub _p: *mut c_void,
}

#[repr(C)]
pub struct posix_spawnattr_t {
    pub _p: *mut c_void,
}

#[repr(C)]
pub struct pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

/// `FILETIME`: 100 ns since 1601, in two halves.
#[repr(C)]
pub struct FileTime {
    pub low: u32,
    pub high: u32,
}

/// `MEMORY_BASIC_INFORMATION` (x64, 48 bytes).
#[repr(C)]
pub struct MemoryInfo {
    pub base: *mut c_void,
    pub allocation_base: *mut c_void,
    pub allocation_protect: u32,
    pub partition_id: u16,
    pub region_size: usize,
    pub state: u32,
    pub protect: u32,
    pub kind: u32,
}

/// `WIN32_FIND_DATAW` (592 bytes).
#[repr(C)]
pub struct FindData {
    pub attributes: u32,
    pub created: FileTime,
    pub accessed: FileTime,
    pub written: FileTime,
    pub size_high: u32,
    pub size_low: u32,
    pub reserved: [u32; 2],
    pub name: [u16; 260],
    pub alternate: [u16; 14],
}

/// `SYSTEM_INFO` (x64, 48 bytes).
#[repr(C)]
pub struct SystemInfo {
    pub architecture: u16,
    pub reserved: u16,
    pub page_size: u32,
    pub min_address: *mut c_void,
    pub max_address: *mut c_void,
    pub active_mask: usize,
    pub processors: u32,
    pub processor_type: u32,
    pub granularity: u32,
    pub level: u16,
    pub revision: u16,
}

/// `EXCEPTION_RECORD` (x64, 152 bytes).
#[repr(C)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub record: *mut ExceptionRecord,
    pub address: *mut c_void,
    pub nparams: u32,
    pub info: [usize; 15],
}

/// `EXCEPTION_POINTERS`.
#[repr(C)]
pub struct ExceptionPointers {
    pub record: *mut ExceptionRecord,
    pub context: *mut c_void,
}

/// A vectored exception handler or an unhandled-exception filter.
pub type ExceptionHandler = unsafe extern "system" fn(*mut ExceptionPointers) -> c_int;

/// The UCRT's handler of an invalid parameter (`_invalid_parameter_handler`).
pub type InvalidParameterHandler =
    unsafe extern "C" fn(*const u16, *const u16, *const u16, c_uint, usize);

// The sizes and the offsets the OS depends on.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<stat_t>() == 56);
    assert!(offset_of!(stat_t, st_rdev) == 16);
    assert!(offset_of!(stat_t, st_size) == 24);
    assert!(offset_of!(stat_t, st_mtime) == 40);
    assert!(size_of::<MemoryInfo>() == 48);
    assert!(offset_of!(MemoryInfo, region_size) == 24);
    assert!(offset_of!(MemoryInfo, kind) == 40);
    assert!(size_of::<FindData>() == 592);
    assert!(offset_of!(FindData, name) == 44);
    assert!(size_of::<SystemInfo>() == 48);
    assert!(offset_of!(SystemInfo, processors) == 32);
    assert!(size_of::<ExceptionRecord>() == 152);
    assert!(offset_of!(ExceptionRecord, info) == 32);
    assert!(size_of::<sockaddr_storage>() == 128);
    assert!(size_of::<sockaddr_in>() == 16);
    assert!(size_of::<sockaddr_in6>() == 28);
    assert!(size_of::<addrinfo>() == 48);
    assert!(size_of::<pthread_mutex_t>() == 8);
    assert!(size_of::<pthread_cond_t>() == 8);
    assert!(size_of::<timespec>() == 16);
};

// The Universal CRT. The driver links it (round 2b-2), so the blocks name
// no library.
unsafe extern "C" {
    pub fn malloc(size: size_t) -> *mut c_void;
    pub fn calloc(n: size_t, size: size_t) -> *mut c_void;
    pub fn realloc(p: *mut c_void, size: size_t) -> *mut c_void;
    pub fn free(p: *mut c_void);
    pub fn memset(p: *mut c_void, c: c_int, n: size_t) -> *mut c_void;
    pub fn _exit(code: c_int) -> !;
    fn _errno() -> *mut c_int;
    fn _open_osfhandle(h: Handle, flags: c_int) -> c_int;
    fn _read(fd: c_int, buf: *mut c_void, n: c_uint) -> c_int;
    fn _write(fd: c_int, buf: *const c_void, n: c_uint) -> c_int;
    fn _close(fd: c_int) -> c_int;
    fn _fstat64(fd: c_int, st: *mut stat_t) -> c_int;
    fn _wstat64(path: *const u16, st: *mut stat_t) -> c_int;
    fn _wunlink(path: *const u16) -> c_int;
    fn _wmkdir(path: *const u16) -> c_int;
    fn _wrmdir(path: *const u16) -> c_int;
    fn _pipe(fds: *mut c_int, size: c_uint, mode: c_int) -> c_int;
    fn _get_osfhandle(fd: c_int) -> Handle;
    fn _setmode(fd: c_int, mode: c_int) -> c_int;
    fn _set_invalid_parameter_handler(
        h: Option<InvalidParameterHandler>,
    ) -> Option<InvalidParameterHandler>;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn VirtualAlloc(addr: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(addr: *mut c_void, size: usize, kind: u32) -> i32;
    fn VirtualProtect(addr: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualQuery(addr: *const c_void, info: *mut MemoryInfo, len: usize) -> usize;
    fn CreateFileMappingW(
        file: Handle,
        attrs: *mut c_void,
        protect: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> Handle;
    fn MapViewOfFile(
        map: Handle,
        access: u32,
        off_high: u32,
        off_low: u32,
        len: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(addr: *const c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn CreateThread(
        attrs: *mut c_void,
        stack: usize,
        start: unsafe extern "system" fn(*mut c_void) -> u32,
        arg: *mut c_void,
        flags: u32,
        id: *mut u32,
    ) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn SetThreadStackGuarantee(size: *mut u32) -> i32;
    fn SwitchToThread() -> i32;
    fn IsThreadAFiber() -> i32;
    fn ConvertThreadToFiberEx(param: *mut c_void, flags: u32) -> *mut c_void;
    fn ConvertFiberToThread() -> i32;
    fn CreateFiberEx(
        commit: usize,
        reserve: usize,
        flags: u32,
        start: unsafe extern "system" fn(*mut c_void),
        param: *mut c_void,
    ) -> *mut c_void;
    fn SwitchToFiber(fiber: *mut c_void);
    fn DeleteFiber(fiber: *mut c_void);
    fn GetCurrentProcess() -> Handle;
    fn GetProcessAffinityMask(process: Handle, mask: *mut usize, system: *mut usize) -> i32;
    fn GetSystemInfo(info: *mut SystemInfo);
    fn AcquireSRWLockExclusive(l: *mut pthread_mutex_t);
    fn ReleaseSRWLockExclusive(l: *mut pthread_mutex_t);
    fn TryAcquireSRWLockExclusive(l: *mut pthread_mutex_t) -> u8;
    fn SleepConditionVariableSRW(
        c: *mut pthread_cond_t,
        l: *mut pthread_mutex_t,
        ms: u32,
        flags: u32,
    ) -> i32;
    fn WakeConditionVariable(c: *mut pthread_cond_t);
    fn WakeAllConditionVariable(c: *mut pthread_cond_t);
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(freq: *mut i64) -> i32;
    fn GetSystemTimePreciseAsFileTime(ft: *mut FileTime);
    fn GetCommandLineW() -> *const u16;
    fn GetEnvironmentStringsW() -> *mut u16;
    fn FreeEnvironmentStringsW(env: *mut u16) -> i32;
    fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
    fn WriteConsoleW(
        h: Handle,
        buf: *const u16,
        n: u32,
        written: *mut u32,
        reserved: *mut c_void,
    ) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        attrs: *mut c_void,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn FindFirstFileW(path: *const u16, data: *mut FindData) -> Handle;
    fn FindNextFileW(h: Handle, data: *mut FindData) -> i32;
    fn FindClose(h: Handle) -> i32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn GetCurrentDirectoryW(len: u32, buf: *mut u16) -> u32;
    fn SetCurrentDirectoryW(path: *const u16) -> i32;
    fn GetComputerNameExW(format: c_int, buf: *mut u16, size: *mut u32) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
    pub fn AddVectoredExceptionHandler(first: u32, handler: ExceptionHandler) -> *mut c_void;
    pub fn SetUnhandledExceptionFilter(
        filter: Option<ExceptionHandler>,
    ) -> Option<ExceptionHandler>;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(alg: *mut c_void, buf: *mut u8, len: u32, flags: u32) -> i32;
}

/// `BCryptGenRandom`: the system's preferred generator, no algorithm
/// handle.
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;

// ---- errno (ADR-279) ----

/// The address of the calling thread's `errno` (the UCRT's `_errno`).
#[inline(always)]
pub fn errno_location() -> *mut c_int {
    // SAFETY: always valid in a thread of the process.
    unsafe { _errno() }
}

/// The UCRT's error number `e` in the numbering the runtime and the
/// programs use, Linux's (ADR-259): a permutation of all values
/// (`windows_errno.rs`), so that [`os_errno`] undoes it exactly.
#[inline]
pub fn linux_errno(e: c_int) -> c_int {
    windows_errno::to_linux(e)
}

/// The inverse of [`linux_errno`]: a Linux error number as the UCRT's.
#[inline]
pub fn os_errno(e: c_int) -> c_int {
    windows_errno::to_ucrt(e)
}

/// Sets `errno` to Linux's error `e` (stored in the UCRT's numbering).
fn set_errno(e: c_int) {
    // SAFETY: this thread's errno.
    unsafe { *errno_location() = os_errno(e) };
}

/// Sets `errno` from the thread's last Win32 error.
fn set_errno_win32() {
    // SAFETY: a plain call.
    let code = unsafe { GetLastError() };
    set_errno(windows_errno::win32_to_linux(code));
}

// ---- process exit ----

/// The abort path of the runtime (a region or the cycle collector out of
/// memory): the caller printed its message; the exit code is Linux's for
/// `SIGABRT` (134). The CRT's `abort` would exit with 3 and may start
/// Windows Error Reporting (ADR-278).
///
/// # Safety
/// Ends the process.
pub unsafe fn abort() -> ! {
    // SAFETY: ends the process.
    unsafe { _exit(134) }
}

// ---- memory ----

/// The page protection of `prot`.
fn page_protection(prot: c_int) -> u32 {
    if prot & PROT_WRITE != 0 {
        PAGE_READWRITE
    } else if prot & PROT_READ != 0 {
        PAGE_READONLY
    } else {
        PAGE_NOACCESS
    }
}

/// `mmap` for what the runtime asks of it: an anonymous private mapping
/// (reserved and committed: [`NORESERVE_LIMIT`]), or a file mapped
/// read-only and private from offset `off`. The address hint is ignored.
/// Mappings start at the 64 KiB allocation granularity.
///
/// # Safety
/// As for `mmap`.
pub unsafe fn mmap(
    _addr: *mut c_void,
    len: size_t,
    prot: c_int,
    flags: c_int,
    fd: c_int,
    off: c_long,
) -> *mut c_void {
    if len == 0 {
        set_errno(EINVAL);
        return MAP_FAILED;
    }
    if flags & MAP_ANONYMOUS != 0 {
        if flags & MAP_NORESERVE != 0 && len > NORESERVE_LIMIT {
            set_errno(ENOMEM);
            return MAP_FAILED;
        }
        // SAFETY: a new private mapping.
        let p = unsafe {
            VirtualAlloc(
                null_mut(),
                len,
                MEM_RESERVE | MEM_COMMIT,
                page_protection(prot),
            )
        };
        if p.is_null() {
            set_errno_win32();
            return MAP_FAILED;
        }
        return p;
    }
    if prot & PROT_WRITE != 0 || off < 0 {
        set_errno(EINVAL);
        return MAP_FAILED;
    }
    // SAFETY: the caller's descriptor; the mapping object is closed once
    // the view holds it.
    unsafe {
        let h = _get_osfhandle(fd);
        if h == INVALID_HANDLE {
            set_errno(9); // EBADF
            return MAP_FAILED;
        }
        let m = CreateFileMappingW(h, null_mut(), PAGE_READONLY, 0, 0, null());
        if m == 0 {
            set_errno_win32();
            return MAP_FAILED;
        }
        let off = off as u64;
        let p = MapViewOfFile(m, FILE_MAP_READ, (off >> 32) as u32, off as u32, len);
        if p.is_null() {
            set_errno_win32();
        }
        CloseHandle(m);
        if p.is_null() { MAP_FAILED } else { p }
    }
}

/// Unmaps a whole mapping of [`mmap`] (a view of a file, or anonymous
/// memory): 0, or `-1` with `errno`. Windows releases only whole
/// mappings; the runtime never unmaps part of one.
///
/// # Safety
/// `addr` must be the start of a mapping of [`mmap`].
pub unsafe fn munmap(addr: *mut c_void, _len: size_t) -> c_int {
    // SAFETY: the caller's mapping; `info` is written by VirtualQuery.
    unsafe {
        let mut info: MemoryInfo = core::mem::zeroed();
        if VirtualQuery(addr, &mut info, core::mem::size_of::<MemoryInfo>()) == 0 {
            set_errno_win32();
            return -1;
        }
        let ok = if info.kind == MEM_MAPPED {
            UnmapViewOfFile(addr)
        } else {
            VirtualFree(addr, 0, MEM_RELEASE)
        };
        if ok == 0 {
            set_errno_win32();
            return -1;
        }
    }
    0
}

/// `mprotect`: `VirtualProtect` (`PROT_NONE` is `PAGE_NOACCESS`).
///
/// # Safety
/// As for `mprotect`.
pub unsafe fn mprotect(addr: *mut c_void, len: size_t, prot: c_int) -> c_int {
    let mut old = 0u32;
    // SAFETY: the caller's committed pages.
    if unsafe { VirtualProtect(addr, len, page_protection(prot), &mut old) } == 0 {
        set_errno_win32();
        return -1;
    }
    0
}

/// Transparent huge pages: nothing to ask for on Windows.
///
/// # Safety
/// None (the range is not touched).
pub unsafe fn advise_hugepage(_p: *mut c_void, _len: size_t) {}

// ---- threads (ADR-278) ----

/// The size of a thread's stack as [`pthread_attr_setstacksize`] takes it:
/// the reservation rounds to the 64 KiB allocation granularity.
pub const fn stack_size(size: usize) -> usize {
    (size + 0xffff) & !0xffff
}

/// Keeps [`STACK_GUARANTEE`] bytes of the calling thread's stack for the
/// handler of a stack overflow.
fn guarantee_stack() {
    let mut size = STACK_GUARANTEE;
    // SAFETY: a plain call on the calling thread.
    unsafe { SetThreadStackGuarantee(&mut size) };
}

/// What a thread of [`pthread_create`] runs, and its result until
/// [`pthread_join`] takes it. A detached thread frees it at its end.
pub struct ThreadBox {
    f: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
    detached: bool,
    handle: Handle,
    result: *mut c_void,
}

/// The start of every thread of [`pthread_create`]: the stack guarantee,
/// then the function.
unsafe extern "system" fn thread_start(p: *mut c_void) -> u32 {
    let b = p as *mut ThreadBox;
    guarantee_stack();
    // SAFETY: the box written before the thread was created; a detached
    // thread owns it, a joinable one shares it with `pthread_join`, which
    // reads `result` only after the thread ended.
    unsafe {
        let r = ((*b).f)((*b).arg);
        if (*b).detached {
            free(b as *mut c_void);
        } else {
            (*b).result = r;
        }
    }
    0
}

/// # Safety
/// `a` must be writable.
pub unsafe fn pthread_attr_init(a: *mut pthread_attr_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe {
        a.write(pthread_attr_t {
            stack: 0,
            detached: 0,
        })
    };
    0
}

/// # Safety
/// `a` must be an initialized attribute object.
pub unsafe fn pthread_attr_setstacksize(a: *mut pthread_attr_t, size: size_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { (*a).stack = size };
    0
}

/// The guard below a thread's stack is the OS's.
///
/// # Safety
/// None.
pub unsafe fn pthread_attr_setguardsize(_a: *mut pthread_attr_t, _size: size_t) -> c_int {
    0
}

/// # Safety
/// `a` must be an initialized attribute object.
pub unsafe fn pthread_attr_setdetachstate(a: *mut pthread_attr_t, state: c_int) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { (*a).detached = state };
    0
}

/// # Safety
/// None.
pub unsafe fn pthread_attr_destroy(_a: *mut pthread_attr_t) -> c_int {
    0
}

/// Starts `f(arg)` on a new thread (`CreateThread`, the stack size a
/// reservation): 0, or `EAGAIN`. A detached thread's handle is closed at
/// once and `*t` is 0.
///
/// # Safety
/// `t` writable; `a` null or initialized; `f` safe to run with `arg`.
pub unsafe fn pthread_create(
    t: *mut pthread_t,
    a: *const pthread_attr_t,
    f: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
) -> c_int {
    // SAFETY: guaranteed by the caller; the box is ours until the thread
    // starts.
    unsafe {
        let (stack, detached) = if a.is_null() {
            (0, false)
        } else {
            ((*a).stack, (*a).detached == PTHREAD_CREATE_DETACHED)
        };
        let b = malloc(core::mem::size_of::<ThreadBox>()) as *mut ThreadBox;
        if b.is_null() {
            return EAGAIN;
        }
        b.write(ThreadBox {
            f,
            arg,
            detached,
            handle: 0,
            result: null_mut(),
        });
        let h = CreateThread(
            null_mut(),
            stack,
            thread_start,
            b as *mut c_void,
            STACK_SIZE_PARAM_IS_A_RESERVATION,
            null_mut(),
        );
        if h == 0 {
            free(b as *mut c_void);
            return EAGAIN;
        }
        if detached {
            // The thread may have freed the box already.
            CloseHandle(h);
            *t = 0;
        } else {
            (*b).handle = h;
            *t = b as pthread_t;
        }
    }
    0
}

/// Waits for the end of the joinable thread `t` and gives its result:
/// 0, or `ESRCH` for a detached thread.
///
/// # Safety
/// `t` must be a joinable thread of [`pthread_create`], joined once.
pub unsafe fn pthread_join(t: pthread_t, ret: *mut *mut c_void) -> c_int {
    if t == 0 {
        return 3; // ESRCH
    }
    let b = t as *mut ThreadBox;
    // SAFETY: guaranteed by the caller; the thread ended before `result`
    // is read.
    unsafe {
        WaitForSingleObject((*b).handle, INFINITE);
        CloseHandle((*b).handle);
        if !ret.is_null() {
            *ret = (*b).result;
        }
        free(b as *mut c_void);
    }
    0
}

// ---- fibers (ADR-282) ----

/// `FIBER_FLAG_FLOAT_SWITCH` (winbase.h): the fiber switch also saves
/// and restores the floating-point state.
const FIBER_FLAG_FLOAT_SWITCH: u32 = 0x1;
/// What a fiber of [`run_on_fiber`] commits of its stack at first; the OS
/// commits the rest through the fiber's guard page as the stack grows.
const FIBER_COMMIT: usize = 64 << 10;

/// What a fiber of [`run_on_fiber`] runs, and the fiber it goes back to.
struct FiberRun {
    f: unsafe extern "C" fn(*mut c_void),
    arg: *mut c_void,
    back: *mut c_void,
}

/// The start of a fiber of [`run_on_fiber`]: the stack guarantee (it is
/// the fiber's own, set while the fiber runs), the function, then back to
/// the fiber that switched here. It never returns: a fiber's start routine
/// that returns ends the thread.
unsafe extern "system" fn fiber_start(p: *mut c_void) {
    let run = p as *const FiberRun;
    guarantee_stack();
    // SAFETY: the FiberRun of `run_on_fiber`, whose frame waits for this
    // fiber to switch back.
    unsafe {
        ((*run).f)((*run).arg);
        SwitchToFiber((*run).back);
        // Never resumed: `run_on_fiber` deletes this fiber.
        abort()
    }
}

/// The calling thread's fiber: `GetCurrentFiber`, a macro of winnt.h
/// (not a function of kernel32), which reads the TEB's `FiberData`
/// (`NT_TIB` at `gs:[0]`, the field at 0x20).
fn current_fiber() -> *mut c_void {
    let p: *mut c_void;
    // SAFETY: reads a field of the calling thread's TEB.
    unsafe {
        core::arch::asm!(
            "mov {p}, qword ptr gs:[0x20]",
            p = out(reg) p,
            options(nostack, readonly, preserves_flags),
        );
    }
    p
}

/// Runs `f(arg)` on a new fiber whose stack reserves `reserve` bytes, and
/// returns true once it has returned; false, without calling `f`, when
/// the fiber cannot be made. The calling thread becomes a fiber for the
/// call (`ConvertThreadToFiberEx`) unless it is one already
/// (`IsThreadAFiber`), and becomes a thread again after it only in the
/// first case. The fiber's stack is address space until used (Win64);
/// the OS commits it through the fiber's guard page and switches the
/// TEB's stack fields with the fiber, so a stack overflow on it is an
/// ordinary `EXCEPTION_STACK_OVERFLOW`.
///
/// # Safety
/// `f` must return normally (nothing may unwind out of a fiber's start)
/// and be safe to run with `arg` on the calling thread.
pub unsafe fn run_on_fiber(
    f: unsafe extern "C" fn(*mut c_void),
    arg: *mut c_void,
    reserve: usize,
) -> bool {
    // SAFETY: the calls on the calling thread, in the order Microsoft's
    // documentation gives: the fiber is deleted from the thread's own
    // fiber, after it switched back (deleting the running fiber would end
    // the thread); `run` lives until then.
    unsafe {
        let converted = IsThreadAFiber() == 0;
        let back = if converted {
            ConvertThreadToFiberEx(null_mut(), FIBER_FLAG_FLOAT_SWITCH)
        } else {
            current_fiber()
        };
        if back.is_null() {
            return false;
        }
        let mut run = FiberRun { f, arg, back };
        let fiber = CreateFiberEx(
            FIBER_COMMIT,
            reserve,
            FIBER_FLAG_FLOAT_SWITCH,
            fiber_start,
            &raw mut run as *mut c_void,
        );
        if fiber.is_null() {
            if converted {
                ConvertFiberToThread();
            }
            return false;
        }
        SwitchToFiber(fiber);
        DeleteFiber(fiber);
        if converted {
            ConvertFiberToThread();
        }
    }
    true
}

/// # Safety
/// None.
pub unsafe fn sched_yield() -> c_int {
    // SAFETY: a plain call.
    unsafe { SwitchToThread() };
    0
}

/// `sysconf(_SC_NPROCESSORS_ONLN)`: the processors the process may run
/// on, the bits of its affinity mask (`GetProcessAffinityMask`). Before
/// Windows 11 a process runs in one processor group, so counting every
/// group would let the pool oversubscribe it. When the masks cannot be
/// read (zero for a process with threads in several groups), the
/// processors of the current group (`GetSystemInfo`).
///
/// # Safety
/// None.
pub unsafe fn sysconf(name: c_int) -> c_long {
    if name == SC_NPROCESSORS_ONLN {
        let (mut mask, mut system) = (0usize, 0usize);
        // SAFETY: plain calls with valid out pointers; `info` is written
        // by GetSystemInfo.
        unsafe {
            if GetProcessAffinityMask(GetCurrentProcess(), &mut mask, &mut system) != 0 && mask != 0
            {
                return mask.count_ones() as c_long;
            }
            let mut info: SystemInfo = core::mem::zeroed();
            GetSystemInfo(&mut info);
            return info.processors.max(1) as c_long;
        }
    }
    set_errno(EINVAL);
    -1
}

// ---- locks and condition variables ----

/// # Safety
/// `m` must be writable and not in use.
pub unsafe fn pthread_mutex_init(m: *mut pthread_mutex_t, _attr: *const c_void) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { m.write(pthread_mutex_t::INIT) };
    0
}

/// # Safety
/// None: an `SRWLOCK` needs no destruction.
pub unsafe fn pthread_mutex_destroy(_m: *mut pthread_mutex_t) -> c_int {
    0
}

/// # Safety
/// `m` must be a lock that the calling thread does not hold.
pub unsafe fn pthread_mutex_lock(m: *mut pthread_mutex_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { AcquireSRWLockExclusive(m) };
    0
}

/// # Safety
/// `m` must be held by the calling thread.
pub unsafe fn pthread_mutex_unlock(m: *mut pthread_mutex_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { ReleaseSRWLockExclusive(m) };
    0
}

/// 0 when the lock was taken, else `EBUSY`.
///
/// # Safety
/// `m` must be a lock.
pub unsafe fn pthread_mutex_trylock(m: *mut pthread_mutex_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    if unsafe { TryAcquireSRWLockExclusive(m) } != 0 {
        0
    } else {
        16 // EBUSY
    }
}

/// # Safety
/// `c` must be writable and not in use.
pub unsafe fn pthread_cond_init(c: *mut pthread_cond_t, _attr: *const c_void) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { c.write(pthread_cond_t::INIT) };
    0
}

/// # Safety
/// None: a `CONDITION_VARIABLE` needs no destruction.
pub unsafe fn pthread_cond_destroy(_c: *mut pthread_cond_t) -> c_int {
    0
}

/// # Safety
/// `m` must be held by the calling thread.
pub unsafe fn pthread_cond_wait(c: *mut pthread_cond_t, m: *mut pthread_mutex_t) -> c_int {
    // SAFETY: guaranteed by the caller; no time limit.
    unsafe { SleepConditionVariableSRW(c, m, INFINITE, 0) };
    0
}

/// # Safety
/// `c` must be a condition variable.
pub unsafe fn pthread_cond_signal(c: *mut pthread_cond_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { WakeConditionVariable(c) };
    0
}

/// # Safety
/// `c` must be a condition variable.
pub unsafe fn pthread_cond_broadcast(c: *mut pthread_cond_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { WakeAllConditionVariable(c) };
    0
}

// ---- clocks and randomness ----

/// The performance counter's frequency, asked once.
fn perf_freq() -> u64 {
    static FREQ: AtomicU64 = AtomicU64::new(0);
    let f = FREQ.load(Ordering::Relaxed);
    if f != 0 {
        return f;
    }
    let mut q = 0i64;
    // SAFETY: a valid out pointer; never fails since Windows XP.
    unsafe { QueryPerformanceFrequency(&mut q) };
    let f = (q as u64).max(1);
    FREQ.store(f, Ordering::Relaxed);
    f
}

/// `CLOCK_REALTIME` (`GetSystemTimePreciseAsFileTime`, 1601 moved to 1970)
/// and `CLOCK_MONOTONIC` (the performance counter): 0, or `-1` with
/// `EINVAL` for another clock.
///
/// # Safety
/// `ts` must be writable.
pub unsafe fn clock_gettime(clock: c_int, ts: *mut timespec) -> c_int {
    let (sec, nsec) = match clock {
        CLOCK_REALTIME => {
            let mut ft = FileTime { low: 0, high: 0 };
            // SAFETY: a valid out pointer.
            unsafe { GetSystemTimePreciseAsFileTime(&mut ft) };
            util::filetime_to_unix((u64::from(ft.high) << 32) | u64::from(ft.low))
        }
        CLOCK_MONOTONIC => {
            let mut c = 0i64;
            // SAFETY: a valid out pointer.
            unsafe { QueryPerformanceCounter(&mut c) };
            util::qpc_to_timespec(c as u64, perf_freq())
        }
        _ => {
            set_errno(EINVAL);
            return -1;
        }
    };
    // SAFETY: guaranteed by the caller.
    unsafe {
        (*ts).tv_sec = sec;
        (*ts).tv_nsec = nsec;
    }
    0
}

/// Fills `n` bytes at `buf` from the system's generator
/// (`BCryptGenRandom`, a chunk of at most 1 GiB a call): `n`, or `-1` with
/// `errno`.
///
/// # Safety
/// `buf` must be writable for `n` bytes.
pub unsafe fn random_bytes(buf: *mut c_void, n: size_t) -> ssize_t {
    let mut done = 0;
    while done < n {
        let k = (n - done).min(1 << 30);
        // SAFETY: inside the caller's buffer.
        let s = unsafe {
            BCryptGenRandom(
                null_mut(),
                (buf as *mut u8).add(done),
                k as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if s != 0 {
            set_errno(windows_errno::ntstatus_to_linux(s));
            return -1;
        }
        done += k;
    }
    n as ssize_t
}

// ---- UTF-16 paths (ADR-280) ----

/// A NUL-terminated UTF-16 copy of a UTF-8 path, in a malloc'ed buffer
/// freed when dropped.
struct WidePath {
    p: *mut u16,
    len: usize,
    cap: usize,
}

impl WidePath {
    /// `path` as UTF-16 with room for `extra` more units before the NUL;
    /// `None` with `errno` set (`EILSEQ` for a path that is not well-formed
    /// UTF-8, `ENOMEM`).
    ///
    /// # Safety
    /// `path` must be a NUL-terminated string.
    unsafe fn new(path: *const c_char, extra: usize) -> Option<WidePath> {
        // SAFETY: guaranteed by the caller.
        let s = unsafe { core::ffi::CStr::from_ptr(path) }.to_bytes();
        let cap = s.len() + extra + 1;
        // SAFETY: a fresh zeroed buffer of `cap` units.
        let p = unsafe { calloc(cap, 2) } as *mut u16;
        if p.is_null() {
            set_errno(ENOMEM);
            return None;
        }
        let mut w = WidePath { p, len: 0, cap };
        // SAFETY: the buffer is `cap` units long.
        let dst = unsafe { core::slice::from_raw_parts_mut(p, cap) };
        match util::utf8_to_utf16(s, &mut dst[..s.len()]) {
            Some(n) => {
                dst[n] = 0;
                w.len = n;
                Some(w)
            }
            None => {
                set_errno(EILSEQ);
                None
            }
        }
    }

    /// Appends `u` (within the room of `new`).
    fn push(&mut self, u: u16) {
        if self.len + 1 < self.cap {
            // SAFETY: inside the buffer, with room for the NUL.
            unsafe {
                *self.p.add(self.len) = u;
                *self.p.add(self.len + 1) = 0;
            }
            self.len += 1;
        }
    }

    /// The last unit, if any.
    fn last(&self) -> Option<u16> {
        // SAFETY: inside the buffer.
        (self.len > 0).then(|| unsafe { *self.p.add(self.len - 1) })
    }

    fn ptr(&self) -> *const u16 {
        self.p
    }
}

impl Drop for WidePath {
    fn drop(&mut self) {
        // SAFETY: the buffer of `new`.
        unsafe { free(self.p as *mut c_void) };
    }
}

/// `f` on the UTF-16 form of `path`, or `-1` with `errno` when it cannot
/// be made.
///
/// # Safety
/// `path` must be a NUL-terminated string.
unsafe fn with_wide(path: *const c_char, f: impl FnOnce(*const u16) -> c_int) -> c_int {
    // SAFETY: guaranteed by the caller.
    match unsafe { WidePath::new(path, 0) } {
        Some(w) => f(w.ptr()),
        None => -1,
    }
}

/// 0 for a Win32 success (`ok` not 0), else `-1` with `errno`.
fn win32_status(ok: i32) -> c_int {
    if ok == 0 {
        set_errno_win32();
        -1
    } else {
        0
    }
}

// ---- files ----

/// What `CreateFileW` is asked for the UCRT's `flags`: the access, the
/// disposition, and the flags and attributes (`mode` gives only whether a
/// new file is writable).
fn create_file_args(flags: c_int, mode: c_uint) -> (u32, u32, u32) {
    let access = match flags & 3 {
        O_WRONLY => GENERIC_WRITE,
        O_RDWR => GENERIC_READ | GENERIC_WRITE,
        _ => GENERIC_READ,
    };
    let (creat, excl, trunc) = (
        flags & O_CREAT != 0,
        flags & O_EXCL != 0,
        flags & O_TRUNC != 0,
    );
    let disposition = match (creat, excl, trunc) {
        (true, true, _) => CREATE_NEW,
        (true, false, true) => CREATE_ALWAYS,
        (true, false, false) => OPEN_ALWAYS,
        (false, _, true) => TRUNCATE_EXISTING,
        (false, _, false) => OPEN_EXISTING,
    };
    let attrs = if creat && mode & 0o200 == 0 {
        FILE_ATTRIBUTE_READONLY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    (access, disposition, attrs | FILE_FLAG_BACKUP_SEMANTICS)
}

/// Opens `path` with the UCRT's `flags` (`O_NONBLOCK` dropped): a UCRT
/// descriptor, binary and not inherited, or `-1` with `errno`. The file
/// is opened with `CreateFileW`, sharing reading, writing and deletion as
/// Linux does (`unlink` and `rename` of an open or mapped file work; its
/// name stays until the last handle is closed), then given a descriptor
/// (`_open_osfhandle`). `O_APPEND` writes at the end; a directory opens
/// too (`FILE_FLAG_BACKUP_SEMANTICS`).
///
/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn open(path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    let (access, disposition, attrs) = create_file_args(flags, mode);
    // SAFETY: guaranteed by the caller; a NUL-terminated wide path; no
    // security attributes, so the handle is not inherited; the handle is
    // the descriptor's once `_open_osfhandle` succeeds, else closed here.
    unsafe {
        with_wide(path, |w| {
            let h = CreateFileW(
                w,
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null_mut(),
                disposition,
                attrs,
                0,
            );
            if h == INVALID_HANDLE {
                set_errno_win32();
                return -1;
            }
            let fd = _open_osfhandle(h, (flags & O_APPEND) | O_BINARY | O_CLOEXEC);
            if fd < 0 {
                CloseHandle(h);
            }
            fd
        })
    }
}

/// # Safety
/// `fd` must be the caller's.
pub unsafe fn close(fd: c_int) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { _close(fd) }
}

/// Reads at most `i32::MAX` bytes (a shorter read, as POSIX allows).
///
/// # Safety
/// `buf` must be writable for `n` bytes.
pub unsafe fn read(fd: c_int, buf: *mut c_void, n: size_t) -> ssize_t {
    let k = n.min(i32::MAX as usize) as c_uint;
    // SAFETY: guaranteed by the caller.
    unsafe { _read(fd, buf, k) as ssize_t }
}

/// Writes `n` bytes, in chunks of at most 1 GiB: the bytes written, or
/// `-1` with `errno`. On a console (standard output or error) the text is
/// written as UTF-16 ([`console_write`]).
///
/// # Safety
/// `buf` must be readable for `n` bytes.
pub unsafe fn write(fd: c_int, buf: *const c_void, n: size_t) -> ssize_t {
    if (fd == 1 || fd == 2)
        && let Some(h) = console(fd)
    {
        // SAFETY: guaranteed by the caller.
        return unsafe { console_write(fd, h, buf as *const u8, n) };
    }
    let mut done = 0;
    while done < n {
        let k = (n - done).min(1 << 30) as c_uint;
        // SAFETY: inside the caller's buffer.
        let r = unsafe { _write(fd, (buf as *const u8).add(done) as *const c_void, k) };
        if r < 0 {
            return if done > 0 { done as ssize_t } else { -1 };
        }
        done += r as usize;
        if (r as c_uint) < k {
            break;
        }
    }
    done as ssize_t
}

/// Whether standard output and error are consoles, decided at their first
/// use ([`console`]): 0 not yet, [`INVALID_HANDLE`] not a console, else
/// the console's handle.
static CONSOLE: [AtomicIsize; 2] = [const { AtomicIsize::new(0) }; 2];

/// The console handle of `fd`, if it is a console. For standard output
/// and error it is decided once, at the first use, and kept (no system
/// call on each write): a program that moves descriptor 1 or 2 itself
/// after that is not noticed.
fn console(fd: c_int) -> Option<Handle> {
    if fd == 1 || fd == 2 {
        let slot = &CONSOLE[(fd - 1) as usize];
        let mut h = slot.load(Ordering::Relaxed);
        if h == 0 {
            h = probe_console(fd).unwrap_or(INVALID_HANDLE);
            slot.store(h, Ordering::Relaxed);
        }
        return (h != INVALID_HANDLE).then_some(h);
    }
    probe_console(fd)
}

/// The console handle of `fd`, if it is a console (`GetConsoleMode`).
fn probe_console(fd: c_int) -> Option<Handle> {
    // SAFETY: plain calls; an invalid descriptor gives -1 (the invalid
    // parameter handler of `process_setup` returns).
    unsafe {
        let h = _get_osfhandle(fd);
        let mut mode = 0u32;
        (h != INVALID_HANDLE && h != -2 && GetConsoleMode(h, &mut mode) != 0).then_some(h)
    }
}

/// Whether `fd` is a console, as Linux's `isatty` asks of a terminal (the
/// UCRT's `_isatty` also says yes for `NUL`).
///
/// # Safety
/// None.
pub unsafe fn isatty(fd: c_int) -> c_int {
    c_int::from(console(fd).is_some())
}

/// The start of a UTF-8 sequence that a write to a console ended in, kept
/// for the next write (standard output and error).
struct Carry {
    buf: [u8; 4],
    len: usize,
}

static CARRY: [Global<Carry>; 2] = [const {
    Global::new(Carry {
        buf: [0; 4],
        len: 0,
    })
}; 2];
static CARRY_BUSY: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

/// Writes all of `units` to the console `h`: false with `errno` on failure.
///
/// # Safety
/// `h` must be a console.
unsafe fn write_console_all(h: Handle, mut units: &[u16]) -> bool {
    while !units.is_empty() {
        let mut n = 0u32;
        // SAFETY: a valid buffer of its length.
        let ok =
            unsafe { WriteConsoleW(h, units.as_ptr(), units.len() as u32, &mut n, null_mut()) };
        if ok == 0 {
            set_errno_win32();
            return false;
        }
        if n == 0 {
            break;
        }
        units = &units[(n as usize).min(units.len())..];
    }
    true
}

/// Writes the UTF-8 bytes at `p` to the console `h` of `fd` (1 or 2) as
/// UTF-16 (`WriteConsoleW`), each ill-formed sequence as U+FFFD: `n`, or
/// `-1` with `errno`. A sequence split at the end of the write is kept for
/// the next one; when another thread writes to the same console at the
/// same moment, this write converts its own bytes only.
///
/// # Safety
/// `p` must be readable for `n` bytes; `h` the console of `fd`.
unsafe fn console_write(fd: c_int, h: Handle, p: *const u8, n: size_t) -> ssize_t {
    let i = (fd - 1) as usize;
    let owned = CARRY_BUSY[i]
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_ok();
    let mut tmp = [0u8; 512];
    let mut out = [0u16; 512];
    let mut clen = 0;
    if owned {
        // SAFETY: the flag gives this thread the carry.
        let c = unsafe { CARRY[i].get() };
        tmp[..c.len].copy_from_slice(&c.buf[..c.len]);
        clen = c.len;
        c.len = 0;
    }
    // SAFETY: guaranteed by the caller.
    let src = unsafe { core::slice::from_raw_parts(p, n) };
    let mut done = 0;
    let mut ok = true;
    loop {
        let k = (n - done).min(tmp.len() - clen);
        tmp[clen..clen + k].copy_from_slice(&src[done..done + k]);
        done += k;
        let len = clen + k;
        let last = done == n;
        let (used, units) = util::utf8_to_utf16_lossy(&tmp[..len], &mut out, last && !owned);
        // SAFETY: the caller's console.
        if !unsafe { write_console_all(h, &out[..units]) } {
            ok = false;
            break;
        }
        tmp.copy_within(used..len, 0);
        clen = len - used;
        if last {
            break;
        }
    }
    if owned {
        if ok && clen <= 4 {
            // SAFETY: the flag gives this thread the carry.
            let c = unsafe { CARRY[i].get() };
            c.buf[..clen].copy_from_slice(&tmp[..clen]);
            c.len = clen;
        }
        CARRY_BUSY[i].store(false, Ordering::Release);
    }
    if ok { n as ssize_t } else { -1 }
}

/// # Safety
/// `st` must be writable.
pub unsafe fn fstat(fd: c_int, st: *mut stat_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { _fstat64(fd, st) }
}

/// # Safety
/// `path` must be a NUL-terminated string; `st` writable.
pub unsafe fn stat(path: *const c_char, st: *mut stat_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { with_wide(path, |w| _wstat64(w, st)) }
}

/// [`stat`]: the UCRT does not tell symbolic links apart.
///
/// # Safety
/// As for [`stat`].
pub unsafe fn lstat(path: *const c_char, st: *mut stat_t) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { stat(path, st) }
}

/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn unlink(path: *const c_char) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { with_wide(path, |w| _wunlink(w)) }
}

/// Creates a directory; Windows has no permission bits to give it.
///
/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn mkdir(path: *const c_char, _mode: u32) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { with_wide(path, |w| _wmkdir(w)) }
}

/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn rmdir(path: *const c_char) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { with_wide(path, |w| _wrmdir(w)) }
}

/// Renames `from` to `to`, replacing `to` as POSIX does
/// (`MoveFileExW(MOVEFILE_REPLACE_EXISTING)`).
///
/// # Safety
/// Both must be NUL-terminated strings.
pub unsafe fn rename(from: *const c_char, to: *const c_char) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe {
        with_wide(from, |f| {
            with_wide(to, |t| {
                win32_status(MoveFileExW(f, t, MOVEFILE_REPLACE_EXISTING))
            })
        })
    }
}

/// A pipe whose two ends are binary and not inherited (`_pipe`).
///
/// # Safety
/// `fds` must be writable for two descriptors.
pub unsafe fn pipe_cloexec(fds: *mut c_int) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { _pipe(fds, 64 << 10, O_BINARY | O_CLOEXEC) }
}

/// The working directory as UTF-8 in `buf` (`size` bytes with the NUL):
/// `buf`, or null with `errno` (`ERANGE` when it does not fit).
///
/// # Safety
/// `buf` must be writable for `size` bytes.
pub unsafe fn getcwd(buf: *mut c_char, size: size_t) -> *mut c_char {
    // SAFETY: plain calls; the wide buffer is ours and freed before
    // returning; the result fits in the caller's buffer.
    unsafe {
        let need = GetCurrentDirectoryW(0, null_mut());
        if need == 0 {
            set_errno_win32();
            return null_mut();
        }
        let w = malloc(need as usize * 2) as *mut u16;
        if w.is_null() {
            set_errno(ENOMEM);
            return null_mut();
        }
        let n = GetCurrentDirectoryW(need, w);
        let r = if n == 0 {
            set_errno_win32();
            null_mut()
        } else if n >= need {
            // Changed in between to a longer one.
            set_errno(ERANGE);
            null_mut()
        } else {
            let wide = core::slice::from_raw_parts(w, n as usize);
            let len = util::utf8_len_of_utf16(wide);
            if len + 1 > size {
                set_errno(ERANGE);
                null_mut()
            } else {
                // Zeroed first: the caller's buffer may be uninitialized.
                core::ptr::write_bytes(buf as *mut u8, 0, len + 1);
                let dst = core::slice::from_raw_parts_mut(buf as *mut u8, len + 1);
                let k = util::utf16_to_utf8(wide, dst);
                dst[k] = 0;
                buf
            }
        };
        free(w as *mut c_void);
        r
    }
}

/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn chdir(path: *const c_char) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe { with_wide(path, |w| win32_status(SetCurrentDirectoryW(w))) }
}

/// The DNS host name as UTF-8 in `name` (`len` bytes, with the NUL):
/// 0, or `-1` with `errno` (`ENAMETOOLONG` when it does not fit).
///
/// # Safety
/// `name` must be writable for `len` bytes.
pub unsafe fn gethostname(name: *mut c_char, len: size_t) -> c_int {
    let mut w = [0u16; 256];
    let mut n = w.len() as u32;
    // SAFETY: a buffer of `n` units.
    if unsafe { GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, w.as_mut_ptr(), &mut n) } == 0 {
        set_errno_win32();
        return -1;
    }
    let wide = &w[..(n as usize).min(w.len())];
    let need = util::utf8_len_of_utf16(wide) + 1;
    if need > len {
        set_errno(ENAMETOOLONG);
        return -1;
    }
    // SAFETY: guaranteed by the caller (`need <= len`); zeroed first, as
    // the caller's buffer may be uninitialized.
    let dst = unsafe {
        core::ptr::write_bytes(name as *mut u8, 0, need);
        core::slice::from_raw_parts_mut(name as *mut u8, need)
    };
    let k = util::utf16_to_utf8(wide, dst);
    dst[k] = 0;
    0
}

/// A directory stream of [`opendir`].
struct Dir {
    /// The search handle; [`INVALID_HANDLE`] for a directory without
    /// entries.
    handle: Handle,
    /// Whether `data` holds an entry not yet returned.
    first: bool,
    data: FindData,
    ent: dirent,
}

/// Opens the directory `path` (`FindFirstFileW` on `path\*`): the stream,
/// or null with `errno` (`ENOTDIR` for a file).
///
/// # Safety
/// `path` must be a NUL-terminated string.
pub unsafe fn opendir(path: *const c_char) -> *mut c_void {
    // SAFETY: guaranteed by the caller; the stream is ours until closedir.
    unsafe {
        let Some(mut w) = WidePath::new(path, 2) else {
            return null_mut();
        };
        let attrs = GetFileAttributesW(w.ptr());
        if attrs == INVALID_FILE_ATTRIBUTES {
            set_errno_win32();
            return null_mut();
        }
        if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
            set_errno(ENOTDIR);
            return null_mut();
        }
        if !matches!(w.last(), Some(0x5C | 0x2F) | None) {
            w.push(0x5C); // '\'
        }
        w.push(0x2A); // '*'
        // Zeroed, so that `readdir` forms its slice over initialized bytes.
        let d = calloc(1, core::mem::size_of::<Dir>()) as *mut Dir;
        if d.is_null() {
            set_errno(ENOMEM);
            return null_mut();
        }
        let h = FindFirstFileW(w.ptr(), &raw mut (*d).data);
        if h == INVALID_HANDLE {
            if GetLastError() != ERROR_FILE_NOT_FOUND {
                set_errno_win32();
                free(d as *mut c_void);
                return null_mut();
            }
            (*d).first = false;
        } else {
            (*d).first = true;
        }
        (*d).handle = h;
        d as *mut c_void
    }
}

/// The next entry of the stream (`.` and `..` included, as on Linux), or
/// null at the end (`errno` untouched) or on an error (`errno` set).
///
/// # Safety
/// `dir` must be a stream of [`opendir`].
pub unsafe fn readdir(dir: *mut c_void) -> *mut dirent {
    let d = dir as *mut Dir;
    // SAFETY: guaranteed by the caller.
    unsafe {
        if (*d).first {
            (*d).first = false;
        } else {
            if (*d).handle == INVALID_HANDLE {
                return null_mut();
            }
            if FindNextFileW((*d).handle, &raw mut (*d).data) == 0 {
                if GetLastError() != ERROR_NO_MORE_FILES {
                    set_errno_win32();
                }
                return null_mut();
            }
        }
        let name = &(&(*d).data.name)[..];
        let n = name.iter().position(|&u| u == 0).unwrap_or(name.len());
        let out = core::slice::from_raw_parts_mut(
            (&raw mut (*d).ent.d_name) as *mut u8,
            core::mem::size_of::<dirent>(),
        );
        // The last byte is kept for the NUL.
        let cap = out.len() - 1;
        let k = util::utf16_to_utf8(&name[..n], &mut out[..cap]);
        out[k] = 0;
        &raw mut (*d).ent
    }
}

/// # Safety
/// `dir` must be a stream of [`opendir`], not used afterwards.
pub unsafe fn closedir(dir: *mut c_void) -> c_int {
    let d = dir as *mut Dir;
    // SAFETY: guaranteed by the caller.
    unsafe {
        if (*d).handle != INVALID_HANDLE {
            FindClose((*d).handle);
        }
        free(d as *mut c_void);
    }
    0
}

// ---- the environment and the command line (ADR-280) ----

/// The environment as UTF-8 `NAME=value` strings, NULL-terminated, made
/// once from `GetEnvironmentStringsW` ([`environ_ptr`]): 0 not made, 1
/// being made, 2 made.
static ENV_STATE: AtomicU8 = AtomicU8::new(0);
static ENV_TABLE: AtomicPtr<*const c_char> = AtomicPtr::new(null_mut());
/// The table when the environment cannot be read: no variable.
static EMPTY_ENV: [usize; 1] = [0];

/// The UTF-16 strings of an environment block `env`, each without its NUL;
/// those that start with `=` (the working directories of drives) are left
/// out.
///
/// # Safety
/// `env` must be an environment block (strings, then an empty one).
unsafe fn env_strings(env: *const u16, mut f: impl FnMut(&[u16])) {
    let mut p = env;
    // SAFETY: guaranteed by the caller.
    unsafe {
        loop {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            let s = core::slice::from_raw_parts(p, n);
            if s[0] != u16::from(b'=') {
                f(s);
            }
            p = p.add(n + 1);
        }
    }
}

/// Builds the UTF-8 table of the environment, in one allocation: the
/// pointers, then the strings. Null when it cannot.
fn build_env() -> *mut *const c_char {
    // SAFETY: the block is the OS's until freed; the table is sized from
    // the same strings it is filled with.
    unsafe {
        let env = GetEnvironmentStringsW();
        if env.is_null() {
            return null_mut();
        }
        let (mut count, mut bytes) = (0usize, 0usize);
        env_strings(env, |s| {
            count += 1;
            bytes += util::utf8_len_of_utf16(s) + 1;
        });
        let head = (count + 1) * core::mem::size_of::<*const c_char>();
        let t = calloc(head + bytes, 1) as *mut *const c_char;
        if !t.is_null() {
            let text = core::slice::from_raw_parts_mut((t as *mut u8).add(head), bytes);
            let (mut i, mut at) = (0, 0);
            env_strings(env, |s| {
                let k = util::utf16_to_utf8(s, &mut text[at..]);
                text[at + k] = 0;
                *t.add(i) = text[at..].as_ptr() as *const c_char;
                i += 1;
                at += k + 1;
            });
            *t.add(i) = null();
        }
        FreeEnvironmentStringsW(env);
        t
    }
}

/// The environment of the process as a UTF-8 `environ` (made at the
/// first use; variables set afterwards are not in it).
pub fn environ_ptr() -> *const *const c_char {
    loop {
        match ENV_STATE.load(Ordering::Acquire) {
            2 => return ENV_TABLE.load(Ordering::Relaxed),
            0 if ENV_STATE
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_ok() =>
            {
                let mut t = build_env();
                if t.is_null() {
                    t = EMPTY_ENV.as_ptr() as *mut *const c_char;
                }
                ENV_TABLE.store(t, Ordering::Relaxed);
                ENV_STATE.store(2, Ordering::Release);
                return t;
            }
            _ => core::hint::spin_loop(),
        }
    }
}

/// The value of the variable `name` in the UTF-8 environment, its name
/// compared without regard to ASCII case as Windows does; null when unset.
///
/// # Safety
/// `name` must be a NUL-terminated string.
pub unsafe fn getenv(name: *const c_char) -> *const c_char {
    // SAFETY: guaranteed by the caller; the table's strings live as long as
    // the process.
    unsafe {
        let name = core::ffi::CStr::from_ptr(name).to_bytes();
        let mut e = environ_ptr();
        while !(*e).is_null() {
            let s = core::ffi::CStr::from_ptr(*e).to_bytes();
            if s.len() > name.len()
                && s[name.len()] == b'='
                && s[..name.len()].eq_ignore_ascii_case(name)
            {
                return (*e).add(name.len() + 1);
            }
            e = e.add(1);
        }
        null()
    }
}

/// The arguments of the process as UTF-8, from `GetCommandLineW` by the C
/// runtime's rules (`windows_util::parse_command_line`): the count and
/// the NULL-terminated vector, in one allocation; `(0, null)` when it
/// cannot be made.
fn args() -> (c_int, *const *const c_char) {
    // SAFETY: the OS's command line lives as long as the process; the
    // buffers are sized from it (an argument has at most its units, and
    // each separator at most one more).
    unsafe {
        let cmd = GetCommandLineW();
        if cmd.is_null() {
            return (0, null());
        }
        let mut len = 0;
        while *cmd.add(len) != 0 {
            len += 1;
        }
        let cmd = core::slice::from_raw_parts(cmd, len);
        // The arguments as UTF-16, each followed by a NUL.
        let wcap = 2 * len + 2;
        let w = calloc(wcap, 2) as *mut u16;
        if w.is_null() {
            return (0, null());
        }
        let wide = core::slice::from_raw_parts_mut(w, wcap);
        let (mut at, mut argc) = (0, 0usize);
        util::parse_command_line(cmd, |a| {
            if at < wcap {
                wide[at] = match a {
                    Arg::Unit(u) => u,
                    Arg::End => {
                        argc += 1;
                        0
                    }
                };
                at += 1;
            }
        });
        let units = &wide[..at];
        let bytes = util::utf8_len_of_utf16(units);
        let head = (argc + 1) * core::mem::size_of::<*const c_char>();
        let v = calloc(head + bytes, 1) as *mut *const c_char;
        if v.is_null() {
            free(w as *mut c_void);
            return (0, null());
        }
        let text = core::slice::from_raw_parts_mut((v as *mut u8).add(head), bytes);
        let (mut i, mut out) = (0, 0);
        for arg in units.split(|&u| u == 0).take(argc) {
            let k = util::utf16_to_utf8(arg, &mut text[out..]);
            text[out + k] = 0;
            *v.add(i) = text[out..].as_ptr() as *const c_char;
            i += 1;
            out += k + 1;
        }
        *v.add(i) = null();
        free(w as *mut c_void);
        (i as c_int, v)
    }
}

/// Does nothing, so that a UCRT function given an invalid parameter (a
/// closed descriptor) returns its error (`EBADF`, `EINVAL`) as on Linux,
/// instead of ending the process.
unsafe extern "C" fn ignore_invalid_parameter(
    _expr: *const u16,
    _func: *const u16,
    _file: *const u16,
    _line: c_uint,
    _reserved: usize,
) {
}

/// The set-up of the process that the shims depend on: 0 not done, 1
/// being done, 2 done ([`process_setup`]).
static SETUP_STATE: AtomicU8 = AtomicU8::new(0);

/// The process-wide set-up of the Windows layer, done once however often
/// it is called: no dialog on a crash or a missing drive (a remote test
/// would hang on it), UCRT errors as return values (the invalid-parameter
/// handler: without it a closed descriptor ends the process), and binary
/// standard streams. [`startup`] calls it; so do the unit tests, where
/// `start::main` does not run.
pub fn process_setup() {
    loop {
        match SETUP_STATE.load(Ordering::Acquire) {
            2 => return,
            0 if SETUP_STATE
                .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
                .is_ok() =>
            {
                // SAFETY: plain calls; each sets process-wide state that
                // nothing else in the runtime changes.
                unsafe {
                    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
                    _set_invalid_parameter_handler(Some(
                        ignore_invalid_parameter as InvalidParameterHandler,
                    ));
                    for fd in 0..3 {
                        _setmode(fd, O_BINARY);
                    }
                }
                SETUP_STATE.store(2, Ordering::Release);
                return;
            }
            _ => core::hint::spin_loop(),
        }
    }
}

/// The start-up of the process on Windows (`start::main`): the
/// process-wide set-up ([`process_setup`]), the main thread's stack
/// guarantee, and the arguments from the UTF-16 command line (the CRT's
/// `argv` is in the ANSI code page).
///
/// # Safety
/// Once, at start-up, before any other thread.
pub unsafe fn startup() -> (c_int, *const *const c_char) {
    process_setup();
    guarantee_stack();
    environ_ptr();
    args()
}

// ---- signals: none on Windows (FEAT-1043) ----

impl sigset_t {
    /// No signal.
    pub const EMPTY: sigset_t = sigset_t { bits: 0 };
    /// Every signal.
    pub const FULL: sigset_t = sigset_t { bits: !0 };

    /// The signals of `mask`: bit `s - 1` for the signal `s`.
    pub fn from_mask(mask: u64) -> sigset_t {
        sigset_t { bits: mask }
    }

    /// Adds the signal `sig` (1 to 64).
    pub fn add(&mut self, sig: c_int) {
        self.bits |= 1 << (sig - 1);
    }

    /// Removes the signal `sig` (1 to 64).
    pub fn remove(&mut self, sig: c_int) {
        self.bits &= !(1u64 << (sig - 1));
    }

    /// Whether the set holds the signal `sig` (1 to 64).
    pub fn contains(&self, sig: c_int) -> bool {
        self.bits & (1 << (sig - 1)) != 0
    }
}

impl sigaction_t {
    /// The action `handler` with `flags` and an empty mask.
    pub fn new(handler: usize, flags: c_int) -> sigaction_t {
        sigaction_t {
            sa_sigaction: handler,
            sa_mask: sigset_t::EMPTY,
            sa_flags: flags,
        }
    }
}

/// Accepted and without effect: no signal is delivered on Windows. The
/// runtime's report of a stack overflow is a vectored exception handler
/// (`start::on_exception`).
///
/// # Safety
/// None.
pub unsafe fn sigaction(_sig: c_int, _act: *const sigaction_t, old: *mut sigaction_t) -> c_int {
    if !old.is_null() {
        // SAFETY: guaranteed writable by the caller.
        unsafe { old.write(sigaction_t::new(0, 0)) };
    }
    0
}

/// Accepted and without effect (no signals); the old mask is empty.
///
/// # Safety
/// `old` null or writable.
pub unsafe fn pthread_sigmask(_how: c_int, _set: *const sigset_t, old: *mut sigset_t) -> c_int {
    if !old.is_null() {
        // SAFETY: guaranteed by the caller.
        unsafe { old.write(sigset_t::EMPTY) };
    }
    0
}

/// No alternate signal stack: the stack guarantee of each thread stands in
/// for it.
///
/// # Safety
/// None.
pub unsafe fn sigaltstack(_ss: *const stack_t, _old: *mut stack_t) -> c_int {
    0
}

/// # Safety
/// None: ends the program.
pub unsafe fn raise(_sig: c_int) -> c_int {
    super::unsupported("raising a signal")
}

/// # Safety
/// None: ends the program.
pub unsafe fn kill(_pid: c_int, _sig: c_int) -> c_int {
    super::unsupported("sending a signal")
}

/// # Safety
/// None: ends the program.
pub unsafe fn sigtimedwait(
    _set: *const sigset_t,
    _info: *mut siginfo_t,
    _timeout: *const timespec,
) -> c_int {
    super::unsupported("waiting for a signal")
}

/// # Safety
/// None: ends the program.
pub unsafe fn signalfd(_fd: c_int, _mask: *const sigset_t, _flags: c_int) -> c_int {
    super::unsupported("a signal descriptor")
}

/// # Safety
/// None: ends the program.
pub unsafe fn signalfd_read(_fd: c_int) -> c_int {
    super::unsupported("a signal descriptor")
}

/// Called before the runtime closes the descriptor `fd` (`net.rs`,
/// `stdio.rs`): nothing on Windows, where no descriptor watches signals
/// (`signalfd` is not supported; macOS ends such watches here).
#[inline(always)]
pub fn fd_closing(_fd: c_int) {}

// ---- processes and polling: not ported (FEAT-1043) ----

const SPAWN: &str = "starting a process";

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawn_file_actions_init(_a: *mut posix_spawn_file_actions_t) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawn_file_actions_destroy(_a: *mut posix_spawn_file_actions_t) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawn_file_actions_adddup2(
    _a: *mut posix_spawn_file_actions_t,
    _fd: c_int,
    _newfd: c_int,
) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawn_file_actions_addopen(
    _a: *mut posix_spawn_file_actions_t,
    _fd: c_int,
    _path: *const c_char,
    _flags: c_int,
    _mode: u32,
) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnattr_init(_a: *mut posix_spawnattr_t) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnattr_destroy(_a: *mut posix_spawnattr_t) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnattr_setflags(_a: *mut posix_spawnattr_t, _flags: i16) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnattr_setsigmask(
    _a: *mut posix_spawnattr_t,
    _set: *const sigset_t,
) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnattr_setsigdefault(
    _a: *mut posix_spawnattr_t,
    _set: *const sigset_t,
) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn posix_spawnp(
    _pid: *mut c_int,
    _file: *const c_char,
    _actions: *const posix_spawn_file_actions_t,
    _attr: *const posix_spawnattr_t,
    _argv: *const *const c_char,
    _envp: *const *const c_char,
) -> c_int {
    super::unsupported(SPAWN)
}

/// # Safety
/// None: ends the program.
pub unsafe fn waitpid(_pid: c_int, _status: *mut c_int, _options: c_int) -> c_int {
    super::unsupported("waiting for a process")
}

/// # Safety
/// None: ends the program.
pub unsafe fn poll(_fds: *mut pollfd, _n: u64, _timeout: c_int) -> c_int {
    super::unsupported("poll")
}

// `fcntl` is variadic in the runtime's calls (two or three arguments), and
// Rust cannot define a variadic function: the declaration names a symbol
// of the block below, which jumps to `fcntl_unsupported`, so the arguments
// are never read.
unsafe extern "C" {
    /// Not ported (descriptor flags, FEAT-1043): ends the program.
    #[link_name = "cirka_win_fcntl"]
    pub fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

core::arch::global_asm!(
    ".section .text$cirka_win_fcntl,\"xr\"",
    ".p2align 4",
    ".globl cirka_win_fcntl",
    "cirka_win_fcntl:",
    "jmp {f}",
    ".text",
    f = sym fcntl_unsupported,
);

// Used through the `sym` operand above.
#[allow(dead_code)]
extern "C" fn fcntl_unsupported() -> ! {
    super::unsupported("fcntl")
}

/// The UCRT's limit of descriptors, which [`setrlimit`] does not change.
///
/// # Safety
/// `rl` must be writable.
pub unsafe fn getrlimit(_res: c_int, rl: *mut rlimit) -> c_int {
    // SAFETY: guaranteed by the caller.
    unsafe {
        rl.write(rlimit {
            rlim_cur: FD_LIMIT_CAP,
            rlim_max: FD_LIMIT_CAP,
        })
    };
    0
}

/// Accepted and without effect.
///
/// # Safety
/// None.
pub unsafe fn setrlimit(_res: c_int, _rl: *const rlimit) -> c_int {
    0
}

// ---- sockets: not ported (Winsock, FEAT-1043) ----

const SOCKETS: &str = "sockets";

/// # Safety
/// None: ends the program.
pub unsafe fn socket_nonblock(_domain: c_int, _ty: c_int, _proto: c_int) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn accept_nonblock(_fd: c_int) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn setsockopt(
    _fd: c_int,
    _level: c_int,
    _name: c_int,
    _val: *const c_void,
    _len: u32,
) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn getsockopt(
    _fd: c_int,
    _level: c_int,
    _name: c_int,
    _val: *mut c_void,
    _len: *mut u32,
) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn bind(_fd: c_int, _addr: *const sockaddr_storage, _len: u32) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn listen(_fd: c_int, _backlog: c_int) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn connect(_fd: c_int, _addr: *const sockaddr_storage, _len: u32) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn getsockname(_fd: c_int, _addr: *mut sockaddr_storage, _len: *mut u32) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn shutdown(_fd: c_int, _how: c_int) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn send(_fd: c_int, _buf: *const c_void, _n: size_t, _flags: c_int) -> ssize_t {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn sendto(
    _fd: c_int,
    _buf: *const c_void,
    _n: size_t,
    _flags: c_int,
    _addr: *const sockaddr_storage,
    _len: u32,
) -> ssize_t {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn recvfrom(
    _fd: c_int,
    _buf: *mut c_void,
    _n: size_t,
    _flags: c_int,
    _addr: *mut sockaddr_storage,
    _len: *mut u32,
) -> ssize_t {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn inet_pton(_af: c_int, _src: *const c_char, _dst: *mut c_void) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn inet_ntop(
    _af: c_int,
    _src: *const c_void,
    _dst: *mut c_char,
    _size: u32,
) -> *const c_char {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn getaddrinfo(
    _node: *const c_char,
    _service: *const c_char,
    _hints: *const addrinfo,
    _res: *mut *mut addrinfo,
) -> c_int {
    super::unsupported(SOCKETS)
}

/// # Safety
/// None: ends the program.
pub unsafe fn freeaddrinfo(_res: *mut addrinfo) {
    super::unsupported(SOCKETS)
}

// The shims on Windows itself: they first run on the remote Windows host
// (round 2b-2, FEAT-0054). Each name starts with `windows_`.
#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{CStr, CString};

    /// A fresh path in the temporary directory, as a C string.
    fn temp(name: &str) -> CString {
        let p = std::env::temp_dir().join(format!("cirka-rt-{}-{name}", std::process::id()));
        CString::new(p.to_str().unwrap()).unwrap()
    }

    /// What `start::main` would have done (it does not run under the test
    /// harness): above all the invalid-parameter handler, without which
    /// the UCRT ends the whole test binary on a closed descriptor. Every
    /// `windows_*` test calls it first.
    fn setup() {
        process_setup();
    }

    extern "C" fn add_one(arg: *mut c_void) -> *mut c_void {
        (arg as usize + 1) as *mut c_void
    }

    #[test]
    fn windows_threads_give_their_results_to_join() {
        setup();
        // SAFETY: a joinable thread joined once.
        unsafe {
            let mut a: pthread_attr_t = core::mem::zeroed();
            pthread_attr_init(&mut a);
            pthread_attr_setstacksize(&mut a, stack_size(1 << 20));
            let mut t: pthread_t = 0;
            assert_eq!(pthread_create(&mut t, &a, add_one, 41 as *mut c_void), 0);
            assert_ne!(t, 0);
            let mut r = null_mut();
            assert_eq!(pthread_join(t, &mut r), 0);
            assert_eq!(r as usize, 42);
        }
    }

    struct Shared {
        m: pthread_mutex_t,
        c: pthread_cond_t,
        n: usize,
    }

    extern "C" fn bump(arg: *mut c_void) -> *mut c_void {
        let s = arg as *mut Shared;
        // SAFETY: the test's state, under its lock.
        unsafe {
            pthread_mutex_lock(&raw mut (*s).m);
            (*s).n += 1;
            pthread_cond_broadcast(&raw mut (*s).c);
            pthread_mutex_unlock(&raw mut (*s).m);
        }
        null_mut()
    }

    #[test]
    fn windows_mutex_and_condition_variable() {
        setup();
        let mut s = Shared {
            m: pthread_mutex_t::INIT,
            c: pthread_cond_t::INIT,
            n: 0,
        };
        let p = &raw mut s;
        // SAFETY: detached threads that use `s` only under its lock, before
        // the wait below sees all of them.
        unsafe {
            let mut a: pthread_attr_t = core::mem::zeroed();
            pthread_attr_init(&mut a);
            pthread_attr_setdetachstate(&mut a, PTHREAD_CREATE_DETACHED);
            for _ in 0..8 {
                let mut t: pthread_t = 1;
                assert_eq!(pthread_create(&mut t, &a, bump, p as *mut c_void), 0);
                assert_eq!(t, 0, "a detached thread has no handle");
            }
            pthread_mutex_lock(&raw mut (*p).m);
            while (*p).n < 8 {
                pthread_cond_wait(&raw mut (*p).c, &raw mut (*p).m);
            }
            assert_ne!(pthread_mutex_trylock(&raw mut (*p).m), 0, "held");
            pthread_mutex_unlock(&raw mut (*p).m);
            assert_eq!(pthread_mutex_trylock(&raw mut (*p).m), 0);
            pthread_mutex_unlock(&raw mut (*p).m);
        }
    }

    #[test]
    fn windows_files_write_read_and_stat() {
        setup();
        // Descriptors: the number of a closed one may be given to another
        // test at once.
        let _g = crate::test_lock();
        let path = temp("file");
        // SAFETY: plain calls on the test's own file.
        unsafe {
            let fd = open(path.as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o666);
            assert!(fd >= 0);
            assert_eq!(isatty(fd), 0, "a file is no console");
            let text = b"line\nnext\r\n";
            assert_eq!(
                write(fd, text.as_ptr() as *const c_void, text.len()),
                text.len() as isize
            );
            assert_eq!(close(fd), 0);
            let mut st: stat_t = core::mem::zeroed();
            assert_eq!(stat(path.as_ptr(), &mut st), 0);
            assert_eq!(st.st_mode & S_IFMT, S_IFREG);
            assert_eq!(st.st_size, text.len() as i64, "binary: no CR added");
            let fd = open(path.as_ptr(), O_RDONLY | O_CLOEXEC, 0);
            let mut buf = [0u8; 32];
            assert_eq!(
                read(fd, buf.as_mut_ptr() as *mut c_void, 32),
                text.len() as isize
            );
            assert_eq!(&buf[..text.len()], text);
            close(fd);
            assert_eq!(unlink(path.as_ptr()), 0);
            assert_eq!(stat(path.as_ptr(), &mut st), -1);
            assert_eq!(linux_errno(*errno_location()), 2, "ENOENT");
            // A closed descriptor is EBADF, not the end of the process.
            assert_eq!(close(fd), -1);
            assert_eq!(linux_errno(*errno_location()), 9);
        }
    }

    #[test]
    fn windows_process_setup_is_idempotent_and_keeps_bad_descriptors_errors() {
        setup();
        setup();
        let _g = crate::test_lock();
        // SAFETY: a descriptor number the test harness never opens.
        unsafe {
            assert_eq!(close(4000), -1);
            assert_eq!(linux_errno(*errno_location()), 9, "EBADF");
            assert_eq!(isatty(4000), 0);
        }
    }

    #[test]
    fn windows_open_flags_give_the_dispositions() {
        setup();
        let d = |f| create_file_args(f, 0o666).1;
        assert_eq!(d(O_WRONLY | O_CREAT | O_EXCL), CREATE_NEW);
        assert_eq!(d(O_WRONLY | O_CREAT | O_EXCL | O_TRUNC), CREATE_NEW);
        assert_eq!(d(O_WRONLY | O_CREAT | O_TRUNC), CREATE_ALWAYS);
        assert_eq!(d(O_RDWR | O_CREAT), OPEN_ALWAYS);
        assert_eq!(d(O_WRONLY | O_TRUNC), TRUNCATE_EXISTING);
        assert_eq!(d(O_RDONLY), OPEN_EXISTING);
        assert_eq!(create_file_args(O_RDONLY, 0).0, GENERIC_READ);
        assert_eq!(create_file_args(O_WRONLY, 0).0, GENERIC_WRITE);
        assert_eq!(create_file_args(O_RDWR, 0).0, GENERIC_READ | GENERIC_WRITE);
        let attrs = |f, m| create_file_args(f, m).2 & !FILE_FLAG_BACKUP_SEMANTICS;
        assert_eq!(attrs(O_WRONLY | O_CREAT, 0o444), FILE_ATTRIBUTE_READONLY);
        assert_eq!(attrs(O_WRONLY | O_CREAT, 0o644), FILE_ATTRIBUTE_NORMAL);
        assert_eq!(attrs(O_RDONLY, 0), FILE_ATTRIBUTE_NORMAL);
    }

    /// Files are opened sharing deletion, as Linux allows: an open file and
    /// a mapped one can be renamed and removed, and the descriptor and the
    /// mapping keep working.
    #[test]
    fn windows_open_and_mapped_files_can_be_renamed_and_removed() {
        setup();
        let _g = crate::test_lock();
        let (a, b) = (temp("share-a"), temp("share-b"));
        let (m, n) = (temp("share-map"), temp("share-map2"));
        // SAFETY: plain calls on the test's own files and mapping.
        unsafe {
            let fd = open(a.as_ptr(), O_RDWR | O_CREAT | O_TRUNC, 0o666);
            assert!(fd >= 0);
            assert_eq!(write(fd, b"data".as_ptr() as *const c_void, 4), 4);
            assert_eq!(rename(a.as_ptr(), b.as_ptr()), 0, "rename of an open file");
            assert_eq!(unlink(b.as_ptr()), 0, "unlink of an open file");
            assert_eq!(write(fd, b"more".as_ptr() as *const c_void, 4), 4);
            assert_eq!(close(fd), 0);

            let page = [7u8; 4096];
            let fd = open(m.as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o666);
            assert_eq!(write(fd, page.as_ptr() as *const c_void, 4096), 4096);
            assert_eq!(close(fd), 0);
            let fd = open(m.as_ptr(), O_RDONLY, 0);
            assert!(fd >= 0);
            let p = mmap(null_mut(), 4096, PROT_READ, MAP_PRIVATE, fd, 0);
            assert_ne!(p, MAP_FAILED);
            assert_eq!(close(fd), 0);
            assert_eq!(rename(m.as_ptr(), n.as_ptr()), 0, "rename of a mapped file");
            assert_eq!(unlink(n.as_ptr()), 0, "unlink of a mapped file");
            assert_eq!(*(p as *const u8).add(4095), 7);
            assert_eq!(munmap(p, 4096), 0);
        }
    }

    /// Whether standard output is a console is decided at the first
    /// question and kept.
    #[test]
    fn windows_console_check_is_kept_for_standard_output() {
        setup();
        // SAFETY: plain calls.
        unsafe {
            let first = isatty(1);
            assert_eq!(isatty(1), first);
            assert_ne!(CONSOLE[0].load(Ordering::Relaxed), 0, "decided");
        }
    }

    #[test]
    fn windows_rename_replaces_the_target() {
        setup();
        // Descriptors: the number of a closed one may be given to another
        // test at once.
        let _g = crate::test_lock();
        let (a, b) = (temp("ren-a"), temp("ren-b"));
        // SAFETY: plain calls on the test's own files.
        unsafe {
            for (p, s) in [(&a, b"a"), (&b, b"b")] {
                let fd = open(p.as_ptr(), O_WRONLY | O_CREAT | O_TRUNC, 0o666);
                write(fd, s.as_ptr() as *const c_void, 1);
                close(fd);
            }
            assert_eq!(rename(a.as_ptr(), b.as_ptr()), 0);
            let fd = open(b.as_ptr(), O_RDONLY, 0);
            let mut c = [0u8; 1];
            assert_eq!(read(fd, c.as_mut_ptr() as *mut c_void, 1), 1);
            close(fd);
            assert_eq!(&c, b"a");
            assert_eq!(rename(a.as_ptr(), b.as_ptr()), -1);
            assert_eq!(linux_errno(*errno_location()), 2);
            unlink(b.as_ptr());
        }
    }

    #[test]
    fn windows_directories_list_their_entries() {
        setup();
        // Descriptors: the number of a closed one may be given to another
        // test at once.
        let _g = crate::test_lock();
        let dir = temp("dir-é");
        // SAFETY: plain calls on the test's own directory.
        unsafe {
            assert_eq!(mkdir(dir.as_ptr(), 0o777), 0);
            let file = CString::new(format!("{}\\日本.txt", dir.to_str().unwrap())).unwrap();
            let fd = open(file.as_ptr(), O_WRONLY | O_CREAT, 0o666);
            close(fd);
            let d = opendir(dir.as_ptr());
            assert!(!d.is_null());
            let mut names = Vec::new();
            loop {
                let e = readdir(d);
                if e.is_null() {
                    break;
                }
                names.push(
                    CStr::from_ptr((*e).d_name.as_ptr())
                        .to_str()
                        .unwrap()
                        .to_owned(),
                );
            }
            closedir(d);
            names.sort();
            assert_eq!(names, [".", "..", "日本.txt"]);
            assert!(opendir(file.as_ptr()).is_null());
            assert_eq!(linux_errno(*errno_location()), 20, "ENOTDIR");
            assert_eq!(rmdir(dir.as_ptr()), -1, "not empty");
            unlink(file.as_ptr());
            assert_eq!(rmdir(dir.as_ptr()), 0);
            // Ill-formed UTF-8 in a path is EILSEQ.
            assert_eq!(mkdir(c"bad\xff".as_ptr(), 0o777), -1);
            assert_eq!(linux_errno(*errno_location()), 84);
        }
    }

    #[test]
    fn windows_clocks() {
        setup();
        let mut a = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let mut b = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: valid out pointers.
        unsafe {
            assert_eq!(clock_gettime(CLOCK_MONOTONIC, &mut a), 0);
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert_eq!(clock_gettime(CLOCK_MONOTONIC, &mut b), 0);
        }
        let ms = (b.tv_sec - a.tv_sec) * 1000 + (b.tv_nsec - a.tv_nsec) / 1_000_000;
        assert!((15..2000).contains(&ms), "{ms}");
        assert!((0..1_000_000_000).contains(&b.tv_nsec));
        let mut r = timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a valid out pointer.
        assert_eq!(unsafe { clock_gettime(CLOCK_REALTIME, &mut r) }, 0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((r.tv_sec - now).abs() <= 2, "{} {now}", r.tv_sec);
    }

    #[test]
    fn windows_random_bytes_and_processors() {
        setup();
        let mut buf = [0u8; 4096];
        // SAFETY: a buffer of its length.
        assert_eq!(
            unsafe { random_bytes(buf.as_mut_ptr() as *mut c_void, buf.len()) },
            4096
        );
        assert!(buf.iter().any(|&b| b != 0));
        // SAFETY: no preconditions.
        assert!(unsafe { sysconf(SC_NPROCESSORS_ONLN) } >= 1);
    }

    #[test]
    fn windows_memory_mappings() {
        setup();
        // SAFETY: the test's own mappings.
        unsafe {
            let p = mmap(
                null_mut(),
                1 << 20,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            );
            assert_ne!(p, MAP_FAILED);
            assert_eq!(p as usize % (64 << 10), 0, "the allocation granularity");
            *(p as *mut u8).add((1 << 20) - 1) = 7;
            assert_eq!(mprotect(p, 64 << 10, PROT_NONE), 0);
            assert_eq!(munmap(p, 1 << 20), 0);
            let big = mmap(
                null_mut(),
                NORESERVE_LIMIT + 1,
                PROT_READ | PROT_WRITE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE,
                -1,
                0,
            );
            assert_eq!(big, MAP_FAILED);
            assert_eq!(linux_errno(*errno_location()), 12, "ENOMEM");
        }
    }

    #[test]
    fn windows_environment_and_errno() {
        setup();
        // SAFETY: the process's environment table.
        unsafe {
            let path = getenv(c"pAtH".as_ptr());
            assert!(!path.is_null(), "names compare without regard to case");
            assert!(getenv(c"CIRKA_NO_SUCH_VARIABLE_HERE".as_ptr()).is_null());
            let mut e = environ_ptr();
            let mut n = 0;
            while !(*e).is_null() {
                assert!(CStr::from_ptr(*e).to_bytes().contains(&b'='));
                e = e.add(1);
                n += 1;
            }
            assert!(n > 0);
        }
        for v in [0, 2, 11, 35, 84, 95, 110, 9999] {
            // SAFETY: this thread's errno.
            unsafe { *errno_location() = os_errno(v) };
            // SAFETY: as above.
            assert_eq!(linux_errno(unsafe { *errno_location() }), v);
        }
    }

    #[test]
    fn windows_stack_size_rounds_to_the_granularity() {
        setup();
        assert_eq!(stack_size(1), 64 << 10);
        assert_eq!(stack_size(64 << 10), 64 << 10);
        assert_eq!(stack_size(512 << 20), 512 << 20);
    }
}
