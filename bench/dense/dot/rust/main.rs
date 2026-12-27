// bench/dense/dot in plain Rust (19-dense-simd.md §10): the dot product of
// two f32 vectors with the 16 partial sums of §7.2, the algorithm of
// `Std.Dense.dotOrFail`. `main check` prints the checksums of small sizes;
// any other argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, input, measure, reduce16_f32, rnd};
use std::hint::black_box;

fn dot(x: &[f32], y: &[f32]) -> f32 {
    let mut s = [0.0f32; 16];
    let n = x.len().min(y.len());
    let full = n / 16 * 16;
    for (xc, yc) in x[..full].chunks_exact(16).zip(y[..full].chunks_exact(16)) {
        for k in 0..16 {
            s[k] += xc[k] * yc[k];
        }
    }
    for i in full..n {
        s[i & 15] += x[i] * y[i];
    }
    reduce16_f32(s)
}

/// `calls` calls; the sum of the results (each is exact) and `calls`: the
/// checksum is their mean times 16.
fn run(x: &[f32], y: &[f32], calls: u64) -> (f64, u64) {
    let mut acc = 0.0f64;
    for _ in 0..calls {
        acc += f64::from(dot(black_box(x), black_box(y)));
    }
    (acc, calls)
}

fn main() {
    if check_mode() {
        for &n in &[16usize, 35, 100] {
            let (x, y) = (input(n, 1), input(n, 3));
            println!("dot n={} sum={}", n, rnd(f64::from(dot(&x, &y)) * 16.0));
        }
        return;
    }
    for &n in &[16usize, 64, 256, 4096, 1048576] {
        let (x, y) = (input(n, 1), input(n, 3));
        let size = n.to_string();
        measure("dot", &size, 2 * n as u64, "plain", 1, |c| run(&x, &y, c), |o: &(f64, u64)| {
            rnd(o.0 / o.1 as f64 * 16.0)
        });
    }
}
