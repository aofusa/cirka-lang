//! The platform layer (05-runtime.md §12, ADR-258): the only part of the
//! runtime that knows the OS. The runtime depends only on the C library.
//!
//! - `posix.rs`: the functions Linux and macOS share at the same ABI.
//! - `linux.rs` (x86-64 Linux, glibc) and `macos.rs` (x86-64 and arm64
//!   macOS, libSystem): each OS's constants and structure layouts, the
//!   functions only it has, and one form of each portable function below.
//!
//! The rest of the runtime uses `sys::` names whose meaning is the same
//! on every OS. Where Linux has a call of its own, the portable function
//! names what the runtime needs, and each OS module implements it:
//! [`errno_location`], [`linux_errno`] / [`os_errno`], [`random_bytes`],
//! [`pipe_cloexec`], [`socket_nonblock`], [`accept_nonblock`],
//! [`advise_hugepage`], [`environ_ptr`], [`stack_size`] and
//! [`fd_closing`] (before the runtime closes a descriptor); the signal
//! sets through `sigset_t::{EMPTY, FULL, from_mask, add, remove,
//! contains}` and the actions through `sigaction_t::new`. What an OS does
//! not have yet ends the program with "... is not supported on macOS yet"
//! ([`unsupported`]), never with undefined behaviour.
//! - `windows.rs` (x86-64 Windows, the Universal CRT and Win32,
//!   FEAT-0054): the same names over the UCRT and kernel32 (ADR-278); the
//!   pure parts (errors, UTF-8 and UTF-16, the command line, the clocks)
//!   are in `windows_errno.rs` and `windows_util.rs`, compiled everywhere
//!   so that their unit tests run on Linux.

#![allow(non_camel_case_types)]

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

// Darwin's error numbers in Linux's numbering: compiled everywhere so
// that the unit tests check the mapping on Linux too.
mod darwin_errno;

#[cfg(unix)]
mod posix;
#[cfg(unix)]
pub use posix::*;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

// The pure parts of the Windows layer: compiled everywhere, as
// `darwin_errno`, so that the unit tests check them on Linux too.
mod windows_errno;
mod windows_util;

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!(
    "cirka-runtime: the platform layer supports Linux, macOS and Windows only (05-runtime.md §12)"
);

/// Ends the program because the runtime does not support `what` on this
/// OS yet: a clear message and exit code 2, instead of a call that would
/// misbehave.
#[cold]
#[allow(dead_code)]
pub fn unsupported(what: &str) -> ! {
    let mut msg = [0u8; 160];
    let mut n = 0;
    for part in [
        b"cirka: ",
        what.as_bytes(),
        b" is not supported on ",
        OS_NAME.as_bytes(),
        b" yet",
    ] {
        for &b in part {
            if n < msg.len() {
                msg[n] = b;
                n += 1;
            }
        }
    }
    crate::io::fatal(&msg[..n], 2)
}

/// The name of the OS in messages.
#[cfg(target_os = "linux")]
pub const OS_NAME: &str = "Linux";
#[cfg(target_os = "macos")]
pub const OS_NAME: &str = "macOS";
#[cfg(target_os = "windows")]
pub const OS_NAME: &str = "Windows";

/// Reads an environment variable as a byte slice (without the NUL).
pub fn env(name: &core::ffi::CStr) -> Option<&'static [u8]> {
    // SAFETY: getenv returns NULL or a NUL-terminated string that lives as
    // long as the environment is not modified (the runtime never modifies it).
    unsafe {
        let p = getenv(name.as_ptr());
        if p.is_null() {
            return None;
        }
        Some(core::ffi::CStr::from_ptr(p).to_bytes())
    }
}

/// Parses sizes such as `512M`, `64k`, `1G` or plain bytes.
pub fn parse_size(s: &[u8]) -> Option<usize> {
    let (digits, mult) = match s.last()? {
        b'k' | b'K' => (&s[..s.len() - 1], 1usize << 10),
        b'm' | b'M' => (&s[..s.len() - 1], 1 << 20),
        b'g' | b'G' => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    if digits.is_empty() {
        return None;
    }
    let mut n: usize = 0;
    for &d in digits {
        if !d.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add((d - b'0') as usize)?;
    }
    n.checked_mul(mult)
}
