// bench/dense/dot with the AVX2 and FMA intrinsics of `std::arch`
// (19-dense-simd.md §10.2, recorded only): two accumulators of 8 lanes
// (the 16 partial sums of §7.2) updated by fused multiply-adds, the shape
// of GGML's AVX2 code. Without AVX2 and FMA it says so and exits 0.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, input, measure, reduce16_f32, rnd};
use std::arch::x86_64::*;
use std::hint::black_box;

#[target_feature(enable = "avx2,fma")]
unsafe fn dot(x: &[f32], y: &[f32]) -> f32 {
    let n = x.len().min(y.len());
    let full = n / 16 * 16;
    let mut a0 = _mm256_setzero_ps();
    let mut a1 = _mm256_setzero_ps();
    let (px, py) = (x.as_ptr(), y.as_ptr());
    let mut i = 0;
    while i < full {
        a0 = _mm256_fmadd_ps(_mm256_loadu_ps(px.add(i)), _mm256_loadu_ps(py.add(i)), a0);
        a1 = _mm256_fmadd_ps(
            _mm256_loadu_ps(px.add(i + 8)),
            _mm256_loadu_ps(py.add(i + 8)),
            a1,
        );
        i += 16;
    }
    let mut s = [0.0f32; 16];
    _mm256_storeu_ps(s.as_mut_ptr(), a0);
    _mm256_storeu_ps(s.as_mut_ptr().add(8), a1);
    for i in full..n {
        s[i & 15] += x[i] * y[i];
    }
    reduce16_f32(s)
}

fn run(x: &[f32], y: &[f32], calls: u64) -> (f64, u64) {
    let mut acc = 0.0f64;
    for _ in 0..calls {
        // SAFETY: main checked that the CPU has AVX2 and FMA.
        acc += f64::from(unsafe { dot(black_box(x), black_box(y)) });
    }
    (acc, calls)
}

fn main() {
    if !(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")) {
        println!("rust-intrin: this CPU has no AVX2 and FMA");
        return;
    }
    if check_mode() {
        for &n in &[16usize, 35, 100] {
            let (x, y) = (input(n, 1), input(n, 3));
            // SAFETY: AVX2 and FMA are there (checked above).
            let d = unsafe { dot(&x, &y) };
            println!("dot n={} sum={}", n, rnd(f64::from(d) * 16.0));
        }
        return;
    }
    for &n in &[16usize, 64, 256, 4096, 1048576] {
        let (x, y) = (input(n, 1), input(n, 3));
        let size = n.to_string();
        measure("dot", &size, 2 * n as u64, "intrin", 1, |c| run(&x, &y, c), |o: &(f64, u64)| {
            rnd(o.0 / o.1 as f64 * 16.0)
        });
    }
}
