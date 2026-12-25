//! Native code generation: LLVM IR → executable with `clang` and
//! `libcirka_rt.a` (07-backend.md §4).

use crate::Config;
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

/// Locates `libcirka_rt.a` for the requested flavour.
///
/// Order: `$CIRKA_RUNTIME_DIR` (`libcirka_rt.a`, `debug/libcirka_rt.a`),
/// then the workspace build directories produced by
/// `scripts/build-runtime.sh` (`target/rt/release`, `target/rt-debug/release`)
/// found from the executable's location or the source tree.
pub fn find_runtime(cfg: &Config, kind: RuntimeKind) -> Result<PathBuf, String> {
    let (target, sub) = kind.dirs();
    if let Some(dir) = &cfg.runtime_dir {
        let p = dir.join(sub).join("libcirka_rt.a");
        return if p.exists() {
            Ok(p)
        } else {
            Err(format!("runtime library not found: {}", p.display()))
        };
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

/// Whether the C compiler `clang` is Apple's: asked once per compiler
/// and process (`clang --version`). A compiler that does not run is not.
fn is_apple_clang(clang: &str) -> bool {
    static SEEN: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, apple)) = seen.iter().find(|(c, _)| c == clang) {
        return apple;
    }
    let apple = Command::new(clang)
        .arg("--version")
        .output()
        .is_ok_and(|o| is_apple_clang_version(&String::from_utf8_lossy(&o.stdout)));
    seen.push((clang.to_string(), apple));
    apple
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
/// given, so that Linux's command line does not change.
pub fn clang_target_args(clang: &str, target: &str) -> Vec<String> {
    use cirka_codegen_llvm::target::{Os, lookup};
    let mac = lookup(target).ok().filter(|t| t.os == Os::MacOs);
    let mut args = vec![
        format!("--target={}", mac.map_or(target, |t| t.llvm_triple)),
        "-Wno-override-module".to_string(),
    ];
    if mac.is_some() {
        args.extend(apple_clang_args(is_apple_clang(clang)));
    }
    args
}

/// Compiles LLVM IR text into an executable.
pub fn link_ir(
    cfg: &Config,
    ir: &str,
    work: &Path,
    exe: &Path,
    opts: &NativeOptions,
) -> Result<(), String> {
    std::fs::create_dir_all(work).map_err(|e| format!("cannot create {}: {e}", work.display()))?;
    let ll = work.join("out.ll");
    std::fs::write(&ll, ir).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
    let rt = find_runtime(cfg, opts.runtime)?;
    let mut cmd = Command::new(&cfg.clang);
    cmd.args(llvm_opt_args(opts.opt_level))
        .args(clang_target_args(&cfg.clang, &cfg.target));
    if opts.runtime == RuntimeKind::Tsan {
        // Runs the instrumentation pass on the `sanitize_thread` functions
        // and links the ThreadSanitizer runtime.
        cmd.arg("-fsanitize=thread");
    }
    // libm comes before the runtime: the archive also holds the weak math
    // functions of Rust's compiler-builtins (`cbrt`, `fma`, `floor`, ...),
    // which would otherwise be taken for the program's calls instead of the
    // C library's (BUG-0028).
    // ld64 (macOS) has `-dead_strip` for GNU ld's `--gc-sections`, and
    // takes `-lm` and `-lpthread` as libSystem (ADR-262).
    let macos = cirka_codegen_llvm::target::lookup(&cfg.target)
        .is_ok_and(|t| t.os == cirka_codegen_llvm::target::Os::MacOs);
    let gc = if macos {
        "-Wl,-dead_strip"
    } else {
        "-Wl,--gc-sections"
    };
    let out = cmd
        .arg(&ll)
        .arg("-lm")
        .arg(&rt)
        .args(&opts.link_args)
        .args(["-lm", "-lpthread", gc, "-o"])
        .arg(exe)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed:\n{}",
            cfg.clang,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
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
/// `pic-debug`, else `target/rt-pic/release` and
/// `target/rt-pic-debug/release` from the executable or the source tree.
pub fn find_pic_runtime(cfg: &Config, kind: RuntimeKind) -> Result<PathBuf, String> {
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
fn run_tool(mut cmd: Command, tool: &str) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {tool}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{tool} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// Compiles the LLVM IR text of a module made in library mode (ADR-236)
/// into `out`:
///
/// - `obj`: the module's object (`clang -c -fPIC`), which the user links
///   with the library flavour of the runtime (and, as for `staticlib`, the
///   program's C libraries: `pipeline::host_link_note`);
/// - `staticlib`: one archive with the module's object and the runtime's
///   (a copy of the runtime's archive, then `$CIRKA_AR qs`), so that
///   `cc main.c lib<stem>.a -lm -lpthread` links;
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
            // The member's name: that of the archive, which no member of
            // the runtime has.
            let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("out");
            let obj = work.join(format!("{stem}.o"));
            compile(&obj)?;
            // The copy takes the runtime's mode, which may be read-only: a
            // previous output is removed, not overwritten.
            let _ = std::fs::remove_file(out);
            std::fs::copy(&rt, out)
                .map_err(|e| format!("cannot copy {} to {}: {e}", rt.display(), out.display()))?;
            let mut cmd = Command::new(&cfg.ar);
            cmd.arg("qs").arg(out).arg(&obj);
            run_tool(cmd, &cfg.ar)
        }
        Emit::Cdylib => {
            let rt = find_pic_runtime(cfg, opts.runtime)?;
            let map = work.join("exports.map");
            std::fs::write(&map, version_script(exports))
                .map_err(|e| format!("cannot write {}: {e}", map.display()))?;
            let soname = out
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut cmd = Command::new(&cfg.clang);
            // libm before the runtime, as for an executable (BUG-0028). The
            // API is kept although the module does not call it.
            cmd.args(library_clang_args(cfg, opts))
                .arg("-shared")
                .arg(&ll)
                .arg("-lm")
                .arg(&rt)
                .args(&opts.link_args)
                .args(["-lm", "-lpthread", "-Wl,--gc-sections"])
                .arg(format!("-Wl,--version-script={}", map.display()))
                .args(LIBRARY_API.iter().map(|f| format!("-Wl,--undefined={f}")))
                .args(exports.iter().map(|f| format!("-Wl,--undefined={f}")))
                .arg(format!("-Wl,-soname,{soname}"))
                .arg("-o")
                .arg(out);
            run_tool(cmd, &cfg.clang)
        }
        Emit::Exe | Emit::Llvm => Err(format!(
            "internal compiler error: `--emit={}` is not a library",
            emit.name()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Emit, HOST_RUSTFLAGS, PIC_RUSTFLAGS, PLAIN_RUSTFLAGS, RUNTIME_RUSTFLAGS, TSAN_RUSTFLAGS,
        apple_clang_args, clang_target_args, is_apple_clang_version, llvm_opt_args, llvm_opt_level,
        version_script, workspace_root,
    };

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
                [format!("--target={t}"), "-Wno-override-module".to_string()]
            );
        }
        assert_eq!(
            clang_target_args(none, "aarch64-apple-darwin"),
            ["--target=arm64-apple-macosx11.0.0", "-Wno-override-module"]
        );
        assert_eq!(
            clang_target_args(none, "x86_64-apple-darwin"),
            ["--target=x86_64-apple-macosx11.0.0", "-Wno-override-module"]
        );
        assert_eq!(
            clang_target_args(none, "x86_64-pc-windows-msvc"),
            ["--target=x86_64-pc-windows-msvc", "-Wno-override-module"]
        );
    }

    /// A fake Apple clang (a script that prints Apple's version line and
    /// counts its runs): macOS targets get `-fno-split-cold-code`, and the
    /// compiler is asked once in the process; Linux's never asks it.
    #[cfg(unix)]
    #[test]
    fn apple_clang_is_asked_once() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("cirka-apple-clang-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let count = dir.join("count");
        let _ = std::fs::remove_file(&count);
        let clang = dir.join("clang");
        std::fs::write(
            &clang,
            format!(
                "#!/bin/sh\necho run >> '{}'\necho 'Apple clang version 17.0.0 (clang-1700.0.13.3)'\n",
                count.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
        let clang = clang.to_str().unwrap();
        assert_eq!(
            clang_target_args(clang, "x86_64-unknown-linux-gnu"),
            ["--target=x86_64-unknown-linux-gnu", "-Wno-override-module"]
        );
        assert!(!count.exists(), "Linux does not ask the compiler");
        for _ in 0..2 {
            assert_eq!(
                clang_target_args(clang, "aarch64-apple-darwin"),
                [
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
}
