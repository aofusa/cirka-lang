//! Native code generation: LLVM IR → executable with `clang` and
//! `libcirka_rt.a` (07-backend.md §4).

use crate::Config;
use crate::layout::Layout;
use cirka_mir::ir::Module;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Which runtime flavour to link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RuntimeKind {
    #[default]
    Release,
    /// Checks, poisoning and leak reports (`--runtime=debug`).
    Debug,
    /// The release runtime and the generated code instrumented for
    /// ThreadSanitizer (`--runtime=tsan`, 05-runtime.md §9.7).
    Tsan,
}

impl RuntimeKind {
    /// The code generation options for this runtime.
    pub fn codegen_options(self) -> cirka_codegen_llvm::Options {
        cirka_codegen_llvm::Options {
            debug_rt: self == RuntimeKind::Debug,
            tsan: self == RuntimeKind::Tsan,
            unwind: false,
            library: false,
        }
    }

    /// Where `scripts/build-runtime.sh` puts this flavour, and its
    /// subdirectory of `CIRKA_RUNTIME_DIR`.
    fn dirs(self) -> (&'static str, &'static str) {
        match self {
            RuntimeKind::Release => ("target/rt", ""),
            RuntimeKind::Debug => ("target/rt-debug", "debug"),
            RuntimeKind::Tsan => ("target/rt-tsan", "tsan"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct NativeOptions {
    /// LLVM optimization level (0..=3).
    pub opt_level: u8,
    pub runtime: RuntimeKind,
    /// Extra libraries / linker arguments (FFI).
    pub link_args: Vec<String>,
    /// The unwinding mode's code also without a `catch` (`--unwind`).
    pub unwind: bool,
}

impl Default for NativeOptions {
    fn default() -> Self {
        NativeOptions {
            opt_level: 2,
            runtime: RuntimeKind::Release,
            link_args: Vec::new(),
            unwind: false,
        }
    }
}

impl NativeOptions {
    /// The code generator's options.
    pub fn codegen_options(&self) -> cirka_codegen_llvm::Options {
        cirka_codegen_llvm::Options {
            unwind: self.unwind,
            ..self.runtime.codegen_options()
        }
    }
}

/// The directory of the installed layout that holds the runtimes of the
/// target of `cfg` (`lib/cirka/rt/<triple>`, 23-distribution.md §8.2), if
/// `layout` has it.
fn installed_runtime_dir(cfg: &Config, layout: Option<&Layout>) -> Option<PathBuf> {
    let triple =
        cirka_codegen_llvm::target::lookup(&cfg.target).map_or(cfg.target.as_str(), |t| t.triple);
    let dir = layout?.rt_dir(triple);
    dir.is_dir().then_some(dir)
}

/// Locates `libcirka_rt.a` for the requested flavour.
///
/// Order: `$CIRKA_RUNTIME_DIR` (`libcirka_rt.a`, `debug/libcirka_rt.a`),
/// then the installed layout around the executable
/// (`<bin>/../lib/cirka/rt/<triple>/`, [`Layout`]), then the workspace build
/// directories produced by `scripts/build-runtime.sh` (`target/rt/release`,
/// `target/rt-debug/release`) found from the executable's location or the
/// source tree.
/// For x86_64-pc-windows-msvc (the target of `cfg`), the runtime of
/// [`windows_runtime_path`] instead.
pub fn find_runtime(cfg: &Config, kind: RuntimeKind) -> Result<PathBuf, String> {
    find_runtime_in(cfg, kind, Layout::current().as_ref())
}

/// [`find_runtime`] with the installed layout `layout` (testable).
pub fn find_runtime_in(
    cfg: &Config,
    kind: RuntimeKind,
    layout: Option<&Layout>,
) -> Result<PathBuf, String> {
    if is_windows(&cfg.target) {
        let installed = layout
            .map(Layout::rt_root)
            .filter(|r| r.join(WINDOWS_TRIPLE).is_dir());
        let p = windows_runtime_path(cfg.runtime_dir.as_deref().or(installed.as_deref()), kind)?;
        return if p.exists() {
            Ok(p)
        } else {
            Err(format!("runtime library not found: {}", p.display()))
        };
    }
    let (target, sub) = kind.dirs();
    if let Some(dir) = &cfg.runtime_dir {
        let p = dir.join(sub).join("libcirka_rt.a");
        return if p.exists() {
            Ok(p)
        } else {
            Err(format!("runtime library not found: {}", p.display()))
        };
    }
    if let Some(dir) = installed_runtime_dir(cfg, layout) {
        let p = dir.join(sub).join("libcirka_rt.a");
        if p.exists() {
            return Ok(p);
        }
    }
    let rel = format!("{target}/release/libcirka_rt.a");
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        roots.extend(exe.ancestors().map(Path::to_path_buf));
    }
    roots.push(workspace_root());
    for r in roots {
        let p = r.join(&rel);
        if p.exists() {
            return Ok(p);
        }
    }
    Err(format!(
        "runtime library `{rel}` not found; run scripts/build-runtime.sh or set CIRKA_RUNTIME_DIR"
    ))
}

/// The workspace root at build time of the driver.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// Builds the release and debug runtime libraries if they are missing
/// (used by tests; the CI script builds them up front).
pub fn ensure_runtime_built() -> Result<(), String> {
    static ONCE: std::sync::Mutex<Option<Result<(), String>>> = std::sync::Mutex::new(None);
    let mut g = ONCE.lock().unwrap();
    if let Some(r) = &*g {
        return r.clone();
    }
    let r = build_runtime(RuntimeKind::Release).and_then(|()| build_runtime(RuntimeKind::Debug));
    *g = Some(r.clone());
    r
}

/// Builds the ThreadSanitizer runtime if it is missing (tests with threads).
pub fn ensure_tsan_runtime_built() -> Result<(), String> {
    static ONCE: std::sync::Mutex<Option<Result<(), String>>> = std::sync::Mutex::new(None);
    let mut g = ONCE.lock().unwrap();
    if let Some(r) = &*g {
        return r.clone();
    }
    let r = build_runtime(RuntimeKind::Tsan);
    *g = Some(r.clone());
    r
}

/// Whether ThreadSanitizer programs can run here: a probe built with
/// `-fsanitize=thread` runs. With high-entropy ASLR it re-executes itself
/// with ASLR disabled through `personality(2)`, which Docker's default
/// seccomp profile forbids (05-runtime.md §9.7): the tests skip the tsan
/// configurations there, and `scripts/ci.sh` says so.
pub fn tsan_usable(cfg: &Config) -> bool {
    static USABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *USABLE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("cirka-tsan-probe-{}", std::process::id()));
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let (c, exe) = (dir.join("probe.c"), dir.join("probe"));
        let ok = std::fs::write(&c, "int main(void) { return 0; }\n").is_ok()
            && Command::new(&cfg.clang)
                .arg(NO_DEFAULT_CONFIG)
                .arg("-fsanitize=thread")
                .arg(&c)
                .arg("-o")
                .arg(&exe)
                .output()
                .is_ok_and(|o| o.status.success())
            && Command::new(&exe)
                .output()
                .is_ok_and(|o| o.status.success());
        let _ = std::fs::remove_dir_all(&dir);
        ok
    })
}

/// The `RUSTFLAGS` of every flavour of the runtime: code of an executable,
/// whose own calls and statics need no GOT (FEAT-1026).
const RUNTIME_RUSTFLAGS: &str = "-C relocation-model=pie";

/// The `RUSTFLAGS` of the runtime off Linux (a native build on macOS): the
/// target's default code model (ADR-262), as `plain` in the build script.
const PLAIN_RUSTFLAGS: &str = "";

/// The `RUSTFLAGS` of the release and debug flavours on this host, those
/// of `scripts/build-runtime.sh` on the same OS: cargo rebuilds the
/// runtime whenever the two alternate (ADR-268).
const HOST_RUSTFLAGS: &str = if cfg!(target_os = "linux") {
    RUNTIME_RUSTFLAGS
} else {
    PLAIN_RUSTFLAGS
};

/// The further `RUSTFLAGS` of the ThreadSanitizer flavour: stable Rust has
/// no sanitizers (built with `RUSTC_BOOTSTRAP=1`), `core` (not
/// instrumented) is accepted with `-Cunsafe-allow-abi-mismatch=sanitizer`
/// (05-runtime.md §9.7), and the runtime calls libc's I/O functions
/// (`--cfg cirka_tsan`, FEAT-1007).
const TSAN_RUSTFLAGS: &str =
    "-Zsanitizer=thread -Cunsafe-allow-abi-mismatch=sanitizer --cfg cirka_tsan";

/// Builds one flavour of the runtime as `scripts/build-runtime.sh` does
/// (the same flags: cargo rebuilds the runtime when they change).
fn build_runtime(kind: RuntimeKind) -> Result<(), String> {
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(workspace_root()).args([
        "build",
        "-q",
        "-p",
        "cirka-runtime",
        "--release",
        "--target-dir",
        kind.dirs().0,
    ]);
    match kind {
        RuntimeKind::Release => {
            cmd.env("RUSTFLAGS", HOST_RUSTFLAGS);
        }
        RuntimeKind::Debug => {
            cmd.env("RUSTFLAGS", HOST_RUSTFLAGS)
                .args(["--features", "debug-rt"]);
        }
        RuntimeKind::Tsan => {
            cmd.env("RUSTC_BOOTSTRAP", "1")
                .env("RUSTFLAGS", format!("{RUNTIME_RUSTFLAGS} {TSAN_RUSTFLAGS}"));
        }
    }
    match cmd.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "building the runtime failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        )),
        Err(e) => Err(format!("cannot run cargo: {e}")),
    }
}

/// The LLVM optimization level of an optimization level of the compiler:
/// `-O2` compares with `opt-level=3` of a Rust release build (07-backend.md).
pub fn llvm_opt_level(opt_level: u8) -> u8 {
    match opt_level {
        0 | 1 => opt_level,
        _ => 3,
    }
}

/// The optimization arguments of `clang` for `opt_level`: `-O<n>`, and at
/// LLVM `-O3` the vectorization of floating-point reductions that keeps
/// the order of the additions (FEAT-1010, 07-backend.md §3): the
/// additions are done lane by lane in the original order, so the result
/// does not change, and the other operations of the loop (divisions,
/// multiplications, conversions) are done several at a time.
pub fn llvm_opt_args(opt_level: u8) -> Vec<String> {
    let l = llvm_opt_level(opt_level);
    let mut args = vec![format!("-O{l}")];
    if l >= 3 {
        args.extend([
            "-mllvm".to_string(),
            "-force-ordered-reductions".to_string(),
        ]);
    }
    args
}

/// Whether the output of `clang --version` names Apple's clang, which is
/// not upstream's: it splits hot and cold code by default (BUG-0172).
pub fn is_apple_clang_version(version: &str) -> bool {
    version.trim_start().starts_with("Apple clang")
}

/// The output of `clang --version`: asked once per compiler and process,
/// for [`is_apple_clang`] and [`check_clang_version`]. `None`: the compiler
/// does not run.
fn clang_version_text(clang: &str) -> Option<String> {
    static SEEN: std::sync::Mutex<Vec<(String, Option<String>)>> =
        std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, text)) = seen.iter().find(|(c, _)| c == clang) {
        return text.clone();
    }
    // A program that was just written can still be open for writing in
    // another thread (ETXTBSY, errno 26): ask again a few times.
    let mut output = Command::new(clang).arg("--version").output();
    for _ in 0..5 {
        if !matches!(&output, Err(e) if e.raw_os_error() == Some(26)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        output = Command::new(clang).arg("--version").output();
    }
    let text = output
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    seen.push((clang.to_string(), text.clone()));
    text
}

/// Whether the C compiler `clang` is Apple's: asked once per compiler
/// and process (`clang --version`). A compiler that does not run is not.
fn is_apple_clang(clang: &str) -> bool {
    clang_version_text(clang).is_some_and(|v| is_apple_clang_version(&v))
}

/// The major version in the output of `clang --version`
/// (`clang version 23.1.8 (...)`, also `Ubuntu clang version 18.1.3`).
pub fn clang_major_version(version: &str) -> Option<u32> {
    let rest = version.split("clang version ").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The error of a `clang` whose major version is not `expected`, the one of
/// the IR that this compiler writes (ADR-110, 23-distribution.md §7): an
/// older clang cannot read the IR, and a newer one may not. It is made
/// before the link, and names both versions and the clang. The compiler
/// is asked once per process ([`clang_version_text`]). A clang that does
/// not run, or whose version line is not recognised, passes: the link
/// reports it in its own words. Apple's clang passes too, whose version
/// numbers are Apple's own (it takes the IR as it always has, BUG-0172).
pub fn check_llvm_version(clang: &str, expected: u32) -> Result<(), String> {
    let Some(text) = clang_version_text(clang) else {
        return Ok(());
    };
    if is_apple_clang_version(&text) {
        return Ok(());
    }
    match clang_major_version(&text) {
        Some(major) if major != expected => Err(format!(
            "`{clang}` is clang {major} (`{}`), but the LLVM IR of this compiler is version \
             {expected}, which a clang of another major version may not read: use clang \
             {expected} (CIRKA_CLANG names it; an installation has it in libexec/llvm/bin)",
            text.lines().next().unwrap_or_default().trim()
        )),
        _ => Ok(()),
    }
}

/// [`check_llvm_version`] for the LLVM version of the code generator
/// (`cirka_codegen_llvm::CIRKA_LLVM_VERSION`).
pub fn check_clang_version(clang: &str) -> Result<(), String> {
    check_llvm_version(clang, cirka_codegen_llvm::CIRKA_LLVM_VERSION)
}

/// What Apple's clang needs beyond upstream's options (BUG-0172): no
/// hot/cold splitting. Apple's clang runs it by default from `-O1`; it
/// moves blocks that end in a `musttail` call into `.cold.` functions of
/// the C convention, where the call is no longer followed by `ret`, and
/// the backend stops ("failed to perform tail call elimination"). The
/// option is one of cc1, which upstream's clang rejects.
pub fn apple_clang_args(apple: bool) -> Vec<String> {
    if apple {
        vec!["-Xclang".to_string(), "-fno-split-cold-code".to_string()]
    } else {
        Vec::new()
    }
}

/// The arguments of `clang` that name the target `target` (a triple of
/// the table, or an alias) when it compiles a module: `--target=` and no
/// warning about the module's triple. On macOS the triple is the module's
/// (`Target::llvm_triple`, with the deployment target, ADR-274), and
/// Apple's clang gets [`apple_clang_args`]. Other targets keep the name
/// given. Every command line of clang starts with `--no-default-config`:
/// the configuration files of llvm-mingw's clang (`<triple>-clang.cfg`,
/// which adds `-rtlib=compiler-rt` and more for mingw) must not join the
/// link of another target (23-distribution.md §8.1); what the Windows link
/// needs of them it names itself ([`MINGW_CONFIG_ARGS`]).
pub fn clang_target_args(clang: &str, target: &str) -> Vec<String> {
    use cirka_codegen_llvm::target::{Os, lookup};
    let mac = lookup(target).ok().filter(|t| t.os == Os::MacOs);
    let mut args = vec![
        NO_DEFAULT_CONFIG.to_string(),
        format!("--target={}", mac.map_or(target, |t| t.llvm_triple)),
        "-Wno-override-module".to_string(),
    ];
    if mac.is_some() {
        args.extend(apple_clang_args(is_apple_clang(clang)));
    }
    args
}

/// The option that stops clang from reading its default configuration
/// file ([`clang_target_args`]).
pub const NO_DEFAULT_CONFIG: &str = "--no-default-config";

/// What llvm-mingw's configuration file of a mingw target
/// (`x86_64-w64-windows-gnu.cfg`) gives clang: its own runtime library,
/// unwinder and C++ library, and lld. The mingw form of the Windows link
/// ([`mingw_link_commands`]) names them itself, as clang runs with
/// [`NO_DEFAULT_CONFIG`] (23-distribution.md §4.3, §8.1; FEAT-0351).
pub const MINGW_CONFIG_ARGS: [&str; 4] = [
    "-rtlib=compiler-rt",
    "-unwindlib=libunwind",
    "-stdlib=libc++",
    "-fuse-ld=lld",
];

/// The triple of Windows, the one target that links from another machine
/// (with `CIRKA_WINDOWS_SDK_DIR`, ADR-283).
pub const WINDOWS_TRIPLE: &str = "x86_64-pc-windows-msvc";

/// Whether `target` (a triple of the table, or an alias) is Windows.
pub fn is_windows(target: &str) -> bool {
    cirka_codegen_llvm::target::lookup(target)
        .is_ok_and(|t| t.os == cirka_codegen_llvm::target::Os::Windows)
}

/// The runtime of Windows in the directory `dir` (`CIRKA_RUNTIME_DIR`,
/// ADR-283): `<dir>/x86_64-pc-windows-msvc/cirka_rt.lib` and
/// `<dir>/x86_64-pc-windows-msvc/debug/cirka_rt.lib`, the layout that
/// `scripts/build-cross.sh windows --runtime` writes (its `rt/`). There is
/// no ThreadSanitizer runtime for Windows, and no default directory.
pub fn windows_runtime_path(dir: Option<&Path>, kind: RuntimeKind) -> Result<PathBuf, String> {
    let sub = match kind {
        RuntimeKind::Release => None,
        RuntimeKind::Debug => Some("debug"),
        RuntimeKind::Tsan => {
            return Err(format!(
                "`--runtime=tsan` is not available for target `{WINDOWS_TRIPLE}`: \
                 ThreadSanitizer runs on Linux only (05-runtime.md §9.7)"
            ));
        }
    };
    let dir = dir.ok_or_else(|| {
        format!(
            "the runtime for target `{WINDOWS_TRIPLE}` is not found: set CIRKA_RUNTIME_DIR \
             to the directory `rt` of `scripts/build-cross.sh windows --runtime` (it holds \
             `{WINDOWS_TRIPLE}/cirka_rt.lib`)"
        )
    })?;
    let mut p = dir.join(WINDOWS_TRIPLE);
    if let Some(sub) = sub {
        p.push(sub);
    }
    p.push("cirka_rt.lib");
    Ok(p)
}

/// The library directories of the MSVC CRT and the Windows SDK in xwin's
/// layout under `sdk` (`CIRKA_WINDOWS_SDK_DIR`, ADR-283): `crt/lib/<arch>`,
/// `sdk/lib/um/<arch>` and `sdk/lib/ucrt/<arch>`, where `<arch>` is xwin's
/// `x86_64`, or Microsoft's `x64` (xwin's `--preserve-ms-arch-notation`)
/// when only that exists.
pub fn windows_lib_dirs(sdk: &Path) -> Vec<PathBuf> {
    let arch = if !sdk.join("crt/lib/x86_64").exists() && sdk.join("crt/lib/x64").exists() {
        "x64"
    } else {
        "x86_64"
    };
    ["crt/lib", "sdk/lib/um", "sdk/lib/ucrt"]
        .iter()
        .map(|d| sdk.join(d).join(arch))
        .collect()
}

/// The C runtime of a Windows executable (ADR-283): the static CRT
/// (`/MT`: libcmt, libvcruntime, libucrt), so that the program runs on a
/// Windows without the Visual C++ redistributable, as cirka.exe does with
/// `+crt-static`. clang's `-l<name>` is lld-link's `<name>.lib`.
const WINDOWS_CRT: [&str; 3] = ["-llibucrt", "-llibvcruntime", "-llibcmt"];

/// The system libraries of the runtime on Windows: those of the `#[link]`
/// blocks of `cirka-runtime/src/sys/windows.rs` (ADR-278).
const WINDOWS_SYSTEM_LIBS: [&str; 2] = ["-lkernel32", "-lbcrypt"];

/// The C runtimes a Windows executable never takes besides the static one
/// (ADR-283): the DLL CRT (`/MD`) and the debug CRTs. A library that asks
/// for one (`/DEFAULTLIB`) does not bring a second CRT into the program.
const WINDOWS_OTHER_CRTS: [&str; 9] = [
    "msvcrt.lib",
    "msvcrtd.lib",
    "vcruntime.lib",
    "vcruntimed.lib",
    "ucrt.lib",
    "ucrtd.lib",
    "libcmtd.lib",
    "libvcruntimed.lib",
    "libucrtd.lib",
];

/// The libraries of Linux's C library that are the UCRT's and kernel32's
/// on Windows: an FFI `-lm` (`extern "C" link "m"`), `-lpthread`, `-ldl`
/// or `-lc` is dropped for Windows, where no such library exists.
const POSIX_LIBS: [&str; 4] = ["-lm", "-lpthread", "-ldl", "-lc"];

/// The FFI link arguments (`-l`, `-L`, `-Wl,` and the program's C
/// libraries) for Windows: as given, which clang passes to lld-link in its
/// form (`-l<lib>` is `<lib>.lib`, `-L<dir>` is `-libpath:<dir>`, `-Wl,`
/// must hold lld-link's options), less the C library's [`POSIX_LIBS`].
pub fn windows_ffi_args(args: &[String]) -> Vec<String> {
    args.iter()
        .filter(|a| !POSIX_LIBS.contains(&a.as_str()))
        .cloned()
        .collect()
}

/// The arguments of `clang` that link the IR file `ll` with the runtime
/// `rt` into the Windows executable `exe` (ADR-283, 07-backend.md §4.2):
///
/// - clang runs lld-link (`-fuse-ld=lld`) for `--target=x86_64-pc-windows-msvc`;
/// - the static CRT comes before the runtime: `cirka_rt.lib` holds Rust's
///   compiler-builtins, and lld-link takes a symbol from the first library
///   on the command line that defines it, so the program's math functions
///   are the UCRT's (as `-lm` before the runtime on Linux, BUG-0028);
/// - the SDK's library directories (`/libpath:`) when `sdk` is given (else
///   clang's own search, as on a Windows machine with Visual Studio);
/// - `/subsystem:console`, `/opt:ref` (GNU ld's `--gc-sections`), and no
///   other CRT ([`WINDOWS_OTHER_CRTS`]);
/// - the PE stack reserve stays the default (1 MiB): the program runs on a
///   thread of its own with `CIRKA_STACK_SIZE` (05-runtime.md §12.1), and
///   the first thread only starts it.
pub fn windows_link_args(
    clang: &str,
    ll: &Path,
    rt: &Path,
    sdk: Option<&Path>,
    opts: &NativeOptions,
    exe: &Path,
) -> Vec<String> {
    let mut args = llvm_opt_args(opts.opt_level);
    args.extend(clang_target_args(clang, WINDOWS_TRIPLE));
    args.push("-fuse-ld=lld".to_string());
    args.push(ll.display().to_string());
    args.extend(WINDOWS_CRT.iter().map(|s| s.to_string()));
    args.push(rt.display().to_string());
    args.extend(WINDOWS_SYSTEM_LIBS.iter().map(|s| s.to_string()));
    args.extend(windows_ffi_args(&opts.link_args));
    let mut linker: Vec<String> = Vec::new();
    if let Some(sdk) = sdk {
        linker.extend(
            windows_lib_dirs(sdk)
                .iter()
                .map(|d| format!("/libpath:{}", d.display())),
        );
    }
    linker.extend(["/subsystem:console".to_string(), "/opt:ref".to_string()]);
    linker.extend(
        WINDOWS_OTHER_CRTS
            .iter()
            .map(|l| format!("/nodefaultlib:{l}")),
    );
    for a in linker {
        args.push("-Xlinker".to_string());
        args.push(a);
    }
    args.push("-o".to_string());
    args.push(exe.display().to_string());
    args
}

/// The target that clang gets for the link and the shim of the mingw form
/// of the Windows link: llvm-mingw's triple, which makes clang run the
/// MinGW driver (the `crt2.o` start-up code, `ld.lld` in its MinGW mode).
/// The program's object is compiled for [`WINDOWS_TRIPLE`] all the same.
pub const MINGW_TRIPLE: &str = "x86_64-w64-mingw32";

/// The shim of the mingw form: the two symbols that msvc code references
/// and only Microsoft's CRT defines (FEAT-0351's first trial, 23 §4.2). The
/// driver assembles it at each link ([`mingw_link_commands`]) so that
/// nothing more is shipped; it must never be part of `cirka_rt.lib`, which
/// the msvc form links before Microsoft's CRT: its weak `__chkstk` would be
/// taken there, and `___chkstk_ms` does not exist in that form.
///
/// - `__chkstk` is the stack probe of msvc code (the generated code calls it
///   for a frame of 4 KiB or more). mingw's is `___chkstk_ms` (compiler-rt's
///   builtins), which probes the same pages and leaves `rsp` unchanged, as
///   the msvc convention wants; the shim jumps to it. Weak, so that a
///   `__chkstk` of a library wins.
/// - `_fltused` is a marker that msvc code using floating point references;
///   the CRT defines it as `0x9875`. Weak, for the same reason.
pub const MINGW_SHIM: &str = "\t.text\n\
\t.weak\t__chkstk\n\
__chkstk:\n\
\tjmp\t___chkstk_ms\n\
\t.data\n\
\t.weak\t_fltused\n\
_fltused:\n\
\t.long\t0x9875\n";

/// The three runs of clang that link a Windows program in the mingw form
/// (23 §4.3, ADR-426): the object, the shim and the executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MingwLink {
    /// The object of the program: the same code generation as the msvc
    /// form (`-O<n>`, `--target=x86_64-pc-windows-msvc`), so that the object
    /// is the one the msvc form would have made.
    pub compile: Vec<String>,
    /// The assembly of the shim ([`MINGW_SHIM`], written to `shim.s`).
    pub shim: Vec<String>,
    /// The link with mingw-w64's start-up code and libraries.
    pub link: Vec<String>,
}

/// The command lines of the mingw form of the Windows link, which
/// `link_ir` runs one after the other in `work` (the files `out.obj`,
/// `shim.s`, `shim.o` are in it) for the IR file `ll`, the runtime `rt`, the
/// sysroot `sysroot` and the executable `exe`:
///
/// 1. compile `ll` for the msvc triple into `out.obj`;
/// 2. assemble the shim for the mingw triple;
/// 3. link, with `--no-default-config` and [`MINGW_CONFIG_ARGS`] (the
///    configuration file's part, named here), the sysroot, `-lmingwex -lucrt`
///    before the runtime (the program's math functions are the C library's,
///    BUG-0028), the system libraries of the runtime,
///    `-Wl,--disable-runtime-pseudo-reloc` ([`MINGW_NO_PSEUDO_RELOC`], before
///    the FFI arguments so that a user's `-Wl,--enable-runtime-pseudo-reloc`
///    wins), the FFI arguments, the shim after all libraries (its symbols are
///    weak and fill what no library defines), `--gc-sections` and the console
///    subsystem. None of the msvc form's `/libpath:`, `/nodefaultlib:` or
///    `-llib*` arguments.
pub fn mingw_link_commands(
    clang: &str,
    ll: &Path,
    work: &Path,
    rt: &Path,
    sysroot: &Path,
    opts: &NativeOptions,
    exe: &Path,
) -> MingwLink {
    let obj = work.join("out.obj");
    let shim_s = work.join("shim.s");
    let shim_o = work.join("shim.o");
    let display = |p: &Path| p.display().to_string();

    let mut compile = llvm_opt_args(opts.opt_level);
    compile.extend(clang_target_args(clang, WINDOWS_TRIPLE));
    compile.extend([
        "-c".to_string(),
        display(ll),
        "-o".to_string(),
        display(&obj),
    ]);

    let shim = vec![
        NO_DEFAULT_CONFIG.to_string(),
        format!("--target={MINGW_TRIPLE}"),
        "-c".to_string(),
        display(&shim_s),
        "-o".to_string(),
        display(&shim_o),
    ];

    let mut link = vec![
        NO_DEFAULT_CONFIG.to_string(),
        format!("--target={MINGW_TRIPLE}"),
    ];
    link.extend(MINGW_CONFIG_ARGS.iter().map(|s| s.to_string()));
    link.push(format!("--sysroot={}", sysroot.display()));
    link.push(display(&obj));
    link.extend(MINGW_C_LIBS.iter().map(|s| s.to_string()));
    link.push(display(rt));
    link.extend(WINDOWS_SYSTEM_LIBS.iter().map(|s| s.to_string()));
    link.push(MINGW_NO_PSEUDO_RELOC.to_string());
    link.extend(windows_ffi_args(&opts.link_args));
    link.push(display(&shim_o));
    link.extend(MINGW_LINKER_ARGS.iter().map(|s| s.to_string()));
    link.push("-o".to_string());
    link.push(display(exe));
    MingwLink {
        compile,
        shim,
        link,
    }
}

/// mingw-w64's C library of the mingw form (the UCRT import library and the
/// math and C99 functions that Microsoft's CRT also has). They come before
/// the runtime, which holds the weak math functions of Rust's
/// compiler-builtins, so that the program's calls are the C library's
/// (BUG-0028).
const MINGW_C_LIBS: [&str; 2] = ["-lmingwex", "-lucrt"];

/// The option that makes lld refuse the pseudo relocations that an
/// automatic dllimport needs (BUG-0352, ADR-429): each is a link error,
/// "automatic dllimport of Y in X requires pseudo relocations" (the help
/// line of [`pseudo_reloc_help`] follows it). It comes before the FFI
/// arguments, so that a `-Wl,--enable-runtime-pseudo-reloc` among them comes
/// later and wins: lld's MinGW driver reads the pair with
/// `args.hasFlag(OPT_enable_runtime_pseudo_reloc, OPT_disable_runtime_pseudo_reloc, true)`
/// (`lld/MinGW/Driver.cpp` 420-424, llvmorg-23.1.8), and `ArgList::hasFlag`
/// takes the last of the two (its comment in
/// `llvm/include/llvm/Option/ArgList.h`: "If both the option and its
/// negation are present, the last one wins").
const MINGW_NO_PSEUDO_RELOC: &str = "-Wl,--disable-runtime-pseudo-reloc";

/// The linker options of the mingw form: GNU ld's `--gc-sections` (the msvc
/// form's `/opt:ref`) and a console program.
const MINGW_LINKER_ARGS: [&str; 2] = ["-Wl,--gc-sections", "-Wl,--subsystem,console"];

/// The sysroot of the mingw form: the installation's
/// `lib/cirka/sysroot/x86_64-w64-mingw32` ([`Config::mingw_sysroot`]). The
/// error names the part and the msvc form that does not need it.
pub fn mingw_sysroot(cfg: &Config) -> Result<&Path, String> {
    cfg.mingw_sysroot.as_deref().ok_or_else(|| {
        format!(
            "target `{WINDOWS_TRIPLE}` needs a part that this installation does not contain: \
             lib/cirka/sysroot/{}, the mingw-w64 libraries. This is the light image or an \
             archive for another OS; use the cross image (cirka:cross) or the Linux archive, \
             or set CIRKA_WINDOWS_SDK_DIR to the MSVC CRT and Windows SDK libraries, which \
             selects the msvc form instead",
            crate::layout::MINGW_SYSROOT
        )
    })
}

/// The help line that follows the error of a mingw link whose text has
/// lld's "requires pseudo relocations" (BUG-0352, 23-distribution.md §4.5),
/// and nothing else.
pub fn pseudo_reloc_help(error: &str) -> Option<&'static str> {
    error.contains("requires pseudo relocations").then_some(
        "help: a C library calls a function that the UCRT exports only as data \
         (like `lgamma` and `lgammaf`), or uses data of a DLL without \
         `__declspec(dllimport)`; declare it with `__declspec(dllimport)`, or link a \
         definition of it; a reference that is known to be safe (64 bits wide) can be \
         allowed with `-Wl,--enable-runtime-pseudo-reloc` in the program's link arguments",
    )
}

/// What a tool of the Windows link said on its standard error while it
/// succeeded, as warnings: one per non-empty line, each naming the run
/// (`run`, e.g. `mingw form, run 3 of 3, linking`) and the text of the line
/// (BUG-0352). Linux and macOS do not report theirs.
pub fn linker_said(run: &str, stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| format!("the Windows link ({run}) said: {l}"))
        .collect()
}

/// Links the IR file `ll` into the Windows executable `exe` in the mingw
/// form ([`mingw_link_commands`]): three runs of the installation's clang
/// in `work`. An error names the run that failed (and, for a pseudo
/// relocation, adds [`pseudo_reloc_help`]); the Ok value is what the runs
/// said ([`linker_said`]).
fn link_mingw(
    cfg: &Config,
    ll: &Path,
    work: &Path,
    rt: &Path,
    opts: &NativeOptions,
    exe: &Path,
) -> Result<Vec<String>, String> {
    let sysroot = mingw_sysroot(cfg)?;
    let cmds = mingw_link_commands(&cfg.clang, ll, work, rt, sysroot, opts, exe);
    let mut warnings = Vec::new();
    let mut step = |n: u8, what: &str, r: Result<String, String>| -> Result<(), String> {
        let said = r.map_err(|e| {
            let mut msg = format!("the mingw form of the Windows link, run {n} of 3 ({what}): {e}");
            if let Some(help) = pseudo_reloc_help(&e) {
                msg.push('\n');
                msg.push_str(help);
            }
            msg
        })?;
        warnings.extend(linker_said(
            &format!("mingw form, run {n} of 3, {what}"),
            &said,
        ));
        Ok(())
    };
    let run = |args: &[String]| {
        let mut cmd = Command::new(&cfg.clang);
        cmd.args(args);
        run_tool_said(cmd, &cfg.clang)
    };
    step(1, "compiling the program", run(&cmds.compile))?;
    let shim_s = work.join("shim.s");
    let written = std::fs::write(&shim_s, MINGW_SHIM)
        .map(|()| String::new())
        .map_err(|e| format!("cannot write {}: {e}", shim_s.display()));
    step(2, "assembling the shim", written)?;
    step(2, "assembling the shim", run(&cmds.shim))?;
    step(3, "linking", run(&cmds.link))?;
    Ok(warnings)
}

/// Links the IR file `ll` into the Windows executable `exe` in the msvc
/// form ([`windows_link_args`]): one run of clang. The Ok value is what it
/// said ([`linker_said`]).
fn link_msvc(
    cfg: &Config,
    ll: &Path,
    rt: &Path,
    opts: &NativeOptions,
    exe: &Path,
) -> Result<Vec<String>, String> {
    let mut cmd = Command::new(&cfg.clang);
    cmd.args(windows_link_args(
        &cfg.clang,
        ll,
        rt,
        cfg.windows_sdk_dir.as_deref(),
        opts,
        exe,
    ));
    let said = run_tool_said(cmd, &cfg.clang)?;
    Ok(linker_said("msvc form", &said))
}

/// Whether a macOS link adds `-fuse-ld=lld` (ADR-262, 23-distribution.md
/// §5.7): always off a Mac, where only lld (`ld64.lld`) links Mach-O; on a
/// Mac only for the clang of the installed layout
/// ([`Config::clang_in_layout`]), next to which the archive ships
/// `ld64.lld`. A clang of a Mac from `CIRKA_CLANG` or `PATH` (Xcode's,
/// Homebrew's) keeps the system linker: it may have no lld beside it.
pub fn macos_uses_lld(host_is_mac: bool, clang_in_layout: bool) -> bool {
    !host_is_mac || clang_in_layout
}

/// Whether a link off macOS adds `-fuse-ld=lld`: only with the installed
/// layout's clang ([`Config::clang_in_layout`]), which ships `ld.lld` next to
/// itself and is checked to have it ([`crate::layout::check_target_parts`]).
/// A machine without binutils has no system `ld` (23-distribution.md §8.1,
/// FEAT-0347). A clang from `CIRKA_CLANG` or `PATH` keeps the line it always
/// had, whatever it finds for a linker. macOS has [`macos_uses_lld`]. The
/// executable ([`unix_link_args`]), the `cdylib` (`cdylib_link_args`) and the
/// relocatable link of a `staticlib` (`relocatable_link_args`) follow it.
pub fn links_with_layout_lld(clang_in_layout: bool, target: &str) -> bool {
    clang_in_layout
        && !cirka_codegen_llvm::target::lookup(target)
            .is_ok_and(|t| t.os == cirka_codegen_llvm::target::Os::MacOs)
}

/// The arguments that make `clang` link a macOS program against the SDK
/// `sdk` (23-distribution.md §5.9, ADR-262): `-isysroot <sdk>` (the Open SDK
/// of the layout or the user's `SDKROOT`, [`Config::macos_sdk`]) and, when
/// `use_lld` ([`macos_uses_lld`]), `-fuse-ld=lld`, which finds `ld64.lld`
/// next to clang or in `PATH`. Nothing without an SDK: the link of a Mac
/// without `SDKROOT` is what it always was.
pub fn macos_sdk_args(use_lld: bool, sdk: Option<&Path>) -> Vec<std::ffi::OsString> {
    let Some(sdk) = sdk else {
        return Vec::new();
    };
    let mut args: Vec<std::ffi::OsString> = Vec::new();
    if use_lld {
        args.push("-fuse-ld=lld".into());
    }
    args.push("-isysroot".into());
    args.push(sdk.into());
    args
}

/// The arguments of `clang` that link the IR file `ll` with the runtime
/// `rt` into the executable `exe` of a Linux or macOS target (everything but
/// Windows, [`windows_link_args`]). libm comes before the runtime: the
/// archive also holds the weak math functions of Rust's compiler-builtins
/// (`cbrt`, `fma`, `floor`, ...), which would otherwise be taken for the
/// program's calls instead of the C library's (BUG-0028). ld64 (macOS) has
/// `-dead_strip` for GNU ld's `--gc-sections`, and takes `-lm` and
/// `-lpthread` as libSystem (ADR-262). The line starts its target part with
/// `--no-default-config` ([`clang_target_args`]).
///
/// `clang_in_layout` ([`Config::clang_in_layout`]): with the installed
/// layout's clang a Linux link adds `-fuse-ld=lld`
/// ([`links_with_layout_lld`]). macOS is [`macos_uses_lld`]'s, added by
/// [`cfg_link_args`].
pub fn unix_link_args(
    clang: &str,
    clang_in_layout: bool,
    target: &str,
    ll: &Path,
    rt: &Path,
    opts: &NativeOptions,
    exe: &Path,
) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = llvm_opt_args(opts.opt_level)
        .into_iter()
        .chain(clang_target_args(clang, target))
        .map(Into::into)
        .collect();
    if links_with_layout_lld(clang_in_layout, target) {
        args.push("-fuse-ld=lld".into());
    }
    if opts.runtime == RuntimeKind::Tsan {
        // Runs the instrumentation pass on the `sanitize_thread` functions
        // and links the ThreadSanitizer runtime.
        args.push("-fsanitize=thread".into());
    }
    let macos = cirka_codegen_llvm::target::lookup(target)
        .is_ok_and(|t| t.os == cirka_codegen_llvm::target::Os::MacOs);
    let gc = if macos {
        "-Wl,-dead_strip"
    } else {
        "-Wl,--gc-sections"
    };
    args.push(ll.into());
    args.push("-lm".into());
    args.push(rt.into());
    args.extend(opts.link_args.iter().map(std::ffi::OsString::from));
    args.extend(["-lm", "-lpthread", gc, "-o"].map(std::ffi::OsString::from));
    args.push(exe.into());
    args
}

/// [`unix_link_args`] for the target of `cfg`, with the SDK of a macOS
/// target ([`macos_sdk_args`], `cfg.macos_sdk`) before the IR file. The rule
/// (ADR-262, 23-distribution.md §5.7): a macOS target names the SDK when
/// there is one, on any host, with `-fuse-ld=lld` off a Mac and, on a Mac,
/// only for the layout's clang ([`macos_uses_lld`]); the compiler of a Mac
/// without `SDKROOT` and without a bundled SDK links as before; other
/// targets never name one.
pub fn cfg_link_args(
    cfg: &Config,
    ll: &Path,
    rt: &Path,
    opts: &NativeOptions,
    exe: &Path,
) -> Vec<std::ffi::OsString> {
    let mut args = unix_link_args(
        &cfg.clang,
        cfg.clang_in_layout,
        &cfg.target,
        ll,
        rt,
        opts,
        exe,
    );
    let macos = cirka_codegen_llvm::target::lookup(&cfg.target)
        .is_ok_and(|t| t.os == cirka_codegen_llvm::target::Os::MacOs);
    if let Some(sdk) = cfg.macos_sdk.as_deref().filter(|_| macos) {
        let at = args
            .iter()
            .position(|a| a.as_os_str() == ll.as_os_str())
            .unwrap_or(args.len());
        let host_is_mac = cirka_codegen_llvm::target::host_target()
            .is_some_and(|h| h.os == cirka_codegen_llvm::target::Os::MacOs);
        let use_lld = macos_uses_lld(host_is_mac, cfg.clang_in_layout);
        let sdk_args = macos_sdk_args(use_lld, Some(sdk));
        for (i, a) in sdk_args.into_iter().enumerate() {
            args.insert(at + i, a);
        }
    }
    args
}

/// Compiles LLVM IR text into an executable. The Ok value holds what the
/// Windows link's tool said while it succeeded, one warning per line
/// ([`linker_said`], BUG-0352); nothing for Linux and macOS.
pub fn link_ir(
    cfg: &Config,
    ir: &str,
    work: &Path,
    exe: &Path,
    opts: &NativeOptions,
) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    let ll = work.join("out.ll");
    std::fs::write(&ll, ir).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
    check_clang_version(&cfg.clang)?;
    let rt = find_runtime(cfg, opts.runtime)?;
    if is_windows(&cfg.target) {
        // With `CIRKA_WINDOWS_SDK_DIR` the msvc form of the user's own
        // SDK (ADR-283); without it the mingw form (ADR-426).
        if cfg.windows_sdk_dir.is_none() {
            return link_mingw(cfg, &ll, work, &rt, opts, exe);
        }
        return link_msvc(cfg, &ll, &rt, opts, exe);
    }
    let out = Command::new(&cfg.clang)
        .args(cfg_link_args(cfg, &ll, &rt, opts, exe))
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed:\n{}",
            cfg.clang,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(Vec::new())
}

/// Verifies, generates code for and links a MIR program.
pub fn build_mir(
    cfg: &Config,
    m: &Module,
    work: &Path,
    exe: &Path,
    opts: &NativeOptions,
) -> Result<String, String> {
    let errs = cirka_mir::verify::verify_module(m);
    if !errs.is_empty() {
        return Err(format!(
            "internal compiler error: MIR verification failed\n{}",
            cirka_mir::verify::render_errors(&errs)
        ));
    }
    let ir = cirka_codegen_llvm::emit(m, opts.codegen_options());
    let mut opts = opts.clone();
    opts.link_args.extend(lib_args(&m.libs));
    link_ir(cfg, &ir, work, exe, &opts)?;
    Ok(ir)
}

/// The linker arguments of the C libraries of a program (`-l<lib>`).
pub fn lib_args(libs: &[String]) -> Vec<String> {
    libs.iter().map(|l| format!("-l{l}")).collect()
}

/// Runs `opt -passes=verify` on IR text (tests).
pub fn verify_ir(cfg: &Config, ir_path: &Path) -> Result<(), String> {
    let out = Command::new(&cfg.opt)
        .args(["-passes=verify", "-disable-output"])
        .arg(ir_path)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.opt))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

/// What `build` makes (`--emit=`, ADR-236): an executable, the LLVM IR,
/// or a library: an object (`obj`), an archive with the runtime
/// (`staticlib`) or a shared object (`cdylib`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Emit {
    #[default]
    Exe,
    Llvm,
    Obj,
    Staticlib,
    Cdylib,
}

impl Emit {
    pub const ALL: [Emit; 5] = [
        Emit::Exe,
        Emit::Llvm,
        Emit::Obj,
        Emit::Staticlib,
        Emit::Cdylib,
    ];

    /// The value of `--emit=`.
    pub fn name(self) -> &'static str {
        match self {
            Emit::Exe => "exe",
            Emit::Llvm => "llvm",
            Emit::Obj => "obj",
            Emit::Staticlib => "staticlib",
            Emit::Cdylib => "cdylib",
        }
    }

    pub fn from_name(s: &str) -> Option<Emit> {
        Emit::ALL.into_iter().find(|e| e.name() == s)
    }

    /// A library: compiled in library mode, with the library flavour of
    /// the runtime (ADR-236).
    pub fn is_library(self) -> bool {
        matches!(self, Emit::Obj | Emit::Staticlib | Emit::Cdylib)
    }

    /// The output of `build` without `-o`, in the working directory:
    /// `<stem>`, `<stem>.ll`, `<stem>.o`, `lib<stem>.a`, `lib<stem>.so`.
    pub fn default_output(self, stem: &str) -> PathBuf {
        PathBuf::from(match self {
            Emit::Exe => stem.to_string(),
            Emit::Llvm => format!("{stem}.ll"),
            Emit::Obj => format!("{stem}.o"),
            Emit::Staticlib => format!("lib{stem}.a"),
            Emit::Cdylib => format!("lib{stem}.so"),
        })
    }
}

/// The C API of a library's runtime (`include/cirka_lib.h`, ADR-238): the
/// only dynamic symbols of a `cdylib` (ADR-236).
pub const LIBRARY_API: [&str; 2] = ["cirka_rt_init", "cirka_rt_shutdown"];

/// The `RUSTFLAGS` of the library flavours of the runtime (ADR-236):
/// position-independent code for shared objects, without `main`, with the
/// C API of init and shutdown and the thread block read through the
/// generated module (`--cfg cirka_lib`, ADR-237).
const PIC_RUSTFLAGS: &str = "-C relocation-model=pic --cfg cirka_lib";

impl RuntimeKind {
    /// Where `scripts/build-runtime.sh` puts the library flavour of this
    /// runtime, and its subdirectory of `CIRKA_RUNTIME_DIR` (ADR-236). The
    /// ThreadSanitizer runtime has none.
    pub(crate) fn pic_dirs(self) -> Option<(&'static str, &'static str)> {
        match self {
            RuntimeKind::Release => Some(("target/rt-pic", "pic")),
            RuntimeKind::Debug => Some(("target/rt-pic-debug", "pic-debug")),
            RuntimeKind::Tsan => None,
        }
    }
}

/// Locates the library flavour of the runtime `kind` (ADR-236), as
/// [`find_runtime`] does the executable's: `$CIRKA_RUNTIME_DIR/pic` and
/// `pic-debug`, else the installed layout's (`lib/cirka/rt/<triple>/pic`),
/// else `target/rt-pic/release` and `target/rt-pic-debug/release` from the
/// executable or the source tree.
pub fn find_pic_runtime(cfg: &Config, kind: RuntimeKind) -> Result<PathBuf, String> {
    find_pic_runtime_in(cfg, kind, Layout::current().as_ref())
}

/// [`find_pic_runtime`] with the installed layout `layout` (testable).
pub fn find_pic_runtime_in(
    cfg: &Config,
    kind: RuntimeKind,
    layout: Option<&Layout>,
) -> Result<PathBuf, String> {
    let (target, sub) = kind
        .pic_dirs()
        .ok_or("libraries have no ThreadSanitizer runtime (`--runtime=tsan`)")?;
    if let Some(dir) = &cfg.runtime_dir {
        let p = dir.join(sub).join("libcirka_rt.a");
        return if p.exists() {
            Ok(p)
        } else {
            Err(format!("runtime library not found: {}", p.display()))
        };
    }
    if let Some(dir) = installed_runtime_dir(cfg, layout) {
        let p = dir.join(sub).join("libcirka_rt.a");
        if p.exists() {
            return Ok(p);
        }
    }
    let rel = format!("{target}/release/libcirka_rt.a");
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        roots.extend(exe.ancestors().map(Path::to_path_buf));
    }
    roots.push(workspace_root());
    roots
        .into_iter()
        .map(|r| r.join(&rel))
        .find(|p| p.exists())
        .ok_or_else(|| {
            format!(
                "runtime library `{rel}` not found; run scripts/build-runtime.sh or set CIRKA_RUNTIME_DIR"
            )
        })
}

/// Builds the release and debug library flavours of the runtime if they
/// are missing (tests; the CI script builds them up front).
pub fn ensure_pic_runtime_built() -> Result<(), String> {
    static ONCE: std::sync::Mutex<Option<Result<(), String>>> = std::sync::Mutex::new(None);
    let mut g = ONCE.lock().unwrap();
    if let Some(r) = &*g {
        return r.clone();
    }
    let r = build_pic_runtime(RuntimeKind::Release)
        .and_then(|()| build_pic_runtime(RuntimeKind::Debug));
    *g = Some(r.clone());
    r
}

/// Builds one library flavour of the runtime as `scripts/build-runtime.sh`
/// does (the same flags).
fn build_pic_runtime(kind: RuntimeKind) -> Result<(), String> {
    let (target, _) = kind
        .pic_dirs()
        .ok_or("libraries have no ThreadSanitizer runtime")?;
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(workspace_root())
        .args([
            "build",
            "-q",
            "-p",
            "cirka-runtime",
            "--release",
            "--target-dir",
            target,
        ])
        .env("RUSTFLAGS", PIC_RUSTFLAGS);
    if kind == RuntimeKind::Debug {
        cmd.args(["--features", "debug-rt"]);
    }
    match cmd.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "building the runtime failed:\n{}",
            String::from_utf8_lossy(&o.stderr)
        )),
        Err(e) => Err(format!("cannot run cargo: {e}")),
    }
}

/// The arguments of `clang` that compile a library's module: those of an
/// executable (`link_ir`), and position-independent code (`-fPIC`).
fn library_clang_args(cfg: &Config, opts: &NativeOptions) -> Vec<String> {
    let mut args = llvm_opt_args(opts.opt_level);
    args.extend(clang_target_args(&cfg.clang, &cfg.target));
    args.push("-fPIC".to_string());
    args
}

/// The version script of a `cdylib` (ADR-236): only the runtime's C API and
/// the exported functions (`exports`, their C symbols, ADR-249) are
/// dynamic. The runtime's other symbols and the module's are local, so
/// two Cirka libraries in one process do not clash.
pub fn version_script(exports: &[String]) -> String {
    let mut s = String::from("{\n  global:\n");
    for f in LIBRARY_API
        .iter()
        .copied()
        .chain(exports.iter().map(String::as_str))
    {
        s.push_str(&format!("    {f};\n"));
    }
    s.push_str("  local:\n    *;\n};\n");
    s
}

/// Runs a tool and reports its standard error when it fails.
fn run_tool(cmd: Command, tool: &str) -> Result<(), String> {
    run_tool_said(cmd, tool).map(|_| ())
}

/// [`run_tool`] that also returns the standard error of a run that
/// succeeded, for the links that show it (BUG-0352).
fn run_tool_said(mut cmd: Command, tool: &str) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {tool}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tool} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Runs a tool and returns its standard output; reports its standard error
/// when it fails.
fn tool_stdout(mut cmd: Command, tool: &str) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {tool}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tool} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The names that stay global in a `staticlib` (ADR-289), one per line: the
/// runtime's C API and the C symbols of the exported functions. It is the
/// file of `llvm-objcopy --keep-global-symbols`: the same names as the
/// global symbols of a `cdylib`'s version script ([`version_script`]).
pub fn kept_global_symbols(exports: &[String]) -> String {
    LIBRARY_API
        .iter()
        .copied()
        .chain(exports.iter().map(String::as_str))
        .map(|f| format!("{f}\n"))
        .collect()
}

/// The C library's math functions (C11 §7.12, and the C23 functions that
/// compiler-builtins defines and glibc has), without the `f`, `l` and
/// `f128` suffixes: the names whose weak compiler-builtins definitions the
/// C library must win (BUG-0154).
const C_MATH_FUNCTIONS: &[&str] = &[
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "cbrt",
    "ceil",
    "copysign",
    "cos",
    "cosh",
    "erf",
    "erfc",
    "exp",
    "exp10",
    "exp2",
    "expm1",
    "fabs",
    "fdim",
    "floor",
    "fma",
    "fmax",
    "fmaximum",
    "fmaximum_num",
    "fmin",
    "fminimum",
    "fminimum_num",
    "fmod",
    "frexp",
    "hypot",
    "ilogb",
    "ldexp",
    "lgamma",
    "llrint",
    "llround",
    "log",
    "log10",
    "log1p",
    "log2",
    "logb",
    "lrint",
    "lround",
    "modf",
    "nan",
    "nearbyint",
    "nextafter",
    "nexttoward",
    "pow",
    "remainder",
    "remquo",
    "rint",
    "round",
    "roundeven",
    "scalbln",
    "scalbn",
    "sin",
    "sinh",
    "sqrt",
    "tan",
    "tanh",
    "tgamma",
    "trunc",
];

/// Whether `name` is one of [`C_MATH_FUNCTIONS`], also with the `f`, `l` or
/// `f128` suffix (`floorf`, `ceill`, `fmaf128`). Not with `f16`: glibc has
/// no `_Float16` functions, so a reference to one must stay inside the
/// archive.
fn is_c_math_function(name: &str) -> bool {
    C_MATH_FUNCTIONS.contains(&name)
        || ["f128", "f", "l"].iter().any(|s| {
            name.strip_suffix(s)
                .is_some_and(|base| C_MATH_FUNCTIONS.contains(&base))
        })
}

/// The weak global definitions of the runtime's archive that the C library
/// must win (BUG-0154), from the output of `nm --defined-only
/// --extern-only` on it: those of the C math functions
/// ([`is_c_math_function`]: `floor`, `fma`, `fmodf` ...) that
/// compiler-builtins defines as weak symbols, sorted, once each. libm
/// defines every one of them, so a call that stays undefined in the
/// object is always resolved by the host's `-lm`. Other weak names stay:
/// compiler-builtins' `__udivti3` (libgcc may lack some), and its `f16`
/// functions, which no C library has.
pub fn weak_symbols_to_localize(nm_output: &str) -> Vec<String> {
    let mut names: Vec<String> = nm_output
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            // `<value> <type> <name>`; `W` and `V` are weak definitions.
            (w.len() == 3 && matches!(w[1], "W" | "V") && is_c_math_function(w[2]))
                .then(|| w[2].to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The arguments of `$CIRKA_OBJCOPY` that rewrite the archive `input` into
/// `output` with the names in `list` local (`--localize-symbols`).
fn localize_args(list: &Path, input: &Path, output: &Path) -> Vec<String> {
    vec![
        format!("--localize-symbols={}", list.display()),
        input.display().to_string(),
        output.display().to_string(),
    ]
}

/// The arguments of `clang` that make one relocatable object of the
/// module's object and the runtime's archive (`ld -r`, ADR-289):
///
/// - `-nostdlib`: neither start files nor libraries; the host's link
///   brings libc, libm and pthread;
/// - `--force-group-allocation`: no section groups (COMDAT) remain, so the
///   host's linker cannot merge a group of ours with one of its own (the
///   `DW.ref.rust_eh_personality` of a Rust host) and leave our references
///   in a discarded section. GNU ld (2.31 and later) and lld take it;
/// - `--undefined=<api>`: the C API is taken from the archive although the
///   module does not call it. It comes before the inputs, where GNU ld
///   needs it;
/// - `-fuse-ld=lld` with the installed layout's clang on Linux
///   ([`links_with_layout_lld`]): a machine without binutils has no `ld`.
///
/// Only the archive members that the module and the API need are taken;
/// references to the C library stay undefined.
fn relocatable_link_args(cfg: &Config, module: &Path, runtime: &Path, out: &Path) -> Vec<String> {
    let mut args = clang_target_args(&cfg.clang, &cfg.target);
    if links_with_layout_lld(cfg.clang_in_layout, &cfg.target) {
        args.push("-fuse-ld=lld".to_string());
    }
    args.extend(["-nostdlib", "-r", "-Wl,--force-group-allocation"].map(String::from));
    args.extend(LIBRARY_API.iter().map(|f| format!("-Wl,--undefined={f}")));
    args.push(module.display().to_string());
    args.push(runtime.display().to_string());
    args.push("-o".to_string());
    args.push(out.display().to_string());
    args
}

/// The arguments of `$CIRKA_OBJCOPY` that make every global definition of
/// the object `input` local except the names in `keep`
/// (`--keep-global-symbols`), into `output`. Undefined symbols stay global.
/// The `.llvm_addrsig` section is removed: after `ld -r` its symbol indices
/// are not the object's, and a stale one would let the host's linker fold
/// functions whose address is taken.
fn keep_global_args(keep: &Path, input: &Path, output: &Path) -> Vec<String> {
    vec![
        format!("--keep-global-symbols={}", keep.display()),
        "--remove-section=.llvm_addrsig".to_string(),
        input.display().to_string(),
        output.display().to_string(),
    ]
}

/// Makes the archive `out` of a `staticlib` (ADR-289): one object whose
/// only global definitions are the C API and the exports. Every step names
/// itself in its error.
///
/// 1. The weak definitions of the runtime's archive whose names the C
///    library must win (`floor`, `fma`, ...: BUG-0154) become local in a
///    copy of it, so that the module's and the runtime's calls stay
///    undefined, and the host's `-lm` resolves them.
/// 2. `clang -r` links the module's object and the copy into one object.
/// 3. `llvm-objcopy --keep-global-symbols` makes everything else local: the
///    runtime's `rust_begin_unwind` and `rust_eh_personality` no longer
///    clash with the ones of a Rust host (BUG-0195).
/// 4. The object, named `<stem>.o`, is the only member of a new archive.
fn link_staticlib(
    cfg: &Config,
    module: &Path,
    runtime: &Path,
    work: &Path,
    out: &Path,
    stem: &str,
    exports: &[String],
) -> Result<(), String> {
    fn step<T>(n: u8, what: &str, r: Result<T, String>) -> Result<T, String> {
        r.map_err(|e| format!("staticlib, step {n} ({what}): {e}"))
    }
    let write = |p: &Path, text: &str| {
        std::fs::write(p, text).map_err(|e| format!("cannot write {}: {e}", p.display()))
    };
    // 1. The C library's weak math functions, local in a copy.
    let mut nm = Command::new(&cfg.nm);
    nm.args(["--defined-only", "--extern-only"]).arg(runtime);
    let listing = step(1, "listing the weak symbols", tool_stdout(nm, &cfg.nm))?;
    let weak = weak_symbols_to_localize(&listing);
    let runtime_copy = if weak.is_empty() {
        runtime.to_path_buf()
    } else {
        let list = work.join(format!("{stem}.weak.txt"));
        step(
            1,
            "writing the list of weak symbols",
            write(&list, &weak.join("\n")),
        )?;
        let copy = work.join(format!("{stem}.runtime-local.a"));
        let mut cmd = Command::new(&cfg.objcopy);
        cmd.args(localize_args(&list, runtime, &copy));
        step(
            1,
            "localizing the weak symbols",
            run_tool(cmd, &cfg.objcopy),
        )?;
        copy
    };
    // 2. One relocatable object.
    let combined = work.join(format!("{stem}.combined.o"));
    let mut cmd = Command::new(&cfg.clang);
    cmd.args(relocatable_link_args(cfg, module, &runtime_copy, &combined));
    step(2, "clang -r", run_tool(cmd, &cfg.clang))?;
    // 3. Only the C API and the exports stay global.
    let keep = work.join(format!("{stem}.keep.txt"));
    step(
        3,
        "writing the kept symbols",
        write(&keep, &kept_global_symbols(exports)),
    )?;
    // Its own directory: the member is named `<stem>.o`, and the files
    // of two outputs in one build directory do not meet.
    let final_dir = work.join(format!("{stem}.final"));
    std::fs::create_dir_all(&final_dir)
        .map_err(|e| format!("cannot create {}: {e}", final_dir.display()))?;
    // The member's name: that of the archive.
    let member = final_dir.join(format!("{stem}.o"));
    let mut cmd = Command::new(&cfg.objcopy);
    cmd.args(keep_global_args(&keep, &combined, &member));
    step(
        3,
        "llvm-objcopy --keep-global-symbols",
        run_tool(cmd, &cfg.objcopy),
    )?;
    // 4. A new archive with the one object.
    let _ = std::fs::remove_file(out);
    let mut cmd = Command::new(&cfg.ar);
    cmd.arg("qs").arg(out).arg(&member);
    step(4, "writing the archive", run_tool(cmd, &cfg.ar))
}

/// Compiles the LLVM IR text of a module made in library mode (ADR-236)
/// into `out`:
///
/// - `obj`: the module's object (`clang -c -fPIC`), which the user links
///   with the library flavour of the runtime (and, as for `staticlib`, the
///   program's C libraries: `pipeline::host_link_note`);
/// - `staticlib`: one archive with one object, made of the module and the
///   runtime (`ld -r`), whose only global definitions are [`LIBRARY_API`]
///   and the C symbols of the exported functions, `exports` (ADR-289), so
///   that `cc main.c lib<stem>.a -lm -lpthread` links, and so does a Rust
///   program (the runtime's own symbols are local: BUG-0195, BUG-0154);
/// - `cdylib`: a shared object with the runtime, whose only dynamic
///   symbols are [`LIBRARY_API`] and the C symbols of the exported
///   functions, `exports` (a version script), named by its file name
///   (`-soname`).
pub fn link_library(
    cfg: &Config,
    ir: &str,
    work: &Path,
    out: &Path,
    emit: Emit,
    opts: &NativeOptions,
    exports: &[String],
) -> Result<(), String> {
    std::fs::create_dir_all(work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    let ll = work.join("out.ll");
    std::fs::write(&ll, ir).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
    check_clang_version(&cfg.clang)?;
    let compile = |obj: &Path| {
        let mut cmd = Command::new(&cfg.clang);
        cmd.args(library_clang_args(cfg, opts))
            .arg("-c")
            .arg(&ll)
            .arg("-o")
            .arg(obj);
        run_tool(cmd, &cfg.clang)
    };
    match emit {
        Emit::Obj => compile(out),
        Emit::Staticlib => {
            let rt = find_pic_runtime(cfg, opts.runtime)?;
            let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
            let module = work.join(format!("{stem}.module.o"));
            compile(&module)?;
            link_staticlib(cfg, &module, &rt, work, out, stem, exports)
        }
        Emit::Cdylib => {
            let rt = find_pic_runtime(cfg, opts.runtime)?;
            let map = work.join("exports.map");
            std::fs::write(&map, version_script(exports))
                .map_err(|e| format!("cannot write {}: {e}", map.display()))?;
            let mut cmd = Command::new(&cfg.clang);
            cmd.args(cdylib_link_args(cfg, opts, &ll, &rt, work, exports, out));
            run_tool(cmd, &cfg.clang)
        }
        Emit::Exe | Emit::Llvm => Err(format!(
            "internal compiler error: `--emit={}` is not a library",
            emit.name()
        )),
    }
}

/// The arguments of the clang that links a `cdylib` ([`link_library`]): libm
/// before the runtime `rt`, as for an executable (BUG-0028); the C API kept
/// although the module does not call it; the version script
/// `<work>/exports.map` (which [`link_library`] writes) and the file name of
/// `out` as `-soname`. With the installed layout's clang on Linux,
/// `-fuse-ld=lld` ([`links_with_layout_lld`]).
fn cdylib_link_args(
    cfg: &Config,
    opts: &NativeOptions,
    ll: &Path,
    rt: &Path,
    work: &Path,
    exports: &[String],
    out: &Path,
) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let map = work.join("exports.map");
    let soname = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut args: Vec<OsString> = library_clang_args(cfg, opts)
        .into_iter()
        .map(OsString::from)
        .collect();
    if links_with_layout_lld(cfg.clang_in_layout, &cfg.target) {
        args.push(OsString::from("-fuse-ld=lld"));
    }
    args.push(OsString::from("-shared"));
    args.push(OsString::from(ll));
    args.push(OsString::from("-lm"));
    args.push(OsString::from(rt));
    args.extend(opts.link_args.iter().map(OsString::from));
    args.extend(["-lm", "-lpthread", "-Wl,--gc-sections"].map(OsString::from));
    args.push(OsString::from(format!(
        "-Wl,--version-script={}",
        map.display()
    )));
    args.extend(
        LIBRARY_API
            .iter()
            .map(|f| OsString::from(format!("-Wl,--undefined={f}"))),
    );
    args.extend(
        exports
            .iter()
            .map(|f| OsString::from(format!("-Wl,--undefined={f}"))),
    );
    args.push(OsString::from(format!("-Wl,-soname,{soname}")));
    args.push(OsString::from("-o"));
    args.push(OsString::from(out));
    args
}

#[cfg(test)]
mod tests {
    use super::{
        Emit, HOST_RUSTFLAGS, MINGW_CONFIG_ARGS, MINGW_SHIM, NO_DEFAULT_CONFIG, NativeOptions,
        PIC_RUSTFLAGS, PLAIN_RUSTFLAGS, RUNTIME_RUSTFLAGS, RuntimeKind, TSAN_RUSTFLAGS,
        apple_clang_args, cdylib_link_args, check_clang_version, check_llvm_version,
        clang_major_version, clang_target_args, find_runtime, is_apple_clang_version,
        is_c_math_function, is_windows, keep_global_args, kept_global_symbols, library_clang_args,
        link_mingw, link_msvc, linker_said, links_with_layout_lld, llvm_opt_args, llvm_opt_level,
        localize_args, mingw_link_commands, mingw_sysroot, pseudo_reloc_help,
        relocatable_link_args, unix_link_args, version_script, weak_symbols_to_localize,
        windows_ffi_args, windows_lib_dirs, windows_link_args, windows_runtime_path,
        workspace_root,
    };
    use std::path::{Path, PathBuf};

    /// The Windows link (ADR-283): clang with lld-link, the static CRT
    /// before the runtime, the system libraries of sys/windows.rs, the
    /// SDK's directories, a console program, `/opt:ref`, no other CRT.
    /// The paths are Unix paths: the link is made on Linux.
    #[cfg(unix)]
    #[test]
    fn windows_link_command_line() {
        let opts = NativeOptions {
            link_args: vec![
                "-lm".to_string(),
                "-lz".to_string(),
                "-L/opt/z/lib".to_string(),
                "-lpthread".to_string(),
            ],
            ..NativeOptions::default()
        };
        let none = "/nonexistent/cirka-test-clang";
        let args = windows_link_args(
            none,
            Path::new("/b/out.ll"),
            Path::new("/rt/x86_64-pc-windows-msvc/cirka_rt.lib"),
            Some(Path::new("/xwin")),
            &opts,
            Path::new("/o/fib.exe"),
        );
        let want: Vec<String> = [
            "-O3",
            "-mllvm",
            "-force-ordered-reductions",
            "--no-default-config",
            "--target=x86_64-pc-windows-msvc",
            "-Wno-override-module",
            "-fuse-ld=lld",
            "/b/out.ll",
            "-llibucrt",
            "-llibvcruntime",
            "-llibcmt",
            "/rt/x86_64-pc-windows-msvc/cirka_rt.lib",
            "-lkernel32",
            "-lbcrypt",
            "-lz",
            "-L/opt/z/lib",
            "-Xlinker",
            "/libpath:/xwin/crt/lib/x86_64",
            "-Xlinker",
            "/libpath:/xwin/sdk/lib/um/x86_64",
            "-Xlinker",
            "/libpath:/xwin/sdk/lib/ucrt/x86_64",
            "-Xlinker",
            "/subsystem:console",
            "-Xlinker",
            "/opt:ref",
            "-Xlinker",
            "/nodefaultlib:msvcrt.lib",
            "-Xlinker",
            "/nodefaultlib:msvcrtd.lib",
            "-Xlinker",
            "/nodefaultlib:vcruntime.lib",
            "-Xlinker",
            "/nodefaultlib:vcruntimed.lib",
            "-Xlinker",
            "/nodefaultlib:ucrt.lib",
            "-Xlinker",
            "/nodefaultlib:ucrtd.lib",
            "-Xlinker",
            "/nodefaultlib:libcmtd.lib",
            "-Xlinker",
            "/nodefaultlib:libvcruntimed.lib",
            "-Xlinker",
            "/nodefaultlib:libucrtd.lib",
            "-o",
            "/o/fib.exe",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(args, want);
        // No Linux flag reaches lld-link.
        for linux in ["-lm", "-lpthread", "-Wl,--gc-sections", "-Wl,-dead_strip"] {
            assert!(!args.iter().any(|a| a == linux), "{linux}");
        }
        // Without the SDK, clang's own search (a Windows machine with
        // Visual Studio): no `/libpath:`.
        let opts = NativeOptions {
            opt_level: 0,
            ..NativeOptions::default()
        };
        let args = windows_link_args(
            none,
            Path::new("out.ll"),
            Path::new("cirka_rt.lib"),
            None,
            &opts,
            Path::new("a.exe"),
        );
        assert_eq!(args[0], "-O0");
        assert!(!args.iter().any(|a| a.starts_with("/libpath:")), "{args:?}");
        assert_eq!(args[args.len() - 2..], ["-o", "a.exe"]);
    }

    /// The mingw form of the Windows link (ADR-426, 23 §4.3): three runs of
    /// clang. The object is the msvc form's (`-O<n>`, the msvc triple); the
    /// shim is assembled for the mingw triple; the link names the sysroot,
    /// puts `-lmingwex -lucrt` before the runtime (BUG-0028) and the shim
    /// after the system libraries, and has none of the msvc form's
    /// arguments. Every run starts with `--no-default-config`.
    #[cfg(unix)]
    #[test]
    fn windows_mingw_command_lines() {
        let opts = NativeOptions {
            link_args: vec![
                "-lm".to_string(),
                "-lz".to_string(),
                "-L/opt/z/lib".to_string(),
                "-lpthread".to_string(),
            ],
            ..NativeOptions::default()
        };
        let none = "/nonexistent/cirka-test-clang";
        let cmds = mingw_link_commands(
            none,
            Path::new("/b/out.ll"),
            Path::new("/b"),
            Path::new("/rt/x86_64-pc-windows-msvc/cirka_rt.lib"),
            Path::new("/i/lib/cirka/sysroot/x86_64-w64-mingw32"),
            &opts,
            Path::new("/o/fib.exe"),
        );
        let strs = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        // 1. The object: what the msvc form's code generation makes.
        assert_eq!(
            cmds.compile,
            strs(&[
                "-O3",
                "-mllvm",
                "-force-ordered-reductions",
                "--no-default-config",
                "--target=x86_64-pc-windows-msvc",
                "-Wno-override-module",
                "-c",
                "/b/out.ll",
                "-o",
                "/b/out.obj",
            ])
        );
        // The same arguments as the msvc form's, up to the file arguments.
        let msvc = windows_link_args(
            none,
            Path::new("/b/out.ll"),
            Path::new("/rt/x86_64-pc-windows-msvc/cirka_rt.lib"),
            Some(Path::new("/xwin")),
            &opts,
            Path::new("/o/fib.exe"),
        );
        assert_eq!(cmds.compile[..6], msvc[..6]);
        // 2. The shim, assembled for the mingw triple.
        assert_eq!(
            cmds.shim,
            strs(&[
                "--no-default-config",
                "--target=x86_64-w64-mingw32",
                "-c",
                "/b/shim.s",
                "-o",
                "/b/shim.o",
            ])
        );
        // 3. The link.
        assert_eq!(
            cmds.link,
            strs(&[
                "--no-default-config",
                "--target=x86_64-w64-mingw32",
                "-rtlib=compiler-rt",
                "-unwindlib=libunwind",
                "-stdlib=libc++",
                "-fuse-ld=lld",
                "--sysroot=/i/lib/cirka/sysroot/x86_64-w64-mingw32",
                "/b/out.obj",
                "-lmingwex",
                "-lucrt",
                "/rt/x86_64-pc-windows-msvc/cirka_rt.lib",
                "-lkernel32",
                "-lbcrypt",
                "-Wl,--disable-runtime-pseudo-reloc",
                "-lz",
                "-L/opt/z/lib",
                "/b/shim.o",
                "-Wl,--gc-sections",
                "-Wl,--subsystem,console",
                "-o",
                "/o/fib.exe",
            ])
        );
        // The C library before the runtime; the shim after the system
        // libraries (BUG-0028).
        let at = |a: &str| cmds.link.iter().position(|x| x == a).unwrap();
        assert!(at("-lmingwex") < at("-lucrt"));
        assert!(at("-lucrt") < at("/rt/x86_64-pc-windows-msvc/cirka_rt.lib"));
        assert!(at("-lbcrypt") < at("/b/shim.o"));
        // lld refuses pseudo relocations, before the FFI arguments (BUG-0352).
        assert!(at("-lbcrypt") < at("-Wl,--disable-runtime-pseudo-reloc"));
        assert!(at("-Wl,--disable-runtime-pseudo-reloc") < at("-lz"));
        // Nothing of the msvc form's link, and no Linux flag.
        for a in cmds.link.iter() {
            for refused in ["/libpath:", "/nodefaultlib:", "/subsystem:", "/opt:"] {
                assert!(!a.starts_with(refused), "{a}");
            }
            for refused in [
                "-llibcmt",
                "-llibucrt",
                "-llibvcruntime",
                "-Xlinker",
                "-lm",
                "-lpthread",
            ] {
                assert_ne!(a, refused);
            }
        }
        // The optimization level is the object's only: -O0 and -O2.
        let opts = NativeOptions {
            opt_level: 0,
            ..NativeOptions::default()
        };
        let cmds = mingw_link_commands(
            none,
            Path::new("out.ll"),
            Path::new("w"),
            Path::new("cirka_rt.lib"),
            Path::new("sys"),
            &opts,
            Path::new("a.exe"),
        );
        assert_eq!(cmds.compile[0], "-O0");
        assert_eq!(cmds.compile[cmds.compile.len() - 2..], ["-o", "w/out.obj"]);
        assert_eq!(cmds.link[cmds.link.len() - 2..], ["-o", "a.exe"]);
        assert!(!cmds.link.iter().any(|a| a.starts_with("-O")));
        for (name, c) in [
            ("compile", &cmds.compile),
            ("shim", &cmds.shim),
            ("link", &cmds.link),
        ] {
            assert!(c.contains(&NO_DEFAULT_CONFIG.to_string()), "{name}");
        }
    }

    /// What a Windows link's tool said becomes warnings: one per non-empty
    /// line, trimmed, each naming the run (BUG-0352).
    #[test]
    fn the_linker_said_becomes_one_warning_per_line() {
        assert_eq!(
            linker_said(
                "mingw form, run 3 of 3, linking",
                "ld.lld: warning: too narrow\r\n\n   \n  >>> referenced by a.o  \n"
            ),
            [
                "the Windows link (mingw form, run 3 of 3, linking) said: ld.lld: warning: too narrow",
                "the Windows link (mingw form, run 3 of 3, linking) said: >>> referenced by a.o",
            ]
        );
        assert!(linker_said("msvc form", "").is_empty());
        assert!(linker_said("msvc form", "\n \t\n").is_empty());
    }

    /// The mingw form returns what each of its three runs said while it
    /// succeeded, as warnings that name the run (a fake clang that prints two
    /// lines, one of them indented, and a blank one to standard error and
    /// exits 0); a failing run is the error, as before.
    #[cfg(unix)]
    #[test]
    fn the_mingw_link_returns_what_its_runs_said() {
        let (dir, clang) = stand_in_clang(
            "mingw-said",
            "echo run >> \"$0.count\"\n\
             n=$(wc -l < \"$0.count\" | tr -d ' ')\n\
             echo \"lld: warning: fake $n\" >&2\n\
             echo >&2\n\
             echo \"  second line $n  \" >&2\n",
        );
        let cfg = crate::Config {
            clang: clang.to_str().unwrap().to_string(),
            mingw_sysroot: Some(PathBuf::from("/nonexistent/sysroot")),
            ..crate::Config::default()
        };
        let said = link_mingw(
            &cfg,
            Path::new("/nonexistent/out.ll"),
            &dir,
            Path::new("/nonexistent/cirka_rt.lib"),
            &NativeOptions::default(),
            Path::new("/nonexistent/a.exe"),
        )
        .unwrap();
        // The counter of the fake is the number of the run: the write of
        // shim.s is no run of clang.
        let mut want = Vec::new();
        for (n, what) in [
            (1, "compiling the program"),
            (2, "assembling the shim"),
            (3, "linking"),
        ] {
            let said = format!("the Windows link (mingw form, run {n} of 3, {what}) said: ");
            want.push(format!("{said}lld: warning: fake {n}"));
            want.push(format!("{said}second line {n}"));
        }
        assert_eq!(said, want);
        let _ = std::fs::remove_dir_all(&dir);

        // A run that fails is an error that names it; what the earlier runs
        // said is not returned.
        let (dir, clang) = stand_in_clang("mingw-failed", "echo 'lld: error: boom' >&2\nexit 1\n");
        let cfg = crate::Config {
            clang: clang.to_str().unwrap().to_string(),
            ..cfg
        };
        let e = link_mingw(
            &cfg,
            Path::new("/nonexistent/out.ll"),
            &dir,
            Path::new("/nonexistent/cirka_rt.lib"),
            &NativeOptions::default(),
            Path::new("/nonexistent/a.exe"),
        )
        .unwrap_err();
        assert!(
            e.starts_with(
                "the mingw form of the Windows link, run 1 of 3 (compiling the program): "
            ),
            "{e}"
        );
        assert!(e.contains("lld: error: boom"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The msvc form's one run does the same: its standard error of a
    /// successful link is returned as warnings, and a failure is the error.
    #[cfg(unix)]
    #[test]
    fn the_msvc_link_returns_what_it_said() {
        let (dir, clang) = stand_in_clang(
            "msvc-said",
            "echo 'lld-link: warning: LNK4217: fake' >&2\necho >&2\necho 'second' >&2\n",
        );
        let cfg = crate::Config {
            clang: clang.to_str().unwrap().to_string(),
            windows_sdk_dir: Some(PathBuf::from("/nonexistent/xwin")),
            ..crate::Config::default()
        };
        let link = |cfg: &crate::Config| {
            link_msvc(
                cfg,
                Path::new("/nonexistent/out.ll"),
                Path::new("/nonexistent/cirka_rt.lib"),
                &NativeOptions::default(),
                Path::new("/nonexistent/a.exe"),
            )
        };
        assert_eq!(
            link(&cfg).unwrap(),
            [
                "the Windows link (msvc form) said: lld-link: warning: LNK4217: fake",
                "the Windows link (msvc form) said: second",
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, clang) =
            stand_in_clang("msvc-failed", "echo 'lld-link: error: boom' >&2\nexit 1\n");
        let cfg = crate::Config {
            clang: clang.to_str().unwrap().to_string(),
            ..cfg
        };
        let e = link(&cfg).unwrap_err();
        assert!(
            e.contains("failed:") && e.contains("lld-link: error: boom"),
            "{e}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A user's `-Wl,--enable-runtime-pseudo-reloc` among the FFI arguments
    /// reaches the link unchanged and comes after the flag that refuses
    /// pseudo relocations, so it wins (lld takes the last of the pair,
    /// BUG-0352).
    #[test]
    fn a_user_can_allow_pseudo_relocations() {
        let opts = NativeOptions {
            link_args: vec![
                "-Wl,/w/c.o".to_string(),
                "-Wl,--enable-runtime-pseudo-reloc".to_string(),
            ],
            ..NativeOptions::default()
        };
        assert_eq!(
            windows_ffi_args(&opts.link_args),
            ["-Wl,/w/c.o", "-Wl,--enable-runtime-pseudo-reloc"]
        );
        let cmds = mingw_link_commands(
            "/nonexistent/cirka-test-clang",
            Path::new("/b/out.ll"),
            Path::new("/b"),
            Path::new("/rt/cirka_rt.lib"),
            Path::new("/i/sysroot"),
            &opts,
            Path::new("/o/a.exe"),
        );
        let at = |a: &str| cmds.link.iter().position(|x| x == a).unwrap();
        let refuse = "-Wl,--disable-runtime-pseudo-reloc";
        assert_eq!(cmds.link.iter().filter(|a| *a == refuse).count(), 1);
        assert!(at(refuse) < at("-Wl,/w/c.o"));
        assert!(at(refuse) < at("-Wl,--enable-runtime-pseudo-reloc"));
        // The last of the pair wins: the user's is the later one.
        let last = cmds
            .link
            .iter()
            .rposition(|a| a.ends_with("-runtime-pseudo-reloc"))
            .unwrap();
        assert_eq!(cmds.link[last], "-Wl,--enable-runtime-pseudo-reloc");
    }

    /// The help line follows the error of a link that lld refuses for a
    /// pseudo relocation, and no other error (BUG-0352).
    #[test]
    fn the_pseudo_relocation_error_has_a_help_line() {
        let lld = "ld.lld: error: automatic dllimport of lgamma in c.o requires pseudo relocations";
        let help = pseudo_reloc_help(lld).unwrap();
        assert!(help.starts_with("help: "), "{help}");
        assert!(!help.contains('\n'), "{help}");
        for want in [
            "`lgamma` and `lgammaf`",
            "without `__declspec(dllimport)`",
            "declare it with `__declspec(dllimport)`",
            "link a definition of it",
            "`-Wl,--enable-runtime-pseudo-reloc`",
        ] {
            assert!(help.contains(want), "{want}");
        }
        for other in [
            "ld.lld: error: undefined symbol: foo",
            "ld.lld: warning: runtime pseudo relocation in c.o against symbol lgamma is too narrow",
            "",
        ] {
            assert_eq!(pseudo_reloc_help(other), None, "{other}");
        }
    }

    /// The error of the mingw link that has lld's text carries the help
    /// line; another failure does not (a fake clang).
    #[cfg(unix)]
    #[test]
    fn the_mingw_link_error_adds_the_help_line() {
        let mut cases = Vec::new();
        for (name, text, help) in [
            (
                "mingw-pseudo",
                "ld.lld: error: automatic dllimport of lgamma in c.o requires pseudo relocations",
                true,
            ),
            ("mingw-plain", "ld.lld: error: undefined symbol: foo", false),
        ] {
            let (dir, clang) = stand_in_clang(name, &format!("echo '{text}' >&2\nexit 1\n"));
            let cfg = crate::Config {
                clang: clang.to_str().unwrap().to_string(),
                mingw_sysroot: Some(PathBuf::from("/nonexistent/sysroot")),
                ..crate::Config::default()
            };
            let e = link_mingw(
                &cfg,
                Path::new("/nonexistent/out.ll"),
                &dir,
                Path::new("/nonexistent/cirka_rt.lib"),
                &NativeOptions::default(),
                Path::new("/nonexistent/a.exe"),
            )
            .unwrap_err();
            cases.push((e, help));
            let _ = std::fs::remove_dir_all(&dir);
        }
        for (e, help) in cases {
            assert!(e.contains(" of 3 (compiling the program): "), "{e}");
            assert_eq!(e.contains("\nhelp: a C library calls"), help, "{e}");
        }
    }

    /// The shim of the mingw form holds the two weak symbols that only
    /// Microsoft's CRT defines (`__chkstk`, which jumps to mingw's
    /// `___chkstk_ms`, and `_fltused`), and nothing else.
    #[test]
    fn the_mingw_shim_has_the_two_weak_symbols() {
        assert_eq!(
            MINGW_SHIM,
            "\t.text\n\t.weak\t__chkstk\n__chkstk:\n\tjmp\t___chkstk_ms\n\
             \t.data\n\t.weak\t_fltused\n_fltused:\n\t.long\t0x9875\n"
        );
        for want in [
            ".weak\t__chkstk",
            ".weak\t_fltused",
            "jmp\t___chkstk_ms",
            "0x9875",
        ] {
            assert!(MINGW_SHIM.contains(want), "{want}");
        }
        // Two labels, both weak: no strong definition.
        let labels = MINGW_SHIM.lines().filter(|l| l.ends_with(':')).count();
        let weak = MINGW_SHIM
            .lines()
            .filter(|l| l.trim_start().starts_with(".weak"))
            .count();
        assert_eq!((labels, weak), (2, 2));
    }

    /// The sysroot of the mingw form is the installation's; without it the
    /// error names the part and the msvc form that does not need it.
    #[test]
    fn the_mingw_sysroot_is_the_installations() {
        let with = crate::Config {
            mingw_sysroot: Some(PathBuf::from("/i/lib/cirka/sysroot/x86_64-w64-mingw32")),
            ..crate::Config::default()
        };
        assert_eq!(
            mingw_sysroot(&with),
            Ok(Path::new("/i/lib/cirka/sysroot/x86_64-w64-mingw32"))
        );
        let e = mingw_sysroot(&crate::Config::default()).unwrap_err();
        assert!(e.contains("lib/cirka/sysroot/x86_64-w64-mingw32"), "{e}");
        assert!(e.contains("CIRKA_WINDOWS_SDK_DIR"), "{e}");
        assert!(e.contains("msvc form"), "{e}");
    }

    /// The FFI arguments for Windows: as given, less Linux's C library.
    #[test]
    fn windows_ffi_arguments() {
        let given: Vec<String> = [
            "-lm",
            "-lc",
            "-ldl",
            "-lpthread",
            "-lfoo",
            "-L/x",
            "-Wl,/stack:4194304",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            windows_ffi_args(&given),
            ["-lfoo", "-L/x", "-Wl,/stack:4194304"]
        );
    }

    /// xwin's directories: `x86_64`, or `x64` when only that exists.
    #[test]
    fn windows_sdk_directories() {
        let dirs = windows_lib_dirs(Path::new("/nonexistent/xwin"));
        assert_eq!(
            dirs,
            [
                PathBuf::from("/nonexistent/xwin/crt/lib/x86_64"),
                PathBuf::from("/nonexistent/xwin/sdk/lib/um/x86_64"),
                PathBuf::from("/nonexistent/xwin/sdk/lib/ucrt/x86_64"),
            ]
        );
        let root = std::env::temp_dir().join(format!("cirka-xwin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("crt/lib/x64")).unwrap();
        let dirs = windows_lib_dirs(&root);
        assert_eq!(dirs[0], root.join("crt/lib/x64"));
        assert_eq!(dirs[2], root.join("sdk/lib/ucrt/x64"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The runtime of Windows is in `CIRKA_RUNTIME_DIR/<triple>/` (the
    /// layout of `build-cross.sh --runtime`); TSan is a diagnostic, and
    /// without the directory the error says what to set. The host's
    /// lookup does not change.
    #[test]
    fn windows_runtime_paths() {
        let dir = Path::new("/rt");
        assert_eq!(
            windows_runtime_path(Some(dir), RuntimeKind::Release),
            Ok(PathBuf::from("/rt/x86_64-pc-windows-msvc/cirka_rt.lib"))
        );
        assert_eq!(
            windows_runtime_path(Some(dir), RuntimeKind::Debug),
            Ok(PathBuf::from(
                "/rt/x86_64-pc-windows-msvc/debug/cirka_rt.lib"
            ))
        );
        let e = windows_runtime_path(Some(dir), RuntimeKind::Tsan).unwrap_err();
        assert!(e.contains("`--runtime=tsan` is not available"), "{e}");
        let e = windows_runtime_path(None, RuntimeKind::Release).unwrap_err();
        assert!(e.contains("CIRKA_RUNTIME_DIR"), "{e}");
        assert!(e.contains("build-cross.sh windows --runtime"), "{e}");
        assert!(is_windows("x86_64-pc-windows-msvc"));
        for t in [
            "x86_64-unknown-linux-gnu",
            "x86_64-linux-gnu",
            "aarch64-apple-darwin",
            "bogus",
        ] {
            assert!(!is_windows(t), "{t}");
        }
        let cfg = |target: &str| crate::Config {
            target: target.to_string(),
            runtime_dir: Some(PathBuf::from("/nonexistent/cirka-rt")),
            ..crate::Config::default()
        };
        let rt = PathBuf::from("/nonexistent/cirka-rt");
        let e = find_runtime(&cfg("x86_64-pc-windows-msvc"), RuntimeKind::Debug).unwrap_err();
        let want = rt
            .join("x86_64-pc-windows-msvc")
            .join("debug")
            .join("cirka_rt.lib");
        assert_eq!(e, format!("runtime library not found: {}", want.display()));
        let e = find_runtime(&cfg("x86_64-unknown-linux-gnu"), RuntimeKind::Debug).unwrap_err();
        let want = rt.join("debug").join("libcirka_rt.a");
        assert_eq!(e, format!("runtime library not found: {}", want.display()));
    }

    /// The driver builds the runtime with the flags of
    /// scripts/build-runtime.sh: otherwise each would rebuild the runtime
    /// the other built, with other code (FEAT-1026).
    #[test]
    fn runtime_flags_are_those_of_the_build_script() {
        let script =
            std::fs::read_to_string(workspace_root().join("scripts/build-runtime.sh")).unwrap();
        assert!(
            script.contains(&format!("pie=\"{RUNTIME_RUSTFLAGS}\"")),
            "{script}"
        );
        assert!(
            script.contains(&format!("RUSTFLAGS=\"$pie {TSAN_RUSTFLAGS}\"")),
            "{script}"
        );
        assert_eq!(script.matches("RUSTFLAGS=\"$pie").count(), 3, "{script}");
        // The library flavours, release and debug (ADR-236).
        assert!(
            script.contains(&format!("pic=\"{PIC_RUSTFLAGS}\"")),
            "{script}"
        );
        assert_eq!(script.matches("RUSTFLAGS=\"$pic\"").count(), 2, "{script}");
        assert!(script.contains("--target-dir target/rt-pic\n"), "{script}");
        assert!(
            script.contains("--features debug-rt --target-dir target/rt-pic-debug\n"),
            "{script}"
        );
        // Off Linux, natively and with `--target` (ADR-262, ADR-268).
        assert!(
            script.contains(&format!("plain=\"{PLAIN_RUSTFLAGS}\"")),
            "{script}"
        );
        assert_eq!(
            script.matches("RUSTFLAGS=\"$plain\"").count(),
            4,
            "{script}"
        );
        let host = if cfg!(target_os = "linux") {
            RUNTIME_RUSTFLAGS
        } else {
            PLAIN_RUSTFLAGS
        };
        assert_eq!(HOST_RUSTFLAGS, host);
    }

    /// The outputs of `--emit=` and their names without `-o` (ADR-236).
    #[test]
    fn emit_kinds_and_default_outputs() {
        for e in Emit::ALL {
            assert_eq!(Emit::from_name(e.name()), Some(e));
        }
        assert_eq!(Emit::from_name("dylib"), None);
        let names: Vec<String> = Emit::ALL
            .iter()
            .map(|e| e.default_output("foo").display().to_string())
            .collect();
        assert_eq!(names, ["foo", "foo.ll", "foo.o", "libfoo.a", "libfoo.so"]);
        let libs: Vec<bool> = Emit::ALL.iter().map(|e| e.is_library()).collect();
        assert_eq!(libs, [false, false, true, true, true]);
    }

    /// A `cdylib` exports the runtime's C API only (ADR-236), and the
    /// exported functions (ADR-249).
    #[test]
    fn cdylib_exports_only_the_runtime_api() {
        assert_eq!(
            version_script(&[]),
            "{\n  global:\n    cirka_rt_init;\n    cirka_rt_shutdown;\n  local:\n    *;\n};\n"
        );
        assert_eq!(
            version_script(&["add".to_string(), "demo_scale".to_string()]),
            "{\n  global:\n    cirka_rt_init;\n    cirka_rt_shutdown;\n    add;\n    demo_scale;\n  local:\n    *;\n};\n"
        );
    }

    /// A `staticlib` is one object made with `ld -r` and `llvm-objcopy`
    /// (ADR-289): the arguments of the three tools, and what stays global.
    #[test]
    fn staticlib_is_one_object_with_the_api_global() {
        let cfg = crate::Config {
            clang: "clang".into(),
            target: "x86_64-unknown-linux-gnu".into(),
            ..crate::Config::default()
        };
        // The weak C math functions are local in a copy of the archive;
        // other weak names (compiler-builtins' `__udivti3`, its `f16`
        // functions, which no C library has, a weak name of the runtime)
        // stay, and so do strong definitions.
        let nm = "libcirka_rt.a:\nfloor.o:\n0000000000000000 W floor\n\
                  0000000000000010 W fma\n0000000000000020 V cbrt\n\
                  0000000000000030 W __udivti3\n0000000000000040 T cirka_rt_init\n\
                  0000000000000050 W fma\n                 U sqrt\n\
                  0000000000000060 w weakundef\n0000000000000070 D data\n\
                  0000000000000080 W floorf\n0000000000000090 W fmaf128\n\
                  00000000000000a0 W fmaf16\n00000000000000b0 W cirka_hook\n\
                  00000000000000c0 T ceil\n";
        assert_eq!(
            weak_symbols_to_localize(nm),
            ["cbrt", "floor", "floorf", "fma", "fmaf128"]
        );
        for name in [
            "ceil",
            "ceill",
            "modf",
            "modff",
            "erfl",
            "logl",
            "roundevenf128",
        ] {
            assert!(is_c_math_function(name), "{name}");
        }
        for name in [
            "fmaf16",
            "cirka_hook",
            "__udivti3",
            "f",
            "l",
            "flo",
            "floorx",
        ] {
            assert!(!is_c_math_function(name), "{name}");
        }
        assert_eq!(weak_symbols_to_localize("floor.o:\n"), Vec::<String>::new());
        assert_eq!(
            localize_args(
                Path::new("w/weak.txt"),
                Path::new("rt.a"),
                Path::new("w/rt-local.a")
            ),
            ["--localize-symbols=w/weak.txt", "rt.a", "w/rt-local.a"]
        );
        // One relocatable link: no start files or libraries, no section
        // groups, the API pulled from the archive (before the inputs).
        assert_eq!(
            relocatable_link_args(
                &cfg,
                Path::new("w/demo.module.o"),
                Path::new("w/rt-local.a"),
                Path::new("w/demo.combined.o")
            ),
            [
                "--no-default-config",
                "--target=x86_64-unknown-linux-gnu",
                "-Wno-override-module",
                "-nostdlib",
                "-r",
                "-Wl,--force-group-allocation",
                "-Wl,--undefined=cirka_rt_init",
                "-Wl,--undefined=cirka_rt_shutdown",
                "w/demo.module.o",
                "w/rt-local.a",
                "-o",
                "w/demo.combined.o"
            ]
        );
        // Everything but the API and the exports becomes local.
        assert_eq!(
            kept_global_symbols(&[]),
            "cirka_rt_init\ncirka_rt_shutdown\n"
        );
        assert_eq!(
            kept_global_symbols(&["add".to_string(), "demo_scale".to_string()]),
            "cirka_rt_init\ncirka_rt_shutdown\nadd\ndemo_scale\n"
        );
        assert_eq!(
            keep_global_args(
                Path::new("w/keep.txt"),
                Path::new("w/demo.combined.o"),
                Path::new("w/final/demo.o")
            ),
            [
                "--keep-global-symbols=w/keep.txt",
                "--remove-section=.llvm_addrsig",
                "w/demo.combined.o",
                "w/final/demo.o"
            ]
        );
    }

    #[test]
    fn release_builds_use_llvm_o3() {
        assert_eq!(llvm_opt_level(0), 0);
        assert_eq!(llvm_opt_level(1), 1);
        assert_eq!(llvm_opt_level(2), 3);
        assert_eq!(llvm_opt_level(3), 3);
    }

    #[test]
    fn release_builds_vectorize_ordered_reductions() {
        assert_eq!(llvm_opt_args(0), ["-O0"]);
        assert_eq!(llvm_opt_args(1), ["-O1"]);
        for l in [2, 3] {
            assert_eq!(
                llvm_opt_args(l),
                ["-O3", "-mllvm", "-force-ordered-reductions"]
            );
        }
    }

    /// Apple's clang is told apart from upstream's by its version line
    /// (BUG-0172).
    #[test]
    fn apple_clang_is_known_by_its_version() {
        assert!(is_apple_clang_version(
            "Apple clang version 17.0.0 (clang-1700.0.13.3)\nTarget: arm64-apple-darwin24.6.0\n"
        ));
        for other in [
            "clang version 23.0.0 (https://github.com/llvm/llvm-project)",
            "Ubuntu clang version 18.1.3 (1ubuntu1)",
            "Homebrew clang version 19.1.7",
            "",
        ] {
            assert!(!is_apple_clang_version(other), "{other}");
        }
        assert_eq!(apple_clang_args(true), ["-Xclang", "-fno-split-cold-code"]);
        assert!(apple_clang_args(false).is_empty());
    }

    /// The target arguments of clang: Linux's as before (the name given,
    /// also an alias, and no question to clang); macOS's with the module's
    /// triple and deployment target (ADR-274), and Apple's options only for
    /// Apple's clang, asked once.
    #[test]
    fn clang_target_arguments() {
        let none = "/nonexistent/cirka-test-clang";
        for t in ["x86_64-unknown-linux-gnu", "x86_64-linux-gnu"] {
            assert_eq!(
                clang_target_args(none, t),
                [
                    "--no-default-config".to_string(),
                    format!("--target={t}"),
                    "-Wno-override-module".to_string()
                ]
            );
        }
        assert_eq!(
            clang_target_args(none, "aarch64-apple-darwin"),
            [
                "--no-default-config",
                "--target=arm64-apple-macosx11.0.0",
                "-Wno-override-module"
            ]
        );
        assert_eq!(
            clang_target_args(none, "x86_64-apple-darwin"),
            [
                "--no-default-config",
                "--target=x86_64-apple-macosx11.0.0",
                "-Wno-override-module"
            ]
        );
        assert_eq!(
            clang_target_args(none, "x86_64-pc-windows-msvc"),
            [
                "--no-default-config",
                "--target=x86_64-pc-windows-msvc",
                "-Wno-override-module"
            ]
        );
    }

    /// A fake Apple clang (a [`stand_in_clang`] that prints Apple's version
    /// line and counts its runs): macOS targets get `-fno-split-cold-code`,
    /// and the compiler is asked once in the process; Linux's never asks it.
    #[cfg(unix)]
    #[test]
    fn apple_clang_is_asked_once() {
        // Apple's build number is split so that no line holds four dotted
        // numbers (the scans read those as addresses).
        let (dir, clang) = stand_in_clang(
            "apple-clang",
            concat!(
                "echo run >> \"$0.count\"\n",
                "echo 'Apple clang version 17.0.0 (clang-1700.0.13",
                ".3)'\n"
            ),
        );
        let count = dir.join("clang.count");
        let clang = clang.to_str().unwrap();
        assert_eq!(
            clang_target_args(clang, "x86_64-unknown-linux-gnu"),
            [
                "--no-default-config",
                "--target=x86_64-unknown-linux-gnu",
                "-Wno-override-module"
            ]
        );
        assert!(!count.exists(), "Linux does not ask the compiler");
        for _ in 0..2 {
            assert_eq!(
                clang_target_args(clang, "aarch64-apple-darwin"),
                [
                    "--no-default-config",
                    "--target=arm64-apple-macosx11.0.0",
                    "-Wno-override-module",
                    "-Xclang",
                    "-fno-split-cold-code"
                ]
            );
        }
        assert_eq!(std::fs::read_to_string(&count).unwrap(), "run\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// A stand-in clang: a shell script `body` in a fresh temporary
    /// directory (which the caller removes), and its path. The line after
    /// `#!/bin/sh` answers [`STAND_IN_PROBE`] with exit 0, before the body;
    /// it is a `case`, so any other first argument goes on to the body with
    /// status 0. The script is returned only once it starts
    /// ([`wait_until_startable`], BUG-0354).
    #[cfg(unix)]
    fn stand_in_clang(name: &str, body: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clang = dir.join("clang");
        std::fs::write(
            &clang,
            format!("#!/bin/sh\ncase \"$1\" in {STAND_IN_PROBE}) exit 0 ;; esac\n{body}"),
        )
        .unwrap();
        std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
        wait_until_startable(&clang);
        (dir, clang)
    }

    /// The argument that a stand-in clang answers with exit 0, before its
    /// body.
    #[cfg(unix)]
    const STAND_IN_PROBE: &str = "--stand-in-probe";

    /// Starts the stand-in `clang` with [`STAND_IN_PROBE`] until the start no
    /// longer fails with ETXTBSY (errno 26; BUG-0354). `std::fs::write` holds
    /// the file open for writing for a moment, and a child that another
    /// test's thread forks in that moment keeps a copy of the descriptor
    /// until it execs; while any copy is open, the kernel refuses to start
    /// the file. Only ETXTBSY is retried, for at most 5 seconds, and the body
    /// (which may count its runs) never runs here. Once a start succeeds, no
    /// copy is left and none can come back, so the test's own runs start.
    #[cfg(unix)]
    fn wait_until_startable(clang: &Path) {
        for _ in 0..250 {
            match std::process::Command::new(clang)
                .arg(STAND_IN_PROBE)
                .output()
            {
                Err(e) if e.raw_os_error() == Some(26) => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                _ => return,
            }
        }
        panic!("{}: still busy (ETXTBSY) after 5 seconds", clang.display());
    }

    /// BUG-0354: on Linux a stand-in clang that is still open for writing
    /// does not start (ETXTBSY); the probe waits until the writer is gone
    /// (it does not return before the 200 ms after which the writer is
    /// dropped, and the test's own run comes before the closing thread is
    /// joined), and the body runs only in the test's own run. (A kernel that
    /// starts files open for writing has no such race; then the probe just
    /// returns.)
    #[cfg(target_os = "linux")]
    #[test]
    fn a_stand_in_clang_is_started_only_when_no_writer_is_left() {
        let (dir, clang) = stand_in_clang("probe-busy", "echo run >> \"$0.count\"\n");
        let count = dir.join("clang.count");
        assert!(!count.exists(), "the probe ran the body");
        let writer = std::fs::OpenOptions::new()
            .append(true)
            .open(&clang)
            .unwrap();
        let busy = std::process::Command::new(&clang)
            .arg(STAND_IN_PROBE)
            .output();
        let t0 = std::time::Instant::now();
        let closer = if matches!(&busy, Err(e) if e.raw_os_error() == Some(26)) {
            Some(std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                drop(writer);
            }))
        } else {
            drop(writer);
            None
        };
        wait_until_startable(&clang);
        if closer.is_some() {
            assert!(
                t0.elapsed() >= std::time::Duration::from_millis(200),
                "the probe returned while the writer was still open"
            );
        }
        assert!(!count.exists(), "the probe ran the body");
        let out = std::process::Command::new(&clang).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(std::fs::read_to_string(&count).unwrap(), "run\n");
        if let Some(closer) = closer {
            closer.join().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The major version is read from the version line of clang, also of
    /// a distribution's.
    #[test]
    fn reads_the_major_version_of_clang() {
        for (text, major) in [
            (
                "clang version 23.1.8 (https://github.com/llvm/llvm-project)\n",
                Some(23),
            ),
            (
                "Ubuntu clang version 18.1.3 (1ubuntu1)\nTarget: x86_64\n",
                Some(18),
            ),
            ("clang version 9.0.1\n", Some(9)),
            ("gcc (GCC) 13.2.0\n", None),
            ("", None),
        ] {
            assert_eq!(clang_major_version(text), major, "{text}");
        }
    }

    /// A clang of another major version than the IR's is an error that names
    /// both versions and the clang; it does not panic. The same version, a
    /// clang that does not run, and Apple's clang pass. The clang is asked
    /// once per process.
    #[cfg(unix)]
    #[test]
    fn a_clang_of_another_major_version_is_an_error() {
        let (dir, old) = stand_in_clang(
            "version-old",
            "echo run >> \"$0.count\"\n\
             echo 'clang version 17.1.0 (https://github.com/llvm/llvm-project)'\n",
        );
        let old_s = old.to_str().unwrap();
        for _ in 0..3 {
            let e = check_clang_version(old_s).unwrap_err();
            assert!(e.contains(old_s), "{e}");
            assert!(e.contains("clang 17"), "{e}");
            assert!(e.contains("17.1.0"), "{e}");
            assert!(
                e.contains(&format!(
                    "LLVM IR of this compiler is version {}",
                    cirka_codegen_llvm::CIRKA_LLVM_VERSION
                )),
                "{e}"
            );
        }
        let count = std::fs::read_to_string(dir.join("clang.count")).unwrap();
        assert_eq!(count, "run\n", "`--version` is run once per process");
        // The version asked for decides.
        assert_eq!(check_llvm_version(old_s, 17), Ok(()));
        let e = check_llvm_version(old_s, 23).unwrap_err();
        assert!(e.contains("clang 17") && e.contains("version 23"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);

        let ok = cirka_codegen_llvm::CIRKA_LLVM_VERSION;
        let (dir, same) = stand_in_clang(
            "version-same",
            &format!("echo 'Ubuntu clang version {ok}.1.8 (1)'\n"),
        );
        assert_eq!(check_clang_version(same.to_str().unwrap()), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
        let (dir, apple) = stand_in_clang(
            "version-apple",
            "echo 'Apple clang version 17.0.0 (clang-1700.0.13.3)'\n",
        );
        assert_eq!(check_clang_version(apple.to_str().unwrap()), Ok(()));
        let _ = std::fs::remove_dir_all(&dir);
        // The link reports a clang that does not run, in its own words.
        assert_eq!(
            check_clang_version("/nonexistent/cirka-test-clang-version"),
            Ok(())
        );
    }

    /// No command line of clang that cirka makes lets clang read its
    /// default configuration (llvm-mingw's `<triple>-clang.cfg`), and none
    /// names a configuration file: the Linux and macOS links, Windows',
    /// and the libraries'. The mingw options that the configuration gave
    /// are named for the Windows-gnu link instead.
    #[test]
    fn no_command_line_reads_a_default_configuration() {
        let none = "/nonexistent/cirka-test-clang";
        let opts = NativeOptions {
            link_args: vec!["-lz".to_string()],
            ..NativeOptions::default()
        };
        let strs = |v: &[std::ffi::OsString]| -> Vec<String> {
            v.iter().map(|a| a.to_str().unwrap().to_string()).collect()
        };
        let no_cfg = |args: &[String], what: &str| {
            let Some(at) = args.iter().position(|a| a == NO_DEFAULT_CONFIG) else {
                panic!("{what}: {args:?}");
            };
            let first_input = args
                .iter()
                .position(|a| a.ends_with(".ll") || a.ends_with(".o"));
            assert!(first_input.is_none_or(|i| at < i), "{what}: {args:?}");
            assert!(
                !args.iter().any(|a| a.ends_with(".cfg")
                    || a.starts_with('@')
                    || a.starts_with("--config")),
                "{what}: {args:?}"
            );
        };
        let ll = Path::new("out.ll");
        let rt = Path::new("rt.a");
        let exe = Path::new("a.out");
        // Linux: the whole line, in the order it always had.
        let linux = strs(&unix_link_args(
            none,
            false,
            "x86_64-unknown-linux-gnu",
            ll,
            rt,
            &opts,
            exe,
        ));
        assert_eq!(
            linux,
            [
                "-O3",
                "-mllvm",
                "-force-ordered-reductions",
                "--no-default-config",
                "--target=x86_64-unknown-linux-gnu",
                "-Wno-override-module",
                "out.ll",
                "-lm",
                "rt.a",
                "-lz",
                "-lm",
                "-lpthread",
                "-Wl,--gc-sections",
                "-o",
                "a.out"
            ]
        );
        no_cfg(&linux, "linux");
        for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            let mac = strs(&unix_link_args(none, false, t, ll, rt, &opts, exe));
            no_cfg(&mac, t);
            assert!(mac.iter().any(|a| a == "-Wl,-dead_strip"), "{mac:?}");
            assert!(!mac.iter().any(|a| a == "-Wl,--gc-sections"), "{mac:?}");
        }
        let tsan = NativeOptions {
            runtime: RuntimeKind::Tsan,
            ..NativeOptions::default()
        };
        no_cfg(
            &strs(&unix_link_args(
                none,
                false,
                "x86_64-unknown-linux-gnu",
                ll,
                rt,
                &tsan,
                exe,
            )),
            "tsan",
        );
        let win = windows_link_args(
            none,
            ll,
            Path::new("cirka_rt.lib"),
            None,
            &opts,
            Path::new("a.exe"),
        );
        no_cfg(&win, "windows");
        let cfg = crate::Config {
            clang: none.to_string(),
            target: "x86_64-unknown-linux-gnu".to_string(),
            ..crate::Config::default()
        };
        no_cfg(&library_clang_args(&cfg, &opts), "library");
        no_cfg(
            &relocatable_link_args(&cfg, Path::new("m.o"), Path::new("rt.a"), Path::new("c.o")),
            "relocatable",
        );
        // What llvm-mingw's configuration gave a mingw target.
        assert_eq!(
            MINGW_CONFIG_ARGS,
            [
                "-rtlib=compiler-rt",
                "-unwindlib=libunwind",
                "-stdlib=libc++",
                "-fuse-ld=lld"
            ]
        );
    }

    /// The `cdylib` link and the relocatable link of a `staticlib` follow
    /// the executable's rule (`links_with_layout_lld`): `-fuse-ld=lld` on
    /// Linux with the layout's clang only, and neither changes for a clang
    /// of `CIRKA_CLANG` or `PATH`, or on macOS.
    #[test]
    fn library_links_use_lld_for_the_layouts_clang_only() {
        let linux = "x86_64-unknown-linux-gnu";
        let cfg = |clang_in_layout: bool, target: &str| crate::Config {
            clang: "/nonexistent/cirka-test-clang".to_string(),
            target: target.to_string(),
            clang_in_layout,
            ..crate::Config::default()
        };
        assert!(links_with_layout_lld(true, linux));
        assert!(!links_with_layout_lld(false, linux));
        assert!(!links_with_layout_lld(true, "aarch64-apple-darwin"));
        // The relocatable link: the flag right after the target part.
        let (m, rt, c) = (Path::new("w/m.o"), Path::new("w/rt.a"), Path::new("w/c.o"));
        let old = relocatable_link_args(&cfg(false, linux), m, rt, c);
        assert!(!old.iter().any(|a| a == "-fuse-ld=lld"), "{old:?}");
        let mut want = old.clone();
        let at = want.iter().position(|a| a == "-nostdlib").unwrap();
        want.insert(at, "-fuse-ld=lld".to_string());
        assert_eq!(relocatable_link_args(&cfg(true, linux), m, rt, c), want);
        // The cdylib link, argument for argument.
        let opts = NativeOptions {
            link_args: vec!["-lz".to_string()],
            ..NativeOptions::default()
        };
        let strs = |v: Vec<std::ffi::OsString>| -> Vec<String> {
            v.iter().map(|a| a.to_str().unwrap().to_string()).collect()
        };
        let exports = ["add".to_string()];
        let (ll, work, out) = (
            Path::new("w/out.ll"),
            Path::new("w"),
            Path::new("w/libdemo.so"),
        );
        let line = |clang_in_layout: bool, target: &str| {
            strs(cdylib_link_args(
                &cfg(clang_in_layout, target),
                &opts,
                ll,
                rt,
                work,
                &exports,
                out,
            ))
        };
        let mut old = library_clang_args(&cfg(false, linux), &opts);
        old.extend(
            [
                "-shared",
                "w/out.ll",
                "-lm",
                "w/rt.a",
                "-lz",
                "-lm",
                "-lpthread",
                "-Wl,--gc-sections",
                "-Wl,--version-script=w/exports.map",
                "-Wl,--undefined=cirka_rt_init",
                "-Wl,--undefined=cirka_rt_shutdown",
                "-Wl,--undefined=add",
                "-Wl,-soname,libdemo.so",
                "-o",
                "w/libdemo.so",
            ]
            .map(String::from),
        );
        assert_eq!(line(false, linux), old);
        let mut want = old.clone();
        let at = want.iter().position(|a| a == "-shared").unwrap();
        want.insert(at, "-fuse-ld=lld".to_string());
        assert_eq!(line(true, linux), want);
        // macOS: neither line has the flag, whatever the clang.
        for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            for in_layout in [false, true] {
                let r = relocatable_link_args(&cfg(in_layout, t), m, rt, c);
                assert!(!r.iter().any(|a| a == "-fuse-ld=lld"), "{t}: {r:?}");
                let d = line(in_layout, t);
                assert!(!d.iter().any(|a| a == "-fuse-ld=lld"), "{t}: {d:?}");
            }
        }
    }

    /// The Linux link adds `-fuse-ld=lld` for the layout's clang only
    /// (FEAT-0347 R3, 23 §8.1): a machine without binutils has no system
    /// `ld`, and the layout ships `ld.lld`. A clang from `CIRKA_CLANG` or
    /// `PATH` keeps the line it always had. macOS is `macos_uses_lld`'s and
    /// unchanged: the three clangs give the same line as before for it.
    #[test]
    fn linux_link_uses_lld_for_the_layouts_clang_only() {
        use super::cfg_link_args;
        let opts = NativeOptions {
            link_args: vec!["-lz".to_string()],
            ..NativeOptions::default()
        };
        let strs = |v: Vec<std::ffi::OsString>| -> Vec<String> {
            v.iter().map(|a| a.to_str().unwrap().to_string()).collect()
        };
        let none = "/nonexistent/cirka-test-clang";
        let (ll, rt, exe) = (Path::new("out.ll"), Path::new("rt.a"), Path::new("a.out"));
        let linux = "x86_64-unknown-linux-gnu";
        // The whole line, argument for argument.
        let want = |lld: bool| -> Vec<String> {
            let mut v: Vec<&str> = vec![
                "-O3",
                "-mllvm",
                "-force-ordered-reductions",
                "--no-default-config",
                "--target=x86_64-unknown-linux-gnu",
                "-Wno-override-module",
            ];
            if lld {
                v.push("-fuse-ld=lld");
            }
            v.extend(["out.ll", "-lm", "rt.a", "-lz", "-lm", "-lpthread"]);
            v.extend(["-Wl,--gc-sections", "-o", "a.out"]);
            v.into_iter().map(String::from).collect()
        };
        // The layout's clang.
        assert_eq!(
            strs(unix_link_args(none, true, linux, ll, rt, &opts, exe)),
            want(true)
        );
        // A clang of `CIRKA_CLANG` or `PATH`: the old line.
        assert_eq!(
            strs(unix_link_args(none, false, linux, ll, rt, &opts, exe)),
            want(false)
        );
        // Through the configuration, as the link builds it.
        let line = |clang_in_layout: bool, target: &str| {
            let cfg = crate::Config {
                clang: none.to_string(),
                target: target.to_string(),
                clang_in_layout,
                ..crate::Config::default()
            };
            strs(cfg_link_args(&cfg, ll, rt, &opts, exe))
        };
        assert_eq!(line(true, linux), want(true));
        assert_eq!(line(false, linux), want(false));
        // The ThreadSanitizer runtime keeps both options.
        let tsan = NativeOptions {
            runtime: RuntimeKind::Tsan,
            ..NativeOptions::default()
        };
        let t = strs(unix_link_args(none, true, linux, ll, rt, &tsan, exe));
        assert!(t.iter().any(|a| a == "-fuse-ld=lld"), "{t:?}");
        assert!(t.iter().any(|a| a == "-fsanitize=thread"), "{t:?}");
        // macOS: the layout's clang changes nothing in `unix_link_args`
        // (the SDK and lld are `cfg_link_args`'s, by `macos_uses_lld`), and
        // with an SDK the line does not depend on the source of the clang
        // beyond that rule. No SDK: all three give the old line.
        for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            let old = strs(unix_link_args(none, false, t, ll, rt, &opts, exe));
            assert_eq!(
                strs(unix_link_args(none, true, t, ll, rt, &opts, exe)),
                old,
                "{t}"
            );
            assert!(!old.iter().any(|a| a == "-fuse-ld=lld"), "{t}: {old:?}");
            assert_eq!(line(true, t), old, "{t}");
            assert_eq!(line(false, t), old, "{t}");
            // With an SDK: lld off a Mac for every clang, on a Mac for the
            // layout's only (as before).
            let sdk = Path::new("/sdk/MacOSX11.3.sdk");
            let with_sdk = |clang_in_layout: bool| {
                let cfg = crate::Config {
                    clang: none.to_string(),
                    target: t.to_string(),
                    macos_sdk: Some(sdk.to_path_buf()),
                    clang_in_layout,
                    ..crate::Config::default()
                };
                strs(cfg_link_args(&cfg, ll, rt, &opts, exe))
            };
            let host_is_mac = cirka_codegen_llvm::target::host_target()
                .is_some_and(|h| h.os == cirka_codegen_llvm::target::Os::MacOs);
            let lld = |v: &[String]| v.iter().filter(|a| *a == "-fuse-ld=lld").count();
            assert_eq!(lld(&with_sdk(true)), 1, "{t}");
            assert_eq!(lld(&with_sdk(false)), usize::from(!host_is_mac), "{t}");
        }
    }

    /// A macOS link names its SDK (23 §5.9, ADR-262): `-isysroot <sdk>`
    /// before the IR file, on any host, and `-fuse-ld=lld` off a Mac or, on
    /// a Mac, for the layout's clang only; a clang of a Mac from
    /// `CIRKA_CLANG` or `PATH` keeps the system linker. Without an SDK the
    /// line is the old one, and other targets never name one.
    #[test]
    fn macos_links_name_the_sdk() {
        use super::{cfg_link_args, macos_sdk_args, macos_uses_lld};
        let strs = |v: Vec<std::ffi::OsString>| -> Vec<String> {
            v.iter().map(|a| a.to_str().unwrap().to_string()).collect()
        };
        // (host is a Mac, clang of the layout) -> lld.
        assert!(macos_uses_lld(false, false));
        assert!(macos_uses_lld(false, true));
        assert!(macos_uses_lld(true, true));
        assert!(!macos_uses_lld(true, false));
        let sdk = Path::new("/sdk/MacOSX11.3.sdk");
        assert!(macos_sdk_args(false, None).is_empty());
        assert!(macos_sdk_args(true, None).is_empty());
        assert_eq!(
            strs(macos_sdk_args(true, Some(sdk))),
            ["-fuse-ld=lld", "-isysroot", "/sdk/MacOSX11.3.sdk"]
        );
        assert_eq!(
            strs(macos_sdk_args(false, Some(sdk))),
            ["-isysroot", "/sdk/MacOSX11.3.sdk"]
        );
        // The whole line, with the layout's clang: lld on every host.
        let opts = NativeOptions {
            link_args: vec!["-lz".to_string()],
            ..NativeOptions::default()
        };
        let line_with = |target: &str, sdk: Option<&Path>, clang_in_layout: bool| {
            let cfg = crate::Config {
                clang: "/nonexistent/cirka-test-clang".to_string(),
                target: target.to_string(),
                macos_sdk: sdk.map(Path::to_path_buf),
                clang_in_layout,
                ..crate::Config::default()
            };
            strs(cfg_link_args(
                &cfg,
                Path::new("out.ll"),
                Path::new("rt.a"),
                &opts,
                Path::new("a.out"),
            ))
        };
        let line = |target: &str, sdk: Option<&Path>| line_with(target, sdk, true);
        let host_is_mac = cirka_codegen_llvm::target::host_target()
            .is_some_and(|h| h.os == cirka_codegen_llvm::target::Os::MacOs);
        for (t, llvm) in [
            ("aarch64-apple-darwin", "arm64-apple-macosx11.0.0"),
            ("x86_64-apple-darwin", "x86_64-apple-macosx11.0.0"),
        ] {
            let target = format!("--target={llvm}");
            assert_eq!(
                line(t, Some(sdk)),
                [
                    "-O3",
                    "-mllvm",
                    "-force-ordered-reductions",
                    "--no-default-config",
                    target.as_str(),
                    "-Wno-override-module",
                    "-fuse-ld=lld",
                    "-isysroot",
                    "/sdk/MacOSX11.3.sdk",
                    "out.ll",
                    "-lm",
                    "rt.a",
                    "-lz",
                    "-lm",
                    "-lpthread",
                    "-Wl,-dead_strip",
                    "-o",
                    "a.out"
                ],
                "{t}"
            );
            // A clang from `CIRKA_CLANG` or `PATH`: lld off a Mac only.
            let other = line_with(t, Some(sdk), false);
            assert_eq!(
                other.iter().any(|a| a == "-fuse-ld=lld"),
                !host_is_mac,
                "{t}: {other:?}"
            );
            assert!(other.iter().any(|a| a == "-isysroot"), "{t}: {other:?}");
            // No SDK: the line of a Mac with Xcode, as before.
            let old = line(t, None);
            assert!(!old.iter().any(|a| a == "-isysroot" || a == "-fuse-ld=lld"));
        }
        // Other targets name none, whatever the SDK.
        let linux = line("x86_64-unknown-linux-gnu", Some(sdk));
        assert_eq!(linux, line("x86_64-unknown-linux-gnu", None));
        assert!(!linux.iter().any(|a| a == "-isysroot"), "{linux:?}");
    }
}
