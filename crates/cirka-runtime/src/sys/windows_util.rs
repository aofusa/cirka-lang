//! The pure parts of the Windows layer (05-runtime.md §12, ADR-280): UTF-8
//! and UTF-16 conversion, the parser of the command line, and the clock
//! arithmetic.
//!
//! Compiled on every OS, so that the unit tests check them on Linux too;
//! only `windows.rs` uses them. Nothing here allocates: the callers give
//! the buffers.
//!
//! The rules at the boundary: text from the OS (UTF-16) that is not
//! well-formed (an unpaired surrogate) becomes U+FFFD; a path the program
//! gives the OS must be well-formed UTF-8 ([`utf8_to_utf16`] refuses it
//! otherwise, `EILSEQ`); bytes written to a console that are not
//! well-formed UTF-8 show as U+FFFD ([`utf8_to_utf16_lossy`]).

#![allow(dead_code)]

/// U+FFFD REPLACEMENT CHARACTER.
pub const REPLACEMENT: u32 = 0xFFFD;

/// What starts a UTF-8 byte string ([`next_utf8`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Utf8 {
    /// A scalar value and the length of its sequence.
    Char(u32, usize),
    /// Not well-formed: the length of the maximal subpart to replace with
    /// one U+FFFD (Unicode §3.9, as the standard library decodes).
    Invalid(usize),
    /// A well-formed start of a sequence that the string ends in.
    Incomplete,
}

/// Decodes the sequence at the start of `s` (not empty).
pub fn next_utf8(s: &[u8]) -> Utf8 {
    let b0 = s[0];
    if b0 < 0x80 {
        return Utf8::Char(u32::from(b0), 1);
    }
    let (len, init) = match b0 {
        0xC2..=0xDF => (2, u32::from(b0 & 0x1F)),
        0xE0..=0xEF => (3, u32::from(b0 & 0x0F)),
        0xF0..=0xF4 => (4, u32::from(b0 & 0x07)),
        _ => return Utf8::Invalid(1),
    };
    let mut c = init;
    for i in 1..len {
        let Some(&b) = s.get(i) else {
            return Utf8::Incomplete;
        };
        // The second byte also excludes overlong forms, surrogates and
        // values above U+10FFFF.
        let ok = match (i, b0) {
            (1, 0xE0) => (0xA0..=0xBF).contains(&b),
            (1, 0xED) => (0x80..=0x9F).contains(&b),
            (1, 0xF0) => (0x90..=0xBF).contains(&b),
            (1, 0xF4) => (0x80..=0x8F).contains(&b),
            _ => (0x80..=0xBF).contains(&b),
        };
        if !ok {
            return Utf8::Invalid(i);
        }
        c = (c << 6) | u32::from(b & 0x3F);
    }
    Utf8::Char(c, len)
}

/// Writes the scalar value `c` as UTF-16 at `dst[*at..]`: false, and
/// nothing written, when there is no room.
fn put16(c: u32, dst: &mut [u16], at: &mut usize) -> bool {
    if c >= 0x10000 {
        if *at + 2 > dst.len() {
            return false;
        }
        let v = c - 0x10000;
        dst[*at] = 0xD800 | (v >> 10) as u16;
        dst[*at + 1] = 0xDC00 | (v & 0x3FF) as u16;
        *at += 2;
    } else {
        if *at >= dst.len() {
            return false;
        }
        dst[*at] = c as u16;
        *at += 1;
    }
    true
}

/// `src` as UTF-16 in `dst`: the number of units written, or `None` when
/// `src` is not well-formed UTF-8 or `dst` is too small. A UTF-16 string
/// never has more units than its UTF-8 form has bytes.
pub fn utf8_to_utf16(src: &[u8], dst: &mut [u16]) -> Option<usize> {
    let (mut i, mut at) = (0, 0);
    while i < src.len() {
        match next_utf8(&src[i..]) {
            Utf8::Char(c, n) => {
                if !put16(c, dst, &mut at) {
                    return None;
                }
                i += n;
            }
            _ => return None,
        }
    }
    Some(at)
}

/// Converts as much of `src` as fits into `dst`, each sequence that is not
/// well-formed as one U+FFFD: the bytes consumed and the units written.
/// Unless `at_end`, an incomplete sequence at the end of `src` is left for
/// the next call (a write to a console split inside a character). With a
/// `dst` at least as long as `src`, all of `src` but such a tail is
/// consumed.
pub fn utf8_to_utf16_lossy(src: &[u8], dst: &mut [u16], at_end: bool) -> (usize, usize) {
    let (mut i, mut at) = (0, 0);
    while i < src.len() {
        let (c, n) = match next_utf8(&src[i..]) {
            Utf8::Char(c, n) => (c, n),
            Utf8::Invalid(n) => (REPLACEMENT, n),
            Utf8::Incomplete if at_end => (REPLACEMENT, src.len() - i),
            Utf8::Incomplete => break,
        };
        if !put16(c, dst, &mut at) {
            break;
        }
        i += n;
    }
    (i, at)
}

/// Decodes the UTF-16 character at the start of `s` (not empty): its
/// scalar value (U+FFFD for an unpaired surrogate) and its length.
pub fn next_utf16(s: &[u16]) -> (u32, usize) {
    let u = s[0];
    match u {
        0xD800..=0xDBFF => match s.get(1) {
            Some(&l @ 0xDC00..=0xDFFF) => {
                let c = 0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(l) - 0xDC00);
                (c, 2)
            }
            _ => (REPLACEMENT, 1),
        },
        0xDC00..=0xDFFF => (REPLACEMENT, 1),
        _ => (u32::from(u), 1),
    }
}

/// The length of the UTF-8 form of scalar value `c`.
fn utf8_width(c: u32) -> usize {
    match c {
        0..=0x7F => 1,
        0x80..=0x7FF => 2,
        0x800..=0xFFFF => 3,
        _ => 4,
    }
}

/// The length of the UTF-8 form of `src` ([`utf16_to_utf8`]): at most
/// three bytes for each unit.
pub fn utf8_len_of_utf16(src: &[u16]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i < src.len() {
        let (c, k) = next_utf16(&src[i..]);
        n += utf8_width(c);
        i += k;
    }
    n
}

/// `src` as UTF-8 in `dst`, each unpaired surrogate as U+FFFD: the bytes
/// written. It stops before a character that does not fit.
pub fn utf16_to_utf8(src: &[u16], dst: &mut [u8]) -> usize {
    let (mut i, mut at) = (0, 0);
    while i < src.len() {
        let (c, k) = next_utf16(&src[i..]);
        let w = utf8_width(c);
        if at + w > dst.len() {
            break;
        }
        match w {
            1 => dst[at] = c as u8,
            2 => {
                dst[at] = 0xC0 | (c >> 6) as u8;
                dst[at + 1] = 0x80 | (c & 0x3F) as u8;
            }
            3 => {
                dst[at] = 0xE0 | (c >> 12) as u8;
                dst[at + 1] = 0x80 | ((c >> 6) & 0x3F) as u8;
                dst[at + 2] = 0x80 | (c & 0x3F) as u8;
            }
            _ => {
                dst[at] = 0xF0 | (c >> 18) as u8;
                dst[at + 1] = 0x80 | ((c >> 12) & 0x3F) as u8;
                dst[at + 2] = 0x80 | ((c >> 6) & 0x3F) as u8;
                dst[at + 3] = 0x80 | (c & 0x3F) as u8;
            }
        }
        at += w;
        i += k;
    }
    at
}

/// What [`parse_command_line`] reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arg {
    /// A unit of the current argument.
    Unit(u16),
    /// The end of the current argument.
    End,
}

const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;
const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// Splits the command line `cmd` (`GetCommandLineW`, without its NUL) into
/// arguments by the rules of the Microsoft C runtime, as Rust's standard
/// library does (`CommandLineToArgvW`'s rules, without shell32):
///
/// - the program name ends at the next quote if it starts with one (no
///   escapes), else at the first character up to the space; a command line
///   that starts with white space has an empty program name;
/// - then arguments are separated by spaces and tabs outside quotes;
/// - `2n` backslashes before a quote are `n` backslashes, and the quote
///   starts or ends a quoted part; `2n + 1` are `n` and a literal quote;
///   backslashes not before a quote are literal;
/// - inside quotes, two quotes are one literal quote.
///
/// An empty command line has no argument at all.
pub fn parse_command_line(cmd: &[u16], mut emit: impl FnMut(Arg)) {
    let mut i = 0;
    // The program name.
    match cmd.first() {
        None => return,
        Some(&QUOTE) => {
            i = 1;
            while i < cmd.len() && cmd[i] != QUOTE {
                emit(Arg::Unit(cmd[i]));
                i += 1;
            }
            emit(Arg::End);
            if i >= cmd.len() {
                return;
            }
            i += 1;
        }
        Some(&w) if w <= SPACE => emit(Arg::End),
        Some(_) => {
            while i < cmd.len() && cmd[i] > SPACE {
                emit(Arg::Unit(cmd[i]));
                i += 1;
            }
            emit(Arg::End);
        }
    }
    while i < cmd.len() && (cmd[i] == SPACE || cmd[i] == TAB) {
        i += 1;
    }
    let mut in_quotes = false;
    let mut cur = false;
    while i < cmd.len() {
        let w = cmd[i];
        i += 1;
        match w {
            SPACE | TAB if !in_quotes => {
                emit(Arg::End);
                cur = false;
                while i < cmd.len() && (cmd[i] == SPACE || cmd[i] == TAB) {
                    i += 1;
                }
                continue;
            }
            BACKSLASH => {
                let mut n = 1;
                while i < cmd.len() && cmd[i] == BACKSLASH {
                    n += 1;
                    i += 1;
                }
                if i < cmd.len() && cmd[i] == QUOTE {
                    for _ in 0..n / 2 {
                        emit(Arg::Unit(BACKSLASH));
                    }
                    if n % 2 == 1 {
                        emit(Arg::Unit(QUOTE));
                        i += 1;
                    }
                } else {
                    for _ in 0..n {
                        emit(Arg::Unit(BACKSLASH));
                    }
                }
            }
            QUOTE if in_quotes => {
                if i < cmd.len() && cmd[i] == QUOTE {
                    emit(Arg::Unit(QUOTE));
                    i += 1;
                } else if i < cmd.len() {
                    in_quotes = false;
                } else {
                    // The end of the command line inside quotes: the
                    // argument counts even when empty.
                    break;
                }
            }
            QUOTE => in_quotes = true,
            _ => emit(Arg::Unit(w)),
        }
        cur = true;
    }
    if cur || in_quotes {
        emit(Arg::End);
    }
}

/// `FILETIME`'s count (100 ns since 1601-01-01) at the Unix epoch.
pub const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// A `FILETIME` count as seconds and nanoseconds since the Unix epoch
/// (`CLOCK_REALTIME`): the seconds round down, so the nanoseconds are in
/// 0 to 999 999 999 also before 1970.
pub fn filetime_to_unix(ft: u64) -> (i64, i64) {
    let d = i128::from(ft) - i128::from(FILETIME_UNIX_EPOCH);
    (
        d.div_euclid(10_000_000) as i64,
        (d.rem_euclid(10_000_000) * 100) as i64,
    )
}

/// A performance counter's `ticks` at `freq` ticks a second
/// (`QueryPerformanceCounter`, `QueryPerformanceFrequency`) as seconds and
/// nanoseconds, split so that no product overflows.
pub fn qpc_to_timespec(ticks: u64, freq: u64) -> (i64, i64) {
    let freq = freq.max(1);
    let sec = ticks / freq;
    let rem = ticks % freq;
    let nsec = u128::from(rem) * 1_000_000_000 / u128::from(freq);
    (sec as i64, nsec as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn to16(s: &[u8]) -> Option<Vec<u16>> {
        let mut d = vec![0u16; s.len()];
        utf8_to_utf16(s, &mut d).map(|n| d[..n].to_vec())
    }

    fn to8(s: &[u16]) -> Vec<u8> {
        let mut d = vec![0u8; 3 * s.len()];
        let n = utf16_to_utf8(s, &mut d);
        assert_eq!(n, utf8_len_of_utf16(s));
        d.truncate(n);
        d
    }

    #[test]
    fn utf8_to_utf16_strict() {
        for s in [
            "",
            "a",
            "héllo",
            "日本語",
            "😅🤦",
            "a\u{7f}\u{80}\u{7ff}\u{800}\u{ffff}\u{10000}\u{10ffff}",
        ] {
            assert_eq!(to16(s.as_bytes()), Some(w(s)), "{s}");
        }
        for bad in [
            &b"\xff"[..],
            b"\xc0\x80",         // overlong
            b"\xe0\x80\x80",     // overlong
            b"\xed\xa0\x80",     // a surrogate
            b"\xf4\x90\x80\x80", // above U+10FFFF
            b"a\xe2\x82",        // incomplete
            b"\x80",
        ] {
            assert_eq!(to16(bad), None, "{bad:?}");
        }
        // No room.
        let mut d = [0u16; 1];
        assert_eq!(utf8_to_utf16("😅".as_bytes(), &mut d), None);
    }

    #[test]
    fn utf8_to_utf16_with_replacements() {
        for s in [
            &b"a\xffb"[..],
            b"\xe2\x82z",
            b"\xf0\x9f\x98",
            b"\xed\xa0\x80x",
            b"\xc3",
        ] {
            let expect: Vec<u16> = String::from_utf8_lossy(s).encode_utf16().collect();
            let mut d = vec![0u16; s.len()];
            let (used, n) = utf8_to_utf16_lossy(s, &mut d, true);
            assert_eq!((used, &d[..n]), (s.len(), &expect[..]), "{s:?}");
        }
    }

    #[test]
    fn sequences_split_across_writes() {
        let text = "aé日😅z".as_bytes();
        for cut in 0..=text.len() {
            let mut out = Vec::new();
            let mut carry: Vec<u8> = Vec::new();
            for part in [&text[..cut], &text[cut..]] {
                let mut buf = carry.clone();
                buf.extend_from_slice(part);
                let mut d = vec![0u16; buf.len()];
                let (used, n) = utf8_to_utf16_lossy(&buf, &mut d, false);
                out.extend_from_slice(&d[..n]);
                carry = buf[used..].to_vec();
                assert!(carry.len() < 4);
            }
            assert!(carry.is_empty());
            assert_eq!(out, w("aé日😅z"), "cut at {cut}");
        }
    }

    #[test]
    fn utf16_to_utf8_with_replacements() {
        assert_eq!(to8(&w("héllo 😅")), "héllo 😅".as_bytes());
        // Unpaired surrogates, high and low, alone and at the end.
        assert_eq!(to8(&[0x61, 0xD800, 0x62]), "a\u{fffd}b".as_bytes());
        assert_eq!(to8(&[0xDC00, 0x61]), "\u{fffd}a".as_bytes());
        assert_eq!(to8(&[0x61, 0xD83D]), "a\u{fffd}".as_bytes());
        assert_eq!(to8(&[0xD83D, 0xD83D, 0xDE05]), "\u{fffd}😅".as_bytes());
        // It stops before a character that does not fit.
        let mut d = [0u8; 3];
        assert_eq!(utf16_to_utf8(&w("a😅"), &mut d), 1);
    }

    fn args(cmd: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = Vec::new();
        parse_command_line(&w(cmd), |a| match a {
            Arg::Unit(u) => cur.push(u),
            Arg::End => out.push(String::from_utf16(&core::mem::take(&mut cur)).unwrap()),
        });
        assert!(cur.is_empty());
        out
    }

    #[test]
    fn command_line_official_examples() {
        // Microsoft's "Parsing C command-line arguments".
        assert_eq!(args(r#"EXE "abc" d e"#), ["EXE", "abc", "d", "e"]);
        assert_eq!(
            args(r#"EXE a\\\b d"e f"g h"#),
            ["EXE", r"a\\\b", "de fg", "h"]
        );
        assert_eq!(args(r#"EXE a\\\"b c d"#), ["EXE", r#"a\"b"#, "c", "d"]);
        assert_eq!(args(r#"EXE a\\\\"b c" d e"#), ["EXE", r"a\\b c", "d", "e"]);
        assert_eq!(args(r#"EXE a"b"" c d"#), ["EXE", r#"ab" c d"#]);
    }

    #[test]
    fn command_line_words_and_white_space() {
        assert_eq!(args("EXE one_word"), ["EXE", "one_word"]);
        assert_eq!(args("EXE 😅🤦"), ["EXE", "😅🤦"]);
        assert_eq!(args(" test"), ["", "test"]);
        assert_eq!(args("  test  test2"), ["", "test", "test2"]);
        assert_eq!(args("test test2 "), ["test", "test2"]);
        assert_eq!(args("test\t\ttest2"), ["test", "test2"]);
        assert_eq!(args("test "), ["test"]);
        assert_eq!(args("EXE"), ["EXE"]);
        assert_eq!(args(""), Vec::<String>::new());
    }

    #[test]
    fn command_line_quotes() {
        assert_eq!(args(r#"EXE "" """#), ["EXE", "", ""]);
        assert_eq!(args(r#"EXE "" """"#), ["EXE", "", "\""]);
        assert_eq!(args(r#"EXE "a"""#), ["EXE", "a\""]);
        assert_eq!(args(r#"EXE "a"" a"#), ["EXE", "a\" a"]);
        assert_eq!(
            args(r#"EXE "this is """all""" in the same argument""#),
            ["EXE", r#"this is "all" in the same argument"#]
        );
        assert_eq!(args(r#"EXE """#), ["EXE", ""]);
        assert_eq!(args(r#"EXE a\b\\c"#), ["EXE", r"a\b\\c"]);
        assert_eq!(args(r#"EXE a\\"#), ["EXE", r"a\\"]);
        // No escapes in the program name.
        assert_eq!(args(r#""EXE" check"#), ["EXE", "check"]);
        assert_eq!(args(r#""EXE check""#), ["EXE check"]);
        assert_eq!(args(r#""C:\dir\EXE" a"#), [r"C:\dir\EXE", "a"]);
        assert_eq!(args(r#""EXE"#), ["EXE"]);
    }

    #[test]
    fn filetime_arithmetic() {
        assert_eq!(filetime_to_unix(FILETIME_UNIX_EPOCH), (0, 0));
        assert_eq!(filetime_to_unix(FILETIME_UNIX_EPOCH + 15), (0, 1500));
        assert_eq!(
            filetime_to_unix(FILETIME_UNIX_EPOCH + 10_000_000 * 86_400 + 1),
            (86_400, 100)
        );
        // Before 1970: the seconds round down.
        assert_eq!(filetime_to_unix(FILETIME_UNIX_EPOCH - 1), (-1, 999_999_900));
        assert_eq!(filetime_to_unix(0), (-11_644_473_600, 0));
        // 2026-01-01T00:00:00Z.
        assert_eq!(
            filetime_to_unix(FILETIME_UNIX_EPOCH + 1_767_225_600 * 10_000_000),
            (1_767_225_600, 0)
        );
    }

    #[test]
    fn qpc_arithmetic() {
        assert_eq!(qpc_to_timespec(0, 10_000_000), (0, 0));
        assert_eq!(qpc_to_timespec(10_000_001, 10_000_000), (1, 100));
        assert_eq!(qpc_to_timespec(3, 3), (1, 0));
        assert_eq!(qpc_to_timespec(1, 3), (0, 333_333_333));
        // No overflow near the top of the counter.
        let f = 3_000_000_000;
        assert_eq!(
            qpc_to_timespec(u64::MAX, f),
            (
                (u64::MAX / f) as i64,
                ((u64::MAX % f) as u128 * 1_000_000_000 / f as u128) as i64
            )
        );
        // A zero frequency (never given) does not divide by zero.
        assert_eq!(qpc_to_timespec(5, 0), (5, 0));
    }
}
