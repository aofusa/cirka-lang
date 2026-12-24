//! Positions of LSP and byte offsets of the compiler.
//!
//! A span of `cirka-diagnostics` is a range of byte offsets in the UTF-8
//! text. LSP counts a line from 0 and a character within it in UTF-16
//! code units (its default `positionEncoding`, the only one the server
//! offers): `あ` is 1 unit (3 bytes), `𝄞` is 2 units (4 bytes). The line
//! ends are those of LSP: `\n`, `\r\n` and a lone `\r`.
//!
//! The conversions never panic: an offset past the text, or inside a
//! character, is moved back to the start of that character; a position
//! past the end of its line is the end of the line (before its line end),
//! a line past the last one is the end of the text, and a character in
//! the middle of a surrogate pair is the start of the pair.

/// A position of LSP: a line and a character, both from 0, the character
/// in UTF-16 code units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

impl Position {
    pub fn new(line: u32, character: u32) -> Position {
        Position { line, character }
    }
}

/// A range of LSP: the end is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

/// The starts of the lines of a text, to convert between byte offsets and
/// positions.
#[derive(Clone, Debug)]
pub struct LineIndex {
    /// The byte offset of the start of each line; the first is 0.
    starts: Vec<usize>,
}

fn saturate(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl LineIndex {
    pub fn new(text: &str) -> LineIndex {
        let b = text.as_bytes();
        let mut starts = vec![0];
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\n' => starts.push(i + 1),
                b'\r' => {
                    if b.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                    starts.push(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
        LineIndex { starts }
    }

    /// The number of lines (a text that ends with a line end has an empty
    /// last line).
    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// The position of the byte offset `offset` in `text` (the text the
    /// index was made from).
    pub fn position(&self, text: &str, offset: usize) -> Position {
        let mut offset = offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let start = self.starts.get(line).copied().unwrap_or(0).min(offset);
        let character: usize = text
            .get(start..offset)
            .unwrap_or("")
            .chars()
            .map(char::len_utf16)
            .sum();
        Position::new(saturate(line), saturate(character))
    }

    /// The range of the byte offsets `start..end` in `text`.
    pub fn range(&self, text: &str, start: usize, end: usize) -> Range {
        let start = self.position(text, start);
        let end = self.position(text, end).max(start);
        Range { start, end }
    }

    /// The byte offset of the position `pos` in `text`.
    pub fn offset(&self, text: &str, pos: Position) -> usize {
        let Some(&start) = self.starts.get(pos.line as usize) else {
            return text.len();
        };
        let Some(rest) = text.get(start..) else {
            return text.len();
        };
        let want = pos.character as usize;
        let mut units = 0usize;
        for (i, c) in rest.char_indices() {
            if units >= want || c == '\n' || c == '\r' {
                return start + i;
            }
            units += c.len_utf16();
            if units > want {
                // Inside a surrogate pair: the start of the character.
                return start + i;
            }
        }
        text.len()
    }
}

/// The path of a `file:` URI (`file:///a/b%20c.cirka` is `/a/b c.cirka`);
/// `None` for another scheme, a host other than `localhost`, or a path
/// that is not valid percent-encoded UTF-8.
pub fn uri_to_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = if rest.starts_with('/') {
        rest
    } else {
        rest.strip_prefix("localhost")?
    };
    if !path.starts_with('/') {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok().map(std::path::PathBuf::from)
}

/// The `file:` URI of the absolute path `path`: every byte but the
/// unreserved characters of RFC 3986 and `/` is percent-encoded.
pub fn path_to_uri(path: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(line: u32, character: u32) -> Position {
        Position::new(line, character)
    }

    /// `a`: 1 byte, 1 unit; `é`: 2 bytes, 1 unit; `あ`: 3 bytes, 1 unit;
    /// `𝄞`: 4 bytes, 2 units.
    #[test]
    fn counts_utf16_units_not_bytes_or_scalars() {
        let text = "aéあ𝄞x\nあ𝄞y";
        let ix = LineIndex::new(text);
        let at = |s: &str| text.find(s).unwrap();
        assert_eq!(ix.position(text, 0), pos(0, 0));
        assert_eq!(ix.position(text, at("é")), pos(0, 1));
        assert_eq!(ix.position(text, at("あ")), pos(0, 2));
        assert_eq!(ix.position(text, at("𝄞")), pos(0, 3));
        assert_eq!(ix.position(text, at("x")), pos(0, 5));
        assert_eq!(ix.position(text, at("\n")), pos(0, 6));
        assert_eq!(ix.position(text, at("y")), pos(1, 3));
        assert_eq!(ix.position(text, text.len()), pos(1, 4));
        // And back.
        for s in ["a", "é", "あ", "𝄞", "x", "\n", "y"] {
            assert_eq!(ix.offset(text, ix.position(text, at(s))), at(s), "{s}");
        }
        assert_eq!(ix.offset(text, pos(1, 4)), text.len());
    }

    #[test]
    fn every_boundary_round_trips() {
        let text = "\u{1F600}a\r\nb\u{FEFF}c\rd\u{10FFFF}\n\nあ";
        let ix = LineIndex::new(text);
        for (i, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let p = ix.position(text, i);
            let back = ix.offset(text, p);
            // The `\n` of a `\r\n` is in the line it ends; its offset maps
            // to the end of that line, before the `\r`.
            if text.as_bytes().get(i) == Some(&b'\n') && i > 0 && text.as_bytes()[i - 1] == b'\r' {
                assert_eq!(back, i - 1, "{i}");
            } else {
                assert_eq!(back, i, "{i} {p:?}");
            }
        }
    }

    #[test]
    fn every_line_end_of_lsp_starts_a_line() {
        let text = "a\nb\r\nc\rd";
        let ix = LineIndex::new(text);
        assert_eq!(ix.line_count(), 4);
        assert_eq!(ix.position(text, text.find('b').unwrap()), pos(1, 0));
        assert_eq!(ix.position(text, text.find('c').unwrap()), pos(2, 0));
        assert_eq!(ix.position(text, text.find('d').unwrap()), pos(3, 0));
        assert_eq!(ix.offset(text, pos(2, 0)), text.find('c').unwrap());
        // Past the end of a line: the end of that line, before `\r\n`.
        assert_eq!(ix.offset(text, pos(1, 99)), text.find("\r\n").unwrap());
        assert_eq!(ix.offset(text, pos(2, 99)), text.find("\rd").unwrap());
        assert_eq!(LineIndex::new("x\n").line_count(), 2);
        assert_eq!(LineIndex::new("").line_count(), 1);
    }

    #[test]
    fn clamps_what_is_out_of_range() {
        let text = "a𝄞b";
        let ix = LineIndex::new(text);
        // Inside `𝄞` (bytes 1..5): its start.
        for i in 2..5 {
            assert_eq!(ix.position(text, i), pos(0, 1), "{i}");
        }
        assert_eq!(ix.position(text, 999), pos(0, 4));
        // Between the two units of `𝄞`: its start.
        assert_eq!(ix.offset(text, pos(0, 2)), 1);
        assert_eq!(ix.offset(text, pos(0, 3)), 5);
        assert_eq!(ix.offset(text, pos(0, 999)), text.len());
        assert_eq!(ix.offset(text, pos(7, 0)), text.len());
        assert_eq!(ix.offset("", pos(0, 5)), 0);
        assert_eq!(LineIndex::new("").position("", 3), pos(0, 0));
        assert_eq!(
            ix.range(text, 5, 1),
            Range {
                start: pos(0, 3),
                end: pos(0, 3)
            }
        );
        assert_eq!(
            ix.range(text, 1, 5),
            Range {
                start: pos(0, 1),
                end: pos(0, 3)
            }
        );
    }

    #[test]
    fn file_uris_and_paths() {
        let p = |u: &str| uri_to_path(u).map(|p| p.display().to_string());
        assert_eq!(p("file:///a/b.cirka").as_deref(), Some("/a/b.cirka"));
        assert_eq!(
            p("file:///a/b%20c%E3%81%82.cirka").as_deref(),
            Some("/a/b cあ.cirka")
        );
        assert_eq!(p("file://localhost/x").as_deref(), Some("/x"));
        assert_eq!(p("file:///c%3A/x?q#f").as_deref(), Some("/c:/x"));
        assert_eq!(p("file://host/x"), None);
        assert_eq!(p("untitled:Untitled-1"), None);
        assert_eq!(p("file:///a%2"), None);
        assert_eq!(p("file:///a%zz"), None);
        assert_eq!(p("file:///%ff"), None);
        assert_eq!(p("file://"), None);
        let path = "/home/u/a b/あ#1.cirka";
        let uri = path_to_uri(path);
        assert_eq!(uri, "file:///home/u/a%20b/%E3%81%82%231.cirka");
        assert_eq!(p(&uri).as_deref(), Some(path));
    }
}
