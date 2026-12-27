//! The x86_64 kernels with AVX2, FMA and F16C (19-dense-simd.md §7, §8.4).
//!
//! Every function here has `#[target_feature(enable = "avx2,fma,f16c")]`;
//! the dispatch entry (`super`) calls them only after `cpu::path` found the
//! three features. They take the arguments of the scalar kernels of
//! `cirka-kernels` and return the same results:
//!
//! - bit for bit for `axpy`, `scale`, `add`, `mul`, `rope`, the
//!   conversions, quantization, dequantization, `rmsnorm` and `softmax`:
//!   the same operations in the same order (§7.2), no fused multiply-add;
//! - within the bounds of §7.3 for `dot`, `gemv`, `gemm` and the quantized
//!   dot, whose sums use fused multiply-add on the order of §7.2 and §7.4.
//!
//! Memory: arrays are byte slices. Before any vector code a function checks
//! that its slices hold the extent the call needs; when they do not (or the
//! arguments are otherwise bad) it hands the call to the scalar kernel,
//! which reports the error. Vector loads and stores then go through
//! fixed-size chunks of those slices (`as_chunks`, `first_chunk`), so no
//! load or store, the tail of a loop included, leaves the checked range.
//! The ragged ends of the vector loops run the scalar kernels on the
//! remaining bytes, which gives the scalar results there.

// The kernels take the arguments of the scalar ones and of the entries
// (§8.2), as `abi.rs` does.
#![allow(clippy::too_many_arguments)]

use core::arch::x86_64::*;

use cirka_kernels::half::{f16_bits_to_f32, f32_to_f16_bits};
use cirka_kernels::kernels::{self, reduce16_f64};
use cirka_kernels::math::exp_f32;
use cirka_kernels::quant;
use cirka_kernels::{ElemKind, KernelError, elem};

// ---- loads and stores --------------------------------------------------------

/// The 8 f32 in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load(c: &[u8; 32]) -> __m256 {
    // SAFETY: `c` holds 32 readable bytes; the load needs no alignment.
    unsafe { _mm256_loadu_ps(c.as_ptr().cast()) }
}

/// Stores 8 f32 in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store(c: &mut [u8; 32], v: __m256) {
    // SAFETY: `c` holds 32 writable bytes; the store needs no alignment.
    unsafe { _mm256_storeu_ps(c.as_mut_ptr().cast(), v) }
}

/// The 16 f32 in `c`, as two vectors.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load2(c: &[u8; 64]) -> (__m256, __m256) {
    // SAFETY: `c` holds 64 readable bytes; the loads need no alignment.
    unsafe {
        let p = c.as_ptr();
        (_mm256_loadu_ps(p.cast()), _mm256_loadu_ps(p.add(32).cast()))
    }
}

/// Stores 16 f32 in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store2(c: &mut [u8; 64], v0: __m256, v1: __m256) {
    // SAFETY: `c` holds 64 writable bytes; the stores need no alignment.
    unsafe {
        let p = c.as_mut_ptr();
        _mm256_storeu_ps(p.cast(), v0);
        _mm256_storeu_ps(p.add(32).cast(), v1);
    }
}

/// The 32 f32 of a quantization block of `c`, as four vectors.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load4(c: &[u8; 128]) -> [__m256; 4] {
    // SAFETY: `c` holds 128 readable bytes; the loads need no alignment.
    unsafe {
        let p = c.as_ptr();
        [
            _mm256_loadu_ps(p.cast()),
            _mm256_loadu_ps(p.add(32).cast()),
            _mm256_loadu_ps(p.add(64).cast()),
            _mm256_loadu_ps(p.add(96).cast()),
        ]
    }
}

/// Stores 8 f32 in `b` from byte `off` (nothing if outside).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store_at(b: &mut [u8], off: usize, v: __m256) {
    if let Some(c) = b.get_mut(off..).and_then(|s| s.first_chunk_mut::<32>()) {
        store(c, v);
    }
}

/// The 16 bytes in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load16(c: &[u8; 16]) -> __m128i {
    // SAFETY: `c` holds 16 readable bytes; the load needs no alignment.
    unsafe { _mm_loadu_si128(c.as_ptr().cast()) }
}

/// Stores 16 bytes in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store16(c: &mut [u8; 16], v: __m128i) {
    // SAFETY: `c` holds 16 writable bytes; the store needs no alignment.
    unsafe { _mm_storeu_si128(c.as_mut_ptr().cast(), v) }
}

/// The 8 bytes in `c`, in the low half of a vector.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load8(c: &[u8; 8]) -> __m128i {
    // SAFETY: `c` holds 8 readable bytes; `movq` reads exactly 8 and needs
    // no alignment.
    unsafe { _mm_loadl_epi64(c.as_ptr().cast()) }
}

/// Stores the low 8 bytes of `v` in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store8(c: &mut [u8; 8], v: __m128i) {
    // SAFETY: `c` holds 8 writable bytes; `movq` writes exactly 8 and needs
    // no alignment.
    unsafe { _mm_storel_epi64(c.as_mut_ptr().cast(), v) }
}

/// The 8 bytes of `b` from byte `off` (zeros if outside).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load8_at(b: &[u8], off: usize) -> __m128i {
    let c = b
        .get(off..)
        .and_then(|s| s.first_chunk::<8>())
        .unwrap_or(&[0; 8]);
    load8(c)
}

/// The 32 bytes in `c` as an integer vector.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn load_i(c: &[u8; 32]) -> __m256i {
    // SAFETY: `c` holds 32 readable bytes; the load needs no alignment.
    unsafe { _mm256_loadu_si256(c.as_ptr().cast()) }
}

/// Stores an integer vector in `c`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn store_i(c: &mut [u8; 32], v: __m256i) {
    // SAFETY: `c` holds 32 writable bytes; the store needs no alignment.
    unsafe { _mm256_storeu_si256(c.as_mut_ptr().cast(), v) }
}

/// The 8 lanes of `v`.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn lanes(v: __m256) -> [f32; 8] {
    let mut out = [0.0f32; 8];
    // SAFETY: `out` holds 8 writable f32.
    unsafe { _mm256_storeu_ps(out.as_mut_ptr(), v) };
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

/// The four f64 vectors of 16 partial sums as the array of §7.2.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn partials_f64(acc: &[__m256d; 4]) -> [f64; 16] {
    let mut s = [0.0f64; 16];
    for (k, a) in acc.iter().enumerate() {
        if let Some(c) = s.get_mut(4 * k..4 * k + 4) {
            // SAFETY: `c` holds 4 writable f64.
            unsafe { _mm256_storeu_pd(c.as_mut_ptr(), *a) };
        }
    }
    s
}

/// The 16 values of `v0` and `v1` (elements `16q .. 16q + 16`) widened to
/// f64, in the four vectors of partial sums 0-3, 4-7, 8-11 and 12-15.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn widen16(v0: __m256, v1: __m256) -> [__m256d; 4] {
    [
        _mm256_cvtps_pd(_mm256_castps256_ps128(v0)),
        _mm256_cvtps_pd(_mm256_extractf128_ps::<1>(v0)),
        _mm256_cvtps_pd(_mm256_castps256_ps128(v1)),
        _mm256_cvtps_pd(_mm256_extractf128_ps::<1>(v1)),
    ]
}

// ---- element-wise kernels (bit for bit) --------------------------------------

/// `kernels::axpy`: yᵢ ← yᵢ + α·xᵢ, the multiplication and the addition
/// rounded separately.
#[target_feature(enable = "avx2,fma,f16c")]
pub fn axpy(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::axpy(alpha, x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    let va = _mm256_set1_ps(alpha);
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let v = _mm256_add_ps(load(b), _mm256_mul_ps(va, load(a)));
        store(b, v);
    }
    kernels::axpy(alpha, xt, yt, xt.len() / 4)
}

/// `kernels::scale`: yᵢ ← α·xᵢ.
#[target_feature(enable = "avx2,fma,f16c")]
pub fn scale(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::scale(alpha, x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    let va = _mm256_set1_ps(alpha);
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        store(b, _mm256_mul_ps(va, load(a)));
    }
    kernels::scale(alpha, xt, yt, xt.len() / 4)
}

/// `kernels::add`: yᵢ ← yᵢ + xᵢ.
#[target_feature(enable = "avx2,fma,f16c")]
pub fn add(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::add(x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let v = _mm256_add_ps(load(b), load(a));
        store(b, v);
    }
    kernels::add(xt, yt, xt.len() / 4)
}

/// `kernels::mul`: yᵢ ← yᵢ·xᵢ.
#[target_feature(enable = "avx2,fma,f16c")]
pub fn mul(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::mul(x, y, n);
    };
    let (xc, xt) = x[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let v = _mm256_mul_ps(load(b), load(a));
        store(b, v);
    }
    kernels::mul(xt, yt, xt.len() / 4)
}

/// `kernels::rope`: (a, b) ← (a·c − b·s, a·s + b·c) for each pair, with the
/// table `cs` of pairs (c, s). Each output is one rounded product minus or
/// plus another, as in the scalar kernel (`addsub`).
#[target_feature(enable = "avx2,fma,f16c")]
pub fn rope(cs: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let len = f32_len(n, &[cs.len(), y.len()]);
    let Some(len) = len.filter(|_| n.is_multiple_of(2)) else {
        return kernels::rope(cs, y, n);
    };
    let (cc, ct) = cs[..len].as_chunks::<32>();
    let (yc, yt) = y[..len].as_chunks_mut::<32>();
    for (t, b) in cc.iter().zip(yc.iter_mut()) {
        let (v, t) = (load(b), load(t));
        // [c0 c0 c1 c1 ...], [s0 s0 s1 s1 ...], [b0 a0 b1 a1 ...]
        let c = _mm256_moveldup_ps(t);
        let s = _mm256_movehdup_ps(t);
        let swapped = _mm256_permute_ps::<0b10_11_00_01>(v);
        let r = _mm256_addsub_ps(_mm256_mul_ps(v, c), _mm256_mul_ps(swapped, s));
        store(b, r);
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

/// `exp_f32` on 8 lanes: the same operations in the same order, so the
/// same bits (a NaN stays a NaN).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
pub fn exp8(x: __m256) -> __m256 {
    // n = floor(log2(e)·x + 0.5); `floor` is what the scalar `floor_small`
    // computes for these magnitudes.
    let t = _mm256_add_ps(
        _mm256_mul_ps(_mm256_set1_ps(core::f32::consts::LOG2_E), x),
        _mm256_set1_ps(0.5),
    );
    let n = _mm256_floor_ps(t);
    let r = _mm256_sub_ps(x, _mm256_mul_ps(n, _mm256_set1_ps(EXP_C1)));
    let r = _mm256_sub_ps(r, _mm256_mul_ps(n, _mm256_set1_ps(EXP_C2)));
    let z = _mm256_mul_ps(r, r);
    let mut p = _mm256_set1_ps(EXP_P0);
    p = _mm256_add_ps(_mm256_mul_ps(p, r), _mm256_set1_ps(EXP_P1));
    p = _mm256_add_ps(_mm256_mul_ps(p, r), _mm256_set1_ps(EXP_P2));
    p = _mm256_add_ps(_mm256_mul_ps(p, r), _mm256_set1_ps(EXP_P3));
    p = _mm256_add_ps(_mm256_mul_ps(p, r), _mm256_set1_ps(EXP_P4));
    p = _mm256_add_ps(_mm256_mul_ps(p, r), _mm256_set1_ps(EXP_P5));
    let p = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(p, z), r), _mm256_set1_ps(1.0));
    // 2^n in two halves: n1 = n / 2 (toward zero), n2 = n - n1.
    let ni = _mm256_cvttps_epi32(n);
    let n1 = _mm256_srai_epi32::<1>(_mm256_add_epi32(ni, _mm256_srli_epi32::<31>(ni)));
    let n2 = _mm256_sub_epi32(ni, n1);
    let bias = _mm256_set1_epi32(127);
    let pow1 = _mm256_castsi256_ps(_mm256_slli_epi32::<23>(_mm256_add_epi32(n1, bias)));
    let pow2 = _mm256_castsi256_ps(_mm256_slli_epi32::<23>(_mm256_add_epi32(n2, bias)));
    let res = _mm256_mul_ps(_mm256_mul_ps(p, pow1), pow2);
    // The limits, then NaN (the lanes outside the limits computed garbage).
    let over = _mm256_cmp_ps::<_CMP_GT_OQ>(x, _mm256_set1_ps(EXP_MAX_ARG));
    let under = _mm256_cmp_ps::<_CMP_LT_OQ>(x, _mm256_set1_ps(EXP_MIN_ARG));
    let nan = _mm256_cmp_ps::<_CMP_UNORD_Q>(x, x);
    let res = _mm256_blendv_ps(res, _mm256_set1_ps(f32::INFINITY), over);
    let res = _mm256_blendv_ps(res, _mm256_setzero_ps(), under);
    _mm256_blendv_ps(res, x, nan)
}

/// `kernels::softmax`: m = max xᵢ, eᵢ = exp(xᵢ − m) and yᵢ ← eᵢ·f32(1/Σeᵢ),
/// the sum in f64 on the 16 partial sums of §7.2.
///
/// The maximum ignores NaN, as the scalar `v > max` does; which of +0 and
/// −0 it keeps when both are the largest value does not matter, since
/// x − (±0) and exp(±0) give the same bits for every x.
#[target_feature(enable = "avx2,fma,f16c")]
pub fn softmax(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let Some(len) = f32_len(n, &[x.len(), y.len()]) else {
        return kernels::softmax(x, y, n);
    };
    if n == 0 {
        return Ok(());
    }
    let (xs, ys) = (&x[..len], &mut y[..len]);
    // The maximum: `max_ps(v, m)` is `v > m ? v : m` lane by lane.
    let (xc8, xt8) = xs.as_chunks::<32>();
    let mut vmax = _mm256_set1_ps(f32::NEG_INFINITY);
    for c in xc8 {
        vmax = _mm256_max_ps(load(c), vmax);
    }
    let mut max = f32::NEG_INFINITY;
    for v in lanes(vmax) {
        if v > max {
            max = v;
        }
    }
    for c in xt8.as_chunks::<4>().0 {
        let v = f32::from_le_bytes(*c);
        if v > max {
            max = v;
        }
    }
    // eᵢ, stored in y, and their sum.
    let vm = _mm256_set1_ps(max);
    let mut acc = [_mm256_setzero_pd(); 4];
    let (xc, xt) = xs.as_chunks::<64>();
    let (yc, yt) = ys.as_chunks_mut::<64>();
    for (a, b) in xc.iter().zip(yc.iter_mut()) {
        let (v0, v1) = load2(a);
        let e0 = exp8(_mm256_sub_ps(v0, vm));
        let e1 = exp8(_mm256_sub_ps(v1, vm));
        store2(b, e0, e1);
        let w = widen16(e0, e1);
        for k in 0..4 {
            acc[k] = _mm256_add_pd(acc[k], w[k]);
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
    let vi = _mm256_set1_ps(inv);
    let (yc, yt) = ys.as_chunks_mut::<32>();
    for c in yc.iter_mut() {
        let v = _mm256_mul_ps(load(c), vi);
        store(c, v);
    }
    for c in yt.as_chunks_mut::<4>().0.iter_mut() {
        *c = (f32::from_le_bytes(*c) * inv).to_le_bytes();
    }
    Ok(())
}

/// `kernels::rmsnorm`: yᵢ ← (xᵢ·s)·wᵢ with s = 1/sqrt(mean + ε), the sum
/// of squares in f64 on the 16 partial sums of §7.2.
#[target_feature(enable = "avx2,fma,f16c")]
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
    let mut acc = [_mm256_setzero_pd(); 4];
    let (xc, xt) = xs.as_chunks::<64>();
    for c in xc {
        let (v0, v1) = load2(c);
        let d = widen16(v0, v1);
        for k in 0..4 {
            acc[k] = _mm256_add_pd(acc[k], _mm256_mul_pd(d[k], d[k]));
        }
    }
    let mut s = partials_f64(&acc);
    for (i, c) in xt.as_chunks::<4>().0.iter().enumerate() {
        let v = f64::from(f32::from_le_bytes(*c));
        s[i] += v * v;
    }
    let mean = (reduce16_f64(s) / n as f64) as f32;
    let scale = 1.0f32 / sqrt(mean + eps);
    let vs = _mm256_set1_ps(scale);
    let (xc, xt) = xs.as_chunks::<32>();
    let (wc, wt) = ws.as_chunks::<32>();
    let (yc, yt) = ys.as_chunks_mut::<32>();
    for ((a, b), c) in xc.iter().zip(wc).zip(yc.iter_mut()) {
        store(c, _mm256_mul_ps(_mm256_mul_ps(load(a), vs), load(b)));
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
#[target_feature(enable = "avx2,fma,f16c")]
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

/// f32 to f16 with `vcvtps2ph`, rounding to nearest even (§6.1).
#[target_feature(enable = "avx2,fma,f16c")]
fn f32_to_f16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<32>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store16(b, _mm256_cvtps_ph::<_MM_FROUND_TO_NEAREST_INT>(load(a)));
    }
    elem::convert(ElemKind::F32, st, ElemKind::F16, dt, st.len() / 4)
}

/// f16 to f32 with `vcvtph2ps` (exact).
#[target_feature(enable = "avx2,fma,f16c")]
fn f16_to_f32(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<32>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store(b, _mm256_cvtph_ps(load16(a)));
    }
    elem::convert(ElemKind::F16, st, ElemKind::F32, dt, st.len() / 2)
}

/// 8 f32 rounded to bf16 as `f32_to_bf16_bits` does: `(u + 0x7fff + lsb)
/// >> 16`, a NaN `(u >> 16) | 0x40`; packed into 8 u16.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn bf16_from8(v: __m256) -> __m128i {
    let u = _mm256_castps_si256(v);
    let high = _mm256_srli_epi32::<16>(u);
    let lsb = _mm256_and_si256(high, _mm256_set1_epi32(1));
    let bias = _mm256_add_epi32(lsb, _mm256_set1_epi32(0x7fff));
    let rounded = _mm256_srli_epi32::<16>(_mm256_add_epi32(u, bias));
    let nan = _mm256_or_si256(high, _mm256_set1_epi32(0x40));
    let is_nan = _mm256_castps_si256(_mm256_cmp_ps::<_CMP_UNORD_Q>(v, v));
    let r = _mm256_blendv_epi8(rounded, nan, is_nan);
    // Every lane is below 0x10000, so the saturation does nothing.
    _mm_packus_epi32(_mm256_castsi256_si128(r), _mm256_extracti128_si256::<1>(r))
}

/// 8 bf16 widened to f32 (a 16-bit shift, exact).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn bf16_to8(h: __m128i) -> __m256 {
    _mm256_castsi256_ps(_mm256_slli_epi32::<16>(_mm256_cvtepu16_epi32(h)))
}

/// f32 to bf16 (§6.1).
#[target_feature(enable = "avx2,fma,f16c")]
fn f32_to_bf16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<32>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store16(b, bf16_from8(load(a)));
    }
    elem::convert(ElemKind::F32, st, ElemKind::Bf16, dt, st.len() / 4)
}

/// bf16 to f32 (exact).
#[target_feature(enable = "avx2,fma,f16c")]
fn bf16_to_f32(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<32>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store(b, bf16_to8(load16(a)));
    }
    elem::convert(ElemKind::Bf16, st, ElemKind::F32, dt, st.len() / 2)
}

/// f16 to bf16 through f32 (the f16 to f32 step is exact).
#[target_feature(enable = "avx2,fma,f16c")]
fn f16_to_bf16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store16(b, bf16_from8(_mm256_cvtph_ps(load16(a))));
    }
    elem::convert(ElemKind::F16, st, ElemKind::Bf16, dt, st.len() / 2)
}

/// bf16 to f16 through f32 (the bf16 to f32 step is exact).
#[target_feature(enable = "avx2,fma,f16c")]
fn bf16_to_f16(s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<16>();
    let (dc, dt) = d.as_chunks_mut::<16>();
    for (a, b) in sc.iter().zip(dc.iter_mut()) {
        store16(
            b,
            _mm256_cvtps_ph::<_MM_FROUND_TO_NEAREST_INT>(bf16_to8(load16(a))),
        );
    }
    elem::convert(ElemKind::Bf16, st, ElemKind::F16, dt, st.len() / 2)
}

/// `I8`, `U8` or `I32` to f32 (exact, `I32` beyond 2²⁴ to nearest even).
#[target_feature(enable = "avx2,fma,f16c")]
fn int_to_f32(from: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (dc, dt) = d.as_chunks_mut::<32>();
    let st = match from {
        ElemKind::I32 => {
            let (sc, st) = s.as_chunks::<32>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store(b, _mm256_cvtepi32_ps(load_i(a)));
            }
            st
        }
        ElemKind::I8 => {
            let (sc, st) = s.as_chunks::<8>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store(b, _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(load8(a))));
            }
            st
        }
        _ => {
            let (sc, st) = s.as_chunks::<8>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store(b, _mm256_cvtepi32_ps(_mm256_cvtepu8_epi32(load8(a))));
            }
            st
        }
    };
    elem::convert(from, st, ElemKind::F32, dt, st.len() / from.unit_bytes())
}

/// Rust's `as` from f32 to an integer in `[lo, hi]` (`lo`, `hi` integers
/// inside the i32 range): NaN to 0, then clamped, then truncated toward
/// zero (truncating the clamped value equals clamping the truncated one).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn clamp_trunc(v: __m256, lo: f32, hi: f32) -> __m256i {
    let nan = _mm256_cmp_ps::<_CMP_UNORD_Q>(v, v);
    let v = _mm256_andnot_ps(nan, v);
    let v = _mm256_min_ps(_mm256_max_ps(v, _mm256_set1_ps(lo)), _mm256_set1_ps(hi));
    _mm256_cvttps_epi32(v)
}

/// Rust's `as i32` from f32 on 8 lanes: toward zero, saturating, NaN to 0.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn to_i32(v: __m256) -> __m256i {
    let nan = _mm256_cmp_ps::<_CMP_UNORD_Q>(v, v);
    let v = _mm256_andnot_ps(nan, v);
    // `cvttps` gives i32::MIN for everything out of range: right below,
    // wrong above.
    let r = _mm256_cvttps_epi32(v);
    let big = _mm256_cmp_ps::<_CMP_GE_OQ>(v, _mm256_set1_ps(2_147_483_648.0));
    _mm256_blendv_epi8(r, _mm256_set1_epi32(i32::MAX), _mm256_castps_si256(big))
}

/// 8 i32 lanes in the i8 range, packed into the low 8 bytes.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn pack_i8(r: __m256i) -> __m128i {
    let p = _mm_packs_epi32(_mm256_castsi256_si128(r), _mm256_extracti128_si256::<1>(r));
    _mm_packs_epi16(p, p)
}

/// 8 i32 lanes in the u8 range, packed into the low 8 bytes.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn pack_u8(r: __m256i) -> __m128i {
    let p = _mm_packus_epi32(_mm256_castsi256_si128(r), _mm256_extracti128_si256::<1>(r));
    _mm_packus_epi16(p, p)
}

/// f32 to `I8`, `U8` or `I32`: toward zero, saturating, NaN to 0 (Rust's
/// `as`, §6.2).
#[target_feature(enable = "avx2,fma,f16c")]
fn f32_to_int(to: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let (sc, st) = s.as_chunks::<32>();
    let dt = match to {
        ElemKind::I32 => {
            let (dc, dt) = d.as_chunks_mut::<32>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store_i(b, to_i32(load(a)));
            }
            dt
        }
        ElemKind::I8 => {
            let (dc, dt) = d.as_chunks_mut::<8>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store8(b, pack_i8(clamp_trunc(load(a), -128.0, 127.0)));
            }
            dt
        }
        _ => {
            let (dc, dt) = d.as_chunks_mut::<8>();
            for (a, b) in sc.iter().zip(dc.iter_mut()) {
                store8(b, pack_u8(clamp_trunc(load(a), 0.0, 255.0)));
            }
            dt
        }
    };
    elem::convert(ElemKind::F32, st, to, dt, st.len() / 4)
}

/// Whether one of the 32 values is a NaN.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn has_nan(v: &[__m256; 4]) -> bool {
    let a = _mm256_or_ps(
        _mm256_cmp_ps::<_CMP_UNORD_Q>(v[0], v[0]),
        _mm256_cmp_ps::<_CMP_UNORD_Q>(v[1], v[1]),
    );
    let b = _mm256_or_ps(
        _mm256_cmp_ps::<_CMP_UNORD_Q>(v[2], v[2]),
        _mm256_cmp_ps::<_CMP_UNORD_Q>(v[3], v[3]),
    );
    _mm256_movemask_ps(_mm256_or_ps(a, b)) != 0
}

/// The absolute values of 32 values.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn abs4(v: &[__m256; 4]) -> [__m256; 4] {
    let sign = _mm256_set1_ps(-0.0);
    [
        _mm256_andnot_ps(sign, v[0]),
        _mm256_andnot_ps(sign, v[1]),
        _mm256_andnot_ps(sign, v[2]),
        _mm256_andnot_ps(sign, v[3]),
    ]
}

/// The largest of 32 values without NaN that are all ≥ +0 (the maximum is
/// unique, so the order does not matter).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn max32(a: &[__m256; 4]) -> f32 {
    let m = _mm256_max_ps(_mm256_max_ps(a[0], a[1]), _mm256_max_ps(a[2], a[3]));
    let mut max = 0.0f32;
    for v in lanes(m) {
        if v > max {
            max = v;
        }
    }
    max
}

/// C's `roundf` on 8 lanes as `quant::round_half_away` computes it: t =
/// trunc(v), then t ± 1 when |v − t| ≥ 0.5 (`v − t` is exact). For |v| ≥
/// 2²³, infinities and NaN the result is `v` (as a value; a zero may differ
/// in sign, which the conversion to an integer that follows removes).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn round_half_away8(v: __m256) -> __m256 {
    let t = _mm256_round_ps::<{ _MM_FROUND_TO_ZERO | _MM_FROUND_NO_EXC }>(v);
    let diff = _mm256_sub_ps(v, t);
    let one = _mm256_set1_ps(1.0);
    let up = _mm256_cmp_ps::<_CMP_GE_OQ>(diff, _mm256_set1_ps(0.5));
    let down = _mm256_cmp_ps::<_CMP_LE_OQ>(diff, _mm256_set1_ps(-0.5));
    let r = _mm256_blendv_ps(t, _mm256_add_ps(t, one), up);
    _mm256_blendv_ps(r, _mm256_sub_ps(t, one), down)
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
#[target_feature(enable = "avx2,fma,f16c")]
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
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn q8_0_block(b: &[u8; 128], out: &mut [u8; 34]) {
    let v = load4(b);
    if has_nan(&v) {
        *out = quant::quantize_block_q8_0(&floats(b));
        return;
    }
    let amax = max32(&abs4(&v));
    let d = amax / 127.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    let vid = _mm256_set1_ps(id);
    let q0 = clamp_trunc(round_half_away8(_mm256_mul_ps(v[0], vid)), -128.0, 127.0);
    let q1 = clamp_trunc(round_half_away8(_mm256_mul_ps(v[1], vid)), -128.0, 127.0);
    let q2 = clamp_trunc(round_half_away8(_mm256_mul_ps(v[2], vid)), -128.0, 127.0);
    let q3 = clamp_trunc(round_half_away8(_mm256_mul_ps(v[3], vid)), -128.0, 127.0);
    // The packs work within 128-bit lanes: the dwords come out as q0[0..4],
    // q1[0..4], q2[0..4], q3[0..4], q0[4..8], ...; the permutation puts them
    // in order.
    let p = _mm256_packs_epi16(_mm256_packs_epi32(q0, q1), _mm256_packs_epi32(q2, q3));
    let p = _mm256_permutevar8x32_epi32(p, _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7));
    if let Some(qs) = out.last_chunk_mut::<32>() {
        store_i(qs, p);
    }
}

/// `quant::quantize_block_q4_0` on a block of 32 f32 (§6.3). A block with a
/// NaN goes to the scalar function.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn q4_0_block(b: &[u8; 128], out: &mut [u8; 18]) {
    let v = load4(b);
    if has_nan(&v) {
        *out = quant::quantize_block_q4_0(&floats(b));
        return;
    }
    // The element of the largest magnitude, the first one on a tie; +0 when
    // every element is a zero (the scalar loop never updates then).
    let a = abs4(&v);
    let amax = max32(&a);
    let max = if amax == 0.0 {
        0.0
    } else {
        let t = _mm256_set1_ps(amax);
        let mut mask = 0u32;
        for (k, ak) in a.iter().enumerate() {
            let m = _mm256_movemask_ps(_mm256_cmp_ps::<_CMP_EQ_OQ>(*ak, t)) as u32;
            mask |= m << (8 * k);
        }
        if mask == 0 {
            *out = quant::quantize_block_q4_0(&floats(b));
            return;
        }
        ld_f32(b, mask.trailing_zeros() as usize)
    };
    let d = max / -8.0;
    let id = if d != 0.0 { 1.0 / d } else { 0.0 };
    let [lo, hi] = f32_to_f16_bits(d).to_le_bytes();
    out[0] = lo;
    out[1] = hi;
    let vid = _mm256_set1_ps(id);
    let half = _mm256_set1_ps(8.5);
    let fifteen = _mm256_set1_epi32(15);
    // min(15, (v·id + 8.5) as i8), as i32 lanes.
    let x0 = _mm256_min_epi32(
        clamp_trunc(_mm256_add_ps(_mm256_mul_ps(v[0], vid), half), -128.0, 127.0),
        fifteen,
    );
    let x1 = _mm256_min_epi32(
        clamp_trunc(_mm256_add_ps(_mm256_mul_ps(v[1], vid), half), -128.0, 127.0),
        fifteen,
    );
    let x2 = _mm256_min_epi32(
        clamp_trunc(_mm256_add_ps(_mm256_mul_ps(v[2], vid), half), -128.0, 127.0),
        fifteen,
    );
    let x3 = _mm256_min_epi32(
        clamp_trunc(_mm256_add_ps(_mm256_mul_ps(v[3], vid), half), -128.0, 127.0),
        fifteen,
    );
    // Byte j = low 8 bits of (element j) | (element j + 16) << 4, as the
    // scalar u8 arithmetic.
    let ff = _mm256_set1_epi32(0xff);
    let b0 = _mm256_or_si256(
        _mm256_and_si256(x0, ff),
        _mm256_and_si256(_mm256_slli_epi32::<4>(x2), ff),
    );
    let b1 = _mm256_or_si256(
        _mm256_and_si256(x1, ff),
        _mm256_and_si256(_mm256_slli_epi32::<4>(x3), ff),
    );
    let w = _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_packus_epi32(b0, b1));
    let p = _mm_packus_epi16(_mm256_castsi256_si128(w), _mm256_extracti128_si256::<1>(w));
    if let Some(qs) = out.last_chunk_mut::<16>() {
        store16(qs, p);
    }
}

/// `Q4_0` or `Q8_0` to F32 (`n` a multiple of 32): `(q − 8)·d` or `q·d`.
#[target_feature(enable = "avx2,fma,f16c")]
fn dequantize(from: ElemKind, s: &[u8], d: &mut [u8]) -> Result<(), KernelError> {
    let out = d.as_chunks_mut::<128>().0;
    if from == ElemKind::Q8_0 {
        for (b, o) in s.as_chunks::<34>().0.iter().zip(out.iter_mut()) {
            let dv = _mm256_set1_ps(f16_bits_to_f32(u16::from_le_bytes([b[0], b[1]])));
            for k in 0..4 {
                let q = _mm256_cvtepi8_epi32(load8_at(b, 2 + 8 * k));
                store_at(o, 32 * k, _mm256_mul_ps(_mm256_cvtepi32_ps(q), dv));
            }
        }
    } else {
        let low = _mm256_set1_epi32(0x0f);
        let eight = _mm256_set1_epi32(8);
        for (b, o) in s.as_chunks::<18>().0.iter().zip(out.iter_mut()) {
            let dv = _mm256_set1_ps(f16_bits_to_f32(u16::from_le_bytes([b[0], b[1]])));
            for k in 0..2 {
                let w = _mm256_cvtepu8_epi32(load8_at(b, 2 + 8 * k));
                let lo = _mm256_sub_epi32(_mm256_and_si256(w, low), eight);
                let hi = _mm256_sub_epi32(_mm256_srli_epi32::<4>(w), eight);
                store_at(o, 32 * k, _mm256_mul_ps(_mm256_cvtepi32_ps(lo), dv));
                store_at(o, 64 + 32 * k, _mm256_mul_ps(_mm256_cvtepi32_ps(hi), dv));
            }
        }
    }
    Ok(())
}

// ---- dot products and gemv (fused multiply-add, §7.3) -------------------------

/// The 32 bytes of `b` from byte `off` (zeros if outside, which the callers
/// rule out).
fn bytes32(b: &[u8], off: usize) -> &[u8; 32] {
    b.get(off..)
        .and_then(|s| s.first_chunk::<32>())
        .unwrap_or(&[0; 32])
}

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

/// The 16 partial sums of two vectors (partial sums 0-7 and 8-15).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn partials_f32(a0: __m256, a1: __m256) -> [f32; 16] {
    let mut s = [0.0f32; 16];
    let (lo, hi) = s.split_at_mut(8);
    // SAFETY: each half holds 8 writable f32.
    unsafe {
        _mm256_storeu_ps(lo.as_mut_ptr(), a0);
        _mm256_storeu_ps(hi.as_mut_ptr(), a1);
    }
    s
}

/// The sum of the 8 lanes of `v` (three additions).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn hsum(v: __m256) -> f32 {
    let s4 = _mm_add_ps(_mm256_castps256_ps128(v), _mm256_extractf128_ps::<1>(v));
    let s2 = _mm_add_ps(s4, _mm_movehl_ps(s4, s4));
    let s1 = _mm_add_ss(s2, _mm_shuffle_ps::<0b01>(s2, s2));
    _mm_cvtss_f32(s1)
}

/// Σ xᵢyᵢ of two equally long f32 byte strings on the 16 partial sums of
/// §7.2: element i goes to partial sum i mod 16 by fused multiply-add (two
/// vectors of 8 lanes); the ragged end is added with a separate
/// multiplication and addition; the partial sums are combined as §7.2 says.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn dot_f32_bytes(xs: &[u8], ys: &[u8]) -> f32 {
    let mut a0 = _mm256_setzero_ps();
    let mut a1 = _mm256_setzero_ps();
    let (xc, xt) = xs.as_chunks::<64>();
    let (yc, yt) = ys.as_chunks::<64>();
    for (a, b) in xc.iter().zip(yc) {
        let (x0, x1) = load2(a);
        let (y0, y1) = load2(b);
        a0 = _mm256_fmadd_ps(x0, y0, a0);
        a1 = _mm256_fmadd_ps(x1, y1, a1);
    }
    let mut s = partials_f32(a0, a1);
    let tail = xt.as_chunks::<4>().0.iter().zip(yt.as_chunks::<4>().0);
    for (i, (a, b)) in tail.enumerate() {
        s[i] += f32::from_le_bytes(*a) * f32::from_le_bytes(*b);
    }
    kernels::reduce16_f32(s)
}

/// The scale of a quantized block (its first two bytes, an f16).
fn block_scale(b: &[u8]) -> f32 {
    match b.first_chunk::<2>() {
        Some(c) => f16_bits_to_f32(u16::from_le_bytes(*c)),
        None => 0.0,
    }
}

/// The 32 quantized values of a `Q8_0` block as two halves of 16 bytes.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn q8_halves(b: &[u8; 34]) -> (__m128i, __m128i) {
    // SAFETY: bytes 2..18 and 18..34 lie in the block; the loads need no
    // alignment.
    unsafe {
        let p = b.as_ptr();
        (
            _mm_loadu_si128(p.add(2).cast()),
            _mm_loadu_si128(p.add(18).cast()),
        )
    }
}

/// The integer sums of a `Q8_0` block times a `Q8_0` block, in 8 i32 lanes
/// (their total is the block's sum S_b). Every value is widened to i16
/// before `vpmaddwd`, so every byte, −128 included, gives the exact sum
/// (§7.5): a product is at most 16384 in magnitude, a lane at most 65536.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn block_q8_q8(x: &[u8; 34], y: &[u8; 34]) -> __m256i {
    let (x0, x1) = q8_halves(x);
    let (y0, y1) = q8_halves(y);
    let p0 = _mm256_madd_epi16(_mm256_cvtepi8_epi16(x0), _mm256_cvtepi8_epi16(y0));
    let p1 = _mm256_madd_epi16(_mm256_cvtepi8_epi16(x1), _mm256_cvtepi8_epi16(y1));
    _mm256_add_epi32(p0, p1)
}

/// The integer sums of a `Q4_0` block times a `Q8_0` block, in 8 i32 lanes:
/// element j (< 16) is the low nibble of byte j minus 8 and pairs with
/// y[j], element j + 16 the high nibble minus 8 with y[j + 16].
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn block_q4_q8(x: &[u8; 18], y: &[u8; 34]) -> __m256i {
    // SAFETY: bytes 2..18 lie in the block; the load needs no alignment.
    let q = unsafe { _mm_loadu_si128(x.as_ptr().add(2).cast()) };
    let low = _mm_set1_epi8(0x0f);
    let eight = _mm_set1_epi8(8);
    let lo = _mm_sub_epi8(_mm_and_si128(q, low), eight);
    let hi = _mm_sub_epi8(_mm_and_si128(_mm_srli_epi16::<4>(q), low), eight);
    let (y0, y1) = q8_halves(y);
    let p0 = _mm256_madd_epi16(_mm256_cvtepi8_epi16(lo), _mm256_cvtepi8_epi16(y0));
    let p1 = _mm256_madd_epi16(_mm256_cvtepi8_epi16(hi), _mm256_cvtepi8_epi16(y1));
    _mm256_add_epi32(p0, p1)
}

/// The dot product of whole blocks (§7.5): `xs` holds blocks of `kx`
/// (`Q4_0` or `Q8_0`), `ys` as many `Q8_0` blocks. For each block the 8
/// lanes of exact integer sums are converted to f32 (exactly: at most
/// 65536) and added, times dx·dy (exact in f32: two f16 values), to an
/// 8-lane accumulator by fused multiply-add; the lanes are summed at the
/// end. Each product goes through at most nb + 3 roundings (§7.3).
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn dot_quant_bytes(kx: ElemKind, xs: &[u8], ys: &[u8]) -> f32 {
    let mut acc = _mm256_setzero_ps();
    let yb = ys.as_chunks::<34>().0;
    if kx == ElemKind::Q4_0 {
        for (x, y) in xs.as_chunks::<18>().0.iter().zip(yb) {
            let d = _mm256_set1_ps(block_scale(x) * block_scale(y));
            let s = _mm256_cvtepi32_ps(block_q4_q8(x, y));
            acc = _mm256_fmadd_ps(s, d, acc);
        }
    } else {
        for (x, y) in xs.as_chunks::<34>().0.iter().zip(yb) {
            let d = _mm256_set1_ps(block_scale(x) * block_scale(y));
            let s = _mm256_cvtepi32_ps(block_q8_q8(x, y));
            acc = _mm256_fmadd_ps(s, d, acc);
        }
    }
    hsum(acc)
}

/// `kernels::dot`: `F32`·`F32` on the 16 partial sums of §7.2, or the
/// quantized dot of `Q4_0`/`Q8_0` weights and `Q8_0` values (§7.5), both
/// with fused multiply-add (within the bounds of §7.3).
#[target_feature(enable = "avx2,fma,f16c")]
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
#[target_feature(enable = "avx2,fma,f16c")]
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

/// The transposed `F32` gemv: y_j = α·Σᵢ a[i·lda + j]·xᵢ + β·y_j, eight
/// columns at a time, row i in partial sum i mod 16 (16 vectors of 8
/// columns), by fused multiply-add for whole groups of 16 rows and with a
/// separate multiplication and addition for the rows after them. The last
/// columns (fewer than 8) take the scalar order. The arguments are checked
/// (`gemv_ok`).
#[target_feature(enable = "avx2,fma,f16c")]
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
    while j + 8 <= cols {
        let mut acc = [_mm256_setzero_ps(); 16];
        let mut i = 0;
        while i < full {
            for (p, slot) in acc.iter_mut().enumerate() {
                let xi = _mm256_set1_ps(ld_f32(x, i + p));
                let av = load(bytes32(a, 4 * ((i + p) * lda + j)));
                *slot = _mm256_fmadd_ps(av, xi, *slot);
            }
            i += 16;
        }
        for (p, i) in (full..rows).enumerate() {
            let xi = _mm256_set1_ps(ld_f32(x, i));
            let av = load(bytes32(a, 4 * (i * lda + j)));
            acc[p] = _mm256_add_ps(acc[p], _mm256_mul_ps(av, xi));
        }
        for k in 0..8 {
            acc[k] = _mm256_add_ps(acc[k], acc[k + 8]);
        }
        for k in 0..4 {
            acc[k] = _mm256_add_ps(acc[k], acc[k + 4]);
        }
        for k in 0..2 {
            acc[k] = _mm256_add_ps(acc[k], acc[k + 2]);
        }
        let s = _mm256_add_ps(acc[0], acc[1]);
        for (l, sv) in lanes(s).into_iter().enumerate() {
            let v = scaled_sum(alpha, sv, beta, ld_f32(y, j + l));
            st_f32(y, j + l, v);
        }
        j += 8;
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

/// Rows of the micro-kernel.
pub const MR: usize = 6;
/// Columns of the micro-kernel (two vectors of 8).
pub const NR: usize = 16;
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

/// The 6x16 micro-kernel: the sums over one block of `k` of a strip of A
/// (`ap`, `MR` values per step) and a strip of B (`bp`, `NR` values per
/// step), each from 0 in the order of `k`, one fused multiply-add per step
/// (§7.4). Twelve accumulators, two loads of B and one broadcast of A fill
/// the 16 vector registers. Row r is in vectors 2r and 2r + 1.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn micro_6x16(ap: &[f32], bp: &[f32]) -> [__m256; 2 * MR] {
    let mut c = [_mm256_setzero_ps(); 2 * MR];
    for (a, b) in ap.as_chunks::<MR>().0.iter().zip(bp.as_chunks::<NR>().0) {
        // SAFETY: `b` holds 16 readable f32; the loads need no alignment.
        let (b0, b1) = unsafe {
            (
                _mm256_loadu_ps(b.as_ptr()),
                _mm256_loadu_ps(b.as_ptr().add(8)),
            )
        };
        for r in 0..MR {
            let ar = _mm256_set1_ps(a[r]);
            c[2 * r] = _mm256_fmadd_ps(ar, b0, c[2 * r]);
            c[2 * r + 1] = _mm256_fmadd_ps(ar, b1, c[2 * r + 1]);
        }
    }
    c
}

/// Adds the sums of a tile to C (`rows x cols` from row `i0`, column `j0`):
/// on the first block of `k`, c ← α·s + β·c (α·s without reading C when β
/// is 0); on later blocks, c ← c + α·s (§7.4). A tile on the edge writes
/// only its part inside C.
#[inline]
#[target_feature(enable = "avx2,fma,f16c")]
fn update(
    c: &mut [u8],
    ldc: usize,
    i0: usize,
    j0: usize,
    rows: usize,
    cols: usize,
    tile: &[__m256; 2 * MR],
    first: bool,
    alpha: f32,
    beta: f32,
) {
    let va = _mm256_set1_ps(alpha);
    let vb = _mm256_set1_ps(beta);
    for r in 0..rows {
        let at = (i0 + r) * ldc + j0;
        if cols == NR {
            for h in 0..2 {
                let off = 4 * at + 32 * h;
                let s = tile[2 * r + h];
                let v = if first && beta == 0.0 {
                    _mm256_mul_ps(va, s)
                } else if first {
                    let old = load(bytes32(c, off));
                    _mm256_add_ps(_mm256_mul_ps(va, s), _mm256_mul_ps(vb, old))
                } else {
                    let old = load(bytes32(c, off));
                    _mm256_add_ps(old, _mm256_mul_ps(va, s))
                };
                store_at(c, off, v);
            }
        } else {
            let (lo, hi) = (lanes(tile[2 * r]), lanes(tile[2 * r + 1]));
            for col in 0..cols {
                let s = if col < 8 { lo[col] } else { hi[col - 8] };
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
/// `MR` rows (zeros past the edges) and the 6x16 micro-kernel computes each
/// tile of C. Element (i, j) is the definition of §7.4 with the sum of each
/// block of `k` done by fused multiply-add.
#[target_feature(enable = "avx2,fma,f16c")]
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
                        let tile = micro_6x16(as_, bs);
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
