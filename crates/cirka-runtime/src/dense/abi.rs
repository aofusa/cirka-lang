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

use super::object;
use crate::exception::{StaticBytes, fail_static};
use crate::object::Obj;
use cirka_kernels::{ElemKind, KernelError};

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

/// The result of an entry point that returns an integer (0 on an error).
fn int_result(r: Checked<i64>) -> i64 {
    r.unwrap_or_else(|f| {
        fail(f);
        0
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
