//! Quantization to and from the GGML blocks `Q4_0` and `Q8_0`
//! (19-dense-simd.md §6.3).
//!
//! The layouts and the arithmetic are those of GGML's reference
//! implementation (`quantize_row_q4_0_ref`, `quantize_row_q8_0_ref`,
//! `dequantize_row_q4_0`, `dequantize_row_q8_0`), byte for byte. Both block
//! kinds hold 32 elements and start with the scale `d` as an f16 in little
//! endian:
//!
//! - `block_q4_0` (18 bytes): `d`, then 16 bytes of nibbles. Element `j`
//!   (`j < 16`) is the low nibble of byte `j`, element `j + 16` its high
//!   nibble. The value is `(q - 8) * d`.
//! - `block_q8_0` (34 bytes): `d`, then 32 signed bytes. The value is
//!   `q * d`.
//!
//! Quantization computes in f32 and only the stored scale is rounded to f16.
//! Dequantizing accepts any bytes (including an i8 of -128 and any scale).

use crate::bytes::{f32_prefix, f32_prefix_mut, kind_prefix, kind_prefix_mut, load_f32, load_u16};
use crate::error::KernelError;
use crate::half::{f16_bits_to_f32, f32_to_f16_bits};
use crate::kind::{BLOCK_ELEMS, ElemKind, Q4_0_BLOCK_BYTES, Q8_0_BLOCK_BYTES};

/// One `block_q4_0`.
pub type BlockQ4_0 = [u8; Q4_0_BLOCK_BYTES];
/// One `block_q8_0`.
pub type BlockQ8_0 = [u8; Q8_0_BLOCK_BYTES];

/// C's `roundf`: to the nearest integer, halves away from zero. Computed
/// without a libm, exactly: `v - trunc(v)` is exact, so the boundary cannot
/// be misjudged (adding 0.5 and truncating would turn 0.49999997 into 1).
pub fn round_half_away(v: f32) -> f32 {
    if v.is_nan() || v.abs() >= 8_388_608.0 {
        // NaN, infinity, or already an integer.
        return v;
    }
    let t = (v as i32) as f32;
    let diff = v - t;
    if diff >= 0.5 {
        t + 1.0
    } else if diff <= -0.5 {
        t - 1.0
    } else {
        t
    }
}

/// Quantizes one block of 32 values to `block_q4_0` (§6.3).
///
/// `max` is the element of the largest magnitude (the first one on a tie),
/// `d = max / -8`, `id = 1 / d` (0 if `d` is 0), and each element is
/// `min(15, trunc_to_i8(v * id + 8.5))` where the conversion saturates and
/// maps NaN to 0 (C leaves it undefined). The scale is stored as `f16(d)`,
/// so the block of an all-zero input starts with the bytes `00 80` (`-0.0`).
pub fn quantize_block_q4_0(x: &[f32; BLOCK_ELEMS]) -> BlockQ4_0 {
    let mut amax = 0.0f32;
    let mut max = 0.0f32;
    for &v in x {
        if amax < v.abs() {
            amax = v.abs();
            max = v;
        }
    }
    let d = max / -8.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let mut out = [0u8; Q4_0_BLOCK_BYTES];
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    for j in 0..BLOCK_ELEMS / 2 {
        let x0 = x[j] * id;
        let x1 = x[j + BLOCK_ELEMS / 2] * id;
        let xi0 = ((x0 + 8.5) as i8).min(15) as u8;
        let xi1 = ((x1 + 8.5) as i8).min(15) as u8;
        out[2 + j] = xi0 | (xi1 << 4);
    }
    out
}

/// Quantizes one block of 32 values to `block_q8_0` (§6.3).
///
/// `amax = max |v|` computed as GGML's `MAX` does, `amax = amax > |v| ? amax : |v|`
/// (a NaN becomes `amax` at its element, but the next element replaces it, so
/// a NaN that is not the last element is dropped), `d = amax / 127`,
/// `id = 1 / d` (0 if `d` is 0), each element is `roundf(v * id)` as an i8
/// (saturating, NaN to 0) and the scale is stored as `f16(d)`.
pub fn quantize_block_q8_0(x: &[f32; BLOCK_ELEMS]) -> BlockQ8_0 {
    let mut amax = 0.0f32;
    for &v in x {
        let a = v.abs();
        amax = if amax > a { amax } else { a };
    }
    let d = amax / 127.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let mut out = [0u8; Q8_0_BLOCK_BYTES];
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    for j in 0..BLOCK_ELEMS {
        out[2 + j] = (round_half_away(x[j] * id) as i8) as u8;
    }
    out
}

/// The 32 values of a `block_q4_0`: `(q - 8) * d` in f32. Defined for every
/// byte pattern.
pub fn dequantize_block_q4_0(block: &BlockQ4_0) -> [f32; BLOCK_ELEMS] {
    let d = f16_bits_to_f32(u16::from_le_bytes([block[0], block[1]]));
    let mut out = [0.0f32; BLOCK_ELEMS];
    for j in 0..BLOCK_ELEMS / 2 {
        let q = block[2 + j];
        out[j] = (i32::from(q & 0x0f) - 8) as f32 * d;
        out[j + BLOCK_ELEMS / 2] = (i32::from(q >> 4) - 8) as f32 * d;
    }
    out
}

/// The 32 values of a `block_q8_0`: `q * d` in f32. Defined for every byte
/// pattern.
pub fn dequantize_block_q8_0(block: &BlockQ8_0) -> [f32; BLOCK_ELEMS] {
    let d = f16_bits_to_f32(u16::from_le_bytes([block[0], block[1]]));
    let mut out = [0.0f32; BLOCK_ELEMS];
    for j in 0..BLOCK_ELEMS {
        out[j] = f32::from(block[2 + j] as i8) * d;
    }
    out
}

/// The 32 f32 values encoded in a 128-byte chunk.
fn load_block(chunk: &[u8]) -> [f32; BLOCK_ELEMS] {
    let mut v = [0.0f32; BLOCK_ELEMS];
    for (slot, c) in v.iter_mut().zip(chunk.as_chunks::<4>().0) {
        *slot = load_f32(c);
    }
    v
}

/// Quantizes `n` f32 values (`src`, little-endian bytes) to blocks of
/// `kind` (`Q4_0` or `Q8_0`) in `dst`. `n` must be a multiple of 32.
/// Quantization is block by block, so a prefix of whole blocks gives the same
/// bytes as quantizing it alone.
///
/// Errors: `WrongElem` for another kind, `BadLength` if `n` is not a
/// multiple of 32, `OutOfBounds` for a short `src` or `dst`.
pub fn quantize(kind: ElemKind, src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    if !kind.is_quantized() {
        return Err(KernelError::WrongElem);
    }
    let dst = kind_prefix_mut(kind, dst, n)?;
    let src = f32_prefix(src, n)?;
    for (s, d) in src
        .as_chunks::<{ 4 * BLOCK_ELEMS }>()
        .0
        .iter()
        .zip(dst.chunks_exact_mut(kind.unit_bytes()))
    {
        let v = load_block(s);
        if kind == ElemKind::Q4_0 {
            d.copy_from_slice(&quantize_block_q4_0(&v));
        } else {
            d.copy_from_slice(&quantize_block_q8_0(&v));
        }
    }
    Ok(())
}

/// Quantizes `n` f32 values to `Q4_0` (see [`quantize`]).
pub fn quantize_q4_0(src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    quantize(ElemKind::Q4_0, src, dst, n)
}

/// Quantizes `n` f32 values to `Q8_0` (see [`quantize`]).
pub fn quantize_q8_0(src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    quantize(ElemKind::Q8_0, src, dst, n)
}

/// Dequantizes `n` elements of `kind` (`Q4_0` or `Q8_0` blocks in `src`) to
/// f32 little-endian bytes in `dst`. Any bytes in `src` are accepted.
///
/// Errors: as [`quantize`].
pub fn dequantize(kind: ElemKind, src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    if !kind.is_quantized() {
        return Err(KernelError::WrongElem);
    }
    let src = kind_prefix(kind, src, n)?;
    let dst = f32_prefix_mut(dst, n)?;
    for (s, d) in src
        .chunks_exact(kind.unit_bytes())
        .zip(dst.as_chunks_mut::<{ 4 * BLOCK_ELEMS }>().0.iter_mut())
    {
        let values = if kind == ElemKind::Q4_0 {
            match s.first_chunk::<Q4_0_BLOCK_BYTES>() {
                Some(b) => dequantize_block_q4_0(b),
                None => [0.0; BLOCK_ELEMS],
            }
        } else {
            match s.first_chunk::<Q8_0_BLOCK_BYTES>() {
                Some(b) => dequantize_block_q8_0(b),
                None => [0.0; BLOCK_ELEMS],
            }
        };
        for (slot, v) in d.as_chunks_mut::<4>().0.iter_mut().zip(values) {
            *slot = v.to_le_bytes();
        }
    }
    Ok(())
}

/// Dequantizes `n` `Q4_0` elements (see [`dequantize`]).
pub fn dequantize_q4_0(src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    dequantize(ElemKind::Q4_0, src, dst, n)
}

/// Dequantizes `n` `Q8_0` elements (see [`dequantize`]).
pub fn dequantize_q8_0(src: &[u8], dst: &mut [u8], n: usize) -> Result<(), KernelError> {
    dequantize(ElemKind::Q8_0, src, dst, n)
}

/// The value of element `i` of an array of `Q4_0` or `Q8_0` blocks in
/// `data`, as dequantization computes it (§6.2: `(q - 8) * d` or `q * d` in
/// f32).
///
/// Errors: `WrongElem` for another kind, `OutOfBounds` if the block of `i`
/// is not within `data`.
pub fn dequantize_element(kind: ElemKind, data: &[u8], i: usize) -> Result<f32, KernelError> {
    if !kind.is_quantized() {
        return Err(KernelError::WrongElem);
    }
    let unit = kind.unit_bytes();
    let start = (i / BLOCK_ELEMS)
        .checked_mul(unit)
        .ok_or(KernelError::OutOfBounds)?;
    let end = start.checked_add(unit).ok_or(KernelError::OutOfBounds)?;
    let block = data.get(start..end).ok_or(KernelError::OutOfBounds)?;
    let d = f16_bits_to_f32(load_u16(block));
    let j = i % BLOCK_ELEMS;
    let qs = block.get(2..).ok_or(KernelError::OutOfBounds)?;
    if kind == ElemKind::Q4_0 {
        let byte = *qs
            .get(j % (BLOCK_ELEMS / 2))
            .ok_or(KernelError::OutOfBounds)?;
        let nibble = if j < BLOCK_ELEMS / 2 {
            byte & 0x0f
        } else {
            byte >> 4
        };
        Ok((i32::from(nibble) - 8) as f32 * d)
    } else {
        let byte = *qs.get(j).ok_or(KernelError::OutOfBounds)?;
        Ok(f32::from(byte as i8) * d)
    }
}
