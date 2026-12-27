// bench/dense/rmsnorm in plain Rust (19-dense-simd.md §10): the algorithm
// of `Std.Dense.rmsnormAtOrFail` (§7.1): the sum of the squares in f64 with
// the 16 partial sums of §7.2, mean = f32(sum / n), s = 1 / sqrtf(mean +
// eps) and y = (x s) w. The results are the same bits as the kernel's.
// `main check` prints the checksums (to 3 digits) of small sizes; any other
// argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, checksum, input, measure, reduce16_f64};
use std::hint::black_box;

/// The epsilon, rounded from the `Float` the CirkaLang program passes.
fn eps() -> f32 {
    0.00001f64 as f32
}

fn rmsnorm(x: &[f32], w: &[f32], eps: f32, y: &mut [f32]) {
    let n = x.len();
    let full = n / 16 * 16;
    let mut s = [0.0f64; 16];
    for xc in x[..full].chunks_exact(16) {
        for k in 0..16 {
            let v = f64::from(xc[k]);
            s[k] += v * v;
        }
    }
    for i in full..n {
        let v = f64::from(x[i]);
        s[i & 15] += v * v;
    }
    let mean = (reduce16_f64(s) / n as f64) as f32;
    let scale = 1.0f32 / (mean + eps).sqrt();
    for ((yi, &xi), &wi) in y.iter_mut().zip(x).zip(w) {
        *yi = (xi * scale) * wi;
    }
}

fn run(x: &[f32], w: &[f32], calls: u64) -> Vec<f32> {
    let mut y = vec![0.0f32; x.len()];
    for _ in 0..calls {
        rmsnorm(black_box(x), black_box(w), eps(), &mut y);
        black_box(&mut y);
    }
    y
}

fn main() {
    if check_mode() {
        for &n in &[20usize, 100] {
            println!("rmsnorm n={} sum={}", n, checksum(&run(&input(n, 2), &input(n, 4), 1), 1000.0));
        }
        return;
    }
    for &n in &[256usize, 4096, 32000] {
        let (x, w) = (input(n, 2), input(n, 4));
        let size = n.to_string();
        measure("rmsnorm", &size, 0, "plain", 1, |c| run(&x, &w, c), |y: &Vec<f32>| {
            checksum(y, 1000.0)
        });
    }
}
