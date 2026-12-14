//! The checks of every result (ADR-165): the printed text parses without
//! errors to the module that was printed, with the same comments, and
//! (formatting) with its function headers written alike.

use crate::print::Note;
use cirka_diagnostics::{Diagnostic, FileId, Severity, Span};
use cirkalang_syntax::ast::Module;
use cirkalang_syntax::print::structure_compact;
use cirkalang_syntax::{FnParams, Syntax, parse_with_surface};
use std::collections::HashMap;

/// Checks that `out` is the module `expect`: it parses in the v2 syntax
/// without errors, to the same AST (declaration by declaration, without
/// positions), with the comments `notes` in the same order. With
/// `params`, its function headers have the same numbers of parameters
/// and the same labels.
pub(crate) fn same_module(
    file: FileId,
    expect: &Module,
    notes: &[Note],
    params: Option<&HashMap<Span, FnParams>>,
    out: &str,
) -> Result<(), Diagnostic> {
    let (m, surface, errs) = parse_with_surface(Syntax::V2, file, out);
    if let Some(e) = errs.iter().find(|d| d.is_error()) {
        let line = e.primary_span().map_or(0, |s| {
            out[..(s.start as usize).min(out.len())]
                .matches('\n')
                .count()
                + 1
        });
        return Err(unfaithful(
            None,
            format!(
                "the printed text does not parse: line {line}: {}",
                e.message
            ),
        ));
    }
    let name = |m: &Module| m.name.as_ref().map(|(n, _)| n.join("."));
    if name(expect) != name(&m) {
        return Err(unfaithful(
            expect.name.as_ref().map(|(_, sp)| *sp),
            "the name of the module is printed differently".into(),
        ));
    }
    if expect.imports.len() != m.imports.len() {
        return Err(unfaithful(
            None,
            "the imports are printed differently".into(),
        ));
    }
    for (a, b) in expect.imports.iter().zip(&m.imports) {
        if structure_compact(a) != structure_compact(b) {
            return Err(unfaithful(
                Some(a.span),
                "this import is printed differently".into(),
            ));
        }
    }
    for (k, a) in expect.decls.iter().enumerate() {
        let same = m
            .decls
            .get(k)
            .is_some_and(|b| structure_compact(a) == structure_compact(b));
        if !same {
            return Err(unfaithful(
                Some(a.span),
                "this declaration is printed differently".into(),
            ));
        }
    }
    if m.decls.len() > expect.decls.len() {
        return Err(unfaithful(
            None,
            "the printed text has more declarations".into(),
        ));
    }
    let want: Vec<&str> = notes
        .iter()
        .flat_map(|n| n.lines.iter().map(|l| l.trim()))
        .collect();
    let got: Vec<&str> = surface
        .comments
        .iter()
        .map(|c| out[c.span.start as usize..c.span.end as usize].trim())
        .collect();
    if want != got {
        let k = want.iter().zip(&got).take_while(|(a, b)| a == b).count();
        let at = notes
            .iter()
            .scan(0, |n, note| {
                *n += note.lines.len();
                Some((*n, note.start))
            })
            .find(|(n, _)| *n > k)
            .map(|(_, start)| Span::new(file, start, start));
        return Err(unfaithful(
            at,
            "the comments are printed differently".into(),
        ));
    }
    if let Some(params) = params {
        let headers = |t: &HashMap<Span, FnParams>| {
            let mut v: Vec<(u32, usize, Vec<Option<String>>)> = t
                .iter()
                .map(|(sp, p)| {
                    let labels = p.labels.iter().map(|l| l.as_ref().map(|x| x.0.clone()));
                    (sp.start, p.count, labels.collect())
                })
                .collect();
            v.sort();
            v.into_iter().map(|(_, n, l)| (n, l)).collect::<Vec<_>>()
        };
        if headers(params) != headers(&surface.fn_params) {
            return Err(unfaithful(
                None,
                "the parameters of a function header are printed differently".into(),
            ));
        }
    }
    Ok(())
}

/// The internal error of a result that is not the module it was printed
/// from.
fn unfaithful(at: Option<Span>, what: String) -> Diagnostic {
    let mut d = Diagnostic::new(
        Severity::Bug,
        "`cirka fmt` cannot print this file faithfully (internal error)",
    );
    match at {
        Some(sp) if !sp.is_dummy() => d = d.with_label(sp, what),
        _ => d = d.with_note(what),
    }
    d.with_note("the file was not changed")
        .with_help("please report it with the file")
}
