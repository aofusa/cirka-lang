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
//!
//! What it does not read like CommonMark does (the guide has none of these;
//! [`quoted_fences`] and the link check report the first two):
//!
//! - a fence in a block quote (`> ```cirka`) is not a fence here;
//! - a fence that a page never closes is a block to the end of the page
//!   (CommonMark does the same, but a stray fence hides the rest of the
//!   page from the link check, so the link check fails on it);
//! - a fence indented by four or more spaces is a fence here, where
//!   CommonMark has an indented code block (the indent is allowed so that a
//!   block inside a list item is found);
//! - a byte order mark at the start of a page is skipped, so that a fence
//!   on the first line is found.
//!
//! The anchors of the headings ([`anchors`]) differ from GitHub's in a few
//! rare cases: emphasis markers (`## _a_`) stay in the anchor, underlined
//! (setext) headings and `<a name=…>` anchors are not read, an explicit
//! heading that collides with a numbered duplicate (`Part 1` next to the
//! second `Part`) is not told apart, and combining marks are dropped.

use std::path::Path;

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
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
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

/// The lines (counted from 1) outside of fenced code blocks that start a
/// fence inside a block quote (`> ```cirka`). The reader does not see such
/// a fence, so a page that has one is reported instead of read wrongly.
pub fn quoted_fences(text: &str) -> Vec<usize> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut inside = vec![false; text.lines().count()];
    for f in fences(text) {
        for flag in &mut inside[f.line - 1..f.end] {
            *flag = true;
        }
    }
    text.lines()
        .enumerate()
        .filter(|(i, line)| {
            let body = line.trim_start_matches([' ', '\t']);
            !inside[*i]
                && body.starts_with('>')
                && opening(body.trim_start_matches(['>', ' ', '\t'])).is_some()
        })
        .map(|(i, _)| i + 1)
        .collect()
}

/// `text` with the inline code spans made blank (the newlines stay): a run
/// of backticks, the text, and the next run of the same length. A span
/// does not cross a blank line, and a run with no end is plain text. A
/// link written in a code span is not a link (`](x)` in code).
pub fn without_code_spans(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = chars.clone();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == '`' {
            i += 1;
        }
        let len = i - start;
        let mut j = i;
        let mut end = None;
        while j < chars.len() {
            if chars[j] == '\n'
                && chars[j + 1..]
                    .iter()
                    .take_while(|c| **c != '\n')
                    .all(|c| c.is_whitespace())
            {
                // The next line is blank (or there is none): the paragraph ends.
                break;
            }
            if chars[j] != '`' {
                j += 1;
                continue;
            }
            let run = j;
            while j < chars.len() && chars[j] == '`' {
                j += 1;
            }
            if j - run == len {
                end = Some(j);
                break;
            }
        }
        if let Some(end) = end {
            for c in &mut out[start..end] {
                if *c != '\n' {
                    *c = ' ';
                }
            }
            i = end;
        }
    }
    out.into_iter().collect()
}

/// The targets of the links `[text](target)` that `text` has in prose:
/// outside of fenced code blocks and inline code spans.
pub fn link_targets(text: &str) -> Vec<String> {
    let prose = without_code_spans(&without_fences(text));
    let mut out = Vec::new();
    let mut rest = prose.as_str();
    while let Some(i) = rest.find("](") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find(')') else { break };
        out.push(rest[..j].to_string());
        rest = &rest[j..];
    }
    out
}

/// The relative links of the page `file` (with the text `text`) that do not
/// work, as `<file relative to base>: <target>` lines: a file that does not
/// exist, or a `#fragment` that no heading of the Markdown page has
/// ([`anchors`]). Links with a scheme (`https://`, `mailto:`) and targets
/// with a space are not checked.
pub fn broken_links(file: &Path, text: &str, base: &Path) -> Vec<String> {
    let shown = file
        .strip_prefix(base)
        .unwrap_or(file)
        .display()
        .to_string();
    let mut broken = Vec::new();
    for target in link_targets(text) {
        let (path, fragment) = match target.split_once('#') {
            Some((p, a)) => (p, Some(a)),
            None => (target.as_str(), None),
        };
        if path.contains("://") || path.starts_with("mailto:") || path.contains(' ') {
            continue;
        }
        let linked = if path.is_empty() {
            file.to_path_buf()
        } else {
            file.parent().unwrap_or(base).join(path)
        };
        if !path.is_empty() && !linked.exists() {
            broken.push(format!("{shown}: {target}"));
            continue;
        }
        // The anchors of a Markdown page; other files have none to check.
        let Some(fragment) = fragment.filter(|a| !a.is_empty()) else {
            continue;
        };
        if !linked.is_file() || linked.extension().is_none_or(|x| x != "md") {
            continue;
        }
        let page = std::fs::read_to_string(&linked).unwrap_or_default();
        if !anchors(&page).contains(&percent_decode(fragment)) {
            broken.push(format!("{shown}: {target} (no such heading)"));
        }
    }
    broken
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

/// The cells of a table row: split at every `|` that is not escaped as
/// `\|` (also inside a code span, as GitHub does); a leading and a trailing
/// pipe do not make a cell.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            '|' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    if line.starts_with('|') {
        out.remove(0);
    }
    if line.ends_with('|') && !line.ends_with("\\|") {
        out.pop();
    }
    out
}

/// Whether `cell` is a cell of a delimiter row (`---`, `:--`, `:-:`, `--:`).
fn is_delimiter_cell(cell: &str) -> bool {
    let c = cell.trim();
    let c = c.strip_prefix(':').unwrap_or(c);
    let c = c.strip_suffix(':').unwrap_or(c);
    !c.is_empty() && c.bytes().all(|b| b == b'-')
}

/// A table row that has more cells than the header of its table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WideRow {
    /// The line of the row (counted from 1).
    pub line: usize,
    /// The number of cells of the header.
    pub header: usize,
    /// The number of cells of the row.
    pub cells: usize,
}

/// The tables of a page (outside of fenced code blocks): how many there are,
/// and the rows that have more cells than their header. GitHub drops the
/// extra cells of such a row, so a pipe in a cell (also inside a code span)
/// has to be written `\|`. A table is a header row followed by a delimiter
/// row of as many cells; its rows are the following lines that start with `|`.
pub fn tables(text: &str) -> (usize, Vec<WideRow>) {
    let text = without_fences(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut count = 0;
    let mut wide = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        let head = cells(lines[i]);
        let delim = cells(lines[i + 1]);
        let is_table = lines[i].contains('|')
            && lines[i + 1].contains('|')
            && !delim.is_empty()
            && delim.iter().all(|c| is_delimiter_cell(c))
            && delim.len() == head.len();
        if !is_table {
            i += 1;
            continue;
        }
        count += 1;
        let mut j = i + 2;
        while j < lines.len() && lines[j].trim_start().starts_with('|') {
            let n = cells(lines[j]).len();
            if n > head.len() {
                wide.push(WideRow {
                    line: j + 1,
                    header: head.len(),
                    cells: n,
                });
            }
            j += 1;
        }
        i = j;
    }
    (count, wide)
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

    #[test]
    fn a_bom_does_not_hide_the_first_fence() {
        let fs = fences("\u{feff}```cirka\nx\n```\n");
        assert_eq!(fs.len(), 1);
        assert_eq!(fs[0].info, "cirka");
    }

    #[test]
    fn fences_in_block_quotes_are_found_out() {
        let text = "> ```cirka\n> x\n> ```\n\n```text\n> ```cirka\n```\n  >  ~~~\n> a `b` c\n";
        assert_eq!(quoted_fences(text), [1, 3, 8]);
        // A byte order mark does not hide the first line.
        assert_eq!(quoted_fences("\u{feff}> ```cirka\n"), [1]);
    }

    #[test]
    fn inline_code_is_blanked_without_moving_anything() {
        let out = without_code_spans("a `b` c ``d ` e`` f `g");
        assert_eq!(out, format!("a {} c {} f `g", " ".repeat(3), " ".repeat(9)));
        // A span ends at the same length of backticks, crosses a line
        // break, and does not cross a blank line.
        assert_eq!(without_code_spans("`a\nb`"), "  \n  ");
        assert_eq!(without_code_spans("`a\n\nb`"), "`a\n\nb`");
        assert_eq!(without_code_spans("`a``b`"), "      ");
    }

    #[test]
    fn links_in_code_are_not_links() {
        let text = "[a](a.md) `](x)` and ``](y)`` [b](b.md#top)\n```\n[c](c.md)\n```\n";
        assert_eq!(link_targets(text), ["a.md", "b.md#top"]);
        // The text of a link may be code.
        assert_eq!(link_targets("[`f`](f.md) `g"), ["f.md"]);
    }

    #[test]
    fn the_link_check_reads_files_and_anchors() {
        let dir = cirka_testkit::work_dir("markdown", "links");
        let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        write(
            "b.md",
            "# B\n\n## Second part\n\n```\n# not a heading\n```\n",
        );
        let a = "# Title\n\n\
            [ok](b.md#second-part) [no](b.md#missing) [code](b.md#not-a-heading)\n\
            [self](#title) [bad](#nothing) [gone](gone.md) [web](https://x.y/z#w)\n\
            `](x)` ``[no](b.md#missing2)``\n\n\
            ```text\n[f](z.md)\n```\n";
        write("a.md", a);
        assert_eq!(
            broken_links(&dir.join("a.md"), a, &dir),
            [
                "a.md: b.md#missing (no such heading)",
                "a.md: b.md#not-a-heading (no such heading)",
                "a.md: #nothing (no such heading)",
                "a.md: gone.md",
            ]
        );
    }

    #[test]
    fn a_table_with_no_extra_cells_is_good() {
        let text = "| a | b |\n| --- | :---: |\n| 1 | 2 |\n| 3 |\n";
        assert_eq!(tables(text), (1, vec![]));
        // Leading and trailing pipes are optional.
        let text = "a | b\n--|--\n1 | 2\n| 3 | 4\n| 5 | 6 |\n";
        assert_eq!(tables(text), (1, vec![]));
    }

    #[test]
    fn a_pipe_in_a_code_span_cuts_the_row_unless_escaped() {
        let bad = "| a | b |\n| - | - |\n| `|x|` | 2 |\n";
        assert_eq!(
            tables(bad),
            (
                1,
                vec![WideRow {
                    line: 3,
                    header: 2,
                    cells: 4
                }]
            )
        );
        let good = "| a | b |\n| - | - |\n| `\\|x\\|` | 2 |\n";
        assert_eq!(tables(good), (1, vec![]));
    }

    #[test]
    fn a_table_in_a_fence_or_without_a_delimiter_row_is_not_read() {
        let text = "```\n| a |\n| - |\n| 1 | 2 | 3 |\n```\n";
        assert_eq!(tables(text), (0, vec![]));
        let text = "| a | b |\n| 1 | 2 | 3 |\n";
        assert_eq!(tables(text), (0, vec![]));
        // A delimiter row of another width does not start a table.
        let text = "| a | b |\n| - |\n| 1 | 2 | 3 |\n";
        assert_eq!(tables(text), (0, vec![]));
    }
}
