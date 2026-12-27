//! The choice of the kernels (19-dense-simd.md §8.4): the CPU is examined
//! once, at the first kernel call (never at start-up, §8.8), and the result
//! is kept in an `AtomicU8`.
//!
//! - x86_64: `cpuid` leaf 1 (ECX: FMA bit 12, OSXSAVE bit 27, AVX bit 28,
//!   F16C bit 29), leaf 7 (EBX: AVX2 bit 5) and `xgetbv(0)` (the XMM and YMM
//!   states, bits 1 and 2). With all of them the AVX2 kernels run.
//! - aarch64: Advanced SIMD (NEON) is part of every AArch64 target Rust
//!   supports, so the NEON kernels run without any examination (§8.5).
//! - Other targets take the scalar kernels.
//! - `CIRKA_DENSE_KERNELS=scalar` (read once, with the detection) pins the
//!   scalar kernels; empty, `auto` or any other value means detection.
//!
//! Several threads may examine the CPU at the same time: each stores the
//! same value, so relaxed atomics suffice (§8.6).

use core::sync::atomic::{AtomicU8, Ordering};

/// The kernels a call runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// The scalar kernels of `cirka-kernels`.
    Scalar,
    /// The x86_64 kernels with AVX2, FMA and F16C.
    Avx2,
    /// The arm64 kernels with Advanced SIMD (NEON).
    Neon,
}

impl Path {
    /// The value `cirka_dense_kernels` reports: 0 = scalar, 1 = AVX2,
    /// 2 = NEON (§8.2).
    pub const fn code(self) -> i64 {
        match self {
            Path::Scalar => 0,
            Path::Avx2 => 1,
            Path::Neon => 2,
        }
    }

    /// The value kept in [`PATH`] (0 is "not examined yet").
    const fn stored(self) -> u8 {
        match self {
            Path::Scalar => 1,
            Path::Avx2 => 2,
            Path::Neon => 3,
        }
    }
}

/// 0 = not examined yet, 1 = scalar, 2 = AVX2, 3 = NEON.
static PATH: AtomicU8 = AtomicU8::new(0);

/// The kernels in use, examining the CPU and `CIRKA_DENSE_KERNELS` at the
/// first call.
pub fn path() -> Path {
    match PATH.load(Ordering::Relaxed) {
        1 => Path::Scalar,
        2 => Path::Avx2,
        3 => Path::Neon,
        _ => {
            let p = choose(crate::sys::env(c"CIRKA_DENSE_KERNELS"), detect());
            PATH.store(p.stored(), Ordering::Relaxed);
            p
        }
    }
}

/// Forgets the choice, so that the next call examines the CPU again (for
/// the test of concurrent detection).
#[cfg(test)]
pub fn reset_for_test() {
    PATH.store(0, Ordering::Relaxed);
}

/// The meaning of the value of `CIRKA_DENSE_KERNELS`: `scalar` pins the
/// scalar kernels; anything else (unset, empty, `auto`, another word) wants
/// the kernels the CPU supports.
pub fn scalar_wanted(v: Option<&[u8]>) -> bool {
    v == Some(b"scalar")
}

/// The kernels for the value `env` of `CIRKA_DENSE_KERNELS` on a CPU whose
/// best kernels are `best`.
pub fn choose(env: Option<&[u8]>, best: Path) -> Path {
    if scalar_wanted(env) {
        Path::Scalar
    } else {
        best
    }
}

/// What the x86_64 CPU and the OS report, as raw values: the inputs of
/// [`choose_x86`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct X86Report {
    /// ECX of `cpuid` leaf 1.
    pub leaf1_ecx: u32,
    /// EBX of `cpuid` leaf 7, sub-leaf 0; `None` when the largest leaf
    /// (EAX of leaf 0) is below 7.
    pub leaf7_ebx: Option<u32>,
    /// XCR0 from `xgetbv(0)`; `None` when OSXSAVE (leaf 1 ECX bit 27) is
    /// clear, since `xgetbv` then raises #UD and is not executed.
    pub xcr0: Option<u64>,
}

/// The x86_64 kernels for a CPU that reports `r` and the value `env` of
/// `CIRKA_DENSE_KERNELS` (§8.4). A pure function, so every combination is
/// testable on any runner. AVX2 needs all of: FMA (leaf 1 ECX bit 12),
/// OSXSAVE (bit 27), AVX (bit 28), F16C (bit 29), leaf 7 present with AVX2
/// (EBX bit 5), and XCR0 bits 1 and 2 (the OS saves the XMM and YMM
/// registers). Anything missing gives the scalar kernels.
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub fn choose_x86(r: X86Report, env: Option<&[u8]>) -> Path {
    const FMA: u32 = 1 << 12;
    const OSXSAVE: u32 = 1 << 27;
    const AVX: u32 = 1 << 28;
    const F16C: u32 = 1 << 29;
    const AVX2: u32 = 1 << 5;
    const XMM_YMM: u64 = 0b110;
    let need1 = FMA | OSXSAVE | AVX | F16C;
    let leaf1 = r.leaf1_ecx & need1 == need1;
    let leaf7 = r.leaf7_ebx.is_some_and(|b| b & AVX2 != 0);
    let os = r.xcr0.is_some_and(|x| x & XMM_YMM == XMM_YMM);
    let best = if leaf1 && leaf7 && os {
        Path::Avx2
    } else {
        Path::Scalar
    };
    choose(env, best)
}

/// The best kernels this CPU supports.
#[cfg(target_arch = "x86_64")]
pub fn detect() -> Path {
    choose_x86(report(), None)
}

/// The best kernels this CPU supports: the NEON ones, since Advanced SIMD
/// is part of the target (the module is compiled only with `neon`).
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
pub fn detect() -> Path {
    Path::Neon
}

/// The best kernels this CPU supports: the scalar ones (no SIMD kernels
/// for this target).
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "aarch64", target_feature = "neon")
)))]
pub fn detect() -> Path {
    Path::Scalar
}

/// Reads `cpuid` leaves 0, 1 and 7 and, only when OSXSAVE is set, XCR0.
#[cfg(target_arch = "x86_64")]
pub fn report() -> X86Report {
    const OSXSAVE: u32 = 1 << 27;
    let max_leaf = cpuid(0).0;
    let leaf1_ecx = if max_leaf >= 1 { cpuid(1).2 } else { 0 };
    let leaf7_ebx = (max_leaf >= 7).then(|| cpuid(7).1);
    let xcr0 = if leaf1_ecx & OSXSAVE != 0 {
        // SAFETY: OSXSAVE (CPUID.1:ECX bit 27) is set, checked just above:
        // the OS has enabled XSAVE, so `xgetbv` exists and does not raise
        // #UD.
        Some(unsafe { xgetbv0() })
    } else {
        None
    };
    X86Report {
        leaf1_ecx,
        leaf7_ebx,
        xcr0,
    }
}

/// `cpuid` with the leaf `leaf` and the subleaf 0: (EAX, EBX, ECX, EDX).
#[cfg(target_arch = "x86_64")]
fn cpuid(leaf: u32) -> (u32, u32, u32, u32) {
    // SAFETY: every x86_64 CPU has `cpuid`; it only reads the CPU's
    // identification. (Newer toolchains declare the intrinsic safe, hence
    // the `allow`.)
    #[allow(unused_unsafe)]
    let r = unsafe { core::arch::x86_64::__cpuid_count(leaf, 0) };
    (r.eax, r.ebx, r.ecx, r.edx)
}

/// `xgetbv` with ECX = 0: the state components the OS saves (XCR0).
///
/// # Safety
/// CPUID.1:ECX.OSXSAVE (bit 27) must be set; otherwise the instruction
/// raises #UD.
#[cfg(target_arch = "x86_64")]
unsafe fn xgetbv0() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: the caller checked OSXSAVE, so the instruction exists and is
    // enabled; it reads XCR0 into EDX:EAX and touches nothing else.
    unsafe {
        core::arch::asm!(
            "xgetbv",
            in("ecx") 0u32,
            out("eax") lo,
            out("edx") hi,
            options(nomem, nostack, preserves_flags),
        );
    }
    (u64::from(hi) << 32) | u64::from(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_pins_only_with_scalar() {
        assert!(scalar_wanted(Some(b"scalar")));
        assert!(!scalar_wanted(None));
        assert!(!scalar_wanted(Some(b"")));
        assert!(!scalar_wanted(Some(b"auto")));
        assert!(!scalar_wanted(Some(b"Scalar")));
        assert!(!scalar_wanted(Some(b"scalar ")));
        assert!(!scalar_wanted(Some(b"avx2")));
        for best in [Path::Scalar, Path::Avx2, Path::Neon] {
            assert_eq!(choose(Some(b"scalar"), best), Path::Scalar);
            assert_eq!(choose(None, best), best);
            assert_eq!(choose(Some(b"auto"), best), best);
            assert_eq!(choose(Some(b"neon"), best), best);
        }
    }

    #[test]
    fn the_codes_are_those_of_the_entry_point() {
        assert_eq!(Path::Scalar.code(), 0);
        assert_eq!(Path::Avx2.code(), 1);
        assert_eq!(Path::Neon.code(), 2);
    }

    /// Every bit the AVX2 kernels need, as a CPU with them reports it.
    const ALL: X86Report = X86Report {
        leaf1_ecx: (1 << 12) | (1 << 27) | (1 << 28) | (1 << 29),
        leaf7_ebx: Some(1 << 5),
        xcr0: Some(0b111),
    };

    #[test]
    fn avx2_needs_every_bit() {
        assert_eq!(choose_x86(ALL, None), Path::Avx2);
        assert_eq!(choose_x86(ALL, Some(b"auto")), Path::Avx2);
        assert_eq!(choose_x86(ALL, Some(b"")), Path::Avx2);
        let without = |f: fn(&mut X86Report)| {
            let mut r = ALL;
            f(&mut r);
            choose_x86(r, None)
        };
        // No AVX2.
        assert_eq!(without(|r| r.leaf7_ebx = Some(0)), Path::Scalar);
        // AVX2 without FMA, without F16C, without AVX.
        assert_eq!(without(|r| r.leaf1_ecx &= !(1 << 12)), Path::Scalar);
        assert_eq!(without(|r| r.leaf1_ecx &= !(1 << 29)), Path::Scalar);
        assert_eq!(without(|r| r.leaf1_ecx &= !(1 << 28)), Path::Scalar);
        // OSXSAVE clear: XCR0 is not read.
        assert_eq!(
            without(|r| {
                r.leaf1_ecx &= !(1 << 27);
                r.xcr0 = None;
            }),
            Path::Scalar
        );
        // OSXSAVE clear even with an XCR0 value.
        assert_eq!(without(|r| r.leaf1_ecx &= !(1 << 27)), Path::Scalar);
        // XCR0 without the YMM state, or without the XMM state.
        assert_eq!(without(|r| r.xcr0 = Some(0b011)), Path::Scalar);
        assert_eq!(without(|r| r.xcr0 = Some(0b101)), Path::Scalar);
        // The largest leaf below 7: leaf 7 is not read.
        assert_eq!(without(|r| r.leaf7_ebx = None), Path::Scalar);
        // Nothing at all.
        let none = X86Report {
            leaf1_ecx: 0,
            leaf7_ebx: None,
            xcr0: None,
        };
        assert_eq!(choose_x86(none, None), Path::Scalar);
        // The variable pins the scalar kernels on a CPU with everything.
        assert_eq!(choose_x86(ALL, Some(b"scalar")), Path::Scalar);
    }

    /// On aarch64 the NEON kernels run unless the variable pins the scalar
    /// ones (§8.5).
    #[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
    #[test]
    fn neon_is_always_there_on_aarch64() {
        assert_eq!(detect(), Path::Neon);
        assert_eq!(choose(None, detect()), Path::Neon);
        assert_eq!(choose(Some(b"scalar"), detect()), Path::Scalar);
    }

    /// The detection agrees with the standard library's.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn detection_agrees_with_std() {
        let std_says = std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("f16c");
        assert_eq!(detect() == Path::Avx2, std_says);
        let r = report();
        assert_eq!(r.xcr0.is_some(), r.leaf1_ecx & (1 << 27) != 0);
    }
}
