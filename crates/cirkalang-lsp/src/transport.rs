//! The base protocol of LSP: each message is a header (`Content-Length:
//! N`, other fields ignored, each line ended by `\r\n`) and an empty line,
//! then `N` bytes of content (a JSON-RPC message).
//!
//! Reading never panics and never reads without limit: a header line is at
//! most [`MAX_HEADER_LINE`] bytes, the content at most
//! [`MAX_CONTENT_LENGTH`] (a longer one is skipped and reported).

use std::io::{self, BufRead, Read, Write};

/// The longest content the server reads.
pub const MAX_CONTENT_LENGTH: usize = crate::json::MAX_SIZE;

/// The longest header line the server reads.
pub const MAX_HEADER_LINE: usize = 8 * 1024;

/// What [`read_frame`] read.
#[derive(Debug, PartialEq, Eq)]
pub enum Frame {
    /// The content of one message.
    Message(Vec<u8>),
    /// A header the server cannot use (why): no `Content-Length`, or a
    /// content too long (skipped).
    Invalid(String),
    /// The end of the input, also in the middle of a message.
    Eof,
}

/// One line of the header, without its `\r\n` (or `\n`).
enum Line {
    Text(Vec<u8>),
    TooLong,
    Eof,
}

fn read_line(r: &mut impl BufRead) -> io::Result<Line> {
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let (found, used) = {
            let buf = r.fill_buf()?;
            if buf.is_empty() {
                return Ok(Line::Eof);
            }
            let (found, used) = match buf.iter().position(|&b| b == b'\n') {
                Some(i) => (true, i + 1),
                None => (false, buf.len()),
            };
            // The line with its `\r\n`.
            if !too_long && line.len() + used <= MAX_HEADER_LINE + 2 {
                line.extend_from_slice(&buf[..used]);
            } else {
                too_long = true;
                line.clear();
            }
            (found, used)
        };
        r.consume(used);
        if found {
            break;
        }
    }
    if too_long {
        return Ok(Line::TooLong);
    }
    line.pop();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Line::Text(line))
}

/// The name of the length field, in lower case.
const CONTENT_LENGTH: &[u8] = b"content-length";

/// Whether `b` may be in the name of a header field (a `token` of
/// RFC 7230).
fn is_token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// The value of the `Content-Length` field in `line`, in any case, with
/// blanks allowed before its colon. A line that starts with a field name
/// (`token OWS :`) is that one field, so a name in its value does not
/// count. Otherwise the last name where a field name can start counts: at
/// the start of the line or after a character that cannot be in a name
/// (the end of the content of a message that ran into this line), so
/// `X-Content-Length` is another field.
fn content_length(line: &[u8]) -> Option<&[u8]> {
    let lower = line.to_ascii_lowercase();
    let name = line.iter().take_while(|&&b| is_token(b)).count();
    let blanks = line[name..]
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    if name > 0 && line.get(name + blanks) == Some(&b':') {
        if name == CONTENT_LENGTH.len() && lower.starts_with(CONTENT_LENGTH) {
            return field_value(line, 0);
        }
        return None;
    }
    (0..line.len()).rev().find_map(|at| {
        if !lower[at..].starts_with(CONTENT_LENGTH) || (at > 0 && is_token(line[at - 1])) {
            return None;
        }
        field_value(line, at)
    })
}

/// The value of a `Content-Length` name at `at` in `line`: what follows
/// its colon, with blanks allowed before the colon.
fn field_value(line: &[u8], at: usize) -> Option<&[u8]> {
    let rest = &line[at + CONTENT_LENGTH.len()..];
    let blanks = rest
        .iter()
        .take_while(|&&b| b == b' ' || b == b'\t')
        .count();
    rest[blanks..].strip_prefix(b":")
}

/// Reads the next message from `r`.
pub fn read_frame(r: &mut impl BufRead) -> io::Result<Frame> {
    let mut length: Option<usize> = None;
    let mut problem: Option<String> = None;
    let mut fields = 0usize;
    loop {
        let line = match read_line(r)? {
            Line::Eof => return Ok(Frame::Eof),
            Line::TooLong => {
                problem = Some("a header line is too long".to_string());
                fields += 1;
                continue;
            }
            Line::Text(l) => l,
        };
        if line.is_empty() {
            if fields == 0 {
                // Empty lines between messages are skipped.
                continue;
            }
            break;
        }
        fields += 1;
        // The last `Content-Length:` of the line, also after other bytes:
        // after a header without a usable length, the content of that
        // message runs into the next header line, and the next message is
        // still found.
        if let Some(value) = content_length(&line) {
            let value = String::from_utf8_lossy(value);
            let value = value.trim();
            match value.parse::<usize>() {
                Ok(n) => length = Some(n),
                Err(_) => {
                    length = None;
                    problem = Some(format!("invalid Content-Length `{value}`"));
                }
            }
            continue;
        }
        let field = std::str::from_utf8(&line)
            .ok()
            .and_then(|l| l.split_once(':'));
        if field.is_none() {
            problem = Some("a header line is not `Name: value`".to_string());
        }
    }
    let Some(len) = length else {
        return Ok(Frame::Invalid(
            problem.unwrap_or_else(|| "a header without Content-Length".to_string()),
        ));
    };
    if len > MAX_CONTENT_LENGTH {
        let skipped = io::copy(&mut r.by_ref().take(len as u64), &mut io::sink())?;
        if skipped < len as u64 {
            return Ok(Frame::Eof);
        }
        return Ok(Frame::Invalid(format!(
            "a message of {len} bytes is longer than the limit of {MAX_CONTENT_LENGTH} bytes"
        )));
    }
    let mut body = Vec::new();
    let got = r.by_ref().take(len as u64).read_to_end(&mut body)?;
    if got < len {
        return Ok(Frame::Eof);
    }
    Ok(Frame::Message(body))
}

/// Writes one message with its header, and flushes it.
pub fn write_frame(w: &mut impl Write, body: &str) -> io::Result<()> {
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(body.as_bytes())?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(input: &[u8]) -> Vec<Frame> {
        let mut r = io::BufReader::with_capacity(7, input);
        let mut out = Vec::new();
        loop {
            let f = read_frame(&mut r).unwrap();
            let end = f == Frame::Eof;
            out.push(f);
            if end {
                return out;
            }
        }
    }

    fn msg(s: &str) -> Frame {
        Frame::Message(s.as_bytes().to_vec())
    }

    #[test]
    fn reads_what_it_writes() {
        let mut out = Vec::new();
        write_frame(&mut out, "{\"a\":1}").unwrap();
        write_frame(&mut out, "\"あ\"").unwrap();
        assert_eq!(
            out,
            b"Content-Length: 7\r\n\r\n{\"a\":1}Content-Length: 5\r\n\r\n\"\xe3\x81\x82\""
        );
        assert_eq!(frames(&out), [msg("{\"a\":1}"), msg("\"あ\""), Frame::Eof]);
    }

    #[test]
    fn reads_other_fields_and_any_case() {
        let input = b"content-length:  2 \r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n[]\
                      Content-Length: 1\n\n1";
        assert_eq!(frames(input), [msg("[]"), msg("1"), Frame::Eof]);
    }

    #[test]
    fn a_header_without_a_length_is_invalid() {
        let input = b"Content-Type: x\r\n\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(
            frames(input),
            [
                Frame::Invalid("a header without Content-Length".into()),
                msg("{}"),
                Frame::Eof
            ]
        );
        let input = b"Content-Length: -1\r\n\r\nContent-Length: 1\r\n\r\n1";
        assert_eq!(
            frames(input),
            [
                Frame::Invalid("invalid Content-Length `-1`".into()),
                msg("1"),
                Frame::Eof
            ]
        );
        let input = b"no colon\r\n\r\n";
        assert_eq!(
            frames(input),
            [
                Frame::Invalid("a header line is not `Name: value`".into()),
                Frame::Eof
            ]
        );
        let input = b"X: \xff\xfe\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(frames(input), [msg(""), Frame::Eof]);
    }

    #[test]
    fn truncated_input_is_the_end() {
        let full = b"Content-Length: 10\r\n\r\n{\"a\":true}";
        for n in 0..full.len() {
            assert_eq!(frames(&full[..n]), [Frame::Eof], "{n}");
        }
        assert_eq!(frames(full), [msg("{\"a\":true}"), Frame::Eof]);
    }

    #[test]
    fn long_lines_and_long_contents_are_skipped() {
        let mut input = b"X-Long: ".to_vec();
        input.extend(std::iter::repeat_n(b'a', MAX_HEADER_LINE * 3));
        input.extend_from_slice(b"\r\n\r\nContent-Length: 1\r\n\r\n7");
        assert_eq!(
            frames(&input),
            [
                Frame::Invalid("a header line is too long".into()),
                msg("7"),
                Frame::Eof
            ]
        );
        let too_long = MAX_CONTENT_LENGTH + 1;
        let mut input = format!("Content-Length: {too_long}\r\n\r\n").into_bytes();
        input.extend(std::iter::repeat_n(b' ', too_long));
        input.extend_from_slice(b"Content-Length: 1\r\n\r\n8");
        let got = frames(&input);
        assert!(matches!(&got[0], Frame::Invalid(m) if m.contains("longer than the limit")));
        assert_eq!(got[1..], [msg("8"), Frame::Eof]);
        // A length larger than the input: the end, without reading it all
        // into memory first.
        assert_eq!(
            frames(b"Content-Length: 18446744073709551615\r\n\r\nabc"),
            [Frame::Eof]
        );
    }

    /// The content after a header without a usable length runs into the
    /// next header line; the next message is still read.
    #[test]
    fn a_bad_header_does_not_lose_the_next_messages() {
        let mut input = b"Content-Length: x\r\n\r\n{}".to_vec();
        input.extend_from_slice(b"Content-Length: 1\r\n\r\n1");
        input.extend_from_slice(b"Content-Type: y\r\n\r\n[\"a\"]");
        input.extend_from_slice(b"content-LENGTH: 1\r\n\r\n2");
        assert_eq!(
            frames(&input),
            [
                Frame::Invalid("invalid Content-Length `x`".into()),
                msg("1"),
                Frame::Invalid("a header without Content-Length".into()),
                msg("2"),
                Frame::Eof
            ]
        );
    }

    /// `Content-Length` is a field only where a field name starts.
    #[test]
    fn the_length_field_is_found_by_its_whole_name() {
        // Another field whose name ends in `Content-Length`.
        let input =
            b"Content-Length: 2\r\nX-Content-Length: 99\r\n\r\n{}Content-Length: 1\r\n\r\n1";
        assert_eq!(frames(input), [msg("{}"), msg("1"), Frame::Eof]);
        // Blanks before the colon.
        let input = b"Content-Length : 2\r\n\r\n[]  content-length\t:1\r\n\r\n3";
        assert_eq!(frames(input), [msg("[]"), msg("3"), Frame::Eof]);
        // The content of a message without a length runs into the next
        // header, which is still read; a name inside a word is not one.
        let input = b"Content-Type: y\r\n\r\n{\"a\":1}Content-Length: 2\r\n\r\n{}";
        assert_eq!(
            frames(input),
            [
                Frame::Invalid("a header without Content-Length".into()),
                msg("{}"),
                Frame::Eof
            ]
        );
        let input = b"Content-Length: 1\r\nXContent-Length: 5\r\n\r\n4";
        assert_eq!(frames(input), [msg("4"), Frame::Eof]);
        assert_eq!(content_length(b"aContent-Length: 1"), None);
        assert_eq!(content_length(b"Content-Lengthy: 1"), None);
        assert_eq!(content_length(b" Content-Length: 1"), Some(&b" 1"[..]));
        // A field whose value mentions the name is that other field.
        let input = b"Content-Length: 2\r\nX-Note: see Content-Length: 99\r\n\r\n[]";
        assert_eq!(frames(input), [msg("[]"), Frame::Eof]);
        assert_eq!(content_length(b"X-Note: see Content-Length: 99"), None);
        assert_eq!(content_length(b"Content-Length\t: 7"), Some(&b" 7"[..]));
    }

    #[test]
    fn empty_lines_between_messages_are_skipped() {
        let input = b"\r\n\nContent-Length: 1\r\n\r\n5\r\n";
        assert_eq!(frames(input), [msg("5"), Frame::Eof]);
    }
}
