//! Targets other than x86_64-unknown-linux-gnu (FEAT-0053, FEAT-0054,
//! ADR-242, 07-backend.md §6): the data layouts of the target table are
//! clang's, and the LLVM IR of programs for each target compiles to an
//! object file of its format and machine. Nothing is linked or run: the
//! runtime runs on Linux only until it is ported.
//!
//! The CI image's clang must have the X86 and AArch64 back ends: a target
//! it cannot compile for fails these tests, it is never skipped.

use cirka_codegen_llvm::target::{Arch, ObjectFormat, TARGETS, Target, default_target, find};
use cirka_testkit::{Case, Outcome, discover, repo_root, run_suite};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The identity of an object file read from its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Header {
    /// ELF, with its `e_machine`.
    Elf(u16),
    /// 64-bit Mach-O, with its `cputype`.
    MachO(u32),
    /// COFF (also the "bigobj" form), with its `Machine`.
    Coff(u16),
}

/// Reads the header of an object file: ELF (`\x7fELF`, `e_machine` at
/// offset 18), 64-bit Mach-O (`MH_MAGIC_64` 0xfeedfacf, `cputype` at 4),
/// COFF (`Machine` at 0) or bigobj COFF (0x0000, 0xffff, then `Machine`
/// at 6). Little-endian only, as every supported target.
fn object_header(b: &[u8]) -> Result<Header, String> {
    let u16le = |o: usize| b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32le = |o: usize| {
        b.get(o..o + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let short = || format!("object file of {} bytes is too short", b.len());
    if b.starts_with(b"\x7fELF") {
        return u16le(18).map(Header::Elf).ok_or_else(short);
    }
    if u32le(0) == Some(0xfeed_facf) {
        return u32le(4).map(Header::MachO).ok_or_else(short);
    }
    if u16le(0) == Some(0) && u16le(2) == Some(0xffff) {
        return u16le(6).map(Header::Coff).ok_or_else(short);
    }
    match u16le(0) {
        Some(m @ (0x8664 | 0xaa64)) => Ok(Header::Coff(m)),
        _ => Err(format!(
            "not an ELF, Mach-O or COFF object file: {:02x?}",
            &b[..b.len().min(16)]
        )),
    }
}

/// The header an object file of the target `t` has: EM_X86_64 (62) or
/// EM_AARCH64 (183); CPU_TYPE_X86_64 or CPU_TYPE_ARM64; and
/// IMAGE_FILE_MACHINE_AMD64 or IMAGE_FILE_MACHINE_ARM64.
fn expected_header(t: &Target) -> Header {
    match (t.format, t.arch) {
        (ObjectFormat::Elf, Arch::X86_64) => Header::Elf(62),
        (ObjectFormat::Elf, Arch::Aarch64) => Header::Elf(183),
        (ObjectFormat::MachO, Arch::X86_64) => Header::MachO(0x0100_0007),
        (ObjectFormat::MachO, Arch::Aarch64) => Header::MachO(0x0100_000c),
        (ObjectFormat::Coff, Arch::X86_64) => Header::Coff(0x8664),
        (ObjectFormat::Coff, Arch::Aarch64) => Header::Coff(0xaa64),
    }
}

/// The reader on the first bytes of each kind of object file.
#[test]
fn object_headers_are_read() {
    let mut elf = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x01\0".to_vec();
    elf.extend([62, 0]);
    assert_eq!(object_header(&elf), Ok(Header::Elf(62)));
    let macho = [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 0x01];
    assert_eq!(object_header(&macho), Ok(Header::MachO(0x0100_000c)));
    assert_eq!(object_header(&[0x64, 0x86, 3, 0]), Ok(Header::Coff(0x8664)));
    let bigobj = [0, 0, 0xff, 0xff, 2, 0, 0x64, 0x86];
    assert_eq!(object_header(&bigobj), Ok(Header::Coff(0x8664)));
    assert!(object_header(b"\x7fELF").is_err());
    assert!(object_header(b"!<arch>\n").is_err());
    assert!(object_header(&[]).is_err());
    for t in &TARGETS {
        let h = expected_header(t);
        assert_eq!(matches!(h, Header::Coff(_)), t.format == ObjectFormat::Coff);
    }
}

fn config() -> cirka_driver::Config {
    cirka_testkit::init();
    cirka_driver::Config::from_env()
}

/// `clang --target=<triple> -S -emit-llvm -x c /dev/null -o -`: the
/// module clang makes for the target, or why it could not.
fn clang_module(cfg: &cirka_driver::Config, triple: &str) -> Result<String, String> {
    let out = Command::new(&cfg.clang)
        .arg(format!("--target={triple}"))
        .args(["-S", "-emit-llvm", "-x", "c", "/dev/null", "-o", "-"])
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "{} --target={triple} failed (does it have the back end?):\n{}",
            cfg.clang,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The data layout of each target in the table is the one clang gives
/// the target (07-backend.md §6): the table's strings come from LLVM's
/// sources, and an LLVM that changes them fails here.
#[test]
fn data_layouts_are_those_of_clang() {
    let cfg = config();
    let mut wrong = Vec::new();
    for t in &TARGETS {
        let module = clang_module(&cfg, t.triple).unwrap_or_else(|e| panic!("{e}"));
        let layout = module
            .lines()
            .find_map(|l| l.strip_prefix("target datalayout = \""))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap_or_else(|| panic!("{}: no data layout in\n{module}", t.triple));
        if layout != t.data_layout {
            wrong.push(format!(
                "{}: clang {layout:?}, table {:?}",
                t.triple, t.data_layout
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Compiles the LLVM IR `ir` for the target `t` into an object file in
/// `work` (`clang --target=<triple> -Wno-override-module -O1 -c`), whose
/// names end with `variant`, and checks its header.
fn compile_object(
    cfg: &cirka_driver::Config,
    t: &Target,
    ir: &str,
    work: &Path,
    variant: &str,
) -> Result<(), String> {
    let stem = format!("{}{variant}", t.triple.replace('-', "_"));
    let ll = work.join(format!("{stem}.ll"));
    let obj = work.join(t.obj_name(&stem));
    std::fs::write(&ll, ir).map_err(|e| format!("cannot write {}: {e}", ll.display()))?;
    let out = Command::new(&cfg.clang)
        .arg(format!("--target={}", t.llvm_triple))
        .args(["-Wno-override-module", "-O1", "-c"])
        .arg(&ll)
        .arg("-o")
        .arg(&obj)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", cfg.clang))?;
    if !out.status.success() {
        return Err(format!(
            "{} --target={} -c {} failed:\n{}",
            cfg.clang,
            t.triple,
            ll.display(),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let bytes = std::fs::read(&obj).map_err(|e| format!("cannot read {}: {e}", obj.display()))?;
    let got = object_header(&bytes)?;
    if got != expected_header(t) {
        return Err(format!(
            "{}: {got:?}, expected {:?}",
            obj.display(),
            expected_header(t)
        ));
    }
    let _ = std::fs::remove_file(&obj);
    Ok(())
}

/// The targets other than the default.
fn cross_targets() -> Vec<&'static Target> {
    TARGETS.iter().filter(|t| !t.is_default()).collect()
}

/// What the sweep did for one target: the programs compiled to objects,
/// and those rejected with the diagnostic of each.
#[derive(Default)]
struct Tally {
    objects: usize,
    /// Objects of the debug runtime's IR in the unwinding mode.
    debug_objects: usize,
    rejected: Vec<String>,
}

/// The MIR of a test program, as the CLI makes it: `.cirka` and `.hs`
/// through the front ends of `cirka` and `achc` (with the `-- flags:` of
/// the header, and its `-- syntax:`), `.core` as `cirka build` reads it.
fn program_mir(c: &Case) -> Result<cirka_mir::Module, String> {
    let mut opts = cirka_driver::pipeline::Options::new(&c.name);
    opts.skip_llvm = true;
    opts.build_dir = cirka_testkit::work_dir("targets-sweep", &c.name);
    opts.frontend_flags = c.header.flags();
    let render = |sm: &cirka_diagnostics::SourceMap, ds: &[cirka_diagnostics::Diagnostic]| {
        ds.iter()
            .map(|d| cirka_diagnostics::render(d, sm, cirka_diagnostics::Style::Plain))
            .collect::<String>()
    };
    let mut sm = cirka_diagnostics::SourceMap::new();
    let ext = c.path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let (program, user_core) = match ext {
        "core" => {
            let text = std::fs::read_to_string(&c.path).map_err(|e| e.to_string())?;
            let fid = sm.add(c.path.display().to_string(), text.clone());
            let p = cirka_core::parse_program(fid, &text).map_err(|d| render(&sm, &[d]))?;
            (p, true)
        }
        _ => {
            if ext == "cirka" {
                opts.frontend_flags
                    .extend(cirka_integration::syntax_flag(&c.path));
            }
            let out = if ext == "cirka" {
                cirka::frontend(&mut sm, &c.path, &opts)
            } else {
                achc::frontend(&mut sm, &c.path, &opts)
            };
            match out {
                Some(Ok(o)) => (o.program, false),
                Some(Err(ds)) => return Err(render(&sm, &ds)),
                None => return Err(format!("no front end for {}", c.path.display())),
            }
        }
    };
    cirka_driver::pipeline::compile_core(program, &c.name, &opts, user_core)
        .map(|o| o.mir)
        .map_err(|ds| render(&sm, &ds))
}

/// The programs of the sweep: tests/cirkalang/run, tests/achc/run (the
/// main file of a program of several modules) and tests/core/run.
fn sweep_cases() -> Vec<Case> {
    let root = repo_root();
    let mut cases = discover(&root.join("tests/cirkalang/run"), &["cirka"]);
    let achc_run = root.join("tests/achc/run");
    cases.extend(discover(&achc_run, &["hs", "chs"]).into_iter().filter(|c| {
        let main = c
            .path
            .file_name()
            .is_some_and(|n| n == "Main.hs" || n == "Main.chs");
        main || !c
            .path
            .ancestors()
            .skip(1)
            .take_while(|d| *d != achc_run)
            .any(|d| d.join("Main.hs").exists() || d.join("Main.chs").exists())
    }));
    cases.extend(discover(&root.join("tests/core/run"), &["core"]));
    cases
}

/// The run tests of the three front ends compile for every other target:
/// each program's MIR is made once (as `build` makes it), its LLVM IR for
/// each target (`emit_for`, what `--emit=llvm --target=` writes) is
/// compiled to an object file, whose header is checked. A program with a
/// feature the target does not support yet is rejected with a diagnostic
/// and counted. x86_64-apple-darwin, which has the C convention of Linux,
/// rejects nothing. For aarch64-apple-darwin the IR of the debug runtime
/// in the unwinding mode (`--runtime=debug --unwind`) is compiled too.
#[test]
fn run_tests_compile_to_objects_for_each_target() {
    let start = std::time::Instant::now();
    let cfg = config();
    let cases = sweep_cases();
    assert!(cases.len() > 100, "{} programs", cases.len());
    let tallies: Mutex<BTreeMap<&'static str, Tally>> = Mutex::new(BTreeMap::new());
    // The programs the suite runs: all, or those a case filter names.
    let selected = AtomicUsize::new(0);
    run_suite("targets-sweep", &cases, |c| {
        selected.fetch_add(1, Ordering::Relaxed);
        if let Some(why) = cirka_integration::missing_requirement(c) {
            return Outcome::Skip(why);
        }
        let mir = match program_mir(c) {
            Ok(m) => m,
            Err(e) => return Outcome::Fail(e),
        };
        let work = cirka_testkit::work_dir("targets-sweep", &c.name);
        let opts = cirka_driver::native::RuntimeKind::Release.codegen_options();
        let debug = cirka_codegen_llvm::Options {
            unwind: true,
            ..cirka_driver::native::RuntimeKind::Debug.codegen_options()
        };
        for t in cross_targets() {
            match cirka_codegen_llvm::emit_for(&mir, opts, t) {
                Ok(ir) => {
                    if let Err(e) = compile_object(&cfg, t, &ir, &work, "") {
                        return Outcome::Fail(e);
                    }
                    tallies.lock().unwrap().entry(t.triple).or_default().objects += 1;
                    if t.triple != "aarch64-apple-darwin" {
                        continue;
                    }
                    let ir = match cirka_codegen_llvm::emit_for(&mir, debug, t) {
                        Ok(ir) => ir,
                        Err(us) => return Outcome::Fail(format!("{}: {us:?}", t.triple)),
                    };
                    if let Err(e) = compile_object(&cfg, t, &ir, &work, "_debug_unwind") {
                        return Outcome::Fail(e);
                    }
                    tallies
                        .lock()
                        .unwrap()
                        .entry(t.triple)
                        .or_default()
                        .debug_objects += 1;
                }
                Err(us) => {
                    let why: Vec<String> = us.iter().map(|u| u.to_string()).collect();
                    tallies
                        .lock()
                        .unwrap()
                        .entry(t.triple)
                        .or_default()
                        .rejected
                        .push(format!("{}: {}", c.name, why.join("; ")));
                }
            }
        }
        Outcome::Pass
    });
    let tallies = tallies.into_inner().unwrap();
    let empty = Tally::default();
    let mut report = String::new();
    for t in cross_targets() {
        let n = tallies.get(t.triple).unwrap_or(&empty);
        report.push_str(&format!(
            "[targets-sweep] {}: {} objects ({} more of --runtime=debug --unwind), {} rejected\n",
            t.triple,
            n.objects,
            n.debug_objects,
            n.rejected.len()
        ));
        for r in &n.rejected {
            report.push_str(&format!("[targets-sweep]   rejected {r}\n"));
        }
    }
    let selected = selected.into_inner();
    if selected != cases.len() {
        // The share that compiles is a property of all the programs: said,
        // so that a full run without this line shows it was checked.
        report.push_str(&format!(
            "[targets-sweep] share not checked: {selected} of {} programs ran\n",
            cases.len()
        ));
    }
    report.push_str(&format!(
        "[targets-sweep] took {:.1} s\n",
        start.elapsed().as_secs_f64()
    ));
    eprint!("{report}");
    let problems = sweep_problems(&tallies, selected, cases.len());
    assert!(problems.is_empty(), "{}\n{report}", problems.join("\n"));
}

/// What the sweep's tallies must show, given the programs the suite ran
/// (`selected`) out of all of them (`total`). When it ran all, every target
/// has a tally and most programs compile for it (most use no C struct by
/// value, callback or `catch`). A target with the C convention and machine
/// of Linux rejects none. A case filter (`CIRKA_TEST_FILTER`, CI's
/// `ci-cases`) runs the programs whose name has it, maybe none: the share
/// that compiles is a property of all the programs, not checked then
/// (BUG-0332).
fn sweep_problems(tallies: &BTreeMap<&str, Tally>, selected: usize, total: usize) -> Vec<String> {
    let every = selected == total;
    let mut problems = Vec::new();
    for t in cross_targets() {
        let Some(n) = tallies.get(t.triple) else {
            if every {
                problems.push(format!("{}: no program compiled or rejected", t.triple));
            }
            continue;
        };
        if every && n.objects * 2 <= total {
            problems.push(format!(
                "{}: {} of the {total} programs compiled, not most",
                t.triple, n.objects
            ));
        }
        if t.c_abi == default_target().c_abi
            && t.arch == default_target().arch
            && !n.rejected.is_empty()
        {
            problems.push(format!(
                "{}: {} programs rejected, where none may be",
                t.triple,
                n.rejected.len()
            ));
        }
    }
    problems
}

/// The checks of the sweep's tallies (BUG-0332). Under a case filter the
/// share of programs that compile is not checked (CI run 52187189534 ran
/// 18 programs with `ci-cases: dense_` and failed); over all the programs
/// it is. A target with Linux's C convention rejects none either way.
#[test]
fn sweep_checks_the_share_of_compiled_programs_only_over_all_of_them() {
    let linux_like =
        |t: &Target| t.c_abi == default_target().c_abi && t.arch == default_target().arch;
    let tallies = |objects: usize, rejected: usize| -> BTreeMap<&'static str, Tally> {
        cross_targets()
            .into_iter()
            .map(|t| {
                let r = if linux_like(t) { 0 } else { rejected };
                let tally = Tally {
                    objects,
                    debug_objects: 0,
                    rejected: vec!["p: why".to_string(); r],
                };
                (t.triple, tally)
            })
            .collect()
    };
    let targets = cross_targets().len();
    // Run 52187189534's counts: 15 objects and 3 rejected of 18 selected.
    assert_eq!(
        sweep_problems(&tallies(15, 3), 18, 400),
        Vec::<String>::new()
    );
    // The same counts over all the programs: too few compile, on each target.
    assert_eq!(sweep_problems(&tallies(15, 3), 400, 400).len(), targets);
    // A filter that names no program passes; all programs without a tally do not.
    assert_eq!(
        sweep_problems(&BTreeMap::new(), 0, 400),
        Vec::<String>::new()
    );
    assert_eq!(sweep_problems(&BTreeMap::new(), 400, 400).len(), targets);
    // A rejection by the target with Linux's convention, with or without a filter.
    let linux = cross_targets()
        .into_iter()
        .find(|&t| linux_like(t))
        .expect("x86_64-apple-darwin has the C convention of Linux");
    let mut one = tallies(300, 0);
    one.get_mut(linux.triple)
        .unwrap()
        .rejected
        .push("p: why".to_string());
    assert_eq!(sweep_problems(&one, 400, 400).len(), 1);
    assert_eq!(sweep_problems(&one, 10, 400).len(), 1);
    assert_eq!(
        sweep_problems(&tallies(300, 7), 400, 400),
        Vec::<String>::new()
    );
}

/// A scratch directory of the CLI checks.
fn cli_work(case: &str) -> PathBuf {
    cirka_testkit::work_dir("targets-cli", case)
}

/// Runs a CLI in `work`.
fn run_cli(bin: &Path, args: &[&str], work: &Path) -> cirka_testkit::RunOutput {
    let mut cmd = Command::new(bin);
    cmd.args(args).current_dir(work);
    cirka_testkit::run_with_stdin(cmd, None).unwrap()
}

/// `cirka` and `achc` take `--target=<triple>` and `--target <triple>`:
/// `build --emit=llvm` writes the IR of the target, which compiles to an
/// object file of it, and `--emit=obj` writes that object. An executable
/// stops at the link with an error that names the target, a library is
/// refused for it, and a feature the target does not support yet (a C
/// callback on AArch64, C `long` on Windows) is a diagnostic (exit 1),
/// not a crash.
#[test]
fn clis_build_llvm_ir_for_each_target() {
    let cfg = config();
    let (achc, cirka) = cirka_integration::cli_bins();
    let root = repo_root();
    let programs = [
        (cirka, "tests/cirkalang/run/v001/fib.cirka"),
        (cirka, "tests/cirkalang/run/v001/adt.cirka"),
        (achc, "tests/achc/run/h1/fib.hs"),
        (achc, "tests/achc/run/h1/fact.hs"),
        (cirka, "tests/core/run/c_ffi.core"),
    ];
    for (i, t) in cross_targets().into_iter().enumerate() {
        for (bin, src) in programs {
            let path = root.join(src);
            let work = cli_work(&format!("{}-{}", t.triple, src.replace('/', "-")));
            let ll = work.join("out.ll");
            let bd = format!("--build-dir={}", work.display());
            let flag = format!("--target={}", t.triple);
            // Both spellings of the option.
            let target: Vec<&str> = if i % 2 == 0 {
                vec![&flag]
            } else {
                vec!["--target", t.triple]
            };
            // A CirkaLang source in the syntax of its header (the CLI's
            // default is v2).
            let syntax = cirka_integration::syntax_flag(&path);
            let mut args = vec!["build", "--emit=llvm", &bd, "-o", ll.to_str().unwrap()];
            args.extend(target);
            args.extend(syntax.as_deref());
            args.push(path.to_str().unwrap());
            let out = run_cli(bin, &args, &work);
            assert_eq!(out.code, 0, "{src} {}: {}", t.triple, out.stderr);
            let ir = std::fs::read_to_string(&ll).unwrap();
            let head = format!(
                "target datalayout = \"{}\"\ntarget triple = \"{}\"\n",
                t.data_layout, t.llvm_triple
            );
            assert!(ir.contains(&head), "{src} {}:\n{ir}", t.triple);
            compile_object(&cfg, t, &ir, &work, "").unwrap_or_else(|e| panic!("{src}: {e}"));
        }
        // No link for the other targets yet, nor for Windows without its
        // SDK (`windows_executables_link_on_linux` links with it, ADR-283),
        // nor for macOS without one (tests/macos_link.rs links with it,
        // ADR-262).
        let work = cli_work(&format!("{}-link", t.triple));
        let src = root.join("tests/cirkalang/run/v001/fib.cirka");
        let bd = format!("--build-dir={}", work.display());
        let flag = format!("--target={}", t.triple);
        let mut args = vec!["build", &flag, &bd];
        let syntax = cirka_integration::syntax_flag(&src);
        args.extend(syntax.as_deref());
        args.push(src.to_str().unwrap());
        if !cirka_driver::pipeline::linkable(&cfg, t) {
            let out = run_cli(cirka, &args, &work);
            assert_eq!(out.code, 1, "{}", out.stderr);
            // A macOS target without an SDK (`SDKROOT`, the Open SDK of
            // the layout) says so; the other targets are not yet linked.
            let why = if t.os == cirka_codegen_llvm::target::Os::MacOs {
                "without a macOS SDK"
            } else {
                "yet"
            };
            assert!(
                out.stderr
                    .contains(&format!("cannot link for target `{}` {why}", t.triple)),
                "{}",
                out.stderr
            );
            assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
        }
        // `--emit=obj` makes the object of the target without a runtime
        // or a link (ADR-242), named with its suffix without `-o`.
        let mut args = vec!["build", "--emit=obj", &flag, &bd];
        args.extend(syntax.as_deref());
        args.push(src.to_str().unwrap());
        let out = run_cli(cirka, &args, &work);
        assert_eq!(out.code, 0, "{}: {}", t.triple, out.stderr);
        let obj = work.join(t.obj_name("fib"));
        let bytes = std::fs::read(&obj).unwrap_or_else(|e| panic!("{}: {e}", obj.display()));
        assert_eq!(
            object_header(&bytes),
            Ok(expected_header(t)),
            "{}",
            t.triple
        );
        // And at the path of `-o`.
        let named = work.join("named-object.bin");
        let mut args = vec![
            "build",
            "--emit=obj",
            &flag,
            &bd,
            "-o",
            named.to_str().unwrap(),
        ];
        args.extend(syntax.as_deref());
        args.push(src.to_str().unwrap());
        let out = run_cli(cirka, &args, &work);
        assert_eq!(out.code, 0, "{}: {}", t.triple, out.stderr);
        let bytes = std::fs::read(&named).unwrap_or_else(|e| panic!("{}: {e}", named.display()));
        assert_eq!(
            object_header(&bytes),
            Ok(expected_header(t)),
            "{}",
            t.triple
        );
        // The libraries are the default target's only (ADR-236).
        for emit in ["--emit=staticlib", "--emit=cdylib"] {
            let mut args = vec!["build", emit, &flag, &bd];
            args.extend(syntax.as_deref());
            args.push(src.to_str().unwrap());
            let out = run_cli(cirka, &args, &work);
            assert_eq!(out.code, 1, "{emit} {}: {}", t.triple, out.stderr);
            assert!(
                out.stderr.contains(&format!(
                    "makes a library for x86_64-unknown-linux-gnu only, not for target `{}`",
                    t.triple
                )),
                "{}",
                out.stderr
            );
            assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
        }
    }
    // C callbacks on AArch64: a diagnostic naming the target and the
    // extern.
    let work = cli_work("aarch64-callbacks");
    let src = root.join("tests/core/run/c_callbacks.core");
    let bd = format!("--build-dir={}", work.display());
    let out = run_cli(
        cirka,
        &[
            "build",
            "--emit=llvm",
            "--target=aarch64-apple-darwin",
            &bd,
            "-o",
            work.join("out.ll").to_str().unwrap(),
            src.to_str().unwrap(),
        ],
        &work,
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr
            .contains("target `aarch64-apple-darwin`: extern `"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("a C callback"), "{}", out.stderr);
    assert!(
        out.stderr.contains("is not supported yet"),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    // C `long` on Windows (LLP64, BUG-0200): 32 bits there, 64 in `CLong`.
    // `--emit=obj` stops with a diagnostic naming the target and the
    // extern, not an internal error.
    let work = cli_work("windows-c-long");
    let labs = work.join("labs.cirka");
    std::fs::write(
        &labs,
        "module Main;\n\nimport Foreign;\n\nextern \"C\" {\n  fn labs(x : CLong) -> CLong;\n}\n\n\
         fn main() -> IO () { printInt (fromCLong (labs (MkCLong 42))) }\n",
    )
    .unwrap();
    let obj = work.join(find("x86_64-pc-windows-msvc").unwrap().obj_name("labs"));
    let _ = std::fs::remove_file(&obj);
    let bd = format!("--build-dir={}", work.display());
    let out = run_cli(
        cirka,
        &[
            "build",
            "--emit=obj",
            "--target=x86_64-pc-windows-msvc",
            &bd,
            labs.to_str().unwrap(),
        ],
        &work,
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr.contains(
            "target `x86_64-pc-windows-msvc`: extern `labs`: `CLong` (64 bits) for C `long`"
        ),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("(32 bits on this target) is not supported yet"),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    assert!(
        !out.stderr.contains("internal compiler error"),
        "{}",
        out.stderr
    );
    assert!(!obj.exists(), "{}", obj.display());
    // `CLLong` and `CULLong` (FEAT-1049) are 64 bits on Windows too: the
    // same program with `llabs` and `CLLong` makes its object there, and
    // a `CLong` beside them is still refused.
    let work = cli_work("windows-c-llong");
    let llabs = work.join("llabs.cirka");
    let llabs_src = "module Main;\n\nimport Foreign;\n\nextern \"C\" {\n  \
                     fn llabs(x : CLLong) -> CLLong;\n  \
                     fn strtoull(s : Ptr CChar, e : Ptr (Ptr CChar), b : CInt) -> IO CULLong;\n}\n\n\
                     fn main() -> IO () do {\n  printInt (fromCLLong (llabs (MkCLLong (0 - 42))));\n  \
                     u <- withCString \"7\" (\\s => strtoull s nullPtr (MkCInt 10));\n  \
                     printInt (fromCULLong u)\n}\n";
    std::fs::write(&llabs, llabs_src).unwrap();
    let obj = work.join(find("x86_64-pc-windows-msvc").unwrap().obj_name("llabs"));
    let _ = std::fs::remove_file(&obj);
    let bd = format!("--build-dir={}", work.display());
    let args: [&str; 5] = [
        "build",
        "--emit=obj",
        "--target=x86_64-pc-windows-msvc",
        &bd,
        llabs.to_str().unwrap(),
    ];
    let out = run_cli(cirka, &args, &work);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let bytes = std::fs::read(&obj).unwrap_or_else(|e| panic!("{}: {e}", obj.display()));
    assert_eq!(
        object_header(&bytes),
        Ok(Header::Coff(0x8664)),
        "{}",
        obj.display()
    );
    std::fs::write(
        &llabs,
        llabs_src.replace(
            "fn main()",
            "extern \"C\" {\n  fn labs(x : CLong) -> CLong;\n}\n\n\
             fn twice(x : CLong) -> CLong { labs x }\n\nfn main()",
        ),
    )
    .unwrap();
    let _ = std::fs::remove_file(&obj);
    let out = run_cli(cirka, &args, &work);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr.contains(
            "target `x86_64-pc-windows-msvc`: extern `labs`: `CLong` (64 bits) for C `long`"
        ),
        "{}",
        out.stderr
    );
    assert!(!out.stderr.contains("CLLong"), "{}", out.stderr);
    assert!(!out.stderr.contains("panicked"), "{}", out.stderr);
    assert!(!obj.exists(), "{}", obj.display());
    // An unknown triple lists the supported ones (usage error, exit 2).
    let out = run_cli(
        cirka,
        &["build", "--target=sparc-sun-solaris", src.to_str().unwrap()],
        &work,
    );
    assert_eq!(out.code, 2, "{}", out.stderr);
    for t in &TARGETS {
        assert!(out.stderr.contains(t.triple), "{}", out.stderr);
    }
    // The default target links as before, with `--target` too.
    assert!(find("x86_64-unknown-linux-gnu").unwrap().is_default());
}

/// The PE identity of a Windows executable: `MZ`, the `PE\0\0`
/// signature at `e_lfanew`, then (machine, optional header magic,
/// subsystem).
fn pe_header(b: &[u8]) -> Result<(u16, u16, u16), String> {
    let u16_at = |off: usize| -> Result<u16, String> {
        b.get(off..off + 2)
            .map(|s| u16::from_le_bytes([s[0], s[1]]))
            .ok_or_else(|| format!("truncated at {off:#x}"))
    };
    if b.get(..2) != Some(&b"MZ"[..]) {
        return Err("no MZ".into());
    }
    let pe = b
        .get(0x3C..0x40)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize)
        .ok_or("truncated DOS header")?;
    if b.get(pe..pe + 4) != Some(&b"PE\0\0"[..]) {
        return Err(format!("no PE signature at {pe:#x}"));
    }
    let opt = pe + 24;
    Ok((u16_at(pe + 4)?, u16_at(opt)?, u16_at(opt + 68)?))
}

/// With `CIRKA_WINDOWS_SDK_DIR` (the MSVC CRT and the Windows SDK in
/// xwin's layout) and the Windows runtime in `CIRKA_RUNTIME_DIR` (the
/// `rt/` of `scripts/build-cross.sh windows --runtime`), `cirka build
/// --target=x86_64-pc-windows-msvc` links an executable here with clang
/// and lld-link (ADR-283): a PE32+ file for x86-64, a console program,
/// named `<stem>.exe` without `-o`, with the release and the debug
/// runtimes. Without them the test is skipped (the CI image has neither;
/// the cross job's image links the Windows test programs with both).
///
/// CI's test shards do not set `CIRKA_WINDOWS_SDK_DIR`, so this test is for a
/// developer who has the SDK. CI checks the same facts (x86-64, PE32+,
/// console, no C runtime DLL) on the 30 real executables of the cross job,
/// through `scripts/check-cross-artifacts.py --tests`.
#[test]
fn windows_executables_link_on_linux() {
    use cirka_driver::native::{RuntimeKind, windows_runtime_path};
    let cfg = config();
    let Some(sdk) = cfg.windows_sdk_dir.clone() else {
        eprintln!("skipped: CIRKA_WINDOWS_SDK_DIR is not set");
        return;
    };
    for kind in [RuntimeKind::Release, RuntimeKind::Debug] {
        match windows_runtime_path(cfg.runtime_dir.as_deref(), kind) {
            Ok(p) if p.exists() => {}
            Ok(p) => {
                eprintln!("skipped: no Windows runtime at {}", p.display());
                return;
            }
            Err(e) => {
                eprintln!("skipped: {e}");
                return;
            }
        }
    }
    assert!(sdk.is_dir(), "CIRKA_WINDOWS_SDK_DIR={}", sdk.display());
    let (_, cirka) = cirka_integration::cli_bins();
    let src = repo_root().join("tests/cirkalang/run/v001/fib.cirka");
    let syntax = cirka_integration::syntax_flag(&src);
    for (runtime, name) in [("release", "fib"), ("debug", "fib-debug")] {
        let work = cli_work(&format!("windows-link-{runtime}"));
        let bd = format!("--build-dir={}", work.display());
        let rt = format!("--runtime={runtime}");
        let exe = work.join(format!("{name}.exe"));
        let mut args = vec![
            "build",
            "--target=x86_64-pc-windows-msvc",
            &rt,
            &bd,
            "-o",
            exe.to_str().unwrap(),
        ];
        args.extend(syntax.as_deref());
        args.push(src.to_str().unwrap());
        let out = run_cli(cirka, &args, &work);
        assert_eq!(out.code, 0, "{runtime}: {}", out.stderr);
        let bytes = std::fs::read(&exe).unwrap_or_else(|e| panic!("{}: {e}", exe.display()));
        assert_eq!(
            pe_header(&bytes),
            Ok((0x8664, 0x20B, 3)),
            "{runtime}: machine x86-64, PE32+, console"
        );
    }
    // Without `-o`, `<stem>.exe` in the working directory.
    let work = cli_work("windows-link-default-name");
    let bd = format!("--build-dir={}", work.display());
    let mut args = vec!["build", "--target=x86_64-pc-windows-msvc", &bd];
    args.extend(syntax.as_deref());
    args.push(src.to_str().unwrap());
    let out = run_cli(cirka, &args, &work);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(work.join("fib.exe").is_file(), "{}", out.stderr);
    // `run` does not run a Windows program here.
    let mut args = vec!["run", "--target=x86_64-pc-windows-msvc", &bd];
    args.extend(syntax.as_deref());
    args.push(src.to_str().unwrap());
    let out = run_cli(cirka, &args, &work);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr.contains("do not run on this machine"),
        "{}",
        out.stderr
    );
}

/// LLVM lowers the tail calls of functions returning through an explicit
/// `sret` pointer on every target (BUG-0213): the module of
/// tests/mir/run/wide_result_cycles.mir (cycles of four integer, three
/// floating-point and nine integer results) is emitted for each target and
/// compiled by `llc` (`CIRKA_LLC`) without optimization passes in front,
/// so the `musttail` calls reach the back end as emitted. Skipped when
/// `llc` cannot be run.
#[test]
fn wide_result_tail_calls_lower_on_every_target() {
    let cfg = config();
    let path = repo_root().join("tests/mir/run/wide_result_cycles.mir");
    let src = std::fs::read_to_string(&path).unwrap();
    let m = cirka_mir::parse(cirka_diagnostics::FileId(0), &src)
        .unwrap_or_else(|e| panic!("{}: {}", path.display(), e.message));
    for t in &TARGETS {
        let ir = cirka_codegen_llvm::emit_for(&m, cirka_codegen_llvm::Options::default(), t)
            .unwrap_or_else(|e| panic!("{}: {e:?}", t.triple));
        let sret = "musttail call tailcc void @\"_C5pong9\"(ptr sret(";
        assert!(ir.contains(sret), "{}: no {sret}\n{ir}", t.triple);
        let work = cirka_testkit::work_dir("targets-wide-results", t.triple);
        std::fs::create_dir_all(&work).unwrap();
        let ll = work.join("wide.ll");
        std::fs::write(&ll, &ir).unwrap();
        let obj = work.join(t.obj_name("wide"));
        let out = Command::new(&cfg.llc)
            .arg(format!("-mtriple={}", t.llvm_triple))
            .arg("-filetype=obj")
            .arg("-o")
            .arg(&obj)
            .arg(&ll)
            .output()
            .unwrap_or_else(|e| {
                panic!(
                    "cannot run {} (CIRKA_LLC): {e}; this check is never skipped",
                    cfg.llc
                )
            });
        assert!(
            out.status.success(),
            "{} -mtriple={} {} failed:\n{}",
            cfg.llc,
            t.llvm_triple,
            ll.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        let bytes = std::fs::read(&obj).unwrap();
        assert_eq!(
            object_header(&bytes),
            Ok(expected_header(t)),
            "{}",
            t.triple
        );
        let _ = std::fs::remove_file(&obj);
    }
}

// ---- the overflow area on AArch64 (BUG-0334, 22-games-2d.md §9.1, §11.1) ----

/// The MIR of the CirkaLang program `path` at -O2, as `cirka build -O2`
/// makes it (in the syntax of its header).
fn cirka_mir_o2(path: &Path, name: &str) -> cirka_mir::Module {
    let mut opts = cirka_driver::pipeline::Options::new(name);
    opts.opt_level = 2;
    opts.skip_llvm = true;
    opts.build_dir = cirka_testkit::work_dir("targets-xargs", name);
    opts.frontend_flags
        .extend(cirka_integration::syntax_flag(path));
    let render = |sm: &cirka_diagnostics::SourceMap, ds: &[cirka_diagnostics::Diagnostic]| {
        ds.iter()
            .map(|d| cirka_diagnostics::render(d, sm, cirka_diagnostics::Style::Plain))
            .collect::<String>()
    };
    let mut sm = cirka_diagnostics::SourceMap::new();
    let program = match cirka::frontend(&mut sm, path, &opts) {
        Some(Ok(o)) => o.program,
        Some(Err(ds)) => panic!("{}:\n{}", path.display(), render(&sm, &ds)),
        None => panic!("no front end for {}", path.display()),
    };
    cirka_driver::pipeline::compile_core(program, name, &opts, false)
        .unwrap_or_else(|ds| panic!("{}:\n{}", path.display(), render(&sm, &ds)))
        .mir
}

/// The IR that `cirka build -O2 --target=<t>` hands to LLVM's back end for
/// the module `ir` (clang's `-S -emit-llvm` with the options of the object:
/// `llvm_opt_args(2)` and `clang_target_args`), and the assembly that
/// clang makes of `ir` with the same options (`-S`), written to `work`.
fn optimized_for(
    cfg: &cirka_driver::Config,
    t: &Target,
    ir: &str,
    work: &Path,
    stem: &str,
) -> (String, String) {
    std::fs::create_dir_all(work).unwrap();
    let ll = work.join(format!("{stem}.ll"));
    std::fs::write(&ll, ir).unwrap();
    let run = |extra: &[&str], out: PathBuf| -> String {
        let o = Command::new(&cfg.clang)
            .args(cirka_driver::native::llvm_opt_args(2))
            .args(cirka_driver::native::clang_target_args(
                &cfg.clang, t.triple,
            ))
            .args(extra)
            .arg(&ll)
            .arg("-o")
            .arg(&out)
            .output()
            .unwrap_or_else(|e| panic!("cannot run {}: {e}", cfg.clang));
        assert!(
            o.status.success(),
            "{} {extra:?} {} failed:\n{}",
            cfg.clang,
            ll.display(),
            String::from_utf8_lossy(&o.stderr)
        );
        std::fs::read_to_string(&out).unwrap()
    };
    let opt = run(&["-S", "-emit-llvm"], work.join(format!("{stem}.opt.ll")));
    let asm = run(&["-S"], work.join(format!("{stem}.s")));
    (opt, asm)
}

/// The functions defined in LLVM IR text: each name (without `@` and the
/// quotes) and its lines, from the `define` line to the one before `}`.
fn ir_defines(ir: &str) -> Vec<(String, Vec<&str>)> {
    let mut out = Vec::new();
    let mut lines = ir.lines();
    while let Some(l) = lines.next() {
        if !l.starts_with("define ") {
            continue;
        }
        let Some(at) = l.find('@') else { continue };
        let rest = &l[at + 1..];
        let name = match rest.strip_prefix('"') {
            Some(q) => q[..q.find('"').unwrap_or(q.len())].to_string(),
            None => rest[..rest.find('(').unwrap_or(rest.len())].to_string(),
        };
        let mut body = vec![l];
        for b in lines.by_ref() {
            if b == "}" {
                break;
            }
            body.push(b);
        }
        out.push((name, body));
    }
    out
}

/// Whether the pointer operand `p` (`%5, align 8`) is in the overflow
/// area: `@cirka.xargs` itself or a pointer made from it (`area`).
fn in_area(p: &str, area: &std::collections::HashSet<&str>) -> bool {
    p.contains("@cirka.xargs") || area.contains(p.split([',', ' ']).next().unwrap_or(""))
}

/// The stores to and the loads from the thread's overflow area
/// (`@cirka.xargs`) in the lines of an IR function: through the pointer
/// that `llvm.threadlocal.address` gives and the `getelementptr`s from it.
fn xargs_accesses(body: &[&str]) -> (usize, usize) {
    let mut area = std::collections::HashSet::new();
    let (mut stores, mut loads) = (0, 0);
    for l in body {
        let l = l.trim();
        if let Some(rest) = l.strip_prefix("store ") {
            if rest
                .split_once(", ptr ")
                .is_some_and(|(_, p)| in_area(p, &area))
            {
                stores += 1;
            }
            continue;
        }
        let Some((lhs, rhs)) = l.split_once(" = ") else {
            continue;
        };
        if !lhs.starts_with('%') {
            continue;
        }
        if rhs.contains("@llvm.threadlocal.address") && rhs.contains("@cirka.xargs") {
            area.insert(lhs);
        } else if rhs.starts_with("getelementptr") {
            if rhs
                .split([' ', ',', '(', ')'])
                .any(|w| w == "@cirka.xargs" || area.contains(w))
            {
                area.insert(lhs);
            }
        } else if let Some(rest) = rhs.strip_prefix("load ")
            && rest
                .split_once(", ptr ")
                .is_some_and(|(_, p)| in_area(p, &area))
        {
            loads += 1;
        }
    }
    (stores, loads)
}

/// Whether an IR function has a loop: a cycle in the graph of its blocks
/// (the targets of the `label %x` of each block), searched from the entry.
/// Not the order of the blocks in the text: LLVM may print a block before
/// the blocks that branch to it (a shared `common.ret`).
fn has_loop(body: &[&str]) -> bool {
    let mut names: Vec<&str> = vec![""];
    let mut succ: Vec<Vec<&str>> = vec![Vec::new()];
    for (k, l) in body.iter().enumerate().skip(1) {
        if !l.starts_with(char::is_whitespace)
            && let Some((name, _)) = l.split_once(':')
            && !name.is_empty()
        {
            let name = name.trim_matches('"');
            if k == 1 {
                // The entry block's own label.
                names[0] = name;
            } else {
                names.push(name);
                succ.push(Vec::new());
            }
            continue;
        }
        if let Some(last) = succ.last_mut() {
            for t in l.split("label %").skip(1) {
                last.push(
                    t.split([',', ' ', ']'])
                        .next()
                        .unwrap_or("")
                        .trim_matches('"'),
                );
            }
        }
    }
    let index = |n: &str| names.iter().position(|x| *x == n);
    // 0: not reached, 1: on the path from the entry, 2: done.
    let mut color = vec![0u8; names.len()];
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    color[0] = 1;
    while let Some(&(v, i)) = stack.last() {
        match succ[v].get(i) {
            Some(t) => {
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
                if let Some(w) = index(t) {
                    match color[w] {
                        1 => return true,
                        0 => {
                            color[w] = 1;
                            stack.push((w, 0));
                        }
                        _ => {}
                    }
                }
            }
            None => {
                color[v] = 2;
                stack.pop();
            }
        }
    }
    false
}

/// The calls in an IR function of functions whose name contains `name`
/// (only the `musttail` ones with `musttail`).
fn calls_of(body: &[&str], name: &str, musttail: bool) -> usize {
    body.iter()
        .skip(1)
        .filter(|l| l.contains("call ") && l.contains(name))
        .filter(|l| !musttail || l.contains("musttail call"))
        .count()
}

/// What each call in an IR function calls: the name after `@` (without
/// the quotes), or the operand of an indirect call (`%5`).
fn callees<'a>(body: &[&'a str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    for &l in body.iter().skip(1) {
        let Some(at) = l.find("call ") else { continue };
        let rest = &l[at..];
        let head = &rest[..rest.find('(').unwrap_or(rest.len())];
        let callee = head.rsplit(' ').next().unwrap_or("");
        out.push(callee.trim_start_matches('@').trim_matches('"'));
    }
    out
}

/// The floating-point operations of an IR function that may round
/// otherwise than IEEE's operations one by one: flags that allow
/// contraction into a fused multiply-add or other rewrites, and the fused
/// intrinsics themselves.
fn loose_float_ops<'a>(body: &[&'a str]) -> Vec<&'a str> {
    const OPS: [&str; 5] = ["fadd ", "fsub ", "fmul ", "fdiv ", "fneg "];
    const FLAGS: [&str; 7] = [
        "fast ",
        "contract ",
        "reassoc ",
        "afn ",
        "arcp ",
        "nnan ",
        "ninf ",
    ];
    body.iter()
        .skip(1)
        .copied()
        .filter(|l| {
            let float = OPS.iter().any(|o| l.contains(o));
            (float && FLAGS.iter().any(|f| l.contains(f)))
                || l.contains("@llvm.fma")
                || l.contains("@llvm.fmuladd")
        })
        .collect()
}

/// Runs `f` on a thread with the stack the compiler needs (as tests/bench.rs
/// compiles), and passes its panic on.
fn on_compiler_stack(f: impl FnOnce() + Send) {
    std::thread::scope(|s| {
        let h = std::thread::Builder::new()
            .stack_size(cirka_testkit::COMPILER_STACK)
            .spawn_scoped(s, f)
            .unwrap();
        if let Err(e) = h.join() {
            std::panic::resume_unwind(e);
        }
    });
}

/// The functions of AArch64 assembly for Mach-O (`;` comments): each symbol
/// label (not a local `L`/`l` label) and the lines up to the next one.
fn asm_functions(asm: &str) -> Vec<(String, Vec<&str>)> {
    let mut out: Vec<(String, Vec<&str>)> = Vec::new();
    for l in asm.lines() {
        let code = l.split(';').next().unwrap_or("").trim_end();
        let symbol = code.ends_with(':')
            && !code.starts_with(|c: char| c.is_whitespace() || matches!(c, 'L' | 'l' | '.' | '#'));
        if symbol {
            out.push((
                code.trim_end_matches(':').trim_matches('"').to_string(),
                Vec::new(),
            ));
        } else if let Some((_, b)) = out.last_mut() {
            b.push(l);
        }
    }
    out
}

/// The programs of bench/tailcc-xargs (BUG-0334, 22-games-2d.md §11.1),
/// compiled for aarch64-apple-darwin at -O2 by this compiler, exercise
/// what they measure, in the IR that LLVM's back end gets (after LLVM's
/// optimizations) and in the assembly made from it:
///
/// - A, B and D: every hot function stores to and loads from the thread's
///   overflow area (`@cirka.xargs`, ADR-389), reached through Mach-O's TLV
///   access (`@TLVPPAGE`); C, the baseline of eight arguments, never
///   touches it.
/// - A, C and D: both functions are there, each has a `musttail` call of
///   the other, compiled to a branch (`b`), no call of itself and no loop:
///   neither optimizer inlined one into the other. (A function that calls
///   itself in tail position is a loop already in the IR of the code
///   generator, FEAT-0066, so A is two functions. The compiler's inliner
///   merges them when it may copy one into the callers of its wrapper:
///   `(copies - 1) * size <= COPY_BUDGET`; see BUG-0334's notes.)
/// - B: the function calls itself twice (calls and returns), with no loop.
/// - All: the hot functions call nothing else (LLVM's intrinsics aside),
///   and no floating-point operation may be contracted or reassociated
///   (no fused multiply-add in the assembly either), so D's checksum is
///   the same on every machine.
///
/// The loads and stores of the area in the disassembly of the object are
/// checked on the Mac (`otool -tV`, bench/tailcc-xargs/README.md).
#[test]
fn tailcc_xargs_programs_use_the_overflow_area_on_aarch64() {
    on_compiler_stack(tailcc_xargs_check);
}

fn tailcc_xargs_check() {
    let cfg = config();
    let t = find("aarch64-apple-darwin").unwrap();
    let root = repo_root().join("bench/tailcc-xargs");
    type Hot = &'static [(&'static str, Option<&'static str>)];
    // The program, its hot functions with the one each calls in tail
    // position, and whether they pass arguments in the overflow area.
    let programs: [(&str, Hot, bool); 4] = [
        (
            "a",
            &[("xaPing", Some("xaPong")), ("xaPong", Some("xaPing"))],
            true,
        ),
        ("b", &[("xbTree", None)], true),
        (
            "c",
            &[("xcPing", Some("xcPong")), ("xcPong", Some("xcPing"))],
            false,
        ),
        (
            "d",
            &[("xdPing", Some("xdPong")), ("xdPong", Some("xdPing"))],
            true,
        ),
    ];
    let opts = cirka_driver::native::RuntimeKind::Release.codegen_options();
    let mut problems = Vec::new();
    let mut report = String::new();
    for (prog, hot, area) in programs {
        let name = format!("tailcc-xargs-{prog}");
        let mir = cirka_mir_o2(&root.join(prog).join("main.cirka"), &name);
        let ir = cirka_codegen_llvm::emit_for(&mir, opts, t)
            .unwrap_or_else(|us| panic!("{prog}: {us:?}"));
        let work = cirka_testkit::work_dir("targets-xargs", &name);
        let (opt, asm) = optimized_for(&cfg, t, &ir, &work, prog);
        let defs = ir_defines(&opt);
        let funcs = asm_functions(&asm);
        for &(f, partner) in hot {
            let found: Vec<_> = defs.iter().filter(|(n, _)| n.contains(f)).collect();
            if found.is_empty() {
                problems.push(format!("{prog}: no function `{f}` in the optimized IR"));
            }
            for (n, body) in found {
                let (stores, loads) = xargs_accesses(body);
                report.push_str(&format!(
                    "[tailcc-xargs] {prog} {n}: {stores} stores and {loads} loads of @cirka.xargs\n"
                ));
                let mut wrong = Vec::new();
                if area && (stores == 0 || loads == 0) {
                    wrong.push("does not both store to and load from @cirka.xargs".to_string());
                }
                if !area && body.iter().any(|l| l.contains("@cirka.xargs")) {
                    wrong.push("uses @cirka.xargs, which the baseline must not".to_string());
                }
                if has_loop(body) {
                    wrong.push("has a loop".to_string());
                }
                let allowed = partner.unwrap_or(f);
                for c in callees(body) {
                    if !c.starts_with("llvm.") && !c.contains(allowed) {
                        wrong.push(format!("calls `{c}`"));
                    }
                }
                for l in loose_float_ops(body) {
                    wrong.push(format!("a loose floating-point operation: {}", l.trim()));
                }
                match partner {
                    Some(p) => {
                        if calls_of(body, p, true) == 0 {
                            wrong.push("has no musttail call of the other function".to_string());
                        }
                        if calls_of(body, f, false) > 0 {
                            wrong.push("calls itself (the other function was inlined)".to_string());
                        }
                    }
                    None => {
                        if calls_of(body, f, false) != 2 {
                            wrong.push("does not call itself exactly twice".to_string());
                        }
                    }
                }
                if !wrong.is_empty() {
                    problems.push(format!(
                        "{prog} {n}: {}\n{}",
                        wrong.join("; "),
                        body.join("\n")
                    ));
                }
            }
            let found: Vec<_> = funcs.iter().filter(|(n, _)| n.contains(f)).collect();
            if found.is_empty() {
                problems.push(format!("{prog}: no function `{f}` in the assembly"));
            }
            for (n, body) in found {
                let tlv = body
                    .iter()
                    .any(|l| l.contains("cirka.xargs") && l.contains("TLVPPAGE"));
                let branch = partner.is_none_or(|p| {
                    body.iter().any(|l| {
                        let l = l.trim_start();
                        (l.starts_with("b\t") || l.starts_with("b ")) && l.contains(p)
                    })
                });
                let fused = body.iter().any(|l| {
                    let l = l.trim_start();
                    ["fmadd", "fmsub", "fnmadd", "fnmsub"]
                        .iter()
                        .any(|o| l.starts_with(o))
                });
                if tlv != area || !branch || fused {
                    problems.push(format!(
                        "{prog} {n} (assembly): TLV access of @cirka.xargs {tlv} (expected \
                         {area}), tail branch to the other function {branch}, fused \
                         multiply-add {fused}\n{}",
                        body.join("\n")
                    ));
                }
            }
        }
    }
    eprint!("{report}");
    assert!(problems.is_empty(), "{}\n{report}", problems.join("\n\n"));
}

/// The functions of the conversion of a scene to sprites (`Game.Scene`).
const SCENE_SPRITES: [&str; 4] = ["spriteOf", "placed", "sprites", "justs"];

/// 22-games-2d.md §9.1: `Vulkan.MkSprite` has nine fields. Whether the
/// conversion of a scene to sprites (`Game.Scene.sprites`, `spriteOf` and
/// what it calls, which `Game.Run` calls each frame) passes arguments in
/// the overflow area on aarch64-apple-darwin, in the optimized IR of
/// tests/cirkalang/run/v010/game_scene.cirka (which calls `Sc.sprites`):
/// reported with the `[tailcc-xargs]` lines (the MIR functions of the
/// conversion with their parameters, the IR functions with their accesses
/// of `@cirka.xargs`, and every function of the program that has some).
/// A finding, not a rule: §9.1 asks the library to keep such functions at
/// eight arguments or fewer, and BUG-0334 says what the area costs. Only
/// that the program compiles for the target and that the conversion is
/// found is asserted.
#[test]
fn scene_sprites_and_the_overflow_area_on_aarch64() {
    on_compiler_stack(scene_sprites_check);
}

fn scene_sprites_check() {
    let cfg = config();
    let t = find("aarch64-apple-darwin").unwrap();
    let path = repo_root().join("tests/cirkalang/run/v010/game_scene.cirka");
    let name = "tailcc-xargs-game-scene";
    let mir = cirka_mir_o2(&path, name);
    let mut report = String::new();
    let mut found = 0;
    for f in &mir.funcs {
        if SCENE_SPRITES.iter().any(|s| f.name.contains(s)) {
            found += 1;
            report.push_str(&format!(
                "[tailcc-xargs] game_scene MIR {}: {} parameters\n",
                f.name,
                f.params.len()
            ));
        }
    }
    let opts = cirka_driver::native::RuntimeKind::Release.codegen_options();
    let ir = cirka_codegen_llvm::emit_for(&mir, opts, t)
        .unwrap_or_else(|us| panic!("game_scene: {us:?}"));
    let work = cirka_testkit::work_dir("targets-xargs", name);
    let (opt, _) = optimized_for(&cfg, t, &ir, &work, "game_scene");
    let mut users = Vec::new();
    for (n, body) in ir_defines(&opt) {
        let (stores, loads) = xargs_accesses(&body);
        if SCENE_SPRITES.iter().any(|s| n.contains(s)) {
            report.push_str(&format!(
                "[tailcc-xargs] game_scene IR {n}: {stores} stores and {loads} loads of @cirka.xargs\n"
            ));
        }
        if stores + loads > 0 {
            users.push(format!("{n} ({stores} stores, {loads} loads)"));
        }
    }
    report.push_str(&format!(
        "[tailcc-xargs] game_scene: the functions with @cirka.xargs: {}\n",
        if users.is_empty() {
            "none".to_string()
        } else {
            users.join(", ")
        }
    ));
    eprint!("{report}");
    assert!(
        found > 0,
        "no function of the conversion in the MIR\n{report}"
    );
}

// ---- the shooter's replay is integers only (FEAT-0340, 22-games-2d.md §12.2.1) ----

/// The instructions of floating-point arithmetic, comparison and conversion
/// that the replay app of the fixed-screen shooter must not have.
const FLOAT_OPS: [&str; 13] = [
    "fadd", "fsub", "fmul", "fdiv", "frem", "fcmp", "sitofp", "uitofp", "fptosi", "fptoui", "fneg",
    "fpext", "fptrunc",
];

/// The instruction of a line of LLVM IR: the first word after `%x = `,
/// else the first word (`store`, `call`, `ret`, ...).
fn ir_opcode(line: &str) -> Option<&str> {
    let l = line.trim_start();
    let rest = match l.split_once(" = ") {
        Some((lhs, rhs)) if lhs.starts_with('%') && !lhs.contains(' ') => rhs,
        _ => l,
    };
    rest.split_whitespace().next()
}

/// The `@llvm.` function that a line calls (without `@`), if any.
fn llvm_callee(line: &str) -> Option<&str> {
    if !line.contains("call ") {
        return None;
    }
    let at = line.find("@llvm.")?;
    let rest = &line[at + 1..];
    Some(&rest[..rest.find('(').unwrap_or(rest.len())])
}

/// Whether an intrinsic works on floating-point values: a part of its name
/// after a dot is `f32` or `f64`, or a vector of them (`llvm.fmuladd.f64`,
/// `llvm.sqrt.f64`, `llvm.fma.v2f64`). After optimization, arithmetic on
/// floats can take this form instead of an instruction.
fn float_intrinsic(name: &str) -> bool {
    name.split('.')
        .skip(1)
        .any(|p| p.ends_with("f32") || p.ends_with("f64"))
}

/// The functions defined in the IR text whose bodies have a floating-point
/// instruction of [`FLOAT_OPS`] (matched as the whole instruction name) or
/// call a floating-point intrinsic: each name with the offending lines.
/// `declare` lines (the runtime's functions) are not looked at.
fn float_violations(ir: &str) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    for (name, body) in ir_defines(ir) {
        let bad: Vec<String> = body
            .iter()
            .skip(1)
            .filter(|l| {
                ir_opcode(l).is_some_and(|op| FLOAT_OPS.contains(&op))
                    || llvm_callee(l).is_some_and(float_intrinsic)
            })
            .map(|l| l.trim().to_string())
            .collect();
        if !bad.is_empty() {
            out.push((name, bad));
        }
    }
    out
}

/// 22-games-2d.md §12.2.1 ("Windows と arm64 でも同じ出力になる理由"): the
/// core and the replay app of the fixed-screen shooter compute with
/// integers only, so their output is the same on x86-64 and arm64. The
/// replay app (apps/games-core/shooter/cui, a project that depends on the
/// library `shooter`) is compiled as a package by `cirka`'s front end (the
/// one `cirka build DIR` uses), at -O2 for aarch64-apple-darwin, and no
/// function defined in the optimized IR may have a floating-point
/// instruction (`fadd` ... `fneg`, `fpext`, `fptrunc`) or call an `@llvm.`
/// function on `f32` or `f64` (`llvm.fmuladd.f64` ...). The checker is
/// tried first on two planted violations, and the build must define
/// functions at all. A static reason, not a run on arm64 (the Mac's
/// optional `shooter_replay` of scripts/mac-gui-smoke.sh runs it there).
#[test]
fn the_shooter_replay_has_no_floating_point_on_aarch64() {
    on_compiler_stack(|| {
        float_checker_on_planted_violations();
        replay_float_check("shooter", "shooter-replay-floats", "shooter-cui");
    });
}

/// 22-games-2d.md §12.2.2 (FEAT-0342): the same for the bullet-hell
/// shooter's replay app (apps/games-core/bullet-hell/cui, a project that
/// depends on the library `bullet-hell`), with the same checker and the same
/// prohibitions. The Mac's optional `bullet_hell_replay` runs it there.
#[test]
fn the_bullet_hell_replay_has_no_floating_point_on_aarch64() {
    on_compiler_stack(|| {
        float_checker_on_planted_violations();
        replay_float_check(
            "bullet-hell",
            "bullet-hell-replay-floats",
            "bullet-hell-cui",
        );
    });
}

/// 22-games-2d.md §12.2.3 (FEAT-0343): the same for the side-scrolling
/// platformer's replay app (apps/games-core/platformer/cui, a project that
/// depends on the library `platformer`), with the same checker and the same
/// prohibitions. The Mac's optional `platformer_replay` runs it there.
#[test]
fn the_platformer_replay_has_no_floating_point_on_aarch64() {
    on_compiler_stack(|| {
        float_checker_on_planted_violations();
        replay_float_check("platformer", "platformer-replay-floats", "platformer-cui");
    });
}

fn float_checker_on_planted_violations() {
    // The checker on planted violations: one `fmul`, one call of
    // `@llvm.fmuladd.f64`. Declarations, integer code and names that only
    // contain an instruction's name are not violations.
    let clean = "define tailcc i64 @fmulCount(i64 %0) {\n  %2 = add i64 %0, 1\n  \
                 %3 = call tailcc i64 @faddTotal(i64 %2)\n  ret i64 %3\n}\n";
    let fmul = format!(
        "declare double @llvm.fmuladd.f64(double, double, double)\n\n{clean}\n\
         define tailcc i64 @plantedMul(i64 %0, double %1) {{\n  %3 = add i64 %0, 1\n  \
         %4 = fmul double %1, 2.000000e+00\n  ret i64 %3\n}}\n"
    );
    assert_eq!(
        float_violations(&fmul),
        vec![(
            "plantedMul".to_string(),
            vec!["%4 = fmul double %1, 2.000000e+00".to_string()]
        )]
    );
    let fused = format!(
        "{clean}\ndefine tailcc double @plantedFused(double %0, double %1) {{\n  \
         %3 = call double @llvm.fmuladd.f64(double %0, double %1, double %0)\n  \
         ret double %3\n}}\n"
    );
    assert_eq!(
        float_violations(&fused),
        vec![(
            "plantedFused".to_string(),
            vec!["%3 = call double @llvm.fmuladd.f64(double %0, double %1, double %0)".to_string()]
        )]
    );
    assert!(float_violations(clean).is_empty());
    assert!(!float_intrinsic("llvm.memcpy.p0.p0.i64"));
    assert!(float_intrinsic("llvm.fma.v2f64"));
}

/// The replay app of `apps/games-core/<game>/cui` at -O2 for
/// aarch64-apple-darwin has no floating point in the functions its optimized
/// IR defines. `name` names the build, `app` the app in the messages.
fn replay_float_check(game: &str, name: &str, app: &str) {
    let cfg = config();
    let t = find("aarch64-apple-darwin").unwrap();
    let dir = repo_root().join(format!("apps/games-core/{game}/cui"));
    let mir = cirka_mir_o2(&dir, name);
    let opts = cirka_driver::native::RuntimeKind::Release.codegen_options();
    let ir =
        cirka_codegen_llvm::emit_for(&mir, opts, t).unwrap_or_else(|us| panic!("{app}: {us:?}"));
    let work = cirka_testkit::work_dir("targets-floats", name);
    let (opt, _) = optimized_for(&cfg, t, &ir, &work, &app.replace('-', "_"));
    let defined = ir_defines(&opt).len();
    eprintln!(
        "[{game}-floats] {app} for {}: {defined} functions defined in the optimized IR",
        t.triple
    );
    assert!(
        defined > 0,
        "the optimized IR of {app} defines no function ({})",
        work.display()
    );
    let bad = float_violations(&opt);
    assert!(
        bad.is_empty(),
        "the optimized IR of {app} for {} has floating point in {} functions \
         (22-games-2d.md §12.2; IR in {}):\n{}",
        t.triple,
        bad.len(),
        work.display(),
        bad.iter()
            .map(|(n, ls)| format!("{n}:\n    {}", ls.join("\n    ")))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
