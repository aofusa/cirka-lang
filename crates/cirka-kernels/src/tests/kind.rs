use crate::error::KernelError;
use crate::kind::ElemKind;

#[test]
fn codes_are_the_ggml_type_values() {
    let expected = [
        (ElemKind::F32, 0u16, 1usize, 4usize),
        (ElemKind::F16, 1, 1, 2),
        (ElemKind::Q4_0, 2, 32, 18),
        (ElemKind::Q8_0, 8, 32, 34),
        (ElemKind::I8, 24, 1, 1),
        (ElemKind::I32, 26, 1, 4),
        (ElemKind::Bf16, 30, 1, 2),
        (ElemKind::U8, 0x8000, 1, 1),
    ];
    for (kind, code, len, bytes) in expected {
        assert_eq!(kind.code(), code, "{}", kind.name());
        assert_eq!(ElemKind::from_code(code), Some(kind));
        assert_eq!(kind.unit_len(), len);
        assert_eq!(kind.unit_bytes(), bytes);
    }
    assert_eq!(ElemKind::ALL.len(), expected.len());
}

#[test]
fn unknown_codes_are_none() {
    for code in [3u16, 4, 7, 9, 12, 25, 27, 29, 31, 0x7fff, 0x8001, 0xffff] {
        assert_eq!(ElemKind::from_code(code), None, "code {code}");
    }
}

#[test]
fn class_predicates_partition_the_kinds() {
    for kind in ElemKind::ALL {
        let classes = [kind.is_float(), kind.is_int(), kind.is_quantized()];
        assert_eq!(classes.iter().filter(|c| **c).count(), 1, "{}", kind.name());
    }
}

#[test]
fn bytes_for_checks_units_and_overflow() {
    assert_eq!(ElemKind::F32.bytes_for(0), Ok(0));
    assert_eq!(ElemKind::F32.bytes_for(5), Ok(20));
    assert_eq!(ElemKind::Q4_0.bytes_for(64), Ok(36));
    assert_eq!(ElemKind::Q8_0.bytes_for(32), Ok(34));
    assert_eq!(ElemKind::Q8_0.bytes_for(33), Err(KernelError::BadLength));
    assert_eq!(ElemKind::Q4_0.bytes_for(31), Err(KernelError::BadLength));
    assert_eq!(
        ElemKind::F32.bytes_for(usize::MAX),
        Err(KernelError::TooLarge)
    );
    assert_eq!(ElemKind::I8.bytes_for(usize::MAX), Ok(usize::MAX));
    assert_eq!(
        ElemKind::Q8_0.bytes_for(usize::MAX - usize::MAX % 32),
        Err(KernelError::TooLarge)
    );
}

#[test]
fn elems_for_bytes_inverts_bytes_for() {
    assert_eq!(ElemKind::F16.elems_for_bytes(6), Some(3));
    assert_eq!(ElemKind::F16.elems_for_bytes(7), None);
    assert_eq!(ElemKind::Q4_0.elems_for_bytes(36), Some(64));
    assert_eq!(ElemKind::Q4_0.elems_for_bytes(35), None);
    assert_eq!(ElemKind::Q8_0.elems_for_bytes(0), Some(0));
}

#[test]
fn error_messages_match_the_runtime_texts() {
    assert_eq!(KernelError::OutOfBounds.message(), "dense: out of bounds");
    assert_eq!(
        KernelError::ShapeMismatch.message(),
        "dense: shape mismatch"
    );
    assert_eq!(
        KernelError::WrongElem.message(),
        "dense: wrong element type"
    );
    assert_eq!(KernelError::TooLarge.message(), "dense: too large");
    assert_eq!(format!("{}", KernelError::BadLength), "dense: bad length");
}
