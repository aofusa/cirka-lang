//! Quantization and dequantization (19-dense-simd.md §6.3, §6.4, §9.1).

use std::vec::Vec;

use super::support::{RefF16, Rng, bytes_f32, f32_bytes, random_f32s, ref_f16_value};
use crate::error::KernelError;
use crate::kind::ElemKind;
use crate::quant::*;

/// §6.3's hand-derived `block_q4_0` for `v_j = j - 16`.
const Q4_0_EXAMPLE: [u8; 18] = [
    0x00, 0x40, 0x80, 0x91, 0x91, 0xA2, 0xA2, 0xB3, 0xB3, 0xC4, 0xC4, 0xD5, 0xD5, 0xE6, 0xE6, 0xF7,
    0xF7, 0xF8,
];

fn q8_0_example_input() -> [f32; 32] {
    let mut v = [0.0f32; 32];
    let head = [
        -127.0,
        0.5,
        1.5,
        2.5,
        -0.5,
        -1.5,
        -2.5,
        f32::from_bits(0x3eff_ffff), // 0.49999997
        126.5,
    ];
    v[..head.len()].copy_from_slice(&head);
    v
}

fn q8_0_example_bytes() -> [u8; 34] {
    let mut b = [0u8; 34];
    let head = [
        0x00, 0x3C, 0x81, 0x01, 0x02, 0x03, 0xFF, 0xFE, 0xFD, 0x00, 0x7F,
    ];
    b[..head.len()].copy_from_slice(&head);
    b
}

#[test]
fn q4_0_hand_derived_bytes() {
    let x: [f32; 32] = core::array::from_fn(|j| j as f32 - 16.0);
    assert_eq!(quantize_block_q4_0(&x), Q4_0_EXAMPLE);
    let mut dst = [0u8; 18];
    quantize_q4_0(&f32_bytes(&x), &mut dst, 32).unwrap();
    assert_eq!(dst, Q4_0_EXAMPLE);
}

#[test]
fn q8_0_hand_derived_bytes() {
    let x = q8_0_example_input();
    assert_eq!(quantize_block_q8_0(&x), q8_0_example_bytes());
    let mut dst = [0u8; 34];
    quantize_q8_0(&f32_bytes(&x), &mut dst, 32).unwrap();
    assert_eq!(dst, q8_0_example_bytes());
}

#[test]
fn exact_inputs_with_a_power_of_two_scale() {
    // Q4_0 with max = +8: d = -1, so q = trunc(-v + 8.5).
    let mut x = [0.0f32; 32];
    for j in 0..16 {
        x[j] = 8.0 - j as f32;
    }
    let mut expected = [0u8; 18];
    expected[0] = 0x00;
    expected[1] = 0xBC; // f16(-1)
    for j in 0..16 {
        expected[2 + j] = 0x80 | j as u8;
    }
    assert_eq!(quantize_block_q4_0(&x), expected);
    // Q8_0 whose values are integers with amax 127 (d = 1) and with amax 254
    // (d = 2, id = 0.5).
    for (scale, hi) in [(1.0f32, 0x3C), (2.0, 0x40)] {
        let ints: [i32; 32] = core::array::from_fn(|j| 8 * j as i32 - 127);
        let x: [f32; 32] = core::array::from_fn(|j| ints[j] as f32 * scale);
        let b = quantize_block_q8_0(&x);
        assert_eq!(&b[..2], &[0x00, hi]);
        for j in 0..32 {
            assert_eq!(b[2 + j] as i8 as i32, ints[j], "scale {scale} j {j}");
        }
        let back = dequantize_block_q8_0(&b);
        assert_eq!(back, x);
    }
}

#[test]
fn zero_blocks() {
    // The scale of an all-zero Q4_0 block is 0 / -8 = -0.0 (GGML does the
    // same), whose f16 is 0x8000; every nibble is 8.
    let b = quantize_block_q4_0(&[0.0; 32]);
    assert_eq!(&b[..2], &[0x00, 0x80]);
    assert!(b[2..].iter().all(|&q| q == 0x88));
    assert_eq!(dequantize_block_q4_0(&b), [0.0; 32]);
    let b = quantize_block_q8_0(&[0.0; 32]);
    assert_eq!(b, [0u8; 34]);
    assert_eq!(dequantize_block_q8_0(&b), [0.0; 32]);
}

#[test]
fn the_first_of_two_equal_magnitudes_gives_the_scale() {
    let mut x = [0.1f32; 32];
    x[3] = 2.0;
    x[5] = -2.0;
    // max = +2: d = -0.25 = f16 0xB400.
    assert_eq!(&quantize_block_q4_0(&x)[..2], &[0x00, 0xB4]);
    x[3] = -2.0;
    x[5] = 2.0;
    // max = -2: d = 0.25 = f16 0x3400.
    assert_eq!(&quantize_block_q4_0(&x)[..2], &[0x00, 0x34]);
}

/// GGML's `quantize_row_q4_0_ref`, transcribed line by line from the C code
/// (separately from the code under test, §6.4), with the scale rounded by an
/// independent f16 conversion.
fn ggml_quantize_row_q4_0(r: &RefF16, x: &[f32]) -> Vec<u8> {
    let qk = 32;
    let mut y = Vec::new();
    for i in 0..x.len() / qk {
        let mut amax = 0.0f32;
        let mut max = 0.0f32;
        for j in 0..qk {
            let v = x[i * qk + j];
            if amax < v.abs() {
                amax = v.abs();
                max = v;
            }
        }
        let d = max / -8.0f32;
        let id = if d != 0.0 { 1.0f32 / d } else { 0.0f32 };
        y.extend_from_slice(&r.bits(d).to_le_bytes());
        for j in 0..qk / 2 {
            let x0 = x[i * qk + j] * id;
            let x1 = x[i * qk + qk / 2 + j] * id;
            let xi0 = core::cmp::min(15i32, (x0 + 8.5f32) as i8 as i32) as u8;
            let xi1 = core::cmp::min(15i32, (x1 + 8.5f32) as i8 as i32) as u8;
            y.push(xi0 | (xi1 << 4));
        }
    }
    y
}

/// GGML's `quantize_row_q8_0_ref`, with `roundf` from the standard library.
fn ggml_quantize_row_q8_0(r: &RefF16, x: &[f32]) -> Vec<u8> {
    let qk = 32;
    let mut y = Vec::new();
    for i in 0..x.len() / qk {
        let mut amax = 0.0f32;
        for j in 0..qk {
            let a = x[i * qk + j].abs();
            amax = if amax > a { amax } else { a };
        }
        let d = amax / 127.0f32;
        let id = if d != 0.0 { 1.0f32 / d } else { 0.0f32 };
        y.extend_from_slice(&r.bits(d).to_le_bytes());
        for j in 0..qk {
            let x0 = x[i * qk + j] * id;
            y.push(x0.round() as i8 as u8);
        }
    }
    y
}

/// Inputs of several shapes: `nb` blocks of each distribution.
fn distributions(rng: &mut Rng, nb: usize) -> Vec<Vec<f32>> {
    let n = nb * 32;
    let mut sets = Vec::new();
    sets.push(random_f32s(rng, n));
    sets.push((0..n).map(|_| rng.next_normal()).collect());
    // A different magnitude for each block.
    let mut v = Vec::new();
    for _ in 0..nb {
        let scale = 2f32.powi(rng.below(41) as i32 - 20);
        for _ in 0..32 {
            v.push(rng.next_normal() * scale);
        }
    }
    sets.push(v);
    // Mostly zeros.
    sets.push(
        (0..n)
            .map(|_| {
                if rng.below(8) == 0 {
                    rng.next_f32()
                } else {
                    0.0
                }
            })
            .collect(),
    );
    // Equal magnitudes with both signs, small integers and halves.
    sets.push(
        (0..n)
            .map(|_| {
                let m = rng.below(5) as f32 * 0.5;
                if rng.below(2) == 0 { m } else { -m }
            })
            .collect(),
    );
    // Subnormal f32 values, and values that overflow the f16 scale.
    sets.push((0..n).map(|_| rng.next_f32() * 1e-39).collect());
    sets.push((0..n).map(|_| rng.next_f32() * 1e8).collect());
    sets
}

#[test]
fn quantization_matches_the_transcription_of_the_ggml_reference() {
    let r = RefF16::new();
    let mut rng = Rng::new(0x9e37_79b9_7f4a_7c15);
    for x in distributions(&mut rng, 24) {
        let n = x.len();
        let src = f32_bytes(&x);
        let mut q4 = std::vec![0u8; n / 32 * 18];
        let mut q8 = std::vec![0u8; n / 32 * 34];
        quantize_q4_0(&src, &mut q4, n).unwrap();
        quantize_q8_0(&src, &mut q8, n).unwrap();
        assert_eq!(q4, ggml_quantize_row_q4_0(&r, &x));
        assert_eq!(q8, ggml_quantize_row_q8_0(&r, &x));
    }
}

#[test]
fn quantizing_a_prefix_of_blocks_gives_the_same_bytes() {
    let mut rng = Rng::new(7);
    let x = random_f32s(&mut rng, 96);
    let src = f32_bytes(&x);
    let mut whole = std::vec![0u8; 3 * 34];
    quantize_q8_0(&src, &mut whole, 96).unwrap();
    let mut part = std::vec![0u8; 34];
    quantize_q8_0(&src[128..], &mut part, 32).unwrap();
    assert_eq!(&whole[34..68], &part[..]);
}

#[test]
fn round_trip_error_is_bounded_by_the_block_scale() {
    let mut rng = Rng::new(42);
    let nb = 16;
    let mut sets = Vec::new();
    sets.push(random_f32s(&mut rng, nb * 32));
    sets.push(
        (0..nb * 32)
            .map(|_| rng.next_normal())
            .collect::<Vec<f32>>(),
    );
    let mut scaled = Vec::new();
    for _ in 0..nb {
        // Scales whose block scale is a normal f16 number.
        let scale = 2f32.powi(rng.below(13) as i32 - 6);
        for _ in 0..32 {
            scaled.push(rng.next_normal() * scale);
        }
    }
    sets.push(scaled);
    for x in sets {
        let n = x.len();
        let src = f32_bytes(&x);
        let mut q8 = std::vec![0u8; n / 32 * 34];
        let mut q4 = std::vec![0u8; n / 32 * 18];
        let mut back8 = std::vec![0u8; n * 4];
        let mut back4 = std::vec![0u8; n * 4];
        quantize_q8_0(&src, &mut q8, n).unwrap();
        quantize_q4_0(&src, &mut q4, n).unwrap();
        dequantize_q8_0(&q8, &mut back8, n).unwrap();
        dequantize_q4_0(&q4, &mut back4, n).unwrap();
        let (b8, b4) = (bytes_f32(&back8), bytes_f32(&back4));
        for blk in 0..n / 32 {
            let xs = &x[blk * 32..blk * 32 + 32];
            let amax = xs.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            for j in 0..32 {
                let i = blk * 32 + j;
                // Half a step plus the error of the f16 scale.
                assert!((b8[i] - x[i]).abs() <= amax * 0.005, "q8 {i}");
                // A step: the largest positive value clamps at 15.
                assert!((b4[i] - x[i]).abs() <= amax / 8.0 * 1.1, "q4 {i}");
            }
        }
    }
}

#[test]
fn dequantization_takes_every_byte() {
    let mut rng = Rng::new(99);
    for _ in 0..200 {
        // A finite scale, any other byte.
        let h = (rng.next_u32() as u16 & 0x83ff) | (((rng.below(30) + 1) as u16) << 10);
        let d = ref_f16_value(h) as f32;
        let mut b4 = [0u8; 18];
        let mut b8 = [0u8; 34];
        for b in b4.iter_mut().chain(b8.iter_mut()) {
            *b = rng.next_u8();
        }
        b4[..2].copy_from_slice(&h.to_le_bytes());
        b8[..2].copy_from_slice(&h.to_le_bytes());
        let v4 = dequantize_block_q4_0(&b4);
        let v8 = dequantize_block_q8_0(&b8);
        for j in 0..16 {
            let lo = f32::from(i16::from(b4[2 + j] & 15) - 8) * d;
            let hi = f32::from(i16::from(b4[2 + j] >> 4) - 8) * d;
            assert_eq!(v4[j].to_bits(), lo.to_bits());
            assert_eq!(v4[j + 16].to_bits(), hi.to_bits());
        }
        for j in 0..32 {
            let v = f32::from(b8[2 + j] as i8) * d;
            assert_eq!(v8[j].to_bits(), v.to_bits());
        }
    }
}

#[test]
fn raw_blocks_with_minus_128_dequantize_exactly() {
    let mut b = [0x80u8; 34];
    b[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
    assert_eq!(dequantize_block_q8_0(&b), [-128.0; 32]);
    let mut b = [0u8; 34];
    b[..2].copy_from_slice(&0x4000u16.to_le_bytes());
    b[2] = 0x80;
    b[3] = 0x7f;
    let v = dequantize_block_q8_0(&b);
    assert_eq!((v[0], v[1], v[2]), (-256.0, 254.0, 0.0));
    // Nibble 0 is -8, nibble 15 is 7.
    let mut b = [0u8; 18];
    b[..2].copy_from_slice(&0x3c00u16.to_le_bytes());
    b[2] = 0xf0;
    let v = dequantize_block_q4_0(&b);
    assert_eq!((v[0], v[16]), (-8.0, 7.0));
}

#[test]
fn nan_and_infinity_inputs_do_not_panic_or_write_outside_the_block() {
    let mut x = [0.5f32; 64];
    x[3] = f32::NAN;
    x[40] = f32::INFINITY;
    x[41] = f32::NEG_INFINITY;
    let src = f32_bytes(&x);
    for kind in [ElemKind::Q4_0, ElemKind::Q8_0] {
        let bytes = kind.bytes_for(64).unwrap();
        let mut dst = std::vec![0xAAu8; bytes + 5];
        quantize(kind, &src, &mut dst, 64).unwrap();
        assert!(dst[bytes..].iter().all(|&b| b == 0xAA), "{}", kind.name());
        let mut back = std::vec![0u8; 64 * 4];
        dequantize(kind, &dst, &mut back, 64).unwrap();
    }
}

#[test]
fn round_half_away_is_roundf() {
    let cases = [
        (0.5f32, 1.0f32),
        (-0.5, -1.0),
        (1.5, 2.0),
        (2.5, 3.0),
        (-2.5, -3.0),
        (0.49999997, 0.0),
        (-0.49999997, 0.0),
        (126.5, 127.0),
        (8_388_607.5, 8_388_608.0),
        (8_388_608.0, 8_388_608.0),
        (1e20, 1e20),
        (0.0, 0.0),
    ];
    for (x, y) in cases {
        assert_eq!(round_half_away(x), y, "{x}");
    }
    assert!(round_half_away(f32::NAN).is_nan());
    assert_eq!(round_half_away(f32::INFINITY), f32::INFINITY);
    let mut rng = Rng::new(5);
    for _ in 0..100_000 {
        let x = rng.next_f32() * 300.0;
        assert_eq!(round_half_away(x), x.round(), "{x}");
    }
    for k in -300..300 {
        let x = k as f32 * 0.5;
        assert_eq!(round_half_away(x), x.round(), "{x}");
    }
}

#[test]
fn dequantize_element_agrees_with_dequantize() {
    let mut rng = Rng::new(11);
    let x = random_f32s(&mut rng, 96);
    let src = f32_bytes(&x);
    for kind in [ElemKind::Q4_0, ElemKind::Q8_0] {
        let mut q = std::vec![0u8; kind.bytes_for(96).unwrap()];
        quantize(kind, &src, &mut q, 96).unwrap();
        let mut full = std::vec![0u8; 96 * 4];
        dequantize(kind, &q, &mut full, 96).unwrap();
        let full = bytes_f32(&full);
        for (i, v) in full.iter().enumerate() {
            assert_eq!(
                dequantize_element(kind, &q, i),
                Ok(*v),
                "{} {i}",
                kind.name()
            );
        }
        assert_eq!(
            dequantize_element(kind, &q, 96),
            Err(KernelError::OutOfBounds)
        );
        assert_eq!(
            dequantize_element(kind, &q, usize::MAX),
            Err(KernelError::OutOfBounds)
        );
    }
    assert_eq!(
        dequantize_element(ElemKind::F32, &[0; 8], 0),
        Err(KernelError::WrongElem)
    );
}

#[test]
fn bad_shapes_are_errors_not_panics() {
    let src = f32_bytes(&[0.25; 64]);
    let mut dst = [0u8; 200];
    assert_eq!(
        quantize_q4_0(&src, &mut dst, 33),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        quantize_q8_0(&src, &mut dst, 1),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        quantize_q8_0(&src[..100], &mut dst, 32),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        quantize_q8_0(&src, &mut dst[..67], 64),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        quantize(ElemKind::F32, &src, &mut dst, 32),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        quantize(ElemKind::I8, &src, &mut dst, 32),
        Err(KernelError::WrongElem)
    );
    let huge = usize::MAX - usize::MAX % 32;
    assert_eq!(
        quantize_q8_0(&src, &mut dst, huge),
        Err(KernelError::TooLarge)
    );
    assert_eq!(
        dequantize_q4_0(&dst, &mut [0u8; 8], 32),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        dequantize_q4_0(&dst, &mut [0u8; 256], 31),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        dequantize_q8_0(&dst, &mut [0u8; 256], huge),
        Err(KernelError::TooLarge)
    );
    assert_eq!(
        dequantize(ElemKind::Bf16, &dst, &mut [0u8; 256], 32),
        Err(KernelError::WrongElem)
    );
    // Length 0 is fine and writes nothing.
    assert_eq!(quantize_q8_0(&[], &mut [], 0), Ok(()));
    assert_eq!(dequantize_q4_0(&[], &mut [], 0), Ok(()));
}
