//! The Universal CRT's error numbers in Linux's numbering, and the Win32
//! errors of the Windows layer's own shims (05-runtime.md §12, ADR-279).
//!
//! Compiled on every OS, so that the unit tests check the mapping on
//! Linux too; only `windows.rs` uses it.
//!
//! As for Darwin (`darwin_errno.rs`, ADR-273), the mapping is a
//! permutation of all `c_int`s, so that `to_linux(to_ucrt(v)) == v` and
//! `to_ucrt(to_linux(e)) == e` for every value: a program that sets `errno`
//! and reads it back gets what it set. It is built from a partial
//! one-to-one map `f` (UCRT to Linux):
//!
//! - 0 to 34 are the same, except 26, which the UCRT does not have (its
//!   `ETXTBSY` is 139, Linux's 26);
//! - 36 to 42 and the POSIX supplement 100 to 140 go by [`PAIRS`] (the
//!   SDK's `errno.h`, Linux's `asm-generic/errno*.h`); a UCRT error Linux
//!   does not have goes to `1000 + e`, above Linux's numbers.
//!
//! A value outside `f`'s domain ends a chain of `f`; the permutation sends
//! it to the chain's start, which closes every chain into a cycle. Values no
//! OS produces (such as 9999) are in no chain and map to themselves.

#![allow(dead_code)]

use core::ffi::c_int;

/// Where a UCRT error number without a Linux one goes: above Linux's.
pub const UNMAPPED: c_int = 1000;

/// The UCRT numbers that are not Linux's, with Linux's (0: none, so
/// `1000 + e`). `EOPNOTSUPP` (130) takes Linux's 95 and `ENOTSUP` (129)
/// gives way, as Darwin's do; `EWOULDBLOCK` (140) gives way to `EAGAIN`
/// (11), both Linux's 11. The shims of `windows.rs` report `EAGAIN`.
const PAIRS: [(c_int, c_int); 46] = [
    (36, 35),   // EDEADLK
    (38, 36),   // ENAMETOOLONG
    (39, 37),   // ENOLCK
    (40, 38),   // ENOSYS
    (41, 39),   // ENOTEMPTY
    (42, 84),   // EILSEQ
    (80, 0),    // STRUNCATE
    (100, 98),  // EADDRINUSE
    (101, 99),  // EADDRNOTAVAIL
    (102, 97),  // EAFNOSUPPORT
    (103, 114), // EALREADY
    (104, 74),  // EBADMSG
    (105, 125), // ECANCELED
    (106, 103), // ECONNABORTED
    (107, 111), // ECONNREFUSED
    (108, 104), // ECONNRESET
    (109, 89),  // EDESTADDRREQ
    (110, 113), // EHOSTUNREACH
    (111, 43),  // EIDRM
    (112, 115), // EINPROGRESS
    (113, 106), // EISCONN
    (114, 40),  // ELOOP
    (115, 90),  // EMSGSIZE
    (116, 100), // ENETDOWN
    (117, 102), // ENETRESET
    (118, 101), // ENETUNREACH
    (119, 105), // ENOBUFS
    (120, 61),  // ENODATA
    (121, 67),  // ENOLINK
    (122, 42),  // ENOMSG
    (123, 92),  // ENOPROTOOPT
    (124, 63),  // ENOSR
    (125, 60),  // ENOSTR
    (126, 107), // ENOTCONN
    (127, 131), // ENOTRECOVERABLE
    (128, 88),  // ENOTSOCK
    (129, 0),   // ENOTSUP
    (130, 95),  // EOPNOTSUPP
    (131, 0),   // EOTHER
    (132, 75),  // EOVERFLOW
    (133, 130), // EOWNERDEAD
    (134, 71),  // EPROTO
    (135, 93),  // EPROTONOSUPPORT
    (136, 91),  // EPROTOTYPE
    (137, 62),  // ETIME
    (138, 110), // ETIMEDOUT
];

/// `ETXTBSY` and `EWOULDBLOCK` (139, 140), after [`PAIRS`].
const LATE: [(c_int, c_int); 2] = [(139, 26), (140, 0)];

/// Whether `e` maps to itself (0 to 34 but 26).
const fn identity(e: usize) -> bool {
    e <= 34 && e != 26
}

/// The numbers [`FWD`] and [`BWD`] cover: every UCRT error number, and
/// every Linux one that a UCRT number maps to.
const LOW: usize = 141;

/// Outside the partial map.
const NONE: i16 = -1;

/// `f` over 0 to 140: Linux's number of each UCRT one, or [`NONE`].
const FWD: [i16; LOW] = {
    let mut t = [NONE; LOW];
    let mut e = 0;
    while e < LOW {
        if identity(e) {
            t[e] = e as i16;
        }
        e += 1;
    }
    let mut i = 0;
    while i < PAIRS.len() + LATE.len() {
        let (e, l) = if i < PAIRS.len() {
            PAIRS[i]
        } else {
            LATE[i - PAIRS.len()]
        };
        t[e as usize] = if l == 0 {
            (UNMAPPED + e) as i16
        } else {
            l as i16
        };
        i += 1;
    }
    t
};

/// The inverse of [`FWD`] for Linux's numbers below [`LOW`]: the UCRT
/// number whose image each one is, or [`NONE`].
const BWD: [i16; LOW] = {
    let mut t = [NONE; LOW];
    let mut e = 0;
    while e < LOW {
        let l = FWD[e];
        if l >= 0 && (l as usize) < LOW {
            t[l as usize] = e as i16;
        }
        e += 1;
    }
    t
};

/// The partial map `f`: the UCRT's `e` in Linux's numbering, or `None`
/// outside its domain.
const fn forward(e: c_int) -> Option<c_int> {
    if e >= 0 && (e as usize) < LOW && FWD[e as usize] != NONE {
        Some(FWD[e as usize] as c_int)
    } else {
        None
    }
}

/// The inverse of `f`: the UCRT number whose image is `l`, if any.
const fn backward(l: c_int) -> Option<c_int> {
    if l >= 0 && (l as usize) < LOW {
        return if BWD[l as usize] != NONE {
            Some(BWD[l as usize] as c_int)
        } else {
            None
        };
    }
    let e = l - UNMAPPED;
    if e > 0 && (e as usize) < LOW && FWD[e as usize] as c_int == l {
        Some(e)
    } else {
        None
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

const fn permute_to_ucrt(l: c_int) -> c_int {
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
const SPAN: usize = UNMAPPED as usize + LOW;

const fn table(to_linux: bool) -> [i16; SPAN] {
    let mut t = [0i16; SPAN];
    let mut i = 0;
    while i < SPAN {
        let v = if to_linux {
            permute_to_linux(i as c_int)
        } else {
            permute_to_ucrt(i as c_int)
        };
        t[i] = v as i16;
        i += 1;
    }
    t
}

static TO_LINUX: [i16; SPAN] = table(true);
static TO_UCRT: [i16; SPAN] = table(false);

/// The UCRT's error number `e` in Linux's numbering.
#[inline]
pub fn to_linux(e: c_int) -> c_int {
    match TO_LINUX.get(e as usize) {
        Some(&l) if e >= 0 => c_int::from(l),
        _ => e,
    }
}

/// The inverse of [`to_linux`]: Linux's error number `l` as the UCRT's.
#[inline]
pub fn to_ucrt(l: c_int) -> c_int {
    match TO_UCRT.get(l as usize) {
        Some(&e) if l >= 0 => c_int::from(e),
        _ => l,
    }
}

/// Linux's error number for the Win32 error `code` (`GetLastError`) of a
/// shim of `windows.rs`, as Rust's standard library and the UCRT's
/// `_dosmaperr` read them; `EIO` for an error the table does not know.
pub fn win32_to_linux(code: u32) -> c_int {
    match code {
        1 => 22,               // ERROR_INVALID_FUNCTION: EINVAL
        2 | 3 => 2,            // ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND: ENOENT
        4 => 24,               // ERROR_TOO_MANY_OPEN_FILES: EMFILE
        5 => 13,               // ERROR_ACCESS_DENIED: EACCES
        6 => 9,                // ERROR_INVALID_HANDLE: EBADF
        7 | 8 | 14 => 12, // ERROR_ARENA_TRASHED, ERROR_NOT_ENOUGH_MEMORY, ERROR_OUTOFMEMORY: ENOMEM
        15 => 2,          // ERROR_INVALID_DRIVE: ENOENT
        16 => 13,         // ERROR_CURRENT_DIRECTORY: EACCES
        17 => 18,         // ERROR_NOT_SAME_DEVICE: EXDEV
        18 => 2,          // ERROR_NO_MORE_FILES: ENOENT
        19 => 30,         // ERROR_WRITE_PROTECT: EROFS
        32 | 33 => 16,    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION: EBUSY
        50 => 95,         // ERROR_NOT_SUPPORTED: EOPNOTSUPP
        53 | 67 => 2,     // ERROR_BAD_NETPATH, ERROR_BAD_NET_NAME: ENOENT
        80 | 183 => 17,   // ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS: EEXIST
        87 => 22,         // ERROR_INVALID_PARAMETER: EINVAL
        109 | 232 | 233 => 32, // ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_NOT_CONNECTED: EPIPE
        112 => 28,        // ERROR_DISK_FULL: ENOSPC
        120 => 38,        // ERROR_CALL_NOT_IMPLEMENTED: ENOSYS
        122 => 34,        // ERROR_INSUFFICIENT_BUFFER: ERANGE
        123 => 22,        // ERROR_INVALID_NAME: EINVAL
        131 => 22,        // ERROR_NEGATIVE_SEEK: EINVAL
        132 => 29,        // ERROR_SEEK_ON_DEVICE: ESPIPE
        145 => 39,        // ERROR_DIR_NOT_EMPTY: ENOTEMPTY
        161 => 2,         // ERROR_BAD_PATHNAME: ENOENT
        170 => 16,        // ERROR_BUSY: EBUSY
        206 => 36,        // ERROR_FILENAME_EXCED_RANGE: ENAMETOOLONG
        258 | 1460 => 110, // WAIT_TIMEOUT, ERROR_TIMEOUT: ETIMEDOUT
        267 => 20,        // ERROR_DIRECTORY: ENOTDIR
        995 => 125,       // ERROR_OPERATION_ABORTED: ECANCELED
        998 => 14,        // ERROR_NOACCESS: EFAULT
        1113 => 84,       // ERROR_NO_UNICODE_TRANSLATION: EILSEQ
        1314 => 1,        // ERROR_PRIVILEGE_NOT_HELD: EPERM
        1455 | 1816 => 12, // ERROR_COMMITMENT_LIMIT, ERROR_NOT_ENOUGH_QUOTA: ENOMEM
        1921 => 40,       // ERROR_CANT_RESOLVE_FILENAME: ELOOP
        _ => 5,           // EIO
    }
}

/// Linux's error number for the `NTSTATUS` `s` of a failed
/// `BCryptGenRandom`; `EIO` for one the table does not know.
pub fn ntstatus_to_linux(s: i32) -> c_int {
    match s as u32 {
        0xC000_0008 => 9,  // STATUS_INVALID_HANDLE: EBADF
        0xC000_000D => 22, // STATUS_INVALID_PARAMETER: EINVAL
        0xC000_0017 => 12, // STATUS_NO_MEMORY: ENOMEM
        0xC000_00BB => 95, // STATUS_NOT_SUPPORTED: EOPNOTSUPP
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mapping_is_a_permutation() {
        for v in -5..(SPAN as c_int + 50) {
            assert_eq!(to_linux(to_ucrt(v)), v, "{v}");
            assert_eq!(to_ucrt(to_linux(v)), v, "{v}");
        }
        for v in [9999, 8999, 65535, c_int::MAX, c_int::MIN, -1] {
            assert_eq!(to_linux(to_ucrt(v)), v, "{v}");
            assert_eq!(to_ucrt(to_linux(v)), v, "{v}");
        }
        let mut seen = [false; SPAN];
        for &l in TO_LINUX.iter() {
            assert!(!seen[l as usize], "{l} twice");
            seen[l as usize] = true;
        }
    }

    #[test]
    fn the_partial_map_is_one_to_one() {
        let mut images = std::collections::HashMap::new();
        for e in 0..SPAN as c_int {
            if let Some(l) = forward(e) {
                assert!(
                    images.insert(l, e).is_none(),
                    "{e} and {:?} -> {l}",
                    images.get(&l)
                );
            }
        }
    }

    #[test]
    fn ucrts_common_errors_are_linuxs() {
        for (ucrt, linux) in [
            (0, 0),
            (1, 1),      // EPERM
            (2, 2),      // ENOENT
            (9, 9),      // EBADF
            (11, 11),    // EAGAIN
            (13, 13),    // EACCES
            (17, 17),    // EEXIST
            (22, 22),    // EINVAL
            (32, 32),    // EPIPE
            (34, 34),    // ERANGE
            (36, 35),    // EDEADLK
            (38, 36),    // ENAMETOOLONG
            (40, 38),    // ENOSYS
            (41, 39),    // ENOTEMPTY
            (42, 84),    // EILSEQ
            (100, 98),   // EADDRINUSE
            (107, 111),  // ECONNREFUSED
            (108, 104),  // ECONNRESET
            (112, 115),  // EINPROGRESS
            (126, 107),  // ENOTCONN
            (130, 95),   // EOPNOTSUPP
            (138, 110),  // ETIMEDOUT
            (139, 26),   // ETXTBSY
            (129, 1129), // ENOTSUP: Linux's 95 is EOPNOTSUPP's
            (140, 1140), // EWOULDBLOCK: Linux's 11 is EAGAIN's
            (80, 1080),  // STRUNCATE
            (9999, 9999),
        ] {
            assert_eq!(to_linux(ucrt), linux, "{ucrt}");
            assert_eq!(to_ucrt(linux), ucrt, "{linux}");
        }
    }

    #[test]
    fn win32_errors() {
        for (code, linux) in [
            (2, 2),
            (3, 2),
            (5, 13),
            (6, 9),
            (8, 12),
            (32, 16),
            (80, 17),
            (87, 22),
            (109, 32),
            (145, 39),
            (183, 17),
            (206, 36),
            (267, 20),
            (1113, 84),
            (12345, 5),
        ] {
            assert_eq!(win32_to_linux(code), linux, "{code}");
        }
        assert_eq!(ntstatus_to_linux(0xC000_000Du32 as i32), 22);
        assert_eq!(ntstatus_to_linux(0xC000_0001u32 as i32), 5);
    }
}
