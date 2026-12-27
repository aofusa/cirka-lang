//! The scalar kernels (19-dense-simd.md §7, §9.1): each against a plain
//! implementation of its definition written here, and against f64 values
//! with the error bound of §7.3.

use std::vec::Vec;

use super::support::{Rng, bytes_f32, f32_bytes, gamma, random_f32s, ref_f16_value};
use crate::error::KernelError;
use crate::kernels::*;
use crate::kind::ElemKind;
use crate::quant::quantize;

/// Lengths around the 16-lane partial sums and the 32-element blocks.
const SIZES: [usize; 15] = [0, 1, 2, 15, 16, 17, 31, 32, 33, 63, 64, 65, 100, 257, 1000];

/// §7.2: element `i` goes to partial sum `i mod 16`; then `s[k] += s[k + 8]`,
/// `s[k] += s[k + 4]`, `s[k] += s[k + 2]`, `s[0] += s[1]`.
fn ref_sum16(terms: &[f32]) -> f32 {
    let mut s = [0.0f32; 16];
    for (i, t) in terms.iter().enumerate() {
        s[i % 16] += *t;
    }
    for w in [8, 4, 2, 1] {
        for k in 0..w {
            s[k] += s[k + w];
        }
    }
    s[0]
}

fn ref_sum16_f64(terms: &[f64]) -> f64 {
    let mut s = [0.0f64; 16];
    for (i, t) in terms.iter().enumerate() {
        s[i % 16] += *t;
    }
    for w in [8, 4, 2, 1] {
        for k in 0..w {
            s[k] += s[k + w];
        }
    }
    s[0]
}

fn same_bits(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// `v` as bytes followed by `extra` bytes of a marker.
fn padded(v: &[f32], extra: usize) -> Vec<u8> {
    let mut b = f32_bytes(v);
    b.extend(std::iter::repeat_n(0xAB, extra));
    b
}

#[test]
fn reduce16_is_the_fixed_tree() {
    let s: [f32; 16] = core::array::from_fn(|i| 1.0 + i as f32 * 0.1);
    assert_eq!(reduce16_f32(s).to_bits(), ref_sum16(&s).to_bits());
    let d: [f64; 16] = core::array::from_fn(|i| 1.0 + i as f64 * 0.1);
    assert_eq!(reduce16_f64(d).to_bits(), ref_sum16_f64(&d).to_bits());
}

#[test]
fn dot_f32_follows_the_summation_order_and_the_error_bound() {
    let mut rng = Rng::new(1);
    for n in SIZES {
        let x = random_f32s(&mut rng, n);
        let y = random_f32s(&mut rng, n);
        // Longer slices are fine: only the first n elements count.
        let got = dot_f32(&padded(&x, 8), &padded(&y, 4), n).unwrap();
        let terms: Vec<f32> = x.iter().zip(&y).map(|(a, b)| a * b).collect();
        assert_eq!(got.to_bits(), ref_sum16(&terms).to_bits(), "n {n}");
        let exact: f64 = x
            .iter()
            .zip(&y)
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum();
        let abs: f64 = x
            .iter()
            .zip(&y)
            .map(|(a, b)| (f64::from(*a) * f64::from(*b)).abs())
            .sum();
        let bound = 2.0 * gamma(n.div_ceil(16) + 5) * abs + n as f64 * 2f64.powi(-149);
        assert!((f64::from(got) - exact).abs() <= bound, "n {n}");
    }
}

#[test]
fn dot_f32_reports_bad_shapes() {
    let v = f32_bytes(&[1.0; 8]);
    assert_eq!(dot_f32(&v, &v, 9), Err(KernelError::OutOfBounds));
    assert_eq!(dot_f32(&v[..28], &v, 8), Err(KernelError::OutOfBounds));
    assert_eq!(dot_f32(&v, &v[..4], 2), Err(KernelError::OutOfBounds));
    assert_eq!(dot_f32(&v, &v, usize::MAX), Err(KernelError::TooLarge));
    assert_eq!(dot_f32(&[], &[], 0), Ok(0.0));
    let f = ElemKind::F32;
    assert_eq!(
        dot(f, &v, ElemKind::Q8_0, &v, 8),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        dot(ElemKind::F16, &v, ElemKind::F16, &v, 8),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        dot(ElemKind::Q4_0, &v, ElemKind::Q4_0, &v, 32),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        dot(ElemKind::Q8_0, &v, ElemKind::F32, &v, 32),
        Err(KernelError::WrongElem)
    );
}

/// Checks an element-wise kernel: the first `n` elements follow `f(x, y)` bit
/// for bit and nothing after them changes.
fn check_elementwise(
    name: &str,
    f: impl Fn(f32, f32) -> f32,
    run: impl Fn(&[u8], &mut [u8], usize) -> Result<(), KernelError>,
) {
    let mut rng = Rng::new(77);
    for n in SIZES {
        let x = random_f32s(&mut rng, n);
        let y = random_f32s(&mut rng, n);
        let mut yb = padded(&y, 12);
        run(&padded(&x, 4), &mut yb, n).unwrap();
        let expected: Vec<f32> = x.iter().zip(&y).map(|(a, b)| f(*a, *b)).collect();
        assert!(
            same_bits(&bytes_f32(&yb[..4 * n]), &expected),
            "{name} n {n}"
        );
        assert!(yb[4 * n..].iter().all(|&b| b == 0xAB), "{name} n {n}: tail");
    }
    let short = f32_bytes(&[1.0; 4]);
    let mut y = f32_bytes(&[2.0; 4]);
    assert_eq!(
        run(&short, &mut y, 5),
        Err(KernelError::OutOfBounds),
        "{name}"
    );
    assert_eq!(
        run(&short, &mut y[..8], 4),
        Err(KernelError::OutOfBounds),
        "{name}"
    );
    assert_eq!(
        run(&short, &mut y, usize::MAX),
        Err(KernelError::TooLarge),
        "{name}"
    );
    assert_eq!(
        bytes_f32(&y),
        [2.0; 4],
        "{name}: a failed call changes nothing"
    );
}

#[test]
fn elementwise_kernels_match_their_definitions() {
    let alpha = 0.3f32;
    check_elementwise("axpy", |x, y| y + alpha * x, |x, y, n| axpy(alpha, x, y, n));
    check_elementwise("scale", |x, _| alpha * x, |x, y, n| scale(alpha, x, y, n));
    check_elementwise("add", |x, y| y + x, add);
    check_elementwise("mul", |x, y| y * x, mul);
}

#[test]
fn scale_does_not_depend_on_the_old_y() {
    let x = f32_bytes(&[1.0, 2.0]);
    let mut y = f32_bytes(&[f32::NAN, f32::INFINITY]);
    scale(3.0, &x, &mut y, 2).unwrap();
    assert_eq!(bytes_f32(&y), [3.0, 6.0]);
}

/// The definition of `gemv`.
fn ref_gemv(
    trans: bool,
    rows: usize,
    cols: usize,
    alpha: f32,
    a: &[f32],
    lda: usize,
    x: &[f32],
    beta: f32,
    y: &[f32],
) -> Vec<f32> {
    let yn = if trans { cols } else { rows };
    (0..yn)
        .map(|j| {
            let terms: Vec<f32> = if trans {
                (0..rows).map(|i| a[i * lda + j] * x[i]).collect()
            } else {
                (0..cols).map(|c| a[j * lda + c] * x[c]).collect()
            };
            let s = ref_sum16(&terms);
            if beta == 0.0 {
                alpha * s
            } else {
                alpha * s + beta * y[j]
            }
        })
        .collect()
}

#[test]
fn gemv_f32_matches_the_definition() {
    let mut rng = Rng::new(5);
    let shapes = [
        (0, 5),
        (5, 0),
        (1, 1),
        (3, 17),
        (4, 33),
        (17, 3),
        (5, 64),
        (9, 130),
    ];
    let scalars = [(1.0f32, 0.0f32), (1.0, 1.0), (0.5, 0.25), (-2.0, 0.0)];
    for (rows, cols) in shapes {
        for pad in [0, 3] {
            for trans in [false, true] {
                for (alpha, beta) in scalars {
                    let lda = cols + pad;
                    let a = random_f32s(&mut rng, rows * lda);
                    let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
                    let x = random_f32s(&mut rng, xn);
                    let mut y = random_f32s(&mut rng, yn);
                    let expected = ref_gemv(trans, rows, cols, alpha, &a, lda, &x, beta, &y);
                    if beta == 0.0 {
                        // The old y must not be read.
                        y.iter_mut().for_each(|v| *v = f32::NAN);
                    }
                    let mut yb = f32_bytes(&y);
                    let r = gemv(
                        trans,
                        rows,
                        cols,
                        alpha,
                        ElemKind::F32,
                        &f32_bytes(&a),
                        lda,
                        &f32_bytes(&x),
                        beta,
                        &mut yb,
                    );
                    assert_eq!(r, Ok(()));
                    let msg = format!("{rows}x{cols} pad {pad} trans {trans} {alpha} {beta}");
                    assert!(same_bits(&bytes_f32(&yb), &expected), "{msg}");
                }
            }
        }
    }
}

#[test]
fn gemv_f32_stays_within_the_error_bound() {
    let mut rng = Rng::new(6);
    let (rows, cols) = (7, 300);
    let a = random_f32s(&mut rng, rows * cols);
    let x = random_f32s(&mut rng, cols);
    let mut yb = f32_bytes(&vec![0.0; rows]);
    gemv(
        false,
        rows,
        cols,
        1.0,
        ElemKind::F32,
        &f32_bytes(&a),
        cols,
        &f32_bytes(&x),
        0.0,
        &mut yb,
    )
    .unwrap();
    for (i, got) in bytes_f32(&yb).iter().enumerate() {
        let row = &a[i * cols..(i + 1) * cols];
        let exact: f64 = row
            .iter()
            .zip(&x)
            .map(|(p, q)| f64::from(*p) * f64::from(*q))
            .sum();
        let abs: f64 = row
            .iter()
            .zip(&x)
            .map(|(p, q)| (f64::from(*p) * f64::from(*q)).abs())
            .sum();
        let bound = 2.0 * gamma(cols.div_ceil(16) + 7) * abs + cols as f64 * 2f64.powi(-149);
        assert!((f64::from(*got) - exact).abs() <= bound, "row {i}");
    }
}

#[test]
fn gemv_reports_bad_shapes() {
    let a = f32_bytes(&[1.0; 12]);
    let x = f32_bytes(&[1.0; 4]);
    let mut y = f32_bytes(&[0.0; 3]);
    let f = ElemKind::F32;
    assert_eq!(
        gemv(false, 3, 4, 1.0, f, &a, 3, &x, 0.0, &mut y),
        Err(KernelError::ShapeMismatch)
    );
    assert_eq!(
        gemv(false, 3, 4, 1.0, f, &a[..40], 4, &x, 0.0, &mut y),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        gemv(false, 3, 4, 1.0, f, &a, 4, &x[..12], 0.0, &mut y),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        gemv(false, 3, 4, 1.0, f, &a, 4, &x, 0.0, &mut y[..8]),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        gemv(false, usize::MAX, 4, 1.0, f, &a, 4, &x, 0.0, &mut y),
        Err(KernelError::TooLarge)
    );
    assert_eq!(
        gemv(false, 3, 4, 1.0, ElemKind::F16, &a, 4, &x, 0.0, &mut y),
        Err(KernelError::WrongElem)
    );
    assert_eq!(bytes_f32(&y), [0.0; 3]);
}

/// Quantizes the `rows` rows of `cols` values (row distance `ld`, a
/// multiple of 32) into blocks of `kind`.
fn quantize_matrix(kind: ElemKind, v: &[f32], rows: usize, cols: usize, ld: usize) -> Vec<u8> {
    let unit = kind.unit_bytes();
    let mut out = std::vec![0u8; rows * ld / 32 * unit];
    for r in 0..rows {
        let src = f32_bytes(&v[r * ld..r * ld + cols]);
        let at = r * ld / 32 * unit;
        quantize(kind, &src, &mut out[at..], cols).unwrap();
    }
    out
}

#[test]
fn gemv_with_quantized_weights_is_row_dots() {
    let mut rng = Rng::new(9);
    for kind in [ElemKind::Q4_0, ElemKind::Q8_0] {
        for ld in [96, 128] {
            let (rows, cols) = (5, 96);
            let w = random_f32s(&mut rng, rows * ld);
            let a = quantize_matrix(kind, &w, rows, cols, ld);
            let act = random_f32s(&mut rng, cols);
            let mut xq = std::vec![0u8; 3 * 34];
            quantize(ElemKind::Q8_0, &f32_bytes(&act), &mut xq, cols).unwrap();
            let y0 = random_f32s(&mut rng, rows);
            for (alpha, beta) in [(1.0f32, 0.0f32), (0.5, 0.25)] {
                let mut yb = f32_bytes(&y0);
                gemv(false, rows, cols, alpha, kind, &a, ld, &xq, beta, &mut yb).unwrap();
                for r in 0..rows {
                    let at = r * ld / 32 * kind.unit_bytes();
                    let s = dot(kind, &a[at..], ElemKind::Q8_0, &xq, cols).unwrap();
                    let expected = if beta == 0.0 {
                        alpha * s
                    } else {
                        alpha * s + beta * y0[r]
                    };
                    assert_eq!(
                        bytes_f32(&yb)[r].to_bits(),
                        expected.to_bits(),
                        "{} {r}",
                        kind.name()
                    );
                }
            }
        }
    }
}

#[test]
fn gemv_with_quantized_weights_reports_bad_shapes() {
    let a = std::vec![0u8; 4 * 18 * 3];
    let x = std::vec![0u8; 3 * 34];
    let mut y = f32_bytes(&[0.0; 4]);
    let q = ElemKind::Q4_0;
    assert_eq!(gemv(false, 4, 96, 1.0, q, &a, 96, &x, 0.0, &mut y), Ok(()));
    assert_eq!(
        gemv(true, 4, 96, 1.0, q, &a, 96, &x, 0.0, &mut y),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        gemv(false, 4, 33, 1.0, q, &a, 96, &x, 0.0, &mut y),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        gemv(false, 4, 32, 1.0, q, &a, 48, &x, 0.0, &mut y),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        gemv(false, 4, 96, 1.0, q, &a[..100], 96, &x, 0.0, &mut y),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        gemv(false, 4, 96, 1.0, q, &a, 96, &x[..68], 0.0, &mut y),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        gemv(false, 4, 96, 1.0, q, &a, 64, &x, 0.0, &mut y),
        Err(KernelError::ShapeMismatch)
    );
}

/// The sum of the products of two blocks of any bytes, by definition.
fn block_ints(kind: ElemKind, blk: &[u8]) -> (f64, Vec<i32>) {
    let d = ref_f16_value(u16::from_le_bytes([blk[0], blk[1]]));
    let q: Vec<i32> = if kind == ElemKind::Q4_0 {
        let mut v = std::vec![0; 32];
        for j in 0..16 {
            v[j] = i32::from(blk[2 + j] & 15) - 8;
            v[j + 16] = i32::from(blk[2 + j] >> 4) - 8;
        }
        v
    } else {
        blk[2..34].iter().map(|&b| i32::from(b as i8)).collect()
    };
    (d, q)
}

/// The exact value of a quantized dot product and the bound of §7.3.
fn quant_dot_reference(kx: ElemKind, xs: &[u8], ys: &[u8], n: usize) -> (f64, f64) {
    let nb = n / 32;
    let (mut exact, mut abs) = (0.0f64, 0.0f64);
    for b in 0..nb {
        let (dx, qx) = block_ints(kx, &xs[b * kx.unit_bytes()..]);
        let (dy, qy) = block_ints(ElemKind::Q8_0, &ys[b * 34..]);
        let s: i64 = qx.iter().zip(&qy).map(|(p, q)| i64::from(p * q)).sum();
        let sa: i64 = qx
            .iter()
            .zip(&qy)
            .map(|(p, q)| i64::from((p * q).abs()))
            .sum();
        exact += dx * dy * s as f64;
        abs += (dx * dy).abs() * sa as f64;
    }
    (
        exact,
        2.0 * gamma(nb + 3) * abs + nb as f64 * 2f64.powi(-149),
    )
}

#[test]
fn quantized_dots_stay_within_the_error_bound() {
    let mut rng = Rng::new(13);
    for nb in [0, 1, 2, 3, 4, 33] {
        let n = nb * 32;
        let w = random_f32s(&mut rng, n);
        let a = random_f32s(&mut rng, n);
        let mut yq = std::vec![0u8; nb * 34];
        quantize(ElemKind::Q8_0, &f32_bytes(&a), &mut yq, n).unwrap();
        for kx in [ElemKind::Q4_0, ElemKind::Q8_0] {
            let mut xq = std::vec![0u8; nb * kx.unit_bytes()];
            quantize(kx, &f32_bytes(&w), &mut xq, n).unwrap();
            let got = dot(kx, &xq, ElemKind::Q8_0, &yq, n).unwrap();
            let (exact, bound) = quant_dot_reference(kx, &xq, &yq, n);
            assert!(
                (f64::from(got) - exact).abs() <= bound,
                "{} nb {nb}",
                kx.name()
            );
        }
    }
}

#[test]
fn quantized_dot_of_blocks_with_minus_128_is_exact() {
    // Q8_0 · Q8_0, every value -128 and both scales 1: each block gives
    // 32 * 128 * 128 = 524288.
    let mut b = std::vec![0x80u8; 3 * 34];
    for blk in b.as_chunks_mut::<34>().0.iter_mut() {
        blk[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
    }
    assert_eq!(dot_q8_0_q8_0(&b, &b, 96), Ok(3.0 * 524_288.0));
    // Q4_0 nibble 0 is -8: 32 * (-8) * (-128) = 32768 per block; the scales
    // 2 and 0.5 multiply to 1.
    let mut x = std::vec![0u8; 2 * 18];
    for blk in x.as_chunks_mut::<18>().0.iter_mut() {
        blk[..2].copy_from_slice(&0x4000u16.to_le_bytes());
    }
    let mut y = std::vec![0x80u8; 2 * 34];
    for blk in y.as_chunks_mut::<34>().0.iter_mut() {
        blk[..2].copy_from_slice(&0x3800u16.to_le_bytes());
    }
    assert_eq!(dot_q4_0_q8_0(&x, &y, 64), Ok(2.0 * 32_768.0));
    // -128 against +127 and against -128 in one block, nibble 15 (7).
    let mut x = [0u8; 18];
    x[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
    x[2..].fill(0xf0);
    let mut y = [0u8; 34];
    y[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
    for (j, v) in y[2..].iter_mut().enumerate() {
        *v = if j.is_multiple_of(2) { 0x80 } else { 0x7f };
    }
    // Elements j < 16 use the low nibbles (-8), j >= 16 the high ones (7);
    // y[j] alternates -128, 127.
    let mut expected = 0i64;
    for j in 0..32usize {
        let q: i64 = if j < 16 { -8 } else { 7 };
        let v: i64 = if j.is_multiple_of(2) { -128 } else { 127 };
        expected += q * v;
    }
    assert_eq!(dot_q4_0_q8_0(&x, &y, 32), Ok(expected as f32));
}

#[test]
fn quantized_dot_of_any_bytes_is_the_exact_integer_sum() {
    let mut rng = Rng::new(31);
    for _ in 0..300 {
        let nb = 1 + rng.below(8);
        for kx in [ElemKind::Q4_0, ElemKind::Q8_0] {
            let mut xs = std::vec![0u8; nb * kx.unit_bytes()];
            let mut ys = std::vec![0u8; nb * 34];
            xs.iter_mut()
                .chain(ys.iter_mut())
                .for_each(|b| *b = rng.next_u8());
            // Scales of 1, so that the result is the integer sum.
            for blk in xs.chunks_exact_mut(kx.unit_bytes()) {
                blk[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
            }
            for blk in ys.as_chunks_mut::<34>().0.iter_mut() {
                blk[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
            }
            let mut expected = 0i64;
            for b in 0..nb {
                let (_, qx) = block_ints(kx, &xs[b * kx.unit_bytes()..]);
                let (_, qy) = block_ints(ElemKind::Q8_0, &ys[b * 34..]);
                expected += qx
                    .iter()
                    .zip(&qy)
                    .map(|(p, q)| i64::from(p * q))
                    .sum::<i64>();
            }
            assert_eq!(
                dot(kx, &xs, ElemKind::Q8_0, &ys, nb * 32),
                Ok(expected as f32)
            );
        }
    }
}

#[test]
fn quantized_dot_reports_bad_shapes() {
    let b = std::vec![0u8; 4 * 34];
    assert_eq!(dot_q8_0_q8_0(&b, &b, 33), Err(KernelError::BadLength));
    assert_eq!(dot_q8_0_q8_0(&b, &b, 160), Err(KernelError::OutOfBounds));
    assert_eq!(
        dot_q4_0_q8_0(&b[..35], &b, 64),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        dot_q8_0_q8_0(&b, &b[..33], 32),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        dot_q8_0_q8_0(&b, &b, usize::MAX - usize::MAX % 32),
        Err(KernelError::TooLarge)
    );
    assert_eq!(dot_q8_0_q8_0(&[], &[], 0), Ok(0.0));
}

/// The definition of one element of `gemm` (§7.4), from the materialized
/// `op(A)` (`m x k`) and `op(B)` (`k x n`).
fn ref_gemm_element(
    a: &[Vec<f32>],
    b: &[Vec<f32>],
    k: usize,
    (i, j): (usize, usize),
    alpha: f32,
    beta: f32,
    old: f32,
) -> f32 {
    if k == 0 {
        return if beta == 0.0 { 0.0 } else { beta * old };
    }
    let mut c = 0.0f32;
    for (blk, start) in (0..k).step_by(256).enumerate() {
        let end = (start + 256).min(k);
        let mut s = 0.0f32;
        for kk in start..end {
            s += a[i][kk] * b[kk][j];
        }
        c = if blk == 0 {
            if beta == 0.0 {
                alpha * s
            } else {
                alpha * s + beta * old
            }
        } else {
            c + alpha * s
        };
    }
    c
}

#[test]
fn gemm_matches_the_definition_and_the_error_bound() {
    let mut rng = Rng::new(17);
    let shapes = [
        (0, 3, 4),
        (3, 0, 4),
        (1, 1, 0),
        (2, 3, 0),
        (1, 1, 1),
        (3, 5, 7),
        (5, 4, 256),
        (4, 5, 257),
        (3, 3, 513),
        (7, 2, 300),
    ];
    let scalars = [(1.0f32, 0.0f32), (1.0, 1.0), (0.5, 0.25), (-2.0, 0.0)];
    for (m, n, k) in shapes {
        for ta in [false, true] {
            for tb in [false, true] {
                for (alpha, beta) in scalars {
                    let (ar, ac) = if ta { (k, m) } else { (m, k) };
                    let (br, bc) = if tb { (n, k) } else { (k, n) };
                    let (lda, ldb, ldc) = (ac + 1, bc + 2, n + 3);
                    let a = random_f32s(&mut rng, ar * lda);
                    let b = random_f32s(&mut rng, br * ldb);
                    let c0 = random_f32s(&mut rng, m * ldc);
                    let op_a: Vec<Vec<f32>> = (0..m)
                        .map(|i| {
                            (0..k)
                                .map(|kk| if ta { a[kk * lda + i] } else { a[i * lda + kk] })
                                .collect()
                        })
                        .collect();
                    let op_b: Vec<Vec<f32>> = (0..k)
                        .map(|kk| {
                            (0..n)
                                .map(|j| if tb { b[j * ldb + kk] } else { b[kk * ldb + j] })
                                .collect()
                        })
                        .collect();
                    let mut start = c0.clone();
                    if beta == 0.0 {
                        // The old C must not be read (the padding stays).
                        for i in 0..m {
                            start[i * ldc..i * ldc + n].fill(f32::NAN);
                        }
                    }
                    let mut cb = f32_bytes(&start);
                    let r = gemm(
                        ta,
                        tb,
                        m,
                        n,
                        k,
                        alpha,
                        &f32_bytes(&a),
                        lda,
                        &f32_bytes(&b),
                        ldb,
                        beta,
                        &mut cb,
                        ldc,
                    );
                    assert_eq!(r, Ok(()));
                    let got = bytes_f32(&cb);
                    let msg = format!("{m}x{n}x{k} ta {ta} tb {tb} {alpha} {beta}");
                    for i in 0..m {
                        for j in 0..n {
                            let at = i * ldc + j;
                            let e = ref_gemm_element(&op_a, &op_b, k, (i, j), alpha, beta, c0[at]);
                            assert_eq!(got[at].to_bits(), e.to_bits(), "{msg} ({i},{j})");
                            // The error bound against f64.
                            let mut exact = 0.0f64;
                            let mut abs = 0.0f64;
                            for kk in 0..k {
                                let p = f64::from(op_a[i][kk]) * f64::from(op_b[kk][j]);
                                exact += p;
                                abs += p.abs();
                            }
                            let old = if beta == 0.0 {
                                0.0
                            } else {
                                f64::from(beta) * f64::from(c0[at])
                            };
                            let value = f64::from(alpha) * exact + old;
                            let mag = f64::from(alpha).abs() * abs + old.abs();
                            let m_terms = k + 2 * k.div_ceil(256) + 2;
                            let bound = 2.0 * gamma(m_terms) * mag + k as f64 * 2f64.powi(-149);
                            assert!(
                                (f64::from(got[at]) - value).abs() <= bound,
                                "{msg} ({i},{j})"
                            );
                        }
                        // The padding of a row is not written.
                        for j in n..ldc {
                            let at = i * ldc + j;
                            assert_eq!(got[at].to_bits(), start[at].to_bits(), "{msg} pad");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn gemm_reports_bad_shapes() {
    let a = f32_bytes(&[1.0; 12]);
    let b = f32_bytes(&[1.0; 12]);
    let mut c = f32_bytes(&[0.0; 9]);
    let run = |ta, tb, m, n, k, lda, ldb, ldc, c: &mut [u8]| {
        gemm(ta, tb, m, n, k, 1.0, &a, lda, &b, ldb, 0.0, c, ldc)
    };
    assert_eq!(run(false, false, 3, 3, 4, 4, 3, 3, &mut c), Ok(()));
    assert_eq!(
        run(false, false, 3, 3, 4, 3, 3, 3, &mut c),
        Err(KernelError::ShapeMismatch)
    );
    assert_eq!(
        run(false, false, 3, 3, 4, 4, 2, 3, &mut c),
        Err(KernelError::ShapeMismatch)
    );
    assert_eq!(
        run(false, false, 3, 3, 4, 4, 3, 2, &mut c),
        Err(KernelError::ShapeMismatch)
    );
    assert_eq!(
        run(true, false, 4, 3, 3, 4, 3, 3, &mut c),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        run(false, false, 3, 3, 4, 4, 3, 3, &mut c[..32]),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        run(false, false, usize::MAX / 2, 3, 1, 1, 3, 3, &mut c),
        Err(KernelError::TooLarge)
    );
    // An empty product writes nothing.
    let before = c.clone();
    assert_eq!(run(false, false, 0, 3, 4, 4, 3, 3, &mut c), Ok(()));
    assert_eq!(run(false, false, 3, 0, 4, 4, 3, 3, &mut c), Ok(()));
    assert_eq!(c, before);
}

#[test]
fn gemm_with_an_empty_side_returns_at_once_for_any_other_size() {
    let mut c = f32_bytes(&[1.0, 2.0, 3.0, 4.0]);
    let before = c.clone();
    for (ta, tb) in [(false, false), (true, true)] {
        // n = 0 and k = 0: the checks pass whatever m is.
        assert_eq!(
            gemm(
                ta,
                tb,
                usize::MAX,
                0,
                0,
                1.0,
                &[],
                1,
                &[],
                1,
                0.0,
                &mut c,
                1
            ),
            Ok(())
        );
        assert_eq!(
            gemm(
                ta,
                tb,
                usize::MAX,
                0,
                0,
                1.0,
                &[],
                1,
                &[],
                1,
                1.0,
                &mut c,
                1
            ),
            Ok(())
        );
        // m = 0 and k = 0 with a huge n.
        assert_eq!(
            gemm(
                ta,
                tb,
                0,
                usize::MAX,
                0,
                1.0,
                &[],
                1,
                &[],
                1,
                1.0,
                &mut c,
                1
            ),
            Ok(())
        );
    }
    assert_eq!(c, before);
}

#[test]
fn rmsnorm_matches_the_definition() {
    let sqrt: fn(f32) -> f32 = |v| v.sqrt();
    let mut rng = Rng::new(23);
    for n in SIZES {
        let x = random_f32s(&mut rng, n);
        let w = random_f32s(&mut rng, n);
        let eps = 1e-5f32;
        let mut yb = padded(&vec![f32::NAN; n], 8);
        rmsnorm(&f32_bytes(&x), &f32_bytes(&w), eps, &mut yb, n, sqrt).unwrap();
        let got = bytes_f32(&yb[..4 * n]);
        if n == 0 {
            assert!(yb.iter().all(|&b| b == 0xAB));
            continue;
        }
        let squares: Vec<f64> = x.iter().map(|v| f64::from(*v) * f64::from(*v)).collect();
        let mean = (ref_sum16_f64(&squares) / n as f64) as f32;
        let scale = 1.0f32 / (mean + eps).sqrt();
        let expected: Vec<f32> = x.iter().zip(&w).map(|(a, b)| (a * scale) * b).collect();
        assert!(same_bits(&got, &expected), "n {n}");
        // Close to the value computed in f64.
        let exact_scale = 1.0 / (squares.iter().sum::<f64>() / n as f64 + f64::from(eps)).sqrt();
        for i in 0..n {
            let e = f64::from(x[i]) * exact_scale * f64::from(w[i]);
            assert!(
                (f64::from(got[i]) - e).abs() <= 1e-6 * e.abs() + 1e-30,
                "n {n} i {i}"
            );
        }
    }
    let mut y = f32_bytes(&[0.0; 4]);
    let v = f32_bytes(&[1.0; 4]);
    assert_eq!(
        rmsnorm(&v, &v, 1e-5, &mut y, 5, sqrt),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        rmsnorm(&v, &v[..8], 1e-5, &mut y, 4, sqrt),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        rmsnorm(&v, &v, 1e-5, &mut y[..8], 4, sqrt),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        rmsnorm(&v, &v, 1e-5, &mut y, usize::MAX, sqrt),
        Err(KernelError::TooLarge)
    );
}

#[test]
fn softmax_matches_the_definition() {
    let mut rng = Rng::new(29);
    for n in SIZES {
        let x: Vec<f32> = (0..n).map(|_| rng.next_normal() * 5.0).collect();
        let mut yb = padded(&vec![f32::NAN; n], 8);
        softmax(&f32_bytes(&x), &mut yb, n).unwrap();
        let got = bytes_f32(&yb[..4 * n]);
        if n == 0 {
            assert!(yb.iter().all(|&b| b == 0xAB));
            continue;
        }
        let max = x
            .iter()
            .fold(f32::NEG_INFINITY, |m, v| if *v > m { *v } else { m });
        let e: Vec<f32> = x.iter().map(|v| crate::math::exp_f32(v - max)).collect();
        let sum = ref_sum16_f64(&e.iter().map(|v| f64::from(*v)).collect::<Vec<f64>>());
        let inv = (1.0f64 / sum) as f32;
        let expected: Vec<f32> = e.iter().map(|v| v * inv).collect();
        assert!(same_bits(&got, &expected), "n {n}");
        // Close to the value computed in f64, and a distribution.
        let denom: f64 = x.iter().map(|v| f64::from(v - max).exp()).sum();
        for i in 0..n {
            let p = f64::from(x[i] - max).exp() / denom;
            assert!(
                (f64::from(got[i]) - p).abs() <= 1e-6 * p + 1e-37,
                "n {n} i {i}"
            );
        }
        let total: f64 = got.iter().map(|v| f64::from(*v)).sum();
        assert!((total - 1.0).abs() < 1e-5, "n {n}: {total}");
    }
}

#[test]
fn softmax_special_inputs() {
    let run = |x: &[f32]| {
        let mut y = f32_bytes(&vec![0.0; x.len()]);
        softmax(&f32_bytes(x), &mut y, x.len()).unwrap();
        bytes_f32(&y)
    };
    assert_eq!(run(&[3.0]), [1.0]);
    assert_eq!(run(&[1000.0, 1000.0]), [0.5, 0.5]);
    assert_eq!(run(&[0.0, -1000.0]), [1.0, 0.0]);
    assert!(run(&[1.0, f32::NAN, 2.0]).iter().all(|v| v.is_nan()));
    assert!(run(&[f32::NAN]).iter().all(|v| v.is_nan()));
    assert!(run(&[f32::NEG_INFINITY; 3]).iter().all(|v| v.is_nan()));
    assert_eq!(run(&[0.0, f32::NEG_INFINITY]), [1.0, 0.0]);
    let mut y = f32_bytes(&[0.0; 2]);
    let v = f32_bytes(&[1.0; 2]);
    assert_eq!(softmax(&v, &mut y, 3), Err(KernelError::OutOfBounds));
    assert_eq!(softmax(&v, &mut y[..4], 2), Err(KernelError::OutOfBounds));
}

fn std_libm() -> LibmF32 {
    LibmF32 {
        powf: |a, b| a.powf(b),
        cosf: |t| t.cos(),
        sinf: |t| t.sin(),
    }
}

#[test]
fn rope_cache_holds_the_cos_and_sin_of_the_angles() {
    let libm = std_libm();
    for (pos, d, base) in [
        (0.0f32, 8usize, 10000.0f32),
        (3.0, 8, 10000.0),
        (17.0, 64, 500000.0),
        (2.0, 2, 10.0),
    ] {
        let mut cs = f32_bytes(&vec![f32::NAN; d]);
        rope_cache(pos, d, base, &mut cs, &libm).unwrap();
        let got = bytes_f32(&cs);
        for i in 0..d / 2 {
            let theta = f64::from(pos) * f64::from(base).powf(-2.0 * i as f64 / d as f64);
            assert!(
                (f64::from(got[2 * i]) - theta.cos()).abs() < 1e-5,
                "d {d} i {i}"
            );
            assert!(
                (f64::from(got[2 * i + 1]) - theta.sin()).abs() < 1e-5,
                "d {d} i {i}"
            );
        }
    }
    // Position 0: the identity rotation.
    let mut cs = f32_bytes(&[0.0; 4]);
    rope_cache(0.0, 4, 10000.0, &mut cs, &libm).unwrap();
    assert_eq!(bytes_f32(&cs), [1.0, 0.0, 1.0, 0.0]);
}

#[test]
fn rope_matches_the_definition() {
    let libm = std_libm();
    let mut rng = Rng::new(37);
    for n in [0usize, 2, 4, 6, 32, 34, 130] {
        let mut cs = f32_bytes(&vec![0.0; n]);
        rope_cache(5.0, n, 10000.0, &mut cs, &libm).unwrap();
        let table = bytes_f32(&cs);
        let y = random_f32s(&mut rng, n);
        let mut yb = padded(&y, 8);
        rope(&cs, &mut yb, n).unwrap();
        let mut expected = Vec::new();
        for i in 0..n / 2 {
            let (c, s) = (table[2 * i], table[2 * i + 1]);
            let (a, b) = (y[2 * i], y[2 * i + 1]);
            expected.push(a * c - b * s);
            expected.push(a * s + b * c);
        }
        assert!(same_bits(&bytes_f32(&yb[..4 * n]), &expected), "n {n}");
        assert!(yb[4 * n..].iter().all(|&b| b == 0xAB), "n {n}");
        // A rotation keeps the length of each pair.
        let got = bytes_f32(&yb[..4 * n]);
        for i in 0..n / 2 {
            let before = y[2 * i].hypot(y[2 * i + 1]);
            let after = got[2 * i].hypot(got[2 * i + 1]);
            assert!((before - after).abs() < 1e-5, "n {n} i {i}");
        }
    }
}

#[test]
fn rope_reports_bad_shapes() {
    let libm = std_libm();
    let mut cs = f32_bytes(&[0.0; 4]);
    assert_eq!(
        rope_cache(1.0, 3, 10.0, &mut cs, &libm),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        rope_cache(1.0, 6, 10.0, &mut cs, &libm),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(rope_cache(1.0, 0, 10.0, &mut cs, &libm), Ok(()));
    let mut y = f32_bytes(&[1.0; 4]);
    assert_eq!(rope(&cs, &mut y, 3), Err(KernelError::BadLength));
    assert_eq!(rope(&cs, &mut y, 6), Err(KernelError::OutOfBounds));
    assert_eq!(rope(&cs, &mut y[..8], 4), Err(KernelError::OutOfBounds));
    assert_eq!(
        rope(&cs, &mut y, usize::MAX - 1),
        Err(KernelError::TooLarge)
    );
}
