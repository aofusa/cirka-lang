//! The binding strengths of the library's operators, for the layout of
//! operator sequences (BUG-0212, ADR-353).
//!
//! The parser keeps `a == b || c == d` as one flat sequence, and the
//! formatter runs before name resolution, so it cannot ask the resolver
//! for the fixities. It keeps its own table instead. [`PRELUDE`] equals the
//! `infix`/`infixl`/`infixr` declarations of lib/cirkalang/core/Prelude.cirka
//! and [`LIBRARY`] holds the other operators that the library declares; a
//! unit test reads the library and fails when the table drifts from it.
//!
//! The associativity is not used by the layout (the AST stays flat and no
//! parentheses are added); it is kept so that the test can compare whole
//! declarations.

use cirkalang_syntax::ast::OpRef;

/// The associativity of a fixity declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Assoc {
    Left,
    Right,
    None,
}

/// `(operator, associativity, precedence)`.
pub(crate) type Entry = (&'static str, Assoc, u8);

/// The Prelude's declarations (lib/cirkalang/core/Prelude.cirka).
pub(crate) const PRELUDE: &[Entry] = &[
    (".", Assoc::Right, 9),
    ("*", Assoc::Left, 7),
    ("/", Assoc::Left, 7),
    ("%", Assoc::Left, 7),
    ("*.", Assoc::Left, 7),
    ("/.", Assoc::Left, 7),
    ("+", Assoc::Left, 6),
    ("-", Assoc::Left, 6),
    ("+.", Assoc::Left, 6),
    ("-.", Assoc::Left, 6),
    ("++", Assoc::Left, 6),
    ("::", Assoc::Right, 5),
    ("==", Assoc::None, 4),
    ("/=", Assoc::None, 4),
    ("<", Assoc::None, 4),
    ("<=", Assoc::None, 4),
    (">", Assoc::None, 4),
    (">=", Assoc::None, 4),
    ("==.", Assoc::None, 4),
    ("<.", Assoc::None, 4),
    ("<=.", Assoc::None, 4),
    (">.", Assoc::None, 4),
    (">=.", Assoc::None, 4),
    ("&&", Assoc::Right, 3),
    ("||", Assoc::Right, 2),
    (">>=", Assoc::Left, 1),
    (">>", Assoc::Left, 1),
    ("$", Assoc::Right, 0),
];

/// The other operators that the library declares (`Data.Array`,
/// `Data.Array.Unboxed`).
pub(crate) const LIBRARY: &[Entry] = &[("!", Assoc::Left, 9)];

/// The precedence of the operator `o`, or `None` for one that the table
/// does not know: a user's operator, a qualified name or a backquoted
/// name (the table is the library's, and a module may declare its own
/// fixities, which the formatter does not read).
pub(crate) fn precedence(o: &OpRef) -> Option<u8> {
    if o.backtick || !o.name.module.is_empty() {
        return None;
    }
    PRELUDE
        .iter()
        .chain(LIBRARY)
        .find(|(n, _, _)| *n == o.name.name)
        .map(|(_, _, p)| *p)
}
