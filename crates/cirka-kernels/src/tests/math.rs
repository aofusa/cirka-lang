//! The crate's `exp` (19-dense-simd.md §7.6, §9.1).

use crate::math::exp_f32;

/// The distance in units in the last place between two non-negative floats.
fn ulps(a: f32, b: f32) -> u32 {
    a.to_bits().abs_diff(b.to_bits())
}

#[test]
fn exp_is_within_two_ulps_of_the_f64_exp_over_the_whole_range() {
    let mut worst = 0;
    // From below the zero limit to above the infinity limit, in small steps.
    let steps = 400_000;
    for i in 0..=steps {
        let x = -105.0 + 195.0 * (i as f32) / (steps as f32);
        let reference = (f64::from(x).exp()) as f32;
        let got = exp_f32(x);
        let d = ulps(got, reference);
        worst = worst.max(d);
        assert!(d <= 2, "exp({x}) = {got:e}, expected {reference:e}");
    }
    assert!(worst <= 2);
}

#[test]
fn exp_special_values() {
    assert_eq!(exp_f32(0.0).to_bits(), 1.0f32.to_bits());
    assert_eq!(exp_f32(-0.0).to_bits(), 1.0f32.to_bits());
    assert!(exp_f32(f32::NAN).is_nan());
    assert_eq!(exp_f32(f32::INFINITY), f32::INFINITY);
    assert_eq!(exp_f32(f32::NEG_INFINITY), 0.0);
    assert_eq!(exp_f32(88.8), f32::INFINITY);
    assert_eq!(exp_f32(1000.0), f32::INFINITY);
    assert_eq!(exp_f32(-104.0), 0.0);
    assert_eq!(exp_f32(-1000.0), 0.0);
    // Just inside the limits.
    let top = exp_f32(88.72283);
    assert!(top.is_finite() && top > 3.4e38);
    let low = exp_f32(-103.0);
    assert!(low > 0.0 && low < f32::MIN_POSITIVE);
    // e itself.
    assert!(ulps(exp_f32(1.0), core::f32::consts::E) <= 1);
}

#[test]
fn exp_results_in_the_subnormal_range_are_rounded_once() {
    for i in 0..2000 {
        let x = -87.4 - 16.0 * (i as f32) / 2000.0;
        let reference = (f64::from(x).exp()) as f32;
        let got = exp_f32(x);
        assert!(
            ulps(got, reference) <= 2,
            "exp({x}) = {got:e}, expected {reference:e}"
        );
    }
}

#[test]
fn exp_is_monotone_on_a_fine_grid() {
    let mut previous = 0.0f32;
    for i in 0..100_000 {
        let x = -100.0 + 188.0 * (i as f32) / 100_000.0;
        let y = exp_f32(x);
        assert!(y >= previous, "exp is not monotone at {x}");
        previous = y;
    }
}
