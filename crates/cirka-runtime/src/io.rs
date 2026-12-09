//! Buffered standard I/O used by generated code (05-runtime.md §5).

use crate::Global;
use crate::object::{Obj, word};
use crate::sync::Mutex;
use crate::sys;
use crate::utf8::{self, Seq};
use core::ffi::c_void;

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

#[unsafe(no_mangle)]
pub extern "C" fn cirka_write_i64(n: i64) {
    let mut buf = [0u8; 20];
    if n < 0 {
        out(b"-");
    }
    out(fmt_u64(n.unsigned_abs(), &mut buf));
}

struct Fmt<'a> {
    buf: &'a mut [u8; 64],
    len: usize,
}

impl core::fmt::Write for Fmt<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.buf.len() - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Writes a double using the shortest representation that round-trips
/// (identical to the MIR interpreter's formatting).
#[unsafe(no_mangle)]
pub extern "C" fn cirka_write_f64(x: f64) {
    let mut buf = [0u8; 64];
    let mut f = Fmt {
        buf: &mut buf,
        len: 0,
    };
    let _ = core::fmt::write(&mut f, format_args!("{x}"));
    let n = f.len;
    out(&buf[..n]);
}

/// Formats a double like `cirka_write_f64` into a new BYTES object.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_f64_to_bytes(x: f64) -> Obj {
    let mut buf = [0u8; 64];
    let mut f = Fmt {
        buf: &mut buf,
        len: 0,
    };
    let _ = core::fmt::write(&mut f, format_args!("{x}"));
    let n = f.len;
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
    let mut buf = [0u8; 64];
    let mut f = Fmt {
        buf: &mut buf,
        len: 0,
    };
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
        let mut f = Fmt {
            buf: &mut [0u8; 64],
            len: 0,
        };
        let _ = core::fmt::write(&mut f, format_args!("{}", e - 1));
        let k = f.len;
        eb[..k].copy_from_slice(&f.buf[..k]);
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

#[cfg(test)]
mod tests {
    use super::{
        STDIN, bytes_of, cirka_peek_byte, cirka_read_char, cirka_read_text_line, cirka_utf8_decode,
        stdin_read,
    };
    use crate::object::cirka_drop;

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
}
