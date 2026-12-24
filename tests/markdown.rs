//! A small reader of the fenced code blocks and the headings of Markdown
//! pages, for the tests that read documents: the link check
//! (`doc_links_resolve` in tests/workspace.rs) and the doctest of the user
//! guide (tests/guide.rs, FEAT-0308). Test code only: no external crate.
//!
//! It follows CommonMark for what it reads. A fence is a line of at least
//! three backticks or tildes (a backtick fence has no backtick in its info
//! string); it is closed by a line of the same character, at least as long,
//! with nothing else on it. A fence that the page never closes runs to the
//! end of the page. Any indentation is allowed, so that a block inside a
//! list item is found; the indentation of the opening fence is removed from
//! the lines of the block.

/// A fenced code block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fence {
    /// The line of the opening fence (counted from 1).
    pub line: usize,
    /// The line of the closing fence, or of the last line of the page when
    /// the fence is not closed.
    pub end: usize,
    /// The info string after the opening fence, trimmed (empty if none).
    pub info: String,
    /// The lines between the fences, each ended by `\n`.
    pub text: String,
    /// Whether a closing fence ends the block.
    pub closed: bool,
}

/// What the opening fence at the start of `line` is: its character, its
/// length, the number of bytes it is indented by, and its info string.
fn opening(line: &str) -> Option<(char, usize, usize, &str)> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = line.len() - body.len();
    let ch = body.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let len = body.chars().take_while(|c| *c == ch).count();
    if len < 3 {
        return None;
    }
    // `ch` is one byte long.
    let info = body[len..].trim();
    if ch == '`' && info.contains('`') {
        // Inline code that happens to start a line.
        return None;
    }
    Some((ch, len, indent, info))
}

/// Whether `line` closes a fence of `len` characters `ch`.
fn closes(line: &str, ch: char, len: usize) -> bool {
    let body = line.trim();
    body.len() >= len && body.chars().all(|c| c == ch)
}

/// The fenced code blocks of `text`, in order.
pub fn fences(text: &str) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, usize, Fence)> = None;
    for (i, line) in text.lines().enumerate() {
        let n = i + 1;
        match open.take() {
            None => {
                if let Some((ch, len, indent, info)) = opening(line) {
                    let fence = Fence {
                        line: n,
                        end: n,
                        info: info.to_string(),
                        text: String::new(),
                        closed: false,
                    };
                    open = Some((ch, len, indent, fence));
                }
            }
            Some((ch, len, indent, mut fence)) => {
                fence.end = n;
                if closes(line, ch, len) {
                    fence.closed = true;
                    out.push(fence);
                } else {
                    let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
                    fence.text.push_str(&line[lead.min(indent)..]);
                    fence.text.push('\n');
                    open = Some((ch, len, indent, fence));
                }
            }
        }
    }
    if let Some((_, _, _, fence)) = open {
        out.push(fence);
    }
    out
}

/// `text` with every line of a fenced code block (the fences too) made
/// empty, so that the line numbers stay.
pub fn without_fences(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut inside = vec![false; lines.len()];
    for f in fences(text) {
        for flag in &mut inside[f.line - 1..f.end] {
            *flag = true;
        }
    }
    let kept: Vec<&str> = lines
        .iter()
        .zip(&inside)
        .map(|(l, skip)| if *skip { "" } else { *l })
        .collect();
    kept.join("\n")
}

/// `heading` without the links in it: `[text](target)` is `text`.
fn without_links(heading: &str) -> String {
    let mut out = String::new();
    let mut rest = heading;
    while let Some(i) = rest.find("](") {
        out.push_str(&rest[..i]);
        match rest[i + 2..].find(')') {
            Some(j) => rest = &rest[i + 2 + j + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.replace('[', "")
}

/// The anchor that GitHub gives a heading: its text in lower case, without
/// the punctuation (letters, digits, `-` and `_` stay, whatever the
/// script), with the spaces made `-`. The duplicates of a page get `-1`,
/// `-2`, … ([`anchors`]).
pub fn slug(heading: &str) -> String {
    without_links(heading)
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// The anchors of the headings of `text`, in order (the ATX headings
/// `# …` to `###### …` outside of code blocks; not the underlined ones).
pub fn anchors(text: &str) -> Vec<String> {
    let outside = without_fences(text);
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for line in outside.lines() {
        let body = line.trim_start_matches(' ');
        if line.len() - body.len() > 3 {
            continue;
        }
        let level = body.chars().take_while(|c| *c == '#').count();
        if !(1..=6).contains(&level) {
            continue;
        }
        let title = &body[level..];
        if !title.is_empty() && !title.starts_with(' ') && !title.starts_with('\t') {
            continue;
        }
        let title = title.trim();
        // A closing sequence of `#` that a space separates from the text.
        let closed = title.trim_end_matches('#');
        let title = if closed.len() < title.len() && (closed.is_empty() || closed.ends_with(' ')) {
            closed.trim()
        } else {
            title
        };
        let base = slug(title);
        let n = seen.entry(base.clone()).or_insert(0);
        out.push(if *n == 0 { base } else { format!("{base}-{n}") });
        *n += 1;
    }
    out
}

/// `s` with its `%XX` escapes decoded (as a browser does a fragment).
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |k: usize| b.get(k).and_then(|c| (*c as char).to_digit(16));
        if b[i] == b'%'
            && let (Some(h), Some(l)) = (hex(i + 1), hex(i + 2))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_fences_of_both_kinds_and_any_indent() {
        let text = "a\n```cirka,check\nfn f()\n```\nb\n  ~~~~ text\n  x\n   y\n  ~~~~\n```\nopen\n";
        let fs = fences(text);
        assert_eq!(fs.len(), 3);
        assert_eq!(
            (fs[0].line, fs[0].end, fs[0].info.as_str()),
            (2, 4, "cirka,check")
        );
        assert_eq!(fs[0].text, "fn f()\n");
        assert!(fs[0].closed);
        // The indentation of the opening fence is removed from the lines.
        assert_eq!(fs[1].text, "x\n y\n");
        assert_eq!(fs[1].info, "text");
        // A fence that is never closed runs to the end of the page.
        assert!(!fs[2].closed);
        assert_eq!((fs[2].line, fs[2].end), (10, 11));
        assert_eq!(fs[2].text, "open\n");
    }

    #[test]
    fn a_shorter_or_different_fence_does_not_close() {
        let text = "````\n```\n~~~~\n````\nnext ```inline```\n";
        let fs = fences(text);
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].text, "```\n~~~~\n");
        // Inline code at the start of a line is not a fence.
        assert!(fences("```a`b```\n").is_empty());
    }

    #[test]
    fn code_is_blanked_without_moving_lines() {
        let text = "[a](b.md)\n```\n[x](y.md)\n```\n[c](d.md)\n";
        assert_eq!(without_fences(text), "[a](b.md)\n\n\n\n[c](d.md)");
    }

    #[test]
    fn slugs_follow_github() {
        assert_eq!(slug("Hello, World!"), "hello-world");
        assert_eq!(slug("1. 概要と `cirka` の特徴"), "1-概要と-cirka-の特徴");
        assert_eq!(slug("A_b-c  d"), "a_b-c--d");
        assert_eq!(slug("See [the guide](x.md)"), "see-the-guide");
    }

    #[test]
    fn anchors_number_the_duplicates_and_skip_code() {
        let text = "# Top\n\n## Part\n```\n# not a heading\n```\n## Part ##\n### Part\n####### seven\n#nospace\n";
        assert_eq!(anchors(text), ["top", "part", "part-1", "part-2"]);
    }

    #[test]
    fn percent_escapes_are_decoded() {
        assert_eq!(percent_decode("a%20b%E6%A6%82"), "a b概");
        assert_eq!(percent_decode("100%"), "100%");
    }
}
