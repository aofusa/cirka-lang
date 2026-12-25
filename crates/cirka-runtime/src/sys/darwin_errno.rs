//! Darwin's error numbers in Linux's numbering (ADR-259, ADR-273).
//!
//! Compiled on every OS, so that the unit tests check the mapping on
//! Linux too; only `macos.rs` uses it.
//!
//! The mapping is a permutation of all `c_int`s, so that
//! `to_linux(to_darwin(v)) == v` and `to_darwin(to_linux(e)) == e` for every
//! value: a program that sets `errno` (or a sentinel such as 9999) and reads
//! it back gets what it set (BUG-0170). It is built from a partial
//! one-to-one map `f` (Darwin to Linux):
//!
//! - 11 and 35 swap (`EDEADLK`, `EAGAIN`); 1 to 34 are otherwise the same;
//! - 36 to 106 go by [`DARWIN_TO_LINUX`] (xnu `bsd/sys/errno.h`, Linux
//!   `asm-generic/errno*.h`); a Darwin error Linux does not have goes to
//!   `1000 + e`, above Linux's numbers.
//!
//! A value outside `f`'s domain ends a chain of `f`; the permutation sends
//! it to the chain's start, which closes every chain into a cycle. Values no
//! OS produces (such as 9999) are in no chain and map to themselves.

#![allow(dead_code)]

use core::ffi::c_int;

/// Linux's error numbers of Darwin's 36 to 106; 0 where Linux has none,
/// or where another Darwin number already has Linux's (the map must be
/// one-to-one): Darwin's `EOPNOTSUPP` (102) gives way to `ENOTSUP` (45),
/// both Linux's 95, since the file APIs return `ENOTSUP` (round 2a-4,
/// ADR-277), and `ENOATTR` (93) to `ENODATA` (96), both Linux's 61.
const DARWIN_TO_LINUX: [u8; 71] = [
    115, 114, 88, 89, 90, 91, 92, 93, 94, 95, // 36 EINPROGRESS .. 45 ENOTSUP
    96, 97, 98, 99, 100, 101, 102, 103, 104, 105, // 46 EPFNOSUPPORT .. 55 ENOBUFS
    106, 107, 108, 109, 110, 111, 40, 36, 112, 113, // 56 EISCONN .. 65 EHOSTUNREACH
    39, 0, 87, 122, 116, 66, 0, 0, 0, 0, // 66 ENOTEMPTY .. 75 EPROGMISMATCH
    0, 37, 38, 0, 0, 0, 0, 0, 75, 0, // 76 EPROCUNAVAIL .. 85 EBADEXEC
    0, 0, 0, 125, 43, 42, 84, 0, 74, 72, // 86 EBADARCH .. 95 EMULTIHOP
    61, 67, 63, 60, 71, 62, 0, 0, 131, 130, // 96 ENODATA .. 105 EOWNERDEAD
    0,   // 106 EQFULL
];

/// Where a Darwin error number without a Linux one goes: above Linux's.
pub const UNMAPPED: c_int = 1000;

/// The partial map `f`: Darwin's `e` in Linux's numbering, or `None`
/// outside its domain (1 to 34 but 11 are the same and need no entry).
const fn forward(e: c_int) -> Option<c_int> {
    match e {
        11 => Some(35),
        35 => Some(11),
        36..=106 => match DARWIN_TO_LINUX[(e - 36) as usize] {
            0 => Some(UNMAPPED + e),
            l => Some(l as c_int),
        },
        _ => None,
    }
}

/// The inverse of [`DARWIN_TO_LINUX`]: Darwin's number of each Linux one
/// below 256 that has one, else 0.
const LINUX_TO_DARWIN: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < DARWIN_TO_LINUX.len() {
        let l = DARWIN_TO_LINUX[i] as usize;
        if l != 0 {
            t[l] = 36 + i as u8;
        }
        i += 1;
    }
    t
};

/// The inverse of `f`: the Darwin number whose image is `l`, if any.
const fn backward(l: c_int) -> Option<c_int> {
    match l {
        35 => Some(11),
        11 => Some(35),
        _ if l > UNMAPPED + 35 && l <= UNMAPPED + 106 => {
            let e = l - UNMAPPED;
            if DARWIN_TO_LINUX[(e - 36) as usize] == 0 {
                Some(e)
            } else {
                None
            }
        }
        _ if l > 0 && l < 256 => match LINUX_TO_DARWIN[l as usize] {
            0 => None,
            e => Some(e as c_int),
        },
        _ => None,
    }
}

const fn permute_to_linux(e: c_int) -> c_int {
    if let Some(l) = forward(e) {
        return l;
    }
    // The end of a chain goes to its start.
    let mut y = e;
    while let Some(p) = backward(y) {
        y = p;
    }
    y
}

const fn permute_to_darwin(l: c_int) -> c_int {
    if let Some(e) = backward(l) {
        return e;
    }
    // The start of a chain goes to its end.
    let mut z = l;
    while let Some(n) = forward(z) {
        z = n;
    }
    z
}

/// Every value the permutation moves lies below this.
const SPAN: usize = (UNMAPPED + 107) as usize;

const fn table(to_linux: bool) -> [i16; SPAN] {
    let mut t = [0i16; SPAN];
    let mut i = 0;
    while i < SPAN {
        let v = if to_linux {
            permute_to_linux(i as c_int)
        } else {
            permute_to_darwin(i as c_int)
        };
        t[i] = v as i16;
        i += 1;
    }
    t
}

static TO_LINUX: [i16; SPAN] = table(true);
static TO_DARWIN: [i16; SPAN] = table(false);

/// Darwin's error number `e` in Linux's numbering.
#[inline]
pub fn to_linux(e: c_int) -> c_int {
    match TO_LINUX.get(e as usize) {
        Some(&l) if e >= 0 => c_int::from(l),
        _ => e,
    }
}

/// The inverse of [`to_linux`]: Linux's error number `l` as Darwin's.
#[inline]
pub fn to_darwin(l: c_int) -> c_int {
    match TO_DARWIN.get(l as usize) {
        Some(&e) if l >= 0 => c_int::from(e),
        _ => l,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mapping_is_a_permutation() {
        // Both ways over every value the tables cover and around them.
        for v in -5..(SPAN as c_int + 50) {
            assert_eq!(to_linux(to_darwin(v)), v, "{v}");
            assert_eq!(to_darwin(to_linux(v)), v, "{v}");
        }
        for v in [9999, 8999, 65535, c_int::MAX, c_int::MIN, -1] {
            assert_eq!(to_linux(to_darwin(v)), v, "{v}");
            assert_eq!(to_darwin(to_linux(v)), v, "{v}");
        }
        let mut seen = [false; SPAN];
        for &l in TO_LINUX.iter() {
            assert!(!seen[l as usize], "{l} twice");
            seen[l as usize] = true;
        }
    }

    #[test]
    fn darwins_common_errors_are_linuxs() {
        for (darwin, linux) in [
            // No error: the old inverse found 0 in the table's gaps and
            // gave 67 (EPROCLIM), so every success that set errno to 0
            // read back as error 1067 (BUG-0171, std_stdin).
            (0, 0),
            (1, 1),      // EPERM
            (2, 2),      // ENOENT
            (9, 9),      // EBADF
            (35, 11),    // EAGAIN
            (11, 35),    // EDEADLK
            (36, 115),   // EINPROGRESS
            (32, 32),    // EPIPE
            (54, 104),   // ECONNRESET
            (57, 107),   // ENOTCONN
            (60, 110),   // ETIMEDOUT
            (61, 111),   // ECONNREFUSED
            (48, 98),    // EADDRINUSE
            (62, 40),    // ELOOP
            (63, 36),    // ENAMETOOLONG
            (66, 39),    // ENOTEMPTY
            (78, 38),    // ENOSYS
            (45, 95),    // ENOTSUP, what the file APIs return
            (96, 61),    // ENODATA
            (102, 1102), // EOPNOTSUPP: Linux's 95 is ENOTSUP's
            (93, 1093),  // ENOATTR: Linux's 61 is ENODATA's
            (67, 1067),  // EPROCLIM
            (9999, 9999),
        ] {
            assert_eq!(to_linux(darwin), linux, "{darwin}");
            assert_eq!(to_darwin(linux), darwin, "{linux}");
        }
    }
}
