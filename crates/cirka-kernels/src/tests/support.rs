//! Helpers shared by the tests: a fixed-seed generator and byte conversions.

// Not every helper is used by every test module.
#![allow(dead_code)]

use std::vec::Vec;

/// xorshift64: a tiny deterministic generator (no crates).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }

    pub fn next_u8(&mut self) -> u8 {
        (self.next_u64() >> 40) as u8
    }

    /// Uniform in [-1, 1).
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) / 8_388_608.0 - 1.0
    }

    /// Roughly normal (sum of four uniforms), mean 0.
    pub fn next_normal(&mut self) -> f32 {
        self.next_f32() + self.next_f32() + self.next_f32() + self.next_f32()
    }

    /// Uniform in 0..n (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % (n as u64)) as usize
    }
}

pub fn f32_bytes(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::new();
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

pub fn bytes_f32(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

pub fn random_f32s(rng: &mut Rng, n: usize) -> Vec<f32> {
    (0..n).map(|_| rng.next_f32()).collect()
}

/// u = 2^-24 and gamma_m = m u / (1 - m u) (§7.3).
pub fn gamma(m: usize) -> f64 {
    let u = 2f64.powi(-24);
    (m as f64) * u / (1.0 - (m as f64) * u)
}

/// The value of the f16 with these bits, decoded without the code under
/// test. NaN is not handled.
pub fn ref_f16_value(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let frac = f64::from(h & 0x3ff);
    if exp == 31 {
        return sign * f64::INFINITY;
    }
    if exp == 0 {
        return sign * frac * f64::from_bits(((1023 - 24) as u64) << 52);
    }
    let scale = f64::from_bits(((1023 + exp - 25) as u64) << 52);
    sign * (1024.0 + frac) * scale
}

/// The finite magnitudes of a format in code order, then the value of
/// infinity treated as the next power of two (the rounding of overflow
/// follows from it: the tie between the largest number and that value goes
/// to the even code, which is infinity).
pub fn magnitude_table(last_finite: u16, value: fn(u16) -> f64, inf_value: f64) -> Vec<f64> {
    let mut t: Vec<f64> = (0..=last_finite).map(value).collect();
    t.push(inf_value);
    t
}

/// The code of the entry of `table` nearest to `x` (>= 0, finite), ties to
/// the even code. A value past the last entry is the last code too.
pub fn ref_nearest(table: &[f64], x: f64) -> u16 {
    let i = table.partition_point(|&v| v < x);
    if i == table.len() {
        return (table.len() - 1) as u16;
    }
    if table[i] == x || i == 0 {
        return i as u16;
    }
    let lo = i - 1;
    let below = x - table[lo];
    let above = table[i] - x;
    if below < above {
        lo as u16
    } else if above < below {
        i as u16
    } else if lo.is_multiple_of(2) {
        lo as u16
    } else {
        i as u16
    }
}

/// An independent f32 to f16 rounding (a nearest-value search over all the
/// f16 numbers), for the tests of the scale of the quantized blocks.
pub struct RefF16 {
    table: Vec<f64>,
}

impl RefF16 {
    pub fn new() -> RefF16 {
        RefF16 {
            table: magnitude_table(0x7bff, ref_f16_value, 65536.0),
        }
    }

    /// The f16 bits of a non-NaN `x`.
    pub fn bits(&self, x: f32) -> u16 {
        let sign = if x.is_sign_negative() { 0x8000u16 } else { 0 };
        sign | ref_nearest(&self.table, f64::from(x.abs()))
    }
}
