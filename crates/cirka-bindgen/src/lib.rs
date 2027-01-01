//! cirka-bindgen: C header import (FEAT-0048, 08-ffi.md §6). libclang
//! reads the header into language-neutral declarations ([`model`]), which
//! the printers write as aCHC (Haskell 2010 FFI and `Storable`) or
//! CirkaLang (`extern` blocks, in the legacy or the v2 syntax: [`Syntax`]).
//! `achc bindgen` and `cirka bindgen` are [`cli::main`] and
//! [`cli::main_with_format`] (`cirka` passes the formatter of the v2
//! syntax, which this crate does not depend on).

#[allow(unsafe_code)] // libclang, the crate's FFI boundary (see the module comment).
pub mod clang;
pub mod cli;
pub mod model;
pub mod print_cirka;
pub mod print_hs;
mod read;

use model::{Def, Globs, Header, Item, reserved};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What to read and what to output.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub header: PathBuf,
    /// Arguments for clang (`-I`, `-D`, …).
    pub clang_args: Vec<String>,
    /// Names of the declarations to output (with what they refer to).
    pub allowlist: Option<Globs>,
    /// Paths of the files whose declarations to output.
    pub files: Option<Globs>,
    /// Functions declared without `IO`.
    pub pure: Option<Globs>,
    /// Libraries to link.
    pub links: Vec<String>,
    pub module: Option<String>,
    /// aCHC: declare the functions and opaque types in an `extern "C"`
    /// block (FEAT-0130) instead of Haskell 2010 `foreign import`s.
    pub extern_block: bool,
    /// CirkaLang: the syntax to write (`--syntax=`). The Haskell printer
    /// ignores it.
    pub syntax: Syntax,
}

/// The syntax of the CirkaLang output (12-cirkalang.md §9.1, FEAT-0306).
/// The crate has its own type, as it cannot depend on the CirkaLang
/// front end: `cirka` maps the compiler's default syntax to it
/// (`cirka::bindgen_syntax`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Syntax {
    /// The syntax of v0.0.x: layout blocks (`extern "C" where`),
    /// `f : (x : A) -> IO R` and notes in block comments `{- -}`.
    #[default]
    Legacy,
    /// The syntax of v0.1.0: braces and `;` (`extern "C" { fn f(x : A) ->
    /// IO R; }`), and only line comments `--`.
    V2,
}

impl Syntax {
    /// The syntax of `--syntax=NAME`.
    pub fn from_name(name: &str) -> Option<Syntax> {
        match name {
            "legacy" => Some(Syntax::Legacy),
            "v2" => Some(Syntax::V2),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Syntax::Legacy => "legacy",
            Syntax::V2 => "v2",
        }
    }
}

/// The external tools, from the environment (`.env`).
#[derive(Clone, Debug)]
pub struct Env {
    /// `CIRKA_LIBCLANG` (empty: search the libclang of `llvm_version`,
    /// then that of `clang`).
    pub libclang: String,
    /// `CIRKA_LLVM_VERSION`.
    pub llvm_version: String,
    /// The clang asked for its resource directory (its built-in headers,
    /// and where its libclang is): `CIRKA_CLANG`, else the clang of the
    /// installed layout (`<bin>/../libexec/llvm/bin/clang`), else
    /// `clang-<llvm_version>` in `PATH` (23-distribution.md §1.4, §8.1).
    pub clang: String,
}

impl Env {
    pub fn from_env() -> Env {
        let bin = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        Env::from_lookup_in(|k| std::env::var(k).ok(), bin.as_deref())
    }

    /// Reads the tools through `get`, and the clang that `CIRKA_CLANG` does
    /// not name from the layout around the directory `bin` of the running
    /// program (`None`: not known). The order is the variable, the layout,
    /// `PATH`, as the driver's (`cirka_driver::Config::from_lookup_in`,
    /// `cirka_driver::layout::Layout::tool`, which finds the same file; this
    /// crate does not depend on the driver, which would bring the code
    /// generator with it). libclang is not part of an archive (23 §8.3): only
    /// the resource directory follows the layout.
    pub fn from_lookup_in(get: impl Fn(&str) -> Option<String>, bin: Option<&Path>) -> Env {
        let var = |k: &str, d: &str| {
            get(k)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| d.to_string())
        };
        let llvm_version = var("CIRKA_LLVM_VERSION", "23");
        let path_clang = format!("clang-{llvm_version}");
        let from_layout = bin.and_then(layout_clang).map(|p| p.display().to_string());
        Env {
            libclang: var("CIRKA_LIBCLANG", ""),
            clang: var("CIRKA_CLANG", &from_layout.unwrap_or(path_clang)),
            llvm_version,
        }
    }

    /// clang's resource directory (its built-in headers).
    fn resource_dir(&self) -> Option<String> {
        let out = std::process::Command::new(&self.clang)
            .arg("--no-default-config")
            .arg("-print-resource-dir")
            .output()
            .ok()?;
        let dir = String::from_utf8(out.stdout).ok()?.trim().to_string();
        (out.status.success() && !dir.is_empty()).then_some(dir)
    }
}

/// The clang of the installed layout around the directory `bin` of
/// `cirka`, `<bin>/../libexec/llvm/bin/clang` (`.exe` on Windows), if it is
/// a file (23-distribution.md §8.2).
fn layout_clang(bin: &Path) -> Option<PathBuf> {
    let p = bin
        .join("..")
        .join("libexec/llvm/bin")
        .join(format!("clang{}", std::env::consts::EXE_SUFFIX));
    p.is_file().then_some(p)
}

/// Reads the header of `opts` and selects the declarations to output.
pub fn generate(env: &Env, opts: &Options) -> Result<Header, Vec<String>> {
    // libclang is used from one thread at a time.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !opts.header.is_file() {
        return Err(vec![format!(
            "error: cannot read {}",
            opts.header.display()
        )]);
    }
    let resource_dir = env.resource_dir();
    let clang = clang::load(
        Some(&env.libclang),
        &env.llvm_version,
        resource_dir.as_deref(),
    )
    .map_err(|e| vec![format!("error: {e}")])?;
    let mut args: Vec<String> = vec![
        "-x".into(),
        "c".into(),
        "-std=gnu17".into(),
        "-ferror-limit=0".into(),
    ];
    if let Some(d) = &resource_dir {
        args.push("-resource-dir".into());
        args.push(d.clone());
    }
    args.extend(opts.clang_args.iter().cloned());
    let (items, files) = read::read(clang, &opts.header, &args, resource_dir.as_deref())?;
    Ok(select(items, &files, opts))
}

/// The roots (the declarations matching the filters, or all without
/// filters) and what they refer to, in source order.
fn select(items: Vec<Item>, files: &[String], opts: &Options) -> Header {
    let index: HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.key.as_str(), i))
        .collect();
    let root = |it: &Item| {
        let name = opts.allowlist.as_ref().is_none_or(|a| {
            a.matches(&it.name)
                || matches!(&it.def, Def::Enum(e) if e.consts.iter().any(|(n, _)| a.matches(n)))
        });
        let file = opts.files.as_ref().is_none_or(|f| f.matches(&it.file));
        !reserved(&it.name) && name && file
    };
    let mut keep = vec![false; items.len()];
    let mut stack: Vec<usize> = (0..items.len()).filter(|&i| root(&items[i])).collect();
    while let Some(i) = stack.pop() {
        if std::mem::replace(&mut keep[i], true) {
            continue;
        }
        let mut refs = Vec::new();
        match &items[i].def {
            Def::Record(r) => r.fields.iter().for_each(|f| f.ty.refs(&mut refs)),
            Def::Alias(t) => t.refs(&mut refs),
            Def::Const(c) => c.ty.refs(&mut refs),
            Def::Function(f) => {
                f.sig.ret.refs(&mut refs);
                f.sig.params.iter().for_each(|p| p.refs(&mut refs));
            }
            Def::Enum(_) | Def::Opaque(_) | Def::Skipped(_) => {}
        }
        stack.extend(refs.iter().filter_map(|k| index.get(k.as_str())));
    }
    let rank = |f: &str| files.iter().position(|g| g == f).unwrap_or(usize::MAX);
    let mut out: Vec<Item> = items
        .into_iter()
        .zip(keep)
        .filter_map(|(it, k)| k.then_some(it))
        .collect();
    out.sort_by_key(|it| (rank(&it.file), it.line));
    Header::new(out)
}

/// The output language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    /// aCHC: Haskell 2010 FFI and `Storable`.
    Haskell,
    /// CirkaLang: `extern` blocks.
    Cirka,
}

/// Writes the declarations as source code of `lang`. `source` names the
/// header in the heading comment.
pub fn print(h: &Header, opts: &Options, lang: Lang, source: &str) -> String {
    match lang {
        Lang::Haskell => print_hs::print(h, opts, source),
        Lang::Cirka => print_cirka::print(h, opts, source),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A temporary installation root, removed at the end of the test.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Root {
            let root =
                std::env::temp_dir().join(format!("cirka-bindgen-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("bin")).unwrap();
            Root(root)
        }

        fn bin(&self) -> PathBuf {
            self.0.join("bin")
        }

        /// The layout's `libexec/llvm/bin/clang`: a script that prints
        /// `resource` for `-print-resource-dir`.
        fn put_layout_clang(&self, resource: &str) -> PathBuf {
            let p = self.0.join("libexec/llvm/bin/clang");
            fake_clang(&p, resource);
            p
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Writes `text` to `path` as an executable file with the permission
    /// bits `mode`, without this process ever opening `path` (BUG-0355): a
    /// child `sh` writes it to a temporary name next to `path`, sets the
    /// mode and renames it onto `path`. A script that this process wrote
    /// itself can fail to start with ETXTBSY (errno 26) when a child that
    /// another thread forks keeps a copy of the open descriptor. This is a
    /// copy of `write_executable` of `tests/lib.rs`, which a crate's own
    /// tests cannot use. It panics, with the path and the standard error of
    /// the child, if the child fails. `path` is a regular file or does not
    /// exist: a symbolic link at `path` is replaced, not written through, and
    /// a directory at `path` is refused.
    fn write_executable(path: &std::path::Path, text: &str, mode: u32) {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        const SCRIPT: &str = r#"set -e
if [ -d "$1" ]; then echo "$1 is a directory" >&2; exit 1; fi
t="$1.tmp.$$"
trap 'rm -f -- "$t"' EXIT
cat > "$t"
chmod -- "$2" "$t"
mv -f -- "$t" "$1""#;
        let mut child = Command::new("sh")
            .arg("-c")
            .arg(SCRIPT)
            .arg("sh")
            .arg(path)
            .arg(format!("{mode:o}"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| {
                panic!("write_executable {}: cannot start sh: {e}", path.display())
            });
        let mut stdin = child.stdin.take().expect("piped standard input");
        let wrote = stdin.write_all(text.as_bytes());
        drop(stdin);
        let out = child
            .wait_with_output()
            .unwrap_or_else(|e| panic!("write_executable {}: waiting for sh: {e}", path.display()));
        if !out.status.success() {
            panic!(
                "write_executable {}: sh failed ({}): {}",
                path.display(),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim_end()
            );
        }
        if let Err(e) = wrote {
            panic!("write_executable {}: writing the text: {e}", path.display());
        }
    }

    /// A shell script at `p` that prints `resource` as its resource directory.
    fn fake_clang(p: &Path, resource: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        write_executable(p, &format!("#!/bin/sh\necho {resource}\n"), 0o755);
    }

    /// The resource directory that `env`'s clang prints. The fake clangs are
    /// written by `write_executable`, which leaves no descriptor open, so
    /// the first start should succeed; asking again a few times is a safety
    /// margin against a start that fails for a transient reason.
    fn resource_of(env: &Env) -> Option<String> {
        for _ in 0..5 {
            if let Some(dir) = env.resource_dir() {
                return Some(dir);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        None
    }

    /// The clang of `resource_dir` is `CIRKA_CLANG`, then the layout's
    /// `libexec/llvm/bin/clang`, then `clang-<CIRKA_LLVM_VERSION>` in `PATH`
    /// (FEAT-0347 R3, 23 §1.4). The clangs are scripts; no real clang runs.
    #[test]
    fn resource_dir_looks_at_the_variable_then_the_layout_then_path() {
        let root = Root::new("order");
        let layout = root.put_layout_clang("/layout/res");
        let other = root.0.join("other-clang");
        fake_clang(&other, "/env/res");
        let none = |_: &str| -> Option<String> { None };
        // The layout's clang, when nothing names one.
        let env = Env::from_lookup_in(none, Some(&root.bin()));
        assert_eq!(
            Path::new(&env.clang),
            root.bin().join("../libexec/llvm/bin/clang")
        );
        assert!(layout.is_file());
        assert_eq!(resource_of(&env).as_deref(), Some("/layout/res"));
        // `CIRKA_CLANG` wins over the layout, and an empty value is no
        // value.
        let named = other.display().to_string();
        let get = |k: &str| (k == "CIRKA_CLANG").then(|| named.clone());
        let env = Env::from_lookup_in(get, Some(&root.bin()));
        assert_eq!(env.clang, named);
        assert_eq!(resource_of(&env).as_deref(), Some("/env/res"));
        let empty = |k: &str| (k == "CIRKA_CLANG").then(String::new);
        let env = Env::from_lookup_in(empty, Some(&root.bin()));
        assert_eq!(resource_of(&env).as_deref(), Some("/layout/res"));
        // Without either, the name in `PATH` (which `Command` looks up).
        let env = Env::from_lookup_in(none, None);
        assert_eq!(env.clang, "clang-23");
        let bare = Root::new("bare");
        let env = Env::from_lookup_in(none, Some(&bare.bin()));
        assert_eq!(env.clang, "clang-23");
        let v = |k: &str| (k == "CIRKA_LLVM_VERSION").then(|| "99".to_string());
        assert_eq!(Env::from_lookup_in(v, Some(&bare.bin())).clang, "clang-99");
        // A layout whose `libexec/llvm/bin` has a directory named `clang`,
        // not a file, has no clang.
        std::fs::create_dir_all(bare.0.join("libexec/llvm/bin/clang")).unwrap();
        assert_eq!(
            Env::from_lookup_in(none, Some(&bare.bin())).clang,
            "clang-23"
        );
    }
}
