//! The crate's own `exp` (19-dense-simd.md §7.6).
//!
//! The softmax needs an exponential that gives the same bits on every
//! target and operating system, so it cannot call a libm. This is the
//! `expf` of the Cephes library: a two-step Cody-Waite range reduction, a
//! degree-6 polynomial and a multiplication by a power of two. It uses no
//! fused multiply-add, so a SIMD version that performs the same operations
//! in the same order gives the same bits. The error is at most one ulp.

use core::f32::consts::LOG2_E;

/// The upper limit: above it the result is +infinity (88.72283935546875, the
/// f32 just above ln(f32::MAX)).
const MAX_ARG: f32 = 88.72284;
/// The lower limit: below it the result is 0 (about -150 ln 2).
const MIN_ARG: f32 = -103.972_084;
/// ln 2 split in two parts, the first with few enough bits that `n * C1` is
/// exact for every `n` that occurs.
const C1: f32 = 0.693_359_375;
const C2: f32 = -2.121_944_4e-4;
/// The coefficients of the polynomial of exp(r) = 1 + r + r^2 * P(r).
const P0: f32 = 1.987_569_1e-4;
const P1: f32 = 1.398_199_9e-3;
const P2: f32 = 8.333_452e-3;
const P3: f32 = 4.166_579_6e-2;
const P4: f32 = 1.666_666_6e-1;
const P5: f32 = 0.5;

/// 2^k as an f32 for k in -126..=127.
fn pow2(k: i32) -> f32 {
    f32::from_bits(((k + 127) as u32) << 23)
}

/// The largest integer not above `v`, for |v| below 2^31.
fn floor_small(v: f32) -> f32 {
    let t = (v as i32) as f32;
    if t > v { t - 1.0 } else { t }
}

/// e^x in f32, the same on every target (§7.6).
///
/// Above 88.72283935546875 the result is +infinity and below -103.972084 it
/// is 0; NaN gives NaN; a result in the subnormal range is rounded once (the
/// power of two is applied in two steps). The error is at most one ulp.
pub fn exp_f32(x: f32) -> f32 {
    if x.is_nan() {
        return x;
    }
    if x > MAX_ARG {
        return f32::INFINITY;
    }
    if x < MIN_ARG {
        return 0.0;
    }
    // x = n ln 2 + r with |r| <= ln 2 / 2.
    let n = floor_small(LOG2_E * x + 0.5);
    let r = x - n * C1;
    let r = r - n * C2;
    let z = r * r;
    let mut p = P0;
    p = p * r + P1;
    p = p * r + P2;
    p = p * r + P3;
    p = p * r + P4;
    p = p * r + P5;
    let p = p * z + r + 1.0;
    // 2^n does not fit an f32 for n = 128 or n < -126: apply it in halves.
    let n = n as i32;
    let n1 = n / 2;
    p * pow2(n1) * pow2(n - n1)
}
