//! cirkalang-elab: elaboration of resolved CirkaLang into TT, the
//! dependently typed core language, with multiplicity (QTT) checking
//! (spec-v0.0.1.md §4).

pub mod elab;
pub mod eval;
pub mod lint;
pub mod tt;

#[cfg(test)]
mod tests;

use cirka_diagnostics::{Diagnostic, SourceMap};
use cirkalang_resolve::rast;

/// The result of elaboration: the program (when there are no errors) and
/// all diagnostics (errors and warnings).
pub struct Elaborated {
    pub program: Option<tt::Program>,
    pub diags: Vec<Diagnostic>,
}

/// Elaborates and type checks a resolved program. In debug builds the
/// result is re-checked by the TT Lint.
pub fn elaborate(rp: &rast::Program) -> Elaborated {
    elaborate_with(rp, false)
}

/// [`elaborate`]; with `every_extern_item`, the items of extern blocks
/// that the program does not use are elaborated too (`--extern-items=all`,
/// FEAT-0255).
pub fn elaborate_with(rp: &rast::Program, every_extern_item: bool) -> Elaborated {
    elaborate_from(rp, None, every_extern_item)
}

/// [`elaborate_with`], with the sources of the program (`sm`): helps quote
/// them in their rewrite examples (FEAT-0306).
pub fn elaborate_in(rp: &rast::Program, sm: &SourceMap, every_extern_item: bool) -> Elaborated {
    elaborate_from(rp, Some(sm), every_extern_item)
}

fn elaborate_from(
    rp: &rast::Program,
    sm: Option<&SourceMap>,
    every_extern_item: bool,
) -> Elaborated {
    let mut e = elab::Elab::new(rp);
    e.sources = sm;
    e.every_extern_item = every_extern_item;
    e.run();
    let mut diags = e.diags.take();
    cirka_diagnostics::dedup(&mut diags);
    if diags.iter().any(|d| d.is_error()) {
        return Elaborated {
            program: None,
            diags,
        };
    }
    let mut prog = e.prog;
    prog.refine_sites = e.sites.take();
    prog.erased_uses = e.erased_uses.take();
    if cfg!(debug_assertions)
        && let Err(errs) = lint::lint_program(&prog)
    {
        for m in errs {
            diags.push(Diagnostic::ice(format!("TT Lint: {m}")));
        }
        return Elaborated {
            program: None,
            diags,
        };
    }
    Elaborated {
        program: Some(prog),
        diags,
    }
}
