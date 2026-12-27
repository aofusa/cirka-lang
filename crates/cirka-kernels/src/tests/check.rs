//! The argument checks of the entry points (19-dense-simd.md §8.3): the
//! order in which they find the first of several errors.

use crate::check::{self, Arr, Range};
use crate::error::KernelError::{self, *};
use crate::kind::ElemKind::{self, F32, I8, I32, Q4_0, Q8_0};

fn arr(kind: ElemKind, n: usize) -> Arr {
    Arr {
        kind,
        n,
        bytes: kind.bytes_for(n).unwrap(),
    }
}

fn err<T: core::fmt::Debug>(r: Result<T, KernelError>) -> KernelError {
    r.unwrap_err()
}

#[test]
fn ranges_count_elements_and_check_blocks() {
    let x = arr(F32, 10);
    assert_eq!(check::range(&x, 2, 3), Ok(Range { start: 8, len: 12 }));
    assert_eq!(check::range(&x, 10, 0), Ok(Range { start: 40, len: 0 }));
    assert_eq!(check::range(&x, 8, 3), Err(OutOfBounds));
    assert_eq!(check::range(&x, usize::MAX, 2), Err(OutOfBounds));
    let q = arr(Q4_0, 64);
    assert_eq!(check::range(&q, 32, 32), Ok(Range { start: 18, len: 18 }));
    assert_eq!(check::range(&q, 1, 31), Err(BadLength));
    assert_eq!(check::range(&q, 32, 64), Err(OutOfBounds));
}

#[test]
fn ranges_overlap_only_when_they_share_a_byte() {
    let r = |start, len| Range { start, len };
    assert!(r(0, 16).overlaps(r(12, 16)));
    assert!(!r(0, 16).overlaps(r(16, 16)));
    assert!(!r(0, 0).overlaps(r(0, 16)));
    assert!(r(4, 4).overlaps(r(0, 16)));
}

/// Two errors at once: the first in the order of `check` is reported.
#[test]
fn the_first_error_follows_the_order_of_the_checks() {
    let (a, x, y) = (arr(F32, 64), arr(F32, 8), arr(F32, 8));
    // A row stride below the column count and a negative offset: the shape
    // comes before the ranges.
    let g = check::gemv(false, 2, 8, &a, -1, 4, &x, 0, &y, 0);
    assert_eq!(err(g), ShapeMismatch);
    // A negative offset of `a` and of `x`: `a` first; then `x`.
    assert_eq!(
        err(check::gemv(false, 2, 8, &a, -1, 8, &x, -1, &y, 0)),
        OutOfBounds
    );
    // The wrong kind of `y` and a negative row count: the kinds first.
    let yi = arr(I32, 8);
    assert_eq!(
        err(check::gemv(false, -2, 8, &a, 0, 8, &x, 0, &yi, 0)),
        WrongElem
    );
    // Quantized weights: a column count not a multiple of 32 before a
    // range out of bounds.
    let (qa, qx) = (arr(Q4_0, 64), arr(Q8_0, 32));
    let g = check::gemv(false, 2, 16, &qa, 1000, 32, &qx, 0, &y, 0);
    assert_eq!(err(g), BadLength);
    // `convert`: a pair of kinds it does not take before a negative count.
    assert_eq!(
        err(check::convert(&arr(I8, 4), 0, &arr(I32, 4), 0, -1)),
        WrongElem
    );
    // `map`: an unknown operation before ranges out of bounds.
    assert_eq!(err(check::map(9, &x, 100, &y, 0, 4)), WrongElem);
    // `rope`: an odd count before an offset out of bounds.
    assert_eq!(err(check::rope(&x, 0, &y, 100, 3)), BadLength);
    // `gemm`: a short row stride of `b` before a range of `a` out of bounds.
    let g = check::gemm(false, false, 2, 4, 3, &a, 1000, 3, &a, 0, 2, &a, 0, 4);
    assert_eq!(err(g), ShapeMismatch);
    // C memory: the range before the null address.
    assert_eq!(err(check::c_range(&x, 4, 8)), OutOfBounds);
    let r = check::c_range(&x, 4, 4).unwrap();
    assert_eq!(check::c_memory(r, 0), Err(OutOfBounds));
    assert_eq!(check::c_memory(Range { start: 0, len: 0 }, 0), Ok(()));
}

#[test]
fn sizes_of_new_arrays() {
    assert_eq!(check::new(0, 4), Ok((F32, 4, 16)));
    assert_eq!(check::new(3, 4), Err(WrongElem));
    assert_eq!(check::new(0, -1), Err(BadLength));
    assert_eq!(check::new(2, 31), Err(BadLength));
    assert_eq!(check::new(0, 1 << 62), Err(TooLarge));
    assert_eq!(check::new(24, i64::MAX), Err(TooLarge));
    assert_eq!(check::from_bytes(2, 18), Ok((Q4_0, 32)));
    assert_eq!(check::from_bytes(2, 17), Err(BadLength));
    assert_eq!(check::from_words(0, 16, true), Ok((F32, 2, 8)));
    assert_eq!(check::from_words(0, 16, false), Err(WrongElem));
    assert_eq!(check::from_words(24, 15, false), Err(BadLength));
    assert_eq!(check::to_words(&arr(Q8_0, 32), true), Ok(256));
    assert_eq!(check::to_words(&arr(Q8_0, 32), false), Err(WrongElem));
}

#[test]
fn element_indices() {
    let q = arr(Q8_0, 32);
    assert_eq!(check::float_elem(&q, 31, false), Ok(31));
    assert_eq!(check::float_elem(&q, 0, true), Err(WrongElem));
    assert_eq!(check::float_elem(&arr(F32, 2), 2, true), Err(OutOfBounds));
    assert_eq!(check::float_elem(&arr(F32, 2), -1, false), Err(OutOfBounds));
    assert_eq!(check::int_elem(&arr(F32, 2), 0), Err(WrongElem));
    assert_eq!(check::int_elem(&arr(I8, 2), 1), Ok(1));
    assert_eq!(check::byte(&q, 33), Ok(33));
    assert_eq!(check::byte(&q, 34), Err(OutOfBounds));
}
