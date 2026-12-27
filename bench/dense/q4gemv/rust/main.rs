// bench/dense/q4gemv in plain Rust (19-dense-simd.md §10): y = W x with
// Q4_0 weights. Each call quantizes the activations to Q8_0 and takes
// GGML's generic dot product per row, the algorithm of `Std.Dense.quantize`
// and `Std.Dense.gemvQOrFail`. `main check` prints the checksums of small
// sizes; any other argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{
    act, check_mode, checksum, dot_q4_0_q8_0, input, measure, quantize_q4_0, quantize_q8_0,
    BlockQ4, BlockQ8,
};
use std::hint::black_box;

/// The weights: `rows x cols` values of the stream 2, quantized.
fn weights(rows: usize, cols: usize) -> Vec<BlockQ4> {
    let f = input(rows * cols, 2);
    let mut w = vec![BlockQ4 { d: 0, qs: [0; 16] }; rows * cols / 32];
    quantize_q4_0(&f, &mut w);
    w
}

fn gemv(w: &[BlockQ4], cols: usize, x: &[f32], y: &mut [f32]) {
    let nb = cols / 32;
    let mut xq = vec![BlockQ8 { d: 0, qs: [0; 32] }; nb];
    quantize_q8_0(x, &mut xq);
    for (r, yr) in y.iter_mut().enumerate() {
        *yr = dot_q4_0_q8_0(&w[r * nb..(r + 1) * nb], &xq);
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
            measure("q4gemv", &size, flops, "plain", 1, |c| run(&w, rows, cols, &x, c), |y: &Vec<f32>| {
                checksum(y, 4096.0)
            });
        }
    }
}
