//! The objects CAFs hold at exit (05-runtime.md §8, BUG-0345): the
//! `caf_held` field of the statistics line.
//!
//! A walk from the CAF roots counts the distinct heap objects it reaches,
//! following the edges of the debug runtime's leak check (`debug::mark`):
//! the pointer fields of an object, and the values a synchronization object
//! holds. Static and immortal objects (`rc` 0) are walked but not counted.
//! The walk never writes to an object (a static object may be read-only,
//! and ThreadSanitizer would see the stores): the visited set and the work
//! stack live in `malloc`ed memory outside the counted allocator, so the
//! statistics do not change.
//!
//! With no thread running, every object allocated and not freed is either
//! held (reachable from a CAF) or leaked; the tests then check
//! `allocs - frees == caf_held` in each run.

use crate::object::{Obj, Stack, ptr_fields, rc, word};
use crate::sys;
use core::ffi::c_void;

/// The hint is capped so that a wrong count (a "negative", wrapped one)
/// or a very large heap does not ask for a huge table at once (2^20
/// addresses: a first table of 16 MiB); the set grows past it anyway.
const MAX_HINT: u64 = 1 << 20;

/// A set of object addresses: open addressing with linear probing, in a
/// zeroed table of a power of two of slots (0 is the empty slot; objects
/// are never null). It stays at most half full.
pub(crate) struct PtrSet {
    slots: *mut usize,
    mask: usize,
    len: usize,
}

impl PtrSet {
    /// A set with room for about `n` addresses before it grows.
    pub(crate) fn with_capacity(n: usize) -> PtrSet {
        let cap = n
            .saturating_mul(2)
            .max(64)
            .checked_next_power_of_two()
            .unwrap_or_else(|| crate::io::fatal(b"out of memory", 2));
        PtrSet {
            slots: table(cap),
            mask: cap - 1,
            len: 0,
        }
    }

    /// The number of addresses in the set.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.len
    }

    /// The number of slots of the table.
    pub(crate) fn capacity(&self) -> usize {
        self.mask + 1
    }

    /// Adds `p` (not 0); returns false when it was there already.
    pub(crate) fn insert(&mut self, p: usize) -> bool {
        debug_assert!(p != 0);
        if (self.len + 1) * 2 > self.capacity() {
            self.grow();
        }
        // SAFETY: `place` returns a slot of the table.
        unsafe {
            let s = self.place(p);
            if *s == p {
                return false;
            }
            *s = p;
        }
        self.len += 1;
        true
    }

    /// The slot holding `p`, or the empty slot where it goes.
    ///
    /// # Safety
    /// The table has an empty slot (it is never more than half full).
    unsafe fn place(&self, p: usize) -> *mut usize {
        let mut i = hash(p) & self.mask;
        loop {
            // SAFETY: `i <= mask`, within the table's `mask + 1` slots.
            let s = unsafe { self.slots.add(i) };
            // SAFETY: as above.
            let v = unsafe { *s };
            if v == 0 || v == p {
                return s;
            }
            i = (i + 1) & self.mask;
        }
    }

    /// Doubles the table, moving every address into the new one.
    fn grow(&mut self) {
        let old = self.slots;
        let old_cap = self.capacity();
        let cap = old_cap
            .checked_mul(2)
            .unwrap_or_else(|| crate::io::fatal(b"out of memory", 2));
        self.slots = table(cap);
        self.mask = cap - 1;
        for i in 0..old_cap {
            // SAFETY: `i < old_cap` slots of the old table; the new one has
            // twice as many slots for the same addresses, so an empty one.
            unsafe {
                let v = *old.add(i);
                if v != 0 {
                    *self.place(v) = v;
                }
            }
        }
        // SAFETY: the old table came from `calloc` and is no longer used.
        unsafe { sys::free(old as *mut c_void) };
    }
}

impl Drop for PtrSet {
    fn drop(&mut self) {
        // SAFETY: the table came from `calloc`.
        unsafe { sys::free(self.slots as *mut c_void) };
    }
}

/// A zeroed table of `cap` slots from `calloc`.
fn table(cap: usize) -> *mut usize {
    // SAFETY: `calloc` checks `cap * 8` for overflow and returns null then.
    let p = unsafe { sys::calloc(cap, core::mem::size_of::<usize>()) } as *mut usize;
    if p.is_null() {
        crate::io::fatal(b"out of memory", 2);
    }
    p
}

/// Spreads object addresses (8-aligned) over the table.
#[inline]
fn hash(p: usize) -> usize {
    let h = ((p >> 3) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (h ^ (h >> 29)) as usize
}

/// The number of distinct heap objects (`rc` not 0) reachable from
/// `roots`, with `live` (the number of objects allocated and not freed) as
/// the size hint of the visited set.
///
/// # Safety
/// No other thread runs Cirka code, and the roots and what they reach are
/// live objects (or null).
pub unsafe fn caf_held(roots: &[Obj], live: u64) -> u64 {
    let hint = live.min(MAX_HINT) as usize + roots.len();
    let mut seen = PtrSet::with_capacity(hint);
    let mut stack = Stack::new();
    for &r in roots {
        stack.push(r);
    }
    let mut n = 0;
    while let Some(x) = stack.pop() {
        // Static objects are entered once too: what they reach is walked
        // once, whatever the shape.
        if x.is_null() || !seen.insert(x as usize) {
            continue;
        }
        // SAFETY: `x` is a live object reachable from a root, read only.
        unsafe {
            if rc(x) != 0 {
                n += 1;
            }
            if crate::sync::is_sync(x) {
                // The values a synchronization object holds.
                crate::sync::for_each_value(x, |v| stack.push(v));
                continue;
            }
            let (start, count) = ptr_fields(x, (*x).kind, (*x).nptr);
            for i in start..start + count {
                stack.push(*word(x, i) as Obj);
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::{PtrSet, caf_held};
    use crate::object::{CON, Header, Obj, cirka_drop, word};

    /// An address is added once: the second insert reports it was there.
    #[test]
    fn a_set_keeps_each_address_once() {
        let mut s = PtrSet::with_capacity(4);
        assert!(s.insert(0x1000));
        assert!(s.insert(0x2008));
        assert!(!s.insert(0x1000));
        assert!(!s.insert(0x2008));
        assert_eq!(s.len(), 2);
    }

    /// Past half of its slots the set doubles and still knows every
    /// address, including ones whose probes collided.
    #[test]
    fn a_set_grows_and_keeps_its_addresses() {
        let mut s = PtrSet::with_capacity(0);
        let first = s.capacity();
        let n = 10 * first;
        for i in 1..=n {
            assert!(s.insert(i * 8), "{i}");
        }
        assert!(s.capacity() > first);
        assert!(s.len() * 2 <= s.capacity());
        assert_eq!(s.len(), n);
        for i in 1..=n {
            assert!(!s.insert(i * 8), "{i}");
        }
        assert_eq!(s.len(), n);
    }

    unsafe fn con(fields: &[usize], nptr: u8) -> Obj {
        // SAFETY: a fresh object of `fields.len()` words.
        unsafe {
            let o = crate::alloc::cirka_alloc(8 + 8 * fields.len()) as Obj;
            (*o).rc = 1;
            (*o).tag = 0;
            (*o).nptr = nptr;
            (*o).kind = CON;
            for (i, f) in fields.iter().enumerate() {
                *word(o, i) = *f;
            }
            o
        }
    }

    /// A shared object is counted once, a static node is walked but not
    /// counted, a null field and an unboxed field are skipped, and the
    /// walk changes no count.
    #[test]
    fn the_walk_counts_distinct_heap_objects() {
        let _g = crate::test_lock();
        // SAFETY: objects of this test, each reference dropped once; the
        // static node is never dropped.
        unsafe {
            let shared = con(&[7], 0);
            crate::object::cirka_dup(shared);
            let a = con(&[shared as usize, 0], 2);
            let c = con(&[shared as usize, 42], 1);
            let below = con(&[], 0);
            // A static constructor of one pointer field.
            #[repr(C)]
            struct Static1 {
                h: Header,
                f: usize,
            }
            let mut node = Static1 {
                h: Header {
                    rc: 0,
                    tag: 0,
                    nptr: 1,
                    kind: CON,
                },
                f: below as usize,
            };
            let s = &raw mut node as Obj;
            let roots = [a, c, s, a, core::ptr::null_mut()];
            let counts = || {
                let st = crate::alloc::stats();
                (st.allocs, st.frees)
            };
            let before = counts();
            assert_eq!(caf_held(&roots, 5), 4);
            assert_eq!(counts(), before, "the walk allocates no object");
            assert_eq!(caf_held(&roots, 0), 4, "a hint too small");
            assert_eq!((*shared).rc, 2);
            assert_eq!((*s).rc, 0);
            cirka_drop(a);
            cirka_drop(c);
            cirka_drop(below);
        }
    }
}
