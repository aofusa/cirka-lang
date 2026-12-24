//! `cirka-lint` comments (docs/design/cirkalang/lint.md §4): line
//! comments that turn rules off, the same in both syntaxes.
//!
//! - `-- cirka-lint: allow(rule, …)` on its own line: for the next item
//!   (an import or a top-level declaration; in the legacy syntax, a
//!   function with its signature and all its equations). Inside an item,
//!   for that item: never for one after it.
//! - `-- cirka-lint: allow-file(rule, …)` anywhere: for the file.
//!
//! A rule is named by its name or its code; `all` names every rule. Text
//! after the `)` is free (the reason). A comment that starts with
//! `cirka-lint` and is not one of these is reported (`lint-comment`).

use crate::{Input, LINT_COMMENT, RULES, Rule, rule, with_rule_note};
use cirka_diagnostics::Diagnostic;
use cirkalang_syntax::CommentKind;
use cirkalang_syntax::ast::DeclKind;

/// The rules that the comments of a file turn off.
#[derive(Debug, Default)]
pub(crate) struct Allowed {
    /// For the whole file (rule names, or `all`).
    file: Vec<&'static str>,
    /// For a range of bytes (`start..=end`).
    ranges: Vec<(u32, u32, Vec<&'static str>)>,
}

impl Allowed {
    /// Whether `d`, a warning of `r`, is turned off.
    pub(crate) fn silences(&self, r: &Rule, d: &Diagnostic) -> bool {
        let names = |ns: &[&'static str]| ns.iter().any(|n| *n == "all" || *n == r.name);
        if names(self.file.as_slice()) {
            return true;
        }
        let Some(at) = d.primary_span() else {
            return false;
        };
        self.ranges
            .iter()
            .any(|(s, e, ns)| *s <= at.start && at.start <= *e && names(ns.as_slice()))
    }
}

/// What a `cirka-lint` comment says.
enum Parsed {
    Allow {
        file: bool,
        names: Vec<&'static str>,
    },
    /// Not a form of the linter: why.
    Bad(String),
    /// Names a rule that does not exist.
    Unknown(String),
}

/// Reads the comment text `text` (after `--`); `None` when it is not a
/// `cirka-lint` comment.
fn parse(text: &str) -> Option<Parsed> {
    let rest = text.trim_start().strip_prefix("cirka-lint")?;
    // `cirka-linter` is another word.
    if rest.starts_with(|c: char| c.is_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let Some(rest) = rest.strip_prefix(':') else {
        return Some(Parsed::Bad("`cirka-lint` is followed by `:`".to_string()));
    };
    let rest = rest.trim_start();
    let (file, rest) = if let Some(r) = rest.strip_prefix("allow-file(") {
        (true, r)
    } else if let Some(r) = rest.strip_prefix("allow(") {
        (false, r)
    } else {
        return Some(Parsed::Bad(
            "the forms are `allow(rule, …)` and `allow-file(rule, …)`".to_string(),
        ));
    };
    let Some(close) = rest.find(')') else {
        return Some(Parsed::Bad("the list of rules ends with `)`".to_string()));
    };
    let mut names = Vec::new();
    for n in rest[..close].split(',').map(str::trim) {
        if n == "all" {
            names.push("all");
            continue;
        }
        match rule(n) {
            Some(r) => names.push(r.name),
            None if n.is_empty() => {
                return Some(Parsed::Bad("name a rule, or `all`".to_string()));
            }
            None => return Some(Parsed::Unknown(n.to_string())),
        }
    }
    Some(Parsed::Allow { file, names })
}

/// The rules that the comments of the module of `input` (whose source is
/// `src`) turn off, and the warnings about the comments it cannot read.
pub(crate) fn collect(input: &Input, src: &str) -> (Allowed, Vec<Diagnostic>) {
    let mut allowed = Allowed::default();
    let mut out = Vec::new();
    let items = items(input);
    for c in &input.surface.comments {
        if c.kind != CommentKind::Line || c.span.file != input.file {
            continue;
        }
        let Some(text) = src
            .get(c.span.start as usize..c.span.end as usize)
            .and_then(|t| t.strip_prefix("--"))
        else {
            continue;
        };
        let Some(p) = parse(text) else { continue };
        let bad = |why: String| {
            let d = Diagnostic::warning("this `cirka-lint` comment cannot be read")
                .with_code(LINT_COMMENT.code)
                .with_label(c.span, why)
                .with_help("write `-- cirka-lint: allow(rule)` on the line before a definition, or `-- cirka-lint: allow-file(rule)`");
            with_rule_note(d, &LINT_COMMENT)
        };
        match p {
            Parsed::Bad(why) => out.push(bad(why)),
            Parsed::Unknown(n) => {
                let known: Vec<&str> = RULES.iter().map(|r| r.name).collect();
                let d = Diagnostic::warning(format!("there is no lint rule `{n}`"))
                    .with_code(LINT_COMMENT.code)
                    .with_label(c.span, "unknown rule")
                    .with_help(format!("the rules are {}, and `all`", known.join(", ")));
                out.push(with_rule_note(d, &LINT_COMMENT));
            }
            Parsed::Allow { file: true, names } => allowed.file.extend(names),
            Parsed::Allow { file: false, names } => {
                if !c.own_line {
                    out.push(bad(
                        "`allow(…)` goes on its own line, before the definition".to_string(),
                    ));
                    continue;
                }
                // The item it is inside, else the next one.
                let inside = items
                    .iter()
                    .find(|(s, e)| *s < c.span.start && c.span.end <= *e);
                match inside.or_else(|| items.iter().find(|(s, _)| *s >= c.span.end)) {
                    Some(&(s, e)) => allowed.ranges.push((s, e, names)),
                    None => out.push(bad("no definition follows it".to_string())),
                }
            }
        }
    }
    (allowed, out)
}

/// The items of the module: its imports and top-level declarations, as
/// byte ranges in the order of the source. The declarations of one
/// function (its signature and its equations, in a row) make one item.
fn items(input: &Input) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = input
        .ast
        .imports
        .iter()
        .filter(|i| i.span.file == input.file)
        .map(|i| (i.span.start, i.span.end))
        .collect();
    let decls: Vec<_> = input
        .ast
        .decls
        .iter()
        .filter(|d| d.span.file == input.file && !d.span.is_dummy())
        .collect();
    let mut k = 0;
    while k < decls.len() {
        let names = fn_names(&decls[k].kind);
        let (start, mut end) = (decls[k].span.start, decls[k].span.end);
        k += 1;
        while k < decls.len()
            && !names.is_empty()
            && fn_names(&decls[k].kind).iter().all(|n| names.contains(n))
            && !fn_names(&decls[k].kind).is_empty()
        {
            end = end.max(decls[k].span.end);
            k += 1;
        }
        out.push((start, end));
    }
    out.sort();
    out
}

/// The functions that a signature or an equation is about.
fn fn_names(k: &DeclKind) -> Vec<&str> {
    match k {
        DeclKind::Sig { names, .. } => names.iter().map(|(n, _)| n.as_str()).collect(),
        DeclKind::Clause { name, .. } => vec![name.as_str()],
        _ => Vec::new(),
    }
}

/// What [`parse`] reads in `text`, for the tests: the rules allowed and
/// whether for the file, or why it cannot be read.
#[cfg(test)]
pub(crate) fn parse_for_test(text: &str) -> Option<Result<(bool, Vec<&'static str>), String>> {
    parse(text).map(|p| match p {
        Parsed::Allow { file, names } => Ok((file, names)),
        Parsed::Bad(why) => Err(why),
        Parsed::Unknown(n) => Err(format!("unknown {n}")),
    })
}
