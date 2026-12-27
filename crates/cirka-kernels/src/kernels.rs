//! The scalar reference kernels (19-dense-simd.md §7).
//!
//! These are the definitions: the SIMD kernels of the runtime must match
//! them bit for bit where §7.2 says so, and within the bounds of §7.3
//! elsewhere. Arrays are little-endian byte slices (see the crate docs);
//! `n`, `rows`, `cols` and the like are element counts, and a leading
//! dimension (`lda`, ...) is the distance between rows in elements. Every
//! function checks its arguments first and returns a [`KernelError`] for a
//! bad shape, a short slice or an unsupported element kind; none panics.
//!
//! Summation order (§7.2): a long f32 sum, and the f64 sums of `rmsnorm` and
//! `softmax`, add element `i` to partial sum `i mod 16` and then combine
//! them as `s[k] += s[k + 8]`, `s[k] += s[k + 4]`, `s[k] += s[k + 2]`,
//! `s[0] += s[1]`. A multiplication and the addition after it are two
//! operations here (no fused multiply-add).

use crate::bytes::{
    f32_prefix, f32_prefix_mut, kind_prefix, load_f32, load_f32_at, load_u16, store_f32,
    store_f32_at,
};
use crate::error::KernelError;
use crate::half::f16_bits_to_f32;
use crate::kind::{BLOCK_ELEMS, ElemKind, Q8_0_BLOCK_BYTES};
use crate::math::exp_f32;

/// The block length of `gemm` along `k` (§7.4). Part of the definition: it
/// changes how the sums round.
pub const GEMM_KC: usize = 256;

/// Combines 16 partial sums as §7.2 prescribes.
pub fn reduce16_f32(mut s: [f32; 16]) -> f32 {
    for k in 0..8 {
        s[k] += s[k + 8];
    }
    for k in 0..4 {
        s[k] += s[k + 4];
    }
    for k in 0..2 {
        s[k] += s[k + 2];
    }
    s[0] += s[1];
    s[0]
}

/// Combines 16 partial sums as §7.2 prescribes (f64).
pub fn reduce16_f64(mut s: [f64; 16]) -> f64 {
    for k in 0..8 {
        s[k] += s[k + 8];
    }
    for k in 0..4 {
        s[k] += s[k + 4];
    }
    for k in 0..2 {
        s[k] += s[k + 2];
    }
    s[0] += s[1];
    s[0]
}

/// The sum of `term(0) .. term(n - 1)` in the order of §7.2.
fn sum16_f32(n: usize, term: impl Fn(usize) -> f32) -> f32 {
    let mut s = [0.0f32; 16];
    for i in 0..n {
        s[i & 15] += term(i);
    }
    reduce16_f32(s)
}

/// The dot product of two equally long f32 byte slices, in the order of §7.2.
fn dot_f32_bytes(xs: &[u8], ys: &[u8]) -> f32 {
    let mut s = [0.0f32; 16];
    let ychunks = ys.as_chunks::<4>().0;
    for (i, (xc, yc)) in xs.as_chunks::<4>().0.iter().zip(ychunks).enumerate() {
        s[i & 15] += load_f32(xc) * load_f32(yc);
    }
    reduce16_f32(s)
}

/// The signed byte `j` of the quantized values `q` (0 if outside).
fn q8_at(q: &[u8], j: usize) -> i32 {
    q.get(j).map_or(0, |&v| i32::from(v as i8))
}

/// The exact integer sum of a block of `Q4_0` weights times a block of
/// `Q8_0` activations (§7.5), for any bytes.
fn block_sum_q4_0_q8_0(x: &[u8], y: &[u8]) -> i32 {
    let xq = x.get(2..).unwrap_or(&[]);
    let yq = y.get(2..).unwrap_or(&[]);
    let mut sum = 0i32;
    for (j, &byte) in xq.iter().enumerate().take(BLOCK_ELEMS / 2) {
        let lo = i32::from(byte & 0x0f) - 8;
        let hi = i32::from(byte >> 4) - 8;
        sum += lo * q8_at(yq, j) + hi * q8_at(yq, j + BLOCK_ELEMS / 2);
    }
    sum
}

/// The exact integer sum of two blocks of `Q8_0` values (§7.5), for any
/// bytes.
fn block_sum_q8_0_q8_0(x: &[u8], y: &[u8]) -> i32 {
    let xq = x.get(2..).unwrap_or(&[]);
    let yq = y.get(2..).unwrap_or(&[]);
    let mut sum = 0i32;
    for (&a, &b) in xq.iter().zip(yq).take(BLOCK_ELEMS) {
        sum += i32::from(a as i8) * i32::from(b as i8);
    }
    sum
}

/// The dot product of whole blocks: `f32(S_b) * (dx_b * dy_b)` added in block
/// order into one f32 (§7.5). `xs` holds `kx` blocks, `ys` `Q8_0` blocks.
fn dot_quant_bytes(kx: ElemKind, xs: &[u8], ys: &[u8]) -> f32 {
    let mut acc = 0.0f32;
    for (xb, yb) in xs
        .chunks_exact(kx.unit_bytes())
        .zip(ys.as_chunks::<Q8_0_BLOCK_BYTES>().0.iter())
    {
        let sum = if kx == ElemKind::Q4_0 {
            block_sum_q4_0_q8_0(xb, yb)
        } else {
            block_sum_q8_0_q8_0(xb, yb)
        };
        let dx = f16_bits_to_f32(load_u16(xb));
        let dy = f16_bits_to_f32(load_u16(yb));
        acc += (sum as f32) * (dx * dy);
    }
    acc
}

/// Σ xᵢyᵢ of two f32 vectors (§7.1), summed in the order of §7.2.
pub fn dot_f32(x: &[u8], y: &[u8], n: usize) -> Result<f32, KernelError> {
    let xs = f32_prefix(x, n)?;
    let ys = f32_prefix(y, n)?;
    Ok(dot_f32_bytes(xs, ys))
}

/// The dot product of `n` weights `x` of kind `kx` (`F32`, `Q4_0` or
/// `Q8_0`) and `n` values `y` (`F32` for `F32`, else `Q8_0`) (§7.1, §7.5).
///
/// For `F32` the order is that of §7.2. For the quantized kinds the integer
/// sum of each block is exact for every byte (a value of -128 included) and
/// `f32(S_b) * (dx_b * dy_b)` is added block by block into one f32.
///
/// Errors: `WrongElem` for any other pair of kinds, `BadLength` if a
/// quantized `n` is not a multiple of 32, `OutOfBounds` for a short slice.
pub fn dot(kx: ElemKind, x: &[u8], ky: ElemKind, y: &[u8], n: usize) -> Result<f32, KernelError> {
    match (kx, ky) {
        (ElemKind::F32, ElemKind::F32) => dot_f32(x, y, n),
        (ElemKind::Q4_0 | ElemKind::Q8_0, ElemKind::Q8_0) => {
            let xs = kind_prefix(kx, x, n)?;
            let ys = kind_prefix(ky, y, n)?;
            Ok(dot_quant_bytes(kx, xs, ys))
        }
        _ => Err(KernelError::WrongElem),
    }
}

/// The dot product of `Q4_0` weights and `Q8_0` activations (see [`dot`]).
pub fn dot_q4_0_q8_0(x: &[u8], y: &[u8], n: usize) -> Result<f32, KernelError> {
    dot(ElemKind::Q4_0, x, ElemKind::Q8_0, y, n)
}

/// The dot product of `Q8_0` weights and `Q8_0` activations (see [`dot`]).
pub fn dot_q8_0_q8_0(x: &[u8], y: &[u8], n: usize) -> Result<f32, KernelError> {
    dot(ElemKind::Q8_0, x, ElemKind::Q8_0, y, n)
}

/// `y[i] = f(x[i], y[i])` over `n` f32 elements.
fn zip_map(
    x: &[u8],
    y: &mut [u8],
    n: usize,
    f: impl Fn(f32, f32) -> f32,
) -> Result<(), KernelError> {
    let xs = f32_prefix(x, n)?;
    let ys = f32_prefix_mut(y, n)?;
    for (xc, yc) in xs
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ys.as_chunks_mut::<4>().0.iter_mut())
    {
        let v = f(load_f32(xc), load_f32(yc));
        store_f32(yc, v);
    }
    Ok(())
}

/// yᵢ ← yᵢ + α·xᵢ (§7.1), with the multiplication and the addition rounded
/// separately.
pub fn axpy(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    zip_map(x, y, n, |a, b| b + alpha * a)
}

/// yᵢ ← α·xᵢ (§7.1).
pub fn scale(alpha: f32, x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    zip_map(x, y, n, |a, _| alpha * a)
}

/// yᵢ ← yᵢ + xᵢ (§7.1).
pub fn add(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    zip_map(x, y, n, |a, b| b + a)
}

/// yᵢ ← yᵢ·xᵢ (§7.1).
pub fn mul(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    zip_map(x, y, n, |a, b| b * a)
}

/// The elements `(rows - 1) * ld + cols` that a `rows x cols` row-major
/// matrix with row distance `ld` spans; 0 for an empty matrix.
///
/// Errors: `ShapeMismatch` if `ld < cols`, `TooLarge` on overflow.
fn matrix_extent(rows: usize, cols: usize, ld: usize) -> Result<usize, KernelError> {
    if rows == 0 || cols == 0 {
        return Ok(0);
    }
    if ld < cols {
        return Err(KernelError::ShapeMismatch);
    }
    (rows - 1)
        .checked_mul(ld)
        .and_then(|v| v.checked_add(cols))
        .ok_or(KernelError::TooLarge)
}

/// The bytes of an f32 matrix at the start of `b`.
fn f32_matrix(b: &[u8], rows: usize, cols: usize, ld: usize) -> Result<&[u8], KernelError> {
    f32_prefix(b, matrix_extent(rows, cols, ld)?)
}

/// The bytes of an f32 matrix at the start of `b`.
fn f32_matrix_mut(
    b: &mut [u8],
    rows: usize,
    cols: usize,
    ld: usize,
) -> Result<&mut [u8], KernelError> {
    f32_prefix_mut(b, matrix_extent(rows, cols, ld)?)
}

/// The bytes of the weight matrix of `gemv`: `F32`, `Q4_0` or `Q8_0`. For a
/// quantized kind every row must start at a block, so `cols` and `ld` must be
/// multiples of 32.
fn weight_matrix(
    kind: ElemKind,
    a: &[u8],
    rows: usize,
    cols: usize,
    ld: usize,
) -> Result<&[u8], KernelError> {
    match kind {
        ElemKind::F32 => f32_matrix(a, rows, cols, ld),
        ElemKind::Q4_0 | ElemKind::Q8_0 => {
            if rows > 0
                && cols > 0
                && (!cols.is_multiple_of(BLOCK_ELEMS) || !ld.is_multiple_of(BLOCK_ELEMS))
            {
                return Err(KernelError::BadLength);
            }
            kind_prefix(kind, a, matrix_extent(rows, cols, ld)?)
        }
        _ => Err(KernelError::WrongElem),
    }
}

/// The bytes of row `row` (`cols` elements) of a matrix of `kind` whose rows
/// are `ld` elements apart; empty if the row is not inside `a`.
fn row_bytes(a: &[u8], kind: ElemKind, row: usize, ld: usize, cols: usize) -> &[u8] {
    let units = row
        .checked_mul(ld)
        .map(|e| e / kind.unit_len())
        .and_then(|u| u.checked_mul(kind.unit_bytes()));
    let len = cols / kind.unit_len() * kind.unit_bytes();
    let row = units.and_then(|s| a.get(s..s.checked_add(len)?));
    row.unwrap_or(&[])
}

/// `alpha * s`, plus `beta * old` unless `beta` is 0 (then `old` is not read).
fn scaled_sum(alpha: f32, s: f32, beta: f32, old: impl FnOnce() -> f32) -> f32 {
    if beta == 0.0 {
        alpha * s
    } else {
        alpha * s + beta * old()
    }
}

/// y ← α·op(A)·x + β·y (§7.1), where A is a `rows x cols` row-major matrix
/// with row distance `lda` (in elements) and `op(A)` is A, or its transpose
/// if `trans`. With `trans` false `x` has `cols` elements and `y` `rows`;
/// with `trans` true `x` has `rows` and `y` `cols`. If `beta` is 0, `y` is
/// not read.
///
/// `a_kind` is `F32`, or `Q4_0`/`Q8_0` (weights; then `x` is `Q8_0` and
/// `trans` must be false, and `cols` and `lda` multiples of 32). Each output
/// is `α·s + β·y` where `s` is the dot product of the row (or, transposed,
/// the column) with `x` as [`dot`] defines it; a transposed sum runs over the
/// rows in the order of §7.2.
///
/// Errors: `WrongElem` (other kinds, or a quantized `trans`), `BadLength`,
/// `ShapeMismatch` (`lda < cols`), `TooLarge`, `OutOfBounds`.
pub fn gemv(
    trans: bool,
    rows: usize,
    cols: usize,
    alpha: f32,
    a_kind: ElemKind,
    a: &[u8],
    lda: usize,
    x: &[u8],
    beta: f32,
    y: &mut [u8],
) -> Result<(), KernelError> {
    let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
    let quantized = a_kind.is_quantized();
    if quantized && trans {
        return Err(KernelError::WrongElem);
    }
    let a = weight_matrix(a_kind, a, rows, cols, lda)?;
    let xs = if quantized {
        kind_prefix(ElemKind::Q8_0, x, xn)?
    } else {
        f32_prefix(x, xn)?
    };
    let ys = f32_prefix_mut(y, yn)?;
    for j in 0..yn {
        let s = if quantized {
            dot_quant_bytes(a_kind, row_bytes(a, a_kind, j, lda, cols), xs)
        } else if trans {
            sum16_f32(rows, |i| {
                load_f32_at(a, i.wrapping_mul(lda).wrapping_add(j)) * load_f32_at(xs, i)
            })
        } else {
            dot_f32_bytes(row_bytes(a, a_kind, j, lda, cols), xs)
        };
        let v = scaled_sum(alpha, s, beta, || load_f32_at(ys, j));
        store_f32_at(ys, j, v);
    }
    Ok(())
}

/// C ← α·op(A)·op(B) + β·C (§7.1, §7.4) for f32 matrices. `op(A)` is `m x k`
/// and `op(B)` is `k x n`; a matrix stored transposed (`ta`, `tb`) is
/// `k x m` (or `n x k`) in memory. All are row-major with row distances
/// `lda`, `ldb` and `ldc` in elements. If `beta` is 0, `C` is not read.
///
/// Element `(i, j)` is defined by splitting `k` into blocks of [`GEMM_KC`]:
/// `s_b` is the sum over the block in the order of `k` (from 0, one product
/// and one addition each); the first block gives `α·s₀ + β·c` (`α·s₀` if
/// `beta` is 0) and every later block `c + α·s_b`. If `k` is 0 the element
/// becomes `β·c` (0 if `beta` is 0).
///
/// If `m` or `n` is 0 the call returns right after the checks, whatever the
/// other sizes are, and `C` is untouched.
///
/// Errors: `ShapeMismatch` for a row distance below the row length,
/// `TooLarge`, `OutOfBounds`.
pub fn gemm(
    ta: bool,
    tb: bool,
    m: usize,
    n: usize,
    k: usize,
    alpha: f32,
    a: &[u8],
    lda: usize,
    b: &[u8],
    ldb: usize,
    beta: f32,
    c: &mut [u8],
    ldc: usize,
) -> Result<(), KernelError> {
    let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
    let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
    let a = f32_matrix(a, a_rows, a_cols, lda)?;
    let b = f32_matrix(b, b_rows, b_cols, ldb)?;
    let c = f32_matrix_mut(c, m, n, ldc)?;
    if m == 0 || n == 0 {
        // Nothing to write. The checks above do not bound `m` when `n` or `k`
        // is 0, so the loops below must not run.
        return Ok(());
    }
    for i in 0..m {
        for j in 0..n {
            let old = || load_f32_at(c, i * ldc + j);
            let v = if k == 0 {
                if beta == 0.0 { 0.0 } else { beta * old() }
            } else {
                let mut acc = 0.0f32;
                let mut start = 0;
                while start < k {
                    let end = start.saturating_add(GEMM_KC).min(k);
                    let mut s = 0.0f32;
                    for kk in start..end {
                        let ai = if ta { kk * lda + i } else { i * lda + kk };
                        let bj = if tb { j * ldb + kk } else { kk * ldb + j };
                        s += load_f32_at(a, ai) * load_f32_at(b, bj);
                    }
                    acc = if start == 0 {
                        scaled_sum(alpha, s, beta, old)
                    } else {
                        acc + alpha * s
                    };
                    start = end;
                }
                acc
            };
            store_f32_at(c, i * ldc + j, v);
        }
    }
    Ok(())
}

/// yᵢ ← (xᵢ·s)·wᵢ with `s = 1 / sqrt(mean + eps)` and `mean = f32(Σ xᵢ² / n)`
/// (§7.1). The sum is in f64 (each square is exact), in the order of §7.2.
/// `sqrt` must be the correctly rounded f32 square root; it is a parameter
/// because this crate has no libm (§7.6). `n = 0` does nothing.
pub fn rmsnorm(
    x: &[u8],
    w: &[u8],
    eps: f32,
    y: &mut [u8],
    n: usize,
    sqrt: fn(f32) -> f32,
) -> Result<(), KernelError> {
    let xs = f32_prefix(x, n)?;
    let ws = f32_prefix(w, n)?;
    let ys = f32_prefix_mut(y, n)?;
    if n == 0 {
        return Ok(());
    }
    let mut s = [0.0f64; 16];
    for (i, c) in xs.as_chunks::<4>().0.iter().enumerate() {
        let v = f64::from(load_f32(c));
        s[i & 15] += v * v;
    }
    let mean = (reduce16_f64(s) / n as f64) as f32;
    let scale = 1.0f32 / sqrt(mean + eps);
    for ((xc, wc), yc) in xs
        .as_chunks::<4>()
        .0
        .iter()
        .zip(ws.as_chunks::<4>().0.iter())
        .zip(ys.as_chunks_mut::<4>().0.iter_mut())
    {
        store_f32(yc, (load_f32(xc) * scale) * load_f32(wc));
    }
    Ok(())
}

/// yᵢ ← eᵢ · f32(1 / Σ eᵢ) with `m = max xᵢ` and `eᵢ = exp(xᵢ - m)` (§7.1).
/// The `exp` is [`exp_f32`], and the sum is in f64 in the order of §7.2. A
/// NaN or +∞ in the input, or an input of only -∞, gives NaN everywhere
/// (`+∞ - max` and `-∞ - (-∞)` are NaN). `n = 0` does nothing.
pub fn softmax(x: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    let xs = f32_prefix(x, n)?;
    let ys = f32_prefix_mut(y, n)?;
    if n == 0 {
        return Ok(());
    }
    let mut max = f32::NEG_INFINITY;
    for c in xs.as_chunks::<4>().0.iter() {
        let v = load_f32(c);
        if v > max {
            max = v;
        }
    }
    let mut s = [0.0f64; 16];
    let ychunks = ys.as_chunks_mut::<4>().0.iter_mut();
    for (i, (xc, yc)) in xs.as_chunks::<4>().0.iter().zip(ychunks).enumerate() {
        let e = exp_f32(load_f32(xc) - max);
        store_f32(yc, e);
        s[i & 15] += f64::from(e);
    }
    let inv = (1.0f64 / reduce16_f64(s)) as f32;
    for yc in ys.as_chunks_mut::<4>().0.iter_mut() {
        let v = load_f32(yc) * inv;
        store_f32(yc, v);
    }
    Ok(())
}

/// The libm functions `rope_cache` needs, supplied by the caller (§7.6): the
/// runtime passes the C library's, the interpreter the standard library's.
#[derive(Clone, Copy)]
pub struct LibmF32 {
    pub powf: fn(f32, f32) -> f32,
    pub cosf: fn(f32) -> f32,
    pub sinf: fn(f32) -> f32,
}

/// The rotation table of a position (§7.1, §7.6): with `θ₀ = pos` and
/// `θᵢ₊₁ = θᵢ · powf(base, -2 / d)`, the pair `i` of `cs` is `cos θᵢ` and
/// `sin θᵢ` (the plain RoPE of GGML's `ggml_rope_cache_init`, without YaRN).
/// `cs` holds `d` f32 values for the `d / 2` pairs.
///
/// Errors: `BadLength` for an odd `d`, `OutOfBounds` for a short `cs`.
pub fn rope_cache(
    pos: f32,
    d: usize,
    base: f32,
    cs: &mut [u8],
    libm: &LibmF32,
) -> Result<(), KernelError> {
    if !d.is_multiple_of(2) {
        return Err(KernelError::BadLength);
    }
    let out = f32_prefix_mut(cs, d)?;
    if d == 0 {
        return Ok(());
    }
    let theta_scale = (libm.powf)(base, -2.0f32 / d as f32);
    let mut theta = pos;
    for pair in out.as_chunks_mut::<8>().0.iter_mut() {
        let (cos_part, sin_part) = pair.split_at_mut(4);
        store_f32(cos_part, (libm.cosf)(theta));
        store_f32(sin_part, (libm.sinf)(theta));
        theta *= theta_scale;
    }
    Ok(())
}

/// Rotates the `n / 2` pairs of `y` in place with the table `cs` of
/// [`rope_cache`] (§7.1): `(a, b) ← (a·c - b·s, a·s + b·c)`.
///
/// Errors: `BadLength` for an odd `n`, `OutOfBounds` for a short slice.
pub fn rope(cs: &[u8], y: &mut [u8], n: usize) -> Result<(), KernelError> {
    if !n.is_multiple_of(2) {
        return Err(KernelError::BadLength);
    }
    let cs = f32_prefix(cs, n)?;
    let ys = f32_prefix_mut(y, n)?;
    for (cc, yc) in cs
        .as_chunks::<8>()
        .0
        .iter()
        .zip(ys.as_chunks_mut::<8>().0.iter_mut())
    {
        let (c_part, s_part) = cc.split_at(4);
        let (c, s) = (load_f32(c_part), load_f32(s_part));
        let (a_part, b_part) = yc.split_at_mut(4);
        let (a, b) = (load_f32(a_part), load_f32(b_part));
        store_f32(a_part, a * c - b * s);
        store_f32(b_part, a * s + b * c);
    }
    Ok(())
}
