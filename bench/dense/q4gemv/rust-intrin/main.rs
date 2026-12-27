// bench/dense/q4gemv with the AVX2 and FMA intrinsics of `std::arch`
// (19-dense-simd.md §10.2, recorded only): the activations are quantized
// as in rust/main.rs, and the dot product of each row has the shape of
// GGML's AVX2 `ggml_vec_dot_q4_0_q8_0` (nibbles to bytes, `vpsignb` and
// `vpmaddubsw`, `vpmaddwd`, a fused multiply-add per block). Without AVX2
// and FMA it says so and exits 0.
#[path = "../../common/common.rs"]
mod common;

use common::{
    act, check_mode, checksum, f16_to_f32, input, measure, quantize_q4_0, quantize_q8_0, BlockQ4,
    BlockQ8,
};
use std::arch::x86_64::*;
use std::hint::black_box;

fn weights(rows: usize, cols: usize) -> Vec<BlockQ4> {
    let f = input(rows * cols, 2);
    let mut w = vec![BlockQ4 { d: 0, qs: [0; 16] }; rows * cols / 32];
    quantize_q4_0(&f, &mut w);
    w
}

/// GGML's `mul_sum_i8_pairs_float`: the products of the signed bytes summed
/// in pairs into 8 i32 lanes, as floats.
#[target_feature(enable = "avx2,fma")]
unsafe fn mul_sum_i8_pairs_float(x: __m256i, y: __m256i) -> __m256 {
    let ax = _mm256_sign_epi8(x, x);
    let sy = _mm256_sign_epi8(y, x);
    let dot = _mm256_maddubs_epi16(ax, sy);
    let summed = _mm256_madd_epi16(_mm256_set1_epi16(1), dot);
    _mm256_cvtepi32_ps(summed)
}

/// GGML's `hsum_float_8`.
#[target_feature(enable = "avx2,fma")]
unsafe fn hsum_float_8(x: __m256) -> f32 {
    let mut res = _mm256_extractf128_ps::<1>(x);
    res = _mm_add_ps(res, _mm256_castps256_ps128(x));
    res = _mm_add_ps(res, _mm_movehl_ps(res, res));
    res = _mm_add_ss(res, _mm_movehdup_ps(res));
    _mm_cvtss_f32(res)
}

#[target_feature(enable = "avx2,fma")]
unsafe fn dot_q4_0_q8_0(x: &[BlockQ4], y: &[BlockQ8]) -> f32 {
    let mut acc = _mm256_setzero_ps();
    let low_mask = _mm256_set1_epi8(0x0f);
    let off = _mm256_set1_epi8(8);
    for (xb, yb) in x.iter().zip(y) {
        let d = _mm256_set1_ps(f16_to_f32(xb.d) * f16_to_f32(yb.d));
        // bytes_from_nibbles_32: the low nibbles in the low half, the high
        // nibbles in the high half.
        let tmp = _mm_loadu_si128(xb.qs.as_ptr() as *const __m128i);
        let bytes = _mm256_set_m128i(_mm_srli_epi16::<4>(tmp), tmp);
        let qx = _mm256_sub_epi8(_mm256_and_si256(low_mask, bytes), off);
        let qy = _mm256_loadu_si256(yb.qs.as_ptr() as *const __m256i);
        let q = mul_sum_i8_pairs_float(qx, qy);
        acc = _mm256_fmadd_ps(d, q, acc);
    }
    hsum_float_8(acc)
}

fn gemv(w: &[BlockQ4], cols: usize, x: &[f32], y: &mut [f32]) {
    let nb = cols / 32;
    let mut xq = vec![BlockQ8 { d: 0, qs: [0; 32] }; nb];
    quantize_q8_0(x, &mut xq);
    for (r, yr) in y.iter_mut().enumerate() {
        // SAFETY: main checked that the CPU has AVX2 and FMA.
        *yr = unsafe { dot_q4_0_q8_0(&w[r * nb..(r + 1) * nb], &xq) };
    }
}

fn run(w: &[BlockQ4], rows: usize, cols: usize, x: &[f32], calls: u64) -> Vec<f32> {
    let mut y = vec![0.0f32; rows];
    for _ in 0..calls {
        gemv(black_box(w), cols, black_box(x), &mut y);
        black_box(&mut y);
    }
    y
}

fn main() {
    if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")) {
        println!("rust-intrin: this CPU has no AVX2 and FMA");
        return;
    }
    let sizes: &[(usize, usize)] = if check_mode() {
        &[(2, 32), (7, 96)]
    } else {
        &[(4096, 4096), (11008, 4096)]
    };
    for &(rows, cols) in sizes {
        let w = weights(rows, cols);
        let x: Vec<f32> = (0..cols).map(|i| act(i, 4)).collect();
        if check_mode() {
            println!("q4gemv {}x{} sum={}", rows, cols, checksum(&run(&w, rows, cols, &x, 1), 4096.0));
        } else {
            let size = format!("{}x{}", rows, cols);
            let flops = 2 * (rows * cols) as u64;
            measure("q4gemv", &size, flops, "intrin", 1, |c| run(&w, rows, cols, &x, c), |y: &Vec<f32>| {
                checksum(y, 4096.0)
            });
        }
    }
}
