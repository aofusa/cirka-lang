//! Dense numeric arrays (19-dense-simd.md): the `DENSE` object, the
//! `cirka_dense_*` entry points and the dispatch of their kernels.
//!
//! - `object`: the layout (data on a 64-byte boundary inside the object, or
//!   external storage held by an owner), allocation, copies and the test of
//!   writability (§5).
//! - `abi`: the C entry points (§8.2). Each checks every argument before it
//!   touches data (§8.3), then calls the dispatch entry below on byte slices
//!   of exactly the checked ranges.
//! - `cpu`: the choice of the kernels, made once at the first kernel call
//!   (§8.4).
//! - `x86`: the AVX2, FMA and F16C kernels (x86_64 only).
//! - `neon`: the Advanced SIMD (NEON) kernels (aarch64 only, §8.5).
//! - The functions of this module are the dispatch entry: each runs the
//!   AVX2 or NEON kernel when `cpu::path` chose it, otherwise the scalar
//!   kernel of `cirka-kernels`. They take the arguments and return the
//!   errors of the scalar kernels. The SIMD kernels match them bit for bit,
//!   except those with fused multiply-add (`dot`, `gemv`, `gemm`), which
//!   stay within the bounds of §7.3 for finite inputs.
//!
//! Only the entry points refer to the kernels and the detection (§8.8):
//! nothing at start-up, in the release of objects or elsewhere in the
//! runtime does, so a program that uses no dense array links none of them.

pub mod abi;
pub mod cpu;
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub mod neon;
pub mod object;
#[cfg(target_arch = "x86_64")]
pub mod x86;

#[cfg(test)]
mod tests;

use cirka_kernels::kernels::{self, LibmF32};
use cirka_kernels::{ElemKind, KernelError, elem};

/// Whether the AVX2 kernels run (the CPU has AVX2, FMA and F16C, and
/// `CIRKA_DENSE_KERNELS` does not pin the scalar ones).
#[cfg(target_arch = "x86_64")]
#[inline]
fn avx2() -> bool {
    cpu::path() == cpu::Path::Avx2
}

/// Whether the NEON kernels run (every AArch64 target has Advanced SIMD,
/// §8.5; `CIRKA_DENSE_KERNELS` does not pin the scalar ones).
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[inline]
fn neon() -> bool {
    cpu::path() == cpu::Path::Neon
}

/// [`elem::convert`]: conversions, quantization and dequantization.
pub fn convert(
    from: ElemKind,
    src: &[u8],
    to: ElemKind,
    dst: &mut [u8],
    n: usize,
) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::convert(from, src, to, dst, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::convert(from, src, to, dst, n) };
        return r;
    }
    elem::convert(from, src, to, dst, n)
}

/// [`kernels::axpy`].
pub fn axpy(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::axpy(alpha, x, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::axpy(alpha, x, y, n) };
        return r;
    }
    kernels::axpy(alpha, x, y, n)
}

/// [`kernels::scale`].
pub fn scale(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::scale(alpha, x, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::scale(alpha, x, y, n) };
        return r;
    }
    kernels::scale(alpha, x, y, n)
}

/// [`kernels::add`].
pub fn add(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::add(x, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::add(x, y, n) };
        return r;
    }
    kernels::add(x, y, n)
}

/// [`kernels::mul`].
pub fn mul(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::mul(x, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::mul(x, y, n) };
        return r;
    }
    kernels::mul(x, y, n)
}

/// [`kernels::softmax`].
pub fn softmax(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::softmax(x, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::softmax(x, y, n) };
        return r;
    }
    kernels::softmax(x, y, n)
}

/// [`kernels::rmsnorm`].
pub fn rmsnorm(
    x: &[u8],
    w: &[u8],
    eps: f32,
    y: &mut [u8],
    n: usize,
    sqrt: fn(f32) -> f32,
) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::rmsnorm(x, w, eps, y, n, sqrt) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::rmsnorm(x, w, eps, y, n, sqrt) };
        return r;
    }
    kernels::rmsnorm(x, w, eps, y, n, sqrt)
}

/// [`kernels::rope_cache`]: always the scalar kernel (its cost is the C
/// library's `cosf` and `sinf`, §7.6).
pub fn rope_cache(
    pos: f32,
    d: usize,
    base: f32,
    cs: &mut [u8],
    libm: &LibmF32,
) -> Result<(), KernelError> {
    kernels::rope_cache(pos, d, base, cs, libm)
}

/// [`kernels::rope`].
pub fn rope(cs: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::rope(cs, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::rope(cs, y, n) };
        return r;
    }
    kernels::rope(cs, y, n)
}

/// [`kernels::dot`].
pub fn dot(kx: ElemKind, x: &[u8], ky: ElemKind, y: &[u8], n: usize) -> Result<f32, KernelError> {
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::dot(kx, x, ky, y, n) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::dot(kx, x, ky, y, n) };
        return r;
    }
    kernels::dot(kx, x, ky, y, n)
}

/// [`kernels::gemv`].
#[allow(clippy::too_many_arguments)]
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
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::gemv(trans, rows, cols, alpha, a_kind, a, lda, x, beta, y) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::gemv(trans, rows, cols, alpha, a_kind, a, lda, x, beta, y) };
        return r;
    }
    kernels::gemv(trans, rows, cols, alpha, a_kind, a, lda, x, beta, y)
}

/// [`kernels::gemm`].
#[allow(clippy::too_many_arguments)]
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
    #[cfg(target_arch = "x86_64")]
    if avx2() {
        // SAFETY: the CPU supports AVX2, FMA and F16C (`cpu::path`).
        return unsafe { x86::gemm(ta, tb, m, n, k, alpha, a, lda, b, ldb, beta, c, ldc) };
    }
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    if neon() {
        // SAFETY: the target has Advanced SIMD (`neon` is a feature of
        // every AArch64 target Rust supports, and this code is compiled only
        // with it). The call may count as safe, hence the `allow`.
        #[allow(unused_unsafe)]
        let r = unsafe { neon::gemm(ta, tb, m, n, k, alpha, a, lda, b, ldb, beta, c, ldc) };
        return r;
    }
    kernels::gemm(ta, tb, m, n, k, alpha, a, lda, b, ldb, beta, c, ldc)
}
