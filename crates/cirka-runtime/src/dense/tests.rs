//! Tests of the dense arrays (19-dense-simd.md §9.2): the layout under both
//! allocators, release, copies, `cirka_dense_unique`, the checks of every
//! entry point (in the unwinding style, and once in the style that ends the
//! program) and the results of the entry points against `cirka-kernels`.

use super::abi::*;
use super::object::{self, HEAD, MAX_PAD, object_size};
use crate::exception::{cirka_exception_enable, cirka_exception_take_pending};
use crate::object::{DENSE, Obj, cirka_drop, cirka_dup, rc, word};
use cirka_kernels::ElemKind::{self, Bf16, F16, F32, I8, I32, Q4_0, Q8_0, U8};
use cirka_kernels::kernels::{self, LibmF32};
use cirka_kernels::{KernelError, elem};

/// Live objects of this thread.
fn live() -> u64 {
    // SAFETY: this thread's statistics.
    let s = unsafe { crate::alloc::stats() };
    s.allocs - s.frees
}

/// Copies made because an array was not writable.
fn copies() -> u64 {
    // SAFETY: this thread's statistics.
    unsafe { crate::alloc::stats().array_copies }
}

/// The code of a kind, as compiled code passes it.
fn code(kind: ElemKind) -> i64 {
    i64::from(kind.code())
}

/// Turns on the unwinding style for a test (runtime errors are pending, and
/// the entry points return), and off again at its end.
struct Unwinding;

impl Unwinding {
    fn on() -> Unwinding {
        cirka_exception_enable();
        Unwinding
    }
}

impl Drop for Unwinding {
    fn drop(&mut self) {
        let _ = cirka_exception_take_pending();
        crate::exception::stop_unwinding_for_test();
    }
}

/// The message of the pending runtime error, taken.
fn error() -> Option<String> {
    let e = cirka_exception_take_pending();
    if e.is_null() {
        return None;
    }
    // SAFETY: the errors of the entry points are static byte strings.
    let m = unsafe { crate::io::bytes_of(e) };
    Some(String::from_utf8_lossy(m).into_owned())
}

#[track_caller]
fn expect_error(msg: &str) {
    assert_eq!(error().as_deref(), Some(msg));
}

#[track_caller]
fn no_error() {
    assert_eq!(error(), None);
}

/// A deterministic generator (an LCG; the high bits).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 24
    }

    /// A small value exact in f32: a multiple of 1/256 in [-4, 4].
    fn f32(&mut self) -> f32 {
        (self.next() % 2049) as f32 / 256.0 - 4.0
    }

    fn f32s(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.f32()).collect()
    }

    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A new array of `kind` holding the stored bytes `b`.
///
/// # Safety
/// Runtime state of the calling test (under the test lock).
unsafe fn from_bytes(kind: ElemKind, b: &[u8]) -> Obj {
    // SAFETY: a fresh BYTES object, dropped after the copy.
    unsafe {
        let s = crate::cirka_bytes_from(b.as_ptr(), b.len());
        let o = cirka_dense_from_bytes(code(kind), s);
        cirka_drop(s);
        assert!(!o.is_null());
        o
    }
}

/// A new `F32` array holding `v`.
///
/// # Safety
/// As for [`from_bytes`].
unsafe fn f32_array(v: &[f32]) -> Obj {
    // SAFETY: forwarded.
    unsafe { from_bytes(F32, &f32_bytes(v)) }
}

/// The data bytes of the array `o`.
///
/// # Safety
/// `o` must be a live array.
unsafe fn data(o: Obj) -> Vec<u8> {
    // SAFETY: a live array, only read.
    unsafe { object::view(o).unwrap().all().bytes().to_vec() }
}

/// Whether two strings of f32 agree bit for bit, any two NaNs being equal
/// whatever their bits.
fn same_f32s(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .all(|(x, y)| same_f32(f32::from_le_bytes(*x), f32::from_le_bytes(*y)))
}

fn same_f32(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn same_f64(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

/// Whether an f16 or bf16 is a NaN.
fn half_nan(kind: ElemKind, b: [u8; 2]) -> bool {
    let h = u16::from_le_bytes(b);
    if kind == F16 {
        h & 0x7c00 == 0x7c00 && h & 0x03ff != 0
    } else {
        h & 0x7f80 == 0x7f80 && h & 0x007f != 0
    }
}

/// Whether two strings of elements of `kind` agree (floats bit for bit, any
/// two NaNs being equal).
fn same_elems(kind: ElemKind, a: &[u8], b: &[u8]) -> bool {
    match kind {
        F32 => same_f32s(a, b),
        F16 | Bf16 => {
            a.len() == b.len()
                && a.as_chunks::<2>()
                    .0
                    .iter()
                    .zip(b.as_chunks::<2>().0)
                    .all(|(x, y)| x == y || (half_nan(kind, *x) && half_nan(kind, *y)))
        }
        _ => a == b,
    }
}

/// The f16 bytes of 1.0, the scale of the raw blocks below.
const ONE_F16: [u8; 2] = [0x00, 0x3c];

/// A `Q8_0` block with the scale 1.0 and the values `q`.
fn q8_block(q: impl Fn(usize) -> i8) -> Vec<u8> {
    let mut b = ONE_F16.to_vec();
    b.extend((0..32).map(|j| q(j) as u8));
    b
}

/// A `Q4_0` block with the scale 1.0 and the bytes of nibbles `qs`.
fn q4_block(qs: u8) -> Vec<u8> {
    let mut b = ONE_F16.to_vec();
    b.extend([qs; 16]);
    b
}

// ---- the object -------------------------------------------------------------

/// Checks the layout of a fresh array of `n` elements of `kind` (§5.1,
/// §5.2), copies it and frees both.
///
/// # Safety
/// Runtime state of the calling test (under the test lock).
unsafe fn check_layout(kind: ElemKind, n: usize) {
    // SAFETY: the arrays of this check, each dropped once; the byte written
    // lies in the data.
    unsafe {
        let o = cirka_dense_new(code(kind), n as i64);
        assert!(!o.is_null());
        let bytes = kind.bytes_for(n).unwrap();
        assert_eq!(
            ((*o).rc, (*o).tag, (*o).nptr, (*o).kind),
            (1, kind.code(), 0, DENSE)
        );
        assert_eq!(cirka_dense_len(o), n as i64);
        assert_eq!(cirka_dense_bytes(o), bytes as i64);
        assert_eq!(cirka_dense_code(o), code(kind));
        assert_eq!(*word(o, 3), 0, "no owner");
        let addr = cirka_dense_addr(o) as usize;
        let start = o as usize + HEAD;
        assert_eq!(addr % 64, 0, "{} x {n}", kind.name());
        assert!(addr >= start && addr - start <= MAX_PAD);
        assert!(addr + bytes <= o as usize + object_size(bytes).unwrap());
        assert!(data(o).iter().all(|&b| b == 0), "zero-filled");
        assert_eq!(cirka_dense_writable(o), 1);
        if bytes > 0 {
            *(addr as *mut u8).add(bytes - 1) = 0x5a;
        }
        let c = cirka_dense_copy(o);
        assert_ne!(c, o);
        assert_eq!((*c).rc, 1);
        assert_eq!(cirka_dense_addr(c) % 64, 0);
        assert_eq!(cirka_dense_len(c), n as i64);
        assert_eq!(data(c), data(o));
        assert_eq!(cirka_dense_writable(c), 1);
        cirka_drop(c);
        cirka_drop(o);
    }
}

/// The layouts of §9.2: up to 160 data bytes the arrays come from the free
/// lists, beyond from `calloc`, and over 2 MiB with the huge-page advice.
///
/// # Safety
/// As for [`check_layout`].
unsafe fn check_layouts() {
    let mut cases: Vec<(ElemKind, usize)> = [0, 1, 31, 32, 160, 161]
        .iter()
        .flat_map(|&n| [(U8, n), (F32, n), (Bf16, n)])
        .collect();
    cases.extend([
        (Q8_0, 0),
        (Q8_0, 32),
        (Q8_0, 160),
        (Q4_0, 32),
        (Q4_0, 288),
        (U8, (2 << 20) + 1),
        (F32, (1 << 19) + 3),
    ]);
    for (kind, n) in cases {
        // SAFETY: forwarded.
        unsafe { check_layout(kind, n) };
    }
}

#[test]
fn data_is_on_a_64_byte_boundary() {
    let _g = crate::test_lock();
    let before = live();
    // SAFETY: under the test lock.
    unsafe { check_layouts() };
    assert_eq!(live(), before);
    assert!(crate::object::no_ptr_fields(DENSE, 0));
    assert!(!crate::object::no_ptr_fields(DENSE, 1));
}

/// The same layouts with `CIRKA_ALLOC=system` (`malloc` for every object):
/// in a child process, since the allocator is chosen once.
#[test]
fn data_is_on_a_64_byte_boundary_with_the_system_allocator() {
    let _g = crate::test_lock();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dense::tests::layouts_with_the_allocator_of_the_environment",
            "--ignored",
            "--nocapture",
        ])
        .env("CIRKA_ALLOC", "system")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Run by `data_is_on_a_64_byte_boundary_with_the_system_allocator`.
#[test]
#[ignore]
fn layouts_with_the_allocator_of_the_environment() {
    let _g = crate::test_lock();
    let before = live();
    // SAFETY: under the test lock.
    unsafe { check_layouts() };
    assert_eq!(live(), before);
    if std::env::var("CIRKA_ALLOC").as_deref() == Ok("system") {
        assert!(!crate::alloc::region_in_use(), "the system allocator");
    }
}

/// An array whose `n` f32 elements lie in the BYTES object `owner`, whose
/// reference it takes over (`nptr = 1`, §5.3), as `cirka_dense_wrap` will
/// make them (Phase 6).
///
/// # Safety
/// `owner` must be a live BYTES object of at least `4 * n` bytes, owned by
/// the caller.
unsafe fn external(owner: Obj, n: usize) -> Obj {
    // SAFETY: a fresh object of the four words; the data lies in `owner`.
    unsafe {
        let o = crate::alloc::cirka_alloc(HEAD) as Obj;
        (*o).rc = 1;
        (*o).tag = F32.code();
        (*o).nptr = 1;
        (*o).kind = DENSE;
        *word(o, 0) = n;
        *word(o, 1) = word(owner, 1) as usize;
        *word(o, 2) = 4 * n;
        *word(o, 3) = owner as usize;
        o
    }
}

#[test]
fn external_storage_is_read_only_and_holds_its_owner() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let copies0 = copies();
    // SAFETY: the objects of this test, each reference consumed once.
    unsafe {
        let b = f32_bytes(&[1.5, -2.0, 0.25, 8.0]);
        let owner = crate::cirka_bytes_from(b.as_ptr(), b.len());
        let o = external(owner, 4);
        assert_eq!(crate::object::ptr_fields(o, DENSE, 1), (3, 1));
        assert_eq!(cirka_dense_writable(o), 0);
        assert_eq!(cirka_dense_len(o), 4);
        assert_eq!(cirka_dense_get_f(o, 2), 0.25);
        assert_eq!(cirka_dense_set_f(o, 0, 3.0), 0);
        expect_error("dense: aliased output");
        assert_eq!(cirka_dense_get_f(o, 0), 1.5, "unchanged");
        // `unique` copies it to an array with its storage inside.
        cirka_dup(o);
        let u = cirka_dense_unique(o);
        assert_ne!(u, o);
        assert_eq!(rc(o), 1, "the argument's reference is dropped");
        assert_eq!(((*u).nptr, *word(u, 3)), (0, 0));
        assert_eq!(cirka_dense_writable(u), 1);
        assert_eq!(cirka_dense_addr(u) % 64, 0);
        assert_eq!(data(u), b);
        assert_eq!(copies() - copies0, 1);
        assert_eq!(cirka_dense_set_f(u, 0, 3.0), 0);
        assert_eq!(cirka_dense_get_f(o, 0), 1.5, "the copy is separate");
        cirka_drop(u);
        // Freeing the array drops its reference to the owner, which dies.
        assert_eq!(rc(owner), 1);
        cirka_drop(o);
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn unique_consumes_its_argument() {
    let _g = crate::test_lock();
    let before = live();
    let copies0 = copies();
    // SAFETY: the objects of this test, each reference consumed once.
    unsafe {
        let o = cirka_dense_new(code(I32), 5);
        assert_eq!(cirka_dense_set_i(o, 4, -7), 0);
        // Count 1: the array itself.
        let u = cirka_dense_unique(o);
        assert_eq!(u, o);
        assert_eq!(rc(u), 1);
        assert_eq!(copies(), copies0);
        // Count 2: a copy, and the argument's reference is dropped.
        cirka_dup(u);
        let c = cirka_dense_unique(u);
        assert_ne!(c, u);
        assert_eq!((rc(u), rc(c)), (1, 1));
        assert_eq!(data(c), data(u));
        assert_eq!(copies(), copies0 + 1);
        assert_eq!(cirka_dense_set_i(c, 4, 9), 0);
        assert_eq!(cirka_dense_get_i(u, 4), -7, "the copy is separate");
        // A count shared between threads is not 1 either.
        crate::object::cirka_mark_shared(u);
        assert_eq!(cirka_dense_writable(u), 0);
        let s = cirka_dense_unique(u);
        assert_ne!(s, u);
        assert_eq!(cirka_dense_get_i(s, 4), -7);
        assert_eq!(copies(), copies0 + 2);
        cirka_drop(s);
        cirka_drop(c);
    }
    assert_eq!(live(), before);
}

// ---- creation, elements, conversions, C memory ------------------------------

#[test]
fn sizes_are_checked() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    for (kind, n, msg) in [
        (code(F32), -1, "dense: bad length"),
        (code(Q4_0), 33, "dense: bad length"),
        (code(Q8_0), -32, "dense: bad length"),
        // 2^62 elements of 4 bytes overflow the byte count.
        (code(F32), 1 << 62, "dense: too large"),
        // 2^63 bytes: the size of the object exceeds isize::MAX.
        (code(F32), 1 << 61, "dense: too large"),
        (code(U8), i64::MAX, "dense: too large"),
        (7, 1, "dense: wrong element type"),
        (-1, 1, "dense: wrong element type"),
        (0x1_0000, 1, "dense: wrong element type"),
    ] {
        assert!(cirka_dense_new(kind, n).is_null(), "{kind} {n}");
        expect_error(msg);
    }
    assert_eq!(live(), before);
}

#[test]
fn elements_are_read_and_written_as_their_kind() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        let xs = [1.0 / 3.0, -65519.0, 1e-30, f64::INFINITY, -0.0, f64::NAN];
        for kind in [F32, F16, Bf16] {
            let o = cirka_dense_new(code(kind), xs.len() as i64);
            let mut reference = vec![0u8; kind.bytes_for(xs.len()).unwrap()];
            for (i, &x) in xs.iter().enumerate() {
                assert_eq!(cirka_dense_set_f(o, i as i64, x), 0);
                elem::set_float(kind, &mut reference, i, x).unwrap();
            }
            no_error();
            assert_eq!(data(o), reference, "{}", kind.name());
            for i in 0..xs.len() {
                let want = elem::get_float(kind, &reference, i).unwrap();
                assert!(same_f64(cirka_dense_get_f(o, i as i64), want));
            }
            cirka_drop(o);
        }
        for (kind, x, want) in [
            (I8, 300, 44),
            (I8, -129, 127),
            (U8, 263, 7),
            (U8, -1, 255),
            (I32, (1 << 32) | 5, 5),
            (I32, 1 << 31, -(1 << 31)),
        ] {
            let o = cirka_dense_new(code(kind), 2);
            assert_eq!(cirka_dense_set_i(o, 1, x), 0);
            assert_eq!(cirka_dense_get_i(o, 1), want, "{} {x}", kind.name());
            assert_eq!(cirka_dense_get_i(o, 0), 0);
            cirka_drop(o);
        }
        no_error();
        // Quantized elements are read dequantized.
        let block = q8_block(|j| j as i8 - 16);
        let q = from_bytes(Q8_0, &block);
        assert_eq!(cirka_dense_len(q), 32);
        assert_eq!(cirka_dense_get_f(q, 3), -13.0);
        assert_eq!(
            cirka_dense_get_f(q, 31),
            elem::get_float(Q8_0, &block, 31).unwrap()
        );
        assert_eq!(cirka_dense_byte(q, 1), 0x3c);
        assert_eq!(cirka_dense_byte(q, 2), 0xf0);
        // The errors.
        let f = cirka_dense_new(code(F32), 3);
        let i = cirka_dense_new(code(I8), 3);
        assert_eq!(cirka_dense_get_f(i, 0), 0.0);
        expect_error("dense: wrong element type");
        assert_eq!(cirka_dense_get_i(f, 0), 0);
        expect_error("dense: wrong element type");
        assert_eq!(cirka_dense_set_f(q, 0, 1.0), 0);
        expect_error("dense: wrong element type");
        assert_eq!(cirka_dense_set_i(f, 0, 1), 0);
        expect_error("dense: wrong element type");
        for idx in [3, -1, i64::MAX, i64::MIN] {
            cirka_dense_get_f(f, idx);
            expect_error("dense: out of bounds");
            cirka_dense_get_i(i, idx);
            expect_error("dense: out of bounds");
            cirka_dense_set_f(f, idx, 1.0);
            expect_error("dense: out of bounds");
            cirka_dense_set_i(i, idx, 1);
            expect_error("dense: out of bounds");
        }
        assert_eq!(cirka_dense_byte(f, 12), 0);
        expect_error("dense: out of bounds");
        cirka_dense_byte(f, -1);
        expect_error("dense: out of bounds");
        // A shared array is not written.
        cirka_dup(f);
        cirka_dense_set_f(f, 0, 1.0);
        expect_error("dense: aliased output");
        cirka_drop(f);
        assert_eq!(cirka_dense_get_f(f, 0), 0.0);
        // Not an array.
        let s = crate::cirka_bytes_new(8);
        cirka_dense_len(s);
        expect_error("dense: wrong element type");
        cirka_drop(s);
        cirka_drop(f);
        cirka_drop(i);
        cirka_drop(q);
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn byte_strings_and_words_convert() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // Bytes in the stored form.
        let o = from_bytes(F16, &[0x00, 0x3c, 0x00, 0xc0, 0x01, 0x00]);
        assert_eq!(cirka_dense_len(o), 3);
        assert_eq!(cirka_dense_get_f(o, 1), -2.0);
        assert_eq!(cirka_dense_get_f(o, 2), 2f64.powi(-24));
        cirka_drop(o);
        let empty = from_bytes(Q4_0, &[]);
        assert_eq!(cirka_dense_len(empty), 0);
        cirka_drop(empty);
        for (kind, len) in [(F16, 5), (Q8_0, 33), (Q4_0, 34), (I32, 6)] {
            let s = crate::cirka_bytes_new(len);
            assert!(cirka_dense_from_bytes(code(kind), s).is_null());
            expect_error("dense: bad length");
            cirka_drop(s);
        }
        let s = crate::cirka_bytes_new(4);
        assert!(cirka_dense_from_bytes(3, s).is_null());
        expect_error("dense: wrong element type");
        let d = cirka_dense_new(code(U8), 4);
        assert!(cirka_dense_from_bytes(code(U8), d).is_null());
        expect_error("dense: wrong element type");
        cirka_drop(d);
        cirka_drop(s);

        // Words of reals and integers (an unboxed array).
        let words = |v: &[u64]| {
            let b: Vec<u8> = v.iter().flat_map(|w| w.to_ne_bytes()).collect();
            crate::cirka_bytes_from(b.as_ptr(), b.len())
        };
        let unwords = |s: Obj| -> Vec<u64> {
            let b = crate::io::bytes_of(s);
            b.as_chunks::<8>()
                .0
                .iter()
                .map(|w| u64::from_ne_bytes(*w))
                .collect()
        };
        let reals = [0.1f64, -3.5, 1e40, -1e-40];
        let s = words(&reals.map(f64::to_bits));
        for kind in [F32, F16, Bf16] {
            let o = cirka_dense_from_words(code(kind), s, 1);
            assert!(!o.is_null());
            let w = cirka_dense_to_words(o, 1);
            let got = unwords(w);
            for (i, &x) in reals.iter().enumerate() {
                let mut one = vec![0u8; 4];
                elem::set_float(kind, &mut one, 0, x).unwrap();
                let want = elem::get_float(kind, &one, 0).unwrap();
                assert!(same_f64(f64::from_bits(got[i]), want), "{}", kind.name());
            }
            cirka_drop(w);
            cirka_drop(o);
        }
        cirka_drop(s);
        let ints = [300i64, -1, 7, i64::MIN];
        let s = words(&ints.map(|x| x as u64));
        let o = cirka_dense_from_words(code(U8), s, 0);
        let w = cirka_dense_to_words(o, 0);
        assert_eq!(unwords(w), [44, 255, 7, 0]);
        cirka_drop(w);
        cirka_drop(o);
        let o = cirka_dense_from_words(code(I8), s, 0);
        let w = cirka_dense_to_words(o, 0);
        assert_eq!(unwords(w), [44, (-1i64) as u64, 7, 0]);
        cirka_drop(w);
        // The errors.
        assert!(cirka_dense_from_words(code(I8), s, 1).is_null());
        expect_error("dense: wrong element type");
        assert!(cirka_dense_from_words(code(F32), s, 0).is_null());
        expect_error("dense: wrong element type");
        assert!(cirka_dense_from_words(code(Q8_0), s, 1).is_null());
        expect_error("dense: wrong element type");
        assert!(cirka_dense_to_words(o, 1).is_null());
        expect_error("dense: wrong element type");
        cirka_drop(o);
        cirka_drop(s);
        let s = crate::cirka_bytes_new(7);
        assert!(cirka_dense_from_words(code(F32), s, 1).is_null());
        expect_error("dense: bad length");
        cirka_drop(s);
        // Quantized arrays give their dequantized values.
        let block = q8_block(|j| 3 - j as i8);
        let q = from_bytes(Q8_0, &block);
        let w = cirka_dense_to_words(q, 1);
        let got = unwords(w);
        assert_eq!(got.len(), 32);
        assert_eq!(f64::from_bits(got[5]), -2.0);
        cirka_drop(w);
        assert!(cirka_dense_to_words(q, 0).is_null());
        expect_error("dense: wrong element type");
        cirka_drop(q);
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn c_memory_is_copied_in_and_out() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    // SAFETY: the objects of this test, each dropped once; the C memory is
    // the test's buffers, large enough for each copy.
    unsafe {
        let o = f32_array(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let mut buf = [0u8; 12];
        assert_eq!(cirka_dense_store(o, 1, 3, buf.as_mut_ptr() as i64), 0);
        assert_eq!(buf.to_vec(), f32_bytes(&[2.0, 3.0, 4.0]));
        let src = f32_bytes(&[9.0, 8.0]);
        assert_eq!(cirka_dense_load(o, 3, 2, src.as_ptr() as i64), 0);
        assert_eq!(data(o), f32_bytes(&[1.0, 2.0, 3.0, 9.0, 8.0]));
        assert_eq!(cirka_dense_touch(o), 0);
        assert_eq!(cirka_dense_kernels(), super::cpu::path().code());
        no_error();
        // Nothing to copy: no address needed.
        assert_eq!(cirka_dense_store(o, 5, 0, 0), 0);
        no_error();
        cirka_dense_store(o, 4, 2, buf.as_mut_ptr() as i64);
        expect_error("dense: out of bounds");
        cirka_dense_store(o, 0, 1, 0);
        expect_error("dense: out of bounds");
        cirka_dense_load(o, -1, 1, src.as_ptr() as i64);
        expect_error("dense: out of bounds");
        cirka_dup(o);
        cirka_dense_load(o, 0, 2, src.as_ptr() as i64);
        expect_error("dense: aliased output");
        cirka_drop(o);
        assert_eq!(data(o), f32_bytes(&[1.0, 2.0, 3.0, 9.0, 8.0]));
        cirka_drop(o);
        let q = cirka_dense_new(code(Q8_0), 64);
        let mut qbuf = [0u8; 68];
        cirka_dense_store(q, 16, 16, qbuf.as_mut_ptr() as i64);
        expect_error("dense: bad length");
        assert_eq!(cirka_dense_store(q, 32, 32, qbuf.as_mut_ptr() as i64), 0);
        cirka_drop(q);
    }
    no_error();
    assert_eq!(live(), before);
}

/// Without unwinding, an error ends the program with its message (exit
/// code 1): in a child process.
#[test]
fn an_error_ends_a_program_that_does_not_unwind() {
    let _g = crate::test_lock();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dense::tests::out_of_bounds_without_unwinding",
            "--ignored",
            "--nocapture",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("dense: out of bounds\n"), "{err}");
}

/// Run by `an_error_ends_a_program_that_does_not_unwind`.
#[test]
#[ignore]
fn out_of_bounds_without_unwinding() {
    // What a program's startup does first on Windows: binary standard
    // streams, so that the message ends with "\n" as a program's does, not
    // with the "\r\n" of the UCRT's text mode (BUG-0331).
    #[cfg(windows)]
    crate::sys::process_setup();
    let _g = crate::test_lock();
    // SAFETY: an array of this test (the error ends the process first).
    unsafe {
        let o = cirka_dense_new(code(F32), 1);
        cirka_dense_get_f(o, 1);
        cirka_drop(o);
    }
    panic!("the error did not end the program");
}

// ---- the kernels ------------------------------------------------------------

#[test]
fn convert_matches_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(1);
    let pairs = [
        (F32, F16, 37),
        (F16, F32, 37),
        (F32, Bf16, 37),
        (Bf16, F32, 37),
        (Bf16, F16, 37),
        (F32, I8, 37),
        (F32, U8, 37),
        (F32, I32, 37),
        (I8, F32, 37),
        (U8, F32, 37),
        (I32, F32, 37),
        (U8, U8, 37),
        (F32, Q4_0, 64),
        (F32, Q8_0, 64),
        (Q4_0, F32, 64),
        (Q8_0, F32, 64),
        (Q8_0, Q8_0, 64),
    ];
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for (from, to, n) in pairs {
            let (xoff, yoff) = if from.is_quantized() || to.is_quantized() {
                (32, 32)
            } else {
                (3, 5)
            };
            let xb = if from == F32 && to.is_quantized() {
                f32_bytes(&rng.f32s(xoff + n))
            } else {
                rng.bytes(from.bytes_for(xoff + n).unwrap())
            };
            let yb = rng.bytes(to.bytes_for(yoff + n + 32).unwrap());
            let (x, y) = (from_bytes(from, &xb), from_bytes(to, &yb));
            let mut want = yb.clone();
            let (xs, ys) = (from.bytes_for(xoff).unwrap(), to.bytes_for(yoff).unwrap());
            elem::convert(from, &xb[xs..], to, &mut want[ys..], n).unwrap();
            let r = cirka_dense_convert(x, xoff as i64, y, yoff as i64, n as i64);
            assert_eq!(r, 0);
            no_error();
            assert!(
                same_elems(to, &data(y), &want),
                "{} -> {}",
                from.name(),
                to.name()
            );
            cirka_drop(x);
            cirka_drop(y);
        }
        // The pairs that do not convert, and the ranges.
        for (from, to) in [(F16, I8), (Q4_0, Q8_0), (I8, U8), (Bf16, Q8_0)] {
            let (x, y) = (
                cirka_dense_new(code(from), 64),
                cirka_dense_new(code(to), 64),
            );
            cirka_dense_convert(x, 0, y, 0, 32);
            expect_error("dense: wrong element type");
            cirka_drop(x);
            cirka_drop(y);
        }
        let (x, y) = (cirka_dense_new(code(F32), 8), cirka_dense_new(code(F16), 8));
        for (xoff, yoff, n) in [(1, 0, 8), (0, 1, 8), (i64::MAX, 0, 2), (0, 0, -1)] {
            cirka_dense_convert(x, xoff, y, yoff, n);
            expect_error("dense: out of bounds");
        }
        cirka_drop(x);
        cirka_drop(y);
        let (x, y) = (
            cirka_dense_new(code(F32), 64),
            cirka_dense_new(code(Q8_0), 64),
        );
        cirka_dense_convert(x, 0, y, 16, 32);
        expect_error("dense: bad length");
        cirka_dense_convert(x, 0, y, 0, 48);
        expect_error("dense: bad length");
        cirka_drop(x);
        cirka_drop(y);
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn map_matches_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(2);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for op in [MAP_AXPY, MAP_SCALE, MAP_ADD, MAP_MUL, MAP_SOFTMAX] {
            for special in [false, true] {
                let (n, xoff, yoff) = (37, 2, 7);
                let mut xv = rng.f32s(xoff + n + 1);
                if special {
                    xv[xoff + 3] = f32::INFINITY;
                    xv[xoff + 5] = -0.0;
                    xv[xoff + 9] = f32::from_bits(1);
                }
                let xb = f32_bytes(&xv);
                let yb = f32_bytes(&rng.f32s(yoff + n + 3));
                let (x, y) = (from_bytes(F32, &xb), from_bytes(F32, &yb));
                let alpha = 0.1f64;
                let a = alpha as f32;
                let mut want = yb.clone();
                let (xs, ys) = (&xb[4 * xoff..], &mut want[4 * yoff..]);
                let reference = match op {
                    MAP_AXPY => kernels::axpy(a, xs, ys, n),
                    MAP_SCALE => kernels::scale(a, xs, ys, n),
                    MAP_ADD => kernels::add(xs, ys, n),
                    MAP_MUL => kernels::mul(xs, ys, n),
                    _ => kernels::softmax(xs, ys, n),
                };
                reference.unwrap();
                let r = cirka_dense_map(op, alpha, x, xoff as i64, y, yoff as i64, n as i64);
                assert_eq!(r, 0);
                no_error();
                assert!(same_f32s(&data(y), &want), "op {op}");
                cirka_drop(x);
                cirka_drop(y);
            }
        }
        let (x, y) = (cirka_dense_new(code(F32), 4), cirka_dense_new(code(F16), 4));
        cirka_dense_map(MAP_ADD, 0.0, x, 0, y, 0, 4);
        expect_error("dense: wrong element type");
        cirka_dense_map(5, 0.0, x, 0, x, 0, 0);
        expect_error("dense: wrong element type");
        cirka_dense_map(-1, 0.0, x, 0, x, 0, 0);
        expect_error("dense: wrong element type");
        cirka_drop(y);
        let y = cirka_dense_new(code(F32), 4);
        cirka_dense_map(MAP_ADD, 0.0, x, 1, y, 0, 4);
        expect_error("dense: out of bounds");
        cirka_dense_map(MAP_ADD, 0.0, x, 0, y, 0, -4);
        expect_error("dense: out of bounds");
        cirka_dup(y);
        cirka_dense_map(MAP_ADD, 0.0, x, 0, y, 0, 4);
        expect_error("dense: aliased output");
        cirka_drop(y);
        cirka_drop(y);
        cirka_drop(x);
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn rmsnorm_and_rope_match_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(3);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // rmsnorm: the runtime's square root rounds as `f32::sqrt`.
        let n = 45;
        let (xb, wb, yb) = (
            f32_bytes(&rng.f32s(n + 1)),
            f32_bytes(&rng.f32s(n + 2)),
            f32_bytes(&rng.f32s(n + 3)),
        );
        let (x, w, y) = (
            from_bytes(F32, &xb),
            from_bytes(F32, &wb),
            from_bytes(F32, &yb),
        );
        let eps = 1e-5f64;
        let mut want = yb.clone();
        kernels::rmsnorm(
            &xb[4..],
            &wb[8..],
            eps as f32,
            &mut want[12..],
            n,
            f32::sqrt,
        )
        .unwrap();
        let r = cirka_dense_rmsnorm(x, 1, w, 2, y, 3, n as i64, eps);
        assert_eq!(r, 0);
        no_error();
        assert!(same_f32s(&data(y), &want));
        cirka_dense_rmsnorm(x, 2, w, 2, y, 3, n as i64, eps);
        expect_error("dense: out of bounds");
        cirka_dense_rmsnorm(x, 0, y, 0, y, 3, n as i64, eps);
        expect_error("dense: aliased output");
        cirka_dense_rmsnorm(y, 0, w, 0, w, 0, 4, eps);
        expect_error("dense: aliased output");

        // rope_cache: the C library's functions, compared with a tolerance
        // (19-dense-simd.md §7.6).
        let (d, csoff) = (10usize, 2usize);
        let cs = cirka_dense_new(code(F32), (csoff + d) as i64);
        assert_eq!(
            cirka_dense_rope_cache(cs, csoff as i64, 7, d as i64, 10000.0),
            0
        );
        no_error();
        let mut table = vec![0u8; 4 * d];
        let libm = LibmF32 {
            powf: f32::powf,
            cosf: f32::cos,
            sinf: f32::sin,
        };
        kernels::rope_cache(7.0, d, 10000.0, &mut table, &libm).unwrap();
        let got = data(cs);
        assert!(got[..4 * csoff].iter().all(|&b| b == 0), "before the range");
        for (g, t) in got[4 * csoff..]
            .as_chunks::<4>()
            .0
            .iter()
            .zip(table.as_chunks::<4>().0)
        {
            let (g, t) = (f32::from_le_bytes(*g), f32::from_le_bytes(*t));
            assert!((g - t).abs() <= 1e-6, "{g} {t}");
        }
        cirka_dense_rope_cache(cs, 0, 7, 9, 10000.0);
        expect_error("dense: bad length");
        cirka_dense_rope_cache(cs, 3, 7, d as i64, 10000.0);
        expect_error("dense: out of bounds");

        // rope: bit for bit.
        let yb = f32_bytes(&rng.f32s(d + 4));
        let y2 = from_bytes(F32, &yb);
        let mut want = yb.clone();
        let csb = data(cs);
        kernels::rope(&csb[4 * csoff..], &mut want[16..], d).unwrap();
        assert_eq!(cirka_dense_rope(cs, csoff as i64, y2, 4, d as i64), 0);
        no_error();
        assert!(same_f32s(&data(y2), &want));
        cirka_dense_rope(cs, csoff as i64, y2, 4, 9);
        expect_error("dense: bad length");
        cirka_dense_rope(cs, csoff as i64, cs, 0, 4);
        expect_error("dense: aliased output");
        cirka_dense_rope(cs, csoff as i64, y2, 5, d as i64);
        expect_error("dense: out of bounds");
        for o in [x, w, y, cs, y2] {
            cirka_drop(o);
        }
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn dot_matches_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(4);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // F32, with the offsets.
        let (xb, yb) = (f32_bytes(&rng.f32s(40)), f32_bytes(&rng.f32s(41)));
        let (x, y) = (from_bytes(F32, &xb), from_bytes(F32, &yb));
        let want = f64::from(super::dot(F32, &xb[4..], F32, &yb[16..], 35).unwrap());
        assert!(same_f64(cirka_dense_dot(x, 1, y, 4, 35), want));
        assert_eq!(cirka_dense_dot(x, 40, y, 0, 0), 0.0);
        no_error();
        cirka_drop(x);
        cirka_drop(y);
        // Quantized, random blocks.
        for kx in [Q4_0, Q8_0] {
            let xb = rng.bytes(kx.bytes_for(64).unwrap());
            let mut yb = rng.bytes(Q8_0.bytes_for(64).unwrap());
            // Keep the scales finite.
            for b in yb.as_chunks_mut::<34>().0.iter_mut() {
                b[..2].copy_from_slice(&ONE_F16);
            }
            let (x, y) = (from_bytes(kx, &xb), from_bytes(Q8_0, &yb));
            let (xs, ys) = (kx.bytes_for(32).unwrap(), Q8_0.bytes_for(32).unwrap());
            let want = f64::from(super::dot(kx, &xb[xs..], Q8_0, &yb[ys..], 32).unwrap());
            assert!(same_f64(cirka_dense_dot(x, 32, y, 32, 32), want));
            let want = f64::from(super::dot(kx, &xb, Q8_0, &yb, 64).unwrap());
            assert!(same_f64(cirka_dense_dot(x, 0, y, 0, 64), want));
            no_error();
            cirka_dense_dot(x, 16, y, 0, 32);
            expect_error("dense: bad length");
            cirka_dense_dot(x, 0, y, 0, 40);
            expect_error("dense: bad length");
            cirka_drop(x);
            cirka_drop(y);
        }
        // Raw blocks with -128 (§7.5): the integer sums are exact.
        let cases: [(ElemKind, Vec<u8>, Vec<u8>, f64); 4] = [
            (Q8_0, q8_block(|_| -128), q8_block(|_| -128), 32.0 * 16384.0),
            (
                Q8_0,
                q8_block(|j| if j.is_multiple_of(2) { -128 } else { 127 }),
                q8_block(|_| -128),
                2048.0,
            ),
            (Q8_0, q8_block(|_| 1), q8_block(|_| -128), -4096.0),
            (Q4_0, q4_block(0x00), q8_block(|_| -128), 32768.0),
        ];
        for (kx, xb, yb, exact) in cases {
            let (x, y) = (from_bytes(kx, &xb), from_bytes(Q8_0, &yb));
            let got = cirka_dense_dot(x, 0, y, 0, 32);
            assert_eq!(got, exact);
            assert_eq!(got, f64::from(super::dot(kx, &xb, Q8_0, &yb, 32).unwrap()));
            cirka_drop(x);
            cirka_drop(y);
        }
        no_error();
        // The errors.
        let f = cirka_dense_new(code(F32), 32);
        let q8 = cirka_dense_new(code(Q8_0), 32);
        let q4 = cirka_dense_new(code(Q4_0), 32);
        let i = cirka_dense_new(code(I8), 32);
        for (a, b) in [(f, q8), (q8, q4), (q8, f), (i, i), (q4, q4)] {
            assert_eq!(cirka_dense_dot(a, 0, b, 0, 32), 0.0);
            expect_error("dense: wrong element type");
        }
        for (xoff, yoff, n) in [(1, 0, 32), (0, 0, 33), (i64::MAX, 0, 2), (0, -1, 1)] {
            cirka_dense_dot(f, xoff, f, yoff, n);
            expect_error("dense: out of bounds");
        }
        cirka_dense_dot(f, 0, f, 0, -1);
        expect_error("dense: out of bounds");
        for o in [f, q8, q4, i] {
            cirka_drop(o);
        }
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn gemv_matches_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(5);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // F32, both ways, with row distances and offsets; β = 0 does not
        // read y (NaN there).
        for (trans, beta) in [(false, 0.5), (true, -1.0), (false, 0.0), (true, 0.0)] {
            let (rows, cols, lda, aoff, xoff, yoff) =
                (3usize, 5usize, 7usize, 2usize, 1usize, 4usize);
            let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
            let ab = f32_bytes(&rng.f32s(aoff + (rows - 1) * lda + cols + 1));
            let xb = f32_bytes(&rng.f32s(xoff + xn));
            let mut yv = rng.f32s(yoff + yn + 2);
            if beta == 0.0 {
                yv.fill(f32::NAN);
            }
            let yb = f32_bytes(&yv);
            let (a, x, y) = (
                from_bytes(F32, &ab),
                from_bytes(F32, &xb),
                from_bytes(F32, &yb),
            );
            let mut want = yb.clone();
            super::gemv(
                trans,
                rows,
                cols,
                1.5,
                F32,
                &ab[4 * aoff..],
                lda,
                &xb[4 * xoff..],
                beta as f32,
                &mut want[4 * yoff..],
            )
            .unwrap();
            let r = cirka_dense_gemv(
                trans as i64,
                rows as i64,
                cols as i64,
                1.5,
                a,
                aoff as i64,
                lda as i64,
                x,
                xoff as i64,
                beta,
                y,
                yoff as i64,
            );
            assert_eq!(r, 0);
            no_error();
            let got = data(y);
            assert!(same_f32s(&got, &want), "trans {trans} beta {beta}");
            if beta == 0.0 {
                let out = &got[4 * yoff..4 * (yoff + yn)];
                assert!(
                    out.as_chunks::<4>()
                        .0
                        .iter()
                        .all(|c| f32::from_le_bytes(*c).is_finite())
                );
            }
            for o in [a, x, y] {
                cirka_drop(o);
            }
        }
        // Quantized weights with Q8_0 activations.
        for ka in [Q4_0, Q8_0] {
            let (rows, cols, lda, aoff) = (2usize, 64usize, 96usize, 32usize);
            let mut ab = rng.bytes(ka.bytes_for(aoff + (rows - 1) * lda + cols).unwrap());
            for b in ab.chunks_mut(ka.unit_bytes()) {
                b[..2].copy_from_slice(&ONE_F16);
            }
            let mut xb = rng.bytes(Q8_0.bytes_for(cols).unwrap());
            for b in xb.as_chunks_mut::<34>().0.iter_mut() {
                b[..2].copy_from_slice(&ONE_F16);
            }
            let yb = f32_bytes(&rng.f32s(rows));
            let (a, x, y) = (
                from_bytes(ka, &ab),
                from_bytes(Q8_0, &xb),
                from_bytes(F32, &yb),
            );
            let mut want = yb.clone();
            let astart = ka.bytes_for(aoff).unwrap();
            super::gemv(
                false,
                rows,
                cols,
                0.5,
                ka,
                &ab[astart..],
                lda,
                &xb,
                2.0,
                &mut want,
            )
            .unwrap();
            let r = cirka_dense_gemv(
                0,
                rows as i64,
                cols as i64,
                0.5,
                a,
                aoff as i64,
                lda as i64,
                x,
                0,
                2.0,
                y,
                0,
            );
            assert_eq!(r, 0);
            no_error();
            assert!(same_f32s(&data(y), &want), "{}", ka.name());
            cirka_dense_gemv(1, 2, 64, 1.0, a, 0, 96, x, 0, 0.0, y, 0);
            expect_error("dense: wrong element type");
            cirka_dense_gemv(0, 2, 48, 1.0, a, 0, 96, x, 0, 0.0, y, 0);
            expect_error("dense: bad length");
            cirka_dense_gemv(0, 2, 32, 1.0, a, 0, 48, x, 0, 0.0, y, 0);
            expect_error("dense: bad length");
            cirka_dense_gemv(0, 1, 32, 1.0, a, 16, 32, x, 0, 0.0, y, 0);
            expect_error("dense: bad length");
            cirka_dense_gemv(0, 1, 64, 1.0, a, 0, 64, y, 0, 0.0, y, 0);
            expect_error("dense: wrong element type");
            for o in [a, x, y] {
                cirka_drop(o);
            }
        }
        // The errors of the shapes and ranges.
        let a = cirka_dense_new(code(F32), 64);
        let x = cirka_dense_new(code(F32), 8);
        let y = cirka_dense_new(code(F32), 8);
        for (rows, cols, lda, aoff, msg) in [
            (2, 5, 4, 0, "dense: shape mismatch"),
            (-1, 5, 5, 0, "dense: shape mismatch"),
            (2, 5, -5, 0, "dense: shape mismatch"),
            (1 << 62, 2, 8, 0, "dense: too large"),
            (3, 2, i64::MAX, 0, "dense: too large"),
            (8, 8, 8, 1, "dense: out of bounds"),
            (2, 4, 4, -1, "dense: out of bounds"),
            (2, 4, 4, i64::MAX, "dense: out of bounds"),
        ] {
            cirka_dense_gemv(0, rows, cols, 1.0, a, aoff, lda, x, 0, 0.0, y, 0);
            expect_error(msg);
        }
        cirka_dense_gemv(0, 2, 4, 1.0, a, 0, 4, x, 5, 0.0, y, 0);
        expect_error("dense: out of bounds");
        cirka_dense_gemv(0, 2, 4, 1.0, a, 0, 4, x, 0, 0.0, y, 7);
        expect_error("dense: out of bounds");
        cirka_dense_gemv(0, 2, 4, 1.0, a, 0, 4, x, 0, 0.0, x, 2);
        expect_error("dense: aliased output");
        cirka_dense_gemv(0, 2, 4, 1.0, a, 0, 4, x, 0, 0.0, a, 0);
        expect_error("dense: aliased output");
        cirka_dense_gemv(0, 2, 4, 1.0, a, 0, 4, x, 0, 0.0, x, 4);
        no_error();
        for o in [a, x, y] {
            cirka_drop(o);
        }
    }
    no_error();
    assert_eq!(live(), before);
}

#[test]
fn gemm_matches_the_kernels() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(6);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        let shapes = [(3usize, 4usize, 5usize), (1, 1, 1), (7, 17, 257), (2, 3, 0)];
        for (m, n, k) in shapes {
            for (ta, tb) in [(false, false), (false, true), (true, false), (true, true)] {
                for beta in [-1.25f64, 0.0] {
                    let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
                    let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
                    let (lda, ldb, ldc) = (a_cols + 1, b_cols + 2, n + 3);
                    let (aoff, boff, coff) = (1usize, 2usize, 3usize);
                    let extent = |r: usize, c: usize, ld: usize| {
                        if r == 0 || c == 0 {
                            0
                        } else {
                            (r - 1) * ld + c
                        }
                    };
                    let ab = f32_bytes(&rng.f32s(aoff + extent(a_rows, a_cols, lda)));
                    let bb = f32_bytes(&rng.f32s(boff + extent(b_rows, b_cols, ldb)));
                    let mut cv = rng.f32s(coff + extent(m, n, ldc) + 1);
                    if beta == 0.0 {
                        cv.fill(f32::NAN);
                    }
                    let cb = f32_bytes(&cv);
                    let (a, b, c) = (
                        from_bytes(F32, &ab),
                        from_bytes(F32, &bb),
                        from_bytes(F32, &cb),
                    );
                    let mut want = cb.clone();
                    super::gemm(
                        ta,
                        tb,
                        m,
                        n,
                        k,
                        0.5,
                        &ab[4 * aoff..],
                        lda,
                        &bb[4 * boff..],
                        ldb,
                        beta as f32,
                        &mut want[4 * coff..],
                        ldc,
                    )
                    .unwrap();
                    let r = cirka_dense_gemm(
                        ta as i64,
                        tb as i64,
                        m as i64,
                        n as i64,
                        k as i64,
                        0.5,
                        a,
                        aoff as i64,
                        lda as i64,
                        b,
                        boff as i64,
                        ldb as i64,
                        beta,
                        c,
                        coff as i64,
                        ldc as i64,
                    );
                    assert_eq!(r, 0);
                    no_error();
                    let got = data(c);
                    assert!(same_f32s(&got, &want), "{m}x{n}x{k} {ta} {tb} {beta}");
                    if beta == 0.0 {
                        for i in 0..m {
                            for j in 0..n {
                                let at = 4 * (coff + i * ldc + j);
                                let v = f32::from_le_bytes(got[at..at + 4].try_into().unwrap());
                                assert!(v.is_finite(), "C is not read when beta is 0");
                            }
                        }
                    }
                    for o in [a, b, c] {
                        cirka_drop(o);
                    }
                }
            }
        }
        // The errors.
        let a = cirka_dense_new(code(F32), 64);
        let b = cirka_dense_new(code(F32), 64);
        let c = cirka_dense_new(code(F32), 64);
        let i = cirka_dense_new(code(I32), 64);
        let gemm = |m: i64,
                    n: i64,
                    k: i64,
                    lda: i64,
                    ldb: i64,
                    ldc: i64,
                    offs: [i64; 3],
                    bo: Obj,
                    co: Obj| {
            cirka_dense_gemm(
                0, 0, m, n, k, 1.0, a, offs[0], lda, bo, offs[1], ldb, 0.0, co, offs[2], ldc,
            )
        };
        gemm(2, 2, 2, 2, 2, 2, [0; 3], b, c);
        no_error();
        for (m, n, k, lda, ldb, ldc, offs, msg) in [
            (1 << 62, 2, 2, 8, 2, 2, [0; 3], "dense: too large"),
            (4, 2, 1 << 62, 1 << 62, 2, 2, [0; 3], "dense: too large"),
            (2, 2, 2, 1, 2, 2, [0; 3], "dense: shape mismatch"),
            (2, 2, 2, 2, 2, 1, [0; 3], "dense: shape mismatch"),
            (-2, 2, 2, 2, 2, 2, [0; 3], "dense: shape mismatch"),
            (2, 2, 2, 2, 2, 2, [63, 0, 0], "dense: out of bounds"),
            (2, 2, 2, 2, 2, 2, [0, 0, -1], "dense: out of bounds"),
            (8, 8, 8, 8, 8, 9, [0; 3], "dense: out of bounds"),
        ] {
            gemm(m, n, k, lda, ldb, ldc, offs, b, c);
            expect_error(msg);
        }
        gemm(2, 2, 2, 2, 2, 2, [0; 3], i, c);
        expect_error("dense: wrong element type");
        gemm(2, 2, 2, 2, 2, 2, [0; 3], b, a);
        expect_error("dense: aliased output");
        gemm(2, 2, 2, 2, 2, 2, [0, 0, 4], b, a);
        no_error();
        cirka_dup(c);
        gemm(2, 2, 2, 2, 2, 2, [0; 3], b, c);
        expect_error("dense: aliased output");
        cirka_drop(c);
        for o in [a, b, c, i] {
            cirka_drop(o);
        }
    }
    no_error();
    assert_eq!(live(), before);
}

/// The O(1) test of overlap (§8.3): an output range that shares a byte with
/// an input range of the same array is refused; disjoint ranges of one
/// array are fine.
#[test]
fn an_output_overlapping_an_input_is_refused() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        let v: Vec<f32> = (0..16).map(|i| i as f32).collect();
        let y = f32_array(&v);
        cirka_dense_map(MAP_ADD, 0.0, y, 0, y, 4, 8);
        expect_error("dense: aliased output");
        cirka_dense_map(MAP_AXPY, 2.0, y, 3, y, 3, 1);
        expect_error("dense: aliased output");
        cirka_dense_convert(y, 0, y, 1, 2);
        expect_error("dense: aliased output");
        assert_eq!(data(y), f32_bytes(&v), "unchanged");
        // Disjoint halves of one array.
        assert_eq!(cirka_dense_map(MAP_ADD, 0.0, y, 0, y, 8, 8), 0);
        no_error();
        let want: Vec<f32> = (0..16)
            .map(|i| if i < 8 { i as f32 } else { (i + i - 8) as f32 })
            .collect();
        assert_eq!(data(y), f32_bytes(&want));
        // An empty range overlaps nothing.
        assert_eq!(cirka_dense_map(MAP_ADD, 0.0, y, 0, y, 0, 0), 0);
        no_error();
        cirka_drop(y);
    }
    no_error();
    assert_eq!(live(), before);
}

// ---- the choice of the kernels (§8.4, §9.5) --------------------------------------

/// Whether `CIRKA_DENSE_KERNELS` pins the scalar kernels in this process.
fn pinned_scalar() -> bool {
    std::env::var("CIRKA_DENSE_KERNELS").as_deref() == Ok("scalar")
}

/// The SIMD kernels the entry points must run on this machine: the value
/// of `cirka_dense_kernels` and the name of the path, or why there are
/// none. x86_64: AVX2 when the CPU has AVX2, FMA and F16C.
#[cfg(target_arch = "x86_64")]
fn simd_expected() -> Result<(i64, &'static str), &'static str> {
    let has = std::is_x86_feature_detected!("avx2")
        && std::is_x86_feature_detected!("fma")
        && std::is_x86_feature_detected!("f16c");
    if has {
        Ok((1, "avx2"))
    } else {
        Err("no AVX2, FMA or F16C on this CPU")
    }
}

/// The SIMD kernels the entry points must run on this machine: NEON on
/// arm64 (§8.5).
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
fn simd_expected() -> Result<(i64, &'static str), &'static str> {
    Ok((2, "neon"))
}

/// The SIMD kernels the entry points must run on this machine: none.
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
)))]
fn simd_expected() -> Result<(i64, &'static str), &'static str> {
    Err("no SIMD kernels for this architecture")
}

/// The name of the SIMD path the entry points run (`avx2` or `neon`), or
/// `None` for the scalar kernels.
fn simd_path_name() -> Option<&'static str> {
    match cirka_dense_kernels() {
        1 => Some("avx2"),
        2 => Some("neon"),
        _ => None,
    }
}

/// Whether the SIMD comparisons run here: the SIMD kernels of the machine
/// run (AVX2 on CI's runners, which have AVX2, FMA and F16C; NEON on
/// arm64), or `CIRKA_DENSE_KERNELS=scalar` pins the scalar ones (the
/// comparisons then compare the scalar kernels with themselves). The
/// comparisons go through the entry points, so the same tests check both
/// architectures. On an x86_64 CPU without the three features the
/// detection must pick the scalar kernels, and the comparisons are skipped.
/// Either way a line goes straight to stderr, which the test harness does
/// not capture even for a passing test: `[dense-simd] SIMD comparison
/// skipped: ...`, which CI's runtime shard forbids; each comparison prints
/// its `ran` line when it has finished ([`ran`], §9.5).
#[track_caller]
fn simd_ready() -> bool {
    if pinned_scalar() {
        assert_eq!(cirka_dense_kernels(), 0);
        return true;
    }
    use std::io::Write;
    match simd_expected() {
        Ok((code, name)) => {
            assert_eq!(cirka_dense_kernels(), code, "the {name} kernels run");
            true
        }
        Err(why) => {
            assert_eq!(cirka_dense_kernels(), 0, "{why}: the scalar kernels");
            let _ = writeln!(
                std::io::stderr(),
                "[dense-simd] SIMD comparison skipped: {why}"
            );
            false
        }
    }
}

/// Reports, straight to stderr (not captured by the harness), that the
/// comparison of `group` ran on the SIMD kernels and finished:
/// `[dense-simd] SIMD comparison ran: avx2 (<group>)` on x86_64, `neon`
/// on arm64. CI's runtime shard requires one such line per group (§9.5).
fn ran(group: &str) {
    use std::io::Write;
    if let Some(name) = simd_path_name() {
        let _ = writeln!(
            std::io::stderr(),
            "[dense-simd] SIMD comparison ran: {name} ({group})"
        );
    }
}

/// `kernelPath` reports the SIMD kernels of the machine (AVX2 on a CPU
/// with AVX2, FMA and F16C, as CI's runners; NEON on arm64), the scalar
/// ones otherwise.
#[test]
fn the_kernels_are_simd_on_this_runner() {
    let _g = crate::test_lock();
    simd_ready();
}

/// `CIRKA_DENSE_KERNELS=scalar` pins the scalar kernels: in a child
/// process, since the choice is made once.
#[test]
fn the_variable_pins_the_scalar_kernels() {
    let _g = crate::test_lock();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "dense::tests::kernels_of_the_environment",
            "--ignored",
            "--nocapture",
        ])
        .env("CIRKA_DENSE_KERNELS", "scalar")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("1 passed"),
        "{text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Run by `the_variable_pins_the_scalar_kernels`: the scalar kernels run,
/// so a kernel with fused multiply-add on the SIMD path matches the scalar
/// reference bit for bit.
#[test]
#[ignore]
fn kernels_of_the_environment() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    assert!(pinned_scalar());
    assert_eq!(cirka_dense_kernels(), 0);
    let mut rng = Rng(11);
    let (xv, yv) = (rng.f32s(1000), rng.f32s(1000));
    let (xv, yv): (Vec<f32>, Vec<f32>) = (
        xv.iter().map(|v| v * 1.1).collect(),
        yv.iter().map(|v| v * 0.7).collect(),
    );
    let (xb, yb) = (f32_bytes(&xv), f32_bytes(&yv));
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        let (x, y) = (from_bytes(F32, &xb), from_bytes(F32, &yb));
        let want = f64::from(kernels::dot(F32, &xb, F32, &yb, 1000).unwrap());
        assert!(same_f64(cirka_dense_dot(x, 0, y, 0, 1000), want));
        no_error();
        cirka_drop(x);
        cirka_drop(y);
    }
}

/// Threads that examine the CPU at the same time agree (the `AtomicU8` of
/// §8.4; ThreadSanitizer runs this in CI).
#[test]
fn the_detection_is_race_free() {
    let _g = crate::test_lock();
    let want = cirka_dense_kernels();
    for _ in 0..4 {
        super::cpu::reset_for_test();
        let threads: Vec<_> = (0..4)
            .map(|_| std::thread::spawn(move || cirka_dense_kernels() == want))
            .collect();
        for t in threads {
            assert!(t.join().unwrap(), "a thread chose another kernel path");
        }
    }
    assert_eq!(cirka_dense_kernels(), want);
}

// ---- SIMD against scalar, bit for bit (§7.2, §9.2) ----------------------------
//
// The entry points run the AVX2 kernels on CI's runners (`simd_ready`);
// the scalar kernels of `cirka-kernels` on the same bytes give the
// expected results. Inputs: a fixed seed, the lengths of §9.2, offsets of
// 0 to 7 elements from the 64-byte boundary of the data, and edge values.

/// The lengths of §9.2.
fn simd_lengths() -> Vec<usize> {
    (0..=67).chain([127, 128, 129, 1000, 4099]).collect()
}

/// Edge values: NaN, the infinities, subnormals and ±0.
const EDGES: [f32; 8] = [
    f32::NAN,
    f32::INFINITY,
    f32::NEG_INFINITY,
    f32::from_bits(1),
    -f32::MIN_POSITIVE / 4.0,
    -0.0,
    0.0,
    f32::from_bits(0x007f_ffff),
];

/// Finite edge values: subnormals, ±0, and values whose exponentials in
/// `softmax` underflow or come close to overflowing.
const FINITE_EDGES: [f32; 8] = [
    f32::from_bits(1),
    -f32::MIN_POSITIVE / 4.0,
    -0.0,
    0.0,
    -95.0,
    -110.0,
    60.0,
    88.5,
];

/// `n` random f32 (not exactly representable products), with the values of
/// `edges` at every fifth place from the third on.
fn simd_values(rng: &mut Rng, n: usize, edges: Option<&[f32; 8]>) -> Vec<f32> {
    let mut v: Vec<f32> = (0..n).map(|_| rng.f32() * 1.37 + 0.11).collect();
    if let Some(e) = edges {
        for (k, i) in (2..n).step_by(5).enumerate() {
            v[i] = e[k % 8];
        }
    }
    v
}

/// The edge sets of the comparisons: none, all, the finite ones.
const EDGE_SETS: [Option<&[f32; 8]>; 3] = [None, Some(&EDGES), Some(&FINITE_EDGES)];

#[test]
fn simd_element_wise_kernels_match_the_scalar_ones() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(21);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for op in [MAP_AXPY, MAP_SCALE, MAP_ADD, MAP_MUL, MAP_SOFTMAX] {
            for n in simd_lengths() {
                for off in 0..8usize {
                    for edges in EDGE_SETS {
                        let (xoff, yoff) = (off, (3 * off + 1) % 8);
                        let xb = f32_bytes(&simd_values(&mut rng, xoff + n, edges));
                        let yb = f32_bytes(&simd_values(&mut rng, yoff + n + 3, edges));
                        let (x, y) = (from_bytes(F32, &xb), from_bytes(F32, &yb));
                        let alpha = -0.37f64;
                        let a = alpha as f32;
                        let mut want = yb.clone();
                        let (xs, ys) = (&xb[4 * xoff..], &mut want[4 * yoff..]);
                        match op {
                            MAP_AXPY => kernels::axpy(a, xs, ys, n),
                            MAP_SCALE => kernels::scale(a, xs, ys, n),
                            MAP_ADD => kernels::add(xs, ys, n),
                            MAP_MUL => kernels::mul(xs, ys, n),
                            _ => kernels::softmax(xs, ys, n),
                        }
                        .unwrap();
                        let r =
                            cirka_dense_map(op, alpha, x, xoff as i64, y, yoff as i64, n as i64);
                        assert_eq!(r, 0);
                        no_error();
                        assert!(
                            same_f32s(&data(y), &want),
                            "op {op}, n {n}, offset {off}, edges {}",
                            edges.is_some()
                        );
                        cirka_drop(x);
                        cirka_drop(y);
                    }
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("element-wise");
}

#[test]
fn simd_rmsnorm_and_rope_match_the_scalar_ones() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(22);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for n in simd_lengths() {
            for off in 0..8usize {
                for edges in EDGE_SETS {
                    // rmsnorm.
                    let (xoff, woff, yoff) = (off, (off + 5) % 8, (3 * off + 1) % 8);
                    let xb = f32_bytes(&simd_values(&mut rng, xoff + n, edges));
                    let wb = f32_bytes(&simd_values(&mut rng, woff + n, None));
                    let yb = f32_bytes(&simd_values(&mut rng, yoff + n + 1, None));
                    let (x, w, y) = (
                        from_bytes(F32, &xb),
                        from_bytes(F32, &wb),
                        from_bytes(F32, &yb),
                    );
                    let mut want = yb.clone();
                    kernels::rmsnorm(
                        &xb[4 * xoff..],
                        &wb[4 * woff..],
                        1e-5,
                        &mut want[4 * yoff..],
                        n,
                        f32::sqrt,
                    )
                    .unwrap();
                    let r = cirka_dense_rmsnorm(
                        x,
                        xoff as i64,
                        w,
                        woff as i64,
                        y,
                        yoff as i64,
                        n as i64,
                        1e-5,
                    );
                    assert_eq!(r, 0);
                    no_error();
                    assert!(same_f32s(&data(y), &want), "rmsnorm n {n} offset {off}");
                    // rope, on an even length, with the values as the table.
                    let m = n & !1;
                    let yb = f32_bytes(&simd_values(&mut rng, yoff + m + 2, edges));
                    let y2 = from_bytes(F32, &yb);
                    let mut want = yb.clone();
                    kernels::rope(&xb[4 * xoff..], &mut want[4 * yoff..], m).unwrap();
                    assert_eq!(
                        cirka_dense_rope(x, xoff as i64, y2, yoff as i64, m as i64),
                        0
                    );
                    no_error();
                    assert!(same_f32s(&data(y2), &want), "rope n {m} offset {off}");
                    for o in [x, w, y, y2] {
                        cirka_drop(o);
                    }
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("rmsnorm-rope");
}

/// Special blocks for quantization, written over the first blocks of `v`
/// (from element `at`): subnormals only, zeros of both signs, equal
/// magnitudes of both signs (the first one decides `Q4_0`'s scale), a
/// block with an infinity, and one with a NaN (the scalar block).
fn special_blocks(v: &mut [f32], at: usize) {
    let blocks: [fn(usize) -> f32; 5] = [
        |j| f32::from_bits(1 + j as u32 * 977),
        |j| if j.is_multiple_of(3) { -0.0 } else { 0.0 },
        |j| if j.is_multiple_of(2) { -7.5 } else { 7.5 },
        |j| {
            if j == 9 {
                f32::INFINITY
            } else {
                j as f32 - 4.0
            }
        },
        |j| if j == 30 { f32::NAN } else { j as f32 * 0.25 },
    ];
    for (b, f) in blocks.iter().enumerate() {
        for j in 0..32 {
            if let Some(slot) = v.get_mut(at + 32 * b + j) {
                *slot = f(j);
            }
        }
    }
}

#[test]
fn simd_conversions_match_the_scalar_ones() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(23);
    let pairs = [
        (F32, F16),
        (F16, F32),
        (F32, Bf16),
        (Bf16, F32),
        (F16, Bf16),
        (Bf16, F16),
        (F32, I8),
        (F32, U8),
        (F32, I32),
        (I8, F32),
        (U8, F32),
        (I32, F32),
        (F32, Q4_0),
        (F32, Q8_0),
        (Q4_0, F32),
        (Q8_0, F32),
    ];
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for (from, to) in pairs {
            let quant = from.is_quantized() || to.is_quantized();
            let ns = if quant {
                vec![0, 32, 64, 96, 160, 192, 1024, 4096]
            } else {
                simd_lengths()
            };
            for n in ns {
                for off in 0..8usize {
                    let (xoff, yoff) = if quant {
                        (32 * off, 32 * ((off + 3) % 8))
                    } else {
                        (off, (3 * off + 1) % 8)
                    };
                    let sources = if from == F32 { 3 } else { 1 };
                    for source in 0..sources {
                        let xb = if source == 0 {
                            // Any bytes: NaN payloads, huge and tiny values.
                            rng.bytes(from.bytes_for(xoff + n).unwrap())
                        } else {
                            let scale = match to {
                                I8 => 150.0,
                                U8 => 300.0,
                                I32 => 6.0e8,
                                _ => 1.0,
                            };
                            let edges = if source == 1 { &EDGES } else { &FINITE_EDGES };
                            let mut v: Vec<f32> = simd_values(&mut rng, xoff + n, Some(edges))
                                .iter()
                                .map(|v| v * scale)
                                .collect();
                            if source == 2 {
                                special_blocks(&mut v, xoff);
                            }
                            f32_bytes(&v)
                        };
                        let yb = rng.bytes(to.bytes_for(yoff + n + 32).unwrap());
                        let (x, y) = (from_bytes(from, &xb), from_bytes(to, &yb));
                        let mut want = yb.clone();
                        let (xs, ys) = (from.bytes_for(xoff).unwrap(), to.bytes_for(yoff).unwrap());
                        elem::convert(from, &xb[xs..], to, &mut want[ys..], n).unwrap();
                        let r = cirka_dense_convert(x, xoff as i64, y, yoff as i64, n as i64);
                        assert_eq!(r, 0);
                        no_error();
                        assert!(
                            same_elems(to, &data(y), &want),
                            "{} -> {}, n {n}, offset {off}, source {source}",
                            from.name(),
                            to.name()
                        );
                        cirka_drop(x);
                        cirka_drop(y);
                    }
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("conversions");
}

/// A scalar copy, lane by lane, of the integer f32 to f16 rounding of the
/// NEON kernels (`neon::f16_from4`; the conversion intrinsics take the
/// unstable half-precision types). CI's x86_64 runners check its
/// arithmetic here; the NEON code itself runs only on arm64 (§9.5).
fn neon_f16_model(u: u32) -> u16 {
    let sign = (u >> 16) & 0x8000;
    let a = u & 0x7fff_ffff;
    let mag = if a > 0x7f80_0000 {
        0x7e00 | ((a >> 13) & 0x3ff)
    } else if a < 0x3880_0000 {
        let e = a >> 23;
        let m = (a & 0x7f_ffff) | 0x80_0000;
        let s = (126 - e).min(31);
        let half_m1 = (1u32 << (s - 1)) - 1;
        let odd = (m >> s) & 1;
        (m + half_m1 + odd) >> s
    } else {
        let odd = (a >> 13) & 1;
        ((a - 0x3800_0000 + 0xfff + odd) >> 13).min(0x7c00)
    };
    (sign | mag) as u16
}

/// A scalar copy of the integer f16 to f32 widening of the NEON kernels
/// (`neon::f32_from_f16`).
fn neon_f16_to_f32_model(h: u32) -> u32 {
    let sign = (h & 0x8000) << 16;
    let e = (h >> 10) & 0x1f;
    let f = h & 0x3ff;
    let mag = if e == 0 {
        (f as f32 * (1.0 / 16_777_216.0)).to_bits()
    } else if e == 31 {
        let quiet = if f != 0 { 0x0040_0000 } else { 0 };
        0x7f80_0000 | (f << 13) | quiet
    } else {
        ((h & 0x7fff) << 13) + (112 << 23)
    };
    sign | mag
}

/// The integer f16 conversions of the NEON kernels give the bits of the
/// scalar ones: every f16, and every f32 whose low 13 bits are a rounding
/// boundary (0, 0x0fff, 0x1000, 0x1001, 0x1fff) under all upper 19 bits,
/// as §9.1 tests the scalar rounding.
#[test]
fn the_integer_f16_conversions_of_the_neon_kernels_match_the_scalar_ones() {
    use cirka_kernels::half::{f16_bits_to_f32, f32_to_f16_bits};
    for h in 0..=u16::MAX {
        let want = f16_bits_to_f32(h).to_bits();
        assert_eq!(neon_f16_to_f32_model(u32::from(h)), want, "f16 {h:#06x}");
    }
    for hi in 0..1u32 << 19 {
        for lo in [0, 0x0fff, 0x1000, 0x1001, 0x1fff] {
            let u = (hi << 13) | lo;
            let want = f32_to_f16_bits(f32::from_bits(u));
            assert_eq!(neon_f16_model(u), want, "f32 {u:#010x}");
        }
    }
}

/// The vector `exp` of the SIMD kernels on 8 values: `exp8` of the AVX2
/// kernels when the CPU has the features (whatever the variable says);
/// `None` otherwise.
#[cfg(target_arch = "x86_64")]
fn vector_exp8(chunk: &[f32; 8]) -> Option<[f32; 8]> {
    use core::arch::x86_64::{_mm256_loadu_ps, _mm256_storeu_ps};
    if super::cpu::detect() != super::cpu::Path::Avx2 {
        return None;
    }
    let mut got = [0.0f32; 8];
    // SAFETY: the CPU has AVX2, FMA and F16C (`cpu::detect`); the loads and
    // stores cover the 8 f32 of `chunk` and `got`.
    unsafe {
        let r = super::x86::exp8(_mm256_loadu_ps(chunk.as_ptr()));
        _mm256_storeu_ps(got.as_mut_ptr(), r);
    }
    Some(got)
}

/// The vector `exp` of the SIMD kernels on 8 values: two calls of `exp4`
/// of the NEON kernels.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
fn vector_exp8(chunk: &[f32; 8]) -> Option<[f32; 8]> {
    use core::arch::aarch64::{vld1q_f32, vst1q_f32};
    let mut got = [0.0f32; 8];
    for h in 0..2 {
        // SAFETY: the target has Advanced SIMD (`exp4` needs nothing
        // else); the load and the store cover f32 4h .. 4h + 4 of `chunk`
        // and `got`.
        unsafe {
            let r = super::neon::exp4(vld1q_f32(chunk.as_ptr().add(4 * h)));
            vst1q_f32(got.as_mut_ptr().add(4 * h), r);
        }
    }
    Some(got)
}

/// The vector `exp` of the SIMD kernels: none on this architecture.
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
)))]
fn vector_exp8(_chunk: &[f32; 8]) -> Option<[f32; 8]> {
    None
}

/// The vector `exp` gives the bits of the scalar one (§7.6) over the whole
/// range, around its limits and on random bit patterns.
#[test]
fn simd_exp_matches_the_scalar_exp() {
    use cirka_kernels::math::exp_f32;
    let _g = crate::test_lock();
    // The vector function itself needs the SIMD kernels, whatever the
    // variable says.
    if !simd_ready() || vector_exp8(&[0.0; 8]).is_none() {
        return;
    }
    let mut xs: Vec<f32> = Vec::new();
    let mut v = -110.0f32;
    while v < 95.0 {
        xs.push(v);
        v += 0.0137;
    }
    for limit in [
        88.72284f32,
        -103.972_084,
        0.0,
        -87.0,
        0.5 * core::f32::consts::LN_2,
    ] {
        for d in -64..64 {
            xs.push(f32::from_bits(limit.to_bits().wrapping_add_signed(d)));
            xs.push(-f32::from_bits(limit.to_bits().wrapping_add_signed(d)));
        }
    }
    let mut rng = Rng(24);
    xs.extend((0..100_000).map(|_| f32::from_bits(rng.next() as u32)));
    xs.extend(EDGES);
    while !xs.len().is_multiple_of(8) {
        xs.push(1.0);
    }
    for chunk in xs.as_chunks::<8>().0 {
        let got = vector_exp8(chunk).unwrap();
        for (x, g) in chunk.iter().zip(got) {
            let want = exp_f32(*x);
            assert!(same_f32(g, want), "exp({x:e}): {g:e}, scalar {want:e}");
        }
    }
    ran("exp");
}

// ---- SIMD against scalar, within the bounds of §7.3 ---------------------------
//
// The kernels with fused multiply-add on the SIMD path (`dot`, `gemv`,
// `gemm`, the quantized dot) differ from the scalar ones by rounding only.
// The bound is computed in f64 from the same inputs; two NaNs agree, a NaN
// never agrees with a number, and infinities must be equal.

/// γₘ of §7.3: m·u / (1 − m·u), u = 2⁻²⁴.
fn gamma(m: usize) -> f64 {
    let mu = m as f64 * 2f64.powi(-24);
    mu / (1.0 - mu)
}

/// 2⁻¹⁴⁹, the bound of one underflow.
fn tiny() -> f64 {
    2f64.powi(-149)
}

/// Whether the SIMD result `got` and the scalar result `want` agree within
/// `bound`.
fn within(got: f64, want: f64, bound: f64) -> bool {
    if got.is_nan() || want.is_nan() {
        return got.is_nan() && want.is_nan();
    }
    if got.is_infinite() || want.is_infinite() {
        return got == want;
    }
    (got - want).abs() <= bound
}

/// The f32 element `i` of the bytes `b`, as f64.
fn f32_at(b: &[u8], i: usize) -> f64 {
    f64::from(f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap()))
}

/// The scale and the 32 integer values of a `Q4_0` or `Q8_0` block
/// (independently of `cirka-kernels`).
fn block_values(kind: ElemKind, b: &[u8]) -> (f64, [i64; 32]) {
    let d = f64::from(cirka_kernels::half::f16_bits_to_f32(u16::from_le_bytes([
        b[0], b[1],
    ])));
    let mut q = [0i64; 32];
    for j in 0..32 {
        q[j] = if kind == Q8_0 {
            i64::from(b[2 + j] as i8)
        } else if j < 16 {
            i64::from(b[2 + j] & 15) - 8
        } else {
            i64::from(b[2 + j - 16] >> 4) - 8
        };
    }
    (d, q)
}

/// Σ_b |dx_b·dy_b|·Σⱼ|qxⱼ·qyⱼ| over the blocks of `xs` (`kx`) and `ys`
/// (`Q8_0`), and the number of blocks.
fn quant_magnitude(kx: ElemKind, xs: &[u8], ys: &[u8], n: usize) -> (f64, usize) {
    let nb = n / 32;
    let mut sum = 0.0;
    for b in 0..nb {
        let (dx, qx) = block_values(kx, &xs[b * kx.unit_bytes()..]);
        let (dy, qy) = block_values(Q8_0, &ys[b * 34..]);
        let q: i64 = qx.iter().zip(qy).map(|(a, b)| (a * b).abs()).sum();
        sum += (dx * dy).abs() * q as f64;
    }
    (sum, nb)
}

/// Random blocks of `kind` with finite scales (any values, −128 included).
fn random_blocks(rng: &mut Rng, kind: ElemKind, blocks: usize) -> Vec<u8> {
    let mut b = rng.bytes(kind.bytes_for(32 * blocks).unwrap());
    for c in b.chunks_mut(kind.unit_bytes()) {
        let d = rng.f32() / 16.0;
        let h = cirka_kernels::half::f32_to_f16_bits(d);
        c[..2].copy_from_slice(&h.to_le_bytes());
    }
    b
}

#[test]
fn simd_dot_is_within_the_bound() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(31);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // F32: m = ⌈n/16⌉ + 5.
        for n in simd_lengths() {
            for off in 0..8usize {
                for edges in EDGE_SETS {
                    let (xoff, yoff) = (off, (3 * off + 1) % 8);
                    let xb = f32_bytes(&simd_values(&mut rng, xoff + n, edges));
                    let yb = f32_bytes(&simd_values(&mut rng, yoff + n, edges));
                    let (x, y) = (from_bytes(F32, &xb), from_bytes(F32, &yb));
                    let (xs, ys) = (&xb[4 * xoff..], &yb[4 * yoff..]);
                    let want = f64::from(kernels::dot(F32, xs, F32, ys, n).unwrap());
                    let got = cirka_dense_dot(x, xoff as i64, y, yoff as i64, n as i64);
                    no_error();
                    let mag: f64 = (0..n).map(|i| (f32_at(xs, i) * f32_at(ys, i)).abs()).sum();
                    let bound = 2.0 * gamma(n.div_ceil(16) + 5) * mag + n as f64 * tiny();
                    assert!(
                        within(got, want, bound),
                        "dot n {n} offset {off}: {got:e} {want:e} bound {bound:e}"
                    );
                    cirka_drop(x);
                    cirka_drop(y);
                }
            }
        }
        // Quantized: m = nb + 3.
        for kx in [Q4_0, Q8_0] {
            for nb in (0..=20).chain([63, 64, 65, 130]) {
                for off in 0..4usize {
                    let (xoff, yoff) = (off, (off + 1) % 4);
                    let xb = random_blocks(&mut rng, kx, xoff + nb);
                    let yb = random_blocks(&mut rng, Q8_0, yoff + nb);
                    let (x, y) = (from_bytes(kx, &xb), from_bytes(Q8_0, &yb));
                    let (xs, ys) = (&xb[xoff * kx.unit_bytes()..], &yb[yoff * 34..]);
                    let n = 32 * nb;
                    let want = f64::from(kernels::dot(kx, xs, Q8_0, ys, n).unwrap());
                    let got = cirka_dense_dot(x, 32 * xoff as i64, y, 32 * yoff as i64, n as i64);
                    no_error();
                    let (mag, nb) = quant_magnitude(kx, xs, ys, n);
                    let bound = 2.0 * gamma(nb + 3) * mag + nb as f64 * tiny();
                    assert!(
                        within(got, want, bound),
                        "{} dot of {nb} blocks: {got:e} {want:e} bound {bound:e}",
                        kx.name()
                    );
                    cirka_drop(x);
                    cirka_drop(y);
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("dot");
}

/// The blocks of the pairs one after the other, and their number.
fn joined<'a>(pairs: impl Iterator<Item = &'a (Vec<u8>, Vec<u8>)>) -> (Vec<u8>, Vec<u8>, usize) {
    let (mut xs, mut ys, mut nb) = (Vec::new(), Vec::new(), 0);
    for (x, y) in pairs {
        xs.extend_from_slice(x);
        ys.extend_from_slice(y);
        nb += 1;
    }
    (xs, ys, nb)
}

/// The quantized dot on raw blocks with −128 (§7.5, §9.2), built from
/// bytes with the scale 1, so that every path must give the exact integer
/// sum: all −128, −128 alternating with 127, in x and y or in one of them,
/// and arrays that mix blocks with and without −128.
#[test]
fn simd_quantized_dot_is_exact_on_raw_blocks_with_minus_128() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let all = |v: i8| q8_block(move |_| v);
    let alternating = || q8_block(|j| if j.is_multiple_of(2) { -128 } else { 127 });
    let ramp = || q8_block(|j| j as i8 - 16);
    let blocks_q8: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (all(-128), all(-128)),
        (alternating(), all(-128)),
        (alternating(), alternating()),
        (all(-128), ramp()),
        (ramp(), all(-128)),
        (all(127), all(-128)),
        (ramp(), ramp()),
        (q8_block(|j| if j < 16 { -128 } else { 5 }), alternating()),
    ];
    let blocks_q4: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (q4_block(0x00), all(-128)),
        (q4_block(0xff), all(-128)),
        (q4_block(0x0f), alternating()),
        (q4_block(0x80), ramp()),
        (q4_block(0x5a), all(127)),
    ];
    // The exact sum, from the bytes.
    let exact = |kx: ElemKind, xb: &[u8], yb: &[u8], nb: usize| -> f64 {
        let mut s = 0i64;
        for b in 0..nb {
            let (_, qx) = block_values(kx, &xb[b * kx.unit_bytes()..]);
            let (_, qy) = block_values(Q8_0, &yb[b * 34..]);
            s += qx.iter().zip(qy).map(|(a, b)| a * b).sum::<i64>();
        }
        s as f64
    };
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for (kx, blocks) in [(Q8_0, &blocks_q8), (Q4_0, &blocks_q4)] {
            // Each pair alone, then all pairs in one array (mixed blocks),
            // then the array reversed.
            let mut cases: Vec<(Vec<u8>, Vec<u8>, usize)> = blocks
                .iter()
                .map(|(x, y)| (x.clone(), y.clone(), 1))
                .collect();
            cases.push(joined(blocks.iter()));
            cases.push(joined(blocks.iter().rev()));
            for (xb, yb, nb) in cases {
                let (x, y) = (from_bytes(kx, &xb), from_bytes(Q8_0, &yb));
                let n = 32 * nb;
                let got = cirka_dense_dot(x, 0, y, 0, n as i64);
                no_error();
                let want = exact(kx, &xb, &yb, nb);
                assert_eq!(got, want, "{} of {nb} blocks", kx.name());
                let scalar = f64::from(kernels::dot(kx, &xb, Q8_0, &yb, n).unwrap());
                assert_eq!(scalar, want);
                cirka_drop(x);
                cirka_drop(y);
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("quantized-minus-128");
}

#[test]
fn simd_gemv_is_within_the_bound() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(32);
    let alpha = 1.5f64;
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        let shapes = [
            (1usize, 1usize),
            (3, 5),
            (7, 17),
            (16, 16),
            (17, 33),
            (33, 7),
            (100, 129),
            (5, 1000),
            (129, 40),
            (31, 8),
        ];
        for (si, &(rows, cols)) in shapes.iter().enumerate() {
            for trans in [false, true] {
                for beta in [0.0f64, 0.75] {
                    let lda = cols + si % 3;
                    let (aoff, xoff, yoff) = (si % 8, (si + 3) % 8, (si + 5) % 8);
                    let (xn, yn) = if trans { (rows, cols) } else { (cols, rows) };
                    let ab =
                        f32_bytes(&simd_values(&mut rng, aoff + (rows - 1) * lda + cols, None));
                    let xb = f32_bytes(&simd_values(&mut rng, xoff + xn, None));
                    let mut yv = simd_values(&mut rng, yoff + yn, None);
                    if beta == 0.0 {
                        yv.fill(f32::NAN);
                    }
                    let yb = f32_bytes(&yv);
                    let (a, x, y) = (
                        from_bytes(F32, &ab),
                        from_bytes(F32, &xb),
                        from_bytes(F32, &yb),
                    );
                    let mut want = yb.clone();
                    let (as_, xs) = (&ab[4 * aoff..], &xb[4 * xoff..]);
                    kernels::gemv(
                        trans,
                        rows,
                        cols,
                        alpha as f32,
                        F32,
                        as_,
                        lda,
                        xs,
                        beta as f32,
                        &mut want[4 * yoff..],
                    )
                    .unwrap();
                    let r = cirka_dense_gemv(
                        trans as i64,
                        rows as i64,
                        cols as i64,
                        alpha,
                        a,
                        aoff as i64,
                        lda as i64,
                        x,
                        xoff as i64,
                        beta,
                        y,
                        yoff as i64,
                    );
                    assert_eq!(r, 0);
                    no_error();
                    let got = data(y);
                    let n = xn;
                    for j in 0..yn {
                        let mag: f64 = (0..n)
                            .map(|i| {
                                let at = if trans { i * lda + j } else { j * lda + i };
                                (f32_at(as_, at) * f32_at(xs, i)).abs()
                            })
                            .sum();
                        let old = if beta == 0.0 {
                            0.0
                        } else {
                            (beta * f32_at(&yb, yoff + j)).abs()
                        };
                        let bound = 2.0 * gamma(n.div_ceil(16) + 7) * (alpha * mag + old)
                            + n as f64 * tiny();
                        let (g, w) = (f32_at(&got, yoff + j), f32_at(&want, yoff + j));
                        assert!(
                            !g.is_nan() && within(g, w, bound),
                            "{rows}x{cols} trans {trans} beta {beta} y[{j}]: {g:e} {w:e}"
                        );
                    }
                    // Outside the range, y is untouched.
                    assert_eq!(got[..4 * yoff], yb[..4 * yoff]);
                    for o in [a, x, y] {
                        cirka_drop(o);
                    }
                }
            }
        }
        // Quantized weights: m = nb + 3, plus 2 for β·y.
        for ka in [Q4_0, Q8_0] {
            for (rows, cols, extra) in [
                (1usize, 32usize, 0usize),
                (3, 64, 1),
                (5, 96, 2),
                (2, 320, 0),
            ] {
                let lda = cols + 32 * extra;
                let nb = cols / 32;
                let ab = random_blocks(&mut rng, ka, ((rows - 1) * lda + cols) / 32);
                let xb = random_blocks(&mut rng, Q8_0, nb);
                let yv = simd_values(&mut rng, rows, None);
                let yb = f32_bytes(&yv);
                let (a, x, y) = (
                    from_bytes(ka, &ab),
                    from_bytes(Q8_0, &xb),
                    from_bytes(F32, &yb),
                );
                let beta = -0.5f64;
                let mut want = yb.clone();
                kernels::gemv(
                    false,
                    rows,
                    cols,
                    alpha as f32,
                    ka,
                    &ab,
                    lda,
                    &xb,
                    beta as f32,
                    &mut want,
                )
                .unwrap();
                let r = cirka_dense_gemv(
                    0,
                    rows as i64,
                    cols as i64,
                    alpha,
                    a,
                    0,
                    lda as i64,
                    x,
                    0,
                    beta,
                    y,
                    0,
                );
                assert_eq!(r, 0);
                no_error();
                let got = data(y);
                for j in 0..rows {
                    let row = &ab[j * lda / 32 * ka.unit_bytes()..];
                    let (mag, _) = quant_magnitude(ka, row, &xb, cols);
                    let old = (beta * f32_at(&yb, j)).abs();
                    let bound = 2.0 * gamma(nb + 5) * (alpha * mag + old) + nb as f64 * tiny();
                    let (g, w) = (f32_at(&got, j), f32_at(&want, j));
                    assert!(within(g, w, bound), "{} row {j}: {g:e} {w:e}", ka.name());
                }
                for o in [a, x, y] {
                    cirka_drop(o);
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("gemv");
}

/// `sgemm` (§7.4) against the scalar kernel within the bound of §7.3:
/// shapes around the micro-kernel (6x16), the block of `k` (256) and the
/// blocks of A (168 rows) and B (4080 columns), the four transpositions,
/// α and β, and β = 0 with NaN in C (C is not read).
#[test]
fn simd_gemm_is_within_the_bound() {
    let _g = crate::test_lock();
    if !simd_ready() {
        return;
    }
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(33);
    let shapes = [
        (1usize, 1usize, 1usize),
        (7, 17, 257),
        (6, 16, 256),
        (5, 15, 255),
        (12, 32, 512),
        (13, 33, 300),
        (169, 20, 10),
        (170, 3, 17),
        (2, 4081, 3),
        (3, 5, 1025),
        (40, 48, 70),
        (1, 31, 1),
    ];
    let alpha = -0.75f64;
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        for (si, &(m, n, k)) in shapes.iter().enumerate() {
            for (ta, tb) in [(false, false), (false, true), (true, false), (true, true)] {
                for beta in [0.0f64, 1.25] {
                    let (a_rows, a_cols) = if ta { (k, m) } else { (m, k) };
                    let (b_rows, b_cols) = if tb { (n, k) } else { (k, n) };
                    let (lda, ldb, ldc) = (a_cols + si % 2, b_cols + si % 3, n + si % 4);
                    let (aoff, boff, coff) = (si % 8, (si + 3) % 8, (si + 6) % 8);
                    let ab = f32_bytes(&simd_values(
                        &mut rng,
                        aoff + (a_rows - 1) * lda + a_cols,
                        None,
                    ));
                    let bb = f32_bytes(&simd_values(
                        &mut rng,
                        boff + (b_rows - 1) * ldb + b_cols,
                        None,
                    ));
                    let mut cv = simd_values(&mut rng, coff + (m - 1) * ldc + n + 2, None);
                    if beta == 0.0 {
                        cv.fill(f32::NAN);
                    }
                    let cb = f32_bytes(&cv);
                    let (a, b, c) = (
                        from_bytes(F32, &ab),
                        from_bytes(F32, &bb),
                        from_bytes(F32, &cb),
                    );
                    let (as_, bs) = (&ab[4 * aoff..], &bb[4 * boff..]);
                    let mut want = cb.clone();
                    kernels::gemm(
                        ta,
                        tb,
                        m,
                        n,
                        k,
                        alpha as f32,
                        as_,
                        lda,
                        bs,
                        ldb,
                        beta as f32,
                        &mut want[4 * coff..],
                        ldc,
                    )
                    .unwrap();
                    let r = cirka_dense_gemm(
                        ta as i64,
                        tb as i64,
                        m as i64,
                        n as i64,
                        k as i64,
                        alpha,
                        a,
                        aoff as i64,
                        lda as i64,
                        b,
                        boff as i64,
                        ldb as i64,
                        beta,
                        c,
                        coff as i64,
                        ldc as i64,
                    );
                    assert_eq!(r, 0);
                    no_error();
                    let got = data(c);
                    let gm = k + 2 * k.div_ceil(256) + 2;
                    let mut inside = vec![false; got.len() / 4];
                    for i in 0..m {
                        for j in 0..n {
                            let mag: f64 = (0..k)
                                .map(|p| {
                                    let ai = if ta { p * lda + i } else { i * lda + p };
                                    let bj = if tb { j * ldb + p } else { p * ldb + j };
                                    (f32_at(as_, ai) * f32_at(bs, bj)).abs()
                                })
                                .sum();
                            let at = coff + i * ldc + j;
                            inside[at] = true;
                            let old = if beta == 0.0 {
                                0.0
                            } else {
                                (beta * f32_at(&cb, at)).abs()
                            };
                            let bound =
                                2.0 * gamma(gm) * (alpha.abs() * mag + old) + k as f64 * tiny();
                            let (g, w) = (f32_at(&got, at), f32_at(&want, at));
                            assert!(
                                !g.is_nan() && within(g, w, bound),
                                "{m}x{n}x{k} ta {ta} tb {tb} beta {beta} c[{i}][{j}]: {g:e} {w:e} bound {bound:e}"
                            );
                        }
                    }
                    // The rest of C (the gaps between rows, before and
                    // after) is untouched.
                    for (e, &is_in) in inside.iter().enumerate() {
                        if !is_in {
                            assert_eq!(got[4 * e..4 * e + 4], cb[4 * e..4 * e + 4], "element {e}");
                        }
                    }
                    for o in [a, b, c] {
                        cirka_drop(o);
                    }
                }
            }
        }
    }
    no_error();
    assert_eq!(live(), before);
    ran("gemm");
}

/// Non-finite values (§7.3): infinite and NaN scales of quantized blocks,
/// and f32 inputs whose products overflow. The results may be non-finite
/// and may differ between the paths, but every call succeeds, nothing
/// panics, and nothing outside the output range changes.
#[test]
fn non_finite_inputs_stay_inside_their_ranges() {
    let _g = crate::test_lock();
    let _u = Unwinding::on();
    let before = live();
    let mut rng = Rng(34);
    // SAFETY: the objects of this test, each dropped once.
    unsafe {
        // The quantized dot and gemv with scales +∞, −∞ and NaN in every
        // other block.
        for kx in [Q4_0, Q8_0] {
            for scale in [0x7c00u16, 0xfc00, 0x7e00] {
                let mut xb = random_blocks(&mut rng, kx, 4);
                for c in xb.chunks_mut(kx.unit_bytes()).step_by(2) {
                    c[..2].copy_from_slice(&scale.to_le_bytes());
                }
                let yb = random_blocks(&mut rng, Q8_0, 2);
                let (x, y) = (from_bytes(kx, &xb), from_bytes(Q8_0, &yb));
                let got = cirka_dense_dot(x, 0, y, 0, 64);
                no_error();
                let want = f64::from(kernels::dot(kx, &xb, Q8_0, &yb, 64).unwrap());
                assert!(!got.is_finite() && !want.is_finite(), "{got} {want}");
                // gemv: 2 rows of 64 into y[3..5] of 8.
                let yv = f32_bytes(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]);
                let out = from_bytes(F32, &yv);
                let r = cirka_dense_gemv(0, 2, 64, 1.0, x, 0, 64, y, 0, 0.5, out, 3);
                assert_eq!(r, 0);
                no_error();
                let got = data(out);
                assert_eq!(got[..12], yv[..12]);
                assert_eq!(got[20..], yv[20..]);
                for o in [x, y, out] {
                    cirka_drop(o);
                }
            }
        }
        // F32 inputs whose products overflow: dot, gemv (both ways), gemm.
        let big: Vec<f32> = (0..64)
            .map(|i| {
                if i % 3 == 1 {
                    -3.0e38
                } else {
                    2.0e30 + i as f32
                }
            })
            .collect();
        let a = f32_array(&big);
        let got = cirka_dense_dot(a, 1, a, 2, 40);
        no_error();
        assert!(!got.is_finite(), "{got}");
        for trans in [false, true] {
            let yv: Vec<f32> = (0..12).map(|i| i as f32).collect();
            let y = f32_array(&yv);
            let r = cirka_dense_gemv(trans as i64, 4, 4, 2.0, a, 3, 5, a, 40, 1.0, y, 4);
            assert_eq!(r, 0);
            no_error();
            let got = data(y);
            assert_eq!(got[..16], f32_bytes(&yv)[..16]);
            assert_eq!(got[32..], f32_bytes(&yv)[32..]);
            cirka_drop(y);
        }
        for (ta, tb) in [(false, false), (true, true)] {
            // C is 3x5 with row distance 7 from element 2 of 40.
            let cv: Vec<f32> = (0..40).map(|i| i as f32).collect();
            let c = f32_array(&cv);
            let r = cirka_dense_gemm(
                ta as i64, tb as i64, 3, 5, 6, 1.5, a, 0, 8, a, 1, 8, 0.25, c, 2, 7,
            );
            assert_eq!(r, 0);
            no_error();
            let got = data(c);
            for e in 0..40 {
                let inside = e >= 2 && (e - 2) / 7 < 3 && (e - 2) % 7 < 5;
                if !inside {
                    assert_eq!(got[4 * e..4 * e + 4], cv[e].to_le_bytes(), "element {e}");
                }
            }
            cirka_drop(c);
        }
        cirka_drop(a);
    }
    no_error();
    assert_eq!(live(), before);
}

// ---- the header ---------------------------------------------------------------

/// `cirka_rt.h` has the kind `DENSE` and declares every entry point.
#[test]
fn the_header_declares_the_dense_entry_points() {
    let h = include_str!("../../include/cirka_rt.h");
    let line = h.lines().find(|l| l.contains("CIRKA_KIND_DENSE ")).unwrap();
    let n: u8 = line.split_whitespace().last().unwrap().parse().unwrap();
    assert_eq!(n, DENSE);
    let mut lines = include_str!("abi.rs").lines();
    let mut count = 0;
    while let Some(l) = lines.next() {
        if l.trim() != "#[unsafe(no_mangle)]" {
            continue;
        }
        let sig = lines.find(|l| l.contains("fn ")).unwrap();
        let name = sig.split("fn ").nth(1).unwrap().split('(').next().unwrap();
        assert!(
            h.contains(&format!(" {name}(")) || h.contains(&format!("*{name}(")),
            "`{name}` is not declared in cirka_rt.h"
        );
        count += 1;
    }
    assert_eq!(count, 28);
}

/// The kernels' errors keep the runtime's messages.
#[test]
fn the_messages_are_those_of_the_kernels() {
    for e in [
        KernelError::BadLength,
        KernelError::OutOfBounds,
        KernelError::ShapeMismatch,
        KernelError::WrongElem,
        KernelError::TooLarge,
    ] {
        assert!(e.message().starts_with("dense: "));
    }
    assert_eq!(
        KernelError::WrongElem.message(),
        "dense: wrong element type"
    );
}
