//! Where an installed `cirka` finds its tools, runtime, z3 and sysroots
//! (23-distribution.md §8.2).
//!
//! The order is: the environment variable (`CIRKA_CLANG`, `CIRKA_Z3`,
//! `CIRKA_RUNTIME_DIR`, ...), then the installed layout relative to the
//! directory of the running `cirka` (this module), then the old ways (`PATH`,
//! the build directories of a checkout). Everything here takes the directory
//! `<bin>` as a parameter; only [`Layout::current`] reads the executable's
//! location.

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
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;
    use crate::native::{RuntimeKind, find_runtime_in};
    use std::collections::HashMap;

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
        assert_eq!(cfg.z3, None);
    }
}
