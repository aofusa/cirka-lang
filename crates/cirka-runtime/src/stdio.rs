//! Files, standard streams, the environment and clocks for the CirkaLang
//! standard library (`Std.*`, FEAT-0213).
//!
//! Failures do not end the program: a function returns `-errno` (or an
//! empty string with `errno` set, see `cirka_errno`) and the library turns
//! it into a `Result`. File descriptors are plain integers; the library
//! owns them through a linear `File` value.

use crate::io;
use crate::object::Obj;
use crate::sys;
use core::ffi::{c_char, c_void};

use crate::sys::{O_APPEND, O_CLOEXEC, O_CREAT, O_RDONLY, O_TRUNC, O_WRONLY};
const EINTR: i32 = 4;

fn errno() -> i32 {
    crate::tls::errno()
}

fn set_errno(e: i32) {
    crate::tls::set_errno(e)
}

/// `s` as a NUL-terminated C string in a malloc'ed buffer (free it).
///
/// # Safety
/// `s` must be a live BYTES object.
unsafe fn c_string(s: Obj) -> *mut c_char {
    // SAFETY: guaranteed by the caller; the buffer has len + 1 bytes.
    unsafe {
        let p = io::bytes_of(s);
        let buf = sys::malloc(p.len() + 1) as *mut u8;
        if buf.is_null() {
            io::fatal(b"out of memory", 251);
        }
        core::ptr::copy_nonoverlapping(p.as_ptr(), buf, p.len());
        *buf.add(p.len()) = 0;
        buf as *mut c_char
    }
}

/// The last error of this thread (0 after a success).
#[unsafe(no_mangle)]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".text.hot.cirka_errno"))]
pub extern "C" fn cirka_errno() -> i64 {
    i64::from(errno())
}

/// Opens `path`: `mode` 0 reads, 1 writes (creating or truncating), 2
/// appends (creating). The descriptor, or `-errno`.
///
/// # Safety
/// `path` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_fs_open(path: Obj, mode: i64) -> i64 {
    let flags = O_CLOEXEC
        | match mode {
            0 => O_RDONLY,
            1 => O_WRONLY | O_CREAT | O_TRUNC,
            _ => O_WRONLY | O_CREAT | O_APPEND,
        };
    // SAFETY: valid C string; `path` is live.
    unsafe {
        let cp = c_string(path);
        let fd = loop {
            let fd = sys::open(cp, flags, 0o666 as core::ffi::c_uint);
            if fd >= 0 || errno() != EINTR {
                break fd;
            }
        };
        let e = errno();
        sys::free(cp as *mut c_void);
        if fd < 0 { -i64::from(e) } else { i64::from(fd) }
    }
}

/// Removes the file at `path`: 0, or `-errno`.
///
/// # Safety
/// `path` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_fs_remove(path: Obj) -> i64 {
    // SAFETY: valid C string; `path` is live.
    unsafe {
        let cp = c_string(path);
        let r = sys::unlink(cp);
        let e = errno();
        sys::free(cp as *mut c_void);
        if r < 0 { -i64::from(e) } else { 0 }
    }
}

/// Reads up to `max` bytes from `fd` (all of it until the end when `max`
/// is negative). At the end of the input the string is empty and `errno`
/// is 0; after a failure it is empty and `errno` is set. Descriptor 0
/// reads through the stdin buffer shared with `readInt`.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_fd_read(fd: i64, max: i64) -> Obj {
    if max < 0 && fd != 0 {
        return read_all(fd as i32);
    }
    let mut cap = if max < 0 { 4096 } else { (max as usize).max(1) };
    // SAFETY: malloc'ed buffer of `cap` bytes, grown by copying.
    unsafe {
        let mut buf = sys::malloc(cap) as *mut u8;
        if buf.is_null() {
            io::fatal(b"out of memory", 251);
        }
        let mut len = 0usize;
        let mut err = 0;
        loop {
            if max >= 0 && len == max as usize {
                break;
            }
            if len == cap {
                let nb = sys::malloc(cap * 2) as *mut u8;
                if nb.is_null() {
                    io::fatal(b"out of memory", 251);
                }
                core::ptr::copy_nonoverlapping(buf, nb, len);
                sys::free(buf as *mut c_void);
                buf = nb;
                cap *= 2;
            }
            let n = if fd == 0 {
                io::stdin_read(core::slice::from_raw_parts_mut(buf.add(len), cap - len)) as isize
            } else {
                sys::read(fd as i32, buf.add(len) as *mut c_void, cap - len)
            };
            if n < 0 {
                let e = errno();
                if e == EINTR {
                    continue;
                }
                err = e;
                len = 0;
                break;
            }
            if n == 0 {
                break;
            }
            len += n as usize;
            // One read for a bounded request: return what is available.
            if max >= 0 {
                break;
            }
        }
        let o = crate::cirka_bytes_from(buf, len);
        sys::free(buf as *mut c_void);
        set_errno(err);
        o
    }
}

/// Text from `fd` for the Haskell handles (FEAT-0148): up to `max` bytes
/// in one read, as `cirka_fd_read`, and then the rest of a UTF-8 sequence
/// that the read cut (`utf8::cut`), so that the bytes end with a whole
/// character unless the input ends inside one. At the end of the input
/// the string is empty and `errno` is 0; after a failure it is empty and
/// `errno` is set.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_fd_read_text(fd: i64, max: i64) -> Obj {
    use crate::utf8::{ROOM, cut};
    let max = max.clamp(4, 1 << 30) as usize;
    let limit = max + ROOM;
    // SAFETY: a malloc'ed buffer of `limit` bytes, which the reads stay
    // within. The bytes before `len` were written by `read`.
    unsafe {
        let buf = sys::malloc(limit) as *mut u8;
        if buf.is_null() {
            io::fatal(b"out of memory", 251);
        }
        let read = |at: usize, n: usize| loop {
            let r = sys::read(fd as i32, buf.add(at) as *mut c_void, n);
            if r >= 0 || errno() != EINTR {
                break r;
            }
        };
        let r = read(0, max);
        let (mut len, mut err) = if r < 0 { (0, errno()) } else { (r as usize, 0) };
        let mut end = r == 0;
        while err == 0 && !end {
            let Some((_, lack)) = cut(core::slice::from_raw_parts(buf, len)) else {
                break;
            };
            if len + lack > limit {
                break;
            }
            let mut got = 0;
            while got < lack {
                let r = read(len + got, lack - got);
                if r <= 0 {
                    (end, err) = (true, if r < 0 { errno() } else { 0 });
                    break;
                }
                got += r as usize;
            }
            len += got;
        }
        if err != 0 {
            len = 0;
        }
        let o = crate::cirka_bytes_from(buf, len);
        sys::free(buf as *mut c_void);
        set_errno(err);
        o
    }
}

/// The kind of the file open as `fd` (FEAT-0148: `openFile` refuses a
/// directory, as GHC): 1 a regular file, 2 a directory, 0 another kind,
/// or `-errno`.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_fd_kind(fd: i64) -> i64 {
    // SAFETY: `st` is written by `fstat`.
    unsafe {
        let mut st: sys::stat_t = core::mem::zeroed();
        if sys::fstat(fd as i32, &mut st) < 0 {
            return -i64::from(errno());
        }
        match st.st_mode & sys::S_IFMT {
            sys::S_IFREG => 1,
            sys::S_IFDIR => 2,
            _ => 0,
        }
    }
}

/// Reads `fd` to the end (FEAT-0096): a regular file into a buffer of its
/// size (`fstat`, plus one byte so that the read seeing the end needs no
/// room), anything else into one of 4 KiB doubled with `realloc` as it
/// fills. The buffer is laid out as a BYTES object (header and length
/// first), so a large result becomes the string itself without a copy;
/// it counts as one allocation, as the string of `cirka_bytes_from` did
/// (an empty result is the static empty string, which counts none).
/// After a failure the string is empty and `errno` is set.
fn read_all(fd: i32) -> Obj {
    // SAFETY: `st` is written by `fstat`; `buf` holds 16 bytes of header
    // and length and then `cap` bytes (rounded up to words, as for any
    // BYTES object), of which `len` are read.
    unsafe {
        let mut st: sys::stat_t = core::mem::zeroed();
        let size = if sys::fstat(fd, &mut st) == 0
            && st.st_mode & sys::S_IFMT == sys::S_IFREG
            && st.st_size > 0
        {
            st.st_size as usize
        } else {
            0
        };
        let mut cap = if size > 0 { size + 1 } else { 4096 };
        let mut buf = sys::malloc(crate::bytes::bytes_size(cap)) as *mut u8;
        if buf.is_null() {
            io::fatal(b"out of memory", 251);
        }
        let mut len = 0usize;
        let mut err = 0;
        loop {
            if len == cap {
                cap *= 2;
                buf = sys::realloc(buf as *mut c_void, crate::bytes::bytes_size(cap)) as *mut u8;
                if buf.is_null() {
                    io::fatal(b"out of memory", 251);
                }
            }
            let n = sys::read(fd, buf.add(16 + len) as *mut c_void, cap - len);
            if n < 0 {
                let e = errno();
                if e == EINTR {
                    continue;
                }
                err = e;
                len = 0;
                break;
            }
            if n == 0 {
                break;
            }
            len += n as usize;
        }
        set_errno(err);
        crate::bytes::adopt(buf, cap, len)
    }
}

/// Writes all of `data` to `fd`: 0, or `-errno`. Standard output is
/// flushed first so that the order of the output is kept.
///
/// # Safety
/// `data` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_fd_write(fd: i64, data: Obj) -> i64 {
    if fd == 1 || fd == 2 {
        io::flush();
    }
    // SAFETY: `data` is live.
    let mut d = unsafe { io::bytes_of(data) };
    while !d.is_empty() {
        // SAFETY: valid buffer.
        let n = unsafe { sys::write(fd as i32, d.as_ptr() as *const c_void, d.len()) };
        if n < 0 {
            let e = errno();
            if e == EINTR {
                continue;
            }
            return -i64::from(e);
        }
        d = &d[n as usize..];
    }
    0
}

/// Closes `fd`: 0, or `-errno`.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_fd_close(fd: i64) -> i64 {
    sys::fd_closing(fd as i32);
    // SAFETY: closing a descriptor has no memory effects.
    let r = unsafe { sys::close(fd as i32) };
    if r < 0 { -i64::from(errno()) } else { 0 }
}

/// A description of an error number: glibc's text in the C locale, from a
/// fixed table (`errno_text`, shared with the MIR interpreter), so the
/// same everywhere whatever the locale; `Unknown error N` without one.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_strerror(e: i64) -> Obj {
    let known = usize::try_from(e)
        .ok()
        .and_then(|i| crate::errno_text::ERRNO_TEXT.get(i))
        .filter(|t| !t.is_empty());
    if let Some(t) = known {
        // SAFETY: a valid slice.
        return unsafe { crate::cirka_bytes_from(t.as_ptr(), t.len()) };
    }
    // `Unknown error N`, with N in decimal (glibc's text).
    let mut buf = [0u8; 40];
    let prefix = b"Unknown error ";
    buf[..prefix.len()].copy_from_slice(prefix);
    let mut n = prefix.len();
    if e < 0 {
        buf[n] = b'-';
        n += 1;
    }
    let mut digits = [0u8; 20];
    let mut k = 0;
    let mut v = e.unsigned_abs();
    loop {
        digits[k] = b'0' + (v % 10) as u8;
        k += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while k > 0 {
        k -= 1;
        buf[n] = digits[k];
        n += 1;
    }
    // SAFETY: a valid slice.
    unsafe { crate::cirka_bytes_from(buf.as_ptr(), n) }
}

/// Whether stdin has no more bytes.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_stdin_eof() -> i64 {
    i64::from(io::cirka_peek_byte() < 0)
}

/// The next line of stdin without its `\n` (and a `\r` before it); empty
/// at the end of the input (test `cirka_stdin_eof` first).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_read_line() -> Obj {
    let mut cap = 128usize;
    // SAFETY: malloc'ed buffer of `cap` bytes, grown by copying.
    unsafe {
        let mut buf = sys::malloc(cap) as *mut u8;
        if buf.is_null() {
            io::fatal(b"out of memory", 251);
        }
        let mut len = 0usize;
        loop {
            let c = io::cirka_read_byte();
            if c < 0 || c == 10 {
                break;
            }
            if len == cap {
                let nb = sys::malloc(cap * 2) as *mut u8;
                if nb.is_null() {
                    io::fatal(b"out of memory", 251);
                }
                core::ptr::copy_nonoverlapping(buf, nb, len);
                sys::free(buf as *mut c_void);
                buf = nb;
                cap *= 2;
            }
            *buf.add(len) = c as u8;
            len += 1;
        }
        if len > 0 && *buf.add(len - 1) == 13 {
            len -= 1;
        }
        let o = crate::cirka_bytes_from(buf, len);
        sys::free(buf as *mut c_void);
        o
    }
}

/// The value of the environment variable `name` (empty when unset; see
/// `cirka_env_has`).
///
/// # Safety
/// `name` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_getenv(name: Obj) -> Obj {
    // SAFETY: valid C strings; getenv's result is read before any change.
    unsafe {
        let cn = c_string(name);
        let v = sys::getenv(cn);
        sys::free(cn as *mut c_void);
        if v.is_null() {
            return crate::cirka_bytes_from(b"".as_ptr(), 0);
        }
        let s = core::ffi::CStr::from_ptr(v).to_bytes();
        crate::cirka_bytes_from(s.as_ptr(), s.len())
    }
}

/// Whether the environment variable `name` is set.
///
/// # Safety
/// `name` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_env_has(name: Obj) -> i64 {
    // SAFETY: valid C string.
    unsafe {
        let cn = c_string(name);
        let v = sys::getenv(cn);
        sys::free(cn as *mut c_void);
        i64::from(!v.is_null())
    }
}

/// Nanoseconds of a clock: 0 the wall clock (since the Unix epoch), 1 a
/// monotonic clock (since an unspecified point).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_clock_ns(clock: i64) -> i64 {
    let mut ts = sys::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let id = if clock == 0 {
        sys::CLOCK_REALTIME
    } else {
        sys::CLOCK_MONOTONIC
    };
    // SAFETY: a valid timespec.
    unsafe { sys::clock_gettime(id, &mut ts) };
    ts.tv_sec * 1_000_000_000 + ts.tv_nsec
}

/// 64 random bits from the kernel's generator (`Std.Random`, CirkaLang
/// spec-v0.0.7.md §1.4). The kernel always gives them once it is seeded,
/// so a failure other than an interruption ends the program.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_random_u64() -> i64 {
    const EINTR: i32 = 4;
    let mut buf = [0u8; 8];
    let mut got = 0;
    while got < buf.len() {
        // SAFETY: `buf[got..]` is writable for `buf.len() - got` bytes.
        let n = unsafe { sys::random_bytes(buf.as_mut_ptr().add(got).cast(), buf.len() - got) };
        if n < 0 {
            if errno() == EINTR {
                continue;
            }
            crate::io::fatal(b"cirka: getrandom failed", 1);
        }
        got += n as usize;
    }
    i64::from_ne_bytes(buf)
}

/// A NUL-terminated copy of `s` in C memory (freed with `free`), as an
/// address (`withCString`).
///
/// # Safety
/// `s` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_cstring_new(s: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    unsafe { c_string(s) as i64 }
}

/// The `n` bytes at address `p` as a string (`peekCString`).
///
/// # Safety
/// `p` must point to `n` readable bytes (unchecked, as in C).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_cstring_peek(p: i64, n: i64) -> Obj {
    if n <= 0 {
        // SAFETY: an empty slice.
        return unsafe { crate::cirka_bytes_from(b"".as_ptr(), 0) };
    }
    // SAFETY: guaranteed by the caller.
    unsafe { crate::cirka_bytes_from(p as *const u8, n as usize) }
}
