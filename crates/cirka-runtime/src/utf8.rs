//! UTF-8 for the text that the Haskell handles read (FEAT-0148). The
//! runtime's `cirka_fd_read_text` and the MIR interpreter, which includes
//! this file, read the rest of a sequence that a read cut, so that a chunk
//! of text ends with a whole character unless the input ends inside one
//! (or is malformed there, which the decoder reports). Well-formed
//! sequences are those of Unicode's table 3-7 (no overlong forms,
//! surrogates or code points over U+10FFFF).

/// The bytes that completing cut sequences may add to a chunk. A malformed
/// sequence can end in the start of another one, which the completion
/// cut again: it is completed too, within this room.
pub const ROOM: usize = 64;

/// The sequence that a slice of bytes starts with.
#[derive(Debug, PartialEq, Eq)]
pub enum Seq {
    /// A well-formed sequence: its code point and length.
    Char(u32, usize),
    /// The start of a well-formed sequence that lacks this many bytes.
    Short(usize),
    /// A malformed sequence: the length of its maximal subpart (at least
    /// 1), which a decoder replaces by one U+FFFD (Unicode §3.9).
    Bad(usize),
}

/// The sequence that `b` (not empty) starts with.
pub fn first(b: &[u8]) -> Seq {
    let b0 = b[0];
    // The continuation bytes, the range of the first of them, and the bits
    // of the leading byte.
    let (n, mut lo, mut hi, bits) = match b0 {
        0x00..=0x7F => return Seq::Char(u32::from(b0), 1),
        0xC2..=0xDF => (1, 0x80, 0xBF, b0 & 0x1F),
        0xE0 => (2, 0xA0, 0xBF, b0 & 0x0F),
        0xE1..=0xEC | 0xEE | 0xEF => (2, 0x80, 0xBF, b0 & 0x0F),
        0xED => (2, 0x80, 0x9F, b0 & 0x0F),
        0xF0 => (3, 0x90, 0xBF, b0 & 0x07),
        0xF1..=0xF3 => (3, 0x80, 0xBF, b0 & 0x07),
        0xF4 => (3, 0x80, 0x8F, b0 & 0x07),
        _ => return Seq::Bad(1),
    };
    let mut cp = u32::from(bits);
    for k in 1..=n {
        match b.get(k) {
            None => return Seq::Short(n + 1 - k),
            Some(&c) if (lo..=hi).contains(&c) => cp = cp << 6 | u32::from(c & 0x3F),
            Some(_) => return Seq::Bad(k),
        }
        (lo, hi) = (0x80, 0xBF);
    }
    Seq::Char(cp, n + 1)
}

/// The start of the well-formed sequence that `b` ends in the middle of
/// and the number of bytes it lacks, or `None` when `b` ends with a whole
/// character or with a malformed sequence.
pub fn cut(b: &[u8]) -> Option<(usize, usize)> {
    let n = b.len();
    // A sequence that lacks bytes started at most 3 bytes before the end; a
    // leading byte cannot be inside another sequence.
    (n.saturating_sub(3)..n).find_map(|i| match first(&b[i..]) {
        Seq::Short(lack) => Some((i, lack)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::{Seq, cut, first};

    #[test]
    fn well_formed_sequences() {
        assert_eq!(first(b"A"), Seq::Char(0x41, 1));
        assert_eq!(first("é".as_bytes()), Seq::Char(0xE9, 2));
        assert_eq!(first("あい".as_bytes()), Seq::Char(0x3042, 3));
        assert_eq!(first("😀".as_bytes()), Seq::Char(0x1F600, 4));
        assert_eq!(first("\u{10FFFF}".as_bytes()), Seq::Char(0x10FFFF, 4));
        assert_eq!(first("\u{D7FF}".as_bytes()), Seq::Char(0xD7FF, 3));
    }

    #[test]
    fn short_and_malformed_sequences() {
        assert_eq!(first(&[0xE3]), Seq::Short(2));
        assert_eq!(first(&[0xE3, 0x81]), Seq::Short(1));
        assert_eq!(first(&[0xF0, 0x9F, 0x98]), Seq::Short(1));
        assert_eq!(first(&[0x80, 0x80]), Seq::Bad(1));
        assert_eq!(first(&[0xC0, 0x80]), Seq::Bad(1));
        assert_eq!(first(&[0xE3, 0x41]), Seq::Bad(1));
        assert_eq!(first(&[0xE0, 0x80, 0x80]), Seq::Bad(1));
        // A surrogate and a code point over U+10FFFF.
        assert_eq!(first(&[0xED, 0xA0, 0x80]), Seq::Bad(1));
        assert_eq!(first(&[0xF4, 0x90, 0x80, 0x80]), Seq::Bad(1));
        assert_eq!(first(&[0xF0, 0x9F, 0x41]), Seq::Bad(2));
        assert_eq!(first(&[0xF5]), Seq::Bad(1));
        assert_eq!(first(&[0xFF]), Seq::Bad(1));
    }

    #[test]
    fn whole_characters_are_not_cut() {
        assert_eq!(cut(b""), None);
        assert_eq!(cut(b"abc"), None);
        assert_eq!(cut("aあ".as_bytes()), None);
        assert_eq!(cut("😀".as_bytes()), None);
        // A malformed end is left to the decoder.
        assert_eq!(cut(&[0x61, 0x80, 0x80]), None);
        assert_eq!(cut(&[0x61, 0xC0]), None);
        assert_eq!(cut(&[0x61, 0xF5]), None);
        assert_eq!(cut(&[0xE3, 0x41]), None);
    }

    #[test]
    fn cut_sequences_lack_their_last_bytes() {
        let a = "aあ".as_bytes();
        assert_eq!(cut(&a[..2]), Some((1, 2)));
        assert_eq!(cut(&a[..3]), Some((1, 1)));
        let e = "x😀".as_bytes();
        assert_eq!(cut(&e[..2]), Some((1, 3)));
        assert_eq!(cut(&e[..4]), Some((1, 1)));
        assert_eq!(cut(&[0xC3]), Some((0, 1)));
        // A malformed sequence followed by the start of a well-formed one.
        assert_eq!(cut(&[0xE3, 0x41, 0xE3]), Some((2, 2)));
    }
}
