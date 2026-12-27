//! Tests of the dense arrays (19-dense-simd.md §9.2): the layout under both
//! allocators, release, copies, `cirka_dense_unique`, the checks of every
//! entry point (in the unwinding style, and once in the style that ends the
//! program) and the results of the entry points against `cirka-kernels`.

use super::abi::*;
use super::object::{self, HEAD, MAX_PAD, object_size};
use crate::object::{DENSE, Obj, cirka_drop, cirka_dup, rc, word};
use cirka_kernels::ElemKind::{self, Bf16, F32, I32, Q4_0, Q8_0, U8};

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

fn f32_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The data bytes of the array `o`.
///
/// # Safety
/// `o` must be a live array.
unsafe fn data(o: Obj) -> Vec<u8> {
    // SAFETY: a live array, only read.
    unsafe { object::view(o).unwrap().all().bytes().to_vec() }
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
        assert_eq!(data(o), b);
        // `unique` copies it to an array with its storage inside.
        cirka_dup(o);
        let u = cirka_dense_unique(o);
        assert_ne!(u, o);
        assert_eq!(rc(o), 1, "the argument's reference is dropped");
        assert_eq!(((*u).nptr, *word(u, 3)), (0, 0));
        assert_eq!(cirka_dense_writable(u), 1);
        assert_eq!(cirka_dense_addr(u) % 64, 0);
        assert_ne!(cirka_dense_addr(u), cirka_dense_addr(o));
        assert_eq!(data(u), b);
        assert_eq!(copies() - copies0, 1);
        cirka_drop(u);
        // Freeing the array drops its reference to the owner, which dies.
        assert_eq!(rc(owner), 1);
        cirka_drop(o);
    }
    assert_eq!(live(), before);
}

#[test]
fn unique_consumes_its_argument() {
    let _g = crate::test_lock();
    let before = live();
    let copies0 = copies();
    // SAFETY: the objects of this test, each reference consumed once; the
    // element written lies in the data.
    unsafe {
        let o = cirka_dense_new(code(I32), 5);
        *(cirka_dense_addr(o) as *mut i32).add(4) = -7;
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
        // A count shared between threads is not 1 either.
        crate::object::cirka_mark_shared(u);
        assert_eq!(cirka_dense_writable(u), 0);
        let s = cirka_dense_unique(u);
        assert_ne!(s, u);
        assert_eq!(data(s), data(c));
        assert_eq!(copies(), copies0 + 2);
        cirka_drop(s);
        cirka_drop(c);
    }
    assert_eq!(live(), before);
}
