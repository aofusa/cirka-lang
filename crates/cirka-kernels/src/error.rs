//! The errors of the kernels (19-dense-simd.md §4.5, §8.3).

use core::fmt;

/// Why a kernel or a conversion refused its arguments. The names follow the
/// library's `DenseError`; the runtime maps them to its `dense: ...`
/// messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KernelError {
    /// A length that is not a whole number of units (a multiple of 32 for a
    /// quantized kind), or an odd length where pairs are needed.
    BadLength,
    /// A slice shorter than the extent the call needs.
    OutOfBounds,
    /// Matrix dimensions or a row stride that do not fit together.
    ShapeMismatch,
    /// An element kind (or a pair of kinds) the operation does not accept.
    WrongElem,
    /// A size computation that overflows `usize`.
    TooLarge,
}

impl KernelError {
    /// The message the runtime reports for this error.
    pub const fn message(self) -> &'static str {
        match self {
            KernelError::BadLength => "dense: bad length",
            KernelError::OutOfBounds => "dense: out of bounds",
            KernelError::ShapeMismatch => "dense: shape mismatch",
            KernelError::WrongElem => "dense: wrong element type",
            KernelError::TooLarge => "dense: too large",
        }
    }
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}
