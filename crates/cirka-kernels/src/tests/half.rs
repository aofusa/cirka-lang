//! f16 and bf16 (19-dense-simd.md §6.1, §9.1).

use std::vec::Vec;

use super::support::Rng;
use crate::half::*;

/// The value of the f16 with these bits, decoded without the code under
/// test. NaN is not handled.
fn ref_f16_value(h: u16) -> f64 {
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
fn magnitude_table(last_finite: u16, value: fn(u16) -> f64, inf_value: f64) -> Vec<f64> {
    let mut t: Vec<f64> = (0..=last_finite).map(value).collect();
    t.push(inf_value);
    t
}

/// The code of the entry of `table` nearest to `x` (>= 0, finite), ties to
/// the even code. A value past the last entry is the last code too.
fn ref_nearest(table: &[f64], x: f64) -> u16 {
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

fn is_f16_nan(h: u16) -> bool {
    (h & 0x7c00) == 0x7c00 && (h & 0x3ff) != 0
}

#[test]
fn every_f16_pattern_converts_to_f32_and_back() {
    for h in 0..=u16::MAX {
        let f = f16_bits_to_f32(h);
        let back = f32_to_f16_bits(f);
        if is_f16_nan(h) {
            assert!(f.is_nan(), "{h:#06x}");
            // A NaN comes back quieted, with its sign and payload.
            assert_eq!(back, h | 0x0200, "{h:#06x}");
        } else {
            assert_eq!(back, h, "{h:#06x}");
            assert_eq!(f.to_bits(), (ref_f16_value(h) as f32).to_bits(), "{h:#06x}");
            assert_eq!(f16_bits_to_f64(h).to_bits(), ref_f16_value(h).to_bits());
        }
    }
}

#[test]
fn f16_nan_widens_quiet_and_keeps_payload() {
    let f = f16_bits_to_f32(0x7c01);
    assert_eq!(f.to_bits(), 0x7fc0_2000);
    let f = f16_bits_to_f32(0xfe05);
    assert_eq!(f.to_bits(), 0xffc0_a000);
}

#[test]
fn f32_to_f16_matches_the_nearest_even_reference_at_the_boundaries() {
    let table = magnitude_table(0x7bff, ref_f16_value, 65536.0);
    let lows = [0u32, 0x0fff, 0x1000, 0x1001, 0x1fff];
    for high in 0u32..(1 << 19) {
        for low in lows {
            let bits = (high << 13) | low;
            let x = f32::from_bits(bits);
            if x.is_nan() {
                continue;
            }
            let sign = if bits >> 31 == 1 { 0x8000u16 } else { 0 };
            let expected = sign | ref_nearest(&table, f64::from(x.abs()));
            let got = f32_to_f16_bits(x);
            assert_eq!(got, expected, "f32 bits {bits:#010x}");
        }
    }
}

#[test]
fn f32_to_f16_edge_values() {
    let cases: [(f32, u16); 16] = [
        (0.0, 0x0000),
        (-0.0, 0x8000),
        (1.0, 0x3c00),
        (-2.0, 0xc000),
        (65504.0, 0x7bff),
        (65519.992_187_5, 0x7bff),
        (65520.0, 0x7c00),
        (1.0e10, 0x7c00),
        (f32::INFINITY, 0x7c00),
        (f32::NEG_INFINITY, 0xfc00),
        (2f32.powi(-14), 0x0400),
        (2f32.powi(-24), 0x0001),
        (2f32.powi(-25), 0x0000),
        (f32::from_bits(2f32.powi(-25).to_bits() + 1), 0x0001),
        (1.0 + 2f32.powi(-11), 0x3c00),
        (1.0 + 3.0 * 2f32.powi(-11), 0x3c02),
    ];
    for (x, expected) in cases {
        assert_eq!(f32_to_f16_bits(x), expected, "{x:e}");
    }
    assert_eq!(
        f32_to_f16_bits(1.0 + 2f32.powi(-11) + 2f32.powi(-23)),
        0x3c01
    );
    // The largest f32 subnormal and the smallest are far below the f16 range.
    assert_eq!(f32_to_f16_bits(f32::from_bits(0x007f_ffff)), 0x0000);
    assert_eq!(f32_to_f16_bits(f32::from_bits(0x8000_0001)), 0x8000);
}

#[test]
fn f32_to_f16_nan_keeps_sign_and_top_payload_bits_and_is_quiet() {
    let cases = [
        (0x7fc0_0000u32, 0x7e00u16),
        (0x7f80_0001, 0x7e00),
        (0xff80_0001, 0xfe00),
        (0xffc0_2000, 0xfe01),
        (0x7fff_ffff, 0x7fff),
        (0x7fc0_4000, 0x7e02),
    ];
    for (bits, expected) in cases {
        let h = f32_to_f16_bits(f32::from_bits(bits));
        assert_eq!(h, expected, "f32 bits {bits:#010x}");
        assert!(is_f16_nan(h));
    }
}

#[test]
fn bf16_matches_the_nearest_even_reference_at_the_boundaries() {
    fn value(h: u16) -> f64 {
        f64::from(f32::from_bits(u32::from(h) << 16))
    }
    let table = magnitude_table(0x7f7f, value, 2f64.powi(128));
    let lows = [0u32, 0x7fff, 0x8000, 0x8001, 0xffff];
    for high in 0u32..(1 << 16) {
        for low in lows {
            let bits = (high << 16) | low;
            let x = f32::from_bits(bits);
            if x.is_nan() {
                continue;
            }
            let sign = if bits >> 31 == 1 { 0x8000u16 } else { 0 };
            let expected = sign | ref_nearest(&table, f64::from(x.abs()));
            assert_eq!(f32_to_bf16_bits(x), expected, "f32 bits {bits:#010x}");
        }
    }
}

#[test]
fn every_bf16_pattern_converts_to_f32_and_back() {
    for h in 0..=u16::MAX {
        let f = bf16_bits_to_f32(h);
        assert_eq!(f.to_bits(), u32::from(h) << 16);
        assert_eq!(bf16_bits_to_f64(h).to_bits(), f64::from(f).to_bits());
        let back = f32_to_bf16_bits(f);
        let is_nan = (h & 0x7f80) == 0x7f80 && (h & 0x7f) != 0;
        if is_nan {
            assert_eq!(back, h | 0x40, "{h:#06x}");
        } else {
            assert_eq!(back, h, "{h:#06x}");
        }
    }
}

#[test]
fn f32_to_bf16_edge_values() {
    let cases: [(f32, u16); 11] = [
        (0.0, 0x0000),
        (-0.0, 0x8000),
        (1.0, 0x3f80),
        (1.0 + 2f32.powi(-8), 0x3f80),
        (1.0 + 3.0 * 2f32.powi(-8), 0x3f82),
        (1.0 + 2f32.powi(-8) + 2f32.powi(-23), 0x3f81),
        (f32::MAX, 0x7f80),
        (f32::MIN, 0xff80),
        (f32::INFINITY, 0x7f80),
        (f32::NEG_INFINITY, 0xff80),
        (-3.5, 0xc060),
    ];
    for (x, expected) in cases {
        assert_eq!(f32_to_bf16_bits(x), expected, "{x:e}");
    }
    // Subnormals are rounded by the same formula, not flushed to zero.
    assert_eq!(f32_to_bf16_bits(f32::from_bits(0x0000_0001)), 0x0000);
    assert_eq!(f32_to_bf16_bits(f32::from_bits(0x0000_8000)), 0x0000);
    assert_eq!(f32_to_bf16_bits(f32::from_bits(0x0000_8001)), 0x0001);
    assert_eq!(f32_to_bf16_bits(f32::from_bits(0x007f_ffff)), 0x0080);
    assert_eq!(f32_to_bf16_bits(f32::from_bits(0x8000_8001)), 0x8001);
}

#[test]
fn f32_to_bf16_nan_is_quiet_and_keeps_the_sign() {
    let cases = [
        (0x7f80_0001u32, 0x7fc0u16),
        (0xff80_0001, 0xffc0),
        (0x7fc0_0000, 0x7fc0),
        (0x7fff_ffff, 0x7fff),
    ];
    for (bits, expected) in cases {
        assert_eq!(
            f32_to_bf16_bits(f32::from_bits(bits)),
            expected,
            "{bits:#010x}"
        );
    }
}

#[test]
fn float_rounds_directly_without_a_double_rounding() {
    // Just above the tie between 0x3c00 and 0x3c01: the f64 value must round
    // up, but through f32 it would first become the tie and round down.
    let x = 1.0 + 2f64.powi(-11) + 2f64.powi(-40);
    assert_eq!(f64_to_f16_bits(x), 0x3c01);
    assert_eq!(f32_to_f16_bits(x as f32), 0x3c00);
    let y = 1.0 + 2f64.powi(-8) + 2f64.powi(-40);
    assert_eq!(f64_to_bf16_bits(y), 0x3f81);
    assert_eq!(f32_to_bf16_bits(y as f32), 0x3f80);
    // Subnormal boundaries.
    assert_eq!(f64_to_f16_bits(2f64.powi(-25)), 0x0000);
    assert_eq!(
        f64_to_f16_bits(2f64.powi(-25) * (1.0 + 2f64.powi(-40))),
        0x0001
    );
    assert_eq!(f64_to_f16_bits(-2f64.powi(-24)), 0x8001);
    assert_eq!(f64_to_bf16_bits(2f64.powi(-134)), 0x0000);
    assert_eq!(
        f64_to_bf16_bits(2f64.powi(-134) * (1.0 + 2f64.powi(-40))),
        0x0001
    );
    // Overflow, zero and the f64 subnormals.
    assert_eq!(f64_to_f16_bits(65520.0), 0x7c00);
    assert_eq!(f64_to_f16_bits(65519.999), 0x7bff);
    assert_eq!(f64_to_f16_bits(1e300), 0x7c00);
    assert_eq!(f64_to_f16_bits(-1e300), 0xfc00);
    assert_eq!(f64_to_f16_bits(1e-300), 0x0000);
    assert_eq!(f64_to_f16_bits(f64::from_bits(1)), 0x0000);
    assert_eq!(f64_to_f16_bits(-0.0), 0x8000);
    assert_eq!(f64_to_bf16_bits(1e300), 0x7f80);
    assert_eq!(f64_to_bf16_bits(1e-300), 0x0000);
    assert_eq!(f64_to_bf16_bits(-0.0), 0x8000);
    assert_eq!(f64_to_bf16_bits(f64::from(f32::MAX)), 0x7f80);
    assert_eq!(f64_to_bf16_bits(f64::INFINITY), 0x7f80);
    assert_eq!(f64_to_f16_bits(f64::NEG_INFINITY), 0xfc00);
}

#[test]
fn float_nan_is_quiet_and_keeps_sign_and_top_payload_bits() {
    assert_eq!(
        f64_to_f16_bits(f64::from_bits(0x7ff8_0000_0000_0000)),
        0x7e00
    );
    assert_eq!(
        f64_to_f16_bits(f64::from_bits(0x7ff0_0000_0000_0001)),
        0x7e00
    );
    assert_eq!(
        f64_to_f16_bits(f64::from_bits(0xfff0_0400_0000_0000)),
        0xfe01
    );
    assert_eq!(
        f64_to_bf16_bits(f64::from_bits(0x7ff8_0000_0000_0000)),
        0x7fc0
    );
    assert_eq!(
        f64_to_bf16_bits(f64::from_bits(0xfff0_0000_0000_0001)),
        0xffc0
    );
    assert_eq!(
        f64_to_bf16_bits(f64::from_bits(0x7ff2_0000_0000_0000)),
        0x7fd0
    );
}

#[test]
fn float_rounding_agrees_with_the_f32_rounding_on_f32_values() {
    let mut rng = Rng::new(0x1234_5678_9abc_def0);
    for _ in 0..200_000 {
        let x = f32::from_bits(rng.next_u32());
        if x.is_nan() {
            continue;
        }
        let d = f64::from(x);
        assert_eq!(
            f64_to_f16_bits(d),
            f32_to_f16_bits(x),
            "{:#010x}",
            x.to_bits()
        );
        assert_eq!(
            f64_to_bf16_bits(d),
            f32_to_bf16_bits(x),
            "{:#010x}",
            x.to_bits()
        );
    }
    // Values of the f16 range, where most of the rounding happens.
    for _ in 0..200_000 {
        let x = rng.next_f32() * 70000.0;
        let d = f64::from(x);
        assert_eq!(f64_to_f16_bits(d), f32_to_f16_bits(x));
        assert_eq!(f64_to_bf16_bits(d), f32_to_bf16_bits(x));
    }
}

#[test]
fn int_wraps_to_the_low_bits() {
    assert_eq!(wrap_i8(127), 127);
    assert_eq!(wrap_i8(128), -128);
    assert_eq!(wrap_i8(200), -56);
    assert_eq!(wrap_i8(-129), 127);
    assert_eq!(wrap_u8(-1), 255);
    assert_eq!(wrap_u8(256), 0);
    assert_eq!(wrap_u8(300), 44);
    assert_eq!(wrap_i32((1i64 << 32) + 5), 5);
    assert_eq!(wrap_i32(i64::from(i32::MAX) + 1), i32::MIN);
    assert_eq!(wrap_i32(-1), -1);
}
