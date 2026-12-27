// bench/dense/softmax in plain Rust (19-dense-simd.md §10): the algorithm
// of `Std.Dense.softmaxAtOrFail` (§7.1): m = max x, e = exp(x - m) with the
// kernel's own exp (Cephes' expf, §7.6, copied below), the sum of the e in
// f64 with the 16 partial sums of §7.2, and y = e * f32(1 / sum). The
// results are the same bits as the kernel's. `main check` prints the
// checksums (to 3 digits) of small sizes; any other argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, checksum, input, measure, reduce16_f64};
use std::hint::black_box;

const MAX_ARG: f32 = 88.72284;
const MIN_ARG: f32 = -103.972_084;
const C1: f32 = 0.693_359_4;
const C2: f32 = -2.121_944_4e-4;
const P0: f32 = 1.987_569_1e-4;
const P1: f32 = 1.398_199_9e-3;
const P2: f32 = 8.333_452e-3;
const P3: f32 = 4.166_579_6e-2;
const P4: f32 = 1.666_666_6e-1;
const P5: f32 = 0.5;

fn pow2(k: i32) -> f32 {
    f32::from_bits(((k + 127) as u32) << 23)
}

fn floor_small(v: f32) -> f32 {
    let t = (v as i32) as f32;
    if t > v {
        t - 1.0
    } else {
        t
    }
}

/// `cirka_kernels::math::exp_f32`.
fn exp_f32(x: f32) -> f32 {
    if x.is_nan() {
        return x;
    }
    if x > MAX_ARG {
        return f32::INFINITY;
    }
    if x < MIN_ARG {
        return 0.0;
    }
    let n = floor_small(std::f32::consts::LOG2_E * x + 0.5);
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
    let n = n as i32;
    let n1 = n / 2;
    p * pow2(n1) * pow2(n - n1)
}

fn softmax(x: &[f32], y: &mut [f32]) {
    let mut max = f32::NEG_INFINITY;
    for &v in x {
        if v > max {
            max = v;
        }
    }
    let mut s = [0.0f64; 16];
    for (i, (&xi, yi)) in x.iter().zip(y.iter_mut()).enumerate() {
        let e = exp_f32(xi - max);
        *yi = e;
        s[i & 15] += f64::from(e);
    }
    let inv = (1.0 / reduce16_f64(s)) as f32;
    for yi in y.iter_mut() {
        *yi *= inv;
    }
}

fn run(x: &[f32], n: usize, calls: u64) -> Vec<f32> {
    let mut y = vec![0.0f32; n];
    for _ in 0..calls {
        softmax(black_box(x), &mut y);
        black_box(&mut y);
    }
    y
}

fn main() {
    if check_mode() {
        for &n in &[20usize, 100] {
            println!("softmax n={} sum={}", n, checksum(&run(&input(n, 0), n, 1), 1000.0));
        }
        return;
    }
    for &n in &[256usize, 4096, 32000] {
        let x = input(n, 0);
        let size = n.to_string();
        measure("softmax", &size, 0, "plain", 1, |c| run(&x, n, c), |y: &Vec<f32>| {
            checksum(y, 1000.0)
        });
    }
}
