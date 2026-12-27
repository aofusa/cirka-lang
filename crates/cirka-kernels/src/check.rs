//! The argument checks of the entry points of the dense arrays
//! (19-dense-simd.md §8.3): one set, called by the runtime's entry points
//! and by the MIR interpreter, so that the first error of a call is the same
//! everywhere.
//!
//! An entry point checks in this order:
//!
//! 1. its objects: each array argument is a dense array (and a byte-string
//!    argument a byte string), in the order of the arguments
//!    (`dense: wrong element type`; the caller does this);
//! 2. the checks of this module, which need only what an array's header
//!    says ([`Arr`]) and the integer arguments: the kinds (or the pair of
//!    kinds), the operation number, the counts, each range with its offset
//!    (in the order of the arguments), matrix shapes, multiples of 32;
//! 3. that the output is writable (`dense: aliased output`; the caller);
//! 4. that the output's range overlaps no input's (`dense: aliased output`;
//!    the caller);
//! 5. for the copies to and from C memory, that the address is not null when
//!    there are bytes to copy ([`c_memory`]).
//!
//! Each function returns the byte ranges of the data that the kernel then
//! receives, relative to the start of each array's data.

use crate::error::KernelError;
use crate::kind::ElemKind;

/// What the header of a dense array says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arr {
    pub kind: ElemKind,
    /// The element count.
    pub n: usize,
    /// The data bytes.
    pub bytes: usize,
}

/// A checked range of the data of an array, in bytes from its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: usize,
    pub len: usize,
}

impl Range {
    /// Whether two ranges of the same array share a byte (empty ones share
    /// none).
    pub fn overlaps(self, other: Range) -> bool {
        self.len > 0
            && other.len > 0
            && self.start < other.start.saturating_add(other.len)
            && other.start < self.start.saturating_add(self.len)
    }

    /// The range of `data` (empty if it is not inside, which the checks
    /// rule out).
    pub fn of(self, data: &[u8]) -> &[u8] {
        data.get(self.start..self.start.saturating_add(self.len))
            .unwrap_or(&[])
    }

    /// The range of `data`, to write (empty if it is not inside).
    pub fn of_mut(self, data: &mut [u8]) -> &mut [u8] {
        data.get_mut(self.start..self.start.saturating_add(self.len))
            .unwrap_or(&mut [])
    }
}

/// The most data bytes an array may have: its object (40 bytes of header and
/// words, at most 56 of padding, the data, rounded up to 8) must not exceed
/// `isize::MAX` (19-dense-simd.md §5.2, §5.5).
pub const MAX_DATA_BYTES: usize = (isize::MAX as usize & !7) - 96;

/// The operations of `cirka_dense_map`.
pub const MAP_AXPY: i64 = 0;
pub const MAP_SCALE: i64 = 1;
pub const MAP_ADD: i64 = 2;
pub const MAP_MUL: i64 = 3;
pub const MAP_SOFTMAX: i64 = 4;

/// The element kind of a code.
pub fn kind_of(code: i64) -> Result<ElemKind, KernelError> {
    u16::try_from(code)
        .ok()
        .and_then(ElemKind::from_code)
        .ok_or(KernelError::WrongElem)
}

/// An offset, a length or an index: `OutOfBounds` when negative.
pub fn index(v: i64) -> Result<usize, KernelError> {
    usize::try_from(v).map_err(|_| KernelError::OutOfBounds)
}

/// A matrix dimension or row distance: `ShapeMismatch` when negative.
pub fn dim(v: i64) -> Result<usize, KernelError> {
    usize::try_from(v).map_err(|_| KernelError::ShapeMismatch)
}

/// `WrongElem` unless the array holds `kind`.
fn expect(a: &Arr, kind: ElemKind) -> Result<(), KernelError> {
    if a.kind == kind {
        Ok(())
    } else {
        Err(KernelError::WrongElem)
    }
}

/// `TooLarge` beyond [`MAX_DATA_BYTES`].
fn fits(bytes: usize) -> Result<usize, KernelError> {
    if bytes > MAX_DATA_BYTES {
        Err(KernelError::TooLarge)
    } else {
        Ok(bytes)
    }
}

/// The bytes of the elements `[off, off + len)` of `a`. `OutOfBounds` if the
/// range is not inside the array (the end computed with `checked_add`),
/// `BadLength` if a quantized range does not start and end on blocks.
pub fn range(a: &Arr, off: usize, len: usize) -> Result<Range, KernelError> {
    let end = off.checked_add(len).ok_or(KernelError::OutOfBounds)?;
    if end > a.n {
        return Err(KernelError::OutOfBounds);
    }
    let start = a.kind.bytes_for(off)?;
    let bytes = a.kind.bytes_for(len)?;
    if start.checked_add(bytes).is_none_or(|e| e > a.bytes) {
        return Err(KernelError::OutOfBounds);
    }
    Ok(Range { start, len: bytes })
}

/// [`range`] with the offset and the length as given (the offset checked
/// first).
fn range_at(a: &Arr, off: i64, len: usize) -> Result<Range, KernelError> {
    range(a, index(off)?, len)
}

/// All the data of `a`.
pub fn all(a: &Arr) -> Range {
    Range {
        start: 0,
        len: a.bytes,
    }
}

/// The elements `(rows - 1) * ld + cols` that a `rows x cols` row-major
/// matrix with row distance `ld` spans, 0 when it is empty (as the kernels
/// count them). `ShapeMismatch` if `ld < cols`, `TooLarge` on overflow
/// (§5.5).
pub fn matrix_extent(rows: usize, cols: usize, ld: usize) -> Result<usize, KernelError> {
    if rows == 0 || cols == 0 {
        return Ok(0);
    }
    if ld < cols {
        return Err(KernelError::ShapeMismatch);
    }
    (rows - 1)
        .checked_mul(ld)
        .and_then(|v| v.checked_add(cols))
        .ok_or(KernelError::TooLarge)
}

// ---- objects ----------------------------------------------------------------

/// `new(code, n)`: the kind, the element count and the data bytes of a new
/// array. `WrongElem` for an unknown code, `BadLength` for a negative `n`
/// or a quantized one that is not a multiple of 32, `TooLarge` when the
/// size overflows.
pub fn new(code: i64, n: i64) -> Result<(ElemKind, usize, usize), KernelError> {
    let kind = kind_of(code)?;
    let n = usize::try_from(n).map_err(|_| KernelError::BadLength)?;
    let bytes = fits(kind.bytes_for(n)?)?;
    Ok((kind, n, bytes))
}

/// The element count, kind and data bytes of an array of the kind `code`
/// made from `len` bytes in stored form (`from_bytes`). `BadLength` unless
/// `len` is a whole number of units.
pub fn from_bytes(code: i64, len: usize) -> Result<(ElemKind, usize), KernelError> {
    let kind = kind_of(code)?;
    let n = kind.elems_for_bytes(len).ok_or(KernelError::BadLength)?;
    fits(len)?;
    Ok((kind, n))
}

/// The kind, element count and data bytes of an array of the kind `code`
/// made from the 8-byte words of `len` bytes (`from_words`): reals
/// (`float`) into `F32`, `F16`, `BF16`, integers into `I8`, `U8`, `I32`.
pub fn from_words(
    code: i64,
    len: usize,
    float: bool,
) -> Result<(ElemKind, usize, usize), KernelError> {
    let kind = kind_of(code)?;
    let accepted = if float {
        kind.is_float()
    } else {
        kind.is_int()
    };
    if !accepted {
        return Err(KernelError::WrongElem);
    }
    if !len.is_multiple_of(8) {
        return Err(KernelError::BadLength);
    }
    let n = len / 8;
    let bytes = fits(kind.bytes_for(n)?)?;
    Ok((kind, n, bytes))
}

/// The bytes of the words of `to_words`: reals (`float`) from `F32`, `F16`,
/// `BF16`, `Q4_0`, `Q8_0`, integers from `I8`, `U8`, `I32`.
pub fn to_words(a: &Arr, float: bool) -> Result<usize, KernelError> {
    let ok = if float {
        a.kind.is_float() || a.kind.is_quantized()
    } else {
        a.kind.is_int()
    };
    if !ok {
        return Err(KernelError::WrongElem);
    }
    a.n.checked_mul(8)
        .filter(|&l| l <= isize::MAX as usize)
        .ok_or(KernelError::TooLarge)
}

// ---- elements -----------------------------------------------------------------

/// The index `i` of an element of `a` read or written as a real (`write`:
/// `F32`, `F16`, `BF16`; to read, also `Q4_0` and `Q8_0`).
pub fn float_elem(a: &Arr, i: i64, write: bool) -> Result<usize, KernelError> {
    if !(a.kind.is_float() || (!write && a.kind.is_quantized())) {
        return Err(KernelError::WrongElem);
    }
    elem_index(a, i)
}

/// The index `i` of an element of `a` read or written as an integer (`I8`,
/// `U8`, `I32`).
pub fn int_elem(a: &Arr, i: i64) -> Result<usize, KernelError> {
    if !a.kind.is_int() {
        return Err(KernelError::WrongElem);
    }
    elem_index(a, i)
}

fn elem_index(a: &Arr, i: i64) -> Result<usize, KernelError> {
    let i = index(i)?;
    if i >= a.n {
        return Err(KernelError::OutOfBounds);
    }
    Ok(i)
}

/// The index `i` of a byte of the data of `a`.
pub fn byte(a: &Arr, i: i64) -> Result<usize, KernelError> {
    let i = index(i)?;
    if i >= a.bytes {
        return Err(KernelError::OutOfBounds);
    }
    Ok(i)
}

// ---- kernels ----------------------------------------------------------------

/// Whether `convert` accepts the pair of kinds (19-dense-simd.md §7.1):
/// the same kind, `F32`/`F16`/`BF16` among each other, `I8`/`U8`/`I32` to
/// and from `F32`, and `F32` to and from `Q4_0`/`Q8_0`.
pub fn convert_pair(from: ElemKind, to: ElemKind) -> bool {
    use ElemKind::*;
    from == to
        || matches!(
            (from, to),
            (F32, Q4_0 | Q8_0)
                | (Q4_0 | Q8_0, F32)
                | (F32 | F16 | Bf16, F32 | F16 | Bf16)
                | (I8 | U8 | I32, F32)
                | (F32, I8 | U8 | I32)
        )
}

/// The ranges `(x, y)` and the count of `convert(x, xoff, y, yoff, n)`.
pub fn convert(
    x: &Arr,
    xoff: i64,
    y: &Arr,
    yoff: i64,
    n: i64,
) -> Result<(Range, Range, usize), KernelError> {
    if !convert_pair(x.kind, y.kind) {
        return Err(KernelError::WrongElem);
    }
    let n = index(n)?;
    let xs = range_at(x, xoff, n)?;
    let ys = range_at(y, yoff, n)?;
    Ok((xs, ys, n))
}

/// The ranges `(x, y)` and the count of `map(op, _, x, xoff, y, yoff, n)`:
/// `F32` arrays and an operation of `MAP_AXPY..=MAP_SOFTMAX`.
pub fn map(
    op: i64,
    x: &Arr,
    xoff: i64,
    y: &Arr,
    yoff: i64,
    n: i64,
) -> Result<(Range, Range, usize), KernelError> {
    expect(x, ElemKind::F32)?;
    expect(y, ElemKind::F32)?;
    if !(MAP_AXPY..=MAP_SOFTMAX).contains(&op) {
        return Err(KernelError::WrongElem);
    }
    let n = index(n)?;
    let xs = range_at(x, xoff, n)?;
    let ys = range_at(y, yoff, n)?;
    Ok((xs, ys, n))
}

/// The ranges `(x, w, y)` and the count of `rmsnorm`: `F32` arrays.
#[allow(clippy::too_many_arguments)]
pub fn rmsnorm(
    x: &Arr,
    xoff: i64,
    w: &Arr,
    woff: i64,
    y: &Arr,
    yoff: i64,
    n: i64,
) -> Result<([Range; 3], usize), KernelError> {
    expect(x, ElemKind::F32)?;
    expect(w, ElemKind::F32)?;
    expect(y, ElemKind::F32)?;
    let n = index(n)?;
    let xs = range_at(x, xoff, n)?;
    let ws = range_at(w, woff, n)?;
    let ys = range_at(y, yoff, n)?;
    Ok(([xs, ws, ys], n))
}

/// The range and the count `d` of `rope_cache(cs, csoff, _, d, _)`: an
/// `F32` array and an even `d`.
pub fn rope_cache(cs: &Arr, csoff: i64, d: i64) -> Result<(Range, usize), KernelError> {
    expect(cs, ElemKind::F32)?;
    let d = index(d)?;
    if !d.is_multiple_of(2) {
        return Err(KernelError::BadLength);
    }
    Ok((range_at(cs, csoff, d)?, d))
}

/// The ranges `(cs, y)` and the count of `rope(cs, csoff, y, yoff, n)`:
/// `F32` arrays and an even `n`.
pub fn rope(
    cs: &Arr,
    csoff: i64,
    y: &Arr,
    yoff: i64,
    n: i64,
) -> Result<(Range, Range, usize), KernelError> {
    expect(cs, ElemKind::F32)?;
    expect(y, ElemKind::F32)?;
    let n = index(n)?;
    if !n.is_multiple_of(2) {
        return Err(KernelError::BadLength);
    }
    let css = range_at(cs, csoff, n)?;
    let ys = range_at(y, yoff, n)?;
    Ok((css, ys, n))
}

/// The ranges `(x, y)` and the count of `dot(x, xoff, y, yoff, n)`:
/// `F32`·`F32`, `Q4_0`·`Q8_0` or `Q8_0`·`Q8_0`.
pub fn dot(
    x: &Arr,
    xoff: i64,
    y: &Arr,
    yoff: i64,
    n: i64,
) -> Result<(Range, Range, usize), KernelError> {
    let pair = matches!(
        (x.kind, y.kind),
        (ElemKind::F32, ElemKind::F32) | (ElemKind::Q4_0 | ElemKind::Q8_0, ElemKind::Q8_0)
    );
    if !pair {
        return Err(KernelError::WrongElem);
    }
    let n = index(n)?;
    let xs = range_at(x, xoff, n)?;
    let ys = range_at(y, yoff, n)?;
    Ok((xs, ys, n))
}

/// The checked arguments of `gemv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gemv {
    pub rows: usize,
    pub cols: usize,
    pub lda: usize,
    pub a: Range,
    pub x: Range,
    pub y: Range,
}

/// `gemv(trans, rows, cols, _, a, aoff, lda, x, xoff, _, y, yoff)`: `a` is
/// `F32`, or `Q4_0`/`Q8_0` (then `x` is `Q8_0`, `trans` is false and `cols`
/// and `lda` are multiples of 32 when the matrix is not empty), `x` is
/// otherwise `F32`, and `y` is `F32`.
#[allow(clippy::too_many_arguments)]
pub fn gemv(
    trans: bool,
    rows: i64,
    cols: i64,
    a: &Arr,
    aoff: i64,
    lda: i64,
    x: &Arr,
    xoff: i64,
    y: &Arr,
    yoff: i64,
) -> Result<Gemv, KernelError> {
    let quantized = match a.kind {
        ElemKind::F32 => false,
        ElemKind::Q4_0 | ElemKind::Q8_0 => true,
        _ => return Err(KernelError::WrongElem),
    };
    expect(
        x,
        if quantized {
            ElemKind::Q8_0
        } else {
            ElemKind::F32
        },
    )?;
    expect(y, ElemKind::F32)?;
    if quantized && trans {
        return Err(KernelError::WrongElem);
    }
    let (rows, cols, lda) = (dim(rows)?, dim(cols)?, dim(lda)?);
    if quantized && rows > 0 && cols > 0 && (!cols.is_multiple_of(32) || !lda.is_multiple_of(32)) {
        return Err(KernelError::BadLength);
    }
    let extent = matrix_extent(rows, cols, lda)?;
    let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
    let ar = range_at(a, aoff, extent)?;
    let xr = range_at(x, xoff, xn)?;
    let yr = range_at(y, yoff, yn)?;
    Ok(Gemv {
        rows,
        cols,
        lda,
        a: ar,
        x: xr,
        y: yr,
    })
}

/// The checked arguments of `gemm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gemm {
    pub m: usize,
    pub n: usize,
    pub k: usize,
    pub lda: usize,
    pub ldb: usize,
    pub ldc: usize,
    pub a: Range,
    pub b: Range,
    pub c: Range,
}

/// `gemm(ta, tb, m, n, k, _, a, aoff, lda, b, boff, ldb, _, c, coff, ldc)`
/// for `F32` matrices: op(A) is `m x k` and op(B) `k x n`; a matrix stored
/// transposed is `k x m` (`n x k`) in memory.
#[allow(clippy::too_many_arguments)]
pub fn gemm(
    ta: bool,
    tb: bool,
    m: i64,
    n: i64,
    k: i64,
    a: &Arr,
    aoff: i64,
    lda: i64,
    b: &Arr,
    boff: i64,
    ldb: i64,
    c: &Arr,
    coff: i64,
    ldc: i64,
) -> Result<Gemm, KernelError> {
    expect(a, ElemKind::F32)?;
    expect(b, ElemKind::F32)?;
    expect(c, ElemKind::F32)?;
    let (m, n, k) = (dim(m)?, dim(n)?, dim(k)?);
    let (lda, ldb, ldc) = (dim(lda)?, dim(ldb)?, dim(ldc)?);
    let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
    let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
    let a_extent = matrix_extent(a_rows, a_cols, lda)?;
    let b_extent = matrix_extent(b_rows, b_cols, ldb)?;
    let c_extent = matrix_extent(m, n, ldc)?;
    let ar = range_at(a, aoff, a_extent)?;
    let br = range_at(b, boff, b_extent)?;
    let cr = range_at(c, coff, c_extent)?;
    Ok(Gemm {
        m,
        n,
        k,
        lda,
        ldb,
        ldc,
        a: ar,
        b: br,
        c: cr,
    })
}

// ---- C memory -----------------------------------------------------------------

/// The range of the elements `[off, off + n)` of `a` that `store` and
/// `load` copy.
pub fn c_range(a: &Arr, off: i64, n: i64) -> Result<Range, KernelError> {
    let off = index(off)?;
    range(a, off, index(n)?)
}

/// `OutOfBounds` for a null C address when there are bytes to copy (the
/// last check of `store` and `load`).
pub fn c_memory(r: Range, addr: i64) -> Result<(), KernelError> {
    if r.len > 0 && addr == 0 {
        Err(KernelError::OutOfBounds)
    } else {
        Ok(())
    }
}
