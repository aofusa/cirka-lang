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
        // SDK (`windows_executables_link_on_linux` links with it, ADR-283).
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
            assert!(
                out.stderr
                    .contains(&format!("cannot link for target `{}` yet", t.triple)),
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
