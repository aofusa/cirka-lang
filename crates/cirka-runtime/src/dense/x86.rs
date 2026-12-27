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
