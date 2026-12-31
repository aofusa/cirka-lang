//! Linking macOS programs on Linux (FEAT-0352, ADR-262, ADR-404,
//! docs/design/23-distribution.md §5): `cirka build --target=<arm64|x86_64
//! macOS>` runs clang 23 with `-fuse-ld=lld` (clang finds `ld64.lld`) and
//! `-isysroot` on the Open SDK 11.3 of the image (`CIRKA_OPEN_SDK_DIR`, which
//! the `Dockerfile` sets from the pin of `dist/pins.toml`), or on the user's
//! `SDKROOT`. Nothing runs here: running on a Mac is FEAT-0353.
//!
//! Needs from the image, besides clang 23 with lld and the Rust targets of
//! both macOS CPUs:
//!
//! - `CIRKA_OPEN_SDK_DIR`: the directory of the Open SDK. The tests that link,
//!   and the one that reads its stubs, skip, with a `skipped:` line that says
//!   so, when it is unset.
//! - The runtime of each macOS target. It is built here, with
//!   `scripts/build-runtime.sh --target <triple>` (a static library: nothing
//!   links, so it needs no SDK), into `target/rt-<triple>/<triple>/release`
//!   when `scripts/ci.sh runtime-targets` has not built it already.
//!
//! The tests of the pure parts (the Mach-O reader, the link map, the list of
//! symbols and the libraries' C imports, the words of a stub, the pin and
//! the image) and the one with a stand-in clang need none of this and always
//! run.

use cirka_testkit::{RunOutput, repo_root};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// The macOS targets, with the `cputype` of their Mach-O files.
const TARGETS: [(&str, u32); 2] = [
    ("aarch64-apple-darwin", 0x0100_000c),
    ("x86_64-apple-darwin", 0x0100_0007),
];

/// The programs that are linked: a hello (`strings` prints `Hello, world!`),
/// the recursion and data of the first version, files and processes, threads
/// and TCP sockets on the event loop (kqueue). Each is an existing test
/// program of `tests/cirkalang/run`.
const PROGRAMS: [&str; 6] = [
    "tests/cirkalang/run/v001/strings.cirka",
    "tests/cirkalang/run/v001/fib.cirka",
    "tests/cirkalang/run/v001/adt.cirka",
    "tests/cirkalang/run/v002/std_fs.cirka",
    "tests/cirkalang/run/v005/threads.cirka",
    "tests/cirkalang/run/v005/net_tcp.cirka",
];

/// The allow-list of libSystem symbols (23 §5.5).
const SYMBOLS_FILE: &str = "tests/macos/libsystem-symbols.txt";

/// The libSystem symbols that the macOS `cirka` and `achc` may leave
/// undefined (23 §5.5, BUG-0349): the allow-list of
/// `scripts/check-cross-artifacts.py`, which reads the same file.
const COMPILER_SYMBOLS_FILE: &str = "tests/macos/compiler-libsystem-symbols.txt";

// ---- the pure parts --------------------------------------------------------

/// What the checks read of a 64-bit Mach-O file.
#[derive(Debug, Default, PartialEq, Eq)]
struct MachO {
    cputype: u32,
    /// `MH_EXECUTE` is 2.
    filetype: u32,
    /// The names of the dylibs it loads (`LC_LOAD_DYLIB` and its weak,
    /// re-exported and lazy forms).
    dylibs: Vec<String>,
    /// An `LC_CODE_SIGNATURE` load command is there.
    code_signature: bool,
    /// `LC_BUILD_VERSION`: the platform (1 is macOS) and the minimum OS
    /// version, `xxxx.yy.zz` in the nibbles of a `u32`.
    build_version: Option<(u32, u32)>,
}

/// Reads the header and the load commands of a 64-bit little-endian Mach-O
/// file (`MH_MAGIC_64`), as the loader does.
fn parse_macho(b: &[u8]) -> Result<MachO, String> {
    let u32_at = |o: usize| -> Result<u32, String> {
        b.get(o..o + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| format!("truncated at {o:#x} ({} bytes)", b.len()))
    };
    let magic = u32_at(0)?;
    if magic != 0xfeed_facf {
        return Err(format!(
            "not a 64-bit little-endian Mach-O file: magic {magic:#x}"
        ));
    }
    let mut m = MachO {
        cputype: u32_at(4)?,
        filetype: u32_at(12)?,
        ..MachO::default()
    };
    let ncmds = u32_at(16)?;
    let mut off = 32usize;
    for _ in 0..ncmds {
        let cmd = u32_at(off)?;
        let size = u32_at(off + 4)? as usize;
        if size < 8 {
            return Err(format!("load command {cmd:#x} of size {size} at {off:#x}"));
        }
        match cmd {
            // LC_LOAD_DYLIB, LC_LOAD_WEAK_DYLIB, LC_REEXPORT_DYLIB,
            // LC_LAZY_LOAD_DYLIB.
            0x0c | 0x8000_0018 | 0x8000_001f | 0x20 => {
                let name_off = u32_at(off + 8)? as usize;
                let bytes = b
                    .get(off + name_off..off + size)
                    .ok_or_else(|| format!("dylib name outside its command at {off:#x}"))?;
                let end = bytes.iter().position(|&c| c == 0).unwrap_or(bytes.len());
                m.dylibs
                    .push(String::from_utf8_lossy(&bytes[..end]).into_owned());
            }
            0x1d => m.code_signature = true,
            0x32 => m.build_version = Some((u32_at(off + 8)?, u32_at(off + 12)?)),
            _ => {}
        }
        off += size;
    }
    Ok(m)
}

/// A small Mach-O executable for the reader's test: the header, a
/// `LC_BUILD_VERSION` (macOS, minos 11.0), a `LC_LOAD_DYLIB` of each of
/// `dylibs` and, when asked, an `LC_CODE_SIGNATURE`.
fn synthetic_macho(cputype: u32, dylibs: &[&str], signed: bool) -> Vec<u8> {
    fn put(v: &mut Vec<u8>, x: u32) {
        v.extend(x.to_le_bytes());
    }
    let mut cmds: Vec<u8> = Vec::new();
    let mut n = 0u32;
    // LC_BUILD_VERSION: cmd, size, platform, minos, sdk, ntools.
    for x in [0x32, 24, 1, 0x000b_0000, 0x000b_0300, 0] {
        put(&mut cmds, x);
    }
    n += 1;
    for d in dylibs {
        // LC_LOAD_DYLIB: cmd, size, name offset (24), timestamp, versions,
        // then the name, padded to 8 bytes.
        let size = (24 + d.len() + 1).div_ceil(8) * 8;
        for x in [0x0c, size as u32, 24, 2, 0x0001_0000, 0x0001_0000] {
            put(&mut cmds, x);
        }
        cmds.extend(d.as_bytes());
        cmds.resize(cmds.len() + (size - 24 - d.len()), 0);
        n += 1;
    }
    if signed {
        for x in [0x1d, 16, 0x4000, 0x100] {
            put(&mut cmds, x);
        }
        n += 1;
    }
    let mut v = Vec::new();
    for x in [
        0xfeed_facf,
        cputype,
        3,
        2,
        n,
        cmds.len() as u32,
        0x0020_0085,
        0,
    ] {
        put(&mut v, x);
    }
    v.extend(cmds);
    v
}

#[test]
fn the_macho_reader_reads_the_load_commands() {
    let signed = synthetic_macho(0x0100_000c, &["/usr/lib/libSystem.B.dylib"], true);
    assert_eq!(
        parse_macho(&signed),
        Ok(MachO {
            cputype: 0x0100_000c,
            filetype: 2,
            dylibs: vec!["/usr/lib/libSystem.B.dylib".to_string()],
            code_signature: true,
            build_version: Some((1, 0x000b_0000)),
        })
    );
    let plain = synthetic_macho(
        0x0100_0007,
        &["/usr/lib/libSystem.B.dylib", "/usr/lib/libm.dylib"],
        false,
    );
    let m = parse_macho(&plain).unwrap();
    assert!(!m.code_signature);
    assert_eq!(m.dylibs.len(), 2);
    assert_eq!(m.dylibs[1], "/usr/lib/libm.dylib");
    // Not Mach-O, and cut short.
    assert!(parse_macho(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0").is_err());
    assert!(parse_macho(&signed[..40]).is_err());
}

/// What `llvm-nm` printed (without `-u`), as the symbols it names: the
/// defined and the undefined (`U`, and `w` for a weak reference). The lines
/// of an archive (`member.o:` headers) and the other symbol types fall out.
/// `llvm-nm -u` is not read: for a Mach-O file it prints bare names, without
/// the `U` column, which this would drop.
fn nm_symbols(out: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut defined, mut undefined) = (BTreeSet::new(), BTreeSet::new());
    for l in out.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        match t[..] {
            ["U" | "u" | "w", name] => {
                undefined.insert(name.to_string());
            }
            [_, kind, name] if kind.len() == 1 && kind != "U" && kind != "u" => {
                defined.insert(name.to_string());
            }
            _ => {}
        }
    }
    (defined, undefined)
}

#[test]
fn nm_output_is_read_as_defined_and_undefined_symbols() {
    let out = "\nfoo.o:\n0000000000000000 T _main\n0000000000001000 s ltmp1\n                 U _malloc\n                 w _weak_ref\n\nbar.o:\n                 U _main\n0000000000000010 D _data\n";
    let (d, u) = nm_symbols(out);
    assert_eq!(
        d.iter().map(String::as_str).collect::<Vec<_>>(),
        ["_data", "_main", "ltmp1"]
    );
    assert_eq!(
        u.iter().map(String::as_str).collect::<Vec<_>>(),
        ["_main", "_malloc", "_weak_ref"]
    );
    // A linked Mach-O executable, as `llvm-nm` prints it without `-u`: the
    // undefined names of libSystem and dyld's binder; the header symbol and
    // the program's own are defined.
    let exe = "0000000100000000 T __mh_execute_header\n\
               0000000100003f2c T _main\n\
               0000000100008008 d __dyld_private\n\
               \x20                U _malloc\n\
               \x20                U _pthread_create\n\
               \x20                U dyld_stub_binder\n";
    let (d, u) = nm_symbols(exe);
    assert_eq!(
        d.iter().map(String::as_str).collect::<Vec<_>>(),
        ["__dyld_private", "__mh_execute_header", "_main"]
    );
    assert_eq!(
        u.iter().map(String::as_str).collect::<Vec<_>>(),
        ["_malloc", "_pthread_create", "dyld_stub_binder"]
    );
    // The bare names of `llvm-nm -u` on Mach-O are not taken for symbols:
    // the outputs are read without `-u`.
    assert_eq!(
        nm_symbols("_malloc\n_pthread_create\n"),
        (BTreeSet::new(), BTreeSet::new())
    );
}

/// The allow-list: the names of `SYMBOLS_FILE`.
fn allowed_symbols() -> BTreeSet<String> {
    symbols_of(SYMBOLS_FILE)
}

/// The names of the list file `file` (relative to the repository root).
fn symbols_of(file: &str) -> BTreeSet<String> {
    let text = std::fs::read_to_string(repo_root().join(file)).unwrap();
    parse_symbol_list(&text)
}

fn parse_symbol_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// The names in `undefined` that the list does not allow, with the message
/// that tells what to do about them.
fn unlisted(
    undefined: &BTreeSet<String>,
    allowed: &BTreeSet<String>,
    what: &str,
) -> Option<String> {
    let new: Vec<&str> = undefined
        .iter()
        .filter(|s| !allowed.contains(*s))
        .map(String::as_str)
        .collect();
    (!new.is_empty()).then(|| {
        format!(
            "{what} leaves symbols undefined that {SYMBOLS_FILE} does not list: {}. \
             Each must exist in libSystem on macOS 11.0, the deployment target: check its \
             availability in the SDK's headers and in the stub of the Open SDK \
             (usr/lib/libSystem.B.tbd; docs/design/23-distribution.md section 5.5), and add \
             it to the list only if it does. A newer function makes the program fail to \
             start on macOS 11.0.",
            new.join(" ")
        )
    })
}

#[test]
fn the_symbol_list_is_well_formed() {
    let text = std::fs::read_to_string(repo_root().join(SYMBOLS_FILE)).unwrap();
    let mut seen = BTreeSet::new();
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        assert!(!l.contains(char::is_whitespace), "`{l}`: one name per line");
        assert!(
            l.starts_with('_') || l == "dyld_stub_binder",
            "`{l}`: Mach-O names carry the leading underscore"
        );
        assert!(seen.insert(l.to_string()), "`{l}` is listed twice");
    }
    let allowed = parse_symbol_list(&text);
    // The libc of the basic calls, the 64-bit inode variants of x86_64 and
    // the zeroing entry points that LLVM calls for Darwin in place of memset.
    for s in [
        "_bzero",
        "___bzero",
        "_malloc",
        "_pthread_create",
        "_kevent",
        "_readdir$INODE64",
        "dyld_stub_binder",
    ] {
        assert!(allowed.contains(s), "{s}");
    }
    // A new symbol is reported with what to do about it; a listed one is not.
    let undefined: BTreeSet<String> = ["_malloc", "_not_in_libsystem"]
        .map(str::to_string)
        .into_iter()
        .collect();
    let m = unlisted(&undefined, &allowed, "x").unwrap();
    assert!(m.contains("_not_in_libsystem"), "{m}");
    assert!(!m.contains("_malloc"), "{m}");
    assert!(m.contains("macOS 11.0"), "{m}");
    let free: BTreeSet<String> = BTreeSet::from(["_free".to_string()]);
    assert_eq!(unlisted(&free, &allowed, "x"), None);
}

/// The compiler's list (BUG-0349) is a plain list of names: one per line,
/// no duplicates, each with the leading underscore (as `llvm-nm` prints a
/// Mach-O name; `dyld_stub_binder` is the one name the linker writes
/// without it, as on D3's list), and it holds what the macOS compilers
/// certainly import. The check that reads it is
/// `scripts/check-cross-artifacts.py`; its Rust tests are in
/// `tests/cross_build.rs`.
#[test]
fn the_compiler_symbol_list_is_well_formed() {
    let text = std::fs::read_to_string(repo_root().join(COMPILER_SYMBOLS_FILE)).unwrap();
    let mut seen = BTreeSet::new();
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        assert!(!l.contains(char::is_whitespace), "`{l}`: one name per line");
        assert!(
            l.starts_with('_') || l == "dyld_stub_binder",
            "`{l}`: Mach-O names carry the leading underscore"
        );
        assert!(seen.insert(l.to_string()), "`{l}` is listed twice");
    }
    assert_eq!(seen, parse_symbol_list(&text));
    for s in [
        "_malloc",
        "_dlopen",
        "__NSGetArgv",
        "__Unwind_Backtrace",
        "__availability_version_check",
        "_preadv",
        "_pwritev",
        "_readdir$INODE64",
        "dyld_stub_binder",
    ] {
        assert!(seen.contains(s), "{s}");
    }
}

/// The libraries that libSystem holds on macOS: an `extern "C"` block that
/// links only these, or nothing, takes its functions from libSystem (`-lm`
/// and `-lpthread` resolve to its stubs there).
const LIBSYSTEM_LIBS: [&str; 4] = ["c", "m", "pthread", "dl"];

/// The offset just after the next `extern "C"` of `text`, with any
/// whitespace between the two words, as the lexer allows; `None` when there
/// is none. `extern` must start a word.
fn next_extern_c(text: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find("extern") {
        let start = from + at;
        let after = start + "extern".len();
        let word_start = text[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let rest = &text[after..];
        let gap = rest.len() - rest.trim_start().len();
        if word_start && rest[gap..].starts_with("\"C\"") {
            return Some(after + gap + "\"C\"".len());
        }
        from = after;
    }
    None
}

/// The C functions that a source of `lib/cirkalang` imports from libSystem:
/// the `fn` declarations of each `extern "C"` block whose `link`s are all in
/// [`LIBSYSTEM_LIBS`], by the name that the linker sees (the string after
/// `=`, when there is one: `"&sym"` takes the address of `sym`, and
/// `"wrapper"` and `"dynamic"` name no symbol; spec-v0.0.6.md §1.5).
/// `--` comments are skipped, and a block may hold `struct`s with their own
/// braces. A block that links another library (`SDL3`, `vulkan`, `ssl`, ...)
/// is not libSystem's. An `extern "C"` that is not such a block is an error,
/// so that the scan never skips one.
fn libsystem_imports(src: &str) -> Result<Vec<String>, String> {
    const HEAD: &str = "extern \"C\"";
    let text = src
        .lines()
        .map(|l| l.split_once("--").map_or(l, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    let mut names = Vec::new();
    let mut rest = text.as_str();
    while let Some(after) = next_extern_c(rest) {
        rest = &rest[after..];
        let open = rest
            .find('{')
            .ok_or_else(|| format!("an `{HEAD}` without a block"))?;
        // Between the head and the block: `link "<library>"` pairs only.
        let parts: Vec<&str> = rest[..open].split('"').collect();
        if parts.len().is_multiple_of(2)
            || !parts
                .iter()
                .step_by(2)
                .all(|w| matches!(w.trim(), "" | "link"))
        {
            return Err(format!(
                "an `{HEAD}` that is not a block: `{HEAD}{}`",
                &rest[..open]
            ));
        }
        let links: Vec<&str> = parts.iter().skip(1).step_by(2).copied().collect();
        let mut depth = 0usize;
        let mut close = None;
        for (i, c) in rest[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close.ok_or_else(|| format!("an `{HEAD}` block without its `}}`"))?;
        if links.iter().all(|l| LIBSYSTEM_LIBS.contains(l)) {
            for statement in rest[open + 1..close].split(';') {
                // A declaration that follows a `struct` starts after its `}`.
                let s = statement.rsplit(['{', '}']).next().unwrap_or("").trim();
                let Some(decl) = s
                    .strip_prefix("fn")
                    .filter(|d| d.starts_with(char::is_whitespace))
                else {
                    continue;
                };
                let name: String = decl
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                let symbol = match decl.rsplit_once('=') {
                    Some((_, s)) => s.trim().trim_matches('"').to_string(),
                    None => name,
                };
                match symbol.as_str() {
                    "wrapper" | "dynamic" => {}
                    s => names.push(s.strip_prefix('&').unwrap_or(s).to_string()),
                }
            }
        }
        rest = &rest[close + 1..];
    }
    Ok(names)
}

/// The scan of a source's `extern "C"` blocks reads the names that the
/// linker sees, past comments and `struct`s, and only in the blocks of
/// libSystem.
#[test]
fn the_libsystem_imports_of_a_source_are_read() {
    let src = r#"module M;
-- extern "C" { fn not_this(); }
private extern "C" {
  fn getpid() -> IO CInt; -- a comment with } and fn fake();
  fn call(
    Ptr (),
    CULLong
  ) -> IO CULLong = "cirka_call";
}
extern "C" link "m" {
  fn atanh(Float) -> Float;
}
extern "C" link "SDL3" {
  fn setHint(Ptr CChar, Ptr CChar) -> IO CBool = "SDL_SetHint";
}
private extern "C" link "ssl" link "crypto" {
  fn sslNew(Ptr ()) -> IO (Ptr ()) = "SSL_new";
}
extern "C" {
  struct V {
    x : CFloat;
  }
  fn fopen(Ptr CChar, Ptr CChar) -> IO (Ptr ());
}
private extern "cirka" {
  fn cirka_errno() -> IO Int;
}
extern
  "C" {
  fn getuid() -> IO CUInt;
  fn environAddress() -> Ptr (Ptr CChar) = "&environ";
  fn mkCallback(Callback) -> IO (FunPtr Callback) = "wrapper";
  fn callCallback(FunPtr Callback) -> Callback = "dynamic";
}
"#;
    assert_eq!(
        libsystem_imports(src).unwrap(),
        [
            "getpid",
            "cirka_call",
            "atanh",
            "fopen",
            "getuid",
            "environ"
        ]
    );
    // What the scan cannot read is an error, not a block without names.
    assert!(libsystem_imports("extern \"C\" {\n  fn f() -> IO ();\n").is_err());
    assert!(libsystem_imports("extern \"C\" fn f() -> IO ();\nx { }").is_err());
}

/// The libraries call libSystem directly too, not only through the runtime
/// (`Std.Process`, `Std.Os`, `Std.Math`, the stdio of `Vulkan`): a macOS
/// program that imports one leaves those names undefined, so each must be
/// in the list. The programs that the tests link reach only some of them;
/// this reads every `extern "C"` block of `lib/cirkalang`. The runtime's own
/// functions (`cirka_*`) are not libSystem's.
#[test]
fn the_libraries_import_only_listed_libsystem_symbols() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension() == Some(OsStr::new("cirka")) {
                out.push(p);
            }
        }
    }
    let root = repo_root();
    let mut files = Vec::new();
    walk(&root.join("lib/cirkalang"), &mut files);
    files.sort();
    let allowed = allowed_symbols();
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap_or(f).display().to_string();
        match libsystem_imports(&std::fs::read_to_string(f).unwrap()) {
            Ok(names) => {
                let imported: BTreeSet<String> = names
                    .iter()
                    .filter(|n| !n.starts_with("cirka_"))
                    .map(|n| format!("_{n}"))
                    .collect();
                if let Some(msg) = unlisted(&imported, &allowed, &rel) {
                    problems.push(msg);
                }
                seen.extend(imported);
            }
            Err(e) => problems.push(format!("{rel}: {e}")),
        }
    }
    // Not vacuous: the scan finds imports of each kind.
    for s in ["_getpid", "_getuid", "_sin", "_atanh", "_fopen"] {
        assert!(seen.contains(s), "the scan of lib/cirkalang found no {s}");
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// The words of a text-based stub (`.tbd`, TAPI's YAML or JSON): the runs of
/// the characters of a Mach-O name (letters, digits, `_`, `$`, `.`), which
/// drops the quotes. The exported names are words; so are the keys and the
/// parts of paths, which no listed name equals.
fn tbd_words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.')))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

#[test]
fn the_words_of_a_stub_are_its_names() {
    let yaml = "--- !tapi-tbd\ntbd-version: 4\ntargets: [ x86_64-macos, arm64-macos ]\n\
                install-name: '/usr/lib/system/libsystem_c.dylib'\nexports:\n  \
                - targets: [ x86_64-macos ]\n    symbols: [ '_readdir$INODE64', _getpid,\n      \
                _fopen ]\n...\n";
    let w = tbd_words(yaml);
    for s in ["_readdir$INODE64", "_getpid", "_fopen", "libsystem_c.dylib"] {
        assert!(w.contains(s), "{s}");
    }
    assert!(!w.contains("_readdir"), "a name with `$` stays whole");
    let json = r#"{"main_library":{"exported_symbols":[{"text":{"global":["_sysctlbyname","dyld_stub_binder"]}}]}}"#;
    let w = tbd_words(json);
    assert!(w.contains("_sysctlbyname") && w.contains("dyld_stub_binder"));
    assert!(!w.contains("_getpid"));
}

/// The object files of a link map written by lld (`-Wl,-map,<file>`): the
/// `# Object files:` section, one `[ n] path` line each (a dylib or a `.tbd`
/// stub is listed there too).
fn map_objects(map: &str) -> Result<Vec<String>, String> {
    let mut lines = map.lines();
    if !lines.any(|l| l.starts_with("# Object files:")) {
        return Err(format!(
            "the link map has no `# Object files:` section; it starts:\n{}",
            map.lines().take(20).collect::<Vec<_>>().join("\n")
        ));
    }
    let mut out = Vec::new();
    for l in lines {
        if l.starts_with('#') {
            break;
        }
        if let Some((_, path)) = l.strip_prefix('[').and_then(|r| r.split_once(']')) {
            out.push(path.trim().to_string());
        }
    }
    Ok(out)
}

/// What is wrong with the files of a link: a file of the SDK that is not a
/// `.tbd` stub of its `usr/lib` (an object or an archive such as `crt1.o`,
/// a framework), and a map that lists no stub of `<sdk>/usr/lib` at all (it
/// would prove nothing). lld names a stub by the path it opened: for `-lm`,
/// `-lpthread` and the `-lSystem` that clang adds, `usr/lib/libm.tbd`,
/// `libpthread.tbd` and `libSystem.tbd` (symbolic links to
/// `libSystem.B.tbd`, which lld does not resolve), so no one name is
/// required; that the output loads `/usr/lib/libSystem.B.dylib` is checked
/// on its load commands.
fn sdk_problems(objects: &[String], sdk: &Path) -> Vec<String> {
    let sdk = sdk.to_string_lossy().into_owned();
    let lib = format!("{}/usr/lib/", sdk.trim_end_matches('/'));
    let stub = |o: &str| o.contains(lib.as_str()) && o.ends_with(".tbd");
    let mut problems: Vec<String> = objects
        .iter()
        .filter(|o| o.contains(sdk.as_str()) && !stub(o.as_str()))
        .map(|o| format!("a file of the SDK is linked in, and it is no .tbd stub of usr/lib: {o}"))
        .collect();
    if !objects.iter().any(|o| stub(o.as_str())) {
        problems.push(format!(
            "the link map lists no .tbd stub of {lib}; its objects:\n{}",
            objects.join("\n")
        ));
    }
    problems
}

#[test]
fn the_link_map_shows_whether_sdk_objects_are_linked_in() {
    let sdk = Path::new("/sdk/MacOSX11.3.sdk");
    let map = "# Path: /w/out\n# Arch: arm64\n# Object files:\n\
               [  0] linker synthesized\n\
               [  1] /w/out-1a2b3c.o\n\
               [  2] /rt/libcirka_rt.a(cirka_rt-1.o)\n\
               [  3] /sdk/MacOSX11.3.sdk/usr/lib/libm.tbd\n\
               [  4] /sdk/MacOSX11.3.sdk/usr/lib/libpthread.tbd\n\
               [  5] /sdk/MacOSX11.3.sdk/usr/lib/libSystem.tbd\n\
               # Sections:\n# Address Size Segment Section\n[  9] not an object\n";
    let objects = map_objects(map).unwrap();
    assert_eq!(objects.len(), 6);
    // The stubs that `-lm`, `-lpthread` and `-lSystem` open; no
    // `libSystem.B.tbd` is needed.
    assert_eq!(sdk_problems(&objects, sdk), Vec::<String>::new());
    let one = [
        objects[1].clone(),
        "/sdk/MacOSX11.3.sdk/usr/lib/libSystem.B.tbd".to_string(),
    ];
    assert_eq!(sdk_problems(&one, sdk), Vec::<String>::new());
    // A stub outside usr/lib (a framework) is no stub of libSystem.
    let mut framework = objects.clone();
    framework
        .push("/sdk/MacOSX11.3.sdk/System/Library/Frameworks/Foo.framework/Foo.tbd".to_string());
    let p = sdk_problems(&framework, sdk);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("Foo.tbd"), "{p:?}");
    // An object of the SDK (the start-up file of an old deployment target).
    let mut bad = objects.clone();
    bad.push("/sdk/MacOSX11.3.sdk/usr/lib/crt1.10.6.o".to_string());
    let p = sdk_problems(&bad, sdk);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(p[0].contains("crt1.10.6.o"), "{p:?}");
    // A map without the stub, and without the section.
    assert_eq!(sdk_problems(&objects[..3], sdk).len(), 1);
    assert!(map_objects("nothing here\n").is_err());
}

/// The pin and the image agree: the `Dockerfile`'s `ARG`s for the Open SDK
/// are the URL, size and SHA-256 of `[open-sdk.macos-universal]` in
/// `dist/pins.toml`, so that an edit of one is not forgotten in the other.
#[test]
fn the_image_fetches_what_the_pin_says() {
    let root = repo_root();
    let pins = std::fs::read_to_string(root.join("dist/pins.toml")).unwrap();
    let docker = std::fs::read_to_string(root.join("Dockerfile")).unwrap();
    let section = pins
        .split("\n[")
        .find(|s| s.starts_with("open-sdk.macos-universal]"))
        .expect("dist/pins.toml has [open-sdk.macos-universal]");
    let field = |k: &str| -> String {
        section
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{k} = ")))
            .unwrap_or_else(|| panic!("`{k}` is missing in [open-sdk.macos-universal]"))
            .trim_matches('"')
            .to_string()
    };
    let arg = |k: &str| -> String {
        docker
            .lines()
            .find_map(|l| l.strip_prefix(&format!("ARG {k}=")))
            .unwrap_or_else(|| panic!("the Dockerfile has no `ARG {k}=`"))
            .trim()
            .to_string()
    };
    assert_eq!(arg("OPEN_SDK_URL"), field("url"));
    assert_eq!(arg("OPEN_SDK_SIZE"), field("size"));
    assert_eq!(arg("OPEN_SDK_SHA256"), field("sha256"));
    assert_eq!(field("sha256").len(), 64);
    assert!(field("url").ends_with(&field("file")));
    // The tests find the SDK where the image puts it (`.env.sample`).
    assert!(docker.contains("ENV CIRKA_OPEN_SDK_DIR=/opt/macos-open-sdk/MacOSX11.3.sdk"));
    let sample = std::fs::read_to_string(root.join(".env.sample")).unwrap();
    assert!(sample.contains("CIRKA_OPEN_SDK_DIR=/opt/macos-open-sdk/MacOSX11.3.sdk"));
}

/// CI's test jobs forbid the skip of the tests that need the Open SDK: the
/// `forbid` pattern of `.github/workflows/ci.yml` names it, so a shard whose
/// image lost `CIRKA_OPEN_SDK_DIR` fails.
#[test]
fn ci_forbids_the_skip_without_the_sdk() {
    let ci = std::fs::read_to_string(repo_root().join(".github/workflows/ci.yml")).unwrap();
    let forbid = ci
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("forbid='"))
        .expect("ci.yml sets forbid='...'");
    assert!(forbid.contains(SKIP_NO_SDK), "{forbid}");
}

// ---- running `cirka` and the tools ------------------------------------------

fn config() -> cirka_driver::Config {
    cirka_testkit::init();
    cirka_driver::Config::from_env()
}

/// The start of the skip line of the tests that need the Open SDK. CI's
/// test jobs forbid it (`.github/workflows/ci.yml`, the `forbid` pattern),
/// so that a lost variable fails the shard instead of passing it.
const SKIP_NO_SDK: &str = "CIRKA_OPEN_SDK_DIR is not set";

/// The Open SDK of the image (`CIRKA_OPEN_SDK_DIR`); `None`, with the line
/// of the skip, when it is unset. A value that is no directory is a broken
/// image, which fails.
fn open_sdk() -> Option<PathBuf> {
    cirka_testkit::init();
    match std::env::var_os("CIRKA_OPEN_SDK_DIR").filter(|v| !v.is_empty()) {
        None => {
            eprintln!(
                "skipped: {SKIP_NO_SDK} (the image of the Dockerfile sets it to the Open SDK \
                 11.3; docs/design/23-distribution.md section 5)"
            );
            None
        }
        Some(v) => {
            let p = PathBuf::from(v);
            assert!(
                p.join("usr/lib/libSystem.B.tbd").exists(),
                "CIRKA_OPEN_SDK_DIR={} holds no usr/lib/libSystem.B.tbd: not an SDK",
                p.display()
            );
            Some(p)
        }
    }
}

/// The directory of `libcirka_rt.a` for `triple` (`CIRKA_RUNTIME_DIR` of the
/// link), built when it is not there: `scripts/build-runtime.sh --target`
/// compiles the static library for the target; nothing is linked.
fn runtime_dir(triple: &str) -> PathBuf {
    static BUILD: Mutex<()> = Mutex::new(());
    let dir = repo_root().join(format!("target/rt-{triple}/{triple}/release"));
    let _guard = BUILD.lock().unwrap_or_else(|e| e.into_inner());
    if !dir.join("libcirka_rt.a").is_file() {
        let out = Command::new("bash")
            .arg(repo_root().join("scripts/build-runtime.sh"))
            .args(["--target", triple])
            .current_dir(repo_root())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "scripts/build-runtime.sh --target {triple} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(
        dir.join("libcirka_rt.a").is_file(),
        "no runtime for {triple} at {}",
        dir.display()
    );
    dir
}

/// `cirka build --target=<target> -o <out> <src>` in `work`, with `env` set
/// and `unset` removed from the environment, and `extra` arguments.
fn cirka_build(
    work: &Path,
    target: &str,
    src: &Path,
    out: &Path,
    env: &[(&str, &OsStr)],
    unset: &[&str],
    extra: &[String],
) -> RunOutput {
    let (_, cirka) = cirka_integration::cli_bins();
    let mut cmd = Command::new(cirka);
    cmd.arg("build")
        .arg(format!("--target={target}"))
        .arg(format!("--build-dir={}", work.display()))
        .arg("-o")
        .arg(out)
        .args(extra);
    cmd.args(cirka_integration::syntax_flag(src));
    cmd.arg(src).current_dir(work);
    for k in unset {
        cmd.env_remove(k);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cirka_testkit::run_with_stdin(cmd, None).unwrap()
}

fn work(case: &str) -> PathBuf {
    cirka_testkit::work_dir("macos-link", case)
}

/// The `llvm-nm` of the image (`CIRKA_NM`) on `file`.
fn nm(file: &Path, args: &[&str]) -> String {
    let cfg = config();
    let out = Command::new(&cfg.nm)
        .args(args)
        .arg(file)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {} (CIRKA_NM): {e}", cfg.nm));
    assert!(
        out.status.success(),
        "{} {} failed:\n{}",
        cfg.nm,
        file.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Links every program for `triple` with the Open SDK and checks each output:
/// a Mach-O executable of the CPU, minimum macOS 11.0, loading only dylibs of
/// `/usr/lib` (libSystem); an ad-hoc signature on arm64 (lld signs); its
/// undefined symbols (the `U` lines of `llvm-nm`) all in the list of
/// libSystem symbols; and no file of the SDK but `.tbd` stubs of its
/// `usr/lib` in the link (the map that lld writes).
fn link_programs_for(triple: &str, cputype: u32) {
    let Some(sdk) = open_sdk() else {
        return;
    };
    let rt = runtime_dir(triple);
    let allowed = allowed_symbols();
    let mut problems: Vec<String> = Vec::new();
    for rel in PROGRAMS {
        let src = repo_root().join(rel);
        let name = format!("{triple}-{}", rel.replace('/', "-"));
        let w = work(&name);
        let exe = w.join("a.out");
        let map = w.join("a.map");
        let out = cirka_build(
            &w,
            triple,
            &src,
            &exe,
            &[
                ("SDKROOT", sdk.as_os_str()),
                ("CIRKA_RUNTIME_DIR", rt.as_os_str()),
            ],
            &[],
            &[format!("-Wl,-map,{}", map.display())],
        );
        if out.code != 0 {
            problems.push(format!(
                "{rel}: cirka build exited {}:\n{}",
                out.code, out.stderr
            ));
            continue;
        }
        let bytes = std::fs::read(&exe).unwrap();
        let m = match parse_macho(&bytes) {
            Ok(m) => m,
            Err(e) => {
                problems.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let mut bad = |what: String| problems.push(format!("{rel}: {what}"));
        if (m.cputype, m.filetype) != (cputype, 2) {
            bad(format!(
                "cputype {:#x}, filetype {} (wanted {cputype:#x}, 2)",
                m.cputype, m.filetype
            ));
        }
        // macOS (platform 1), minimum 11.0 (ADR-274).
        if m.build_version.map(|(p, v)| (p, v >> 16, (v >> 8) & 0xff)) != Some((1, 11, 0)) {
            bad(format!(
                "LC_BUILD_VERSION (platform, minos): {:?}, wanted macOS 11.0",
                m.build_version
            ));
        }
        // lld signs arm64 outputs ad hoc; arm64 macOS kills unsigned code.
        if cputype == 0x0100_000c && !m.code_signature {
            bad("an arm64 output without LC_CODE_SIGNATURE".to_string());
        }
        if !m.dylibs.iter().any(|d| d == "/usr/lib/libSystem.B.dylib")
            || m.dylibs.iter().any(|d| !d.starts_with("/usr/lib/"))
        {
            bad(format!(
                "loads {:?}: wanted libSystem and only dylibs of /usr/lib",
                m.dylibs
            ));
        }
        // Without `-u`: for Mach-O, `-u` prints bare names (no `U` column).
        let (_, undefined) = nm_symbols(&nm(&exe, &[]));
        if let Some(msg) = unlisted(&undefined, &allowed, rel) {
            bad(msg);
        }
        match std::fs::read_to_string(&map)
            .map_err(|e| format!("no link map {}: {e}", map.display()))
            .and_then(|t| map_objects(&t))
        {
            Ok(objects) => {
                for p in sdk_problems(&objects, &sdk) {
                    bad(p);
                }
            }
            Err(e) => bad(e),
        }
        eprintln!("{triple} {rel}: linked, loads {:?}", m.dylibs);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// The programs link for arm64 macOS on Linux and pass the checks of
/// [`link_programs_for`] (ad-hoc signature included).
#[test]
fn macos_arm64_programs_link_on_linux() {
    link_programs_for(TARGETS[0].0, TARGETS[0].1);
}

/// The same for x86_64 macOS.
#[test]
fn macos_x86_64_programs_link_on_linux() {
    link_programs_for(TARGETS[1].0, TARGETS[1].1);
}

/// What the runtime may use of libSystem (23 §5.5): the symbols that
/// `libcirka_rt.a` of each macOS target leaves undefined (not defined by any
/// of its members, nor the program's own `cirka_*` hooks) are all in the
/// list. This is the whole runtime, not what one program keeps after
/// `-dead_strip`. Needs the runtime of the targets,
/// which is built here; no SDK.
#[test]
fn the_runtime_uses_only_listed_libsystem_symbols() {
    let allowed = allowed_symbols();
    let mut problems = Vec::new();
    for (triple, _) in TARGETS {
        let archive = runtime_dir(triple).join("libcirka_rt.a");
        let (defined, undefined) = nm_symbols(&nm(&archive, &[]));
        // The generated program provides the `cirka_*` hooks (`cirka_main`,
        // `cirka_exception_hook`, ...): no library has them.
        let outside: BTreeSet<String> = undefined
            .difference(&defined)
            .filter(|s| !s.starts_with("_cirka_") && !s.starts_with("___cirka"))
            .cloned()
            .collect();
        eprintln!(
            "{triple}: the runtime leaves {} symbols undefined",
            outside.len()
        );
        if let Some(msg) = unlisted(&outside, &allowed, &format!("the runtime for {triple}")) {
            problems.push(msg);
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// Every name of the list is exported by the Open SDK 11.3 (23 §5.5): it is
/// a word of its libSystem stub, `usr/lib/libSystem.B.tbd`. The pinned SDK
/// has it as one TBD v4 document whose only section is `exports` (no
/// `usr/lib/system`, no re-exported libraries), and the check asserts that
/// shape: a section of `undefineds` would make a used name count as an
/// exported one, and a stub of another shape needs another reader. The links
/// above check what six programs use, for each CPU; this checks the whole
/// list (and the one of the compilers `cirka` and `achc`, BUG-0349), on
/// which the checks of the runtime and of the libraries rest. It does not
/// tell the CPUs apart (a name of x86_64 only, such as
/// `_readdir$INODE64`, passes), nor macOS 11.0 from 11.3: that is the
/// availability in the headers, and D4 (FEAT-0353).
#[test]
fn the_listed_symbols_are_in_the_open_sdk_stub() {
    let Some(sdk) = open_sdk() else {
        return;
    };
    let stub = sdk.join("usr/lib/libSystem.B.tbd");
    let text = std::fs::read_to_string(&stub).unwrap_or_else(|e| panic!("{}: {e}", stub.display()));
    let keys: BTreeSet<&str> = text
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
        .filter_map(|l| l.split_once(':').map(|(k, _)| k))
        .collect();
    assert!(
        text.starts_with("--- !tapi-tbd\n")
            && text.matches("--- !tapi-tbd").count() == 1
            && keys.contains("exports")
            && !keys
                .iter()
                .any(|k| k.contains("undefined") || k.contains("reexport")),
        "{} is not the one TBD v4 document of exports that this check reads (its keys: {keys:?})",
        stub.display()
    );
    let words = tbd_words(&text);
    // Both lists: the one of the programs and the runtime (D3), and the one
    // of the compilers `cirka` and `achc` (BUG-0349).
    for file in [SYMBOLS_FILE, COMPILER_SYMBOLS_FILE] {
        let missing: Vec<String> = symbols_of(file)
            .into_iter()
            .filter(|s| !words.contains(s))
            .collect();
        assert!(
            missing.is_empty(),
            "{file} lists names that the Open SDK's stub ({}) does not export: {}. \
             A program that uses one does not link for macOS: find where the name comes from \
             before keeping it.",
            stub.display(),
            missing.join(" ")
        );
    }
}

/// The lists of the pinned Open SDK's tree (23 §5.3): one line per regular
/// file, and one per symbolic link.
const SDK_FILES_LIST: &str = "dist/open-sdk.files.sha256";
const SDK_LINKS_LIST: &str = "dist/open-sdk.symlinks";
/// How many entries 23 §5.3 states for the pinned archive.
const SDK_FILE_COUNT: usize = 2254;
const SDK_LINK_COUNT: usize = 111;

/// What to do when the pin of the SDK changes: the lists belong to one archive.
const SDK_LISTS_HINT: &str = "If the pin of the Open SDK changed (dist/pins.toml), make the two \
    lists again from the new archive and state the new counts: the commands are in \
    docs/design/23-distribution.md section 5.3 (and SDK_FILE_COUNT, SDK_LINK_COUNT here).";

fn read_list(rel: &str) -> Vec<u8> {
    std::fs::read(repo_root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The files of the list: `(path, hex digest)`, as the bytes of each line.
fn files_list() -> Vec<(Vec<u8>, Vec<u8>)> {
    let data = read_list(SDK_FILES_LIST);
    let body = data.strip_suffix(b"\n").unwrap_or(&data);
    body.split(|&b| b == b'\n')
        .map(|l| {
            assert!(
                l.len() > 66 && l[64] == b' ' && l[65] == b' ',
                "{SDK_FILES_LIST}: a line is not `<hex>  <path>`: {}",
                String::from_utf8_lossy(l)
            );
            (l[66..].to_vec(), l[..64].to_vec())
        })
        .collect()
}

/// The links of the list: `(path, target)`.
fn links_list() -> Vec<(Vec<u8>, Vec<u8>)> {
    let data = read_list(SDK_LINKS_LIST);
    let body = data.strip_suffix(b"\n").unwrap_or(&data);
    body.split(|&b| b == b'\n')
        .map(|l| {
            let sep = b" -> ";
            let at: Vec<usize> = (0..l.len().saturating_sub(sep.len() - 1))
                .filter(|&i| l[i..].starts_with(sep))
                .collect();
            assert!(
                at.len() == 1,
                "{SDK_LINKS_LIST}: a line must hold ` -> ` once: {}",
                String::from_utf8_lossy(l)
            );
            (l[..at[0]].to_vec(), l[at[0] + sep.len()..].to_vec())
        })
        .collect()
}

/// The two lists are well formed and have the counts of 23 §5.3. No SDK.
#[test]
fn the_open_sdk_lists_are_well_formed() {
    for rel in [SDK_FILES_LIST, SDK_LINKS_LIST] {
        let data = read_list(rel);
        assert!(data.ends_with(b"\n"), "{rel} does not end with LF");
        assert!(!data.contains(&b'\r'), "{rel} has a CR");
        assert!(
            !data.windows(2).any(|w| w == b"\n\n"),
            "{rel} has an empty line"
        );
        assert!(!data.starts_with(b"\n"), "{rel} starts with an empty line");
    }
    let files = files_list();
    for (path, digest) in &files {
        let shown = String::from_utf8_lossy(path);
        assert!(
            path.starts_with(b"./") && path.len() > 2,
            "{shown}: no `./` prefix"
        );
        assert!(
            !path.contains(&b'\\') && !path.contains(&b'\n'),
            "{shown}: sha256sum would escape this name"
        );
        assert!(
            digest
                .iter()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "{shown}: the digest is not 64 lowercase hex digits"
        );
    }
    let links = links_list();
    for (path, target) in &links {
        let shown = String::from_utf8_lossy(path);
        assert!(
            path.starts_with(b"./") && path.len() > 2,
            "{shown}: no `./` prefix"
        );
        assert!(!target.is_empty(), "{shown}: an empty target");
    }
    // Byte order of `./<path>` (LC_ALL=C sort -z), no path twice.
    for (rel, paths) in [
        (
            SDK_FILES_LIST,
            files.iter().map(|f| &f.0).collect::<Vec<_>>(),
        ),
        (
            SDK_LINKS_LIST,
            links.iter().map(|l| &l.0).collect::<Vec<_>>(),
        ),
    ] {
        for w in paths.windows(2) {
            assert!(
                w[0] < w[1],
                "{rel}: `{}` is not before `{}` (sorted by the bytes of the path, no path twice)",
                String::from_utf8_lossy(w[0]),
                String::from_utf8_lossy(w[1])
            );
        }
    }
    assert_eq!(
        files.len(),
        SDK_FILE_COUNT,
        "files in {SDK_FILES_LIST}. {SDK_LISTS_HINT}"
    );
    assert_eq!(
        links.len(),
        SDK_LINK_COUNT,
        "links in {SDK_LINKS_LIST}. {SDK_LISTS_HINT}"
    );
}

/// The tree that `tar` unpacked in the image (`CIRKA_OPEN_SDK_DIR`) is the
/// tree of the two lists, which were made from the archive with Python's
/// `tarfile` (23 §5.3): the same files with the same SHA-256, the same
/// symbolic links with the same targets, no other file or link. So two
/// unpackings by two programs give the same files and links. Directories are
/// not compared (all but two hold a listed file or link; the two are empty
/// licence directories, 23 §5.3), nor are modes. `--strict` makes sha256sum
/// fail on a line that it cannot read, instead of skipping it.
#[test]
fn the_open_sdk_tree_is_the_tree_of_the_lists() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let Some(sdk) = open_sdk() else {
        return;
    };
    let list = repo_root().join(SDK_FILES_LIST);
    let out = Command::new("sha256sum")
        .args(["--quiet", "--strict", "-c"])
        .arg(&list)
        .current_dir(&sdk)
        .output()
        .expect("run sha256sum");
    assert!(
        out.status.success(),
        "sha256sum -c {} in {} failed ({}).\nstdout:\n{}\nstderr:\n{}\n{SDK_LISTS_HINT}",
        list.display(),
        sdk.display(),
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    // Walk without following a link.
    fn walk(
        dir: &Path,
        rel: &[u8],
        files: &mut BTreeSet<Vec<u8>>,
        links: &mut Vec<(Vec<u8>, Vec<u8>)>,
        other: &mut Vec<Vec<u8>>,
    ) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().file_name())
            .collect();
        entries.sort();
        for name in entries {
            let path = dir.join(&name);
            let mut r = rel.to_vec();
            r.push(b'/');
            r.extend_from_slice(name.as_bytes());
            let ft = std::fs::symlink_metadata(&path).unwrap().file_type();
            if ft.is_symlink() {
                let target = std::fs::read_link(&path)
                    .unwrap()
                    .into_os_string()
                    .into_vec();
                links.push((r, target));
            } else if ft.is_dir() {
                walk(&path, &r, files, links, other);
            } else if ft.is_file() {
                files.insert(r);
            } else {
                other.push(r);
            }
        }
    }
    let (mut files, mut links, mut other) = (BTreeSet::new(), Vec::new(), Vec::new());
    walk(&sdk, b".", &mut files, &mut links, &mut other);
    let show = |v: &[Vec<u8>]| {
        v.iter()
            .take(20)
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect::<Vec<_>>()
            .join("\n  ")
    };
    assert!(
        other.is_empty(),
        "not files, links or directories:\n  {}",
        show(&other)
    );

    let listed: BTreeSet<Vec<u8>> = files_list().into_iter().map(|f| f.0).collect();
    let extra: Vec<Vec<u8>> = files.difference(&listed).cloned().collect();
    let missing: Vec<Vec<u8>> = listed.difference(&files).cloned().collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "the files of {} differ from {SDK_FILES_LIST}.\nextra ({}):\n  {}\nmissing ({}):\n  {}\n{SDK_LISTS_HINT}",
        sdk.display(),
        extra.len(),
        show(&extra),
        missing.len(),
        show(&missing)
    );

    links.sort();
    let listed_links = links_list();
    let line = |l: &(Vec<u8>, Vec<u8>)| {
        format!(
            "{} -> {}",
            String::from_utf8_lossy(&l.0),
            String::from_utf8_lossy(&l.1)
        )
    };
    let extra: Vec<String> = links
        .iter()
        .filter(|l| !listed_links.contains(l))
        .map(line)
        .collect();
    let missing: Vec<String> = listed_links
        .iter()
        .filter(|l| !links.contains(l))
        .map(line)
        .collect();
    assert!(
        extra.is_empty() && missing.is_empty(),
        "the links of {} differ from {SDK_LINKS_LIST}.\nextra ({}):\n  {}\nmissing ({}):\n  {}\n{SDK_LISTS_HINT}",
        sdk.display(),
        extra.len(),
        extra
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  "),
        missing.len(),
        missing
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  ")
    );
}

/// A clang that only records what it was asked: `--version` answers as clang
/// 23, any other call writes its arguments, one per line, to the file named
/// by `CIRKA_FAKE_CLANG_LOG` and creates the output of `-o`.
fn stand_in_clang(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let p = dir.join("fake-clang");
    std::fs::write(
        &p,
        "#!/bin/sh\n\
         case \"$1\" in --version) echo 'clang version 23.1.8 (stand-in)'; exit 0;; esac\n\
         printf '%s\\n' \"$@\" > \"$CIRKA_FAKE_CLANG_LOG\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
         \x20 if [ \"$1\" = -o ]; then : > \"$2\"; fi\n\
         \x20 shift\n\
         done\n\
         exit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

/// The link line is built from `SDKROOT` when it is set: a stand-in clang
/// records its arguments, so this needs no SDK and always runs. The line has
/// `--target=<arch>-apple-macosx11.0.0`, `-fuse-ld=lld` (off a Mac: the
/// clang is `CIRKA_CLANG`'s, not the layout's) and `-isysroot <SDKROOT>`
/// (not another directory, and not the Open SDK of the image),
/// `--no-default-config`, and the runtime of `CIRKA_RUNTIME_DIR`. Without an
/// SDK (`SDKROOT` unset, no Open SDK next to `cirka`) `cirka build` stops
/// before the link with an error that names `SDKROOT`; with an `SDKROOT`
/// that is no directory it names that. Neither panics.
#[test]
fn sdkroot_is_the_sdk_of_the_link_line() {
    let w = work("sdkroot");
    let clang = stand_in_clang(&w);
    let log = w.join("clang.log");
    let rt = w.join("rt");
    std::fs::create_dir_all(&rt).unwrap();
    std::fs::write(rt.join("libcirka_rt.a"), "!<arch>\n").unwrap();
    let mine = w.join("my-own.sdk");
    std::fs::create_dir_all(&mine).unwrap();
    let src = repo_root().join("tests/cirkalang/run/v001/fib.cirka");
    let env = |sdk: &Path| -> Vec<(&'static str, std::ffi::OsString)> {
        vec![
            ("CIRKA_CLANG", clang.clone().into_os_string()),
            ("CIRKA_RUNTIME_DIR", rt.clone().into_os_string()),
            ("CIRKA_FAKE_CLANG_LOG", log.clone().into_os_string()),
            ("SDKROOT", sdk.as_os_str().to_os_string()),
        ]
    };
    for (triple, llvm) in [
        ("aarch64-apple-darwin", "arm64-apple-macosx11.0.0"),
        ("x86_64-apple-darwin", "x86_64-apple-macosx11.0.0"),
    ] {
        let _ = std::fs::remove_file(&log);
        let e = env(&mine);
        let env_refs: Vec<(&str, &OsStr)> = e.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
        let exe = w.join(format!("{triple}.out"));
        let out = cirka_build(&w, triple, &src, &exe, &env_refs, &[], &[]);
        assert_eq!(out.code, 0, "{triple}: {}", out.stderr);
        let args: Vec<String> = std::fs::read_to_string(&log)
            .unwrap_or_else(|e| panic!("{triple}: the stand-in clang was not run: {e}"))
            .lines()
            .map(str::to_string)
            .collect();
        let at = |a: &str| args.iter().position(|x| x == a);
        assert!(at("--no-default-config").is_some(), "{triple}: {args:?}");
        assert!(
            args.contains(&format!("--target={llvm}")),
            "{triple}: {args:?}"
        );
        // A clang of `CIRKA_CLANG` uses lld off a Mac only (ADR-262): on a
        // Mac it keeps the system linker.
        assert_eq!(
            args.iter().any(|a| a == "-fuse-ld=lld"),
            !cfg!(target_os = "macos"),
            "{triple}: {args:?}"
        );
        let i = at("-isysroot").unwrap_or_else(|| panic!("{triple}: no -isysroot: {args:?}"));
        assert_eq!(
            Path::new(&args[i + 1]),
            mine.as_path(),
            "{triple}: {args:?}"
        );
        assert_eq!(
            args.iter().filter(|a| *a == "-isysroot").count(),
            1,
            "{args:?}"
        );
        assert!(
            args.iter().any(|a| a.ends_with("libcirka_rt.a")),
            "{args:?}"
        );
        assert!(args.iter().any(|a| a == "-Wl,-dead_strip"), "{args:?}");
    }
    // No SDK at all: an error that names what is missing, before any link.
    let _ = std::fs::remove_file(&log);
    let e = env(&mine);
    let env_refs: Vec<(&str, &OsStr)> = e.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
    let exe = w.join("no-sdk.out");
    let out = cirka_build(
        &w,
        "aarch64-apple-darwin",
        &src,
        &exe,
        &env_refs[..3],
        &["SDKROOT"],
        &[],
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.contains("without a macOS SDK"), "{}", out.stderr);
    assert!(out.stderr.contains("SDKROOT"), "{}", out.stderr);
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    assert!(!log.exists(), "clang ran without an SDK");
    // An SDKROOT that is no directory.
    let gone = w.join("no-such.sdk");
    let e = env(&gone);
    let env_refs: Vec<(&str, &OsStr)> = e.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
    let out = cirka_build(&w, "x86_64-apple-darwin", &src, &exe, &env_refs, &[], &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr.contains("SDKROOT: not a directory"),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    assert!(
        !log.exists(),
        "clang ran with an SDKROOT that is no directory"
    );
}

/// With the real SDK: an `SDKROOT` of another directory than the Open SDK is
/// the one the link uses. The other directory is a fake SDK whose stubs
/// (`usr/lib/libSystem.tbd`, `libm.tbd`, `libpthread.tbd`) are broken files:
/// lld opens them, fails, and names their path, which must be in the error
/// (and the Open SDK's must not). A driver that dropped `-isysroot`, or used
/// the Open SDK instead, fails another way, or links.
#[test]
fn another_sdkroot_replaces_the_open_sdk() {
    let Some(open) = open_sdk() else {
        return;
    };
    let triple = TARGETS[0].0;
    let rt = runtime_dir(triple);
    let w = work("other-sdkroot");
    let fake = w.join("broken.sdk");
    let lib = fake.join("usr/lib");
    std::fs::create_dir_all(&lib).unwrap();
    for stub in ["libSystem.tbd", "libm.tbd", "libpthread.tbd"] {
        std::fs::write(
            lib.join(stub),
            "not a text-based stub: a broken file of a test\n",
        )
        .unwrap();
    }
    let src = repo_root().join("tests/cirkalang/run/v001/fib.cirka");
    let exe = w.join("a.out");
    let _ = std::fs::remove_file(&exe);
    let out = cirka_build(
        &w,
        triple,
        &src,
        &exe,
        &[
            ("SDKROOT", fake.as_os_str()),
            ("CIRKA_RUNTIME_DIR", rt.as_os_str()),
        ],
        &[],
        &[],
    );
    assert_ne!(
        out.code,
        0,
        "linked against a broken SDK; the Open SDK {} was used?",
        open.display()
    );
    assert!(!exe.exists(), "an output exists after a failed link");
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    let lib_path = lib.to_string_lossy().into_owned();
    assert!(
        out.stderr.contains(lib_path.as_str()),
        "the error does not name the broken stubs of SDKROOT ({lib_path}): was SDKROOT the SDK \
         of the link?\n{}",
        out.stderr
    );
    let open_lib = open.join("usr/lib").to_string_lossy().into_owned();
    assert!(
        !out.stderr.contains(open_lib.as_str()),
        "the Open SDK was used beside SDKROOT:\n{}",
        out.stderr
    );
}
