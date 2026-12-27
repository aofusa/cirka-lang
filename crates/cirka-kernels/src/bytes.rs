//! Panic-free little-endian loads and stores on byte slices, and the
//! extent checks shared by the kernels.

use crate::error::KernelError;
use crate::kind::ElemKind;

/// The f32 stored in the first four bytes of `b` (0 if `b` is shorter, which
/// the callers' length checks rule out).
pub(crate) fn load_f32(b: &[u8]) -> f32 {
    match b.first_chunk::<4>() {
        Some(c) => f32::from_le_bytes(*c),
        None => 0.0,
    }
}

/// The u16 stored in the first two bytes of `b` (0 if `b` is shorter).
pub(crate) fn load_u16(b: &[u8]) -> u16 {
    match b.first_chunk::<2>() {
        Some(c) => u16::from_le_bytes(*c),
        None => 0,
    }
}

/// The f32 element `idx` of `b` (0 if outside).
pub(crate) fn load_f32_at(b: &[u8], idx: usize) -> f32 {
    match idx.checked_mul(4).and_then(|s| b.get(s..)) {
        Some(t) => load_f32(t),
        None => 0.0,
    }
}

/// Stores `v` in the first four bytes of `b` (nothing if `b` is shorter).
pub(crate) fn store_f32(b: &mut [u8], v: f32) {
    if let Some(c) = b.first_chunk_mut::<4>() {
        *c = v.to_le_bytes();
    }
}

/// Stores `v` as the f32 element `idx` of `b` (nothing if outside).
pub(crate) fn store_f32_at(b: &mut [u8], idx: usize, v: f32) {
    if let Some(t) = idx.checked_mul(4).and_then(|s| b.get_mut(s..)) {
        store_f32(t, v);
    }
}

/// Stores `v` in the first two bytes of `b` (nothing if `b` is shorter).
pub(crate) fn store_u16(b: &mut [u8], v: u16) {
    if let Some(c) = b.first_chunk_mut::<2>() {
        *c = v.to_le_bytes();
    }
}

/// The first `bytes` bytes of `b`, or `OutOfBounds`.
pub(crate) fn prefix(b: &[u8], bytes: usize) -> Result<&[u8], KernelError> {
    b.get(..bytes).ok_or(KernelError::OutOfBounds)
}

/// The first `bytes` bytes of `b`, or `OutOfBounds`.
pub(crate) fn prefix_mut(b: &mut [u8], bytes: usize) -> Result<&mut [u8], KernelError> {
    b.get_mut(..bytes).ok_or(KernelError::OutOfBounds)
}

/// The bytes of `n` elements of `kind` at the start of `b`.
pub(crate) fn kind_prefix(kind: ElemKind, b: &[u8], n: usize) -> Result<&[u8], KernelError> {
    prefix(b, kind.bytes_for(n)?)
}

/// The bytes of `n` elements of `kind` at the start of `b`.
pub(crate) fn kind_prefix_mut(
    kind: ElemKind,
    b: &mut [u8],
    n: usize,
) -> Result<&mut [u8], KernelError> {
    prefix_mut(b, kind.bytes_for(n)?)
}

/// The bytes of `n` f32 elements at the start of `b`.
pub(crate) fn f32_prefix(b: &[u8], n: usize) -> Result<&[u8], KernelError> {
    kind_prefix(ElemKind::F32, b, n)
}

/// The bytes of `n` f32 elements at the start of `b`.
pub(crate) fn f32_prefix_mut(b: &mut [u8], n: usize) -> Result<&mut [u8], KernelError> {
    kind_prefix_mut(ElemKind::F32, b, n)
}
