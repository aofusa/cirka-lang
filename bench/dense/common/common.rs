// The parts shared by the Rust versions of bench/dense (19-dense-simd.md
// §10): the inputs, the checksum, the measurement and its line, and the
// pieces of the kernels that several programs use (the order of the sums
// of §7.2, f16, and GGML's Q4_0 and Q8_0 blocks). Included with
// `#[path = "../../common/common.rs"] mod common;`. common.h is the same in
// C, and each main.cirka repeats the generator and the checksum.
#![allow(dead_code)]

use std::hint::black_box;
use std::time::Instant;

/// Input value `i` of the stream `s`: ((3i + s) mod 5 - 2) / 4, a small
/// binary fraction, so that sums of products are exact in any order.
pub fn gen(i: usize, s: usize) -> f32 {
    (((3 * i + s) % 5) as f32 - 2.0) / 4.0
}

/// Activation `i` of the stream `s` for the quantized benchmark: q / 256
/// with q = -127 where the stream has its -2, else 32 times its value. Every
/// block of 32 holds a -127, so the Q8_0 scale is exactly 1/256.
pub fn act(i: usize, s: usize) -> f32 {
    let r = (3 * i + s) % 5;
    if r == 0 {
        -127.0 / 256.0
    } else {
        (32 * (r as i64 - 2)) as f32 / 256.0
    }
}

/// `n` values of the stream `s`.
pub fn input(n: usize, s: usize) -> Vec<f32> {
    (0..n).map(|i| gen(i, s)).collect()
}

/// Rounds half away from zero (the same formula in every language).
pub fn rnd(v: f64) -> i64 {
    if v >= 0.0 {
        (v + 0.5) as i64
    } else {
        -((0.5 - v) as i64)
    }
}

/// Σ ((i mod 1009) + 1) * rnd(y[i] * scale): the checksum of an output.
pub fn checksum(y: &[f32], scale: f64) -> i64 {
    let mut acc = 0i64;
    for (i, &v) in y.iter().enumerate() {
        acc += (i % 1009 + 1) as i64 * rnd(f64::from(v) * scale);
    }
    acc
}

/// Whether the program was started for the check (`check`) rather than for
/// a measurement (any other argument, or none).
pub fn check_mode() -> bool {
    std::env::args().nth(1).as_deref() == Some("check")
}

/// The time in ns of `body(calls)`, and the checksum of the output it
/// returns. The clock is read before the calls and right after them; the
/// checksum is computed after the second reading, so that it is not part of
/// the time (19-dense-simd.md §10.3).
fn timed<O, F: FnMut(u64) -> O, G: Fn(&O) -> i64>(
    calls: u64,
    body: &mut F,
    sum: &G,
) -> (u64, i64) {
    let t0 = Instant::now();
    let out = black_box(body(black_box(calls)));
    let t = t0.elapsed().as_nanos() as u64;
    (t, sum(&out))
}

/// Measures `body` (19-dense-simd.md §10.3) and prints the line that
/// run.sh parses: the calls doubled from `calls0` until one measurement
/// takes at least 0.2 s (`t_half` is the time of the last measurement that
/// took less, that is of half the calls; `none` when `calls0` was
/// enough), then 5 measurements of that many calls. `body(calls)` runs the
/// calls and returns the output it kept; `sum` is the checksum of that output.
pub fn measure<O, F: FnMut(u64) -> O, G: Fn(&O) -> i64>(
    bench: &str,
    size: &str,
    flops: u64,
    kernel: &str,
    calls0: u64,
    mut body: F,
    sum: G,
) {
    let mut calls = calls0;
    let mut t_half = String::from("none");
    loop {
        let t = timed(calls, &mut body, &sum).0;
        if t >= 200_000_000 {
            break;
        }
        t_half = t.to_string();
        calls *= 2;
    }
    let mut ts = Vec::new();
    let mut last_sum = 0;
    for _ in 0..5 {
        let (t, s) = timed(calls, &mut body, &sum);
        ts.push(t);
        last_sum = s;
    }
    ts.sort();
    println!(
        "bench={} size={} calls={} t_med={} t_min={} t_max={} t_half={} flops={} sum={} kernel={}",
        bench, size, calls, ts[2], ts[0], ts[4], t_half, flops, last_sum, kernel
    );
}

/// Combines 16 partial sums in the order of §7.2.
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
    s[0] + s[1]
}

/// The same in f64.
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
    s[0] + s[1]
}

/// f32 to f16, nearest even (subnormals and infinity included).
pub fn f32_to_f16(x: f32) -> u16 {
    let b = x.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let frac = b & 0x7f_ffff;
    if exp == 0xff {
        let nan = if frac != 0 { 0x200 | (frac >> 13) as u16 } else { 0 };
        return sign | 0x7c00 | nan;
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = frac | 0x80_0000;
        let shift = (14 - e) as u32;
        let mut q = m >> shift;
        let rem = m & ((1 << shift) - 1);
        let half = 1 << (shift - 1);
        if rem > half || (rem == half && (q & 1) == 1) {
            q += 1;
        }
        return sign | q as u16;
    }
    let mut h = ((e as u32) << 10) | (frac >> 13);
    let rem = frac & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && (h & 1) == 1) {
        h += 1;
    }
    sign | h as u16
}

/// f16 to f32, exact.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = (u32::from(h) & 0x8000) << 16;
    let exp = u32::from((h >> 10) & 0x1f);
    let frac = u32::from(h & 0x3ff);
    if exp == 0 {
        let v = frac as f32 * (1.0 / 16_777_216.0);
        return f32::from_bits(v.to_bits() | sign);
    }
    if exp == 31 {
        return f32::from_bits(sign | 0x7f80_0000 | (frac << 13));
    }
    f32::from_bits(sign | ((exp + 112) << 23) | (frac << 13))
}

/// GGML's `block_q4_0`: the scale, then 16 bytes of two values each.
#[derive(Clone, Copy)]
pub struct BlockQ4 {
    pub d: u16,
    pub qs: [u8; 16],
}

/// GGML's `block_q8_0`: the scale, then 32 signed values.
#[derive(Clone, Copy)]
pub struct BlockQ8 {
    pub d: u16,
    pub qs: [i8; 32],
}

/// `quantize_row_q4_0_ref` of GGML (19-dense-simd.md §6.3).
pub fn quantize_q4_0(x: &[f32], out: &mut [BlockQ4]) {
    for (xb, ob) in x.chunks_exact(32).zip(out.iter_mut()) {
        let mut amax = 0.0f32;
        let mut max = 0.0f32;
        for &v in xb {
            if amax < v.abs() {
                amax = v.abs();
                max = v;
            }
        }
        let d = max / -8.0;
        let id = if d != 0.0 { 1.0 / d } else { 0.0 };
        ob.d = f32_to_f16(d);
        for j in 0..16 {
            let x0 = xb[j] * id;
            let x1 = xb[j + 16] * id;
            let xi0 = ((x0 + 8.5) as i8).min(15) as u8;
            let xi1 = ((x1 + 8.5) as i8).min(15) as u8;
            ob.qs[j] = xi0 | (xi1 << 4);
        }
    }
}

/// `quantize_row_q8_0_ref` of GGML (19-dense-simd.md §6.3).
pub fn quantize_q8_0(x: &[f32], out: &mut [BlockQ8]) {
    for (xb, ob) in x.chunks_exact(32).zip(out.iter_mut()) {
        let mut amax = 0.0f32;
        for &v in xb {
            let a = v.abs();
            amax = if amax > a { amax } else { a };
        }
        let d = amax / 127.0;
        let id = if d != 0.0 { 1.0 / d } else { 0.0 };
        ob.d = f32_to_f16(d);
        for j in 0..32 {
            ob.qs[j] = (xb[j] * id).round() as i8;
        }
    }
}

/// The generic `ggml_vec_dot_q4_0_q8_0` of GGML (19-dense-simd.md §7.5).
pub fn dot_q4_0_q8_0(x: &[BlockQ4], y: &[BlockQ8]) -> f32 {
    let mut sumf = 0.0f32;
    for (xb, yb) in x.iter().zip(y) {
        let mut sumi0 = 0i32;
        let mut sumi1 = 0i32;
        for j in 0..16 {
            let v0 = i32::from(xb.qs[j] & 0x0f) - 8;
            let v1 = i32::from(xb.qs[j] >> 4) - 8;
            sumi0 += v0 * i32::from(yb.qs[j]);
            sumi1 += v1 * i32::from(yb.qs[j + 16]);
        }
        let sumi = sumi0 + sumi1;
        sumf += sumi as f32 * (f16_to_f32(xb.d) * f16_to_f32(yb.d));
    }
    sumf
}
