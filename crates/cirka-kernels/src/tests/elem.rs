//! Single-element access and bulk conversion (19-dense-simd.md §6.2, §7.1).

use std::vec::Vec;

use super::support::{Rng, bytes_f32, f32_bytes, random_f32s};
use crate::elem::*;
use crate::error::KernelError;
use crate::half::{f32_to_bf16_bits, f32_to_f16_bits};
use crate::kind::ElemKind;
use crate::quant::{dequantize, quantize};

#[test]
fn float_elements_round_trip_and_round_from_f64() {
    let mut f32s = [0u8; 12];
    set_float(ElemKind::F32, &mut f32s, 1, 1.5).unwrap();
    set_float(ElemKind::F32, &mut f32s, 2, 0.1).unwrap();
    assert_eq!(&f32s[4..8], &1.5f32.to_le_bytes());
    assert_eq!(get_float(ElemKind::F32, &f32s, 1), Ok(1.5));
    assert_eq!(get_float(ElemKind::F32, &f32s, 2), Ok(f64::from(0.1f32)));
    assert_eq!(get_float(ElemKind::F32, &f32s, 0), Ok(0.0));

    let mut f16s = [0u8; 8];
    set_float(ElemKind::F16, &mut f16s, 0, 1.0).unwrap();
    set_float(ElemKind::F16, &mut f16s, 1, 65520.0).unwrap();
    set_float(ElemKind::F16, &mut f16s, 2, -2.0).unwrap();
    // The f64 above the tie of two f16 numbers rounds up (no double rounding).
    set_float(
        ElemKind::F16,
        &mut f16s,
        3,
        1.0 + 2f64.powi(-11) + 2f64.powi(-40),
    )
    .unwrap();
    assert_eq!(f16s, [0x00, 0x3c, 0x00, 0x7c, 0x00, 0xc0, 0x01, 0x3c]);
    assert_eq!(get_float(ElemKind::F16, &f16s, 0), Ok(1.0));
    assert_eq!(get_float(ElemKind::F16, &f16s, 1), Ok(f64::INFINITY));
    assert_eq!(get_float(ElemKind::F16, &f16s, 2), Ok(-2.0));

    let mut bf = [0u8; 4];
    set_float(
        ElemKind::Bf16,
        &mut bf,
        0,
        1.0 + 2f64.powi(-8) + 2f64.powi(-40),
    )
    .unwrap();
    set_float(ElemKind::Bf16, &mut bf, 1, -3.5).unwrap();
    assert_eq!(bf, [0x81, 0x3f, 0x60, 0xc0]);
    assert_eq!(get_float(ElemKind::Bf16, &bf, 1), Ok(-3.5));
    assert_eq!(get_float(ElemKind::Bf16, &bf, 0), Ok(1.0078125));
}

#[test]
fn int_elements_wrap_and_extend() {
    let mut b = [0u8; 8];
    set_int(ElemKind::I8, &mut b, 0, 200).unwrap();
    set_int(ElemKind::I8, &mut b, 1, -128).unwrap();
    assert_eq!(get_int(ElemKind::I8, &b, 0), Ok(-56));
    assert_eq!(get_int(ElemKind::I8, &b, 1), Ok(-128));
    assert_eq!(get_int(ElemKind::U8, &b, 1), Ok(128));
    set_int(ElemKind::U8, &mut b, 2, 300).unwrap();
    set_int(ElemKind::U8, &mut b, 3, -1).unwrap();
    assert_eq!(get_int(ElemKind::U8, &b, 2), Ok(44));
    assert_eq!(get_int(ElemKind::U8, &b, 3), Ok(255));
    let mut w = [0u8; 8];
    set_int(ElemKind::I32, &mut w, 0, 0x0102_0304).unwrap();
    set_int(ElemKind::I32, &mut w, 1, (1 << 32) | 7).unwrap();
    assert_eq!(&w[..4], &[4, 3, 2, 1]);
    assert_eq!(get_int(ElemKind::I32, &w, 0), Ok(0x0102_0304));
    assert_eq!(get_int(ElemKind::I32, &w, 1), Ok(7));
    set_int(ElemKind::I32, &mut w, 1, -5).unwrap();
    assert_eq!(get_int(ElemKind::I32, &w, 1), Ok(-5));
}

#[test]
fn quantized_elements_read_the_dequantized_value() {
    let mut rng = Rng::new(3);
    let src = f32_bytes(&random_f32s(&mut rng, 64));
    let mut q = [0u8; 68];
    quantize(ElemKind::Q8_0, &src, &mut q, 64).unwrap();
    let mut back = [0u8; 256];
    dequantize(ElemKind::Q8_0, &q, &mut back, 64).unwrap();
    for (i, v) in bytes_f32(&back).iter().enumerate() {
        assert_eq!(get_float(ElemKind::Q8_0, &q, i), Ok(f64::from(*v)));
    }
}

#[test]
fn element_access_reports_errors() {
    let mut b = [0u8; 8];
    assert_eq!(
        get_float(ElemKind::F32, &b, 2),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        get_float(ElemKind::F16, &b, 4),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        get_float(ElemKind::F32, &b, usize::MAX),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(get_float(ElemKind::I8, &b, 0), Err(KernelError::WrongElem));
    assert_eq!(get_int(ElemKind::F32, &b, 0), Err(KernelError::WrongElem));
    assert_eq!(get_int(ElemKind::U8, &b, 8), Err(KernelError::OutOfBounds));
    assert_eq!(get_int(ElemKind::I32, &b, 2), Err(KernelError::OutOfBounds));
    assert_eq!(
        set_float(ElemKind::F32, &mut b, 2, 1.0),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        set_float(ElemKind::Q4_0, &mut b, 0, 1.0),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        set_float(ElemKind::I32, &mut b, 0, 1.0),
        Err(KernelError::WrongElem)
    );
    assert_eq!(
        set_int(ElemKind::U8, &mut b, 8, 1),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        set_int(ElemKind::F16, &mut b, 0, 1),
        Err(KernelError::WrongElem)
    );
    assert_eq!(b, [0u8; 8]);
}

#[test]
fn convert_between_float_kinds() {
    let mut rng = Rng::new(21);
    let x: Vec<f32> = (0..100).map(|_| rng.next_f32() * 100.0).collect();
    let src = f32_bytes(&x);
    let mut h = std::vec![0u8; 200];
    let mut bf = std::vec![0u8; 200];
    convert(ElemKind::F32, &src, ElemKind::F16, &mut h, 100).unwrap();
    convert(ElemKind::F32, &src, ElemKind::Bf16, &mut bf, 100).unwrap();
    for (i, v) in x.iter().enumerate() {
        assert_eq!(&h[2 * i..2 * i + 2], &f32_to_f16_bits(*v).to_le_bytes());
        assert_eq!(&bf[2 * i..2 * i + 2], &f32_to_bf16_bits(*v).to_le_bytes());
    }
    // Widening is exact: back to f32 and across the two narrow kinds.
    let mut wide = std::vec![0u8; 400];
    convert(ElemKind::F16, &h, ElemKind::F32, &mut wide, 100).unwrap();
    for (i, v) in bytes_f32(&wide).iter().enumerate() {
        assert_eq!(
            *v,
            crate::half::f16_bits_to_f32(u16::from_le_bytes([h[2 * i], h[2 * i + 1]]))
        );
    }
    let mut across = std::vec![0u8; 200];
    convert(ElemKind::F16, &h, ElemKind::Bf16, &mut across, 100).unwrap();
    convert(ElemKind::Bf16, &across, ElemKind::F16, &mut h, 100).unwrap();
    // Same kind copies.
    let mut copy = std::vec![0u8; 400];
    convert(ElemKind::F32, &src, ElemKind::F32, &mut copy, 100).unwrap();
    assert_eq!(copy, src);
}

#[test]
fn convert_between_integers_and_f32() {
    let ints: [i8; 4] = [-128, -1, 0, 127];
    let src: Vec<u8> = ints.iter().map(|&v| v as u8).collect();
    let mut f = [0u8; 16];
    convert(ElemKind::I8, &src, ElemKind::F32, &mut f, 4).unwrap();
    assert_eq!(bytes_f32(&f), [-128.0, -1.0, 0.0, 127.0]);
    convert(ElemKind::U8, &src, ElemKind::F32, &mut f, 4).unwrap();
    assert_eq!(bytes_f32(&f), [128.0, 255.0, 0.0, 127.0]);

    let x = f32_bytes(&[300.5, -1000.0, f32::NAN, -0.9, 2.9, f32::INFINITY]);
    let mut i8s = [0u8; 6];
    convert(ElemKind::F32, &x, ElemKind::I8, &mut i8s, 6).unwrap();
    assert_eq!(i8s.map(|b| b as i8), [127, -128, 0, 0, 2, 127]);
    let mut u8s = [0u8; 6];
    convert(ElemKind::F32, &x, ElemKind::U8, &mut u8s, 6).unwrap();
    assert_eq!(u8s, [255, 0, 0, 0, 2, 255]);
    let y = f32_bytes(&[1e10, -1e10, 7.9, -7.9]);
    let mut i32s = [0u8; 16];
    convert(ElemKind::F32, &y, ElemKind::I32, &mut i32s, 4).unwrap();
    let got: Vec<i32> = i32s
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| i32::from_le_bytes(*c))
        .collect();
    assert_eq!(got, [i32::MAX, i32::MIN, 7, -7]);
    // i32 to f32 rounds to nearest even beyond 2^24.
    let big = [16_777_217i32, -16_777_217, 5]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<u8>>();
    let mut out = [0u8; 12];
    convert(ElemKind::I32, &big, ElemKind::F32, &mut out, 3).unwrap();
    assert_eq!(bytes_f32(&out), [16_777_216.0, -16_777_216.0, 5.0]);
}

#[test]
fn convert_to_and_from_quantized_blocks() {
    let mut rng = Rng::new(8);
    let src = f32_bytes(&random_f32s(&mut rng, 64));
    for kind in [ElemKind::Q4_0, ElemKind::Q8_0] {
        let bytes = kind.bytes_for(64).unwrap();
        let (mut a, mut b) = (std::vec![0u8; bytes], std::vec![0u8; bytes]);
        convert(ElemKind::F32, &src, kind, &mut a, 64).unwrap();
        quantize(kind, &src, &mut b, 64).unwrap();
        assert_eq!(a, b);
        let (mut x, mut y) = (std::vec![0u8; 256], std::vec![0u8; 256]);
        convert(kind, &a, ElemKind::F32, &mut x, 64).unwrap();
        dequantize(kind, &a, &mut y, 64).unwrap();
        assert_eq!(x, y);
    }
}

#[test]
fn convert_rejects_bad_pairs_and_shapes() {
    use ElemKind::*;
    let src = [0u8; 256];
    let mut dst = [0u8; 256];
    for (from, to) in [
        (I8, I32),
        (F16, I8),
        (Q4_0, Q8_0),
        (Q8_0, F16),
        (U8, Bf16),
        (I32, Q4_0),
    ] {
        assert_eq!(
            convert(from, &src, to, &mut dst, 32),
            Err(KernelError::WrongElem),
            "{} to {}",
            from.name(),
            to.name()
        );
    }
    assert_eq!(
        convert(F32, &src, F16, &mut dst, 65),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        convert(F32, &src, F16, &mut dst[..10], 8),
        Err(KernelError::OutOfBounds)
    );
    assert_eq!(
        convert(F32, &src, Q4_0, &mut dst, 31),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        convert(Q8_0, &src, F32, &mut dst, 33),
        Err(KernelError::BadLength)
    );
    assert_eq!(
        convert(F32, &src, F16, &mut dst, usize::MAX),
        Err(KernelError::TooLarge)
    );
    assert_eq!(convert(F32, &src, F16, &mut [], 0), Ok(()));
}
