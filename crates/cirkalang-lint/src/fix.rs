//! The fix engine (docs/design/cirkalang/lint.md §5): applies the fixes
//! of the linter's warnings in a file at once, for `cirka lint --fix`.
//!
//! A fix is all the edits of one warning. Only the warnings of the
//! linter's rules are fixed (a suggestion of the compiler may need a
//! person to check it). A fix that overlaps one taken before it (in the
//! order of the source) is left out, so that every edit applies to the
//! text it was computed for. The result must parse: when it does not, the
//! fixes are taken one at a time, each kept only if the text still parses.

use crate::rule_of;
use cirka_diagnostics::{Diagnostic, FileId, Span, Suggestion};
use cirkalang_syntax::Syntax;
use cirkalang_syntax::layout::opens_block;
use cirkalang_syntax::lexer::{Tok, Token};

/// The text after the fixes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub text: String,
    /// The warnings whose fixes were applied (indices in the input), in
    /// the order of the source.
    pub applied: Vec<usize>,
}

/// Applies the fixes of `diags` to `src`, the text of `file` in `syntax`.
/// A text that does not parse is not changed.
pub fn apply_fixes(syntax: Syntax, file: FileId, src: &str, diags: &[Diagnostic]) -> Fixed {
    let unchanged = Fixed {
        text: src.to_string(),
        applied: Vec::new(),
    };
    if !parses(syntax, file, src) {
        return unchanged;
    }
    let mut candidates: Vec<usize> = (0..diags.len())
        .filter(|&i| fixable(&diags[i], file, src))
        .collect();
    // By the first edit of a fix (its smallest position), as lint.md
    // section 7 tells an agent.
    candidates.sort_by_key(|&i| {
        diags[i]
            .suggestions
            .iter()
            .map(|s| (s.span.start, s.span.end))
            .min()
    });
    let mut chosen: Vec<usize> = Vec::new();
    for &i in &candidates {
        if !chosen.iter().any(|&j| fixes_overlap(&diags[i], &diags[j])) {
            chosen.push(i);
        }
    }
    if chosen.is_empty() {
        return unchanged;
    }
    let text = apply(src, diags, &chosen);
    if parses(syntax, file, &text) {
        return Fixed {
            text,
            applied: chosen,
        };
    }
    let mut kept: Vec<usize> = Vec::new();
    for &i in &chosen {
        kept.push(i);
        if !parses(syntax, file, &apply(src, diags, &kept)) {
            kept.pop();
        }
    }
    Fixed {
        text: apply(src, diags, &kept),
        applied: kept,
    }
}

/// Whether `src`, the text of `file`, parses without errors in `syntax`.
pub fn parses(syntax: Syntax, file: FileId, src: &str) -> bool {
    let errs = match syntax {
        Syntax::Legacy => cirkalang_syntax::parse(file, src).1,
        Syntax::V2 => cirkalang_syntax::parse_v2(file, src).1,
    };
    !errs.iter().any(Diagnostic::is_error)
}

/// Whether `d` is a warning of the linter with a fix whose edits are all
/// in `file`, within `src` and on character boundaries, and do not
/// overlap one another.
fn fixable(d: &Diagnostic, file: FileId, src: &str) -> bool {
    let in_text = |s: &Suggestion| {
        let (a, b) = (s.span.start as usize, s.span.end as usize);
        s.span.file == file
            && a <= b
            && b <= src.len()
            && src.is_char_boundary(a)
            && src.is_char_boundary(b)
    };
    let ss = &d.suggestions;
    rule_of(d).is_some()
        && !ss.is_empty()
        && ss.iter().all(in_text)
        && (0..ss.len()).all(|i| (i + 1..ss.len()).all(|j| !overlap(ss[i].span, ss[j].span)))
}

/// Whether two edits touch: they share a byte, or one inserts where the
/// other starts (as [`Diagnostic::with_suggestion`] decides).
fn overlap(a: Span, b: Span) -> bool {
    a.start < b.end.max(b.start.saturating_add(1)) && b.start < a.end.max(a.start.saturating_add(1))
}

fn fixes_overlap(a: &Diagnostic, b: &Diagnostic) -> bool {
    a.suggestions
        .iter()
        .any(|x| b.suggestions.iter().any(|y| overlap(x.span, y.span)))
}

/// `src` with the edits of the fixes `chosen` of `diags`, which do not
/// overlap.
fn apply(src: &str, diags: &[Diagnostic], chosen: &[usize]) -> String {
    let mut edits: Vec<&Suggestion> = chosen
        .iter()
        .flat_map(|&i| diags[i].suggestions.iter())
        .collect();
    edits.sort_by_key(|s| (s.span.start, s.span.end));
    let mut out = String::with_capacity(src.len());
    let mut at = 0usize;
    for s in edits {
        let (a, b) = (s.span.start as usize, s.span.end as usize);
        out.push_str(&src[at..a]);
        out.push_str(&s.replacement);
        at = b;
    }
    out.push_str(&src[at..]);
    out
}

/// Takes the suggestions off the warnings of the legacy syntax whose fix
/// would move the column of a layout block (lint.md §5). The legacy syntax
/// is column-based: a block opens at the column of its first token, and a
/// later line continues it only at that column. An edit that changes the
/// length of the text of a line moves every token after it on that line,
/// so it is safe only if no block opens there after it, with its first
/// token on the same line; deleting whole lines is always safe. When in
/// doubt, the warning stays and its fix goes (the v2 syntax has no layout:
/// its blocks are `{ … }`, and this is not called for it).
pub(crate) fn drop_layout_breaking_fixes(src: &str, toks: &[Token], diags: &mut [Diagnostic]) {
    for d in diags {
        if d.suggestions.iter().any(|s| !keeps_layout(src, toks, s)) {
            d.suggestions.clear();
        }
    }
}

fn keeps_layout(src: &str, toks: &[Token], s: &Suggestion) -> bool {
    let (a, b) = (s.span.start as usize, s.span.end as usize);
    let Some(old) = src.get(a..b) else {
        return false;
    };
    let bytes = src.as_bytes();
    // Whole lines go.
    if a < b
        && s.replacement.is_empty()
        && (a == 0 || bytes[a - 1] == b'\n')
        && (b == bytes.len() || bytes[b - 1] == b'\n')
    {
        return true;
    }
    if old.contains('\n') || s.replacement.contains('\n') {
        return false;
    }
    if old.chars().count() == s.replacement.chars().count() {
        return true;
    }
    let line_end = src[b..].find('\n').map_or(src.len(), |k| b + k);
    let first = toks.partition_point(|t| (t.span.start as usize) < a);
    for j in first.max(1)..toks.len() {
        let n = &toks[j];
        let at = n.span.start as usize;
        if at >= line_end {
            break;
        }
        let k = &toks[j - 1];
        // The token at the start of the edit stays where it is (unless the
        // edit only inserts before it); the ones after it move.
        let moves = at > a || (a == b && at == a);
        let deleted = k.span.start as usize >= a && k.span.end as usize <= b;
        if moves
            && opens_block(&k.tok).is_some()
            && k.line == n.line
            && !matches!(n.tok, Tok::LBrace | Tok::Eof)
            && !deleted
        {
            return false;
        }
    }
    true
}
