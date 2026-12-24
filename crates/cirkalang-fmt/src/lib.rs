//! cirkalang-fmt: the formatter of CirkaLang and its converter from the
//! legacy syntax (FEAT-0306, ADR-165..167, 12-cirkalang.md §9.1).
//!
//! [`format_v2`] prints a module of the v2 syntax in its one canonical
//! form: the same AST, every comment, the labels of effect operations and
//! the parameters of functions without a body as they are written. Only
//! the brace lists keep a choice of the source: on one line or one item
//! per line. Each result is checked before it is returned: it parses back
//! to the same AST with the same comments ([`check`]), so a file is never
//! changed into something else.
//!
//! [`to_v2`] converts a module of the legacy syntax to the v2 syntax
//! (`cirka fmt --to-v2`): the names that its types bind implicitly come
//! from its resolution and elaboration ([`analyze_legacy`]), and the result
//! is checked the same way, then resolved as a v2 module
//! ([`check_v2_resolves`]).
//!
//! The crate depends only on the front end (`cirka` runs it as
//! `cirka fmt`); a language server can call it directly.

mod check;
mod doc;
mod print;
mod to_v2;

pub use doc::{INDENT, WIDTH};
pub use to_v2::{LegacyInfo, analyze_legacy, check_v2_resolves, to_v2};

use cirka_diagnostics::{Diagnostic, FileId, Severity, Span};
use cirkalang_syntax::{Syntax, parse_with_surface};
use std::collections::HashSet;

/// Why a module was not formatted.
#[derive(Clone, Debug)]
pub enum FmtError {
    /// The input does not parse: its errors.
    Syntax(Vec<Diagnostic>),
    /// `--to-v2`: forms that the v2 syntax cannot write (E1012), all of
    /// them.
    Unconvertible(Vec<Diagnostic>),
    /// The printed text would not be the same module: an internal error,
    /// and nothing is written.
    Internal(Diagnostic),
}

impl FmtError {
    /// The diagnostics to report.
    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        match self {
            FmtError::Syntax(ds) | FmtError::Unconvertible(ds) => ds,
            FmtError::Internal(d) => vec![d],
        }
    }
}

/// Formats the module `src` (the file `file`) of the v2 syntax.
pub fn format_v2(file: FileId, src: &str) -> Result<String, FmtError> {
    let (m, surface, errs) = parse_with_surface(Syntax::V2, file, src);
    if errs.iter().any(Diagnostic::is_error) {
        return Err(FmtError::Syntax(errs));
    }
    let notes = print::notes(src, &surface);
    let multiline = HashSet::new();
    let mut p = print::Printer::new(src, file, &surface, notes.clone(), &multiline);
    let out = print::print_module(&mut p, &m)
        .map_err(|(sp, what)| FmtError::Internal(cannot_print(sp, &what)))?;
    check::same_module(file, &m, &notes, Some(&surface.fn_params), &out)
        .map_err(FmtError::Internal)?;
    Ok(out)
}

/// The internal error of a module that the printer cannot print.
fn cannot_print(sp: Span, what: &str) -> Diagnostic {
    let mut d = Diagnostic::new(
        Severity::Bug,
        "`cirka fmt` cannot print this file in the v2 syntax",
    );
    if !sp.is_dummy() {
        d = d.with_label(sp, what.to_string());
    } else {
        d = d.with_note(format!("it cannot print {what}"));
    }
    d.with_note("the file was not changed")
        .with_help("please report it with the file")
}

#[cfg(test)]
mod tests;
