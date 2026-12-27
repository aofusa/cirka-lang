//! Tests of the dense arrays (19-dense-simd.md §9.2): the layout under both
//! allocators, release, copies, `cirka_dense_unique`, the checks of every
//! entry point (in the unwinding style, and once in the style that ends the
//! program) and the results of the entry points against `cirka-kernels`.

use super::abi::*;
use super::object::{self, HEAD, MAX_PAD, object_size};
use crate::exception::{cirka_exception_enable, cirka_exception_take_pending};
use crate::object::{DENSE, Obj, cirka_drop, cirka_dup, rc, word};
use cirka_kernels::ElemKind::{self, Bf16, F16, F32, I8, I32, Q4_0, Q8_0, U8};
use cirka_kernels::elem;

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
        assert_eq!(cirka_dense_kernels(), 0);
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
    let _g = crate::test_lock();
    // SAFETY: an array of this test (the error ends the process first).
    unsafe {
        let o = cirka_dense_new(code(F32), 1);
        cirka_dense_get_f(o, 1);
        cirka_drop(o);
    }
    panic!("the error did not end the program");
}
