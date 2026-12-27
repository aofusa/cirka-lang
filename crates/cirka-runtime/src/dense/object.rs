//! The `DENSE` object (19-dense-simd.md §5).
//!
//! ```text
//!  0        4        6      7      8
//!  +--------+--------+------+------+
//!  | rc:i32 | tag    | nptr | kind |   tag = element code, nptr = 0 or 1
//!  +--------+--------+------+------+
//!  8   word 0: element count n
//!  16  word 1: data address
//!  24  word 2: data bytes
//!  32  word 3: owner (nptr = 1: the object holding the storage; else 0)
//!  40  padding (0 to 56 bytes)
//!  ..  data (from a 64-byte boundary, for the data bytes)
//! ```
//!
//! An array with its storage inside is `40 + 56 + bytes` bytes (rounded up
//! to 8), whatever `n` is, an empty one included. The data starts at the
//! first 64-byte boundary at or after `object + 40`, computed from the
//! address the allocator returned, so it is the same with every allocator
//! (the small-object free lists, `calloc`, the debug runtime's prefixed
//! `malloc`): the object is 8-aligned, so the padding is at most 56 bytes.
//! The data address of an empty array is that boundary too, inside the
//! object, and no byte is read or written there.
//!
//! With `nptr = 1` the data lies in the owner (word 3, a counted reference
//! that `ptr_fields` reports), and the array is never writable (§5.3, §5.4).

use crate::object::{DENSE, Obj, word};
use cirka_kernels::{ElemKind, KernelError};

/// Bytes of the header and the four words before the padding.
pub const HEAD: usize = 40;
/// The alignment of the data.
pub const DATA_ALIGN: usize = 64;
/// The most padding between the words and the data (objects are 8-aligned).
pub const MAX_PAD: usize = DATA_ALIGN - 8;

/// The size of the allocation of an array with `bytes` data bytes inside:
/// `40 + 56 + bytes` rounded up to 8. `TooLarge` beyond `isize::MAX`
/// (§5.5).
pub fn object_size(bytes: usize) -> Result<usize, KernelError> {
    let size = (HEAD + MAX_PAD)
        .checked_add(bytes)
        .and_then(|s| s.checked_next_multiple_of(8))
        .ok_or(KernelError::TooLarge)?;
    if size > isize::MAX as usize {
        return Err(KernelError::TooLarge);
    }
    Ok(size)
}

/// The data address of an array with its storage inside the object at `o`:
/// the first 64-byte boundary at or after `o + 40`.
pub fn data_start(o: Obj) -> *mut u8 {
    let p = (o as *mut u8).wrapping_add(HEAD);
    let pad = (p as usize).next_multiple_of(DATA_ALIGN) - p as usize;
    p.wrapping_add(pad)
}

/// What the header and the words of a `DENSE` object say.
#[derive(Clone, Copy, Debug)]
pub struct Dense {
    pub kind: ElemKind,
    /// The element count.
    pub n: usize,
    /// The data address.
    pub data: *mut u8,
    /// The data bytes (`kind.bytes_for(n)`).
    pub bytes: usize,
}

/// A range of the data of an array, in bytes. Making slices of it is left to
/// the entry points, after they have checked that an output overlaps no
/// input (§8.3).
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub ptr: *mut u8,
    pub len: usize,
}

impl Span {
    /// Whether the two ranges share a byte (empty ones share none).
    pub fn overlaps(self, other: Span) -> bool {
        let (a, b) = (self.ptr as usize, other.ptr as usize);
        self.len > 0
            && other.len > 0
            && a < b.wrapping_add(other.len)
            && b < a.wrapping_add(self.len)
    }

    /// The bytes of the range.
    ///
    /// # Safety
    /// The range must lie in the data of an array that stays alive for
    /// `'a`, and nothing may write it meanwhile.
    pub unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: guaranteed by the caller.
        unsafe { core::slice::from_raw_parts(self.ptr, self.len) }
    }

    /// The bytes of the range, to write.
    ///
    /// # Safety
    /// The range must lie in the data of a writable array that stays alive
    /// for `'a`, and nothing else may read or write it meanwhile.
    pub unsafe fn bytes_mut<'a>(self) -> &'a mut [u8] {
        if self.len == 0 {
            return &mut [];
        }
        // SAFETY: guaranteed by the caller.
        unsafe { core::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Dense {
    /// All the data.
    pub fn all(&self) -> Span {
        Span {
            ptr: self.data,
            len: self.bytes,
        }
    }

    /// The bytes of the elements `[off, off + len)`. `OutOfBounds` if the
    /// range is not inside the array (the end computed with `checked_add`),
    /// `BadLength` if a quantized range does not start and end on blocks.
    pub fn span(&self, off: usize, len: usize) -> Result<Span, KernelError> {
        let end = off.checked_add(len).ok_or(KernelError::OutOfBounds)?;
        if end > self.n {
            return Err(KernelError::OutOfBounds);
        }
        let start = self.kind.bytes_for(off)?;
        let bytes = self.kind.bytes_for(len)?;
        if start.checked_add(bytes).is_none_or(|e| e > self.bytes) {
            return Err(KernelError::OutOfBounds);
        }
        Ok(Span {
            ptr: self.data.wrapping_add(start),
            len: bytes,
        })
    }
}

/// The array `o`: `WrongElem` when `o` is not a `DENSE` object or its tag
/// is no element code.
///
/// # Safety
/// `o` must be a live object or null.
pub unsafe fn view(o: Obj) -> Result<Dense, KernelError> {
    if o.is_null() {
        return Err(KernelError::WrongElem);
    }
    // SAFETY: a live object's header; a `DENSE` object has its four words.
    unsafe {
        if (*o).kind != DENSE {
            return Err(KernelError::WrongElem);
        }
        let kind = ElemKind::from_code((*o).tag).ok_or(KernelError::WrongElem)?;
        Ok(Dense {
            kind,
            n: *word(o, 0),
            data: *word(o, 1) as *mut u8,
            bytes: *word(o, 2),
        })
    }
}

/// Whether the array `o` may be written in place: its count is 1 and its
/// storage is inside (§5.4). A shared (negative) or immortal (zero) count
/// is not 1.
///
/// # Safety
/// `o` must be a live object.
pub unsafe fn writable(o: Obj) -> bool {
    // SAFETY: a live object's header.
    unsafe { crate::object::rc(o) == 1 && (*o).nptr == 0 }
}

/// A new zero-filled array of `n` elements of `kind`, with its storage
/// inside (count 1, `nptr` 0). Arrays of up to 160 data bytes come from the
/// free lists of small objects, larger ones from `calloc`, with the advice
/// of huge pages from 2 MiB (`alloc_zeroed`).
///
/// # Safety
/// `bytes` must be `kind.bytes_for(n)`.
pub unsafe fn alloc(kind: ElemKind, n: usize, bytes: usize) -> Result<Obj, KernelError> {
    let size = object_size(bytes)?;
    // SAFETY: a fresh zero-filled allocation of `size` bytes, 8-aligned; the
    // data starts at most 56 bytes after the words, so its `bytes` bytes end
    // inside the allocation.
    unsafe {
        let o = crate::alloc::alloc_zeroed(size) as Obj;
        (*o).rc = 1;
        (*o).tag = kind.code();
        (*o).nptr = 0;
        (*o).kind = DENSE;
        *word(o, 0) = n;
        *word(o, 1) = data_start(o) as usize;
        *word(o, 2) = bytes;
        *word(o, 3) = 0;
        Ok(o)
    }
}

/// A copy of the array `o` (borrowed) with its storage inside.
///
/// # Safety
/// `o` must be a live object or null.
pub unsafe fn copy(o: Obj) -> Result<Obj, KernelError> {
    // SAFETY: `o` is a live `DENSE` object whose data has `bytes` bytes; the
    // copy is a fresh object of as many.
    unsafe {
        let d = view(o)?;
        let c = alloc(d.kind, d.n, d.bytes)?;
        if d.bytes > 0 {
            core::ptr::copy_nonoverlapping(d.data, *word(c, 1) as *mut u8, d.bytes);
        }
        Ok(c)
    }
}

/// `o` itself (consumed) when it is writable, otherwise a copy with its
/// storage inside, counted in `array_copies`, and the reference to `o` is
/// dropped (§5.4, §8.1). On an error the reference is dropped too.
///
/// # Safety
/// `o` must be a live object owned by the caller, or null.
pub unsafe fn unique(o: Obj) -> Result<Obj, KernelError> {
    // SAFETY: `o` is live and the caller's reference is handed over here.
    unsafe {
        let r = match view(o) {
            Err(e) => Err(e),
            Ok(_) if writable(o) => return Ok(o),
            Ok(_) => copy(o),
        };
        if r.is_ok() {
            crate::alloc::stats().array_copies += 1;
        }
        if !o.is_null() {
            crate::object::cirka_drop(o);
        }
        r
    }
}
