//! The targets of the code generator (07-backend.md §6, ADR-242): the one
//! table that knows a target's triple, LLVM data layout, object format,
//! OS, architecture, C calling convention, C data model and file names.
//! The driver (`--target`, `CIRKA_TARGET`), the code generator and the
//! tests read it from here.
//!
//! The data layouts are those of LLVM's
//! `llvm/lib/TargetParser/TargetDataLayout.cpp` (`computeX86DataLayout`,
//! `computeAArch64DataLayout`, with the mangling component of
//! `getManglingComponent`: `m:e` for ELF, `m:o` for Mach-O, `m:w` for
//! COFF on x86-64), as of the LLVM of the CI image (clang-23). The test
//! `tests/targets.rs` compares each with the one
//! `clang --target=<triple> -S -emit-llvm -x c /dev/null -o -` prints.

use std::fmt;

/// The object file format of a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectFormat {
    Elf,
    MachO,
    Coff,
}

/// The operating system of a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

/// The processor architecture of a target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

/// The C calling convention of a target, as the FFI lowers C signatures
/// (`ffi.rs`, 08-ffi.md §7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CAbi {
    /// x86-64 System V (Linux, macOS on Intel): the convention the FFI
    /// lowers aggregates for.
    SysV64,
    /// Microsoft x64: four argument slots shared by integers and floats,
    /// small integers not extended by the caller.
    Win64,
    /// AAPCS64 with Apple's changes (macOS on Apple silicon): the caller
    /// extends small integers to 32 bits.
    DarwinAarch64,
}

/// The C data model of a target: the size of C `long` (and, with it, of
/// `wchar_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataModel {
    /// LP64 (Linux, macOS): `long` and pointers of 64 bits, `wchar_t` a
    /// signed 32-bit integer. The frontends lower `CLong` and `CULong`
    /// (and aCHC's `CWchar`) with these sizes.
    Lp64,
    /// LLP64 (Windows): `long` of 32 bits and pointers of 64, `wchar_t` an
    /// unsigned 16-bit integer. The code generator refuses the uses of C
    /// `long` and `wchar_t` there (`check_target`, BUG-0200).
    Llp64,
}

impl CAbi {
    /// The name used in diagnostics.
    pub fn name(self) -> &'static str {
        match self {
            CAbi::SysV64 => "x86-64 System V",
            CAbi::Win64 => "Microsoft x64",
            CAbi::DarwinAarch64 => "Apple AArch64",
        }
    }
}

/// A target of the code generator.
#[derive(Debug, PartialEq, Eq)]
pub struct Target {
    /// The target's name (`--target`, `CIRKA_TARGET`), an LLVM triple.
    pub triple: &'static str,
    /// The triple the module names (`target triple`) and clang is given
    /// (`clang --target=`): [`Target::triple`], except on macOS, where it is
    /// the one clang computes from it with the deployment target
    /// ([`MACOS_MIN_VERSION`], ADR-274), so that clang does not override
    /// the module's triple (`-Woverride-module`).
    pub llvm_triple: &'static str,
    /// The LLVM data layout (`target datalayout`).
    pub data_layout: &'static str,
    pub format: ObjectFormat,
    pub os: Os,
    pub arch: Arch,
    pub c_abi: CAbi,
    /// The C data model: whether C `long` is 32 bits (BUG-0200).
    pub data_model: DataModel,
    /// The suffix of an executable (`.exe` on Windows).
    pub exe_suffix: &'static str,
    /// The suffix of an object file.
    pub obj_suffix: &'static str,
    /// The prefix and suffix of a static library's file name.
    pub staticlib: (&'static str, &'static str),
    /// The prefix and suffix of a dynamic library's file name.
    pub dylib: (&'static str, &'static str),
}

/// The oldest macOS the generated programs run on (the deployment target,
/// ADR-274): the first with arm64, and at least what Rust builds the
/// runtime for on both architectures (11.0 and 10.12). The macOS triples'
/// `llvm_triple` end with it.
pub const MACOS_MIN_VERSION: &str = "11.0.0";

/// Every supported target. The first is the default (`CIRKA_TARGET`
/// unset, no `--target`).
pub static TARGETS: [Target; 4] = [
    Target {
        triple: "x86_64-unknown-linux-gnu",
        llvm_triple: "x86_64-unknown-linux-gnu",
        data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
        format: ObjectFormat::Elf,
        os: Os::Linux,
        arch: Arch::X86_64,
        c_abi: CAbi::SysV64,
        data_model: DataModel::Lp64,
        exe_suffix: "",
        obj_suffix: ".o",
        staticlib: ("lib", ".a"),
        dylib: ("lib", ".so"),
    },
    Target {
        triple: "x86_64-apple-darwin",
        llvm_triple: "x86_64-apple-macosx11.0.0",
        data_layout: "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
        format: ObjectFormat::MachO,
        os: Os::MacOs,
        arch: Arch::X86_64,
        c_abi: CAbi::SysV64,
        data_model: DataModel::Lp64,
        exe_suffix: "",
        obj_suffix: ".o",
        staticlib: ("lib", ".a"),
        dylib: ("lib", ".dylib"),
    },
    Target {
        triple: "aarch64-apple-darwin",
        llvm_triple: "arm64-apple-macosx11.0.0",
        data_layout: "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-n32:64-S128-Fn32",
        format: ObjectFormat::MachO,
        os: Os::MacOs,
        arch: Arch::Aarch64,
        c_abi: CAbi::DarwinAarch64,
        data_model: DataModel::Lp64,
        exe_suffix: "",
        obj_suffix: ".o",
        staticlib: ("lib", ".a"),
        dylib: ("lib", ".dylib"),
    },
    Target {
        triple: "x86_64-pc-windows-msvc",
        llvm_triple: "x86_64-pc-windows-msvc",
        data_layout: "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
        format: ObjectFormat::Coff,
        os: Os::Windows,
        arch: Arch::X86_64,
        c_abi: CAbi::Win64,
        data_model: DataModel::Llp64,
        exe_suffix: ".exe",
        obj_suffix: ".obj",
        staticlib: ("", ".lib"),
        dylib: ("", ".dll"),
    },
];

/// The default target, x86_64-unknown-linux-gnu.
pub fn default_target() -> &'static Target {
    &TARGETS[0]
}

/// The table's target of the machine the compiler runs on (its OS and
/// architecture, `cfg!`), if it has one: the target of a build without
/// `--target` or `CIRKA_TARGET`, and the only one that links (ADR-262).
/// Unlike [`default_target`], which fixes the IR's reference text, it
/// depends on the host.
pub fn host_target() -> Option<&'static Target> {
    let os = if cfg!(target_os = "linux") {
        Os::Linux
    } else if cfg!(target_os = "macos") {
        Os::MacOs
    } else if cfg!(windows) {
        Os::Windows
    } else {
        return None;
    };
    let arch = if cfg!(target_arch = "x86_64") {
        Arch::X86_64
    } else if cfg!(target_arch = "aarch64") {
        Arch::Aarch64
    } else {
        return None;
    };
    TARGETS.iter().find(|t| t.os == os && t.arch == arch)
}

/// The target of the triple `triple`, if it is supported.
pub fn find(triple: &str) -> Option<&'static Target> {
    TARGETS.iter().find(|t| t.triple == triple)
}

/// The supported triples, separated by commas.
pub fn supported() -> String {
    TARGETS
        .iter()
        .map(|t| t.triple)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Other spellings of the default target, which [`lookup`] accepts (a
/// `CIRKA_TARGET` written before the table reached clang as it was).
pub const DEFAULT_ALIASES: [&str; 3] = [
    "x86_64-pc-linux-gnu",
    "x86_64-linux-gnu",
    "x86_64-unknown-linux",
];

/// The target of the triple `triple` (or of an alias of the default,
/// [`DEFAULT_ALIASES`]), or an error that lists the supported ones.
pub fn lookup(triple: &str) -> Result<&'static Target, String> {
    let alias = DEFAULT_ALIASES.contains(&triple).then(default_target);
    find(triple).or(alias).ok_or_else(|| {
        format!(
            "unknown target `{triple}` (supported targets: {})",
            supported()
        )
    })
}

impl Target {
    /// Whether this is the default target (x86_64-unknown-linux-gnu).
    pub fn is_default(&self) -> bool {
        self.triple == default_target().triple
    }

    /// The file name of the executable of `stem`.
    pub fn exe_name(&self, stem: &str) -> String {
        format!("{stem}{}", self.exe_suffix)
    }

    /// The file name of the object file of `stem`.
    pub fn obj_name(&self, stem: &str) -> String {
        format!("{stem}{}", self.obj_suffix)
    }

    /// The file name of the static library `name` (`libname.a`,
    /// `name.lib`).
    pub fn staticlib_name(&self, name: &str) -> String {
        format!("{}{name}{}", self.staticlib.0, self.staticlib.1)
    }

    /// The file name of the dynamic library `name` (`libname.so`,
    /// `libname.dylib`, `name.dll`).
    pub fn dylib_name(&self, name: &str) -> String {
        format!("{}{name}{}", self.dylib.0, self.dylib.1)
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.triple)
    }
}

#[cfg(test)]
mod host_tests {
    use super::*;

    /// The host's target is the table's entry of its OS and architecture.
    #[test]
    fn host_target_is_the_machines() {
        let h = host_target().map(|t| t.triple);
        if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            assert_eq!(h, Some("x86_64-unknown-linux-gnu"));
            assert!(host_target().unwrap().is_default());
        }
        if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(h, Some("aarch64-apple-darwin"));
        }
        if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            assert_eq!(h, Some("x86_64-apple-darwin"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table: the default first, one entry per triple, each consistent
    /// with its triple (format, OS, architecture, mangling of the data
    /// layout, C ABI) and with the file names of its platform.
    #[test]
    fn the_target_table_is_consistent() {
        assert_eq!(default_target().triple, "x86_64-unknown-linux-gnu");
        assert!(default_target().is_default());
        let mut seen = std::collections::HashSet::new();
        for t in &TARGETS {
            assert!(seen.insert(t.triple), "{} twice", t.triple);
            assert_eq!(find(t.triple), Some(t));
            assert_eq!(lookup(t.triple), Ok(t));
            assert_eq!(t.is_default(), t.triple == "x86_64-unknown-linux-gnu");
            let arch = t.triple.split('-').next().unwrap();
            assert_eq!(
                t.arch,
                match arch {
                    "x86_64" => Arch::X86_64,
                    "aarch64" => Arch::Aarch64,
                    a => panic!("{a}"),
                }
            );
            let (os, format, mangling) = if t.triple.contains("-linux") {
                (Os::Linux, ObjectFormat::Elf, "-m:e-")
            } else if t.triple.contains("-darwin") {
                (Os::MacOs, ObjectFormat::MachO, "-m:o-")
            } else {
                (Os::Windows, ObjectFormat::Coff, "-m:w-")
            };
            assert_eq!((t.os, t.format), (os, format), "{}", t.triple);
            assert!(t.data_layout.starts_with('e'), "{}", t.triple);
            assert!(t.data_layout.contains(mangling), "{}", t.triple);
            // 64-bit pointers (no `p:32:32`) and 64-bit integers aligned.
            assert!(!t.data_layout.contains("-p:32:32"), "{}", t.triple);
            assert!(t.data_layout.contains("-i64:64-"), "{}", t.triple);
            let abi = match (t.os, t.arch) {
                (Os::Windows, _) => CAbi::Win64,
                (Os::MacOs, Arch::Aarch64) => CAbi::DarwinAarch64,
                _ => CAbi::SysV64,
            };
            assert_eq!(t.c_abi, abi, "{}", t.triple);
            // C `long` is 32 bits on Windows only (LLP64).
            let model = if t.os == Os::Windows {
                DataModel::Llp64
            } else {
                DataModel::Lp64
            };
            assert_eq!(t.data_model, model, "{}", t.triple);
            assert_eq!(t.to_string(), t.triple);
            // The module's triple: the name, but on macOS the one clang
            // computes (Darwin's arch name, the deployment target).
            if t.os == Os::MacOs {
                let arch = if t.arch == Arch::Aarch64 {
                    "arm64"
                } else {
                    "x86_64"
                };
                let want = format!("{arch}-apple-macosx{MACOS_MIN_VERSION}");
                assert_eq!(t.llvm_triple, want, "{}", t.triple);
            } else {
                assert_eq!(t.llvm_triple, t.triple);
            }
        }
        let win = find("x86_64-pc-windows-msvc").unwrap();
        assert_eq!(win.exe_name("hello"), "hello.exe");
        assert_eq!(win.obj_name("hello"), "hello.obj");
        assert_eq!(win.staticlib_name("cirka_rt"), "cirka_rt.lib");
        assert_eq!(win.dylib_name("hello"), "hello.dll");
        let mac = find("aarch64-apple-darwin").unwrap();
        assert_eq!(mac.exe_name("hello"), "hello");
        assert_eq!(mac.staticlib_name("cirka_rt"), "libcirka_rt.a");
        assert_eq!(mac.dylib_name("hello"), "libhello.dylib");
        let linux = default_target();
        assert_eq!(linux.obj_name("hello"), "hello.o");
        assert_eq!(linux.dylib_name("hello"), "libhello.so");
    }

    /// An unknown triple is an error that names it and lists every
    /// supported target.
    #[test]
    fn unknown_triples_list_the_supported_ones() {
        let e = lookup("riscv64-unknown-linux-gnu").unwrap_err();
        assert!(e.contains("`riscv64-unknown-linux-gnu`"), "{e}");
        for t in &TARGETS {
            assert!(e.contains(t.triple), "{e}");
        }
        assert!(find("").is_none());
        assert!(find("x86_64-unknown-linux").is_none());
        // The aliases of the default target.
        for a in DEFAULT_ALIASES {
            assert_eq!(lookup(a), Ok(default_target()), "{a}");
            assert!(find(a).is_none(), "{a}");
        }
    }
}
