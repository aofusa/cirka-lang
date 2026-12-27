//! Element kinds and their stored sizes (19-dense-simd.md §4.1).

use crate::error::KernelError;

/// Elements in one quantized block (`Q4_0`, `Q8_0`).
pub const BLOCK_ELEMS: usize = 32;
/// Bytes of one `block_q4_0`: an f16 scale and 16 bytes of nibbles.
pub const Q4_0_BLOCK_BYTES: usize = 18;
/// Bytes of one `block_q8_0`: an f16 scale and 32 signed bytes.
pub const Q8_0_BLOCK_BYTES: usize = 34;

/// The kind of the elements of a dense array.
///
/// The codes are GGML's `ggml_type` values, so the type field of a GGUF
/// tensor is usable as it is; `U8` has no GGML counterpart and sits in the
/// private range (19-dense-simd.md §4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ElemKind {
    F32,
    F16,
    Q4_0,
    Q8_0,
    I8,
    I32,
    Bf16,
    U8,
}

impl ElemKind {
    /// Every kind, in the order of the table of §4.1.
    pub const ALL: [ElemKind; 8] = [
        ElemKind::F32,
        ElemKind::F16,
        ElemKind::Q4_0,
        ElemKind::Q8_0,
        ElemKind::I8,
        ElemKind::I32,
        ElemKind::Bf16,
        ElemKind::U8,
    ];

    /// The kind's code (§4.1): 0, 1, 2, 8, 24, 26, 30 and 0x8000.
    pub const fn code(self) -> u16 {
        match self {
            ElemKind::F32 => 0,
            ElemKind::F16 => 1,
            ElemKind::Q4_0 => 2,
            ElemKind::Q8_0 => 8,
            ElemKind::I8 => 24,
            ElemKind::I32 => 26,
            ElemKind::Bf16 => 30,
            ElemKind::U8 => 0x8000,
        }
    }

    /// The kind with this code, if there is one.
    pub const fn from_code(code: u16) -> Option<ElemKind> {
        match code {
            0 => Some(ElemKind::F32),
            1 => Some(ElemKind::F16),
            2 => Some(ElemKind::Q4_0),
            8 => Some(ElemKind::Q8_0),
            24 => Some(ElemKind::I8),
            26 => Some(ElemKind::I32),
            30 => Some(ElemKind::Bf16),
            0x8000 => Some(ElemKind::U8),
            _ => None,
        }
    }

    /// Elements per storage unit: 32 for the quantized kinds, else 1.
    pub const fn unit_len(self) -> usize {
        match self {
            ElemKind::Q4_0 | ElemKind::Q8_0 => BLOCK_ELEMS,
            _ => 1,
        }
    }

    /// Bytes per storage unit (§4.1).
    pub const fn unit_bytes(self) -> usize {
        match self {
            ElemKind::F32 | ElemKind::I32 => 4,
            ElemKind::F16 | ElemKind::Bf16 => 2,
            ElemKind::Q4_0 => Q4_0_BLOCK_BYTES,
            ElemKind::Q8_0 => Q8_0_BLOCK_BYTES,
            ElemKind::I8 | ElemKind::U8 => 1,
        }
    }

    /// True for `Q4_0` and `Q8_0`.
    pub const fn is_quantized(self) -> bool {
        matches!(self, ElemKind::Q4_0 | ElemKind::Q8_0)
    }

    /// True for the kinds read and written as `Float`: `F32`, `F16`, `Bf16`.
    pub const fn is_float(self) -> bool {
        matches!(self, ElemKind::F32 | ElemKind::F16 | ElemKind::Bf16)
    }

    /// True for the kinds read and written as `Int`: `I8`, `U8`, `I32`.
    pub const fn is_int(self) -> bool {
        matches!(self, ElemKind::I8 | ElemKind::U8 | ElemKind::I32)
    }

    /// The kind's name as the library spells it.
    pub const fn name(self) -> &'static str {
        match self {
            ElemKind::F32 => "F32",
            ElemKind::F16 => "F16",
            ElemKind::Q4_0 => "Q4_0",
            ElemKind::Q8_0 => "Q8_0",
            ElemKind::I8 => "I8",
            ElemKind::I32 => "I32",
            ElemKind::Bf16 => "BF16",
            ElemKind::U8 => "U8",
        }
    }

    /// The bytes that `n` elements occupy. `BadLength` if `n` is not a whole
    /// number of units, `TooLarge` if the size overflows (§5.5).
    pub fn bytes_for(self, n: usize) -> Result<usize, KernelError> {
        let unit = self.unit_len();
        if !n.is_multiple_of(unit) {
            return Err(KernelError::BadLength);
        }
        (n / unit)
            .checked_mul(self.unit_bytes())
            .ok_or(KernelError::TooLarge)
    }

    /// The element count of `bytes` bytes, or `None` when `bytes` is not a
    /// whole number of units.
    pub fn elems_for_bytes(self, bytes: usize) -> Option<usize> {
        let ub = self.unit_bytes();
        if !bytes.is_multiple_of(ub) {
            return None;
        }
        (bytes / ub).checked_mul(self.unit_len())
    }
}
