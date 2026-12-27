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

use super::object::{self, Span};
use crate::exception::{StaticBytes, fail_static};
use crate::object::{BYTES, Obj, word};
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
