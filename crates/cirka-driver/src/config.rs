//! Tool configuration read from the environment (`.env`, see `.env.sample`).
//!
//! External tool paths and versions are never hard-coded elsewhere; every
//! component that runs `clang`, `z3`, ... goes through [`Config`].

use crate::layout::{self, Layout};
use std::path::PathBuf;

/// Environment-dependent settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `CIRKA_CLANG`: compiles generated LLVM IR and links.
    pub clang: String,
    /// Whether `clang` is the installed layout's (`libexec/llvm/bin/clang`,
    /// taken because `CIRKA_CLANG` was unset), next to which the archive
    /// ships `ld.lld` and `ld64.lld`; false for a clang from `CIRKA_CLANG`
    /// (also one that names the layout's own clang) or `PATH`. On a Mac, only
    /// this clang links macOS programs with lld
    /// ([`crate::native::macos_uses_lld`], ADR-262); off macOS, only this
    /// clang's links add `-fuse-ld=lld`
    /// ([`crate::native::links_with_layout_lld`], FEAT-0347).
    pub clang_in_layout: bool,
    /// `CIRKA_OPT`: LLVM `opt` (IR verification in tests).
    pub opt: String,
    /// `CIRKA_LLC`: LLVM `llc`.
    pub llc: String,
    /// `CIRKA_AR`: the archiver of `--emit=staticlib` (`llvm-ar`, ADR-236).
    pub ar: String,
    /// `CIRKA_OBJCOPY`: `llvm-objcopy`, which makes the runtime's symbols
    /// of a `--emit=staticlib` local (ADR-289).
    pub objcopy: String,
    /// `CIRKA_NM`: LLVM `nm`: lists the runtime's weak C math functions for
    /// `--emit=staticlib` (ADR-289), and the symbols of libraries in tests.
    pub nm: String,
    /// `CIRKA_TARGET`: target triple.
    pub target: String,
    /// `CIRKA_RUNTIME_DIR`: directory containing `libcirka_rt.a`
    /// (release) and `debug/libcirka_rt.a`; empty = auto-detect.
    pub runtime_dir: Option<PathBuf>,
    /// `CIRKA_WINDOWS_SDK_DIR`: the MSVC CRT and Windows SDK libraries in
    /// the layout of xwin (`crt/lib/x86_64`, `sdk/lib/{um,ucrt}/x86_64`),
    /// with which programs link for x86_64-pc-windows-msvc from another
    /// machine (ADR-283); empty = no cross-linking for Windows.
    pub windows_sdk_dir: Option<PathBuf>,
    /// The macOS SDK that a macOS link names with `-isysroot`
    /// (23-distribution.md §5.7, ADR-262): `SDKROOT`, else the Open SDK of
    /// the installed layout (`lib/cirka/sysroot/macos/MacOSX11.3.sdk`,
    /// [`Layout::macos_sdk`]); `None` when neither is there. An empty
    /// `SDKROOT` is unset.
    pub macos_sdk: Option<PathBuf>,
    /// The mingw-w64 (UCRT) sysroot of the installed layout
    /// (`lib/cirka/sysroot/x86_64-w64-mingw32`, [`Layout::mingw_sysroot`]),
    /// which the Windows link without `CIRKA_WINDOWS_SDK_DIR` names with
    /// `--sysroot` (23-distribution.md §4.3, ADR-426); `None` when the
    /// layout has none. There is no variable: the sysroot comes from the
    /// installation only.
    pub mingw_sysroot: Option<PathBuf>,
    /// `CIRKA_Z3`: SMT solver; `None` disables verification.
    pub z3: Option<String>,
    /// `CIRKA_VERIFY_TIMEOUT`: per-query wall-clock limit in milliseconds
    /// (a safety net above the resource limit).
    pub verify_timeout_ms: u64,
    /// `CIRKA_VERIFY_RLIMIT`: per-query resource limit of the solver (Z3's
    /// `rlimit`; 0 = none), which decides when it gives up (BUG-0040).
    pub verify_rlimit: u64,
    /// `CIRKA_LOG`: log level.
    pub log: String,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            clang: "clang".into(),
            clang_in_layout: false,
            opt: "opt".into(),
            llc: "llc".into(),
            ar: "llvm-ar".into(),
            objcopy: "llvm-objcopy".into(),
            nm: "llvm-nm".into(),
            // The machine's own target (ADR-262).
            target: cirka_codegen_llvm::target::host_target()
                .map_or("x86_64-unknown-linux-gnu", |t| t.triple)
                .into(),
            runtime_dir: None,
            windows_sdk_dir: None,
            macos_sdk: None,
            mingw_sysroot: None,
            z3: None,
            verify_timeout_ms: 60_000,
            verify_rlimit: 500_000,
            log: "info".into(),
        }
    }
}

impl Config {
    /// Reads the configuration from the process environment, and what it
    /// leaves unset from the installed layout around the running `cirka`
    /// ([`Layout::current`]).
    pub fn from_env() -> Config {
        Config::from_lookup_in(|k| std::env::var(k).ok(), Layout::current().as_ref())
    }

    /// Reads the configuration through `get`, and what `get` leaves unset
    /// from the installed layout `layout` (23-distribution.md §8.2): the
    /// order is the environment variable, the layout, the old ways (the
    /// defaults: the names in `PATH`). The macOS SDK and the mingw-w64
    /// sysroot of the layout are recorded here (`macos_sdk`, `mingw_sysroot`);
    /// the runtime is found where it is used
    /// ([`crate::native::find_runtime`], [`layout::check_target_parts`]).
    pub fn from_lookup_in(get: impl Fn(&str) -> Option<String>, layout: Option<&Layout>) -> Config {
        let mut c = Config::from_lookup(&get);
        let Some(l) = layout else {
            return c;
        };
        let unset = |k: &str| get(k).is_none_or(|v| v.is_empty());
        let found = |name: &str| l.tool(name).map(|p| p.to_string_lossy().into_owned());
        let clang_in_layout = unset("CIRKA_CLANG") && found("clang").is_some();
        let tools: [(&str, &mut String, &str); 6] = [
            ("CIRKA_CLANG", &mut c.clang, "clang"),
            ("CIRKA_OPT", &mut c.opt, "opt"),
            ("CIRKA_LLC", &mut c.llc, "llc"),
            ("CIRKA_AR", &mut c.ar, "llvm-ar"),
            ("CIRKA_OBJCOPY", &mut c.objcopy, "llvm-objcopy"),
            ("CIRKA_NM", &mut c.nm, "llvm-nm"),
        ];
        for (var, field, name) in tools {
            if unset(var)
                && let Some(p) = found(name)
            {
                *field = p;
            }
        }
        c.clang_in_layout = clang_in_layout;
        // `SDKROOT` (the user's own SDK) comes before the bundled Open SDK.
        if c.macos_sdk.is_none() {
            c.macos_sdk = l.macos_sdk();
        }
        c.mingw_sysroot = l.mingw_sysroot();
        if let Some(z3) = layout::installed_z3(&get, layout) {
            c.z3 = Some(z3.to_string_lossy().into_owned());
        }
        c
    }

    /// Reads the configuration through `get` (testable), without the
    /// installed layout.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Config {
        let d = Config::default();
        let s = |k: &str, dflt: String| get(k).filter(|v| !v.is_empty()).unwrap_or(dflt);
        Config {
            clang: s("CIRKA_CLANG", d.clang),
            clang_in_layout: false,
            opt: s("CIRKA_OPT", d.opt),
            llc: s("CIRKA_LLC", d.llc),
            ar: s("CIRKA_AR", d.ar),
            objcopy: s("CIRKA_OBJCOPY", d.objcopy),
            nm: s("CIRKA_NM", d.nm),
            target: s("CIRKA_TARGET", d.target),
            runtime_dir: get("CIRKA_RUNTIME_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            windows_sdk_dir: get("CIRKA_WINDOWS_SDK_DIR")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            macos_sdk: get("SDKROOT").filter(|v| !v.is_empty()).map(PathBuf::from),
            mingw_sysroot: None,
            z3: get("CIRKA_Z3").filter(|v| !v.is_empty()),
            verify_timeout_ms: get("CIRKA_VERIFY_TIMEOUT")
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.verify_timeout_ms),
            verify_rlimit: get("CIRKA_VERIFY_RLIMIT")
                .and_then(|v| v.parse().ok())
                .unwrap_or(d.verify_rlimit),
            log: s("CIRKA_LOG", d.log),
        }
    }
}

/// The directory `rel` (for example `lib/cirkalang`) of a checkout of the
/// repository, found from the executable's directory or the current
/// directory and their ancestors: the first one that holds the file
/// `probe`. A compiler built elsewhere (a cross build in Docker) has the
/// path of its source tree compiled in, which does not exist where it
/// runs; run from a checkout (for example one that `scripts/remote.sh`
/// synced), it finds the libraries here instead.
pub fn dir_in_checkout(rel: &str, probe: &str) -> Option<PathBuf> {
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    find_upwards(&starts, rel, probe)
}

/// The first `<ancestor>/<rel>` (of each start and its ancestors, in
/// order) that holds `probe`.
fn find_upwards(starts: &[PathBuf], rel: &str, probe: &str) -> Option<PathBuf> {
    starts
        .iter()
        .flat_map(|s| s.ancestors())
        .map(|a| a.join(rel))
        .find(|c| c.join(probe).exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn reads_values_and_defaults() {
        let env: HashMap<&str, &str> = [
            ("CIRKA_CLANG", "clang-23"),
            ("CIRKA_Z3", ""),
            ("CIRKA_VERIFY_TIMEOUT", "500"),
            ("CIRKA_RUNTIME_DIR", "/rt"),
            ("CIRKA_WINDOWS_SDK_DIR", ""),
        ]
        .into_iter()
        .collect();
        let c = Config::from_lookup(|k| env.get(k).map(|v| v.to_string()));
        assert_eq!(c.clang, "clang-23");
        assert_eq!(c.opt, "opt");
        assert_eq!((c.ar.as_str(), c.nm.as_str()), ("llvm-ar", "llvm-nm"));
        assert_eq!(c.objcopy, "llvm-objcopy");
        let c = Config::from_lookup(|k| (k == "CIRKA_OBJCOPY").then_some("llvm-objcopy-23".into()));
        assert_eq!(c.objcopy, "llvm-objcopy-23");
        let c = Config::from_lookup(|k| env.get(k).map(|v| v.to_string()));
        assert_eq!(c.z3, None);
        assert_eq!(c.verify_timeout_ms, 500);
        assert_eq!(c.verify_rlimit, 500_000);
        assert_eq!(c.runtime_dir, Some(PathBuf::from("/rt")));
        assert_eq!(c.target, "x86_64-unknown-linux-gnu");
        // Empty: no cross-linking for Windows (ADR-283).
        assert_eq!(c.windows_sdk_dir, None);
        let c =
            Config::from_lookup(|k| (k == "CIRKA_WINDOWS_SDK_DIR").then_some("/xwin".to_string()));
        assert_eq!(c.windows_sdk_dir, Some(PathBuf::from("/xwin")));
    }

    /// `SDKROOT` is the macOS SDK of a macOS link (23 §5.7); an empty one
    /// is unset.
    #[test]
    fn sdkroot_is_the_macos_sdk() {
        let get = |v: Option<&'static str>| {
            Config::from_lookup(move |k| (k == "SDKROOT").then(|| v.unwrap_or("").to_string()))
        };
        assert_eq!(get(Some("/sdk")).macos_sdk, Some(PathBuf::from("/sdk")));
        assert_eq!(get(Some("")).macos_sdk, None);
        assert_eq!(Config::from_lookup(|_| None).macos_sdk, None);
    }

    /// A checkout is found from a file or directory inside it, the
    /// nearest first; a start outside any checkout finds nothing.
    #[test]
    fn finds_the_libraries_of_a_checkout_upwards() {
        let root = std::env::temp_dir().join(format!("cirka-checkout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let lib = root.join("lib/cirkalang");
        std::fs::create_dir_all(lib.join("core")).unwrap();
        std::fs::write(lib.join("core/Prelude.cirka"), "").unwrap();
        let deep = root.join("docs/artifacts/cross/windows/cirka.exe");
        // A relative start: its ancestors are itself and the empty path, so
        // the walk never leaves the test's directory (`TMPDIR` may lie in a
        // checkout, where the real `lib/cirkalang` would be found).
        let other = PathBuf::from(format!("cirka-no-checkout-{}", std::process::id()));
        let found = find_upwards(
            &[other.clone(), deep],
            "lib/cirkalang",
            "core/Prelude.cirka",
        );
        assert_eq!(found, Some(lib));
        let none = find_upwards(&[other], "lib/cirkalang", "core/Prelude.cirka");
        assert_eq!(none, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The LLVM version that the code generator writes IR for is the one of
    /// `CIRKA_LLVM_VERSION` in `.env.sample`: a clang of another major
    /// version is refused before linking.
    #[test]
    fn llvm_version_matches_env_sample() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sample = std::fs::read_to_string(root.join(".env.sample")).unwrap();
        let line = sample
            .lines()
            .find_map(|l| l.strip_prefix("CIRKA_LLVM_VERSION="))
            .unwrap();
        assert_eq!(
            line.trim().parse::<u32>(),
            Ok(cirka_codegen_llvm::CIRKA_LLVM_VERSION)
        );
    }

    /// Every CIRKA_* variable read by the driver is documented in .env.sample.
    #[test]
    fn env_sample_documents_variables() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sample = std::fs::read_to_string(root.join(".env.sample")).unwrap();
        let full = include_str!("config.rs");
        let src = &full[..full.find("#[cfg(test)]").unwrap()];
        let mut i = 0;
        while let Some(p) = src[i..].find("\"CIRKA_") {
            let start = i + p + 1;
            let end = start + src[start..].find('"').unwrap();
            let var = &src[start..end];
            assert!(
                sample.contains(&format!("{var}=")),
                "{var} missing in .env.sample"
            );
            i = end;
        }
    }
}
