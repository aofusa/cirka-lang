//! Where an installed `cirka` finds its tools, runtime, z3 and sysroots
//! (23-distribution.md §8.2).
//!
//! The order is: the environment variable (`CIRKA_CLANG`, `CIRKA_Z3`,
//! `CIRKA_RUNTIME_DIR`, ...), then the installed layout relative to the
//! directory of the running `cirka` (this module), then the old ways (`PATH`,
//! the build directories of a checkout). Everything here takes the directory
//! `<bin>` as a parameter; only [`Layout::current`] reads the executable's
//! location.

use crate::Config;
use crate::native::{RuntimeKind, find_runtime_in};
use std::path::{Path, PathBuf};

/// The installed layout around the directory `<bin>` of `cirka`:
///
/// ```text
/// <bin>/../libexec/llvm/bin/   clang, ld.lld, llvm-ar, ...
/// <bin>/../libexec/z3
/// <bin>/../lib/cirka/rt/<triple>/
/// <bin>/../lib/cirka/sysroot/
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    prefix: PathBuf,
}

impl Layout {
    /// The layout of an installation whose `cirka` is in `bin`.
    pub fn at(bin: &Path) -> Layout {
        Layout {
            prefix: bin.join(".."),
        }
    }

    /// The layout around the running `cirka`; `None` when the executable's
    /// location is not known.
    pub fn current() -> Option<Layout> {
        let exe = std::env::current_exe().ok()?;
        Some(Layout::at(exe.parent()?))
    }

    /// `libexec/llvm/bin`: clang, the linkers and the LLVM tools.
    pub fn llvm_bin(&self) -> PathBuf {
        self.prefix.join("libexec/llvm/bin")
    }

    /// The tool `name` (without the system's executable suffix) of
    /// [`Layout::llvm_bin`], if it is there.
    pub fn tool(&self, name: &str) -> Option<PathBuf> {
        let p = self
            .llvm_bin()
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        p.is_file().then_some(p)
    }

    /// `libexec/z3` (`z3.exe` on Windows), if it is there.
    pub fn z3(&self) -> Option<PathBuf> {
        let p = self
            .prefix
            .join(format!("libexec/z3{}", std::env::consts::EXE_SUFFIX));
        p.is_file().then_some(p)
    }

    /// `lib/cirka/rt`: the runtimes, one directory per target triple.
    pub fn rt_root(&self) -> PathBuf {
        self.prefix.join("lib/cirka/rt")
    }

    /// `lib/cirka/rt/<triple>`: the runtime of a target (it may not exist).
    pub fn rt_dir(&self, triple: &str) -> PathBuf {
        self.rt_root().join(triple)
    }

    /// `lib/cirka/sysroot/<name>`, if it is a directory: the mingw-w64
    /// libraries (`x86_64-w64-mingw32`) or the Open SDK (`macos`).
    pub fn sysroot_dir(&self, name: &str) -> Option<PathBuf> {
        let p = self.prefix.join("lib/cirka/sysroot").join(name);
        p.is_dir().then_some(p)
    }

    /// The mingw-w64 (UCRT) sysroot of the layout,
    /// `lib/cirka/sysroot/x86_64-w64-mingw32` (23-distribution.md §4.3), if
    /// it is a directory: what the Windows link without
    /// `CIRKA_WINDOWS_SDK_DIR` names with `--sysroot` (FEAT-0351).
    pub fn mingw_sysroot(&self) -> Option<PathBuf> {
        self.sysroot_dir(MINGW_SYSROOT)
    }

    /// The Open SDK of the layout, `lib/cirka/sysroot/macos/MacOSX11.3.sdk`
    /// (23-distribution.md §5, §8.2), if it is a directory: what a macOS
    /// link names with `-isysroot` when the user gives no `SDKROOT`.
    pub fn macos_sdk(&self) -> Option<PathBuf> {
        let p = self.sysroot_dir("macos")?.join(OPEN_SDK_DIR);
        p.is_dir().then_some(p)
    }
}

/// The directory of the mingw-w64 sysroot in `lib/cirka/sysroot` (the
/// pinned llvm-mingw's `x86_64-w64-mingw32`, `dist/pins.toml`).
pub const MINGW_SYSROOT: &str = "x86_64-w64-mingw32";

/// The directory of the Open SDK in `lib/cirka/sysroot/macos` (the pinned
/// `MacOSX11.3-open-sdk`, `dist/pins.toml`).
pub const OPEN_SDK_DIR: &str = "MacOSX11.3.sdk";

/// The z3 of the installed layout, when `get` has no `CIRKA_Z3` (a value,
/// also an empty one, is the user's choice: the environment comes first).
pub fn installed_z3(
    get: impl Fn(&str) -> Option<String>,
    layout: Option<&Layout>,
) -> Option<PathBuf> {
    if get("CIRKA_Z3").is_some() {
        return None;
    }
    layout?.z3()
}

/// Makes the verifier run the z3 of the installed layout, when `CIRKA_Z3`
/// is unset and the layout has one. `cirka`'s `main` calls it first.
pub fn use_installed_solver() {
    let z3 = installed_z3(|k| std::env::var(k).ok(), Layout::current().as_ref());
    if let Some(z3) = z3 {
        cirka_smt::set_default_program(z3.to_string_lossy().into_owned());
    }
}

/// The kind of a target for [`check_target_parts`]. Windows has two forms
/// (23-distribution.md §4.2, ADR-426): without `CIRKA_WINDOWS_SDK_DIR` the
/// mingw form, which needs the runtime and the installation's mingw-w64
/// sysroot; with it the msvc form of the user's own SDK, which has no parts
/// to check (its missing runtime is reported by `windows_runtime_path`).
enum Kind {
    Linux,
    MacOs,
    WindowsMingw,
}

impl Kind {
    /// The kind of `triple`; `msvc_sdk` is whether `CIRKA_WINDOWS_SDK_DIR`
    /// is set. `None` for a triple that has no parts to check.
    fn of(triple: &str, msvc_sdk: bool) -> Option<Kind> {
        if triple == crate::native::WINDOWS_TRIPLE {
            (!msvc_sdk).then_some(Kind::WindowsMingw)
        } else if triple.contains("apple") {
            Some(Kind::MacOs)
        } else if triple.contains("linux") {
            Some(Kind::Linux)
        } else {
            None
        }
    }

    /// The directory of `lib/cirka/sysroot` that the target needs.
    fn sysroot(&self) -> Option<&'static str> {
        match self {
            Kind::Linux => None,
            Kind::MacOs => Some("macos"),
            Kind::WindowsMingw => Some(MINGW_SYSROOT),
        }
    }

    /// The linker clang finds next to itself (`-fuse-ld=lld`, ADR-422).
    fn linker(&self) -> Option<&'static str> {
        match self {
            Kind::MacOs => Some("ld64.lld"),
            Kind::Linux | Kind::WindowsMingw => Some("ld.lld"),
        }
    }
}

/// The error of a target whose parts (the runtime directory, the sysroot,
/// the linker) are not all in this installation: the light image, or the
/// archive of another OS (23-distribution.md §7). It lists exactly the parts
/// that are missing, and is made before the link, which would fail in a
/// way that does not say why.
///
/// The target of this machine is not checked (its runtime and linker come
/// from the old ways too). The msvc form of Windows (with
/// `CIRKA_WINDOWS_SDK_DIR`) is not checked at all: it keeps its own errors
/// (`windows_runtime_path`). A part is present when the environment names it
/// (the runtime, `CIRKA_RUNTIME_DIR`), when `layout` holds it, or, for the
/// runtime of Windows, when [`find_runtime_in`] finds the file of `runtime`,
/// the kind the link takes; the linker is checked only for a clang of the
/// layout.
pub fn check_target_parts(
    cfg: &Config,
    layout: Option<&Layout>,
    triple: &str,
    runtime: RuntimeKind,
) -> Result<(), String> {
    if cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == triple) {
        return Ok(());
    }
    let Some(kind) = Kind::of(triple, cfg.windows_sdk_dir.is_some()) else {
        return Ok(());
    };
    let mut missing: Vec<String> = Vec::new();
    if !runtime_present(cfg, layout, triple, &kind, runtime) {
        missing.push(if matches!(kind, Kind::WindowsMingw) {
            let sub = if runtime == RuntimeKind::Debug {
                "debug/"
            } else {
                ""
            };
            format!(
                "lib/cirka/rt/{triple}/{sub}cirka_rt.lib (or CIRKA_RUNTIME_DIR, the rt/ of \
                 scripts/build-cross.sh windows --runtime)"
            )
        } else {
            format!("lib/cirka/rt/{triple}")
        });
    }
    if matches!(kind, Kind::MacOs) {
        // The user's SDK (`SDKROOT`) or the Open SDK of the layout.
        match &cfg.macos_sdk {
            Some(sdk) if !sdk.is_dir() => missing.push(format!(
                "the macOS SDK {} (SDKROOT: not a directory)",
                sdk.display()
            )),
            Some(_) => {}
            None if layout.is_some_and(|l| l.macos_sdk().is_some()) => {}
            None => missing.push(format!(
                "lib/cirka/sysroot/macos/{OPEN_SDK_DIR} (or SDKROOT, the directory of a macOS SDK)"
            )),
        }
    } else if let Some(name) = kind.sysroot()
        && !layout.is_some_and(|l| l.sysroot_dir(name).is_some())
    {
        missing.push(if matches!(kind, Kind::WindowsMingw) {
            format!(
                "lib/cirka/sysroot/{name} (or CIRKA_WINDOWS_SDK_DIR, the MSVC CRT and Windows SDK \
                 libraries, which selects the msvc form instead)"
            )
        } else {
            format!("lib/cirka/sysroot/{name}")
        });
    }
    if let Some(l) = layout
        && Path::new(&cfg.clang).starts_with(l.llvm_bin())
        && let Some(linker) = kind.linker()
        && l.tool(linker).is_none()
    {
        missing.push(format!("libexec/llvm/bin/{linker}"));
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "target `{triple}` needs parts that this installation does not contain: {}. \
         This is the light image or an archive for another OS; use the cross image \
         (cirka:cross) or the Linux archive to build for this target.",
        missing.join(", ")
    ))
}

/// Whether the runtime of `triple` is there: `CIRKA_RUNTIME_DIR` names it
/// (the link reports a file that is missing in it), or the layout holds it.
/// For Windows "holds it" is what [`find_runtime_in`] finds for `runtime`,
/// the file the link takes (ThreadSanitizer has none there: the link reports
/// that); for the others, the layout's directory of the target (FEAT-0351).
fn runtime_present(
    cfg: &Config,
    layout: Option<&Layout>,
    triple: &str,
    kind: &Kind,
    runtime: RuntimeKind,
) -> bool {
    if cfg.runtime_dir.is_some() {
        return true;
    }
    if matches!(kind, Kind::WindowsMingw) {
        if runtime == RuntimeKind::Tsan {
            return true;
        }
        let win = Config {
            target: triple.to_string(),
            ..cfg.clone()
        };
        return find_runtime_in(&win, runtime, layout).is_ok();
    }
    layout.is_some_and(|l| l.rt_dir(triple).is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// [`check_target_parts`] for the release runtime.
    fn parts(cfg: &Config, layout: Option<&Layout>, triple: &str) -> Result<(), String> {
        check_target_parts(cfg, layout, triple, RuntimeKind::Release)
    }

    /// A temporary installation root, removed at the end of the test.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Root {
            let root =
                std::env::temp_dir().join(format!("cirka-layout-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("bin")).unwrap();
            Root(root)
        }

        fn bin(&self) -> PathBuf {
            self.0.join("bin")
        }

        /// A file (or, for a name ending in `/`, a directory) of the root.
        fn put(&self, rel: &str) {
            let p = self.0.join(rel);
            if rel.ends_with('/') {
                std::fs::create_dir_all(&p).unwrap();
            } else {
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(&p, "x").unwrap();
            }
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const LINUX: &str = "x86_64-unknown-linux-gnu";

    fn exe(name: &str) -> String {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    }

    /// The layout of 23 §8.2 in a temporary directory.
    fn installed(name: &str) -> Root {
        let r = Root::new(name);
        for t in [
            "clang",
            "ld.lld",
            "opt",
            "llc",
            "llvm-ar",
            "llvm-nm",
            "llvm-objcopy",
        ] {
            r.put(&format!("libexec/llvm/bin/{}", exe(t)));
        }
        r.put(&format!("libexec/z3{}", std::env::consts::EXE_SUFFIX));
        r.put(&format!("lib/cirka/rt/{LINUX}/libcirka_rt.a"));
        r.put(&format!("lib/cirka/rt/{LINUX}/debug/libcirka_rt.a"));
        r.put("lib/cirka/sysroot/x86_64-w64-mingw32/");
        r
    }

    fn from(env: &[(&str, &str)], layout: &Layout) -> Config {
        let env: HashMap<String, String> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup_in(|k| env.get(k).cloned(), Some(layout))
    }

    /// Without environment variables the tools, the runtime, z3 and the
    /// sysroot are found in the layout of 23 §8.2; with them, the variables
    /// win.
    #[test]
    fn finds_the_installed_layout() {
        let root = installed("find");
        let layout = Layout::at(&root.bin());
        let llvm = root.bin().join("../libexec/llvm/bin");
        let cfg = from(&[], &layout);
        for (got, name) in [
            (&cfg.clang, "clang"),
            (&cfg.opt, "opt"),
            (&cfg.llc, "llc"),
            (&cfg.ar, "llvm-ar"),
            (&cfg.nm, "llvm-nm"),
            (&cfg.objcopy, "llvm-objcopy"),
        ] {
            assert_eq!(Path::new(got), llvm.join(exe(name)), "{name}");
        }
        // The clang of the layout is recorded as such (ADR-262: the only
        // one that links macOS programs with lld on a Mac).
        assert!(cfg.clang_in_layout);
        assert_eq!(
            cfg.z3.as_deref().map(Path::new),
            Some(root.bin().join("../libexec").join(exe("z3")).as_path())
        );
        let cfg = Config {
            target: LINUX.to_string(),
            ..cfg
        };
        let rt = find_runtime_in(&cfg, RuntimeKind::Release, Some(&layout)).unwrap();
        assert_eq!(
            rt,
            root.bin()
                .join("../lib/cirka/rt")
                .join(LINUX)
                .join("libcirka_rt.a")
        );
        let rt = find_runtime_in(&cfg, RuntimeKind::Debug, Some(&layout)).unwrap();
        assert!(rt.ends_with("debug/libcirka_rt.a"), "{}", rt.display());
        assert!(layout.sysroot_dir("x86_64-w64-mingw32").is_some());
        // The mingw-w64 sysroot of the layout is in the configuration
        // (the one directory of a Windows link without `CIRKA_WINDOWS_SDK_DIR`).
        assert_eq!(
            cfg.mingw_sysroot,
            Some(root.bin().join("../lib/cirka/sysroot/x86_64-w64-mingw32"))
        );
        assert_eq!(cfg.mingw_sysroot, layout.mingw_sysroot());
        assert!(layout.sysroot_dir("macos").is_none());
        assert_eq!(layout.rt_dir(LINUX), layout.rt_root().join(LINUX));

        // The variables come first, also when the layout has the part.
        let cfg = from(
            &[
                ("CIRKA_CLANG", "my-clang"),
                ("CIRKA_AR", "my-ar"),
                ("CIRKA_Z3", "my-z3"),
                ("CIRKA_RUNTIME_DIR", "/nonexistent/cirka-rt"),
            ],
            &layout,
        );
        assert_eq!((cfg.clang.as_str(), cfg.ar.as_str()), ("my-clang", "my-ar"));
        assert!(!cfg.clang_in_layout);
        // `CIRKA_CLANG` that names the layout's own clang is the variable's
        // case too: its links get no `-fuse-ld=lld` (FEAT-0347 R3).
        let own = llvm.join(exe("clang"));
        let by_name = from(&[("CIRKA_CLANG", own.to_str().unwrap())], &layout);
        assert_eq!(Path::new(&by_name.clang), own);
        assert!(!by_name.clang_in_layout);
        // What the variables leave unset still comes from the layout.
        assert_eq!(Path::new(&cfg.nm), llvm.join(exe("llvm-nm")));
        assert_eq!(cfg.z3.as_deref(), Some("my-z3"));
        let cfg = Config {
            target: LINUX.to_string(),
            ..cfg
        };
        let e = find_runtime_in(&cfg, RuntimeKind::Release, Some(&layout)).unwrap_err();
        assert!(e.starts_with("runtime library not found: /nonexistent/cirka-rt"));
        // An empty `CIRKA_Z3` turns the verifier off: the layout's z3 stays
        // out of it.
        let get = |k: &str| (k == "CIRKA_Z3").then(String::new);
        assert_eq!(installed_z3(get, Some(&layout)), None);
        assert_eq!(
            installed_z3(|_| None, Some(&layout)),
            Some(root.bin().join("../libexec").join(exe("z3")))
        );
        assert_eq!(installed_z3(|_| None, None), None);
    }

    /// A directory without the layout changes nothing: the old ways.
    #[test]
    fn an_empty_layout_changes_nothing() {
        let root = Root::new("empty");
        let layout = Layout::at(&root.bin());
        let cfg = Config::from_lookup_in(|_| None, Some(&layout));
        assert_eq!(cfg, Config::from_lookup(|_| None));
        assert_eq!(cfg.clang, "clang");
        assert!(!cfg.clang_in_layout);
        assert_eq!(cfg.z3, None);
    }

    /// The error of a target whose parts are missing names exactly those
    /// (23 §7); a part that is there is not named. Windows without
    /// `CIRKA_WINDOWS_SDK_DIR` (the mingw form, ADR-426) needs the runtime
    /// and the mingw-w64 sysroot, and the error says that the SDK
    /// directory selects the msvc form instead.
    #[test]
    fn names_the_missing_parts_of_a_target() {
        let win = "x86_64-pc-windows-msvc";
        let host_is_win =
            cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == win);
        let root = installed("parts");
        let layout = Layout::at(&root.bin());
        let cfg = from(&[], &layout);
        assert_eq!(cfg.windows_sdk_dir, None);
        if !host_is_win {
            // The layout has no part of the Windows target: the message of
            // §7, word for word.
            let want = "target `x86_64-pc-windows-msvc` needs parts that this installation does \
                        not contain: lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib (or \
                        CIRKA_RUNTIME_DIR, the rt/ of scripts/build-cross.sh windows --runtime), \
                        lib/cirka/sysroot/x86_64-w64-mingw32 (or CIRKA_WINDOWS_SDK_DIR, the MSVC \
                        CRT and Windows SDK libraries, which selects the msvc form instead). \
                        This is the light image or an archive for another OS; use the cross image \
                        (cirka:cross) or the Linux archive to build for this target."
                .to_string();
            // The sysroot directory is there in `installed`; take it away
            // first.
            std::fs::remove_dir_all(root.0.join("lib/cirka/sysroot")).unwrap();
            assert_eq!(parts(&cfg, Some(&layout), win), Err(want));
            // One part present: it is not named. The runtime is the file
            // that the link takes (`find_runtime_in`), not a directory alone.
            root.put("lib/cirka/rt/x86_64-pc-windows-msvc/");
            let e = parts(&cfg, Some(&layout), win).unwrap_err();
            assert!(
                e.contains("contain: lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib (or "),
                "{e}"
            );
            root.put("lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib");
            let e = parts(&cfg, Some(&layout), win).unwrap_err();
            assert!(
                e.contains(
                    "contain: lib/cirka/sysroot/x86_64-w64-mingw32 (or CIRKA_WINDOWS_SDK_DIR"
                ),
                "{e}"
            );
            assert!(!e.contains("lib/cirka/rt/"), "{e}");
            // The linker of the layout's clang is a part too (`ld.lld`).
            root.put("lib/cirka/sysroot/x86_64-w64-mingw32/");
            let lld = root.0.join("libexec/llvm/bin").join(exe("ld.lld"));
            std::fs::remove_file(&lld).unwrap();
            let e = parts(&cfg, Some(&layout), win).unwrap_err();
            assert!(e.contains("contain: libexec/llvm/bin/ld.lld. "), "{e}");
            assert!(!e.contains("lib/cirka/"), "{e}");
            // Everything there: no error.
            std::fs::write(&lld, "x").unwrap();
            assert_eq!(parts(&cfg, Some(&layout), win), Ok(()));
            // No layout at all (the executable's place is not known).
            let none = Config::default();
            let e = parts(&none, None, win).unwrap_err();
            assert!(
                e.contains("cirka_rt.lib (or CIRKA_RUNTIME_DIR, the rt/ of"),
                "{e}"
            );
            assert!(e.contains(", lib/cirka/sysroot/"), "{e}");
        }
        // A clang that is not the layout's (`CIRKA_CLANG`, PATH) brings its
        // own linker; `CIRKA_RUNTIME_DIR` names the runtime.
        let env = Config {
            clang: "clang-23".to_string(),
            runtime_dir: Some(PathBuf::from("/rt")),
            ..Config::default()
        };
        let e = parts(&env, Some(&layout), "aarch64-apple-darwin");
        if cirka_codegen_llvm::target::host_target()
            .is_some_and(|h| h.triple == "aarch64-apple-darwin")
        {
            assert_eq!(e, Ok(()));
        } else {
            let e = e.unwrap_err();
            assert!(
                e.contains("contain: lib/cirka/sysroot/macos/MacOSX11.3.sdk (or SDKROOT"),
                "{e}"
            );
            assert!(!e.contains("lib/cirka/rt/"), "{e}");
        }
    }

    /// A runtime that `CIRKA_RUNTIME_DIR` names counts as present for the
    /// Windows target, so only the sysroot is named. The mingw form checks
    /// the runtime of the build's own kind: a layout with the debug runtime
    /// only passes for the debug kind and names the release file for the
    /// release kind.
    #[test]
    fn the_mingw_form_checks_the_runtime_of_its_kind() {
        let win = "x86_64-pc-windows-msvc";
        if cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == win) {
            return;
        }
        let root = installed("mingw-kinds");
        let layout = Layout::at(&root.bin());
        let cfg = from(&[], &layout);
        root.put("lib/cirka/rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib");
        assert_eq!(
            check_target_parts(&cfg, Some(&layout), win, RuntimeKind::Debug),
            Ok(())
        );
        let e = check_target_parts(&cfg, Some(&layout), win, RuntimeKind::Release).unwrap_err();
        assert!(
            e.contains(
                "contain: lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib (or CIRKA_RUNTIME_DIR, \
                 the rt/ of scripts/build-cross.sh windows --runtime). "
            ),
            "{e}"
        );
        // And the other way: the release runtime only.
        std::fs::remove_file(
            root.0
                .join("lib/cirka/rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib"),
        )
        .unwrap();
        root.put("lib/cirka/rt/x86_64-pc-windows-msvc/cirka_rt.lib");
        assert_eq!(
            check_target_parts(&cfg, Some(&layout), win, RuntimeKind::Release),
            Ok(())
        );
        let e = check_target_parts(&cfg, Some(&layout), win, RuntimeKind::Debug).unwrap_err();
        assert!(
            e.contains(
                "contain: lib/cirka/rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib (or \
                 CIRKA_RUNTIME_DIR"
            ),
            "{e}"
        );
        // TSan has no Windows runtime: the check leaves it to the link, whose
        // `windows_runtime_path` reports it, instead of naming a release file.
        assert_eq!(
            check_target_parts(&cfg, Some(&layout), win, RuntimeKind::Tsan),
            Ok(())
        );
        // `CIRKA_RUNTIME_DIR` names the runtime: only the sysroot is missing.
        std::fs::remove_dir_all(root.0.join("lib/cirka/sysroot")).unwrap();
        let env = Config {
            runtime_dir: Some(PathBuf::from("/nonexistent/cirka-rt")),
            ..cfg
        };
        let e = parts(&env, Some(&layout), win).unwrap_err();
        assert!(
            e.contains("contain: lib/cirka/sysroot/x86_64-w64-mingw32 (or CIRKA_WINDOWS_SDK_DIR"),
            "{e}"
        );
        assert!(!e.contains("lib/cirka/rt/"), "{e}");
    }

    /// With `CIRKA_WINDOWS_SDK_DIR` (the msvc form of the user's own SDK)
    /// nothing is checked, as before FEAT-0351: a missing runtime is
    /// reported by `windows_runtime_path` at the link.
    #[test]
    fn the_msvc_form_has_no_parts_to_check() {
        let win = "x86_64-pc-windows-msvc";
        if cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == win) {
            return;
        }
        let root = installed("msvc-parts");
        let layout = Layout::at(&root.bin());
        std::fs::remove_dir_all(root.0.join("lib/cirka/sysroot")).unwrap();
        std::fs::remove_file(root.0.join("libexec/llvm/bin").join(exe("ld.lld"))).unwrap();
        let msvc = Config {
            clang: from(&[], &layout).clang,
            windows_sdk_dir: Some(PathBuf::from("/nonexistent/xwin")),
            ..Config::default()
        };
        // No runtime, no sysroot, no linker, no layout: still `Ok`.
        assert_eq!(parts(&msvc, Some(&layout), win), Ok(()));
        assert_eq!(parts(&msvc, None, win), Ok(()));
        assert_eq!(
            check_target_parts(&msvc, Some(&layout), win, RuntimeKind::Debug),
            Ok(())
        );
        // The SDK directory changes nothing for the other targets.
        assert_eq!(
            parts(&msvc, Some(&layout), "aarch64-pc-windows-msvc"),
            Ok(())
        );
    }

    /// The macOS SDK of a macOS target is the user's (`SDKROOT`, which must
    /// be a directory) or the Open SDK of the layout (23 §5.7, ADR-262).
    #[test]
    fn the_sdk_of_a_macos_target_is_the_users_or_the_layouts() {
        let mac = "aarch64-apple-darwin";
        let host_is_mac =
            cirka_codegen_llvm::target::host_target().is_some_and(|h| h.triple == mac);
        let root = Root::new("sdk");
        let layout = Layout::at(&root.bin());
        let base = Config {
            clang: "clang-23".to_string(),
            runtime_dir: Some(PathBuf::from("/rt")),
            ..Config::default()
        };
        if host_is_mac {
            return;
        }
        // Nothing: the SDK is the one part named.
        let e = parts(&base, Some(&layout), mac).unwrap_err();
        assert!(
            e.contains("contain: lib/cirka/sysroot/macos/MacOSX11.3.sdk"),
            "{e}"
        );
        assert_eq!(layout.macos_sdk(), None);
        // The macos directory without the SDK in it is not the SDK.
        root.put("lib/cirka/sysroot/macos/");
        assert!(parts(&base, Some(&layout), mac).is_err());
        // The Open SDK of the layout; `Config` finds it too, and takes the
        // user's `SDKROOT` before it.
        root.put("lib/cirka/sysroot/macos/MacOSX11.3.sdk/");
        let open = layout.macos_sdk().unwrap();
        assert!(open.ends_with("lib/cirka/sysroot/macos/MacOSX11.3.sdk"));
        assert_eq!(parts(&base, Some(&layout), mac), Ok(()));
        assert_eq!(from(&[], &layout).macos_sdk, Some(open.clone()));
        let own = root.0.join("own.sdk");
        std::fs::create_dir_all(&own).unwrap();
        let sdkroot = own.to_string_lossy().into_owned();
        assert_eq!(
            from(&[("SDKROOT", sdkroot.as_str())], &layout).macos_sdk,
            Some(own.clone())
        );
        assert_eq!(from(&[("SDKROOT", "")], &layout).macos_sdk, Some(open));
        // `SDKROOT` alone is enough, with no layout at all, if it is a
        // directory; a name that is not one is reported.
        let user = Config {
            macos_sdk: Some(own),
            ..base.clone()
        };
        assert_eq!(parts(&user, None, mac), Ok(()));
        let gone = Config {
            macos_sdk: Some(root.0.join("no-such.sdk")),
            ..base
        };
        let e = parts(&gone, Some(&layout), mac).unwrap_err();
        assert!(e.contains("(SDKROOT: not a directory)"), "{e}");
    }

    /// The target of this machine and unknown triples are not checked.
    #[test]
    fn other_targets_are_not_checked() {
        let root = Root::new("others");
        let layout = Layout::at(&root.bin());
        let cfg = Config::default();
        let host = cirka_codegen_llvm::target::host_target().unwrap().triple;
        for t in [host, "riscv64-unknown-elf"] {
            assert_eq!(parts(&cfg, Some(&layout), t), Ok(()), "{t}");
        }
    }
}
