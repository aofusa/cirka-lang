//! The arm64 kernels with Advanced SIMD (NEON) (19-dense-simd.md §7,
//! §8.5).
//!
//! Advanced SIMD is part of every AArch64 target Rust supports; the module
//! is compiled only for `aarch64` with the feature `neon`, and every
//! function that uses a vector has `#[target_feature(enable = "neon")]`.
//! Only the basic instructions are used: no `sdot` (dotprod), `i8mm` or
//! half-precision arithmetic (§8.5). The functions take the arguments of
//! the scalar kernels of `cirka-kernels` and return the same results:
//!
//! - bit for bit for `axpy`, `scale`, `add`, `mul`, `rope`, the
//!   conversions, quantization, dequantization, `rmsnorm` and `softmax`:
//!   the same operations in the same order (§7.2), no fused multiply-add;
//! - within the bounds of §7.3 for `dot`, `gemv`, `gemm` and the quantized
//!   dot, whose sums use fused multiply-add on the order of §7.2 and §7.4.
//!
//! The f16 conversions use integer and bit operations: the intrinsics of
//! `fcvtn` and `fcvtl` take the half-precision vector types, which are not
//! stable. The integer rounding is the one of `f32_to_f16_bits` (nearest
//! even, subnormals, 65520 and above to infinity, NaN payloads kept), and
//! it does not depend on the floating-point control register.
//!
//! Memory: arrays are byte slices. Before any vector code a function checks
//! that its slices hold the extent the call needs; when they do not (or the
//! arguments are otherwise bad) it hands the call to the scalar kernel,
//! which reports the error. Vector loads and stores then go through
//! fixed-size chunks of those slices (`as_chunks`, `first_chunk`), so no
//! load or store, the tail of a loop included, leaves the checked range.
//! The ragged ends of the vector loops run the scalar kernels on the
//! remaining bytes, which gives the scalar results there.
#![allow(clippy::too_many_arguments)]

use core::arch::aarch64::*;

use cirka_kernels::half::{f16_bits_to_f32, f32_to_f16_bits};
use cirka_kernels::kernels::{self, reduce16_f64};
use cirka_kernels::math::exp_f32;
use cirka_kernels::quant;
use cirka_kernels::{ElemKind, KernelError, elem};

// ---- loads and stores --------------------------------------------------------

/// The 4 f32 in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn load(c: &[u8; 16]) -> float32x4_t {
    // SAFETY: `c` holds 16 readable bytes; `vld1q_f32` reads them unaligned.
    unsafe { vld1q_f32(c.as_ptr().cast()) }
}

/// Stores 4 f32 in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn store(c: &mut [u8; 16], v: float32x4_t) {
    // SAFETY: `c` holds 16 writable bytes; `vst1q_f32` writes them
    // unaligned.
    unsafe { vst1q_f32(c.as_mut_ptr().cast(), v) }
}

/// The 8 f32 in `c`, as two vectors.
#[inline]
#[target_feature(enable = "neon")]
fn load2(c: &[u8; 32]) -> [float32x4_t; 2] {
    let p = c.as_ptr();
    // SAFETY: `c` holds 32 readable bytes; each load reads 16 of them
    // unaligned.
    unsafe { [vld1q_f32(p.cast()), vld1q_f32(p.add(16).cast())] }
}

/// Stores 8 f32 in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn store2(c: &mut [u8; 32], v: [float32x4_t; 2]) {
    let p = c.as_mut_ptr();
    // SAFETY: `c` holds 32 writable bytes; each store writes 16 of them
    // unaligned.
    unsafe {
        vst1q_f32(p.cast(), v[0]);
        vst1q_f32(p.add(16).cast(), v[1]);
    }
}

/// The 16 f32 in `c`, as four vectors (partial sums 0-3, 4-7, 8-11 and
/// 12-15 of a group of 16 elements).
#[inline]
#[target_feature(enable = "neon")]
fn load4(c: &[u8; 64]) -> [float32x4_t; 4] {
    let p = c.as_ptr();
    // SAFETY: `c` holds 64 readable bytes; each load reads 16 of them
    // unaligned.
    unsafe {
        [
            vld1q_f32(p.cast()),
            vld1q_f32(p.add(16).cast()),
            vld1q_f32(p.add(32).cast()),
            vld1q_f32(p.add(48).cast()),
        ]
    }
}

/// Stores 16 f32 in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn store4(c: &mut [u8; 64], v: [float32x4_t; 4]) {
    let p = c.as_mut_ptr();
    // SAFETY: `c` holds 64 writable bytes; each store writes 16 of them
    // unaligned.
    unsafe {
        vst1q_f32(p.cast(), v[0]);
        vst1q_f32(p.add(16).cast(), v[1]);
        vst1q_f32(p.add(32).cast(), v[2]);
        vst1q_f32(p.add(48).cast(), v[3]);
    }
}

/// The 32 f32 of a quantization block of `c`, as eight vectors.
#[inline]
#[target_feature(enable = "neon")]
fn load8(c: &[u8; 128]) -> [float32x4_t; 8] {
    let p = c.as_ptr();
    // SAFETY: `c` holds 128 readable bytes; each load reads 16 of them
    // unaligned.
    unsafe {
        [
            vld1q_f32(p.cast()),
            vld1q_f32(p.add(16).cast()),
            vld1q_f32(p.add(32).cast()),
            vld1q_f32(p.add(48).cast()),
            vld1q_f32(p.add(64).cast()),
            vld1q_f32(p.add(80).cast()),
            vld1q_f32(p.add(96).cast()),
            vld1q_f32(p.add(112).cast()),
        ]
    }
}

/// Stores 4 f32 in `b` from byte `off` (nothing if outside).
#[inline]
#[target_feature(enable = "neon")]
fn store_at(b: &mut [u8], off: usize, v: float32x4_t) {
    if let Some(c) = b.get_mut(off..).and_then(|s| s.first_chunk_mut::<16>()) {
        store(c, v);
    }
}

/// The 16 bytes in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn load_bytes(c: &[u8; 16]) -> uint8x16_t {
    // SAFETY: `c` holds 16 readable bytes; `vld1q_u8` needs no alignment.
    unsafe { vld1q_u8(c.as_ptr()) }
}

/// Stores 16 bytes in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn store_bytes(c: &mut [u8; 16], v: uint8x16_t) {
    // SAFETY: `c` holds 16 writable bytes; `vst1q_u8` needs no alignment.
    unsafe { vst1q_u8(c.as_mut_ptr(), v) }
}

/// The 8 bytes in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn load_bytes8(c: &[u8; 8]) -> uint8x8_t {
    // SAFETY: `c` holds 8 readable bytes; `vld1_u8` needs no alignment.
    unsafe { vld1_u8(c.as_ptr()) }
}

/// Stores 8 bytes in `c`.
#[inline]
#[target_feature(enable = "neon")]
fn store_bytes8(c: &mut [u8; 8], v: uint8x8_t) {
    // SAFETY: `c` holds 8 writable bytes; `vst1_u8` needs no alignment.
    unsafe { vst1_u8(c.as_mut_ptr(), v) }
}

/// The 16 bytes of `b` from byte `off` (zeros if outside, which the callers
/// rule out).
fn bytes16(b: &[u8], off: usize) -> &[u8; 16] {
    b.get(off..)
        .and_then(|s| s.first_chunk::<16>())
        .unwrap_or(&[0; 16])
}

/// The 4 lanes of `v`.
#[inline]
#[target_feature(enable = "neon")]
fn lanes(v: float32x4_t) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    // SAFETY: `out` holds 4 writable f32.
    unsafe { vst1q_f32(out.as_mut_ptr(), v) };
    out
}

/// The f32 element `i` of `b` (0 if outside).
fn ld_f32(b: &[u8], i: usize) -> f32 {
    match i.checked_mul(4).and_then(|s| b.get(s..)) {
        Some(t) => t.first_chunk::<4>().map_or(0.0, |c| f32::from_le_bytes(*c)),
        None => 0.0,
    }
}

/// The bytes of `n` f32 elements, if every slice of `lens` holds them.
fn f32_len(n: usize, lens: &[usize]) -> Option<usize> {
    n.checked_mul(4)
        .filter(|&l| lens.iter().all(|&len| len >= l))
}

/// The eight f64 vectors of 16 partial sums as the array of §7.2.
#[inline]
#[target_feature(enable = "neon")]
fn partials_f64(acc: &[float64x2_t; 8]) -> [f64; 16] {
    let mut s = [0.0f64; 16];
    for (k, a) in acc.iter().enumerate() {
        if let Some(c) = s.get_mut(2 * k..2 * k + 2) {
            // SAFETY: `c` holds 2 writable f64.
            unsafe { vst1q_f64(c.as_mut_ptr(), *a) };
        }
    }
    s
}

/// The 16 values of `v` (elements `16q .. 16q + 16`) widened to f64, in
/// the eight vectors of partial sums 0-1, 2-3, ..., 14-15.
#[inline]
#[target_feature(enable = "neon")]
fn widen16(v: &[float32x4_t; 4]) -> [float64x2_t; 8] {
    [
        vcvt_f64_f32(vget_low_f32(v[0])),
        vcvt_high_f64_f32(v[0]),
        vcvt_f64_f32(vget_low_f32(v[1])),
        vcvt_high_f64_f32(v[1]),
        vcvt_f64_f32(vget_low_f32(v[2])),
        vcvt_high_f64_f32(v[2]),
        vcvt_f64_f32(vget_low_f32(v[3])),
        vcvt_high_f64_f32(v[3]),
    ]
}

// ---- element-wise kernels (bit for bit) --------------------------------------

/// `kernels::axpy`: yᵢ ← yᵢ + α·xᵢ, the multiplication and the addition
/// rounded separately.
#[target_feature(enable = "neon")]
pub fn axpy(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::axpy(alpha, x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<64>();
    let (yc, yt) = y[..len].as_chunks_mut::<64>();
    let va = vdupq_n_f32(alpha);
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let (xv, mut yv) = (load4(a), load4(b));
        for k in 0..4 {
            yv[k] = vaddq_f32(yv[k], vmulq_f32(va, xv[k]));
        }
        store4(b, yv);
    }
    kernels::axpy(alpha, xt, yt, xt.len() / 4)
}

/// `kernels::scale`: yᵢ ← α·xᵢ.
#[target_feature(enable = "neon")]
pub fn scale(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::scale(alpha, x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<64>();
    let (yc, yt) = y[..len].as_chunks_mut::<64>();
    let va = vdupq_n_f32(alpha);
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let mut v = load4(a);
        for l in v.iter_mut() {
            *l = vmulq_f32(va, *l);
        }
        store4(b, v);
    }
    kernels::scale(alpha, xt, yt, xt.len() / 4)
}

/// `kernels::add`: yᵢ ← yᵢ + xᵢ.
#[target_feature(enable = "neon")]
pub fn add(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::add(x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<64>();
    let (yc, yt) = y[..len].as_chunks_mut::<64>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let (xv, mut yv) = (load4(a), load4(b));
        for k in 0..4 {
            yv[k] = vaddq_f32(yv[k], xv[k]);
        }
        store4(b, yv);
    }
    kernels::add(xt, yt, xt.len() / 4)
}

/// `kernels::mul`: yᵢ ← yᵢ·xᵢ.
#[target_feature(enable = "neon")]
pub fn mul(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::mul(x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<64>();
    let (yc, yt) = y[..len].as_chunks_mut::<64>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let (xv, mut yv) = (load4(a), load4(b));
        for k in 0..4 {
            yv[k] = vmulq_f32(yv[k], xv[k]);
        }
        store4(b, yv);
    }
    kernels::mul(xt, yt, xt.len() / 4)
}

/// `kernels::rope`: (a, b) ← (a·c − b·s, a·s + b·c) for each pair, with the
/// table `cs` of pairs (c, s). Four pairs at a time: `uzp1`/`uzp2` split
/// the pairs into their first and second values, `zip1`/`zip2` put them
/// back. Each output is one rounded product minus or plus another, as in
/// the scalar kernel.
#[target_feature(enable = "neon")]
pub fn rope(cs: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let len = f32_len(n, &[cs.len(), y.len()]);
    let Some(len) = len.filter(|_| n.is_multiple_of(2)) else {
        return kernels::rope(cs, y, n);
    };
    let (cc, ct) = cs[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    for (t, b) in cc.iter().zip(yc.iter_mut()) {
        let [t0, t1] = load2(t);
        let [v0, v1] = load2(b);
        // [c0 c1 c2 c3], [s0 s1 s2 s3], [a0 a1 a2 a3], [b0 b1 b2 b3]
        let (c, s) = (vuzp1q_f32(t0, t1), vuzp2q_f32(t0, t1));
        let (va, vb) = (vuzp1q_f32(v0, v1), vuzp2q_f32(v0, v1));
        let ra = vsubq_f32(vmulq_f32(va, c), vmulq_f32(vb, s));
        let rb = vaddq_f32(vmulq_f32(va, s), vmulq_f32(vb, c));
        store2(b, [vzip1q_f32(ra, rb), vzip2q_f32(ra, rb)]);
    }
    kernels::rope(ct, yt, ct.len() / 4)
}

// ---- exp, softmax and rmsnorm (bit for bit) ----------------------------------

/// The constants of `cirka_kernels::math::exp_f32` (§7.6), the same
/// literals: the tests compare the two functions over the whole range.
const EXP_MAX_ARG: f32 = 88.72284;
const EXP_MIN_ARG: f32 = -103.972_084;
const EXP_C1: f32 = 0.693_359_4;
const EXP_C2: f32 = -2.121_944_4e-4;
const EXP_P0: f32 = 1.987_569_1e-4;
const EXP_P1: f32 = 1.398_199_9e-3;
const EXP_P2: f32 = 8.333_452e-3;
const EXP_P3: f32 = 4.166_579_6e-2;
const EXP_P4: f32 = 1.666_666_6e-1;
const EXP_P5: f32 = 0.5;

/// `exp_f32` on 4 lanes: the same operations in the same order, so the
/// same bits (a NaN stays the same NaN).
#[inline]
#[target_feature(enable = "neon")]
pub fn exp4(x: float32x4_t) -> float32x4_t {
    // n = floor(log2(e)·x + 0.5); `frintm` is what the scalar `floor_small`
    // computes for these magnitudes.
    let t = vaddq_f32(
        vmulq_f32(vdupq_n_f32(core::f32::consts::LOG2_E), x),
        vdupq_n_f32(0.5),
    );
    let n = vrndmq_f32(t);
    let r = vsubq_f32(x, vmulq_f32(n, vdupq_n_f32(EXP_C1)));
    let r = vsubq_f32(r, vmulq_f32(n, vdupq_n_f32(EXP_C2)));
    let z = vmulq_f32(r, r);
    let mut p = vdupq_n_f32(EXP_P0);
    p = vaddq_f32(vmulq_f32(p, r), vdupq_n_f32(EXP_P1));
    p = vaddq_f32(vmulq_f32(p, r), vdupq_n_f32(EXP_P2));
    p = vaddq_f32(vmulq_f32(p, r), vdupq_n_f32(EXP_P3));
    p = vaddq_f32(vmulq_f32(p, r), vdupq_n_f32(EXP_P4));
    p = vaddq_f32(vmulq_f32(p, r), vdupq_n_f32(EXP_P5));
    let p = vaddq_f32(vaddq_f32(vmulq_f32(p, z), r), vdupq_n_f32(1.0));
    // 2^n in two halves: n1 = n / 2 (toward zero), n2 = n - n1. The
    // conversion saturates and the integer operations wrap, so the lanes
    // outside the limits compute garbage without trapping.
    let ni = vcvtq_s32_f32(n);
    let sign = vreinterpretq_s32_u32(vshrq_n_u32::<31>(vreinterpretq_u32_s32(ni)));
    let n1 = vshrq_n_s32::<1>(vaddq_s32(ni, sign));
    let n2 = vsubq_s32(ni, n1);
    let bias = vdupq_n_s32(127);
    let pow1 = vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(n1, bias)));
    let pow2 = vreinterpretq_f32_s32(vshlq_n_s32::<23>(vaddq_s32(n2, bias)));
    let res = vmulq_f32(vmulq_f32(p, pow1), pow2);
    // The limits, then NaN (the lanes outside the limits computed garbage).
    let over = vcgtq_f32(x, vdupq_n_f32(EXP_MAX_ARG));
    let under = vcltq_f32(x, vdupq_n_f32(EXP_MIN_ARG));
    let nan = vmvnq_u32(vceqq_f32(x, x));
    let res = vbslq_f32(over, vdupq_n_f32(f32::INFINITY), res);
    let res = vbslq_f32(under, vdupq_n_f32(0.0), res);
    vbslq_f32(nan, x, res)
}

/// `kernels::softmax`: m = max xᵢ, eᵢ = exp(xᵢ − m) and yᵢ ← eᵢ·f32(1/Σeᵢ),
/// the sum in f64 on the 16 partial sums of §7.2.
///
/// The maximum ignores NaN, as the scalar `v > max` does (a compare and a
/// select, not `fmax`, which would return a NaN); which of +0 and −0 it
/// keeps when both are the largest value does not matter, since x − (±0)
/// and exp(±0) give the same bits for every x.
#[target_feature(enable = "neon")]
pub fn softmax(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::softmax(x, y, n);
    };
    if n == 0 {
        return Ok(());
    }
    let (xs, ys) = (&x[..len], &mut y[..len]);
    let (xc4, xt4) = xs.as_chunks::<16>();
    let mut vmax = vdupq_n_f32(f32::NEG_INFINITY);
    for c in xc4 {
        let v = load(c);
        vmax = vbslq_f32(vcgtq_f32(v, vmax), v, vmax);
    }
    let mut max = f32::NEG_INFINITY;
    for v in lanes(vmax) {
        if v > max {
            max = v;
        }
    }
    for c in xt4.as_chunks::<4>().0 {
        let v = f32::from_le_bytes(*c);
        if v > max {
            max = v;
        }
    }
    // eᵢ, stored in y, and their sum.
    let vm = vdupq_n_f32(max);
    let mut acc = [vdupq_n_f64(0.0); 8];
    let (xc, xt) = xs.as_chunks::<64>();
    let (yc, yt) = ys.as_chunks_mut::<64>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let mut e = load4(a);
        for l in e.iter_mut() {
            *l = exp4(vsubq_f32(*l, vm));
        }
        store4(b, e);
        let w = widen16(&e);
        for k in 0..8 {
            acc[k] = vaddq_f64(acc[k], w[k]);
        }
    }
    let mut s = partials_f64(&acc);
    let tail = xt.as_chunks::<4>().0.iter().zip(yt.as_chunks_mut::<4>().0);
    for (i, (a, b)) in tail.enumerate() {
        let e = exp_f32(f32::from_le_bytes(*a) - max);
        *b = e.to_le_bytes();
        s[i] += f64::from(e);
    }
    let inv = (1.0f64 / reduce16_f64(s)) as f32;
    let vi = vdupq_n_f32(inv);
    let (yc, yt) = ys.as_chunks_mut::<16>();
    for c in yc.iter_mut() {
        let v = vmulq_f32(load(c), vi);
        store(c, v);
    }
    for c in yt.as_chunks_mut::<4>().0.iter_mut() {
        *c = (f32::from_le_bytes(*c) * inv).to_le_bytes();
    }
    Ok(())
}

/// `kernels::rmsnorm`: yᵢ ← (xᵢ·s)·wᵢ with s = 1/sqrt(mean + ε), the sum
/// of squares in f64 on the 16 partial sums of §7.2 (each square is exact
/// in f64).
#[target_feature(enable = "neon")]
pub fn rmsnorm(
    x: &[u8],
    w: &[u8],
    eps: f32,
    y: &mut [u8],
    n: usize,
    sqrt: fn(f32) -> f32,
) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), w.len(), y.len()]) else {
        return kernels::rmsnorm(x, w, eps, y, n, sqrt);
    };
    if n == 0 {
        return Ok(());
    }
    let (xs, ws, ys) = (&x[..len], &w[..len], &mut y[..len]);
    let mut acc = [vdupq_n_f64(0.0); 8];
    let (xc, xt) = xs.as_chunks::<64>();
    for c in xc {
        let d = widen16(&load4(c));
        for k in 0..8 {
            acc[k] = vaddq_f64(acc[k], vmulq_f64(d[k], d[k]));
        }
    }
    let mut s = partials_f64(&acc);
    for (i, c) in xt.as_chunks::<4>().0.iter().enumerate() {
        let v = f64::from(f32::from_le_bytes(*c));
        s[i] += v * v;
    }
    let mean = (reduce16_f64(s) / n as f64) as f32;
    let scale = 1.0f32 / sqrt(mean + eps);
    let vs = vdupq_n_f32(scale);
    let (xc, xt) = xs.as_chunks::<16>();
    let (wc, wt) = ws.as_chunks::<16>();
    let (yc, yt) = ys.as_chunks_mut::<16>();
    for ((a, b), c) in xc.iter().zip(wc).zip(yc.iter_mut()) {
        store(c, vmulq_f32(vmulq_f32(load(a), vs), load(b)));
    }
    let tail = xt.as_chunks::<4>().0.iter().zip(wt.as_chunks::<4>().0);
    for ((a, b), c) in tail.zip(yt.as_chunks_mut::<4>().0.iter_mut()) {
        let v = (f32::from_le_bytes(*a) * scale) * f32::from_le_bytes(*b);
        *c = v.to_le_bytes();
    }
    Ok(())
}

// ---- conversions (bit for bit) -----------------------------------------------

/// `elem::convert`: the conversions among `F32`, `F16` and `Bf16`, between
/// `I8`, `U8`, `I32` and `F32`, quantization and dequantization. The same
/// kind on both sides (a copy) and the pairs that do not convert go to the
/// scalar function.
#[target_feature(enable = "neon")]
pub fn convert(
    from: ElemKind,
    src: &[u8],
    to: ElemKind,
    dst: &mut [u8],
    n: usize,
) -> Result<(), KernelError> {
    use ElemKind::*;
    let simd = matches!(
        (from, to),
        (F32, F16 | Bf16 | I8 | U8 | I32 | Q4_0 | Q8_0)
            | (F16 | Bf16 | I8 | U8 | I32 | Q4_0 | Q8_0, F32)
            | (F16, Bf16)
            | (Bf16, F16)
    );
    let sizes = match (from.bytes_for(n), to.bytes_for(n)) {
        (Ok(s), Ok(d)) if simd && src.len() >= s && dst.len() >= d => Some((s, d)),
        _ => None,
    };
    let Some((sb, db)) = sizes else {
        return elem::convert(from, src, to, dst, n);
    };
    let (s, d) = (&src[..sb], &mut dst[..db]);
    match (from, to) {
        (F32, F16) => f32_to_f16(s, d),
        (F16, F32) => f16_to_f32(s, d),
        (F32, Bf16) => f32_to_bf16(s, d),
        (Bf16, F32) => bf16_to_f32(s, d),
        (F16, Bf16) => f16_to_bf16(s, d),
        (Bf16, F16) => bf16_to_f16(s, d),
        (I8 | U8 | I32, F32) => int_to_f32(from, s, d),
        (F32, I8 | U8 | I32) => f32_to_int(to, s, d),
        (F32, _) => quantize(to, s, d),
        _ => dequantize(from, s, d),
    }
}

/// 4 f32 (their bits) rounded to f16 as `f32_to_f16_bits` does (§6.1),
/// with integer operations only. `a` is the magnitude.
///
/// - NaN (a > 0x7f800000): `0x7e00 | fraction >> 13` (quiet, the top 10
///   bits of the fraction kept).
/// - |x| ≥ 2⁻¹⁴ (a ≥ 0x38800000): rebias the exponent and round to nearest
///   even at bit 13: `(a − 0x38000000 + 0xfff + odd) >> 13`, where `odd` is
///   bit 13; a carry out of the fraction raises the exponent. The result is
///   at most 0x7c00 (65520 and above, and infinity, give 0x7c00).
/// - |x| < 2⁻¹⁴: the f16 subnormal `m · 2^(e − 126)` rounded to nearest
///   even, with `m` the 24-bit significand and `e` the biased exponent:
///   `(m + 2^(s−1) − 1 + odd) >> s` with `s = min(126 − e, 31)` ≥ 14 and
///   `odd` bit `s` of `m` (2⁻²⁵ gives 0, anything larger 0x0001; f32 zeros
///   and subnormals give 0, since `m` < 2²⁴ ≤ 2^(s−1) for `s` ≥ 25).
#[inline]
#[target_feature(enable = "neon")]
fn f16_from4(u: uint32x4_t) -> uint16x4_t {
    let sign = vandq_u32(vshrq_n_u32::<16>(u), vdupq_n_u32(0x8000));
    let a = vandq_u32(u, vdupq_n_u32(0x7fff_ffff));
    let nan = vorrq_u32(
        vdupq_n_u32(0x7e00),
        vandq_u32(vshrq_n_u32::<13>(a), vdupq_n_u32(0x3ff)),
    );
    let odd = vandq_u32(vshrq_n_u32::<13>(a), vdupq_n_u32(1));
    let biased = vaddq_u32(
        vsubq_u32(a, vdupq_n_u32(0x3800_0000)),
        vaddq_u32(vdupq_n_u32(0xfff), odd),
    );
    let normal = vminq_u32(vshrq_n_u32::<13>(biased), vdupq_n_u32(0x7c00));
    let e = vshrq_n_u32::<23>(a);
    let m = vorrq_u32(vandq_u32(a, vdupq_n_u32(0x7f_ffff)), vdupq_n_u32(0x80_0000));
    let s = vminq_u32(vsubq_u32(vdupq_n_u32(126), e), vdupq_n_u32(31));
    let right = vsubq_s32(vdupq_n_s32(0), vreinterpretq_s32_u32(s));
    let left = vreinterpretq_s32_u32(vsubq_u32(s, vdupq_n_u32(1)));
    let half_m1 = vsubq_u32(vshlq_u32(vdupq_n_u32(1), left), vdupq_n_u32(1));
    let odd_s = vandq_u32(vshlq_u32(m, right), vdupq_n_u32(1));
    let sub = vshlq_u32(vaddq_u32(m, vaddq_u32(half_m1, odd_s)), right);
    let is_sub = vcltq_u32(a, vdupq_n_u32(0x3880_0000));
    let is_nan = vcgtq_u32(a, vdupq_n_u32(0x7f80_0000));
    let mag = vbslq_u32(is_nan, nan, vbslq_u32(is_sub, sub, normal));
    vmovn_u32(vorrq_u32(sign, mag))
}

/// 4 f16 (zero-extended to 32 bits) widened to f32 as `f16_bits_to_f32`
/// does: exact, a subnormal as `fraction · 2⁻²⁴` (two exact f32 values, an
/// exact product), a NaN quiet with the same sign and payload.
#[inline]
#[target_feature(enable = "neon")]
fn f32_from_f16(h: uint32x4_t) -> float32x4_t {
    let sign = vshlq_n_u32::<16>(vandq_u32(h, vdupq_n_u32(0x8000)));
    let e = vandq_u32(vshrq_n_u32::<10>(h), vdupq_n_u32(0x1f));
    let f = vandq_u32(h, vdupq_n_u32(0x3ff));
    let normal = vaddq_u32(
        vshlq_n_u32::<13>(vandq_u32(h, vdupq_n_u32(0x7fff))),
        vdupq_n_u32(112 << 23),
    );
    let quiet = vandq_u32(vtstq_u32(f, f), vdupq_n_u32(0x0040_0000));
    let special = vorrq_u32(
        vorrq_u32(vdupq_n_u32(0x7f80_0000), vshlq_n_u32::<13>(f)),
        quiet,
    );
    let sub = vreinterpretq_u32_f32(vmulq_f32(vcvtq_f32_u32(f), vdupq_n_f32(1.0 / 16_777_216.0)));
    let is_sub = vceqq_u32(e, vdupq_n_u32(0));
    let is_special = vceqq_u32(e, vdupq_n_u32(31));
    let mag = vbslq_u32(is_sub, sub, vbslq_u32(is_special, special, normal));
    vreinterpretq_f32_u32(vorrq_u32(sign, mag))
}

/// 4 f32 rounded to bf16 as `f32_to_bf16_bits` does: `(u + 0x7fff + lsb)
/// >> 16`, a NaN `(u >> 16) | 0x40`.
#[inline]
#[target_feature(enable = "neon")]
fn bf16_from4(u: uint32x4_t) -> uint16x4_t {
    let high = vshrq_n_u32::<16>(u);
    let lsb = vandq_u32(high, vdupq_n_u32(1));
    let rounded = vshrq_n_u32::<16>(vaddq_u32(u, vaddq_u32(lsb, vdupq_n_u32(0x7fff))));
    let nan = vorrq_u32(high, vdupq_n_u32(0x40));
    let is_nan = vcgtq_u32(
        vandq_u32(u, vdupq_n_u32(0x7fff_ffff)),
        vdupq_n_u32(0x7f80_0000),
    );
    vmovn_u32(vbslq_u32(is_nan, nan, rounded))
}

/// 4 bf16 (zero-extended to 32 bits) widened to f32 (a 16-bit shift,
/// exact).
#[inline]
#[target_feature(enable = "neon")]
fn f32_from_bf16(h: uint32x4_t) -> float32x4_t {
    vreinterpretq_f32_u32(vshlq_n_u32::<16>(h))
}

/// f32 to f16 (§6.1), 8 at a time.
#[target_feature(enable = "neon")]
fn f32_to_f16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<32>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let [v0, v1] = load2(a);
        let h = vcombine_u16(
            f16_from4(vreinterpretq_u32_f32(v0)),
            f16_from4(vreinterpretq_u32_f32(v1)),
        );
        store_bytes(b, vreinterpretq_u8_u16(h));
    }
    elem::convert(ElemKind::F32, st, ElemKind::F16, dt, st.len() / 4)
}

/// f16 to f32 (exact), 8 at a time.
#[target_feature(enable = "neon")]
fn f16_to_f32(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<32>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let h = vreinterpretq_u16_u8(load_bytes(a));
        let lo = f32_from_f16(vmovl_u16(vget_low_u16(h)));
        let hi = f32_from_f16(vmovl_high_u16(h));
        store2(b, [lo, hi]);
    }
    elem::convert(ElemKind::F16, st, ElemKind::F32, dt, st.len() / 2)
}

/// f32 to bf16 (§6.1), 8 at a time.
#[target_feature(enable = "neon")]
fn f32_to_bf16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<32>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let [v0, v1] = load2(a);
        let h = vcombine_u16(
            bf16_from4(vreinterpretq_u32_f32(v0)),
            bf16_from4(vreinterpretq_u32_f32(v1)),
        );
        store_bytes(b, vreinterpretq_u8_u16(h));
    }
    elem::convert(ElemKind::F32, st, ElemKind::Bf16, dt, st.len() / 4)
}

/// bf16 to f32 (exact), 8 at a time.
#[target_feature(enable = "neon")]
fn bf16_to_f32(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<32>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let h = vreinterpretq_u16_u8(load_bytes(a));
        let lo = f32_from_bf16(vmovl_u16(vget_low_u16(h)));
        let hi = f32_from_bf16(vmovl_high_u16(h));
        store2(b, [lo, hi]);
    }
    elem::convert(ElemKind::Bf16, st, ElemKind::F32, dt, st.len() / 2)
}

/// f16 to bf16 through f32 (the f16 to f32 step is exact), 8 at a time.
#[target_feature(enable = "neon")]
fn f16_to_bf16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let h = vreinterpretq_u16_u8(load_bytes(a));
        let lo = f32_from_f16(vmovl_u16(vget_low_u16(h)));
        let hi = f32_from_f16(vmovl_high_u16(h));
        let r = vcombine_u16(
            bf16_from4(vreinterpretq_u32_f32(lo)),
            bf16_from4(vreinterpretq_u32_f32(hi)),
        );
        store_bytes(b, vreinterpretq_u8_u16(r));
    }
    elem::convert(ElemKind::F16, st, ElemKind::Bf16, dt, st.len() / 2)
}

/// bf16 to f16 through f32 (the bf16 to f32 step is exact), 8 at a time.
#[target_feature(enable = "neon")]
fn bf16_to_f16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        let h = vreinterpretq_u16_u8(load_bytes(a));
        let lo = f32_from_bf16(vmovl_u16(vget_low_u16(h)));
        let hi = f32_from_bf16(vmovl_high_u16(h));
        let r = vcombine_u16(
            f16_from4(vreinterpretq_u32_f32(lo)),
            f16_from4(vreinterpretq_u32_f32(hi)),
        );
        store_bytes(b, vreinterpretq_u8_u16(r));
    }
    elem::convert(ElemKind::Bf16, st, ElemKind::F16, dt, st.len() / 2)
}

/// `I8`, `U8` or `I32` to f32 (exact, `I32` beyond 2²⁴ to nearest even).
#[target_feature(enable = "neon")]
fn int_to_f32(from: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let st = match from {
        ElemKind::I32 => {
            let (sc, st) = s.as_chunks::<16>();
            let dc = d.as_chunks_mut::<16>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store(b, vcvtq_f32_s32(vreinterpretq_s32_u8(load_bytes(a))));
            }
            st
        }
        ElemKind::I8 => {
            let (sc, st) = s.as_chunks::<8>();
            let dc = d.as_chunks_mut::<32>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                let w = vmovl_s8(vreinterpret_s8_u8(load_bytes8(a)));
                let lo = vcvtq_f32_s32(vmovl_s16(vget_low_s16(w)));
                let hi = vcvtq_f32_s32(vmovl_high_s16(w));
                store2(b, [lo, hi]);
            }
            st
        }
        _ => {
            let (sc, st) = s.as_chunks::<8>();
            let dc = d.as_chunks_mut::<32>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                let w = vmovl_u8(load_bytes8(a));
                let lo = vcvtq_f32_u32(vmovl_u16(vget_low_u16(w)));
                let hi = vcvtq_f32_u32(vmovl_high_u16(w));
                store2(b, [lo, hi]);
            }
            st
        }
    };
    // The tail: the elements after the whole chunks of the source.
    let done = (s.len() - st.len()) / from.unit_bytes();
    let dt = &mut d[4 * done..];
    elem::convert(from, st, ElemKind::F32, dt, st.len() / from.unit_bytes())
}

/// f32 to `I8`, `U8` or `I32`: toward zero, saturating, NaN to 0 (Rust's
/// `as`, §6.2). `fcvtzs`/`fcvtzu` convert exactly so (toward zero,
/// saturating, NaN to 0), and the saturating narrowings clamp to 8 bits.
#[target_feature(enable = "neon")]
fn f32_to_int(to: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let st = match to {
        ElemKind::I32 => {
            let (sc, st) = s.as_chunks::<16>();
            let dc = d.as_chunks_mut::<16>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store_bytes(b, vreinterpretq_u8_s32(vcvtq_s32_f32(load(a))));
            }
            st
        }
        ElemKind::I8 => {
            let (sc, st) = s.as_chunks::<32>();
            let dc = d.as_chunks_mut::<8>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                let [v0, v1] = load2(a);
                let w = vqmovn_high_s32(vqmovn_s32(vcvtq_s32_f32(v0)), vcvtq_s32_f32(v1));
                store_bytes8(b, vreinterpret_u8_s8(vqmovn_s16(w)));
            }
            st
        }
        _ => {
            let (sc, st) = s.as_chunks::<32>();
            let dc = d.as_chunks_mut::<8>().0;
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                let [v0, v1] = load2(a);
                let w = vqmovn_high_u32(vqmovn_u32(vcvtq_u32_f32(v0)), vcvtq_u32_f32(v1));
                store_bytes8(b, vqmovn_u16(w));
            }
            st
        }
    };
    let done = (s.len() - st.len()) / 4;
    let dt = &mut d[done * to.unit_bytes()..];
    elem::convert(ElemKind::F32, st, to, dt, st.len() / 4)
}

/// Whether one of the 32 values is a NaN.
#[inline]
#[target_feature(enable = "neon")]
fn has_nan(v: &[float32x4_t; 8]) -> bool {
    let mut m = vdupq_n_u32(0);
    for x in v {
        m = vorrq_u32(m, vmvnq_u32(vceqq_f32(*x, *x)));
    }
    vmaxvq_u32(m) != 0
}

/// The absolute values of 32 values.
#[inline]
#[target_feature(enable = "neon")]
fn abs8(v: &[float32x4_t; 8]) -> [float32x4_t; 8] {
    let mut a = *v;
    for x in a.iter_mut() {
        *x = vabsq_f32(*x);
    }
    a
}

/// The largest of 32 values without NaN that are all ≥ +0 (the maximum is
/// unique, so the order does not matter).
#[inline]
#[target_feature(enable = "neon")]
fn max32(a: &[float32x4_t; 8]) -> f32 {
    let m0 = vmaxq_f32(vmaxq_f32(a[0], a[1]), vmaxq_f32(a[2], a[3]));
    let m1 = vmaxq_f32(vmaxq_f32(a[4], a[5]), vmaxq_f32(a[6], a[7]));
    vmaxvq_f32(vmaxq_f32(m0, m1))
}

/// The index of the first of the 32 values (no NaN) equal to `t`, if any.
#[inline]
#[target_feature(enable = "neon")]
fn first_equal(a: &[float32x4_t; 8], t: f32) -> Option<usize> {
    static LANE: [u32; 4] = [0, 1, 2, 3];
    // SAFETY: `LANE` holds 4 readable u32.
    let lane = unsafe { vld1q_u32(LANE.as_ptr()) };
    let vt = vdupq_n_f32(t);
    let none = vdupq_n_u32(32);
    let mut first = none;
    for (k, ak) in a.iter().enumerate() {
        let index = vaddq_u32(lane, vdupq_n_u32(4 * k as u32));
        first = vminq_u32(first, vbslq_u32(vceqq_f32(*ak, vt), index, none));
    }
    let i = vminvq_u32(first) as usize;
    (i < 32).then_some(i)
}

/// 16 i32 lanes narrowed to i8 with saturation, in order.
#[inline]
#[target_feature(enable = "neon")]
fn pack_i8(q: &[int32x4_t]) -> int8x16_t {
    let (q0, q1, q2, q3) = match q {
        [a, b, c, d] => (*a, *b, *c, *d),
        _ => (
            vdupq_n_s32(0),
            vdupq_n_s32(0),
            vdupq_n_s32(0),
            vdupq_n_s32(0),
        ),
    };
    let lo = vqmovn_high_s32(vqmovn_s32(q0), q1);
    let hi = vqmovn_high_s32(vqmovn_s32(q2), q3);
    vqmovn_high_s16(vqmovn_s16(lo), hi)
}

/// The 32 f32 of a block, for the scalar quantization of a block.
fn floats(b: &[u8; 128]) -> [f32; 32] {
    let mut v = [0.0f32; 32];
    for (slot, c) in v.iter_mut().zip(b.as_chunks::<4>().0) {
        *slot = f32::from_le_bytes(*c);
    }
    v
}

/// F32 to `Q4_0` or `Q8_0` (`n` a multiple of 32), block by block.
#[target_feature(enable = "neon")]
fn quantize(to: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let blocks = s.as_chunks::<128>().0;
    if to == ElemKind::Q8_0 {
        for (b, o) in blocks.iter().zip(d.as_chunks_mut::<34>().0.iter_mut()) {
            q8_0_block(b, o);
        }
    } else {
        for (b, o) in blocks.iter().zip(d.as_chunks_mut::<18>().0.iter_mut()) {
            q4_0_block(b, o);
        }
    }
    Ok(())
}

/// `quant::quantize_block_q8_0` on a block of 32 f32 (§6.3). A block with a
/// NaN goes to the scalar function (its maximum depends on the order).
/// `frinta` rounds to nearest with ties away from zero, which is C's
/// `roundf` (`quant::round_half_away`) for every value; `fcvtzs` and the
/// saturating narrowings give Rust's `as i8`.
#[inline]
#[target_feature(enable = "neon")]
fn q8_0_block(b: &[u8; 128], out: &mut [u8; 34]) {
    let v = load8(b);
    if has_nan(&v) {
        *out = quant::quantize_block_q8_0(&floats(b));
        return;
    }
    let amax = max32(&abs8(&v));
    let d = amax / 127.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    let vid = vdupq_n_f32(id);
    let mut q = [vdupq_n_s32(0); 8];
    for k in 0..8 {
        q[k] = vcvtq_s32_f32(vrndaq_f32(vmulq_f32(v[k], vid)));
    }
    let first = vreinterpretq_u8_s8(pack_i8(&q[..4]));
    let second = vreinterpretq_u8_s8(pack_i8(&q[4..]));
    if let [c0, c1] = out[2..].as_chunks_mut::<16>().0 {
        store_bytes(c0, first);
        store_bytes(c1, second);
    }
}

/// `quant::quantize_block_q4_0` on a block of 32 f32 (§6.3). A block with a
/// NaN goes to the scalar function.
#[inline]
#[target_feature(enable = "neon")]
fn q4_0_block(b: &[u8; 128], out: &mut [u8; 18]) {
    let v = load8(b);
    if has_nan(&v) {
        *out = quant::quantize_block_q4_0(&floats(b));
        return;
    }
    // The element of the largest magnitude, the first one on a tie; +0 when
    // every element is a zero (the scalar loop never updates then).
    let a = abs8(&v);
    let amax = max32(&a);
    let max = if amax == 0.0 {
        0.0
    } else {
        match first_equal(&a, amax) {
            Some(i) => ld_f32(b, i),
            None => {
                *out = quant::quantize_block_q4_0(&floats(b));
                return;
            }
        }
    };
    let d = max / -8.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    let vid = vdupq_n_f32(id);
    let half = vdupq_n_f32(8.5);
    // min(15, (v·id + 8.5) as i8), as i8 lanes.
    let mut q = [vdupq_n_s32(0); 8];
    for k in 0..8 {
        q[k] = vcvtq_s32_f32(vaddq_f32(vmulq_f32(v[k], vid), half));
    }
    let fifteen = vdupq_n_s8(15);
    let x0 = vminq_s8(pack_i8(&q[..4]), fifteen);
    let x1 = vminq_s8(pack_i8(&q[4..]), fifteen);
    // Byte j = (element j) | (element j + 16) << 4 in u8 arithmetic, as
    // the scalar code computes it.
    let bytes = vorrq_u8(
        vreinterpretq_u8_s8(x0),
        vshlq_n_u8::<4>(vreinterpretq_u8_s8(x1)),
    );
    if let Some(qs) = out.last_chunk_mut::<16>() {
        store_bytes(qs, bytes);
    }
}

/// The scale of a quantized block (its first two bytes, an f16).
fn block_scale(b: &[u8]) -> f32 {
    match b.first_chunk::<2>() {
        Some(c) => f16_bits_to_f32(u16::from_le_bytes(*c)),
        None => 0.0,
    }
}

/// 16 i8 values widened to f32, times `dv`, stored as 64 bytes of `o` from
/// byte `off`.
#[inline]
#[target_feature(enable = "neon")]
fn store_scaled16(o: &mut [u8], off: usize, q: int8x16_t, dv: float32x4_t) {
    let w = [vmovl_s8(vget_low_s8(q)), vmovl_high_s8(q)];
    for (j, wj) in w.iter().enumerate() {
        let f0 = vcvtq_f32_s32(vmovl_s16(vget_low_s16(*wj)));
        let f1 = vcvtq_f32_s32(vmovl_high_s16(*wj));
        store_at(o, off + 32 * j, vmulq_f32(f0, dv));
        store_at(o, off + 32 * j + 16, vmulq_f32(f1, dv));
    }
}

/// `Q4_0` or `Q8_0` to F32 (`n` a multiple of 32): `(q − 8)·d` or `q·d`.
#[target_feature(enable = "neon")]
fn dequantize(from: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let out = d.as_chunks_mut::<128>().0;
    if from == ElemKind::Q8_0 {
        for (b, o) in s.as_chunks::<34>().0.iter().zip(out.iter_mut()) {
            let dv = vdupq_n_f32(block_scale(b));
            for h in 0..2 {
                let q = vreinterpretq_s8_u8(load_bytes(bytes16(b, 2 + 16 * h)));
                store_scaled16(o, 64 * h, q, dv);
            }
        }
    } else {
        let low = vdupq_n_u8(0x0f);
        let eight = vdupq_n_s8(8);
        for (b, o) in s.as_chunks::<18>().0.iter().zip(out.iter_mut()) {
            let dv = vdupq_n_f32(block_scale(b));
            let q = load_bytes(bytes16(b, 2));
            let lo = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(q, low)), eight);
            let hi = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8::<4>(q)), eight);
            store_scaled16(o, 0, lo, dv);
            store_scaled16(o, 64, hi, dv);
        }
    }
    Ok(())
}

// ---- dot products and gemv (fused multiply-add, §7.3) -------------------------

/// Stores `v` as the f32 element `i` of `b` (nothing if outside).
fn st_f32(b: &mut [u8], i: usize, v: f32) {
    if let Some(c) = i
        .checked_mul(4)
        .and_then(|s| b.get_mut(s..))
        .and_then(|t| t.first_chunk_mut::<4>())
    {
        *c = v.to_le_bytes();
    }
}

/// The 16 partial sums of four vectors (partial sums 0-3, 4-7, 8-11 and
/// 12-15).
#[inline]
#[target_feature(enable = "neon")]
fn partials_f32(acc: &[float32x4_t; 4]) -> [f32; 16] {
    let mut s = [0.0f32; 16];
    for (c, a) in s.as_chunks_mut::<4>().0.iter_mut().zip(acc) {
        // SAFETY: `c` holds 4 writable f32.
        unsafe { vst1q_f32(c.as_mut_ptr(), *a) };
    }
    s
}

/// Σ xᵢyᵢ of two equally long f32 byte strings on the 16 partial sums of
/// §7.2: element i goes to partial sum i mod 16 by fused multiply-add (four
/// vectors of 4 lanes); the ragged end is added with a separate
/// multiplication and addition; the partial sums are combined as §7.2 says.
#[inline]
#[target_feature(enable = "neon")]
fn dot_f32_bytes(xs: &[u8], ys: &[u8]) -> f32 {
    let mut acc = [vdupq_n_f32(0.0); 4];
    let (xc, xt) = xs.as_chunks::<64>();
    let (yc, yt) = ys.as_chunks::<64>();
    for (a, b) in xc.iter().zip(yc) {
        let (xv, yv) = (load4(a), load4(b));
        for k in 0..4 {
            acc[k] = vfmaq_f32(acc[k], xv[k], yv[k]);
        }
    }
    let mut s = partials_f32(&acc);
    let tail = xt.as_chunks::<4>().0.iter().zip(yt.as_chunks::<4>().0);
    for (i, (a, b)) in tail.enumerate() {
        s[i] += f32::from_le_bytes(*a) * f32::from_le_bytes(*b);
    }
    kernels::reduce16_f32(s)
}

/// The 32 quantized values of a `Q8_0` block as two halves of 16 bytes.
#[inline]
#[target_feature(enable = "neon")]
fn q8_halves(b: &[u8; 34]) -> (int8x16_t, int8x16_t) {
    (
        vreinterpretq_s8_u8(load_bytes(bytes16(b, 2))),
        vreinterpretq_s8_u8(load_bytes(bytes16(b, 18))),
    )
}

/// The exact integer products of 32 pairs of i8 values (`x0`·`y0` and
/// `x1`·`y1`), summed into 4 i32 lanes (their total is the block's sum
/// S_b). `smull` widens to i16 before it multiplies, so every byte, −128
/// included, gives the exact product (at most 16384 in magnitude), and
/// `sadalp` adds pairs of them into the i32 lanes (a lane is at most
/// 8·16384 = 131072, exact in f32) (§7.5, §8.5).
#[inline]
#[target_feature(enable = "neon")]
fn block_sums(x0: int8x16_t, x1: int8x16_t, y0: int8x16_t, y1: int8x16_t) -> int32x4_t {
    let mut s = vdupq_n_s32(0);
    s = vpadalq_s16(s, vmull_s8(vget_low_s8(x0), vget_low_s8(y0)));
    s = vpadalq_s16(s, vmull_high_s8(x0, y0));
    s = vpadalq_s16(s, vmull_s8(vget_low_s8(x1), vget_low_s8(y1)));
    vpadalq_s16(s, vmull_high_s8(x1, y1))
}

/// The integer sums of a `Q8_0` block times a `Q8_0` block, in 4 i32 lanes.
#[inline]
#[target_feature(enable = "neon")]
fn block_q8_q8(x: &[u8; 34], y: &[u8; 34]) -> int32x4_t {
    let (x0, x1) = q8_halves(x);
    let (y0, y1) = q8_halves(y);
    block_sums(x0, x1, y0, y1)
}

/// The integer sums of a `Q4_0` block times a `Q8_0` block, in 4 i32 lanes:
/// element j (< 16) is the low nibble of byte j minus 8 and pairs with
/// y[j], element j + 16 the high nibble minus 8 with y[j + 16].
#[inline]
#[target_feature(enable = "neon")]
fn block_q4_q8(x: &[u8; 18], y: &[u8; 34]) -> int32x4_t {
    let q = load_bytes(bytes16(x, 2));
    let eight = vdupq_n_s8(8);
    let lo = vsubq_s8(vreinterpretq_s8_u8(vandq_u8(q, vdupq_n_u8(0x0f))), eight);
    let hi = vsubq_s8(vreinterpretq_s8_u8(vshrq_n_u8::<4>(q)), eight);
    let (y0, y1) = q8_halves(y);
    block_sums(lo, hi, y0, y1)
}

/// The dot product of whole blocks (§7.5): `xs` holds blocks of `kx`
/// (`Q4_0` or `Q8_0`), `ys` as many `Q8_0` blocks. For each block the 4
/// lanes of exact integer sums are converted to f32 (exactly) and added,
/// times dx·dy (exact in f32: two f16 values), to a 4-lane accumulator by
/// fused multiply-add; the lanes are summed at the end (two additions).
/// Each product goes through at most nb + 2 roundings, within the m = nb +
/// 3 of §7.3.
#[inline]
#[target_feature(enable = "neon")]
fn dot_quant_bytes(kx: ElemKind, xs: &[u8], ys: &[u8]) -> f32 {
    let mut acc = vdupq_n_f32(0.0);
    let yb = ys.as_chunks::<34>().0;
    if kx == ElemKind::Q4_0 {
        for (x, y) in xs.as_chunks::<18>().0.iter().zip(yb) {
            let d = vdupq_n_f32(block_scale(x) * block_scale(y));
            let s = vcvtq_f32_s32(block_q4_q8(x, y));
            acc = vfmaq_f32(acc, s, d);
        }
    } else {
        for (x, y) in xs.as_chunks::<34>().0.iter().zip(yb) {
            let d = vdupq_n_f32(block_scale(x) * block_scale(y));
            let s = vcvtq_f32_s32(block_q8_q8(x, y));
            acc = vfmaq_f32(acc, s, d);
        }
    }
    vaddvq_f32(acc)
}

/// `kernels::dot`: `F32`·`F32` on the 16 partial sums of §7.2, or the
/// quantized dot of `Q4_0`/`Q8_0` weights and `Q8_0` values (§7.5), both
/// with fused multiply-add (within the bounds of §7.3).
#[target_feature(enable = "neon")]
pub fn dot(kx: ElemKind, x: &[u8], ky: ElemKind, y: &[u8], n: usize) -> Result<f32, KernelError> {
    use ElemKind::*;
    let pair = matches!((kx, ky), (F32, F32) | (Q4_0 | Q8_0, Q8_0));
    let sizes = match (kx.bytes_for(n), ky.bytes_for(n)) {
        (Ok(xb), Ok(yb)) if pair && x.len() >= xb && y.len() >= yb => Some((xb, yb)),
        _ => None,
    };
    let Some((xb, yb)) = sizes else {
        return kernels::dot(kx, x, ky, y, n);
    };
    let (xs, ys) = (&x[..xb], &y[..yb]);
    Ok(if kx == F32 {
        dot_f32_bytes(xs, ys)
    } else {
        dot_quant_bytes(kx, xs, ys)
    })
}

/// `α·s`, plus `β·old` unless β is 0 (then `old` is not read), as the
/// scalar `gemv` and `gemm` compute it.
fn scaled_sum(alpha: f32, s: f32, beta: f32, old: f32) -> f32 {
    if beta == 0.0 {
        alpha * s
    } else {
        alpha * s + beta * old
    }
}

/// Whether the arguments of `gemv` are a non-empty, well-formed call whose
/// slices hold the matrix and the vectors (§7.1). Anything else goes to the
/// scalar kernel (empty matrices, and the errors).
fn gemv_ok(
    trans: bool,
    rows: usize,
    cols: usize,
    a_kind: ElemKind,
    a_len: usize,
    lda: usize,
    x_len: usize,
    y_len: usize,
) -> bool {
    use ElemKind::*;
    if rows == 0 || cols == 0 || lda < cols {
        return false;
    }
    let quantized = match a_kind {
        F32 => false,
        Q4_0 | Q8_0 => true,
        _ => return false,
    };
    if quantized && (trans || !cols.is_multiple_of(32) || !lda.is_multiple_of(32)) {
        return false;
    }
    let Some(extent) = (rows - 1)
        .checked_mul(lda)
        .and_then(|v| v.checked_add(cols))
    else {
        return false;
    };
    let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
    let xk = if quantized { Q8_0 } else { F32 };
    match (
        a_kind.bytes_for(extent),
        xk.bytes_for(xn),
        F32.bytes_for(yn),
    ) {
        (Ok(ab), Ok(xb), Ok(yb)) => a_len >= ab && x_len >= xb && y_len >= yb,
        _ => false,
    }
}

/// `kernels::gemv`: y ← α·op(A)·x + β·y. Each output is `α·s + β·y` with
/// `s` the dot product of a row (or, transposed, a column) with `x`, as
/// [`dot`] computes it; a transposed sum adds row i to partial sum i mod 16
/// (§7.1, §7.2).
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
    if !gemv_ok(trans, rows, cols, a_kind, a.len(), lda, x.len(), y.len()) {
        return kernels::gemv(trans, rows, cols, alpha, a_kind, a, lda, x, beta, y);
    }
    if trans {
        gemv_t(rows, cols, alpha, a, lda, x, beta, y);
        return Ok(());
    }
    let unit = a_kind.unit_bytes();
    let row_bytes = cols / a_kind.unit_len() * unit;
    let xs = &x[..row_bytes / unit * if a_kind == ElemKind::F32 { 4 } else { 34 }];
    for j in 0..rows {
        // Row j starts at element j·lda, a block boundary when quantized
        // (`lda` is a multiple of 32); it lies in `a` (`gemv_ok`).
        let start = j * lda / a_kind.unit_len() * unit;
        let row = &a[start..start + row_bytes];
        let s = if a_kind == ElemKind::F32 {
            dot_f32_bytes(row, xs)
        } else {
            dot_quant_bytes(a_kind, row, xs)
        };
        let v = scaled_sum(alpha, s, beta, ld_f32(y, j));
        st_f32(y, j, v);
    }
    Ok(())
}

/// The transposed `F32` gemv: y_j = α·Σᵢ a[i·lda + j]·xᵢ + β·y_j, four
/// columns at a time, row i in partial sum i mod 16 (16 vectors of 4
/// columns), by fused multiply-add for whole groups of 16 rows and with a
/// separate multiplication and addition for the rows after them. The last
/// columns (fewer than 4) take the scalar order. The arguments are checked
/// (`gemv_ok`).
#[target_feature(enable = "neon")]
fn gemv_t(
    rows: usize,
    cols: usize,
    alpha: f32,
    a: &[u8],
    lda: usize,
    x: &[u8],
    beta: f32,
    y: &mut [u8],
) {
    let full = rows / 16 * 16;
    let mut j = 0;
    while j + 4 <= cols {
        let mut acc = [vdupq_n_f32(0.0); 16];
        let mut i = 0;
        while i < full {
            for (p, slot) in acc.iter_mut().enumerate() {
                let xi = vdupq_n_f32(ld_f32(x, i + p));
                let av = load(bytes16(a, 4 * ((i + p) * lda + j)));
                *slot = vfmaq_f32(*slot, av, xi);
            }
            i += 16;
        }
        for (p, i) in (full..rows).enumerate() {
            let xi = vdupq_n_f32(ld_f32(x, i));
            let av = load(bytes16(a, 4 * (i * lda + j)));
            acc[p] = vaddq_f32(acc[p], vmulq_f32(av, xi));
        }
        for k in 0..8 {
            acc[k] = vaddq_f32(acc[k], acc[k + 8]);
        }
        for k in 0..4 {
            acc[k] = vaddq_f32(acc[k], acc[k + 4]);
        }
        for k in 0..2 {
            acc[k] = vaddq_f32(acc[k], acc[k + 2]);
        }
        let s = vaddq_f32(acc[0], acc[1]);
        for (l, sv) in lanes(s).into_iter().enumerate() {
            let v = scaled_sum(alpha, sv, beta, ld_f32(y, j + l));
            st_f32(y, j + l, v);
        }
        j += 4;
    }
    for j in j..cols {
        let mut s = [0.0f32; 16];
        for i in 0..rows {
            s[i & 15] += ld_f32(a, i * lda + j) * ld_f32(x, i);
        }
        let v = scaled_sum(alpha, kernels::reduce16_f32(s), beta, ld_f32(y, j));
        st_f32(y, j, v);
    }
}

// ---- sgemm (§7.4) ------------------------------------------------------------

/// Rows of the micro-kernel (§7.4: 8x12 on NEON).
pub const MR: usize = 8;
/// Columns of the micro-kernel (three vectors of 4).
pub const NR: usize = 12;
/// The block of `k`: part of the definition (§7.4).
pub const KC: usize = kernels::GEMM_KC;
/// Rows of a packed block of A (a multiple of `MR`; for speed only).
pub const MC: usize = 168;
/// Columns of a packed block of B (a multiple of `NR`; for speed only).
pub const NC: usize = 4080;

/// Whether a `rows x cols` row-major f32 matrix (both at least 1) with row
/// distance `ld` fits in `len` bytes.
fn fits(rows: usize, cols: usize, ld: usize, len: usize) -> bool {
    ld >= cols
        && (rows - 1)
            .checked_mul(ld)
            .and_then(|e| e.checked_add(cols))
            .and_then(|e| e.checked_mul(4))
            .is_some_and(|bytes| bytes <= len)
}

/// Whether the arguments of `gemm` are a call with `m`, `n` and `k` at
/// least 1 whose slices hold the three matrices. Anything else (empty
/// sizes, `k = 0`, the errors) goes to the scalar kernel.
fn gemm_ok(
    ta: bool,
    tb: bool,
    m: usize,
    n: usize,
    k: usize,
    a_len: usize,
    lda: usize,
    b_len: usize,
    ldb: usize,
    c_len: usize,
    ldc: usize,
) -> bool {
    if m == 0 || n == 0 || k == 0 {
        return false;
    }
    let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
    let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
    fits(a_rows, a_cols, lda, a_len) && fits(b_rows, b_cols, ldb, b_len) && fits(m, n, ldc, c_len)
}

/// The packing buffers of one `gemm` call: zero-filled f32 from the C
/// library's `calloc`, 64-byte aligned, freed when dropped. Not an object,
/// so the leak counts do not see it (§7.4); no memory is fatal, as for
/// every allocation of the runtime.
struct Workspace {
    raw: *mut u8,
    len: usize,
}

impl Workspace {
    fn new(len: usize) -> Workspace {
        let bytes = len.checked_mul(4).and_then(|b| b.checked_add(64));
        let raw = match bytes {
            // SAFETY: the C library's allocator; the result is checked.
            Some(b) => unsafe { crate::sys::calloc(1, b) as *mut u8 },
            None => core::ptr::null_mut(),
        };
        if raw.is_null() {
            crate::io::fatal(b"out of memory", 2);
        }
        Workspace { raw, len }
    }

    /// The `len` f32 of the buffer.
    fn floats(&mut self) -> &mut [f32] {
        let p = self.raw.wrapping_add(self.raw.align_offset(64)) as *mut f32;
        // SAFETY: the allocation holds 4·len + 64 zero-filled bytes, so the
        // len f32 from the first 64-byte boundary lie in it, aligned and
        // initialized; `&mut self` makes the slice the only access.
        unsafe { core::slice::from_raw_parts_mut(p, self.len) }
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `calloc` and is freed once.
        unsafe { crate::sys::free(self.raw.cast()) }
    }
}

/// Packs the block of op(B) of rows `pc .. pc + kc` and columns
/// `jc .. jc + nc` into strips of `NR` columns: strip s holds, for each p,
/// the `NR` values of row pc + p from column jc + s·NR, zeros past `nc`.
fn pack_b(
    tb: bool,
    b: &[[u8; 4]],
    ldb: usize,
    pc: usize,
    jc: usize,
    kc: usize,
    nc: usize,
    bp: &mut [f32],
) {
    for (s, j0) in (0..nc).step_by(NR).enumerate() {
        let w = NR.min(nc - j0);
        let strip = &mut bp[s * kc * NR..][..kc * NR];
        for (p, row) in strip.as_chunks_mut::<NR>().0.iter_mut().enumerate() {
            let kk = pc + p;
            if !tb && w == NR {
                let at = kk * ldb + jc + j0;
                for (d, v) in row.iter_mut().zip(&b[at..at + NR]) {
                    *d = f32::from_le_bytes(*v);
                }
            } else {
                for (col, d) in row.iter_mut().enumerate() {
                    *d = if col < w {
                        let j = jc + j0 + col;
                        f32::from_le_bytes(b[if tb { j * ldb + kk } else { kk * ldb + j }])
                    } else {
                        0.0
                    };
                }
            }
        }
    }
}

/// Packs the block of op(A) of rows `ic .. ic + mc` and columns
/// `pc .. pc + kc` into strips of `MR` rows: strip s holds, for each p, the
/// `MR` values of column pc + p from row ic + s·MR, zeros past `mc`.
fn pack_a(
    ta: bool,
    a: &[[u8; 4]],
    lda: usize,
    ic: usize,
    pc: usize,
    mc: usize,
    kc: usize,
    ap: &mut [f32],
) {
    for (s, i0) in (0..mc).step_by(MR).enumerate() {
        let h = MR.min(mc - i0);
        let strip = &mut ap[s * kc * MR..][..kc * MR];
        for (p, col) in strip.as_chunks_mut::<MR>().0.iter_mut().enumerate() {
            let kk = pc + p;
            for (r, d) in col.iter_mut().enumerate() {
                *d = if r < h {
                    let i = ic + i0 + r;
                    f32::from_le_bytes(a[if ta { kk * lda + i } else { i * lda + kk }])
                } else {
                    0.0
                };
            }
        }
    }
}

/// The 8x12 micro-kernel: the sums over one block of `k` of a strip of A
/// (`ap`, `MR` values per step) and a strip of B (`bp`, `NR` values per
/// step), each from 0 in the order of `k`, one fused multiply-add per step
/// (§7.4). Twenty-four accumulators, three loads of B and two of A (whose
/// lanes the multiply-adds take by index) fit the 32 vector registers. Row
/// r is in the three vectors of element r.
#[inline]
#[target_feature(enable = "neon")]
fn micro_8x12(ap: &[f32], bp: &[f32]) -> [[float32x4_t; 3]; MR] {
    let mut c = [[vdupq_n_f32(0.0); 3]; MR];
    for (a, b) in ap.as_chunks::<MR>().0.iter().zip(bp.as_chunks::<NR>().0) {
        // SAFETY: `b` holds 12 readable f32 and `a` 8; the loads need no
        // alignment.
        let (b0, b1, b2, a0, a1) = unsafe {
            (
                vld1q_f32(b.as_ptr()),
                vld1q_f32(b.as_ptr().add(4)),
                vld1q_f32(b.as_ptr().add(8)),
                vld1q_f32(a.as_ptr()),
                vld1q_f32(a.as_ptr().add(4)),
            )
        };
        // Row `$r` += lane `$lane` of `$a` times the 12 values of B.
        macro_rules! row {
            ($r:literal, $a:ident, $lane:literal) => {
                c[$r][0] = vfmaq_laneq_f32::<$lane>(c[$r][0], b0, $a);
                c[$r][1] = vfmaq_laneq_f32::<$lane>(c[$r][1], b1, $a);
                c[$r][2] = vfmaq_laneq_f32::<$lane>(c[$r][2], b2, $a);
            };
        }
        row!(0, a0, 0);
        row!(1, a0, 1);
        row!(2, a0, 2);
        row!(3, a0, 3);
        row!(4, a1, 0);
        row!(5, a1, 1);
        row!(6, a1, 2);
        row!(7, a1, 3);
    }
    c
}

/// Adds the sums of a tile to C (`rows x cols` from row `i0`, column `j0`):
/// on the first block of `k`, c ← α·s + β·c (α·s without reading C when β
/// is 0); on later blocks, c ← c + α·s (§7.4). A tile on the edge writes
/// only its part inside C.
#[inline]
#[target_feature(enable = "neon")]
fn update(
    c: &mut [u8],
    ldc: usize,
    i0: usize,
    j0: usize,
    rows: usize,
    cols: usize,
    tile: &[[float32x4_t; 3]; MR],
    first: bool,
    alpha: f32,
    beta: f32,
) {
    let va = vdupq_n_f32(alpha);
    let vb = vdupq_n_f32(beta);
    for (r, t) in tile.iter().enumerate().take(rows) {
        let at = (i0 + r) * ldc + j0;
        if cols == NR {
            for (h, &s) in t.iter().enumerate() {
                let off = 4 * at + 16 * h;
                let v = if first && beta == 0.0 {
                    vmulq_f32(va, s)
                } else if first {
                    let old = load(bytes16(c, off));
                    vaddq_f32(vmulq_f32(va, s), vmulq_f32(vb, old))
                } else {
                    let old = load(bytes16(c, off));
                    vaddq_f32(old, vmulq_f32(va, s))
                };
                store_at(c, off, v);
            }
        } else {
            let parts = [lanes(t[0]), lanes(t[1]), lanes(t[2])];
            for col in 0..cols {
                let s = parts[col / 4][col % 4];
                let v = if first && beta == 0.0 {
                    alpha * s
                } else if first {
                    alpha * s + beta * ld_f32(c, at + col)
                } else {
                    ld_f32(c, at + col) + alpha * s
                };
                st_f32(c, at + col, v);
            }
        }
    }
}

/// `kernels::gemm`: C ← α·op(A)·op(B) + β·C in the form of BLIS (§7.4): C
/// in blocks of `NC` columns, `k` in blocks of `KC`, A in blocks of `MC`
/// rows; the blocks of B and A are packed into strips of `NR` columns and
/// `MR` rows (zeros past the edges) and the 8x12 micro-kernel computes each
/// tile of C. Element (i, j) is the definition of §7.4 with the sum of each
/// block of `k` done by fused multiply-add.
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
    if !gemm_ok(ta, tb, m, n, k, a.len(), lda, b.len(), ldb, c.len(), ldc) {
        return kernels::gemm(ta, tb, m, n, k, alpha, a, lda, b, ldb, beta, c, ldc);
    }
    let (a, b) = (a.as_chunks::<4>().0, b.as_chunks::<4>().0);
    let kc_max = k.min(KC);
    let a_len = m.min(MC).next_multiple_of(MR) * kc_max;
    let b_len = n.min(NC).next_multiple_of(NR) * kc_max;
    let mut ws = Workspace::new(a_len + b_len);
    let (ap, bp) = ws.floats().split_at_mut(a_len);
    let mut jc = 0;
    while jc < n {
        let nc = NC.min(n - jc);
        let mut pc = 0;
        while pc < k {
            let kc = KC.min(k - pc);
            pack_b(tb, b, ldb, pc, jc, kc, nc, bp);
            let mut ic = 0;
            while ic < m {
                let mc = MC.min(m - ic);
                pack_a(ta, a, lda, ic, pc, mc, kc, ap);
                for jr in (0..nc).step_by(NR) {
                    let bs = &bp[jr / NR * kc * NR..][..kc * NR];
                    for ir in (0..mc).step_by(MR) {
                        let as_ = &ap[ir / MR * kc * MR..][..kc * MR];
                        let tile = micro_8x12(as_, bs);
                        let (rows, cols) = (MR.min(mc - ir), NR.min(nc - jr));
                        update(
                            c,
                            ldc,
                            ic + ir,
                            jc + jr,
                            rows,
                            cols,
                            &tile,
                            pc == 0,
                            alpha,
                            beta,
                        );
                    }
                }
                ic += mc;
            }
            pc += kc;
        }
        jc += nc;
    }
    Ok(())
}
