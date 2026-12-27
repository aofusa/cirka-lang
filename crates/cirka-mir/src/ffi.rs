//! Foreign calls in the interpreter (x86_64 System V only: Linux and
//! macOS on x86-64. Elsewhere, on arm64 and on Windows, a foreign call is
//! an error that says so, and the parts that need `dlopen`, `poll` and
//! `fcntl` are Unix only; a program that calls no C function runs on every
//! platform).
//!
//! The interpreter cannot generate call stubs, so it calls every foreign
//! function through one C-variadic function type with six integer and
//! eight floating point register arguments and sixteen stack words: the
//! System V ABI assigns the two register classes independently and in
//! order and puts the arguments that do not fit on the stack in order, a
//! callee ignores extra arguments, and a variadic callee learns from `al`
//! (8 here) how many vector registers to save. The result comes back in
//! rax/rdx and xmm0/xmm1, read through `#[repr(C)]` pairs. Aggregates are
//! split into eightbytes or copied to the stack words exactly as the
//! backend passes them (`cirka_core::ctype`, 08-ffi.md §7.2). Callbacks
//! are not available: C would have to re-enter the interpreter.
//!
//! This module and the raw memory access below are the interpreter's FFI
//! boundary, the only `unsafe` code of this crate.

use crate::CTy;
#[cfg(all(unix, target_arch = "x86_64"))]
use cirka_core::Pass;
use cirka_core::{CSig, CTypes};
use std::collections::HashMap;
#[cfg(unix)]
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;

#[cfg(unix)]
unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
    #[cfg(not(target_os = "macos"))]
    fn __errno_location() -> *mut c_int;
    #[cfg(target_os = "macos")]
    fn __error() -> *mut c_int;
    #[cfg(target_os = "macos")]
    fn gethostname(name: *mut c_char, len: usize) -> c_int;
    #[cfg(target_os = "macos")]
    fn strerror_r(errnum: c_int, buf: *mut c_char, len: usize) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn poll(fds: *mut PollFd, nfds: Nfds, timeout: c_int) -> c_int;
}

/// C's `Dl_info` (the same on glibc and macOS); only the path is read.
#[cfg(unix)]
#[repr(C)]
#[allow(dead_code)]
struct DlInfo {
    fname: *const c_char,
    fbase: *mut c_void,
    sname: *const c_char,
    saddr: *mut c_void,
}

/// C's `nfds_t`: `unsigned long` on Linux, `unsigned int` on macOS.
#[cfg(all(unix, not(target_os = "macos")))]
type Nfds = std::ffi::c_ulong;
#[cfg(target_os = "macos")]
type Nfds = std::ffi::c_uint;

/// C's `struct pollfd`.
#[cfg(unix)]
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[cfg(unix)]
const POLLIN: i16 = 1;

/// Waits up to `ms` milliseconds (-1: without a limit) until `fd` has
/// data to read or has lost its last writer (`poll`). A signal ends the
/// wait early, as the limit does.
#[cfg(unix)]
pub fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, ms: i32) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let mut p = PollFd {
        fd: fd.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    // SAFETY: `p` is one initialized `pollfd` that lives through the call
    // (`nfds` is 1), and `fd` is a live descriptor (it is borrowed); poll
    // writes only `p.revents`.
    if unsafe { poll(&mut p, 1, ms) } < 0 {
        let e = std::io::Error::last_os_error();
        if e.kind() != std::io::ErrorKind::Interrupted {
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(unix)]
const F_GETFL: c_int = 3;
#[cfg(unix)]
const F_SETFL: c_int = 4;
#[cfg(all(unix, not(target_os = "macos")))]
const O_NONBLOCK: c_int = 0o4000;
#[cfg(target_os = "macos")]
const O_NONBLOCK: c_int = 0x4;

/// Makes reads of the open file description of `fd` return at once
/// (`WouldBlock`) when there is nothing to read (`O_NONBLOCK`, `on`), or
/// wait again (not `on`): the pipes that collect a child's inherited
/// output (`os.rs`).
#[cfg(unix)]
pub fn set_nonblocking(fd: std::os::fd::BorrowedFd<'_>, on: bool) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let fd = fd.as_raw_fd();
    // SAFETY: `fd` is a live descriptor (it is borrowed); F_GETFL takes no
    // further argument and passes no memory.
    let fl = unsafe { fcntl(fd, F_GETFL) };
    if fl < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fl = if on {
        fl | O_NONBLOCK
    } else {
        fl & !O_NONBLOCK
    };
    // SAFETY: as above; F_SETFL takes the flags as an `int`.
    if unsafe { fcntl(fd, F_SETFL, fl) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// `RTLD_DEFAULT` of glibc: search the global symbols of the process.
#[cfg(all(unix, not(target_os = "macos")))]
const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();
/// `RTLD_DEFAULT` of macOS (`(void *)-2`).
#[cfg(target_os = "macos")]
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
/// `RTLD_NOW | RTLD_LOCAL` of glibc (`RTLD_LOCAL` is 0 there).
#[cfg(all(unix, not(target_os = "macos")))]
const RTLD_NOW_LOCAL: c_int = 0x2;
/// `RTLD_NOW | RTLD_LOCAL` of macOS (0x2 and 0x4; there a library is
/// global unless it is opened local).
#[cfg(target_os = "macos")]
const RTLD_NOW_LOCAL: c_int = 0x6;
/// `RTLD_NOLOAD` of glibc: give the handle of a library that is loaded
/// already, else none.
#[cfg(all(unix, not(target_os = "macos")))]
const RTLD_NOLOAD: c_int = 0x4;
/// `RTLD_NOLOAD` of macOS.
#[cfg(target_os = "macos")]
const RTLD_NOLOAD: c_int = 0x10;

#[cfg(all(unix, target_arch = "x86_64"))]
const MAX_INT_ARGS: usize = 6;
#[cfg(all(unix, target_arch = "x86_64"))]
const MAX_FLOAT_ARGS: usize = 8;
#[cfg(all(unix, target_arch = "x86_64"))]
const STACK_WORDS: usize = 16;

/// What a foreign call says where the interpreter cannot make one.
#[cfg(not(all(unix, target_arch = "x86_64")))]
const NO_FOREIGN_CALLS: &str =
    "foreign calls are not supported by the interpreter on this platform (use a native build)";

/// Results in rax/rdx, xmm0/xmm1, rax/xmm0 and xmm0/rax.
#[cfg(all(unix, target_arch = "x86_64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct Ii(i64, i64);
#[cfg(all(unix, target_arch = "x86_64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct Ff(f64, f64);
#[cfg(all(unix, target_arch = "x86_64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct If(i64, f64);
#[cfg(all(unix, target_arch = "x86_64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct Fi(f64, i64);

#[cfg(all(unix, target_arch = "x86_64"))]
type VarFn<R> = unsafe extern "C" fn(i64, ...) -> R;

/// An argument of a foreign call: the interpreter's `i64` / `f64` value.
#[derive(Clone, Copy, Debug)]
pub enum Arg {
    I(i64),
    F(f64),
}

impl Arg {
    #[cfg_attr(not(all(unix, target_arch = "x86_64")), allow(dead_code))]
    fn int(self) -> i64 {
        match self {
            Arg::I(i) => i,
            Arg::F(x) => x.to_bits() as i64,
        }
    }
}

/// The result: an `i64` (integers, pointers, `void` and an aggregate
/// written to memory as 0) or an `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ret {
    I(i64),
    F(f64),
}

/// The address of the C symbol `name` among the process's own symbols
/// (the C library, what the process was started with): the functions the
/// interpreter calls itself (`kill`, `malloc`). A program's foreign names
/// are looked up with [`Libraries::symbol`].
#[cfg(unix)]
pub fn symbol(name: &str) -> Result<i64, String> {
    let sym = CString::new(name).map_err(|_| format!("bad foreign name `{name}`"))?;
    let f = lookup(RTLD_DEFAULT, &sym);
    if f.is_null() {
        return Err(format!(
            "foreign symbol `{name}` is not available in the interpreter process"
        ));
    }
    Ok(f as i64)
}

/// The address of the C symbol `name` in the process: Windows has no
/// `dlsym` here, so there is none.
#[cfg(not(unix))]
pub fn symbol(name: &str) -> Result<i64, String> {
    Err(format!(
        "foreign symbol `{name}` is not available: {NO_FOREIGN_CALLS}"
    ))
}

/// `dlsym(handle, name)`: null when the name is not defined there.
#[cfg(unix)]
fn lookup(handle: *mut c_void, name: &CStr) -> *mut c_void {
    // SAFETY: `dlsym` only reads the NUL-terminated name; `handle` is
    // `RTLD_DEFAULT` (a valid pseudo handle) or a handle that `dlopen`
    // returned, which nothing closes (see `Libraries`).
    unsafe { dlsym(handle, name.as_ptr()) }
}

/// The C libraries of one run of a program, in the order its foreign
/// names are looked up (08-ffi.md §7.3, ADR-357): the libraries the
/// program does not name (the C helper of a test) and then its `link`
/// libraries, as a native program finds them. A name is the definition of
/// the math library (`-lm`, which a native program links first), else of
/// the first of the run's libraries that defines it itself, else the
/// process's own (the C library), else that of a library one of them
/// depends on (see `find`); a name that none defines is an error that names
/// it. Two runs in one process (the tests, the REPL) therefore never see
/// each other's libraries.
///
/// Each library is opened with `RTLD_NOW | RTLD_LOCAL`:
/// - local: its symbols stay out of the global scope, so neither a later
///   lookup of another run (the last step above) nor the relocations of
///   another library can bind to them. That also keeps the calls of a
///   library to its own exported functions in it (a library opened global
///   would capture those calls of every library opened after it). A
///   library that uses symbols of another one must name it in its own
///   link flags (`-l`), as its `DT_NEEDED`;
/// - now: a symbol that a library needs and does not find makes opening
///   it fail, with the dynamic linker's message that names the symbol, not
///   a later call.
///
/// Opening a library that is open already gives the same handle, so the
/// runs of one library share its C state (its static variables), as the
/// several runs of a test in one process always did. A library is never
/// closed: a thread it started, a function pointer it gave out or an exit
/// handler it registered can outlive the run. The handles are kept as
/// addresses: they are process-wide, and the run's thread uses them.
#[derive(Debug, Default)]
pub struct Libraries {
    #[cfg_attr(not(unix), allow(dead_code))]
    handles: Vec<usize>,
    /// The addresses found, by name: those of this run only.
    found: HashMap<String, i64>,
}

impl Libraries {
    /// Opens the shared libraries at `paths`, in the order their names are
    /// looked up; one listed twice keeps its first place.
    #[cfg(unix)]
    pub fn open<P: AsRef<Path>>(paths: &[P]) -> Result<Libraries, String> {
        let mut handles = Vec::new();
        for p in paths {
            let h = open_local(p.as_ref())?;
            if !handles.contains(&h) {
                handles.push(h);
            }
        }
        Ok(Libraries {
            handles,
            found: HashMap::new(),
        })
    }

    /// Opens the shared libraries at `paths`: not supported on Windows.
    #[cfg(not(unix))]
    pub fn open<P: AsRef<Path>>(paths: &[P]) -> Result<Libraries, String> {
        match paths.first() {
            Some(p) => Err(format!(
                "cannot load {}: {NO_FOREIGN_CALLS}",
                p.as_ref().display()
            )),
            None => Ok(Libraries::default()),
        }
    }

    /// The address of the C symbol `name` for this run, by the rule of
    /// [`Libraries`]; a name that none defines is an error that names it.
    /// The answers are kept for the run: the libraries do not change.
    pub fn symbol(&mut self, name: &str) -> Result<i64, String> {
        if let Some(&a) = self.found.get(name) {
            return Ok(a);
        }
        let a = self.find(name)?;
        self.found.insert(name.to_string(), a);
        Ok(a)
    }

    #[cfg(unix)]
    fn find(&self, name: &str) -> Result<i64, String> {
        find(math_library(), &self.handles, name)
    }

    #[cfg(not(unix))]
    fn find(&self, name: &str) -> Result<i64, String> {
        symbol(name)
    }
}

/// The math library, whose names come before every library of a run:
/// a native program is linked with `-lm` before the runtime and the
/// libraries of the program (BUG-0028), so the dynamic linker finds
/// libm's definitions first. On Linux it is glibc's `libm.so.6`; `None`
/// when it cannot be opened (then nothing comes first).
#[cfg(all(unix, not(target_os = "macos")))]
fn math_library() -> Option<MathLibrary> {
    static LIBM: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let h = *LIBM.get_or_init(|| open_local(Path::new("libm.so.6")).ok());
    h.map(|handle| MathLibrary {
        handle,
        whole: false,
    })
}

/// The math library on macOS: there `-lm` is libSystem, the whole C
/// library, which re-exports its parts from other images; every name it
/// gives comes first (not checked on a Mac).
#[cfg(target_os = "macos")]
fn math_library() -> Option<MathLibrary> {
    static LIBSYSTEM: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let h = *LIBSYSTEM.get_or_init(|| open_local(Path::new("/usr/lib/libSystem.B.dylib")).ok());
    h.map(|handle| MathLibrary {
        handle,
        whole: true,
    })
}

/// The library that `-lm` links ([`math_library`]): its handle, and whether
/// every name found through it counts as its own (libSystem), or only the
/// names it defines itself (libm, which depends on the C library).
#[cfg(unix)]
#[derive(Clone, Copy)]
struct MathLibrary {
    handle: usize,
    whole: bool,
}

/// The rule of [`Libraries`]: what the math library `math` defines; then
/// what a library of the run (`handles`) defines itself, in their order;
/// then the process's own symbols; then what a library that one of them
/// depends on defines. A native program finds the same: the libraries it
/// is linked with in the order of the linker's command line (`-lm` first,
/// before the runtime, BUG-0028; then the helper and the `-l` libraries of
/// the program; the C library last), then the libraries those depend on
/// (the dynamic linker searches breadth-first).
#[cfg(unix)]
fn find(math: Option<MathLibrary>, handles: &[usize], name: &str) -> Result<i64, String> {
    let sym = CString::new(name).map_err(|_| format!("bad foreign name `{name}`"))?;
    if let Some(m) = math {
        let f = lookup(m.handle as *mut c_void, &sym);
        if !f.is_null() && (m.whole || defined_in(f, m.handle)) {
            return Ok(f as i64);
        }
    }
    // A lookup in a library also searches the libraries it depends on.
    let found: Vec<(usize, *mut c_void)> = handles
        .iter()
        .map(|&h| (h, lookup(h as *mut c_void, &sym)))
        .filter(|(_, f)| !f.is_null())
        .collect();
    if let Some(&(_, f)) = found.iter().find(|&&(h, f)| defined_in(f, h)) {
        return Ok(f as i64);
    }
    let own = lookup(RTLD_DEFAULT, &sym);
    if !own.is_null() {
        return Ok(own as i64);
    }
    match found.first() {
        Some(&(_, f)) => Ok(f as i64),
        None => Err(format!(
            "foreign symbol `{name}` is defined neither by the program's C libraries \
             nor in the interpreter process"
        )),
    }
}

/// Whether the address `f` is in the library whose handle is `h` itself
/// (not in a library that it depends on).
#[cfg(unix)]
fn defined_in(f: *mut c_void, h: usize) -> bool {
    let mut info = DlInfo {
        fname: std::ptr::null(),
        fbase: std::ptr::null_mut(),
        sname: std::ptr::null(),
        saddr: std::ptr::null_mut(),
    };
    // SAFETY: `dladdr` only writes `info`, which lives through the call;
    // `f` is an address that `dlsym` returned.
    if unsafe { dladdr(f, &mut info) } == 0 || info.fname.is_null() {
        return false;
    }
    // SAFETY: `fname` is the NUL-terminated path of a loaded object, owned
    // by the dynamic linker. With `RTLD_NOLOAD`, `dlopen` loads nothing and
    // runs no code: it gives the handle of that object (one more reference
    // to a library that is never closed), or null.
    let d = unsafe { dlopen(info.fname, RTLD_NOW_LOCAL | RTLD_NOLOAD) };
    d as usize == h
}

/// Opens the shared library at `path` with `RTLD_NOW | RTLD_LOCAL` (see
/// [`Libraries`]) and returns its handle.
#[cfg(unix)]
fn open_local(path: &Path) -> Result<usize, String> {
    let p = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| format!("bad library path {}", path.display()))?;
    // SAFETY: `dlopen` reads the NUL-terminated path; loading runs the
    // library's constructors, which is what linking it would do.
    let h = unsafe { dlopen(p.as_ptr(), RTLD_NOW_LOCAL) };
    if h.is_null() {
        // SAFETY: `dlerror` returns a NUL-terminated message (or null)
        // owned by the C library (per thread), read before any other
        // `dl*` call of this thread.
        let m = unsafe { dlerror() };
        let msg = if m.is_null() {
            String::from("unknown error")
        } else {
            // SAFETY: as above.
            unsafe { CStr::from_ptr(m) }.to_string_lossy().into_owned()
        };
        return Err(format!("cannot load {}: {msg}", path.display()));
    }
    Ok(h as usize)
}

#[cfg(windows)]
#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(
        algorithm: *mut std::ffi::c_void,
        buffer: *mut u8,
        len: u32,
        flags: u32,
    ) -> i32;
}

/// `BCRYPT_USE_SYSTEM_PREFERRED_RNG`: no algorithm handle, the system's.
#[cfg(windows)]
const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x2;

/// Eight random bytes from the system's random number generator
/// (`BCryptGenRandom`), as `/dev/urandom` gives them on Unix.
#[cfg(windows)]
pub fn random_u64() -> Result<u64, String> {
    let mut b = [0u8; 8];
    // SAFETY: `b` is writable for the 8 bytes given; with the flag
    // `BCRYPT_USE_SYSTEM_PREFERRED_RNG` the algorithm handle must be null.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            b.as_mut_ptr(),
            b.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    // An NTSTATUS: 0 and the positive values are success.
    if status < 0 {
        return Err(format!("BCryptGenRandom failed (NTSTATUS {status:#x})"));
    }
    Ok(u64::from_ne_bytes(b))
}

/// The address of this thread's `errno`.
#[cfg(all(unix, not(target_os = "macos")))]
fn errno_ptr() -> *mut c_int {
    // SAFETY: glibc's `__errno_location` takes no argument and returns the
    // address of this thread's `errno`.
    unsafe { __errno_location() }
}

/// The address of this thread's `errno`.
#[cfg(target_os = "macos")]
fn errno_ptr() -> *mut c_int {
    // SAFETY: macOS's `__error` takes no argument and returns the address
    // of this thread's `errno`.
    unsafe { __error() }
}

/// The host name, as `gethostname(3)` gives it (where there is no
/// `/proc/sys/kernel/hostname`).
#[cfg(target_os = "macos")]
pub fn hostname() -> std::io::Result<Vec<u8>> {
    let mut buf = [0 as c_char; 256];
    // SAFETY: `buf` is writable for the `len` bytes given; `gethostname`
    // writes at most that many and ends the name with a NUL when it fits.
    if unsafe { gethostname(buf.as_mut_ptr(), buf.len() - 1) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // The last byte stays 0, so that the name is always terminated.
    // SAFETY: `buf` holds a NUL-terminated string (see above).
    Ok(unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec())
}

/// The C library's text for the error number `e` (`strerror_r`): `None`
/// for a number it rejects.
#[cfg(target_os = "macos")]
pub fn strerror(e: i64) -> Option<String> {
    let n = c_int::try_from(e).ok()?;
    let mut buf = [0 as c_char; 256];
    // SAFETY: `buf` is writable for the `len` bytes given; the XSI
    // `strerror_r` of macOS writes a NUL-terminated text of at most that
    // size on success (0).
    if unsafe { strerror_r(n, buf.as_mut_ptr(), buf.len()) } != 0 {
        return None;
    }
    // SAFETY: as above.
    Some(
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// The C library's `errno` of this thread.
#[cfg(unix)]
pub fn errno() -> i64 {
    // SAFETY: `errno_ptr` is valid for the thread's lifetime.
    i64::from(unsafe { *errno_ptr() })
}

/// Sets the C library's `errno` of this thread.
#[cfg(unix)]
pub fn set_errno(e: i64) {
    // SAFETY: as in `errno`.
    unsafe { *errno_ptr() = e as c_int };
}

/// No C library `errno` here: foreign calls are not made.
#[cfg(not(unix))]
pub fn errno() -> i64 {
    0
}

/// No C library `errno` here: foreign calls are not made.
#[cfg(not(unix))]
pub fn set_errno(_e: i64) {}

/// Calls the C function `name` with the C signature `sig`.
pub fn call(name: &str, ct: CTypes<'_>, sig: &CSig, args: &[Arg]) -> Result<Ret, String> {
    call_at(symbol(name)?, name, ct, sig, args)
}

/// Calls the C function at address `f` with the C signature `sig`: not
/// where the interpreter cannot (not x86-64 Unix).
#[cfg(not(all(unix, target_arch = "x86_64")))]
pub fn call_at(
    f: i64,
    name: &str,
    _ct: CTypes<'_>,
    _sig: &CSig,
    _args: &[Arg],
) -> Result<Ret, String> {
    if f == 0 {
        return Err(format!("{NULL_CALL} (`{name}`)"));
    }
    Err(format!("cannot call `{name}`: {NO_FOREIGN_CALLS}"))
}

/// Calls the C function at address `f` with the C signature `sig`. The
/// arguments are the Core values: an aggregate is the address of its
/// bytes, and an aggregate result is written to the address before them.
#[cfg(all(unix, target_arch = "x86_64"))]
pub fn call_at(
    f: i64,
    name: &str,
    ct: CTypes<'_>,
    sig: &CSig,
    args: &[Arg],
) -> Result<Ret, String> {
    if f == 0 {
        return Err(format!("{NULL_CALL} (`{name}`)"));
    }
    let (passes, ret) = ct
        .assign(&sig.params, &sig.ret)
        .ok_or_else(|| format!("unknown C type in the signature of `{name}`"))?;
    let agg_ret = sig.ret.is_agg();
    if args.len() != sig.params.len() + usize::from(agg_ret) {
        return Err(format!("wrong number of arguments for `{name}`"));
    }
    let out = if agg_ret { args[0].int() } else { 0 };
    let mut ints = [0i64; MAX_INT_ARGS];
    let mut floats = [0f64; MAX_FLOAT_ARGS];
    let mut stack = [0i64; STACK_WORDS];
    let (mut ni, mut nf, mut ns) = (0, 0, 0);
    let mut push_stack = |w: i64| {
        if ns == STACK_WORDS {
            return Err(format!("too many arguments on the stack for `{name}`"));
        }
        stack[ns] = w;
        ns += 1;
        Ok(())
    };
    if ret == Pass::Memory {
        check(out)?;
        ints[0] = out;
        ni = 1;
    }
    for ((pass, ty), a) in passes
        .iter()
        .zip(&sig.params)
        .zip(&args[usize::from(agg_ret)..])
    {
        match pass {
            Pass::Scalar(t) if t.is_float() => {
                let x = match a {
                    Arg::F(x) => *x,
                    Arg::I(_) => {
                        return Err(format!("argument of `{name}` does not match its C type"));
                    }
                };
                // A `float` argument is the low 32 bits of the register.
                let x = if *t == CTy::F32 {
                    f64::from_bits(u64::from((x as f32).to_bits()))
                } else {
                    x
                };
                if nf < MAX_FLOAT_ARGS {
                    floats[nf] = x;
                    nf += 1;
                } else {
                    push_stack(x.to_bits() as i64)?;
                }
            }
            Pass::Scalar(t) => {
                let Arg::I(x) = a else {
                    return Err(format!("argument of `{name}` does not match its C type"));
                };
                let x = narrow(*x, *t);
                if ni < MAX_INT_ARGS {
                    ints[ni] = x;
                    ni += 1;
                } else {
                    push_stack(x)?;
                }
            }
            Pass::Regs(pieces) => {
                let addr = a.int();
                check(addr)?;
                for (k, p) in pieces.iter().enumerate() {
                    let w = read_word(addr + 8 * k as i64, p.bytes() as usize);
                    if p.is_sse() {
                        floats[nf] = f64::from_bits(w as u64);
                        nf += 1;
                    } else {
                        ints[ni] = w;
                        ni += 1;
                    }
                }
            }
            Pass::Memory => {
                let addr = a.int();
                check(addr)?;
                let (size, _) = ct.size_align(ty).ok_or("unknown C type")?;
                for k in 0..size.div_ceil(8) {
                    let n = (size - 8 * k).min(8) as usize;
                    push_stack(read_word(addr + 8 * k as i64, n))?;
                }
            }
        }
    }
    let [i0, i1, i2, i3, i4, i5] = ints;
    let [f0, f1, f2, f3, f4, f5, f6, f7] = floats;
    let [
        s0,
        s1,
        s2,
        s3,
        s4,
        s5,
        s6,
        s7,
        s8,
        s9,
        s10,
        s11,
        s12,
        s13,
        s14,
        s15,
    ] = stack;
    macro_rules! go {
        ($r:ty) => {{
            // SAFETY: `f` is a function (declared by the program's foreign
            // import, whose correctness is the programmer's responsibility
            // as in C); see the module comment for why the register and
            // stack layout is call compatible with its real signature.
            let g: VarFn<$r> =
                unsafe { std::mem::transmute::<*mut c_void, VarFn<$r>>(f as *mut c_void) };
            // SAFETY: as above.
            unsafe {
                g(
                    i0, i1, i2, i3, i4, i5, f0, f1, f2, f3, f4, f5, f6, f7, s0, s1, s2, s3, s4, s5,
                    s6, s7, s8, s9, s10, s11, s12, s13, s14, s15,
                )
            }
        }};
    }
    match &ret {
        Pass::Scalar(CTy::Void) | Pass::Memory => {
            go!(Ii);
            Ok(Ret::I(0))
        }
        Pass::Scalar(t) if t.is_float() => {
            let r = go!(Ff).0;
            Ok(Ret::F(if *t == CTy::F32 {
                f64::from(f32::from_bits(r.to_bits() as u32))
            } else {
                r
            }))
        }
        Pass::Scalar(t) => Ok(Ret::I(narrow(go!(Ii).0, *t))),
        Pass::Regs(pieces) => {
            check(out)?;
            let words: [i64; 2] = match pieces.iter().map(|p| p.is_sse()).collect::<Vec<_>>()[..] {
                [false] | [false, false] => {
                    let r = go!(Ii);
                    [r.0, r.1]
                }
                [true] | [true, true] => {
                    let r = go!(Ff);
                    [r.0.to_bits() as i64, r.1.to_bits() as i64]
                }
                [false, true] => {
                    let r = go!(If);
                    [r.0, r.1.to_bits() as i64]
                }
                [true, false] => {
                    let r = go!(Fi);
                    [r.0.to_bits() as i64, r.1]
                }
                _ => return Err(format!("bad result of `{name}`")),
            };
            for (k, p) in pieces.iter().enumerate() {
                write_word(out + 8 * k as i64, p.bytes() as usize, words[k]);
            }
            Ok(Ret::I(0))
        }
    }
}

/// The first `n` (at most 8) bytes at `addr`, zero-extended.
#[cfg(all(unix, target_arch = "x86_64"))]
fn read_word(addr: i64, n: usize) -> i64 {
    let mut b = [0u8; 8];
    // SAFETY: passing an aggregate reads its bytes as C would; the address
    // is not null (checked by the caller) and its validity is the
    // program's responsibility, as with `peek`.
    unsafe { std::ptr::copy_nonoverlapping(addr as usize as *const u8, b.as_mut_ptr(), n) };
    i64::from_le_bytes(b)
}

/// Stores the low `n` bytes of `w` at `addr`.
#[cfg(all(unix, target_arch = "x86_64"))]
fn write_word(addr: i64, n: usize, w: i64) {
    let b = w.to_le_bytes();
    // SAFETY: as in `read_word` (the result of the program's size).
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), addr as usize as *mut u8, n) };
}

/// An integer as the C type `t` holds it, extended back to 64 bits.
pub fn narrow(x: i64, t: CTy) -> i64 {
    match t {
        CTy::I8 => x as i8 as i64,
        CTy::U8 => x as u8 as i64,
        CTy::I16 => x as i16 as i64,
        CTy::U16 => x as u16 as i64,
        CTy::I32 => x as i32 as i64,
        CTy::U32 => x as u32 as i64,
        _ => x,
    }
}

/// The C type read or written by `cirka_mem_*` (`kind` as in the runtime).
fn kind_ty(kind: i64) -> Option<(CTy, usize)> {
    Some(match kind {
        0 => (CTy::I8, 1),
        1 => (CTy::U8, 1),
        2 => (CTy::I16, 2),
        3 => (CTy::U16, 2),
        4 => (CTy::I32, 4),
        5 => (CTy::U32, 4),
        6 => (CTy::I64, 8),
        _ => return None,
    })
}

/// `cirka_mem_read`: an integer of the given kind at `addr`.
pub fn mem_read(addr: i64, kind: i64) -> Result<i64, String> {
    let (t, n) = kind_ty(kind).ok_or("bad memory access kind")?;
    check(addr)?;
    let mut b = [0u8; 8];
    // SAFETY: reading foreign memory through a `Ptr` is unchecked, as in C
    // and GHC (`peek`); the address is not null.
    unsafe { std::ptr::copy_nonoverlapping(addr as usize as *const u8, b.as_mut_ptr(), n) };
    Ok(narrow(i64::from_le_bytes(b), t))
}

/// `cirka_mem_write`: stores the low bytes of `val` at `addr`.
pub fn mem_write(addr: i64, kind: i64, val: i64) -> Result<(), String> {
    let (_, n) = kind_ty(kind).ok_or("bad memory access kind")?;
    check(addr)?;
    let b = val.to_le_bytes();
    // SAFETY: as in `mem_read` (`poke`).
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), addr as usize as *mut u8, n) };
    Ok(())
}

/// `cirka_bytes_store`: copies `b` to C memory at `addr`.
pub fn bytes_store(addr: i64, b: &[u8]) -> Result<(), String> {
    if b.is_empty() {
        return Ok(());
    }
    check(addr)?;
    // SAFETY: writing foreign memory through a `Ptr` is unchecked, as in C
    // and GHC (`poke`); the address is not null.
    unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), addr as usize as *mut u8, b.len()) };
    Ok(())
}

/// `cirka_bytes_load`: the `n` bytes at C memory `addr`.
pub fn bytes_load(addr: i64, n: usize) -> Result<Vec<u8>, String> {
    let mut b = vec![0u8; n];
    if n > 0 {
        check(addr)?;
        // SAFETY: reading foreign memory through a `Ptr` is unchecked, as
        // in C and GHC (`peek`); the address is not null.
        unsafe { std::ptr::copy_nonoverlapping(addr as usize as *const u8, b.as_mut_ptr(), n) };
    }
    Ok(b)
}

/// `cirka_mem_read_f`: a `float` (kind 0) or `double` (kind 1).
pub fn mem_read_f(addr: i64, kind: i64) -> Result<f64, String> {
    check(addr)?;
    Ok(if kind == 0 {
        f64::from(f32::from_bits(mem_read(addr, 5)? as u32))
    } else {
        f64::from_bits(mem_read(addr, 6)? as u64)
    })
}

/// `cirka_mem_write_f`: stores a `float` (kind 0) or `double` (kind 1).
pub fn mem_write_f(addr: i64, kind: i64, val: f64) -> Result<(), String> {
    if kind == 0 {
        mem_write(addr, 5, i64::from((val as f32).to_bits()))
    } else {
        mem_write(addr, 6, val.to_bits() as i64)
    }
}

const NULL_DEREF: &str = "null pointer dereference";
const NULL_CALL: &str = "call of a null function pointer";

fn check(addr: i64) -> Result<(), String> {
    if addr == 0 {
        Err(NULL_DEREF.into())
    } else {
        Ok(())
    }
}

/// Whether the error `e` of [`call`] or [`call_at`] is the program's own
/// error (a null pointer, which crashes a native program too). The others
/// are what this path cannot do (a symbol of no loaded library, too many
/// arguments on the stack, a type it cannot pass): a native build can
/// (06-ir.md §2.7).
pub fn is_memory_error(e: &str) -> bool {
    e.starts_with(NULL_DEREF) || e.starts_with(NULL_CALL)
}

#[cfg(all(test, unix, target_arch = "x86_64"))]
mod tests {
    use super::*;

    fn sc(ps: &[CTy], r: CTy) -> CSig {
        CSig::scalars(ps, r)
    }

    /// A non-blocking pipe reads what is there, else `WouldBlock`.
    #[test]
    fn nonblocking_pipe_reads() {
        use std::io::{Read, Write};
        use std::os::fd::AsFd;
        let (mut r, mut w) = std::io::pipe().unwrap();
        set_nonblocking(r.as_fd(), true).unwrap();
        let mut b = [0u8; 4];
        let e = r.read(&mut b).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock);
        w.write_all(b"hi").unwrap();
        assert_eq!(r.read(&mut b).unwrap(), 2);
        assert_eq!(&b[..2], b"hi");
    }

    /// A wait for data ends at the limit, when data comes, and when the
    /// last writer is gone.
    #[test]
    fn readable_waits_for_data_or_the_end() {
        use std::io::Write;
        use std::os::fd::AsFd;
        let (r, mut w) = std::io::pipe().unwrap();
        let t = std::time::Instant::now();
        wait_readable(r.as_fd(), 50).unwrap();
        assert!(t.elapsed() >= std::time::Duration::from_millis(40));
        w.write_all(b"x").unwrap();
        wait_readable(r.as_fd(), -1).unwrap();
        drop(w);
        wait_readable(r.as_fd(), -1).unwrap();
    }

    /// A null pointer is the program's error; the rest needs a native
    /// build.
    #[test]
    fn memory_errors_are_told_apart() {
        let ct = CTypes(&[]);
        let e = call_at(0, "f", ct, &sc(&[], CTy::Void), &[]).unwrap_err();
        assert!(is_memory_error(&e), "{e}");
        let e = call("no_such_function_xyz", ct, &sc(&[], CTy::Void), &[]).unwrap_err();
        assert!(!is_memory_error(&e), "{e}");
        let many = vec![CTy::I64; MAX_INT_ARGS + STACK_WORDS + 1];
        let args = vec![Arg::I(0); many.len()];
        let e = call("labs", ct, &sc(&many, CTy::I64), &args).unwrap_err();
        assert!(!is_memory_error(&e), "{e}");
        assert!(is_memory_error(&mem_read(0, 1).unwrap_err()));
    }

    #[test]
    fn calls_libc_and_libm() {
        let ct = CTypes(&[]);
        let r = call("labs", ct, &sc(&[CTy::I64], CTy::I64), &[Arg::I(-5)]).unwrap();
        assert_eq!(r, Ret::I(5));
        let r = call("cos", ct, &sc(&[CTy::F64], CTy::F64), &[Arg::F(0.0)]).unwrap();
        assert_eq!(r, Ret::F(1.0));
        let r = call(
            "ldexpf",
            ct,
            &sc(&[CTy::F32, CTy::I32], CTy::F32),
            &[Arg::F(1.5), Arg::I(3)],
        )
        .unwrap();
        assert_eq!(r, Ret::F(12.0));
        let r = call("abs", ct, &sc(&[CTy::I32], CTy::I32), &[Arg::I(-7)]).unwrap();
        assert_eq!(r, Ret::I(7));
        assert!(call("no_such_function_xyz", ct, &sc(&[], CTy::Void), &[]).is_err());
        assert!(symbol("environ").unwrap() != 0);
    }

    #[test]
    fn variadic_and_stack_arguments() {
        let ct = CTypes(&[]);
        let mut buf = [0u8; 64];
        let fmt = b"%d %d %d %d %d %d %d %.2f %s\0";
        let s = b"end\0";
        let mut sig = sc(
            &[
                CTy::Ptr,
                CTy::U64,
                CTy::Ptr,
                CTy::I32,
                CTy::I32,
                CTy::I32,
                CTy::I32,
                CTy::I32,
                CTy::I32,
                CTy::I32,
                CTy::F64,
                CTy::Ptr,
            ],
            CTy::I32,
        );
        sig.variadic = Some(3);
        let mut args = vec![
            Arg::I(buf.as_mut_ptr() as i64),
            Arg::I(64),
            Arg::I(fmt.as_ptr() as i64),
        ];
        args.extend((1..=7).map(Arg::I));
        args.push(Arg::F(2.5));
        args.push(Arg::I(s.as_ptr() as i64));
        let r = call("snprintf", ct, &sig, &args).unwrap();
        let want = "1 2 3 4 5 6 7 2.50 end";
        assert_eq!(r, Ret::I(want.len() as i64));
        assert_eq!(&buf[..want.len()], want.as_bytes());
    }

    #[test]
    fn aggregates_by_value() {
        use cirka_core::{CAgg, CType};
        let aggs = vec![
            CAgg {
                name: "div".into(),
                union: false,
                packed: false,
                fields: vec![CType::Scalar(CTy::I32), CType::Scalar(CTy::I32)],
            },
            CAgg {
                name: "ldiv".into(),
                union: false,
                packed: false,
                fields: vec![CType::Scalar(CTy::I64), CType::Scalar(CTy::I64)],
            },
            CAgg {
                name: "complex".into(),
                union: false,
                packed: false,
                fields: vec![CType::Scalar(CTy::F64), CType::Scalar(CTy::F64)],
            },
        ];
        let ct = CTypes(&aggs);
        let agg = |n: &str| CType::Agg(n.into());
        // div_t div(int, int): the result in rax.
        let mut out = [0i32; 2];
        let sig = CSig {
            params: vec![CType::Scalar(CTy::I32), CType::Scalar(CTy::I32)],
            ret: agg("div"),
            variadic: None,
        };
        let r = call(
            "div",
            ct,
            &sig,
            &[Arg::I(out.as_mut_ptr() as i64), Arg::I(-7), Arg::I(2)],
        );
        assert_eq!(r, Ok(Ret::I(0)));
        assert_eq!(out, [-3, -1]);
        // ldiv_t ldiv(long, long): in rax and rdx.
        let mut out = [0i64; 2];
        let sig = CSig {
            params: vec![CType::Scalar(CTy::I64), CType::Scalar(CTy::I64)],
            ret: agg("ldiv"),
            variadic: None,
        };
        call(
            "ldiv",
            ct,
            &sig,
            &[Arg::I(out.as_mut_ptr() as i64), Arg::I(1 << 40), Arg::I(3)],
        )
        .unwrap();
        assert_eq!(out, [(1 << 40) / 3, (1 << 40) % 3]);
        // double cabs(double complex): an argument in two SSE registers;
        // double complex csqrt(double complex): a result in xmm0 and xmm1.
        let z = [3.0f64, 4.0];
        let sig = CSig {
            params: vec![agg("complex")],
            ret: CType::Scalar(CTy::F64),
            variadic: None,
        };
        let r = call("cabs", ct, &sig, &[Arg::I(z.as_ptr() as i64)]).unwrap();
        assert_eq!(r, Ret::F(5.0));
        let z = [-4.0f64, 0.0];
        let mut out = [0f64; 2];
        let sig = CSig {
            params: vec![agg("complex")],
            ret: agg("complex"),
            variadic: None,
        };
        call(
            "csqrt",
            ct,
            &sig,
            &[Arg::I(out.as_mut_ptr() as i64), Arg::I(z.as_ptr() as i64)],
        )
        .unwrap();
        assert_eq!(out, [0.0, 2.0]);
    }

    #[test]
    fn memory_round_trip() {
        let mut buf = [0u8; 16];
        let p = buf.as_mut_ptr() as i64;
        mem_write(p, 4, -2).unwrap();
        assert_eq!(mem_read(p, 4).unwrap(), -2);
        assert_eq!(mem_read(p, 5).unwrap(), 0xffff_fffe);
        assert_eq!(mem_read(p, 1).unwrap(), 0xfe);
        mem_write_f(p + 8, 0, 0.5).unwrap();
        assert_eq!(mem_read_f(p + 8, 0).unwrap(), 0.5);
        mem_write_f(p + 8, 1, -2.25).unwrap();
        assert_eq!(mem_read_f(p + 8, 1).unwrap(), -2.25);
        assert!(mem_read(0, 6).is_err());
    }
}

/// The lookup order of [`Libraries`] (BUG-0290), with the C library and
/// libm of glibc, which both define `frexp` (and are loaded in the
/// process already): no C needs to be built.
#[cfg(all(test, target_os = "linux"))]
mod library_tests {
    use super::*;

    /// The address of `name` that `dlsym` finds through the handle of the
    /// library `lib`: the library's own definition when it has one.
    fn through(lib: &str, name: &str) -> i64 {
        let h = open_local(Path::new(lib)).unwrap();
        lookup(h as *mut c_void, &CString::new(name).unwrap()) as i64
    }

    /// Without the math library first, the first library of the run that
    /// defines a name itself wins.
    #[test]
    fn first_library_that_defines_a_name_wins() {
        let (in_c, in_m) = (through("libc.so.6", "frexp"), through("libm.so.6", "frexp"));
        assert!(in_c != 0 && in_m != 0 && in_c != in_m);
        let cm = Libraries::open(&["libc.so.6", "libm.so.6"]).unwrap();
        let mc = Libraries::open(&["libm.so.6", "libc.so.6"]).unwrap();
        assert_eq!(find(None, &cm.handles, "frexp"), Ok(in_c));
        assert_eq!(find(None, &mc.handles, "frexp"), Ok(in_m));
        // A library listed twice keeps its first place.
        let twice = Libraries::open(&["libm.so.6", "libc.so.6", "libm.so.6"]).unwrap();
        assert_eq!(twice.handles, mc.handles);
    }

    /// The names of libm come from libm before every library of the run,
    /// as `-lm` comes first on a native program's link line (BUG-0028);
    /// the names libm only finds in the C library it depends on do not.
    /// Each run keeps its own answers.
    #[test]
    fn libm_comes_first() {
        let in_m = through("libm.so.6", "frexp");
        let mut cm = Libraries::open(&["libc.so.6", "libm.so.6"]).unwrap();
        let mut mc = Libraries::open(&["libm.so.6", "libc.so.6"]).unwrap();
        assert_eq!(cm.symbol("frexp"), Ok(in_m));
        assert_eq!(mc.symbol("frexp"), Ok(in_m));
        assert_eq!(cm.symbol("frexp"), Ok(in_m));
        let mut c = Libraries::open(&["libc.so.6"]).unwrap();
        assert_eq!(c.symbol("frexp"), Ok(in_m));
        assert_eq!(c.symbol("malloc"), symbol("malloc"));
    }

    /// A name that no library of the run defines itself is the process's
    /// own (here one that libm finds in the C library it depends on), and
    /// one that is nowhere is an error that names it.
    #[test]
    fn then_the_process_then_nothing() {
        let mut m = Libraries::open(&["libm.so.6"]).unwrap();
        assert_eq!(m.symbol("malloc"), symbol("malloc"));
        let mut none = Libraries::default();
        assert_eq!(none.symbol("labs"), symbol("labs"));
        let e = none.symbol("no_such_function_xyz").unwrap_err();
        assert!(e.contains("`no_such_function_xyz`"), "{e}");
        let e = Libraries::open(&["libno_such_library_xyz.so"]).unwrap_err();
        assert!(e.contains("libno_such_library_xyz.so"), "{e}");
    }
}
