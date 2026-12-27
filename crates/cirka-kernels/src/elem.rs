//! Reading and writing single elements as `Float` and `Int`
//! (19-dense-simd.md §4.1, §6.2), and the bulk conversions between kinds.

use crate::bytes::{kind_prefix, kind_prefix_mut, load_f32, load_u16, store_f32, store_u16};
use crate::error::KernelError;
use crate::half::{
    bf16_bits_to_f32, bf16_bits_to_f64, f16_bits_to_f32, f16_bits_to_f64, f32_to_bf16_bits,
    f32_to_f16_bits, f64_to_bf16_bits, f64_to_f16_bits, wrap_i8, wrap_i32, wrap_u8,
};
use crate::kind::ElemKind;
use crate::quant::{dequantize, dequantize_element, quantize};

/// The bytes of element `i` (each `size` bytes).
fn elem_bytes(data: &[u8], i: usize, size: usize) -> Result<&[u8], KernelError> {
    let start = i.checked_mul(size).ok_or(KernelError::OutOfBounds)?;
    let end = start.checked_add(size).ok_or(KernelError::OutOfBounds)?;
    data.get(start..end).ok_or(KernelError::OutOfBounds)
}

fn elem_bytes_mut(data: &mut [u8], i: usize, size: usize) -> Result<&mut [u8], KernelError> {
    let start = i.checked_mul(size).ok_or(KernelError::OutOfBounds)?;
    let end = start.checked_add(size).ok_or(KernelError::OutOfBounds)?;
    data.get_mut(start..end).ok_or(KernelError::OutOfBounds)
}

/// Element `i` as a `Float`: exact for `F32`, `F16`, `Bf16`; the dequantized
/// value for `Q4_0` and `Q8_0` (§6.2).
///
/// Errors: `WrongElem` for an integer kind, `OutOfBounds` for a bad index.
pub fn get_float(kind: ElemKind, data: &[u8], i: usize) -> Result<f64, KernelError> {
    match kind {
        ElemKind::F32 => Ok(f64::from(load_f32(elem_bytes(data, i, 4)?))),
        ElemKind::F16 => Ok(f16_bits_to_f64(load_u16(elem_bytes(data, i, 2)?))),
        ElemKind::Bf16 => Ok(bf16_bits_to_f64(load_u16(elem_bytes(data, i, 2)?))),
        ElemKind::Q4_0 | ElemKind::Q8_0 => Ok(f64::from(dequantize_element(kind, data, i)?)),
        _ => Err(KernelError::WrongElem),
    }
}

/// Writes a `Float` to element `i` of an `F32`, `F16` or `Bf16` array,
/// rounding directly from f64 to nearest even (§6.2).
///
/// Errors: `WrongElem` for any other kind (a quantized element is never
/// written alone, §4.1), `OutOfBounds` for a bad index.
pub fn set_float(kind: ElemKind, data: &mut [u8], i: usize, x: f64) -> Result<(), KernelError> {
    match kind {
        ElemKind::F32 => store_f32(elem_bytes_mut(data, i, 4)?, x as f32),
        ElemKind::F16 => store_u16(elem_bytes_mut(data, i, 2)?, f64_to_f16_bits(x)),
        ElemKind::Bf16 => store_u16(elem_bytes_mut(data, i, 2)?, f64_to_bf16_bits(x)),
        _ => return Err(KernelError::WrongElem),
    }
    Ok(())
}

/// Element `i` of an `I8`, `U8` or `I32` array as an `Int` (sign extension,
/// zero extension for `U8`).
///
/// Errors: `WrongElem` for another kind, `OutOfBounds` for a bad index.
pub fn get_int(kind: ElemKind, data: &[u8], i: usize) -> Result<i64, KernelError> {
    match kind {
        ElemKind::I8 => Ok(i64::from(load_i8(elem_bytes(data, i, 1)?))),
        ElemKind::U8 => Ok(i64::from(load_u8(elem_bytes(data, i, 1)?))),
        ElemKind::I32 => Ok(i64::from(load_i32(elem_bytes(data, i, 4)?))),
        _ => Err(KernelError::WrongElem),
    }
}

/// Writes an `Int` to element `i` of an `I8`, `U8` or `I32` array, keeping
/// the low bits (§6.2).
///
/// Errors: `WrongElem` for another kind, `OutOfBounds` for a bad index.
pub fn set_int(kind: ElemKind, data: &mut [u8], i: usize, x: i64) -> Result<(), KernelError> {
    match kind {
        ElemKind::I8 => store_bytes(elem_bytes_mut(data, i, 1)?, &[wrap_i8(x) as u8]),
        ElemKind::U8 => store_bytes(elem_bytes_mut(data, i, 1)?, &[wrap_u8(x)]),
        ElemKind::I32 => store_bytes(elem_bytes_mut(data, i, 4)?, &wrap_i32(x).to_le_bytes()),
        _ => return Err(KernelError::WrongElem),
    }
    Ok(())
}

fn store_bytes(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.iter_mut().zip(src) {
        *d = *s;
    }
}

fn load_i8(b: &[u8]) -> i8 {
    b.first().map_or(0, |&v| v as i8)
}

fn load_u8(b: &[u8]) -> u8 {
    b.first().copied().unwrap_or(0)
}

fn load_i32(b: &[u8]) -> i32 {
    b.first_chunk::<4>().map_or(0, |c| i32::from_le_bytes(*c))
}

/// An f32 to an `I8`/`U8`/`I32` element for [`convert`]: toward zero,
/// saturating at the ends of the range, NaN to 0.
fn f32_to_int_bytes(to: ElemKind, x: f32, dst: &mut [u8]) {
    match to {
        ElemKind::I8 => store_bytes(dst, &[(x as i8) as u8]),
        ElemKind::U8 => store_bytes(dst, &[x as u8]),
        _ => store_bytes(dst, &(x as i32).to_le_bytes()),
    }
}

/// An element of a float or integer kind as an f32, for [`convert`].
fn element_as_f32(from: ElemKind, b: &[u8]) -> f32 {
    match from {
        ElemKind::F16 => f16_bits_to_f32(load_u16(b)),
        ElemKind::Bf16 => bf16_bits_to_f32(load_u16(b)),
        ElemKind::I8 => f32::from(load_i8(b)),
        ElemKind::U8 => f32::from(load_u8(b)),
        ElemKind::I32 => load_i32(b) as f32,
        _ => load_f32(b),
    }
}

/// Converts `n` elements from `from` (in `src`) to `to` (in `dst`)
/// (19-dense-simd.md §7.1).
///
/// - `F32`, `F16` and `Bf16` convert among each other through f32, rounding
///   to nearest even (§6.1); widening is exact.
/// - `I8`, `U8` and `I32` convert to and from `F32`: an integer to f32 is
///   exact except for `I32` beyond 2^24 (nearest even); an f32 to an integer
///   truncates toward zero, saturates at the ends of the range and maps NaN
///   to 0.
/// - `F32` to `Q4_0`/`Q8_0` is [`quantize`], and `Q4_0`/`Q8_0` to `F32` is
///   [`dequantize`].
/// - The same kind on both sides copies the bytes.
///
/// Any other pair is `WrongElem`. `BadLength` if `n` is not a multiple of the
/// block size of a quantized side, `OutOfBounds` for a short slice.
pub fn convert(
    from: ElemKind,
    src: &[u8],
    to: ElemKind,
    dst: &mut [u8],
    n: usize,
) -> Result<(), KernelError> {
    use ElemKind::*;
    if from == to {
        let s = kind_prefix(from, src, n)?;
        let d = kind_prefix_mut(to, dst, n)?;
        store_bytes(d, s);
        return Ok(());
    }
    match (from, to) {
        (F32, Q4_0 | Q8_0) => quantize(to, src, dst, n),
        (Q4_0 | Q8_0, F32) => dequantize(from, src, dst, n),
        (F32 | F16 | Bf16, F32 | F16 | Bf16) => convert_float(from, src, to, dst, n),
        (I8 | U8 | I32, F32) | (F32, I8 | U8 | I32) => convert_float(from, src, to, dst, n),
        _ => Err(KernelError::WrongElem),
    }
}

/// The element-wise conversions of [`convert`] that go through an f32.
fn convert_float(
    from: ElemKind,
    src: &[u8],
    to: ElemKind,
    dst: &mut [u8],
    n: usize,
) -> Result<(), KernelError> {
    let s = kind_prefix(from, src, n)?;
    let d = kind_prefix_mut(to, dst, n)?;
    let (from_size, to_size) = (from.unit_bytes(), to.unit_bytes());
    for (sc, dc) in s.chunks_exact(from_size).zip(d.chunks_exact_mut(to_size)) {
        let x = element_as_f32(from, sc);
        match to {
            ElemKind::F32 => store_f32(dc, x),
            ElemKind::F16 => store_u16(dc, f32_to_f16_bits(x)),
            ElemKind::Bf16 => store_u16(dc, f32_to_bf16_bits(x)),
            _ => f32_to_int_bytes(to, x, dc),
        }
    }
    Ok(())
}
