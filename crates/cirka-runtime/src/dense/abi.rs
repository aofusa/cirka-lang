//! The C entry points of the dense arrays (19-dense-simd.md §8.2, §8.3).
//!
//! Arrays are borrowed unless a function says otherwise; integers are
//! `i64`, reals `f64` (rounded to f32 where a kernel computes in f32).
//! Offsets and lengths count elements; a quantized range must start and end
//! on a block (a multiple of 32).
//!
//! Every entry point checks every argument before it touches data: the
//! element kinds (or the pair of kinds), the counts, `offset + length` with
//! `checked_add`, matrix shapes (with `checked_mul`), the multiples of 32
//! of quantized ranges, and that the output is writable and overlaps no
//! input. A failure is a runtime error with a static message (`dense: ...`):
//! it ends a program that does not unwind exceptions; in one
//! that does, the error is pending and the function returns at once,
//! returning 0, 0.0 or null and leaving every array unchanged. No input
//! makes the runtime panic. Past the checks, the scalar kernels of
//! `cirka-kernels` receive slices of exactly the checked ranges.

#![allow(clippy::too_many_arguments)]

use super::object::{self, Dense, Span};
use crate::exception::{StaticBytes, fail_static};
use crate::object::{BYTES, Obj, word};
use cirka_kernels::kernels::{self, LibmF32};
use cirka_kernels::{ElemKind, KernelError, elem};

// The messages of the errors (§8.3).
static BAD_LENGTH: StaticBytes<17> = StaticBytes::new(b"dense: bad length");
static OUT_OF_BOUNDS: StaticBytes<20> = StaticBytes::new(b"dense: out of bounds");
static SHAPE_MISMATCH: StaticBytes<21> = StaticBytes::new(b"dense: shape mismatch");
static WRONG_ELEM: StaticBytes<25> = StaticBytes::new(b"dense: wrong element type");
static TOO_LARGE: StaticBytes<16> = StaticBytes::new(b"dense: too large");
static ALIASED_OUTPUT: StaticBytes<21> = StaticBytes::new(b"dense: aliased output");

/// Why an entry point refused its arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The errors the kernels name too (§4.5).
    Kernel(KernelError),
    /// The output is not writable (shared, or external storage), or its
    /// range overlaps an input's. Correct compiled code never gets this:
    /// `cirka_dense_unique` comes before every write (§8.3).
    Aliased,
}

impl From<KernelError> for Failure {
    fn from(e: KernelError) -> Failure {
        Failure::Kernel(e)
    }
}

type Checked<T> = Result<T, Failure>;

/// Reports `f` as a runtime error: the end of the program, or (in a program
/// that unwinds exceptions) the pending exception, the caller then returning
/// at once.
#[cold]
#[inline(never)]
fn fail(f: Failure) {
    match f {
        Failure::Kernel(KernelError::BadLength) => fail_static(&BAD_LENGTH),
        Failure::Kernel(KernelError::OutOfBounds) => fail_static(&OUT_OF_BOUNDS),
        Failure::Kernel(KernelError::ShapeMismatch) => fail_static(&SHAPE_MISMATCH),
        Failure::Kernel(KernelError::WrongElem) => fail_static(&WRONG_ELEM),
        Failure::Kernel(KernelError::TooLarge) => fail_static(&TOO_LARGE),
        Failure::Aliased => fail_static(&ALIASED_OUTPUT),
    }
}

/// The result of an entry point that returns 0.
fn status(r: Checked<()>) -> i64 {
    if let Err(f) = r {
        fail(f);
    }
    0
}

/// The result of an entry point that returns an integer (0 on an error).
fn int_result(r: Checked<i64>) -> i64 {
    r.unwrap_or_else(|f| {
        fail(f);
        0
    })
}

/// The result of an entry point that returns a real (0.0 on an error).
fn real_result(r: Checked<f64>) -> f64 {
    r.unwrap_or_else(|f| {
        fail(f);
        0.0
    })
}

/// The result of an entry point that returns an object (null on an error).
fn obj_result(r: Checked<Obj>) -> Obj {
    r.unwrap_or_else(|f| {
        fail(f);
        core::ptr::null_mut()
    })
}

/// The element kind of a code.
fn kind_of(code: i64) -> Result<ElemKind, KernelError> {
    u16::try_from(code)
        .ok()
        .and_then(ElemKind::from_code)
        .ok_or(KernelError::WrongElem)
}

/// An offset or a length of a range: `OutOfBounds` when negative.
fn index(v: i64) -> Result<usize, KernelError> {
    usize::try_from(v).map_err(|_| KernelError::OutOfBounds)
}

/// A matrix dimension or row distance: `ShapeMismatch` when negative.
fn dim(v: i64) -> Result<usize, KernelError> {
    usize::try_from(v).map_err(|_| KernelError::ShapeMismatch)
}

/// `WrongElem` unless the array holds `kind`.
fn expect(d: &Dense, kind: ElemKind) -> Result<(), KernelError> {
    if d.kind == kind {
        Ok(())
    } else {
        Err(KernelError::WrongElem)
    }
}

/// The elements `(rows - 1) * ld + cols` that a `rows x cols` row-major
/// matrix with row distance `ld` spans, 0 when it is empty (as the kernels
/// count them). `ShapeMismatch` if `ld < cols`, `TooLarge` on overflow
/// (§5.5).
fn matrix_extent(rows: usize, cols: usize, ld: usize) -> Result<usize, KernelError> {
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

/// `Aliased` unless the array `o` is writable.
///
/// # Safety
/// `o` must be a live object.
unsafe fn require_writable(o: Obj) -> Checked<()> {
    // SAFETY: guaranteed by the caller.
    if unsafe { object::writable(o) } {
        Ok(())
    } else {
        Err(Failure::Aliased)
    }
}

/// `Aliased` if the output range shares a byte with an input range (§8.3:
/// two address comparisons per input).
fn disjoint(out: Span, inputs: &[Span]) -> Checked<()> {
    if inputs.iter().any(|s| s.overlaps(out)) {
        Err(Failure::Aliased)
    } else {
        Ok(())
    }
}

/// The data of a BYTES object.
///
/// # Safety
/// `s` must be a live object.
unsafe fn bytes_data<'a>(s: Obj) -> Result<&'a [u8], KernelError> {
    // SAFETY: a live object's header; a BYTES object's length and data.
    unsafe {
        if s.is_null() || (*s).kind != BYTES {
            return Err(KernelError::WrongElem);
        }
        Ok(crate::io::bytes_of(s))
    }
}

/// The correctly rounded f32 square root that `rmsnorm` needs (§7.6):
/// `sqrtss` (an IEEE square root; SSE is part of x86-64).
#[cfg(target_arch = "x86_64")]
fn sqrt_f32(x: f32) -> f32 {
    let mut v = x;
    // SAFETY: `sqrtss` reads and writes only the register.
    unsafe {
        core::arch::asm!("sqrtss {0}, {0}", inout(xmm_reg) v, options(pure, nomem, nostack));
    }
    v
}

/// The correctly rounded f32 square root that `rmsnorm` needs (§7.6):
/// `fsqrt` (an IEEE square root).
#[cfg(target_arch = "aarch64")]
fn sqrt_f32(x: f32) -> f32 {
    let mut v = x;
    // SAFETY: `fsqrt` reads and writes only the register.
    unsafe {
        core::arch::asm!("fsqrt {0:s}, {0:s}", inout(vreg) v, options(pure, nomem, nostack));
    }
    v
}

/// The correctly rounded f32 square root that `rmsnorm` needs (§7.6): the
/// C library's.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
fn sqrt_f32(x: f32) -> f32 {
    sqrtf(x)
}

// SAFETY: the C library's single-precision functions, defined for every
// argument (NaN and the infinities included); at most they set `errno`.
unsafe extern "C" {
    safe fn powf(x: f32, y: f32) -> f32;
    safe fn cosf(x: f32) -> f32;
    safe fn sinf(x: f32) -> f32;
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    safe fn sqrtf(x: f32) -> f32;
}

fn c_powf(x: f32, y: f32) -> f32 {
    powf(x, y)
}

fn c_cosf(x: f32) -> f32 {
    cosf(x)
}

fn c_sinf(x: f32) -> f32 {
    sinf(x)
}

// ---- objects ---------------------------------------------------------------

/// `cirka_dense_new(code, n)`: a new zero-filled array of `n` elements of
/// the kind `code` (owned). `dense: wrong element type` for an unknown
/// code, `dense: bad length` for a negative `n` or a quantized one that is
/// not a multiple of 32, `dense: too large` when the size overflows.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_dense_new(code: i64, n: i64) -> Obj {
    obj_result(new(code, n))
}

fn new(code: i64, n: i64) -> Checked<Obj> {
    let kind = kind_of(code)?;
    let n = usize::try_from(n).map_err(|_| KernelError::BadLength)?;
    let bytes = kind.bytes_for(n)?;
    // SAFETY: `bytes` is the size of `n` elements of `kind`.
    unsafe { object::alloc(kind, n, bytes) }.map_err(Failure::from)
}

/// The element count of the array `o`.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_len(o: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(
        unsafe { object::view(o) }
            .map(|d| d.n as i64)
            .map_err(Failure::from),
    )
}

/// The data bytes of the array `o`.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_bytes(o: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(
        unsafe { object::view(o) }
            .map(|d| d.bytes as i64)
            .map_err(Failure::from),
    )
}

/// The element code of the array `o`.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_code(o: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(
        unsafe { object::view(o) }
            .map(|d| i64::from(d.kind.code()))
            .map_err(Failure::from),
    )
}

/// `o` (consumed) when it is writable (count 1, storage inside), otherwise
/// a copy with its storage inside, counted in `array_copies`, and the
/// reference to `o` is dropped (§5.4, §8.1). The test and the hand-over
/// of the reference are one operation.
///
/// # Safety
/// `o` must be a live object owned by the caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_unique(o: Obj) -> Obj {
    // SAFETY: guaranteed by the caller.
    obj_result(unsafe { object::unique(o) }.map_err(Failure::from))
}

/// A copy of the array `o` with its storage inside (owned).
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_copy(o: Obj) -> Obj {
    // SAFETY: guaranteed by the caller.
    obj_result(unsafe { object::copy(o) }.map_err(Failure::from))
}

/// 1 when the array `o` may be written in place (count 1, storage inside),
/// else 0. For tests and diagnostics: compiled code uses
/// `cirka_dense_unique` (§8.1).
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_writable(o: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    unsafe { (object::view(o).is_ok() && object::writable(o)) as i64 }
}

// ---- elements --------------------------------------------------------------

/// Element `i` of the array `o` as a real: `F32`, `F16`, `BF16` exactly,
/// `Q4_0` and `Q8_0` dequantized.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_get_f(o: Obj, i: i64) -> f64 {
    // SAFETY: guaranteed by the caller.
    real_result(unsafe { get_f(o, i) })
}

unsafe fn get_f(o: Obj, i: i64) -> Checked<f64> {
    // SAFETY: a live array; nothing writes its data during the call.
    unsafe {
        let d = object::view(o)?;
        if !(d.kind.is_float() || d.kind.is_quantized()) {
            return Err(KernelError::WrongElem.into());
        }
        let i = index(i)?;
        if i >= d.n {
            return Err(KernelError::OutOfBounds.into());
        }
        elem::get_float(d.kind, d.all().bytes(), i).map_err(Failure::from)
    }
}

/// Element `i` of the array `o` (`I8`, `U8`, `I32`) as an integer.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_get_i(o: Obj, i: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(unsafe { get_i(o, i) })
}

unsafe fn get_i(o: Obj, i: i64) -> Checked<i64> {
    // SAFETY: a live array; nothing writes its data during the call.
    unsafe {
        let d = object::view(o)?;
        if !d.kind.is_int() {
            return Err(KernelError::WrongElem.into());
        }
        let i = index(i)?;
        if i >= d.n {
            return Err(KernelError::OutOfBounds.into());
        }
        elem::get_int(d.kind, d.all().bytes(), i).map_err(Failure::from)
    }
}

/// Writes the real `x` to element `i` of the writable array `o` (`F32`,
/// `F16`, `BF16`), rounding from f64 to nearest even. Returns 0.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_set_f(o: Obj, i: i64, x: f64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { set_f(o, i, x) })
}

unsafe fn set_f(o: Obj, i: i64, x: f64) -> Checked<()> {
    // SAFETY: a live array, writable (checked), so nothing else reads it.
    unsafe {
        let d = object::view(o)?;
        if !d.kind.is_float() {
            return Err(KernelError::WrongElem.into());
        }
        let i = index(i)?;
        if i >= d.n {
            return Err(KernelError::OutOfBounds.into());
        }
        require_writable(o)?;
        elem::set_float(d.kind, d.all().bytes_mut(), i, x).map_err(Failure::from)
    }
}

/// Writes the integer `x` to element `i` of the writable array `o` (`I8`,
/// `U8`, `I32`), keeping its low bits. Returns 0.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_set_i(o: Obj, i: i64, x: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { set_i(o, i, x) })
}

unsafe fn set_i(o: Obj, i: i64, x: i64) -> Checked<()> {
    // SAFETY: a live array, writable (checked), so nothing else reads it.
    unsafe {
        let d = object::view(o)?;
        if !d.kind.is_int() {
            return Err(KernelError::WrongElem.into());
        }
        let i = index(i)?;
        if i >= d.n {
            return Err(KernelError::OutOfBounds.into());
        }
        require_writable(o)?;
        elem::set_int(d.kind, d.all().bytes_mut(), i, x).map_err(Failure::from)
    }
}

/// Byte `i` of the data of the array `o` (`0 <= i < bytes`).
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_byte(o: Obj, i: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(unsafe { byte(o, i) })
}

unsafe fn byte(o: Obj, i: i64) -> Checked<i64> {
    // SAFETY: a live array; nothing writes its data during the call.
    unsafe {
        let d = object::view(o)?;
        let i = index(i)?;
        let b = d.all().bytes().get(i).copied();
        Ok(i64::from(b.ok_or(KernelError::OutOfBounds)?))
    }
}

// ---- conversions with byte strings and words -------------------------------

/// A new array of the kind `code` (owned) holding the bytes of the BYTES
/// object `s` in its stored form: their number must be a whole number of
/// units (`dense: bad length`).
///
/// # Safety
/// `s` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_from_bytes(code: i64, s: Obj) -> Obj {
    // SAFETY: guaranteed by the caller.
    obj_result(unsafe { from_bytes(code, s) })
}

unsafe fn from_bytes(code: i64, s: Obj) -> Checked<Obj> {
    // SAFETY: a live BYTES object; the new array has as many data bytes.
    unsafe {
        let kind = kind_of(code)?;
        let src = bytes_data(s)?;
        let n = kind
            .elems_for_bytes(src.len())
            .ok_or(KernelError::BadLength)?;
        let o = object::alloc(kind, n, src.len())?;
        if !src.is_empty() {
            core::ptr::copy_nonoverlapping(src.as_ptr(), *word(o, 1) as *mut u8, src.len());
        }
        Ok(o)
    }
}

/// A new array of the kind `code` (owned) from the 8-byte words of the
/// BYTES object `s` (an unboxed array): reals (`float` not 0) to `F32`,
/// `F16` or `BF16`, rounded to nearest even, or integers (`float` 0) to
/// `I8`, `U8` or `I32`, keeping their low bits.
///
/// # Safety
/// `s` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_from_words(code: i64, s: Obj, float: i64) -> Obj {
    // SAFETY: guaranteed by the caller.
    obj_result(unsafe { from_words(code, s, float != 0) })
}

unsafe fn from_words(code: i64, s: Obj, float: bool) -> Checked<Obj> {
    // SAFETY: a live BYTES object; the new array is this function's alone.
    unsafe {
        let kind = kind_of(code)?;
        let accepted = if float {
            kind.is_float()
        } else {
            kind.is_int()
        };
        if !accepted {
            return Err(KernelError::WrongElem.into());
        }
        let src = bytes_data(s)?;
        if !src.len().is_multiple_of(8) {
            return Err(KernelError::BadLength.into());
        }
        let n = src.len() / 8;
        let bytes = kind.bytes_for(n)?;
        let o = object::alloc(kind, n, bytes)?;
        let data = object::view(o)?.all().bytes_mut();
        for (i, w) in src.as_chunks::<8>().0.iter().enumerate() {
            let r = if float {
                elem::set_float(kind, data, i, f64::from_ne_bytes(*w))
            } else {
                elem::set_int(kind, data, i, i64::from_ne_bytes(*w))
            };
            if let Err(e) = r {
                crate::object::cirka_drop(o);
                return Err(e.into());
            }
        }
        Ok(o)
    }
}

/// A new BYTES object (owned) holding the elements of the array `o` as
/// 8-byte words (an unboxed array): reals (`float` not 0) from `F32`,
/// `F16`, `BF16` (exact) or `Q4_0`, `Q8_0` (dequantized), or integers
/// (`float` 0) from `I8`, `U8`, `I32`.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_to_words(o: Obj, float: i64) -> Obj {
    // SAFETY: guaranteed by the caller.
    obj_result(unsafe { to_words(o, float != 0) })
}

unsafe fn to_words(o: Obj, float: bool) -> Checked<Obj> {
    // SAFETY: a live array, only read; the new BYTES object of `len` bytes
    // is this function's alone.
    unsafe {
        let d = object::view(o)?;
        let ok = if float {
            d.kind.is_float() || d.kind.is_quantized()
        } else {
            d.kind.is_int()
        };
        if !ok {
            return Err(KernelError::WrongElem.into());
        }
        let len =
            d.n.checked_mul(8)
                .filter(|&l| l <= isize::MAX as usize)
                .ok_or(KernelError::TooLarge)?;
        let src = d.all().bytes();
        let out = crate::cirka_bytes_new(len as i64);
        let dst = Span {
            ptr: word(out, 1) as *mut u8,
            len,
        }
        .bytes_mut();
        for (i, w) in dst.as_chunks_mut::<8>().0.iter_mut().enumerate() {
            let r = if float {
                elem::get_float(d.kind, src, i).map(f64::to_ne_bytes)
            } else {
                elem::get_int(d.kind, src, i).map(i64::to_ne_bytes)
            };
            match r {
                Ok(b) => *w = b,
                Err(e) => {
                    crate::object::cirka_drop(out);
                    return Err(e.into());
                }
            }
        }
        Ok(out)
    }
}

// ---- kernels ---------------------------------------------------------------

/// Whether `convert` accepts the pair of kinds (19-dense-simd.md §7.1):
/// the same kind, `F32`/`F16`/`BF16` among each other, `I8`/`U8`/`I32` to
/// and from `F32`, and `F32` to and from `Q4_0`/`Q8_0`.
fn convert_pair(from: ElemKind, to: ElemKind) -> bool {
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

/// Converts the `n` elements of `x` from `xoff` into the writable `y` from
/// `yoff`, dispatching on the pair of kinds: rounding between floats,
/// integers to and from `F32`, quantizing and dequantizing (§6, §7.1).
/// Returns 0.
///
/// # Safety
/// `x` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_convert(x: Obj, xoff: i64, y: Obj, yoff: i64, n: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { convert(x, xoff, y, yoff, n) })
}

unsafe fn convert(x: Obj, xoff: i64, y: Obj, yoff: i64, n: i64) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (xd, yd) = (object::view(x)?, object::view(y)?);
        if !convert_pair(xd.kind, yd.kind) {
            return Err(KernelError::WrongElem.into());
        }
        let n = index(n)?;
        let xs = xd.span(index(xoff)?, n)?;
        let ys = yd.span(index(yoff)?, n)?;
        require_writable(y)?;
        disjoint(ys, &[xs])?;
        elem::convert(xd.kind, xs.bytes(), yd.kind, ys.bytes_mut(), n).map_err(Failure::from)
    }
}

/// The operations of `cirka_dense_map`.
pub const MAP_AXPY: i64 = 0;
pub const MAP_SCALE: i64 = 1;
pub const MAP_ADD: i64 = 2;
pub const MAP_MUL: i64 = 3;
pub const MAP_SOFTMAX: i64 = 4;

/// An element-wise kernel over `n` elements of the `F32` arrays `x` (from
/// `xoff`) and `y` (writable, from `yoff`), by `op`: `MAP_AXPY` (yᵢ ← yᵢ +
/// α·xᵢ), `MAP_SCALE` (yᵢ ← α·xᵢ), `MAP_ADD` (yᵢ ← yᵢ + xᵢ), `MAP_MUL`
/// (yᵢ ← yᵢ·xᵢ), `MAP_SOFTMAX` (y ← softmax x; α unused). Another `op` is
/// `dense: wrong element type`. Returns 0.
///
/// # Safety
/// `x` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_map(
    op: i64,
    alpha: f64,
    x: Obj,
    xoff: i64,
    y: Obj,
    yoff: i64,
    n: i64,
) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { map(op, alpha, x, xoff, y, yoff, n) })
}

unsafe fn map(op: i64, alpha: f64, x: Obj, xoff: i64, y: Obj, yoff: i64, n: i64) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (xd, yd) = (object::view(x)?, object::view(y)?);
        expect(&xd, ElemKind::F32)?;
        expect(&yd, ElemKind::F32)?;
        if !(MAP_AXPY..=MAP_SOFTMAX).contains(&op) {
            return Err(KernelError::WrongElem.into());
        }
        let n = index(n)?;
        let xs = xd.span(index(xoff)?, n)?;
        let ys = yd.span(index(yoff)?, n)?;
        require_writable(y)?;
        disjoint(ys, &[xs])?;
        let (xb, yb) = (xs.bytes(), ys.bytes_mut());
        let a = alpha as f32;
        let r = match op {
            MAP_AXPY => kernels::axpy(a, xb, yb, n),
            MAP_SCALE => kernels::scale(a, xb, yb, n),
            MAP_ADD => kernels::add(xb, yb, n),
            MAP_MUL => kernels::mul(xb, yb, n),
            _ => kernels::softmax(xb, yb, n),
        };
        r.map_err(Failure::from)
    }
}

/// yᵢ ← (xᵢ·s)·wᵢ with s = 1/sqrt(mean(x²) + ε) over `n` elements of the
/// `F32` arrays `x`, `w` and the writable `y` (§7.1). Returns 0.
///
/// # Safety
/// `x`, `w` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_rmsnorm(
    x: Obj,
    xoff: i64,
    w: Obj,
    woff: i64,
    y: Obj,
    yoff: i64,
    n: i64,
    eps: f64,
) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { rmsnorm(x, xoff, w, woff, y, yoff, n, eps) })
}

unsafe fn rmsnorm(
    x: Obj,
    xoff: i64,
    w: Obj,
    woff: i64,
    y: Obj,
    yoff: i64,
    n: i64,
    eps: f64,
) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (xd, wd, yd) = (object::view(x)?, object::view(w)?, object::view(y)?);
        expect(&xd, ElemKind::F32)?;
        expect(&wd, ElemKind::F32)?;
        expect(&yd, ElemKind::F32)?;
        let n = index(n)?;
        let xs = xd.span(index(xoff)?, n)?;
        let ws = wd.span(index(woff)?, n)?;
        let ys = yd.span(index(yoff)?, n)?;
        require_writable(y)?;
        disjoint(ys, &[xs, ws])?;
        kernels::rmsnorm(
            xs.bytes(),
            ws.bytes(),
            eps as f32,
            ys.bytes_mut(),
            n,
            sqrt_f32,
        )
        .map_err(Failure::from)
    }
}

/// The rotation table of the position `pos` for `d` dimensions (`d` even,
/// `d` elements from `csoff` of the writable `F32` array `cs`): pair `i` is
/// cos θᵢ, sin θᵢ with θ₀ = pos and θᵢ₊₁ = θᵢ·base^(-2/d), with the C
/// library's `powf`, `cosf` and `sinf` (§7.6). Returns 0.
///
/// # Safety
/// `cs` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_rope_cache(
    cs: Obj,
    csoff: i64,
    pos: i64,
    d: i64,
    base: f64,
) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { rope_cache(cs, csoff, pos, d, base) })
}

unsafe fn rope_cache(cs: Obj, csoff: i64, pos: i64, d: i64, base: f64) -> Checked<()> {
    // SAFETY: a live array; the range is checked to lie in its data, and
    // the array is writable.
    unsafe {
        let cd = object::view(cs)?;
        expect(&cd, ElemKind::F32)?;
        let d = index(d)?;
        if !d.is_multiple_of(2) {
            return Err(KernelError::BadLength.into());
        }
        let css = cd.span(index(csoff)?, d)?;
        require_writable(cs)?;
        let libm = LibmF32 {
            powf: c_powf,
            cosf: c_cosf,
            sinf: c_sinf,
        };
        kernels::rope_cache(pos as f32, d, base as f32, css.bytes_mut(), &libm)
            .map_err(Failure::from)
    }
}

/// Rotates the `n / 2` pairs of the writable `F32` array `y` (from `yoff`,
/// `n` even) with the table of `cs` (from `csoff`): (a, b) ← (a·c − b·s,
/// a·s + b·c). Returns 0.
///
/// # Safety
/// `cs` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_rope(cs: Obj, csoff: i64, y: Obj, yoff: i64, n: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { rope(cs, csoff, y, yoff, n) })
}

unsafe fn rope(cs: Obj, csoff: i64, y: Obj, yoff: i64, n: i64) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (cd, yd) = (object::view(cs)?, object::view(y)?);
        expect(&cd, ElemKind::F32)?;
        expect(&yd, ElemKind::F32)?;
        let n = index(n)?;
        if !n.is_multiple_of(2) {
            return Err(KernelError::BadLength.into());
        }
        let css = cd.span(index(csoff)?, n)?;
        let ys = yd.span(index(yoff)?, n)?;
        require_writable(y)?;
        disjoint(ys, &[css])?;
        kernels::rope(css.bytes(), ys.bytes_mut(), n).map_err(Failure::from)
    }
}

/// Σ xᵢyᵢ over `n` elements of `x` (from `xoff`) and `y` (from `yoff`):
/// `F32`·`F32`, `Q4_0`·`Q8_0` or `Q8_0`·`Q8_0` (§7.1, §7.5).
///
/// # Safety
/// `x` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_dot(x: Obj, xoff: i64, y: Obj, yoff: i64, n: i64) -> f64 {
    // SAFETY: guaranteed by the caller.
    real_result(unsafe { dot(x, xoff, y, yoff, n) })
}

unsafe fn dot(x: Obj, xoff: i64, y: Obj, yoff: i64, n: i64) -> Checked<f64> {
    // SAFETY: live arrays, only read; the ranges are checked to lie in
    // their data.
    unsafe {
        let (xd, yd) = (object::view(x)?, object::view(y)?);
        let pair = matches!(
            (xd.kind, yd.kind),
            (ElemKind::F32, ElemKind::F32) | (ElemKind::Q4_0 | ElemKind::Q8_0, ElemKind::Q8_0)
        );
        if !pair {
            return Err(KernelError::WrongElem.into());
        }
        let n = index(n)?;
        let xs = xd.span(index(xoff)?, n)?;
        let ys = yd.span(index(yoff)?, n)?;
        let s = kernels::dot(xd.kind, xs.bytes(), yd.kind, ys.bytes(), n)?;
        Ok(f64::from(s))
    }
}

/// y ← α·op(A)·x + β·y (§7.1). A is a `rows x cols` row-major matrix with
/// row distance `lda` from element `aoff` of `a` (`F32`, or `Q4_0`/`Q8_0`
/// weights with `Q8_0` activations `x`, not transposed, `cols`, `lda` and
/// `aoff` multiples of 32); op(A) is A, or its transpose if `trans` is not
/// 0. `x` (from `xoff`) has `cols` elements (`rows` transposed) and the
/// writable `F32` array `y` (from `yoff`) `rows` (`cols`). If β is 0, `y`
/// is not read. Returns 0.
///
/// # Safety
/// `a`, `x` and `y` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_gemv(
    trans: i64,
    rows: i64,
    cols: i64,
    alpha: f64,
    a: Obj,
    aoff: i64,
    lda: i64,
    x: Obj,
    xoff: i64,
    beta: f64,
    y: Obj,
    yoff: i64,
) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe {
        gemv(
            trans != 0,
            rows,
            cols,
            alpha,
            a,
            aoff,
            lda,
            x,
            xoff,
            beta,
            y,
            yoff,
        )
    })
}

unsafe fn gemv(
    trans: bool,
    rows: i64,
    cols: i64,
    alpha: f64,
    a: Obj,
    aoff: i64,
    lda: i64,
    x: Obj,
    xoff: i64,
    beta: f64,
    y: Obj,
    yoff: i64,
) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (ad, xd, yd) = (object::view(a)?, object::view(x)?, object::view(y)?);
        let quantized = match ad.kind {
            ElemKind::F32 => false,
            ElemKind::Q4_0 | ElemKind::Q8_0 => true,
            _ => return Err(KernelError::WrongElem.into()),
        };
        expect(
            &xd,
            if quantized {
                ElemKind::Q8_0
            } else {
                ElemKind::F32
            },
        )?;
        expect(&yd, ElemKind::F32)?;
        if quantized && trans {
            return Err(KernelError::WrongElem.into());
        }
        let (rows, cols, lda) = (dim(rows)?, dim(cols)?, dim(lda)?);
        if quantized
            && rows > 0
            && cols > 0
            && (!cols.is_multiple_of(32) || !lda.is_multiple_of(32))
        {
            return Err(KernelError::BadLength.into());
        }
        let extent = matrix_extent(rows, cols, lda)?;
        let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
        let as_ = ad.span(index(aoff)?, extent)?;
        let xs = xd.span(index(xoff)?, xn)?;
        let ys = yd.span(index(yoff)?, yn)?;
        require_writable(y)?;
        disjoint(ys, &[as_, xs])?;
        kernels::gemv(
            trans,
            rows,
            cols,
            alpha as f32,
            ad.kind,
            as_.bytes(),
            lda,
            xs.bytes(),
            beta as f32,
            ys.bytes_mut(),
        )
        .map_err(Failure::from)
    }
}

/// C ← α·op(A)·op(B) + β·C for `F32` matrices (§7.1, §7.4): op(A) is
/// `m x k` and op(B) `k x n`; a matrix stored transposed (`ta`, `tb` not
/// 0) is `k x m` (`n x k`) in memory. All are row-major with row distances
/// `lda`, `ldb`, `ldc` from elements `aoff`, `boff`, `coff`; `c` is
/// writable. If β is 0, C is not read. Returns 0.
///
/// # Safety
/// `a`, `b` and `c` must be live objects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_gemm(
    ta: i64,
    tb: i64,
    m: i64,
    n: i64,
    k: i64,
    alpha: f64,
    a: Obj,
    aoff: i64,
    lda: i64,
    b: Obj,
    boff: i64,
    ldb: i64,
    beta: f64,
    c: Obj,
    coff: i64,
    ldc: i64,
) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe {
        gemm(
            ta != 0,
            tb != 0,
            m,
            n,
            k,
            alpha,
            a,
            aoff,
            lda,
            b,
            boff,
            ldb,
            beta,
            c,
            coff,
            ldc,
        )
    })
}

unsafe fn gemm(
    ta: bool,
    tb: bool,
    m: i64,
    n: i64,
    k: i64,
    alpha: f64,
    a: Obj,
    aoff: i64,
    lda: i64,
    b: Obj,
    boff: i64,
    ldb: i64,
    beta: f64,
    c: Obj,
    coff: i64,
    ldc: i64,
) -> Checked<()> {
    // SAFETY: live arrays; the ranges are checked to lie in their data, the
    // output is writable and overlaps no input.
    unsafe {
        let (ad, bd, cd) = (object::view(a)?, object::view(b)?, object::view(c)?);
        expect(&ad, ElemKind::F32)?;
        expect(&bd, ElemKind::F32)?;
        expect(&cd, ElemKind::F32)?;
        let (m, n, k) = (dim(m)?, dim(n)?, dim(k)?);
        let (lda, ldb, ldc) = (dim(lda)?, dim(ldb)?, dim(ldc)?);
        let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
        let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
        let a_extent = matrix_extent(a_rows, a_cols, lda)?;
        let b_extent = matrix_extent(b_rows, b_cols, ldb)?;
        let c_extent = matrix_extent(m, n, ldc)?;
        let as_ = ad.span(index(aoff)?, a_extent)?;
        let bs = bd.span(index(boff)?, b_extent)?;
        let cs = cd.span(index(coff)?, c_extent)?;
        require_writable(c)?;
        disjoint(cs, &[as_, bs])?;
        kernels::gemm(
            ta,
            tb,
            m,
            n,
            k,
            alpha as f32,
            as_.bytes(),
            lda,
            bs.bytes(),
            ldb,
            beta as f32,
            cs.bytes_mut(),
            ldc,
        )
        .map_err(Failure::from)
    }
}

// ---- C memory --------------------------------------------------------------

/// The data address of the array `o`, for C to use while `o` is alive
/// (objects never move). A raw address at the FFI boundary, as
/// `cirka_bytes_addr`.
///
/// # Safety
/// `o` must be a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_addr(o: Obj) -> i64 {
    // SAFETY: guaranteed by the caller.
    int_result(
        unsafe { object::view(o) }
            .map(|d| d.data as i64)
            .map_err(Failure::from),
    )
}

/// Does nothing with the array `o`: a use of `o` after C used its address,
/// so that `o` is not freed before. Returns 0.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_dense_touch(_o: Obj) -> i64 {
    0
}

/// Copies the bytes of the elements `[off, off + n)` of the array `o` to C
/// memory at `addr` (a null `addr` with bytes to copy is `dense: out of
/// bounds`). Returns 0.
///
/// # Safety
/// `o` must be a live object. That `addr` can be written for the bytes is
/// the program's responsibility, as with `cirka_bytes_store`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_store(o: Obj, off: i64, n: i64, addr: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { store(o, off, n, addr) })
}

unsafe fn store(o: Obj, off: i64, n: i64, addr: i64) -> Checked<()> {
    // SAFETY: a live array; the range is checked to lie in its data; the
    // destination is the program's (above), and may overlap the data.
    unsafe {
        let d = object::view(o)?;
        let s = d.span(index(off)?, index(n)?)?;
        if s.len > 0 {
            if addr == 0 {
                return Err(KernelError::OutOfBounds.into());
            }
            core::ptr::copy(s.ptr, addr as usize as *mut u8, s.len);
        }
        Ok(())
    }
}

/// Overwrites the bytes of the elements `[off, off + n)` of the writable
/// array `o` with as many bytes from C memory at `addr` (a null `addr`
/// with bytes to copy is `dense: out of bounds`). Returns 0.
///
/// # Safety
/// `o` must be a live object. That `addr` can be read for the bytes is the
/// program's responsibility, as with `cirka_bytes_load`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cirka_dense_load(o: Obj, off: i64, n: i64, addr: i64) -> i64 {
    // SAFETY: guaranteed by the caller.
    status(unsafe { load(o, off, n, addr) })
}

unsafe fn load(o: Obj, off: i64, n: i64, addr: i64) -> Checked<()> {
    // SAFETY: a live array, writable (checked); the range is checked to lie
    // in its data; the source is the program's (above), and may overlap the
    // data.
    unsafe {
        let d = object::view(o)?;
        let s = d.span(index(off)?, index(n)?)?;
        require_writable(o)?;
        if s.len > 0 {
            if addr == 0 {
                return Err(KernelError::OutOfBounds.into());
            }
            core::ptr::copy(addr as usize as *const u8, s.ptr, s.len);
        }
        Ok(())
    }
}

/// The kernels in use: 0 = scalar, 1 = AVX2, 2 = NEON (§8.4). The SIMD
/// paths come later (FEAT-0329): always 0 here.
#[unsafe(no_mangle)]
pub extern "C" fn cirka_dense_kernels() -> i64 {
    0
}
