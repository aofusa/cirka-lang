// bench/dense/axpy in plain Rust (19-dense-simd.md §10): y = y + alpha x
// with the product and the sum rounded separately, the algorithm of
// `Std.Dense.axpyAtOrFail`. A measurement calls it with alpha = 0.5 and
// -0.5 in turn (the inputs are exact, so y comes back), from a copy of the
// input y. `main check` prints the checksums of one call on small sizes;
// any other argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, checksum, input, measure};
use std::hint::black_box;

fn axpy(alpha: f32, x: &[f32], y: &mut [f32]) {
    for (yi, &xi) in y.iter_mut().zip(x) {
        *yi = *yi + alpha * xi;
    }
}

fn run(x: &[f32], y0: &[f32], calls: u64) -> Vec<f32> {
    let mut y = y0.to_vec();
    let mut k = 0;
    while k < calls {
        axpy(0.5, black_box(x), &mut y);
        axpy(-0.5, black_box(x), &mut y);
        black_box(&mut y);
        k += 2;
    }
    y
}

fn main() {
    if check_mode() {
        for &n in &[7usize, 20, 100] {
            let (x, mut y) = (input(n, 1), input(n, 3));
            axpy(0.5, &x, &mut y);
            println!("axpy n={} sum={}", n, checksum(&y, 8.0));
        }
        return;
    }
    for &n in &[16usize, 64, 256, 4096, 1048576] {
        let (x, y0) = (input(n, 1), input(n, 3));
        let size = n.to_string();
        measure("axpy", &size, 2 * n as u64, "plain", 2, |c| run(&x, &y0, c), |y: &Vec<f32>| {
            checksum(y, 8.0)
        });
    }
}
