// bench/dense/sgemm in plain Rust (19-dense-simd.md §10): C = A B for
// square f32 matrices in the form of BLIS, the algorithm of
// `Std.Dense.gemmOrFail` (§7.4): C in blocks of NC columns, k in blocks of
// KC, A in blocks of MC rows; the blocks of B and A packed into strips of
// NR columns and MR rows (zeros past the edges), and an MR x NR
// micro-kernel of plain loops over an array of accumulators. The work
// space is allocated zeroed on each call, as the runtime does. `main check`
// prints the checksums of small sizes; any other argument measures.
#[path = "../../common/common.rs"]
mod common;

use common::{check_mode, checksum, input, measure};
use std::hint::black_box;

const MR: usize = 6;
const NR: usize = 16;
const KC: usize = 256;
const MC: usize = 168;
const NC: usize = 4080;

fn round_up(v: usize, m: usize) -> usize {
    v.div_ceil(m) * m
}

/// Rows `pc .. pc + kc` and columns `jc .. jc + nc` of B in strips of NR
/// columns: strip s holds, for each p, the NR values of row pc + p from
/// column jc + s NR, zeros past `nc`.
fn pack_b(b: &[f32], ldb: usize, pc: usize, jc: usize, kc: usize, nc: usize, bp: &mut [f32]) {
    for (s, j0) in (0..nc).step_by(NR).enumerate() {
        let w = NR.min(nc - j0);
        let strip = &mut bp[s * kc * NR..(s + 1) * kc * NR];
        for p in 0..kc {
            let at = (pc + p) * ldb + jc + j0;
            let row = &mut strip[p * NR..(p + 1) * NR];
            for (col, d) in row.iter_mut().enumerate() {
                *d = if col < w { b[at + col] } else { 0.0 };
            }
        }
    }
}

/// Rows `ic .. ic + mc` and columns `pc .. pc + kc` of A in strips of MR
/// rows: strip s holds, for each p, the MR values of column pc + p from row
/// ic + s MR, zeros past `mc`.
fn pack_a(a: &[f32], lda: usize, ic: usize, pc: usize, mc: usize, kc: usize, ap: &mut [f32]) {
    for (s, i0) in (0..mc).step_by(MR).enumerate() {
        let h = MR.min(mc - i0);
        let strip = &mut ap[s * kc * MR..(s + 1) * kc * MR];
        for p in 0..kc {
            for r in 0..MR {
                strip[p * MR + r] = if r < h { a[(ic + i0 + r) * lda + pc + p] } else { 0.0 };
            }
        }
    }
}

/// The MR x NR micro-kernel: the sums over one block of k, each from 0 in
/// the order of k.
fn micro(ap: &[f32], bp: &[f32], kc: usize) -> [[f32; NR]; MR] {
    let mut c = [[0.0f32; NR]; MR];
    for p in 0..kc {
        let a = &ap[p * MR..(p + 1) * MR];
        let b = &bp[p * NR..(p + 1) * NR];
        for r in 0..MR {
            for j in 0..NR {
                c[r][j] += a[r] * b[j];
            }
        }
    }
    c
}

/// Adds a tile to C: c = alpha s + beta c on the first block of k (alpha s
/// when beta is 0), c = c + alpha s on the others; only the part inside C.
fn update(
    c: &mut [f32],
    ldc: usize,
    (i0, j0, rows, cols): (usize, usize, usize, usize),
    tile: &[[f32; NR]; MR],
    first: bool,
    alpha: f32,
    beta: f32,
) {
    for r in 0..rows {
        for j in 0..cols {
            let at = (i0 + r) * ldc + j0 + j;
            let s = tile[r][j];
            c[at] = if first && beta == 0.0 {
                alpha * s
            } else if first {
                alpha * s + beta * c[at]
            } else {
                c[at] + alpha * s
            };
        }
    }
}

/// C = alpha A B + beta C for row-major `m x k` A and `k x n` B (k > 0).
#[allow(clippy::too_many_arguments)]
fn sgemm(
    m: usize,
    n: usize,
    k: usize,
    alpha: f32,
    a: &[f32],
    lda: usize,
    b: &[f32],
    ldb: usize,
    beta: f32,
    c: &mut [f32],
    ldc: usize,
) {
    let kc_max = k.min(KC);
    let a_len = round_up(m.min(MC), MR) * kc_max;
    let b_len = round_up(n.min(NC), NR) * kc_max;
    let mut ws = vec![0.0f32; a_len + b_len];
    let (ap, bp) = ws.split_at_mut(a_len);
    let mut jc = 0;
    while jc < n {
        let nc = NC.min(n - jc);
        let mut pc = 0;
        while pc < k {
            let kc = KC.min(k - pc);
            pack_b(b, ldb, pc, jc, kc, nc, bp);
            let mut ic = 0;
            while ic < m {
                let mc = MC.min(m - ic);
                pack_a(a, lda, ic, pc, mc, kc, ap);
                for jr in (0..nc).step_by(NR) {
                    let bs = &bp[jr / NR * kc * NR..(jr / NR + 1) * kc * NR];
                    for ir in (0..mc).step_by(MR) {
                        let as_ = &ap[ir / MR * kc * MR..(ir / MR + 1) * kc * MR];
                        let tile = micro(as_, bs, kc);
                        let place = (ic + ir, jc + jr, MR.min(mc - ir), NR.min(nc - jr));
                        update(c, ldc, place, &tile, pc == 0, alpha, beta);
                    }
                }
                ic += mc;
            }
            pc += kc;
        }
        jc += nc;
    }
}

fn run(a: &[f32], b: &[f32], n: usize, calls: u64) -> Vec<f32> {
    let mut c = vec![0.0f32; n * n];
    for _ in 0..calls {
        sgemm(n, n, n, 1.0, black_box(a), n, black_box(b), n, 0.0, &mut c, n);
        black_box(&mut c);
    }
    c
}

fn main() {
    let sizes: &[usize] = if check_mode() { &[23, 263] } else { &[64, 256, 512, 1024] };
    for &n in sizes {
        let (a, b) = (input(n * n, 1), input(n * n, 2));
        if check_mode() {
            println!("sgemm n={} sum={}", n, checksum(&run(&a, &b, n, 1), 16.0));
        } else {
            let size = n.to_string();
            let flops = 2 * (n * n * n) as u64;
            measure("sgemm", &size, flops, "plain", 1, |c| run(&a, &b, n, c), |c: &Vec<f32>| {
                checksum(c, 16.0)
            });
        }
    }
}
