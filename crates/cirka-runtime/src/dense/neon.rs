//! The arm64 kernels with Advanced SIMD (NEON) (19-dense-simd.md §7,
//! §8.5).
//!
//! Advanced SIMD is part of every AArch64 target Rust supports; the module
//! is compiled only for `aarch64` with the feature `neon`, and every
//! function has `#[target_feature(enable = "neon")]`. The functions take
//! the arguments of the scalar kernels of `cirka-kernels` and return the
//! same results. Until the vector loops exist each one is the scalar
//! kernel.
#![allow(clippy::too_many_arguments)]

use cirka_kernels::kernels;
use cirka_kernels::{ElemKind, KernelError, elem};

/// `elem::convert`.
#[target_feature(enable = "neon")]
pub fn convert(
    from: ElemKind,
    src: &[u8],
    to: ElemKind,
    dst: &mut [u8],
    n: usize,
) -> Result<(), KernelError> {
    elem::convert(from, src, to, dst, n)
}

/// `kernels::axpy`.
#[target_feature(enable = "neon")]
pub fn axpy(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::axpy(alpha, x, y, n)
}

/// `kernels::scale`.
#[target_feature(enable = "neon")]
pub fn scale(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::scale(alpha, x, y, n)
}

/// `kernels::add`.
#[target_feature(enable = "neon")]
pub fn add(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::add(x, y, n)
}

/// `kernels::mul`.
#[target_feature(enable = "neon")]
pub fn mul(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::mul(x, y, n)
}

/// `kernels::softmax`.
#[target_feature(enable = "neon")]
pub fn softmax(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::softmax(x, y, n)
}

/// `kernels::rmsnorm`.
#[target_feature(enable = "neon")]
pub fn rmsnorm(
    x: &[u8],
    w: &[u8],
    eps: f32,
    y: &mut [u8],
    n: usize,
    sqrt: fn(f32) -> f32,
) -> Result<(), KernelError> {
    kernels::rmsnorm(x, w, eps, y, n, sqrt)
}

/// `kernels::rope`.
#[target_feature(enable = "neon")]
pub fn rope(cs: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    kernels::rope(cs, y, n)
}

/// `kernels::dot`.
#[target_feature(enable = "neon")]
pub fn dot(kx: ElemKind, x: &[u8], ky: ElemKind, y: &[u8], n: usize) -> Result<f32, KernelError> {
    kernels::dot(kx, x, ky, y, n)
}

/// `kernels::gemv`.
#[target_feature(enable = "neon")]
pub fn gemv(
    trans: bool,
    rows: usize,
    cols: usize,
    alpha: f32,
    a_kind: ElemKind,
    a: &[u8],
    lda: usize,
    x: &[u8],
    beta: f32,
    y: &mut [u8],
) -> Result<(), KernelError> {
    kernels::gemv(trans, rows, cols, alpha, a_kind, a, lda, x, beta, y)
}

/// `kernels::gemm`.
#[target_feature(enable = "neon")]
pub fn gemm(
    ta: bool,
    tb: bool,
    m: usize,
    n: usize,
    k: usize,
    alpha: f32,
    a: &[u8],
    lda: usize,
    b: &[u8],
    ldb: usize,
    beta: f32,
    c: &mut [u8],
    ldc: usize,
) -> Result<(), KernelError> {
    kernels::gemm(ta, tb, m, n, k, alpha, a, lda, b, ldb, beta, c, ldc)
}
