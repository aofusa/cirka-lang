//! Buffered standard I/O used by generated code (05-runtime.md §5).

use crate::Global;
use crate::object::{Obj, word};
use crate::sync::Mutex;
use crate::sys;
use crate::utf8::{self, Seq};
use core::ffi::c_void;
use core::sync::atomic::{AtomicI64, Ordering};

/// The buffers are locked only in a multithreaded process (05-runtime.md
/// §9.2). Lock order: stdin before stdout (reading flushes stdout).
static STDOUT_LOCK: Mutex = Mutex::new();
static STDIN_LOCK: Mutex = Mutex::new();

const BUF: usize = 1 << 16;
const EINTR: i32 = 4;

struct OutBuf {
    len: usize,
    data: [u8; BUF],
}

static STDOUT: Global<OutBuf> = Global::new(OutBuf {
    len: 0,
    data: [0; BUF],
});

/// The bytes of stdin read ahead: `pos..len` of them are unread.
struct InBuf {
    pos: usize,
    len: usize,
    eof: bool,
    /// `cap` bytes from malloc, null before the first read. It grows when
    /// the unread bytes fill it: `cirka_read_text_line` keeps a line unread
    /// until it has checked all of it (BUG-0061).
    data: *mut u8,
    cap: usize,
}

static STDIN: Global<InBuf> = Global::new(InBuf {
    pos: 0,
    len: 0,
    eof: false,
    data: core::ptr::null_mut(),
    cap: 0,
});

impl InBuf {
    /// The unread bytes.
    fn rest(&self) -> &[u8] {
        if self.pos == self.len {
            return &[];
        }
        // SAFETY: `pos..len` of the buffer were read.
        unsafe { core::slice::from_raw_parts(self.data.add(self.pos), self.len - self.pos) }
    }
}

fn write_all(fd: i32, mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: valid buffer.
        let n = unsafe { sys::write(fd, bytes.as_ptr() as *const c_void, bytes.len()) };
        if n <= 0 {
            return;
        }
        bytes = &bytes[n as usize..];
    }
}

/// Appends bytes to the stdout buffer.
pub fn out(bytes: &[u8]) {
    let _g = STDOUT_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDOUT.get() };
    if b.len + bytes.len() > BUF {
        flush_buf(b);
        if bytes.len() > BUF {
            write_all(1, bytes);
            return;
        }
    }
    b.data[b.len..b.len + bytes.len()].copy_from_slice(bytes);
    b.len += bytes.len();
}

/// Appends a character as UTF-8 to the stdout buffer, encoded in place.
fn out_char(c: char) {
    let _g = STDOUT_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDOUT.get() };
    if b.len + 4 > BUF {
        flush_buf(b);
    }
    let n = c.encode_utf8(&mut b.data[b.len..b.len + 4]).len();
    b.len += n;
}

/// Appends the `k` low bytes (at most 8) of the word `w` (little-endian) to
/// the stdout buffer: one store of the whole word.
fn out_word(w: i64, k: usize) {
    let _g = STDOUT_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDOUT.get() };
    if b.len + 8 > BUF {
        flush_buf(b);
    }
    b.data[b.len..b.len + 8].copy_from_slice(&w.to_le_bytes());
    b.len += k.min(8);
}

fn flush_buf(b: &mut OutBuf) {
    write_all(1, &b.data[..b.len]);
    b.len = 0;
}

pub fn flush() {
    let _g = STDOUT_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    flush_buf(unsafe { STDOUT.get() });
}

/// Unbuffered write to stderr (flushes stdout first to keep ordering).
pub fn ewrite(bytes: &[u8]) {
    flush();
    write_all(2, bytes);
}

pub fn ewrite_u64(n: u64) {
    let mut buf = [0u8; 20];
    ewrite(fmt_u64(n, &mut buf));
}

fn fmt_u64(mut n: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    &buf[i..]
}

/// Prints `msg` to stderr and exits with `code` (after flushing stdout).
/// Also called from the signal handler: in a multithreaded process stdout
/// is flushed only if its lock can be taken (the faulting thread may hold
/// it).
pub fn fatal(msg: &[u8], code: i32) -> ! {
    if !crate::sync::is_mt() {
        flush();
    } else if let Some(_g) = STDOUT_LOCK.try_lock() {
        // SAFETY: the lock is held.
        flush_buf(unsafe { STDOUT.get() });
    }
    write_all(2, msg);
    write_all(2, b"\n");
    // SAFETY: terminating the process.
    unsafe { sys::_exit(code) }
}

/// Prints `parts` and a newline to stderr (after flushing stdout, as
/// [`fatal`]) and aborts the process (`SIGABRT`): the misuse of an
/// exported function and an exception that would leave one into C
/// (`export.rs`, ADR-248), where ending with an exit code would let the
/// host take the failure for a result.
pub fn fatal_abort(parts: &[&[u8]]) -> ! {
    if !crate::sync::is_mt() {
        flush();
    } else if let Some(_g) = STDOUT_LOCK.try_lock() {
        // SAFETY: the lock is held.
        flush_buf(unsafe { STDOUT.get() });
    }
    for p in parts {
        write_all(2, p);
    }
    write_all(2, b"\n");
    // SAFETY: terminating the process.
    unsafe { sys::abort() }
}

#[unsafe(no_mangle)]
pub extern "C" fn cirka_write_i64(n: i64) {
    let mut buf = [0u8; 20];
    if n < 0 {
        out(b"-");
    }
    out(fmt_u64(n.unsigned_abs(), &mut buf));
}

/// Size of the buffer that holds `format!("{x}")` of any `f64` (BUG-0220).
/// `{}` prints the shortest round-trip digits positionally, so the longest
/// outputs are the extremes: `-1.7976931348623157e308` is 1 sign + 309
/// digits = 310 bytes, and `-5e-324` is `-0.` + 323 zeros + `5` = 327
/// bytes. 400 leaves a margin and is a round number.
const F64_FMT_BYTES: usize = 400;

/// A `core::fmt::Write` into a fixed buffer. A write that does not fit is
/// an error (never a silent cut); `overflow` records it for the caller.
struct Fmt<'a> {
    buf: &'a mut [u8],
    len: usize,
    overflow: bool,
}

impl<'a> Fmt<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Fmt {
            buf,
            len: 0,
            overflow: false,
        }
    }
}

impl core::fmt::Write for Fmt<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        if s.len() > self.buf.len() - self.len {
            self.overflow = true;
            return Err(core::fmt::Error);
        }
        self.buf[self.len..self.len + s.len()].copy_from_slice(s.as_bytes());
        self.len += s.len();
        Ok(())
    }
}

/// Formats `x` like `format!("{x}")` into `buf`; returns the length.
fn format_f64_into(x: f64, buf: &mut [u8; F64_FMT_BYTES]) -> usize {
    let mut f = Fmt::new(buf);
    let _ = core::fmt::write(&mut f, format_args!("{x}"));
    debug_assert!(!f.overflow, "f64 formatting overflowed its buffer");
    f.len
}

/// Writes a double using the shortest representation that round-trips
/// (identical to the MIR interpreter's formatting).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_write_f64(x: f64) {
    let mut buf = [0u8; F64_FMT_BYTES];
    let n = format_f64_into(x, &mut buf);
    out(&buf[..n]);
}

/// Formats a double like `cirka_write_f64` into a new BYTES object.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f64_to_bytes(x: f64) -> Obj {
    let mut buf = [0u8; F64_FMT_BYTES];
    let n = format_f64_into(x, &mut buf);
    // SAFETY: `buf` holds `n` initialized bytes.
    unsafe { crate::cirka_bytes_from(buf.as_ptr(), n) }
}

/// `show` of a `Double` in Haskell's format (GHC's `showFloat`): the
/// shortest digits that round-trip, in fixed notation when the decimal
/// exponent is in 0..=7 (`0.1`, `1234567.0`) and otherwise in scientific
/// notation (`1.0e-2`, `1.0e7`).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f64_show_hs(x: f64) -> Obj {
    let mut out = [0u8; 64];
    let n = show_hs(x, false, &mut out);
    // SAFETY: `out` holds `n` initialized bytes.
    unsafe { crate::cirka_bytes_from(out.as_ptr(), n) }
}

/// `show` of a `Float` (a double holding a single-precision value): the
/// shortest digits identifying the single-precision number.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f32_show_hs(x: f64) -> Obj {
    let mut out = [0u8; 64];
    let n = show_hs(x, true, &mut out);
    // SAFETY: `out` holds `n` initialized bytes.
    unsafe { crate::cirka_bytes_from(out.as_ptr(), n) }
}

/// `x` rounded to single precision (`Float` arithmetic).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f32_round(x: f64) -> f64 {
    x as f32 as f64
}

/// The IEEE bits of `x` (`decodeFloat`, `isNegativeZero` …).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f64_bits(x: f64) -> i64 {
    x.to_bits() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn cirka_f64_from_bits(b: i64) -> f64 {
    f64::from_bits(b as u64)
}

/// Parses a decimal floating-point literal (correctly rounded); NaN when
/// it is not one.
///
/// # Safety
/// `o` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_parse_f64(o: Obj) -> f64 {
    // SAFETY: guaranteed by the caller.
    let b = unsafe { bytes_of(o) };
    core::str::from_utf8(b)
        .ok()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(f64::NAN)
}

fn show_hs(x: f64, single: bool, out: &mut [u8; 64]) -> usize {
    let mut n = 0;
    let mut push = |out: &mut [u8; 64], s: &[u8]| {
        let k = s.len().min(64 - n);
        out[n..n + k].copy_from_slice(&s[..k]);
        n += k;
    };
    if x.is_nan() {
        push(out, b"NaN");
        return n;
    }
    if x.is_sign_negative() {
        push(out, b"-");
    }
    if x.is_infinite() {
        push(out, b"Infinity");
        return n;
    }
    if x == 0.0 {
        push(out, b"0.0");
        return n;
    }
    // Shortest digits `d.ddd` and exponent from `{:e}`.
    // `{:e}` is at most about 25 bytes.
    let mut buf = [0u8; 64];
    let mut f = Fmt::new(&mut buf);
    if single {
        let _ = core::fmt::write(&mut f, format_args!("{:e}", x.abs() as f32));
    } else {
        let _ = core::fmt::write(&mut f, format_args!("{:e}", x.abs()));
    }
    let len = f.len;
    let s = &buf[..len];
    let epos = s.iter().position(|&c| c == b'e').unwrap_or(len);
    let mut digits = [0u8; 32];
    let mut nd = 0;
    for &c in &s[..epos] {
        if c.is_ascii_digit() && nd < 32 {
            digits[nd] = c;
            nd += 1;
        }
    }
    let mut exp: i32 = 0;
    let mut neg = false;
    for &c in &s[(epos + 1).min(len)..] {
        match c {
            b'-' => neg = true,
            b'0'..=b'9' => exp = exp * 10 + (c - b'0') as i32,
            _ => {}
        }
    }
    if neg {
        exp = -exp;
    }
    // x = 0.d1d2.. * 10^e
    let e = exp + 1;
    let digits = &digits[..nd];
    if (0..=7).contains(&e) {
        let e = e as usize;
        if e == 0 {
            push(out, b"0.");
            push(out, digits);
        } else {
            for i in 0..e {
                push(out, &[*digits.get(i).unwrap_or(&b'0')]);
            }
            push(out, b".");
            if nd > e {
                push(out, &digits[e..]);
            } else {
                push(out, b"0");
            }
        }
    } else {
        push(out, &digits[..1]);
        push(out, b".");
        if nd > 1 {
            push(out, &digits[1..]);
        } else {
            push(out, b"0");
        }
        push(out, b"e");
        let mut eb = [0u8; 12];
        let mut tmp = [0u8; 12];
        let mut f = Fmt::new(&mut tmp);
        let _ = core::fmt::write(&mut f, format_args!("{}", e - 1));
        let k = f.len;
        eb[..k].copy_from_slice(&tmp[..k]);
        push(out, &eb[..k]);
    }
    n
}

/// Writes a Unicode scalar value as UTF-8.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_write_char(c: i64) {
    let c = char::from_u32(c as u32).unwrap_or('\u{fffd}');
    let mut buf = [0u8; 4];
    out(c.encode_utf8(&mut buf).as_bytes());
}

// ---- the output of aCHC's handles (BUG-0062, BUG-0063) ----
//
// `hPutStr` (`prim$put_text` of prims.core) stages the characters of its
// string in a byte string of its own and commits them as GHC does: when
// 2047 are staged, after a newline in line mode, and at the end of the
// string. An exception while the string is evaluated leaves the staged
// characters unwritten. Committed bytes go to stdout's buffer, to stderr,
// or to a file (without a buffer).

/// The buffering modes of the standard descriptors, as aCHC's handles set
/// them: 0 none, 1 line, 2 block, `-n` a block of `n`; `UNSET` before the
/// first use.
static STD_MODE: [AtomicI64; 3] = [const { AtomicI64::new(UNSET) }; 3];
const UNSET: i64 = i64::MIN;

/// The buffering mode of the standard descriptor `fd` (0, 1 or 2; block
/// for another): as last set, else GHC's: line for a terminal and block
/// otherwise (stdin and stdout), none (stderr).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_std_mode(fd: i64) -> i64 {
    let Some(m) = usize::try_from(fd).ok().and_then(|i| STD_MODE.get(i)) else {
        return 2;
    };
    let v = m.load(Ordering::Relaxed);
    if v != UNSET {
        return v;
    }
    let d = if fd == 2 {
        0
    } else {
        // `isatty` sets errno for another descriptor; the program's last
        // error stays (`cirka_errno`).
        let e = crate::tls::errno();
        // SAFETY: no memory is passed.
        let tty = unsafe { sys::isatty(fd as i32) } == 1;
        crate::tls::set_errno(e);
        if tty { 1 } else { 2 }
    };
    // Threads that ask first at the same time store the same mode.
    let _ = m.compare_exchange(UNSET, d, Ordering::Relaxed, Ordering::Relaxed);
    m.load(Ordering::Relaxed)
}

/// Sets the buffering mode of the standard descriptor `fd` (0, 1 or 2).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_set_std_mode(fd: i64, mode: i64) {
    if let Some(m) = usize::try_from(fd).ok().and_then(|i| STD_MODE.get(i)) {
        m.store(mode, Ordering::Relaxed);
    }
}

/// Commits the first `k` bytes of `b`, which `hPutStr` staged, to the
/// descriptor `fd`: stdout's buffer (then flushed if `how & 1`, after a
/// line in line mode), stderr, or a file. When a surrogate may be staged
/// (`how & 4`), the bytes before the first one are written and its code + 1
/// is the result, as GHC's `commitBuffer` fails. Otherwise 0, or `-errno`
/// when a write to a file fails.
///
/// # Safety
/// `b` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_put_commit(fd: i64, b: Obj, k: i64, how: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    let all = unsafe { bytes_of(b) };
    let mut d = &all[..usize::try_from(k).unwrap_or(0).min(all.len())];
    let mut bad = 0;
    if how & 4 != 0
        && let Some((i, c)) = utf8::first_surrogate(d)
    {
        d = &d[..i];
        bad = i64::from(c) + 1;
    }
    match put_bytes(fd, d, how & 1 != 0) {
        0 => bad,
        e => e,
    }
}

/// Commits the `k` bytes (at most 8, little-endian) of the word `w`, which
/// `hPutStr` staged for the ASCII start of a string, as `cirka_put_commit`
/// (flushed after them if `how & 1`): 0, or `-errno` when a write to a
/// file fails. A short string needs no byte string of its own.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_put_word(fd: i64, w: i64, k: i64, how: i64) -> i64 {
    let k = usize::try_from(k).unwrap_or(0).min(8);
    if fd == 1 {
        out_word(w, k);
        if how & 1 != 0 {
            flush();
        }
        return 0;
    }
    put_bytes(fd, &w.to_le_bytes()[..k], how & 1 != 0)
}

/// A new byte string of `cap` bytes (at least 8) that starts with the 8
/// bytes (little-endian) of the word `w`: `hPutStr`'s stage when its string
/// outgrows the word of `cirka_put_word`.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_bytes_of_word(w: i64, cap: i64) -> Obj {
    let o = crate::cirka_bytes_new(cap.max(8));
    // SAFETY: a fresh BYTES object with room for at least 8 bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(w.to_le_bytes().as_ptr(), word(o, 1) as *mut u8, 8);
    }
    o
}

/// Writes the character `c` to the descriptor `fd` as GHC's `hPutChar`
/// with the buffering mode `mode`: flushed without a buffer, or after a
/// newline in line mode. A surrogate is not written: its code + 1 is the
/// result. Otherwise 0, or `-errno` when a write to a file fails.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_put_char(fd: i64, mode: i64, c: i64) -> i64 {
    let Some(ch) = u32::try_from(c).ok().and_then(char::from_u32) else {
        return c + 1;
    };
    let flush_after = mode == 0 || (mode == 1 && c == 10);
    if fd == 1 {
        out_char(ch);
        if flush_after {
            flush();
        }
        return 0;
    }
    let mut buf = [0u8; 4];
    put_bytes(fd, ch.encode_utf8(&mut buf).as_bytes(), flush_after)
}

/// `cirka_put_char` to the standard descriptor `fd` with its buffering
/// mode (`cirka_std_mode`).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_std_put_char(fd: i64, c: i64) -> i64 {
    cirka_put_char(fd, cirka_std_mode(fd), c)
}

/// The message of a failed output to the standard descriptor `fd` (1 or
/// 2): the character of code `r - 1` cannot be encoded (UTF-8), which GHC
/// reports in `hPutChar` without a buffer (`mode` 0) and in `commitBuffer`
/// otherwise: `<stdout>: commitBuffer: invalid argument (cannot encode
/// character '\57343')`. aCHC raises it as a message of the runtime
/// (BUG-0062); built here, the failure stays two calls where the output is
/// inlined.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_std_put_message(fd: i64, mode: i64, r: i64) -> Obj {
    fn put(b: &mut [u8; 96], n: &mut usize, s: &[u8]) {
        b[*n..*n + s.len()].copy_from_slice(s);
        *n += s.len();
    }
    let (mut b, mut n) = ([0u8; 96], 0);
    put(
        &mut b,
        &mut n,
        if fd == 2 { b"<stderr>" } else { b"<stdout>" },
    );
    put(&mut b, &mut n, b": ");
    put(
        &mut b,
        &mut n,
        if mode == 0 {
            b"hPutChar"
        } else {
            b"commitBuffer"
        },
    );
    put(
        &mut b,
        &mut n,
        b": invalid argument (cannot encode character '\\",
    );
    let mut d = [0u8; 20];
    let mut k = d.len();
    let mut v = u64::try_from(r - 1).unwrap_or(0);
    loop {
        k -= 1;
        d[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    put(&mut b, &mut n, &d[k..]);
    put(&mut b, &mut n, b"')");
    // SAFETY: the first `n` bytes of `b` are the message.
    unsafe { crate::bytes_from(b.as_ptr(), n) }
}

/// Writes committed bytes: stdout's buffer (flushed after them if `flush`),
/// stderr, or a file (`-errno` when that fails, else 0).
fn put_bytes(fd: i64, d: &[u8], flush_after: bool) -> i64 {
    match fd {
        1 => {
            out(d);
            if flush_after {
                flush();
            }
            0
        }
        2 => {
            ewrite(d);
            0
        }
        _ => write_fd(fd as i32, d),
    }
}

/// Writes all of `d` to `fd`: 0, or `-errno`.
fn write_fd(fd: i32, mut d: &[u8]) -> i64 {
    while !d.is_empty() {
        // SAFETY: valid buffer.
        let n = unsafe { sys::write(fd, d.as_ptr() as *const c_void, d.len()) };
        if n < 0 {
            let e = crate::tls::errno();
            if e == EINTR {
                continue;
            }
            return -i64::from(e);
        }
        d = &d[n as usize..];
    }
    0
}

/// Bytes of a `BYTES` object (length in word 0, data from word 1).
///
/// # Safety
/// `o` must be a live BYTES object.
pub unsafe fn bytes_of<'a>(o: Obj) -> &'a [u8] {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let len = *word(o, 0);
        core::slice::from_raw_parts(word(o, 1) as *const u8, len)
    }
}

/// # Safety
/// `o` must be a live BYTES object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_write_bytes(o: Obj) {
    // SAFETY: guaranteed by the caller.
    out(unsafe { bytes_of(o) });
}

/// # Safety
/// `o` must be a live BYTES object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_ewrite_bytes(o: Obj) {
    // SAFETY: guaranteed by the caller.
    ewrite(unsafe { bytes_of(o) });
}

#[unsafe(no_mangle)]
pub extern "C" fn cirka_flush() {
    flush();
}

/// Reads from stdin into `out` through the buffer shared with
/// `cirka_read_byte`: the number of bytes (0 at the end of input), or -1
/// with `errno` set.
pub fn stdin_read(out: &mut [u8]) -> isize {
    let _g = STDIN_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDIN.get() };
    let rest = b.rest();
    if !rest.is_empty() {
        let n = rest.len().min(out.len());
        out[..n].copy_from_slice(&rest[..n]);
        b.pos += n;
        return n as isize;
    }
    if b.eof {
        return 0;
    }
    flush();
    // SAFETY: valid buffer.
    let n = unsafe { sys::read(0, out.as_mut_ptr() as *mut c_void, out.len()) };
    if n == 0 {
        b.eof = true;
    }
    n
}

/// The next byte of stdin without consuming it; -1 at end of input.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_peek_byte() -> i64 {
    let _g = STDIN_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDIN.get() };
    if b.pos == b.len && !more(b) {
        return -1;
    }
    i64::from(b.rest()[0])
}

/// Reads one byte from stdin; -1 at end of input.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_read_byte() -> i64 {
    let _g = STDIN_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDIN.get() };
    if b.pos == b.len && !more(b) {
        return -1;
    }
    // SAFETY: `pos < len`, a byte that was read.
    let c = unsafe { *b.data.add(b.pos) };
    b.pos += 1;
    i64::from(c)
}

/// Reads more of stdin after the unread bytes, which move to the front of
/// the buffer; it grows when they fill it. False at the end of the input,
/// which a failure ends as well.
fn more(b: &mut InBuf) -> bool {
    if b.eof {
        return false;
    }
    // SAFETY: the buffer has `cap` bytes (it is null when `cap` is 0), and
    // `pos..len` of them are unread; realloc keeps them.
    unsafe {
        if b.pos > 0 {
            core::ptr::copy(b.data.add(b.pos), b.data, b.len - b.pos);
            b.len -= b.pos;
            b.pos = 0;
        }
        if b.len == b.cap {
            let cap = if b.cap == 0 { BUF } else { b.cap * 2 };
            let p = sys::realloc(b.data as *mut c_void, cap) as *mut u8;
            if p.is_null() {
                fatal(b"out of memory", 251);
            }
            b.data = p;
            b.cap = cap;
        }
        flush();
        loop {
            let n = sys::read(0, b.data.add(b.len) as *mut c_void, b.cap - b.len);
            if n > 0 {
                b.len += n as usize;
                return true;
            }
            if n < 0 && crate::tls::errno() == EINTR {
                continue;
            }
            b.eof = true;
            return false;
        }
    }
}

/// The next character of stdin for the Haskell handles (BUG-0061): its
/// code point, -1 at the end of the input, or `-1 - b` before a malformed
/// UTF-8 sequence (Unicode's table 3-7, also one that the end of the input
/// cuts) whose first byte is `b`. The sequence stays unread, as GHC's
/// handles leave it, so that the next read fails too.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_read_char() -> i64 {
    let _g = STDIN_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDIN.get() };
    loop {
        let rest = b.rest();
        let Some(&c) = rest.first() else {
            if more(b) {
                continue;
            }
            return -1;
        };
        match utf8::first(rest) {
            Seq::Char(ch, k) => {
                b.pos += k;
                return i64::from(ch);
            }
            Seq::Short(_) if more(b) => {}
            _ => return -1 - i64::from(c),
        }
    }
}

/// The next line of stdin for the Haskell handles (BUG-0061): its bytes
/// with the newline (the last line may lack it), which are well-formed
/// UTF-8; empty at the end of the input. Before a malformed sequence it is
/// one byte, the first of the sequence (which no line is), and nothing is
/// read: GHC's `hGetLine` leaves the characters it decoded before the
/// sequence in its buffer.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_read_text_line() -> Obj {
    let _g = STDIN_LOCK.lock_if_mt();
    // SAFETY: one thread, or the lock is held.
    let b = unsafe { STDIN.get() };
    // The bytes of the line checked so far.
    let mut i = 0;
    loop {
        let rest = b.rest();
        while i < rest.len() {
            let c = rest[i];
            if c < 0x80 {
                i += 1;
                if c == b'\n' {
                    return take(b, i);
                }
                continue;
            }
            match utf8::first(&rest[i..]) {
                Seq::Char(_, k) => i += k,
                Seq::Short(_) => break,
                Seq::Bad(_) => return bytes(&rest[i..=i]),
            }
        }
        // The line goes on, or a sequence at `i` lacks bytes.
        let cut = i < rest.len();
        if !more(b) {
            let rest = b.rest();
            if cut {
                return bytes(&rest[i..=i]);
            }
            let n = rest.len();
            return take(b, n);
        }
    }
}

/// The next `n` unread bytes of stdin, read.
fn take(b: &mut InBuf, n: usize) -> Obj {
    let o = bytes(&b.rest()[..n]);
    b.pos += n;
    o
}

/// A BYTES object of a copy of `s`.
fn bytes(s: &[u8]) -> Obj {
    // SAFETY: a valid slice.
    unsafe { crate::cirka_bytes_from(s.as_ptr(), s.len()) }
}

/// The UTF-8 sequence at `i` of the first `n` bytes of `s`, for the
/// decoders of prims.core (BUG-0061): `code point << 3 | length` when it
/// is well-formed (Unicode's table 3-7), else -1.
///
/// # Safety
/// `s` must be a live BYTES object (borrowed).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_utf8_decode(s: Obj, i: i64, n: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    let b = unsafe { bytes_of(s) };
    let n = (n.max(0) as usize).min(b.len());
    let i = i.max(0) as usize;
    if i >= n {
        return -1;
    }
    match utf8::first(&b[i..n]) {
        Seq::Char(c, k) => (i64::from(c) << 3) | k as i64,
        _ => -1,
    }
}

// Unix only (pipes and `dup2` of the C library): the Windows test build
// leaves them out (FEAT-0054).
#[cfg(all(test, unix))]
mod tests {
    use super::{
        F64_FMT_BYTES, STD_MODE, STDIN, UNSET, bytes_of, cirka_bytes_of_word, cirka_peek_byte,
        cirka_put_char, cirka_put_commit, cirka_put_word, cirka_read_char, cirka_read_text_line,
        cirka_set_std_mode, cirka_std_mode, cirka_std_put_char, cirka_std_put_message,
        cirka_utf8_decode, format_f64_into, stdin_read,
    };
    use crate::object::cirka_drop;

    /// BUG-0220: every `f64` fits the buffer and prints like `format!`.
    #[test]
    fn f64_format_matches_display_at_the_extremes() {
        for x in [
            f64::MAX,
            -f64::MAX,
            f64::MIN_POSITIVE,
            5e-324,
            -5e-324,
            1.0e308,
            -1.0e-300,
            200f64.exp(),
            (-200f64).exp(),
            1.5,
            0.0,
        ] {
            let mut buf = [0u8; F64_FMT_BYTES];
            let n = format_f64_into(x, &mut buf);
            assert_eq!(std::str::from_utf8(&buf[..n]).unwrap(), format!("{x}"));
        }
        let mut buf = [0u8; F64_FMT_BYTES];
        assert_eq!(format_f64_into(-5e-324, &mut buf), 327);
        assert_eq!(format_f64_into(-f64::MAX, &mut buf), 310);
    }

    unsafe extern "C" {
        fn dup(fd: i32) -> i32;
        fn dup2(old: i32, new: i32) -> i32;
    }

    /// Runs `f` with stdin from a pipe that a thread fills with `chunks`
    /// one at a time (so a read can end inside a character) and closes,
    /// starting from an empty buffer as a program does. `f` reads all of it.
    fn with_stdin(chunks: &[&[u8]], f: impl FnOnce()) {
        use std::io::Write;
        use std::os::fd::AsRawFd;
        let _g = crate::test_lock();
        let (r, mut w) = std::io::pipe().unwrap();
        let chunks: Vec<Vec<u8>> = chunks.iter().map(|c| c.to_vec()).collect();
        let writer = std::thread::spawn(move || {
            for c in chunks {
                w.write_all(&c).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        });
        let reset = || {
            // SAFETY: the test lock is held, and no other thread reads.
            let b = unsafe { STDIN.get() };
            (b.pos, b.len, b.eof) = (0, 0, false);
        };
        // SAFETY: descriptors of this process; stdin is put back after.
        let saved = unsafe { dup(0) };
        assert!(saved >= 0 && unsafe { dup2(r.as_raw_fd(), 0) } == 0);
        drop(r);
        reset();
        f();
        writer.join().unwrap();
        // SAFETY: as above.
        unsafe {
            dup2(saved, 0);
            crate::sys::close(saved);
        }
        reset();
    }

    fn line() -> Vec<u8> {
        let o = cirka_read_text_line();
        // SAFETY: a bytes object that the runtime made.
        unsafe {
            let v = bytes_of(o).to_vec();
            cirka_drop(o);
            v
        }
    }

    fn chars(n: usize) -> Vec<i64> {
        (0..n).map(|_| cirka_read_char()).collect()
    }

    /// Characters that the reads cut, and a malformed sequence, which
    /// stays unread: the bytes are still there (BUG-0061).
    #[test]
    fn stdin_characters() {
        with_stdin(&[b"a\xC3", b"\xA9\xE3\x81", b"\x82\n"], || {
            assert_eq!(chars(5), [0x61, 0xE9, 0x3042, 10, -1]);
        });
        with_stdin(&[b"x\xFFy\xF0\x9F"], || {
            assert_eq!(chars(3), [0x78, -1 - 0xFF, -1 - 0xFF]);
            assert_eq!(cirka_peek_byte(), 0xFF);
            let mut b = [0u8; 1];
            assert_eq!(stdin_read(&mut b), 1);
            // A sequence that the end of the input cuts is malformed.
            assert_eq!(chars(3), [0x79, -1 - 0xF0, -1 - 0xF0]);
            let mut b = [0u8; 8];
            assert_eq!(stdin_read(&mut b), 2);
            assert_eq!(chars(1), [-1]);
        });
    }

    /// Lines, also ones that the reads cut, end with their newline or the
    /// end of the input. At a malformed sequence nothing of the line is
    /// read, also after a prefix longer than the buffer, which grows to
    /// keep the line (BUG-0061).
    #[test]
    fn stdin_lines() {
        with_stdin(&[b"ab", b"c\nd\xE3", b"\x81\x82\n", b"e\xC3"], || {
            assert_eq!(line(), b"abc\n");
            assert_eq!(line(), "d\u{3042}\n".as_bytes());
            assert_eq!(line(), b"\xC3");
            assert_eq!(chars(2), [0x65, -1 - 0xC3]);
            let mut b = [0u8; 8];
            assert_eq!(stdin_read(&mut b), 1);
            assert_eq!(line(), b"");
        });
        with_stdin(&[b"ok\nbad \xE3A line\n"], || {
            assert_eq!(line(), b"ok\n");
            assert_eq!(line(), b"\xE3");
            assert_eq!(line(), b"\xE3");
            assert_eq!(chars(1), [0x62]);
            let mut b = [0u8; 64];
            assert_eq!(stdin_read(&mut b), 11);
        });
        let long = vec![b'a'; 200_000];
        let bad = [vec![b'b'; 100_000], b"\xFF\n".to_vec()].concat();
        let pieces: Vec<&[u8]> = long.chunks(30_000).chain([&b"\nz"[..]]).collect();
        with_stdin(&pieces, || {
            assert_eq!(line(), [&long[..], b"\n"].concat());
            assert_eq!(line(), b"z");
            assert_eq!(line(), b"");
        });
        with_stdin(&bad.chunks(30_000).collect::<Vec<_>>(), || {
            assert_eq!(line(), b"\xFF");
            let mut all = Vec::new();
            let mut b = [0u8; 4096];
            loop {
                let n = stdin_read(&mut b);
                if n <= 0 {
                    break;
                }
                all.extend_from_slice(&b[..n as usize]);
            }
            assert_eq!(all, bad);
        });
    }

    /// The decoders' test of a sequence (Unicode's table 3-7).
    #[test]
    fn utf8_decode() {
        let s = "a\u{E9}\u{1F600}".as_bytes();
        // SAFETY: a valid slice; the object is dropped.
        unsafe {
            let o = crate::cirka_bytes_from(s.as_ptr(), s.len());
            assert_eq!(cirka_utf8_decode(o, 0, 7), (0x61 << 3) | 1);
            assert_eq!(cirka_utf8_decode(o, 1, 7), (0xE9 << 3) | 2);
            assert_eq!(cirka_utf8_decode(o, 3, 7), (0x1F600 << 3) | 4);
            assert_eq!(cirka_utf8_decode(o, 2, 7), -1);
            assert_eq!(cirka_utf8_decode(o, 3, 6), -1);
            assert_eq!(cirka_utf8_decode(o, 7, 99), -1);
            cirka_drop(o);
            let b = b"\xC0\x80\xED\xA0\x80";
            let o = crate::cirka_bytes_from(b.as_ptr(), b.len());
            assert_eq!(cirka_utf8_decode(o, 0, 5), -1);
            assert_eq!(cirka_utf8_decode(o, 2, 5), -1);
            cirka_drop(o);
        }
    }

    /// What a test wrote to the pipe `w`, after closing it.
    fn drain(r: std::io::PipeReader, w: std::io::PipeWriter) -> Vec<u8> {
        use std::io::Read;
        drop(w);
        let mut r = r;
        let mut all = Vec::new();
        r.read_to_end(&mut all).unwrap();
        all
    }

    /// A commit writes the staged bytes to the descriptor; when a surrogate
    /// may be staged, the bytes before the first one, and its code + 1 is
    /// the result (BUG-0062). A failed write gives `-errno`.
    #[test]
    fn commits_stop_at_a_surrogate() {
        use std::os::fd::AsRawFd;
        let (r, w) = std::io::pipe().unwrap();
        let fd = i64::from(w.as_raw_fd());
        let staged = [&b"ab"[..], &[0xED, 0xA0, 0x80], b"cd\xED\xBF\xBFe"].concat();
        // SAFETY: valid slices; the objects are dropped.
        unsafe {
            let o = crate::cirka_bytes_from(staged.as_ptr(), staged.len());
            assert_eq!(cirka_put_commit(fd, o, staged.len() as i64, 4), 0xD800 + 1);
            // Without the check, or of fewer bytes, all of them are written.
            assert_eq!(cirka_put_commit(fd, o, 2, 4), 0);
            assert_eq!(cirka_put_commit(fd, o, 5, 0), 0);
            cirka_drop(o);
            let t = "x\u{3042}\u{1F600}\n".as_bytes();
            let o = crate::cirka_bytes_from(t.as_ptr(), t.len());
            assert_eq!(cirka_put_commit(fd, o, t.len() as i64, 5), 0);
            assert_eq!(cirka_put_commit(1 << 20, o, 1, 0), -9);
            cirka_drop(o);
        }
        let want = [
            &b"ab"[..],
            b"ab",
            b"ab\xED\xA0\x80",
            "x\u{3042}\u{1F600}\n".as_bytes(),
        ]
        .concat();
        assert_eq!(drain(r, w), want);
    }

    /// The ASCII start of a short string is staged in a word: its commit
    /// writes the `k` low bytes, and a string that outgrows the word moves
    /// them to the start of a byte string.
    #[test]
    fn words_of_short_strings() {
        use std::os::fd::AsRawFd;
        let (r, w) = std::io::pipe().unwrap();
        let fd = i64::from(w.as_raw_fd());
        let word = i64::from_le_bytes(*b"abcdefgh");
        assert_eq!(cirka_put_word(fd, word, 3, 0), 0);
        assert_eq!(cirka_put_word(fd, word, 0, 0), 0);
        assert_eq!(cirka_put_word(fd, word, 8, 1), 0);
        assert_eq!(cirka_put_word(1 << 20, word, 1, 0), -9);
        assert_eq!(drain(r, w), b"abcabcdefgh");
        let o = cirka_bytes_of_word(i64::from_le_bytes(*b"xy\0\0\0\0\0\0"), 3);
        // SAFETY: a live BYTES object, dropped once.
        unsafe {
            assert_eq!(bytes_of(o), b"xy\0\0\0\0\0\0");
            cirka_drop(o);
        }
        let o = cirka_bytes_of_word(word, 120);
        // SAFETY: as above.
        unsafe {
            assert_eq!(bytes_of(o).len(), 120);
            assert_eq!(&bytes_of(o)[..9], b"abcdefgh\0");
            cirka_drop(o);
        }
    }

    /// The message of a character that a standard handle cannot encode, as
    /// GHC's error (BUG-0062).
    #[test]
    fn messages_of_failed_standard_output() {
        for (fd, mode, r, want) in [
            (
                1,
                2,
                0xDFFF + 1,
                &b"<stdout>: commitBuffer: invalid argument (cannot encode character '\\57343')"[..],
            ),
            (
                2,
                0,
                0xD800 + 1,
                b"<stderr>: hPutChar: invalid argument (cannot encode character '\\55296')",
            ),
            (
                1,
                1,
                1,
                b"<stdout>: commitBuffer: invalid argument (cannot encode character '\\0')",
            ),
        ] {
            let o = cirka_std_put_message(fd, mode, r);
            // SAFETY: a live BYTES object, dropped once.
            unsafe {
                assert_eq!(bytes_of(o), want);
                cirka_drop(o);
            }
        }
    }

    /// `hPutChar` writes a character as UTF-8, and refuses a surrogate (and
    /// what is not a character) with its code + 1 (BUG-0062).
    #[test]
    fn put_char_refuses_surrogates() {
        use std::os::fd::AsRawFd;
        let (r, w) = std::io::pipe().unwrap();
        let fd = i64::from(w.as_raw_fd());
        assert_eq!(cirka_put_char(fd, 2, 0x61), 0);
        assert_eq!(cirka_put_char(fd, 0, 0xD800), 0xD801);
        assert_eq!(cirka_put_char(fd, 1, 0xDFFF), 0xE000);
        assert_eq!(cirka_put_char(fd, 0, 0x110000), 0x110001);
        assert_eq!(cirka_put_char(fd, 1, 0x3042), 0);
        assert_eq!(cirka_put_char(fd, 2, 10), 0);
        assert_eq!(cirka_put_char(1 << 20, 2, 0x61), -9);
        assert_eq!(drain(r, w), "a\u{3042}\n".as_bytes());
    }

    /// The buffering modes of the standard descriptors: GHC's defaults
    /// until they are set (stderr none; stdin and stdout a line buffer for
    /// a terminal, else a block buffer), without changing `errno`.
    #[test]
    fn standard_buffering_modes() {
        let _g = crate::test_lock();
        let reset = || {
            for m in &STD_MODE {
                m.store(UNSET, core::sync::atomic::Ordering::Relaxed);
            }
        };
        reset();
        crate::tls::set_errno(42);
        assert!(matches!(cirka_std_mode(0), 1 | 2));
        assert!(matches!(cirka_std_mode(1), 1 | 2));
        assert_eq!(cirka_std_mode(2), 0);
        assert_eq!(crate::tls::errno(), 42);
        cirka_set_std_mode(1, -4);
        cirka_set_std_mode(2, 1);
        cirka_set_std_mode(7, 0);
        assert_eq!(
            (cirka_std_mode(1), cirka_std_mode(2), cirka_std_mode(7)),
            (-4, 1, 2)
        );
        // `hPutChar` of a standard descriptor refuses a surrogate as
        // `cirka_put_char` does.
        assert_eq!(cirka_std_put_char(2, 0xD800), 0xD801);
        reset();
    }
}
