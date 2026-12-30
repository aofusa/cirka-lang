//! cirka-codegen-llvm: MIR → LLVM IR text (07-backend.md).
//!
//! - every MIR function becomes a `tailcc` function; `tailcall` (and
//!   `let r = call/apply ...; ret r`) become `musttail` calls,
//! - dup/drop fast paths are inlined (release) or call the checking
//!   runtime functions (debug runtime),
//! - closures and thunks get generated entry stubs, and the generic
//!   eval/apply helpers `cirka_apply_1..8` are emitted into every module.

mod ffi;
pub mod target;
#[cfg(test)]
mod target_tests;

use cirka_mir::ir::*;
use cirka_mir::unwind::Held;
use cirka_mir::{CModelInt, ExternKind};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
pub use target::Target;

/// The major version of LLVM whose IR the code generator writes, and so of
/// the clang that must read it (ADR-110): `CIRKA_LLVM_VERSION` of
/// `.env.sample`, which a test of the driver keeps equal to this. The driver
/// refuses a clang of another major version before it links.
pub const CIRKA_LLVM_VERSION: u32 = 23;

/// Code generation options.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// Call the checking runtime functions instead of inlining RC fast paths.
    pub debug_rt: bool,
    /// Instrument the functions for ThreadSanitizer (`sanitize_thread`,
    /// 05-runtime.md §9.7).
    pub tsan: bool,
    /// Generate the unwinding mode's code also without a `catch apply`
    /// (`--unwind`: measuring its cost and testing it, 07-backend.md §2).
    pub unwind: bool,
    /// Library mode (`--emit=obj|staticlib|cdylib`, ADR-236, ADR-237): no
    /// `cirka_main` (a `main` function is an ordinary internal function),
    /// the module's set-up in `cirka_module_init`, the entries the runtime
    /// calls hidden, and the thread-local data read with a model that a
    /// shared object allows, the runtime's block also through
    /// `cirka_tls_addr`.
    pub library: bool,
}

/// Mangles a MIR function name into an LLVM global name.
pub fn mangle(name: &str) -> String {
    format!("@\"_C{}{}\"", name.len(), name.replace('"', "\\22"))
}

/// The entry stub of closures over `func` with `ncap` captured values
/// (partial applications of one function may capture different numbers).
fn clo_stub_name(func: &str, ncap: usize) -> String {
    let mn = mangle(func);
    let base = &mn[2..mn.len() - 1];
    if ncap == 0 {
        format!("@\"{base}$clo\"")
    } else {
        format!("@\"{base}$clo{ncap}\"")
    }
}

fn llty(t: Ty) -> &'static str {
    match t {
        Ty::Ptr => "ptr",
        Ty::I64 => "i64",
        Ty::I32 => "i32",
        Ty::I8 => "i8",
        Ty::F64 => "double",
    }
}

/// The LLVM result type of a function: its single result, or a literal
/// struct `{ T1, .., Tn }` of multiple results (FEAT-0065).
fn ret_llty(f: &Function) -> String {
    if f.is_multi() {
        let ts: Vec<&str> = f.rets.iter().map(|t| llty(*t)).collect();
        format!("{{ {} }}", ts.join(", "))
    } else {
        llty(f.ret).to_string()
    }
}

/// Integer and floating-point registers of the x86-64 `tailcc` convention
/// for arguments: RDI, RSI, RDX, RCX, R8, R9 and XMM0–7.
const ARG_GPRS: usize = 6;
const ARG_XMMS: usize = 8;

/// The argument registers of the `tailcc` convention of a target, as the
/// overflow area counts them (BUG-0065, ADR-243): in the unwinding mode,
/// and on Microsoft x64 and AArch64 always ([`Gen::overflow`]). LLVM's
/// `tailcc` takes the registers of the target's C convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArgRegs {
    /// Integer (and pointer) registers.
    gprs: usize,
    /// Floating-point registers (unused when `shared`).
    fprs: usize,
    /// Whether integers and floats share the argument slots, by position
    /// (Microsoft x64: RCX, RDX, R8, R9 or XMM0–3).
    shared: bool,
}

impl ArgRegs {
    /// x86-64 System V: RDI, RSI, RDX, RCX, R8, R9 and XMM0–7.
    const SYSV: ArgRegs = ArgRegs {
        gprs: ARG_GPRS,
        fprs: ARG_XMMS,
        shared: false,
    };

    /// The registers of the target `t`. AAPCS64 has X0–7 and V0–7 (the
    /// address of a result in memory goes in X8, so counting it as an
    /// argument, as [`arg_places_in`] does, is only conservative);
    /// Microsoft x64 has four slots, the first taken by the address of a
    /// result in memory.
    fn of(t: &Target) -> ArgRegs {
        match t.c_abi {
            target::CAbi::SysV64 => ArgRegs::SYSV,
            target::CAbi::DarwinAarch64 => ArgRegs {
                gprs: 8,
                fprs: 8,
                shared: false,
            },
            target::CAbi::Win64 => ArgRegs {
                gprs: 4,
                fprs: 0,
                shared: true,
            },
        }
    }
}

/// Whether LLVM may return a value of the LLVM type `ret` in memory, at an
/// address it passes as a hidden first argument (in RDI), which takes an
/// argument register. Counted conservatively (more than two integer or two
/// floating-point results), so that both sides of a call place the
/// arguments alike: a parameter that needlessly goes to the overflow area
/// is only slower. Since BUG-0213 no generated function is in fact returned
/// in memory by LLVM: a result that the return registers cannot hold goes
/// through an explicit `sret` parameter ([`needs_sret`]), whose function
/// returns `void` and whose pointer is counted as an ordinary argument.
/// The count does not depend on the target, so what it still counts are
/// structs that LLVM returns in registers: on x86-64 one of three integer
/// results (`{ i64, i64, i64 }`, in RAX, RDX and RCX), on AArch64 any of
/// three to eight integer or floating-point results (X0–7, V0–7). Each
/// costs its function one argument register in the overflow mode, which
/// is harmless.
fn returns_in_memory(ret: &str) -> bool {
    let Some(fields) = ret.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else {
        return false;
    };
    let fps = fields.split(',').filter(|t| t.trim() == "double").count();
    let ints = fields.split(',').count() - fps;
    ints > 2 || fps > 2
}

/// The return registers of the C convention of the target `t`, which
/// LLVM's `tailcc` also returns a struct in: (integer and pointer,
/// floating-point). x86-64 (System V and Microsoft x64 alike,
/// `RetCC_X86_64_C`) has RAX, RDX, RCX and XMM0, XMM1; AAPCS64 has X0–7
/// and V0–7 (`RetCC_AArch64_AAPCS`).
fn ret_regs(t: &Target) -> (usize, usize) {
    match t.c_abi {
        target::CAbi::SysV64 | target::CAbi::Win64 => (3, 2),
        target::CAbi::DarwinAarch64 => (8, 8),
    }
}

/// Whether a function with the multiple results `rets` returns them
/// through an explicit `sret` pointer on the target `t` (BUG-0213,
/// ADR-320): a struct of more integer and pointer results, or more
/// floating-point ones, than the return registers hold. LLVM would
/// otherwise demote the result to a hidden pointer itself, and cannot
/// lower a `musttail` call of such a function.
fn needs_sret(t: &Target, rets: &[Ty]) -> bool {
    let (gprs, fprs) = ret_regs(t);
    let fps = rets.iter().filter(|r| **r == Ty::F64).count();
    rets.len() - fps > gprs || fps > fprs
}

/// The incoming result pointer of a function that returns its results
/// through `sret` ([`needs_sret`]).
const SRET: &str = "%sret";

/// Where the arguments of the LLVM types `tys` of a `tailcc` function
/// returning `ret` are passed with the overflow area ([`Gen::overflow`]):
/// `None` in a register, `Some(k)` in word `k` of the thread's overflow
/// area (`@cirka.xargs`) instead of the stack. With arguments on the
/// stack, a tail call to a function with more or fewer of them moves the
/// return address (`tailcc` callees pop their arguments), and the
/// unwinder, which finds the caller's frame from it, reads a wrong one
/// (BUG-0065); on AArch64 a sibling call from such a function to a C
/// function leaves them on the stack (BUG-0329).
fn arg_places_in(regs: ArgRegs, tys: &[&str], ret: &str) -> Vec<Option<usize>> {
    let mut gprs = regs.gprs - returns_in_memory(ret) as usize;
    let mut fprs = regs.fprs;
    let mut next = 0;
    tys.iter()
        .map(|t| {
            let free = if *t == "double" && !regs.shared {
                &mut fprs
            } else {
                &mut gprs
            };
            if *free > 0 {
                *free -= 1;
                None
            } else {
                next += 1;
                Some(next - 1)
            }
        })
        .collect()
}

/// The type of a typed argument or parameter (`"ty x"`).
fn ty_of(a: &str) -> &str {
    a.split_once(' ').map_or(a, |(t, _)| t)
}

/// [`arg_places_in`] for x86-64 System V (the tests).
#[cfg(test)]
fn arg_places(tys: &[&str], ret: &str) -> Vec<Option<usize>> {
    arg_places_in(ArgRegs::SYSV, tys, ret)
}

/// Whether a `tailcc` function returning `ret` takes some of the arguments
/// `args` (`"ty x"`) in the overflow area.
fn overflows(regs: ArgRegs, args: &[String], ret: &str) -> bool {
    let tys: Vec<&str> = args.iter().map(|a| ty_of(a)).collect();
    arg_places_in(regs, &tys, ret).iter().any(Option::is_some)
}

/// The arguments (`"ty value"`) of a `tailcc` call of a function returning
/// `ret` in the unwinding mode (BUG-0065): the stores of those passed in
/// the overflow area, with temporaries named after `tmp` (lines, without
/// the indentation), the list of those passed in registers, and the number
/// of words of the area used. The stores immediately precede the call.
pub(crate) fn split_args(
    arg_regs: ArgRegs,
    args: &[String],
    ret: &str,
    tmp: &str,
) -> (Vec<String>, String, usize) {
    let tys: Vec<&str> = args.iter().map(|a| ty_of(a)).collect();
    let mut stores = Vec::new();
    let mut regs = Vec::new();
    let mut words = 0;
    for (a, place) in args.iter().zip(arg_places_in(arg_regs, &tys, ret)) {
        let Some(k) = place else {
            regs.push(a.as_str());
            continue;
        };
        if words == 0 {
            stores.push(format!(
                "{tmp}.xa = call ptr @llvm.threadlocal.address.p0(ptr @cirka.xargs)"
            ));
        }
        words = k + 1;
        let v = a.split_once(' ').map_or("", |(_, v)| v);
        stores.push(format!(
            "{tmp}.x{k} = getelementptr inbounds i8, ptr {tmp}.xa, i64 {}",
            8 * k
        ));
        stores.push(format!("store {} {v}, ptr {tmp}.x{k}, align 8", ty_of(a)));
    }
    (stores, regs.join(", "), words)
}

/// The parameters (`"ty name"`) of a `tailcc` function returning `ret` in
/// the unwinding mode (BUG-0065): the list of those passed in registers,
/// the loads of the others from the overflow area (lines, without the
/// indentation: the first instructions of the function, before a call can
/// reuse the area), and the number of words of the area used.
fn split_params(arg_regs: ArgRegs, params: &[String], ret: &str) -> (String, Vec<String>, usize) {
    let tys: Vec<&str> = params.iter().map(|p| ty_of(p)).collect();
    let mut loads = Vec::new();
    let mut regs = Vec::new();
    let mut words = 0;
    for (p, place) in params.iter().zip(arg_places_in(arg_regs, &tys, ret)) {
        let Some(k) = place else {
            regs.push(p.as_str());
            continue;
        };
        if words == 0 {
            loads.push(
                "%xin.xa = call ptr @llvm.threadlocal.address.p0(ptr @cirka.xargs)".to_string(),
            );
        }
        words = k + 1;
        let (ty, x) = p.split_once(' ').unwrap_or((p, ""));
        loads.push(format!(
            "%xin.x{k} = getelementptr inbounds i8, ptr %xin.xa, i64 {}",
            8 * k
        ));
        loads.push(format!("{x} = load {ty}, ptr %xin.x{k}, align 8"));
    }
    (regs.join(", "), loads, words)
}

/// Lines with the indentation of instructions.
fn indented(lines: &[String]) -> String {
    lines.iter().map(|l| format!("  {l}\n")).collect()
}

fn header_word(rc: i32, tag: u32, nptr: usize, kind: u8) -> u64 {
    (rc as u32 as u64)
        | ((tag as u64 & 0xffff) << 32)
        | ((nptr as u64 & 0xff) << 48)
        | ((kind as u64) << 56)
}

/// The alignment of a static object of `size` bytes: the smallest power of
/// two that holds it, from a word to a cache line. An object of up to 64
/// bytes then never spans two cache lines (a 16-byte object at an address
/// of 8 mod 16 may), and a larger one spans the fewest (FEAT-1030).
fn static_align(size: usize) -> usize {
    size.next_power_of_two().clamp(8, 64)
}

fn esc_bytes(b: &[u8]) -> String {
    let mut s = String::new();
    for &c in b {
        if (0x20..0x7f).contains(&c) && c != b'"' && c != b'\\' {
            s.push(c as char);
        } else {
            let _ = write!(s, "\\{c:02X}");
        }
    }
    s
}

/// The runtime's block of thread-local state (`cirka_tls_block`,
/// 05-runtime.md §9.2) as the generated code reads it (FEAT-1027): the free
/// list of each size class (8 bytes per class of 8 bytes, from offset 0),
/// the counters of allocations and frees, the most live objects, the flag
/// of inline frees and the address of `errno`. The runtime's unit test
/// `tls::tests::generated_code_offsets` checks the same numbers.
const TLS_ALLOCS: usize = 256;
const TLS_FREES: usize = 264;
const TLS_MAX_LIVE: usize = 272;
const TLS_FREE_FAST: usize = 296;
const TLS_ERRNO_AT: usize = 336;
/// The largest object of the free lists (`alloc::MAX_SMALL`).
const MAX_SMALL: usize = 256;

/// Runtime functions and their LLVM signatures.
const RUNTIME_DECLS: &[(&str, &str)] = &[
    (
        "cirka_alloc",
        "noalias nonnull ptr @cirka_alloc(i64) nounwind",
    ),
    ("cirka_free_object", "void @cirka_free_object(ptr)"),
    ("cirka_free_raw", "void @cirka_free_raw(ptr)"),
    ("cirka_dup", "void @cirka_dup(ptr)"),
    ("cirka_drop", "void @cirka_drop(ptr)"),
    ("cirka_dec_ref_slow", "void @cirka_dec_ref_slow(ptr)"),
    ("cirka_drop_reuse", "ptr @cirka_drop_reuse(ptr)"),
    ("cirka_force", "ptr @cirka_force(ptr)"),
    ("cirka_mk_pap", "ptr @cirka_mk_pap(ptr, i64, ptr)"),
    (
        "cirka_panic",
        "void @cirka_panic(ptr, i64) cold noreturn nounwind",
    ),
    ("cirka_bytes_new", "ptr @cirka_bytes_new(i64)"),
    ("cirka_array_new", "ptr @cirka_array_new(i64, ptr)"),
    ("cirka_array_unique", "ptr @cirka_array_unique(ptr)"),
    ("cirka_bytes_unique", "ptr @cirka_bytes_unique(ptr)"),
    ("cirka_bytes_resize", "ptr @cirka_bytes_resize(ptr, i64)"),
    ("cirka_cycle_candidate", "void @cirka_cycle_candidate(ptr)"),
    ("cirka_cycles_enable", "void @cirka_cycles_enable()"),
    ("cirka_mark_shared", "void @cirka_mark_shared(ptr)"),
    ("cirka_callback_new", "i64 @cirka_callback_new(ptr, ptr)"),
    (
        "llvm.fptosi.sat.i64.f64",
        "i64 @llvm.fptosi.sat.i64.f64(double)",
    ),
    ("llvm.sqrt.f64", "double @llvm.sqrt.f64(double)"),
    ("llvm.fabs.f64", "double @llvm.fabs.f64(double)"),
    ("llvm.floor.f64", "double @llvm.floor.f64(double)"),
    ("llvm.ceil.f64", "double @llvm.ceil.f64(double)"),
    ("llvm.trunc.f64", "double @llvm.trunc.f64(double)"),
    // The inline byte operations (FEAT-0097). A program's own declaration
    // of `memcmp` / `memchr` (FFI) gives way to these, of the C signature.
    (
        "llvm.memmove.p0.p0.i64",
        "void @llvm.memmove.p0.p0.i64(ptr, ptr, i64, i1)",
    ),
    ("memcmp", "i32 @memcmp(ptr, ptr, i64)"),
    ("memchr", "ptr @memchr(ptr, i32, i64)"),
    // The lane of the first match of the inline byte search (FEAT-1019).
    ("llvm.cttz.i16", "i16 @llvm.cttz.i16(i16, i1)"),
    ("llvm.cttz.i32", "i32 @llvm.cttz.i32(i32, i1)"),
    // The thread's runtime block (FEAT-1027).
    (
        "llvm.threadlocal.address.p0",
        "ptr @llvm.threadlocal.address.p0(ptr)",
    ),
];

/// The runtime's functions for exceptions in a program that unwinds them
/// (05-runtime.md §6.2, 6.3), and the unwinder's.
const UNWIND_DECLS: &[&str] = &[
    "void @cirka_exception_enable() nounwind",
    "ptr @cirka_exception_begin(ptr) nounwind",
    "ptr @cirka_exception_take(ptr) nounwind",
    "void @cirka_exception_pend(ptr) nounwind",
    "ptr @cirka_exception_pending() nounwind",
    "ptr @cirka_exception_take_pending() nounwind",
    "i64 @cirka_uncaught(ptr) nounwind",
    "void @cirka_uncaught_exit(ptr) cold noreturn nounwind",
    "void @cirka_exception_fatal(i32) cold noreturn nounwind",
    "i32 @cirka_personality(i32, i32, i64, ptr, ptr) nounwind",
    "i32 @_Unwind_RaiseException(ptr)",
];

/// `raise` in a program that does not unwind exceptions (05-runtime.md
/// §6.1).
const ABORT_DECLS: &[&str] = &["void @cirka_raise_abort(ptr) cold noreturn nounwind"];

/// The runtime's entries that the C entries of exports call (ADR-248).
const EXPORT_DECLS: &[&str] = &[
    "ptr @cirka_export_enter(ptr) nounwind",
    "void @cirka_export_leave(ptr) nounwind",
    "void @cirka_export_uncaught(ptr, ptr) cold noreturn nounwind",
];

/// The symbols that a generated module defines itself, besides the C
/// entries of its exports and its internal ones (`cirka_main`, the
/// library's set-up, the thread block, the uncaught-exception hook's).
const MODULE_DEFS: &[&str] = &[
    "cirka_main",
    "cirka_call_1",
    "cirka_module_init",
    "cirka_tls_addr",
    "cirka_tls_block",
    "cirka_exception_hook",
    "cirka_uncaught_nested",
];

/// The C symbols that a generated module declares or defines: the
/// runtime's functions it calls, those of the C library it calls inline
/// (`memcmp`, `memchr`), the unwinder's and its own (LLVM's intrinsics
/// are not C symbols). The front ends refuse to export a function by one
/// of them (spec-v0.1.1.md §1.1, E1274): the module would define it twice.
/// The resolver keeps a copy (`cirkalang_resolve::GENERATED_SYMBOLS`), so
/// that the front end does not depend on this crate; a test in
/// tests/workspace.rs keeps the two in step.
pub fn module_symbols() -> Vec<&'static str> {
    fn named(decl: &'static str) -> Option<&'static str> {
        let rest = &decl[decl.find('@')? + 1..];
        Some(&rest[..rest.find('(')?])
    }
    RUNTIME_DECLS
        .iter()
        .map(|(n, _)| *n)
        .chain(
            UNWIND_DECLS
                .iter()
                .chain(ABORT_DECLS)
                .chain(EXPORT_DECLS)
                .filter_map(|d| named(d)),
        )
        .chain(MODULE_DEFS.iter().copied())
        .filter(|n| !n.starts_with("llvm."))
        .collect()
}

struct Gen<'m> {
    m: &'m Module,
    opts: Options,
    /// The target (`--target`, ADR-242).
    target: &'static Target,
    /// The argument registers of its `tailcc` convention.
    regs: ArgRegs,
    /// Whether the arguments of `tailcc` calls past the registers go to
    /// the thread's overflow area (`@cirka.xargs`) instead of the stack:
    /// in the unwinding mode (BUG-0065); always on Microsoft x64,
    /// where LLVM cannot make a guaranteed tail call that moves the
    /// return address (a callee with more stack arguments than its
    /// caller; ADR-243); and always on AArch64, where LLVM lowers a tail
    /// call from a `tailcc` function with stack arguments to a C function
    /// as a sibling call that never pops them, and its caller, which
    /// expects them popped, moves its stack pointer by their size
    /// (BUG-0329, ADR-389). No `tailcc` function then takes stack
    /// arguments.
    overflow: bool,
    out: String,
    globals: String,
    strings: HashMap<Vec<u8>, String>,
    panics: HashMap<String, (String, usize)>,
    statics: HashMap<(u32, u32), String>,
    /// The globals that are static constructor objects (FEAT-1006).
    static_globals: HashMap<String, StaticCon>,
    /// Closure entry stubs: (function, number of captured values).
    clo_stubs: BTreeSet<(String, usize)>,
    thunk_stubs: BTreeMap<String, ()>,
    funcs: HashMap<&'m str, &'m Function>,
    externs: BTreeMap<String, String>,
    label_counter: usize,
    /// Whether a function reads the runtime's thread block: the block is
    /// declared only then (BUG-0044).
    uses_tls: bool,
    /// Whether the program unwinds exceptions (`Module::catches`,
    /// 05-runtime.md §6.1): otherwise the code is that of a program
    /// without exceptions, where an error ends the program.
    unwinding: bool,
    /// The functions that may raise (`unwind::may_raise`; none unless
    /// unwinding).
    raising: HashSet<&'m str>,
    /// The words of the thread's overflow area of arguments that the
    /// functions use (BUG-0065): the area is defined only when some do.
    xargs: usize,
}

/// TBAA access tags (metadata emitted by `entry_and_cafs`).
const TBAA_HEADER: &str = ", !tbaa !5";
const TBAA_FIELD: &str = ", !tbaa !6";
/// Elements of arrays and byte arrays (after the length word).
const TBAA_ELEM: &str = ", !tbaa !8";

/// Generates the LLVM IR text of a whole program for the default target
/// (x86_64-unknown-linux-gnu).
pub fn emit(m: &Module, opts: Options) -> String {
    generate(m, opts, target::default_target())
}

/// A feature of a program that the code generator cannot generate for a
/// target yet (FEAT-0053, FEAT-0054): the program is rejected rather than
/// compiled to wrong code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported {
    /// The triple of the target.
    pub target: &'static str,
    /// What is not supported, and where.
    pub feature: String,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "target `{}`: {} is not supported yet (a limit of the code generator \
             for this target, not an error in the program)",
            self.target, self.feature
        )
    }
}

/// The features of `m` that the code generator cannot generate for the
/// target `t` yet (07-backend.md §6): none for x86_64-unknown-linux-gnu.
/// - C structs and unions passed or returned by value, except on x86-64
///   System V: the FFI lowers them as System V classifies them, which
///   Microsoft x64 and AAPCS64 do not. The same for the C functions of
///   exports (08-ffi.md §10.2), whose entries lower them alike.
/// - C callbacks on AArch64: the runtime's callback stubs pass the
///   environment in R10 (x86-64), and the `nest` register of AArch64 is
///   X18, which Apple's platform reserves. An export has no stub and no
///   environment: it is not concerned.
/// - Caught exceptions (the unwinding mode) on Windows: the runtime
///   unwinds with the Itanium ABI (`_Unwind_RaiseException`), not SEH.
///   The entry of an export catches only in that mode, so an export
///   whose handler may raise is covered by the same rule (outside it, a
///   raise ends the process in `cirka_raise_abort`, as in a callback).
/// - C `long` where it is 32 bits (LLP64, Windows): the frontends lower
///   `CLong` and `CULong` as 64-bit integers (and aCHC's `CWchar` as a
///   signed 32-bit one, where Windows's `wchar_t` is 16 bits and
///   unsigned), so every declaration that they record in
///   `Module::c_long_uses` is refused there (BUG-0200).
pub fn check_target(m: &Module, opts: Options, t: &'static Target) -> Vec<Unsupported> {
    let mut out = Vec::new();
    let mut unsupported = |feature: String| {
        out.push(Unsupported {
            target: t.triple,
            feature,
        })
    };
    for e in &m.externs {
        let Some(sig) = &e.c_sig else { continue };
        // An address (`addr`) makes no call: its signature is not lowered
        // into a call or a definition.
        let agg = sig.ret.is_agg() || sig.params.iter().any(|p| p.is_agg());
        if agg && t.c_abi != target::CAbi::SysV64 && e.kind != ExternKind::Addr {
            unsupported(format!(
                "extern `{}`: a C struct or union passed or returned by value \
                 (the {} C convention)",
                e.name,
                t.c_abi.name()
            ));
        }
        if matches!(e.kind, ExternKind::Callback(_)) && t.arch == target::Arch::Aarch64 {
            unsupported(format!(
                "extern `{}`: a C callback (AArch64 callback stubs)",
                e.name
            ));
        }
    }
    // The C function of an export lowers its signature as a callback's
    // trampoline does (`ffi::trampoline`).
    for x in &m.exports {
        let sig = &x.c_sig;
        let agg = sig.ret.is_agg() || sig.params.iter().any(|p| p.is_agg());
        if agg && t.c_abi != target::CAbi::SysV64 {
            unsupported(format!(
                "export `{}`: a C struct or union passed or returned by value \
                 (the {} C convention)",
                x.symbol,
                t.c_abi.name()
            ));
        }
    }
    if t.data_model == target::DataModel::Llp64 {
        for u in &m.c_long_uses {
            let (ours, c) = match u.c {
                CModelInt::Long => (64, "C `long` or `unsigned long` (32 bits on this target)"),
                CModelInt::WChar => (32, "C `wchar_t` (16 bits and unsigned on this target)"),
            };
            unsupported(format!("{}: `{}` ({ours} bits) for {c}", u.what, u.ty));
        }
    }
    if t.os != target::Os::Linux && opts.library {
        unsupported(
            "a library (`--emit=obj|staticlib|cdylib` in library mode; \
             libraries are made for x86_64-unknown-linux-gnu only)"
                .to_string(),
        );
    }
    if t.os == target::Os::Windows && (m.catches() || opts.unwind) {
        unsupported(
            "catching exceptions (the unwinding mode of `catch` or `--unwind`, \
             which needs Windows unwinding)"
                .to_string(),
        );
    }
    out
}

/// Generates the LLVM IR text of a whole program for the target `t`, or
/// the features of the program it does not support yet
/// ([`check_target`]). For x86_64-unknown-linux-gnu the text is that of
/// [`emit`].
pub fn emit_for(m: &Module, opts: Options, t: &'static Target) -> Result<String, Vec<Unsupported>> {
    let errs = check_target(m, opts, t);
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(generate(m, opts, t))
}

/// The lines that name the target at the top of the module. Those of
/// x86_64-unknown-linux-gnu are the triple alone, as before targets
/// (clang supplies the data layout); the others also give the data
/// layout, which clang checks against its own.
fn target_lines(t: &Target) -> String {
    if t.is_default() {
        format!("target triple = \"{}\"\n\n", t.llvm_triple)
    } else {
        format!(
            "target datalayout = \"{}\"\ntarget triple = \"{}\"\n\n",
            t.data_layout, t.llvm_triple
        )
    }
}

/// The attributes a target needs on every function, each with a leading
/// space: unwind tables (`uwtable`), and a frame record in X29
/// (`"frame-pointer"="non-leaf"`) on Apple's AArch64, whose ABI requires
/// it. Empty on the other targets, whose text is unchanged.
///
/// No `uwtable` on Microsoft x64 for now (BUG-0159, ADR-243): with it,
/// clang-23 fails on some thunk stubs (`f$thk`, a C call of a `tailcc`
/// function that it turns into a tail jump) with "Missing
/// .seh_endepilogue". Without it, the `nounwind` functions get no SEH
/// unwind data: a debugger or a crash dump cannot walk through their
/// frames, and an SEH exception (an access violation, the stack's guard
/// page) cannot be dispatched through them to a handler, so the process
/// ends without one. The Windows runtime (FEAT-0054) restores it.
fn target_fn_attrs(t: &Target) -> (&'static str, &'static str) {
    let uw = "";
    let fp = if t.c_abi == target::CAbi::DarwinAarch64 {
        " \"frame-pointer\"=\"non-leaf\""
    } else {
        ""
    };
    (uw, fp)
}

/// The reference to the attribute group `#8` of [`target_fn_attrs`], for
/// the functions without another group, with a leading space; empty when
/// the target needs none.
fn target_group(t: &Target) -> &'static str {
    match target_fn_attrs(t) {
        ("", "") => "",
        _ => " #8",
    }
}

/// [`emit`] for the target `target`, whose features the caller checked.
fn generate(m: &Module, opts: Options, target: &'static Target) -> String {
    let mut g = Gen {
        m,
        opts,
        target,
        regs: ArgRegs::of(target),
        overflow: m.catches()
            || opts.unwind
            || matches!(
                target.c_abi,
                target::CAbi::Win64 | target::CAbi::DarwinAarch64
            ),
        out: String::new(),
        globals: String::new(),
        strings: HashMap::new(),
        panics: HashMap::new(),
        statics: HashMap::new(),
        static_globals: m.static_globals(),
        clo_stubs: BTreeSet::new(),
        thunk_stubs: BTreeMap::new(),
        funcs: m.funcs.iter().map(|f| (f.name.as_str(), f)).collect(),
        externs: BTreeMap::new(),
        label_counter: 0,
        uses_tls: false,
        unwinding: m.catches() || opts.unwind,
        raising: HashSet::new(),
        xargs: 0,
    };
    if g.unwinding {
        let r = cirka_mir::unwind::may_raise(m);
        g.raising = m
            .funcs
            .iter()
            .zip(r)
            .filter(|(_, r)| *r)
            .map(|(f, _)| f.name.as_str())
            .collect();
    }
    // One declaration per C symbol (08-ffi.md §7.2): the first call's,
    // else an address's (a function with its signature, or data).
    for addr in [false, true] {
        for e in &m.externs {
            let sym = e.symbol();
            if RUNTIME_DECLS.iter().any(|(n, _)| *n == sym) || g.externs.contains_key(sym) {
                continue;
            }
            let decl = match (&e.kind, &e.c_sig) {
                (ExternKind::Call, Some(c)) if !addr => {
                    ffi::declaration(m.ctypes(), target.c_abi, sym, c)
                }
                (ExternKind::Call, None) if !addr => {
                    let params: Vec<&str> = e.params.iter().map(|p| llty(p.0)).collect();
                    format!(
                        "declare {} @{sym}({})",
                        e.ret.map(llty).unwrap_or("void"),
                        params.join(", ")
                    )
                }
                (ExternKind::Addr, Some(c)) if addr => {
                    ffi::declaration(m.ctypes(), target.c_abi, sym, c)
                }
                (ExternKind::Addr, None) if addr => format!("@{sym} = external global i8"),
                _ => continue,
            };
            g.externs.insert(sym.to_string(), decl);
        }
    }
    for f in &m.funcs {
        g.function(f);
    }
    for e in &m.externs {
        if let (ExternKind::Callback(h), Some(sig)) = (&e.kind, &e.c_sig) {
            let hf = g.funcs[h.as_str()];
            let (t, words) = ffi::trampoline(
                m.ctypes(),
                target,
                ffi::Entry::Callback {
                    name: &e.name,
                    dup_env: hf.params[0].own == Own::Owned,
                },
                sig,
                &mangle(h),
                llty(hf.ret),
                g.raising.contains(h.as_str()),
                g.overflow,
            );
            g.xargs = g.xargs.max(words);
            g.out.push_str(&t);
        }
    }
    // The C entries of the exports (08-ffi.md §10, ADR-248).
    for x in &m.exports {
        let hf = g.funcs[x.handler.as_str()];
        let (t, words) = ffi::trampoline(
            m.ctypes(),
            target,
            ffi::Entry::Export { symbol: &x.symbol },
            &x.c_sig,
            &mangle(&x.handler),
            llty(hf.ret),
            g.raising.contains(x.handler.as_str()),
            g.overflow,
        );
        g.xargs = g.xargs.max(words);
        g.out.push_str(&t);
        g.globals.push_str(&ffi::export_name(&x.symbol));
    }
    for gl in &m.globals {
        if !g.static_globals.contains_key(&gl.name) {
            g.thunk_stubs.insert(gl.init.clone(), ());
        }
    }
    let clo: Vec<(String, usize)> = g.clo_stubs.iter().cloned().collect();
    for (f, ncap) in clo {
        g.closure_stub(&f, ncap);
    }
    let thk: Vec<String> = g.thunk_stubs.keys().cloned().collect();
    for f in thk {
        g.thunk_stub(&f);
    }
    for n in 1..=MAX_CLOSURE_ARITY {
        g.apply_helper(n);
    }
    g.entry_and_cafs();
    // Outside Linux the module defines the runtime's thread block and
    // gives the runtime its address (ADR-260): Mach-O and COFF have no
    // local-exec model for the runtime's own definition.
    let own_block = module_defines_tls_block(target, opts);
    if own_block {
        g.uses_tls = true;
        g.out.push_str(TLS_ADDR_FN);
    }

    let mut s = String::new();
    s.push_str("; generated by cirka-codegen-llvm\n");
    s.push_str(&target_lines(target));
    for (_, d) in RUNTIME_DECLS {
        let _ = writeln!(s, "declare {d}");
    }
    let exc = if g.unwinding {
        UNWIND_DECLS
    } else {
        ABORT_DECLS
    };
    for d in exc {
        let _ = writeln!(s, "declare {d}");
    }
    // Only with exports: a program without them keeps its IR (ADR-248).
    if !m.exports.is_empty() {
        for d in EXPORT_DECLS {
            let _ = writeln!(s, "declare {d}");
        }
    }
    for d in g.externs.values() {
        let _ = writeln!(s, "{d}");
    }
    // Defined by the runtime in the executable's TLS segment (local-exec).
    // Declared only when used: an unused hidden declaration becomes an
    // undefined symbol without the TLS type, which GNU ld rejects against
    // the runtime's definition (BUG-0044).
    if own_block {
        let _ = writeln!(
            s,
            "@cirka_tls_block = hidden thread_local global [{TLS_BLOCK_SIZE} x i8] zeroinitializer, align 64"
        );
    } else if g.uses_tls {
        s.push_str(if opts.library {
            LIBRARY_TLS_BLOCK
        } else {
            "@cirka_tls_block = external hidden thread_local(localexec) global [0 x i8], align 64\n"
        });
    }
    // The arguments of `tailcc` calls past the registers (BUG-0065).
    if g.xargs > 0 {
        let _ = writeln!(
            s,
            "@cirka.xargs = internal {} global [{} x i64] zeroinitializer, align 8",
            tls_attr(opts, target),
            g.xargs
        );
    }
    s.push('\n');
    s.push_str(&g.globals);
    s.push('\n');
    s.push_str(&g.out);
    s
}

/// The runtime's thread block in library mode (ADR-237): local-dynamic,
/// which a shared object allows (local-exec does not); the runtime's own
/// definition stays in its `.tbss`.
const LIBRARY_TLS_BLOCK: &str =
    "@cirka_tls_block = external hidden thread_local(localdynamic) global [0 x i8], align 64\n";

/// The TLS model of the module's own thread-local data: on Linux
/// local-exec in an executable, local-dynamic in a library (ADR-237);
/// elsewhere the target's default (Mach-O thread-local variables, COFF
/// TLS; ADR-260).
fn tls_attr(opts: Options, target: &Target) -> &'static str {
    if target.os != target::Os::Linux {
        "thread_local"
    } else if opts.library {
        "thread_local(localdynamic)"
    } else {
        "thread_local(localexec)"
    }
}

/// The size of the runtime's thread block (`size_of::<cirka_rt::tls::Tls>()`,
/// the same on every 64-bit target): the module defines the block outside
/// Linux (ADR-260). The runtime's unit test `tls::tests::block_size`
/// checks the same number.
pub const TLS_BLOCK_SIZE: usize = 624;

/// Whether the module defines the runtime's thread block and
/// `cirka_tls_addr` (ADR-260): an executable outside Linux. On Linux the
/// runtime defines it in its `.tbss`, and a library declares it (ADR-237);
/// libraries outside Linux are refused ([`check_target`]).
fn module_defines_tls_block(target: &Target, opts: Options) -> bool {
    target.os != target::Os::Linux && !opts.library
}

/// The address of the calling thread's block for the runtime, which reads
/// the block only through it in a library (ADR-237) and outside Linux
/// (ADR-260).
const TLS_ADDR_FN: &str = concat!(
    "define hidden ptr @cirka_tls_addr() nounwind {\nentry:\n",
    "  %p = call ptr @llvm.threadlocal.address.p0(ptr @cirka_tls_block)\n",
    "  ret ptr %p\n}\n",
);

/// A field `var` (field `field` of the object being dropped) whose own
/// fields `fields` (of constructor `ctor`) were dup'ed as `dups`: the
/// nested level of a drop specialization (BUG-0346).
struct SpecField {
    field: u32,
    var: Var,
    ctor: CtorRef,
    fields: Vec<u32>,
    dups: Vec<Var>,
}

/// Emission state of one function body.
struct FnCtx<'a> {
    f: &'a Function,
    body: String,
    tmp: usize,
    /// Current LLVM block label.
    cur: String,
    /// phi incoming values per MIR block: (value list, predecessor label).
    phis: HashMap<usize, Vec<(Vec<String>, String)>>,
    tokens: HashSet<Var>,
    /// Variables bound to a static global (FEAT-1006): already values, so
    /// their `force` is a copy.
    static_objs: HashSet<Var>,
    /// Self tail calls turned into jumps to the loop header: (arguments,
    /// predecessor label).
    self_tail: Vec<(Vec<String>, String)>,
    /// The cleanup sets of the function's raising positions (06-ir.md
    /// §2.5; empty unless the program unwinds exceptions).
    cleanups: cirka_mir::unwind::Cleanups,
    /// The MIR position (block, instruction) being emitted.
    pos: (usize, usize),
    /// The cleanup landing pads (one per set) and their labels, emitted at
    /// the end of the function.
    pads: Vec<(Vec<Held>, String)>,
    /// Whether the function has a landing pad (it then names the
    /// personality routine).
    has_pad: bool,
    /// The stack slots (`alloca` in the entry block) that calls of
    /// functions returning through `sret` write their results to: (struct
    /// type, name), one per type (BUG-0213).
    sret_slots: Vec<(String, String)>,
}

impl FnCtx<'_> {
    /// A context for a stub or helper (no MIR positions).
    fn stub(f: &Function) -> FnCtx<'_> {
        FnCtx {
            f,
            body: String::new(),
            tmp: 0,
            cur: "entry".into(),
            phis: HashMap::new(),
            tokens: HashSet::new(),
            static_objs: HashSet::new(),
            self_tail: Vec::new(),
            cleanups: HashMap::new(),
            pos: (usize::MAX, 0),
            pads: Vec::new(),
            has_pad: false,
            sret_slots: Vec::new(),
        }
    }

    /// The stack slot for the results of a call returning the struct `st`
    /// through `sret`. Calls share the slot of their type: the results are
    /// loaded right after each call.
    fn sret_slot(&mut self, st: &str) -> String {
        if let Some((_, s)) = self.sret_slots.iter().find(|(t, _)| t == st) {
            return s.clone();
        }
        let s = format!("%sret.slot{}", self.sret_slots.len());
        self.sret_slots.push((st.to_string(), s.clone()));
        s
    }

    /// The `alloca`s of the stack slots, as lines of the entry block.
    fn sret_allocas(&self) -> String {
        self.sret_slots
            .iter()
            .map(|(t, s)| format!("  {s} = alloca {t}\n"))
            .collect()
    }

    /// What the frame holds where the instruction being emitted may raise
    /// (nothing at other instructions).
    fn held(&self) -> Vec<Held> {
        self.cleanups.get(&self.pos).cloned().unwrap_or_default()
    }

    fn t(&mut self) -> String {
        self.tmp += 1;
        format!("%t{}", self.tmp)
    }
    fn line(&mut self, s: &str) {
        self.body.push_str("  ");
        self.body.push_str(s);
        self.body.push('\n');
    }
    fn label(&mut self, l: &str) {
        let _ = writeln!(self.body, "{l}:");
        self.cur = l.to_string();
    }
}

fn var(v: Var) -> String {
    format!("%v{}", v.0)
}

/// The personality clause of a function with landing pads.
fn personality(has_pad: bool) -> &'static str {
    if has_pad {
        " personality ptr @cirka_personality"
    } else {
        ""
    }
}

fn bb_label(i: usize) -> String {
    format!("bb{i}")
}

impl<'m> Gen<'m> {
    fn fresh_label(&mut self, hint: &str) -> String {
        self.label_counter += 1;
        format!("{hint}{}", self.label_counter)
    }

    /// The static BYTES object of a string literal. Static objects (string
    /// literals, fieldless constructors, static globals) have reference
    /// count 0 and nothing writes them (`dup` / `drop` and the runtime
    /// leave count 0 alone, the cycle checker never colors them), so they
    /// are LLVM constants: their lengths, bytes and tags fold into the
    /// code that reads them (FEAT-1020).
    fn string_obj(&mut self, b: &[u8]) -> String {
        if let Some(n) = self.strings.get(b) {
            return n.clone();
        }
        let name = format!("@str.{}", self.strings.len());
        let len = b.len();
        let _ = writeln!(
            self.globals,
            "{name} = private constant {{ i64, i64, [{len} x i8] }} {{ i64 {}, i64 {len}, [{len} x i8] c\"{}\" }}, align {}",
            header_word(0, 0, 0, kind::BYTES),
            esc_bytes(b),
            static_align(16 + len)
        );
        self.strings.insert(b.to_vec(), name.clone());
        name
    }

    fn panic_msg(&mut self, msg: &str) -> (String, usize) {
        if let Some(p) = self.panics.get(msg) {
            return p.clone();
        }
        let name = format!("@panic.{}", self.panics.len());
        let len = msg.len();
        let _ = writeln!(
            self.globals,
            "{name} = private constant [{len} x i8] c\"{}\"",
            esc_bytes(msg.as_bytes())
        );
        self.panics.insert(msg.to_string(), (name.clone(), len));
        (name, len)
    }

    fn static_con(&mut self, c: CtorRef) -> String {
        if let Some(n) = self.statics.get(&(c.ty, c.ctor)) {
            return n.clone();
        }
        let name = format!("@con.{}.{}", c.ty, c.ctor);
        let _ = writeln!(
            self.globals,
            "{name} = private constant i64 {}, align 8",
            header_word(0, self.m.ctor(c).tag, 0, kind::CON)
        );
        self.statics.insert((c.ty, c.ctor), name.clone());
        name
    }

    fn operand(&mut self, o: &Operand) -> String {
        match o {
            Operand::Var(v) => var(*v),
            Operand::Const(Const::Int(i, _)) => i.to_string(),
            Operand::Const(Const::Float(x)) => format!("0x{:016X}", x.to_bits()),
            Operand::Const(Const::Str(b)) => self.string_obj(b),
        }
    }

    fn operand_ty(f: &Function, o: &Operand) -> Ty {
        match o {
            Operand::Var(v) => f.ty(*v),
            Operand::Const(c) => c.ty(),
        }
    }

    fn typed_args(&mut self, f: &Function, args: &[Operand], tys: Option<&[Ty]>) -> String {
        self.typed_arg_list(f, args, tys).join(", ")
    }

    fn typed_arg_list(
        &mut self,
        f: &Function,
        args: &[Operand],
        tys: Option<&[Ty]>,
    ) -> Vec<String> {
        let mut parts = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let t = tys
                .and_then(|t| t.get(i).copied())
                .unwrap_or_else(|| Self::operand_ty(f, a));
            parts.push(format!("{} {}", llty(t), self.operand(a)));
        }
        parts
    }

    /// The struct type of the results of `g` when it returns them through
    /// an explicit `sret` pointer ([`needs_sret`], BUG-0213).
    fn sret_ty(&self, g: &Function) -> Option<String> {
        (g.is_multi() && needs_sret(self.target, &g.rets)).then(|| ret_llty(g))
    }

    /// The LLVM result type of the definition and the calls of `g`: `void`
    /// when it returns through `sret`, else [`ret_llty`].
    fn ret_ty(&self, g: &Function) -> String {
        if self.sret_ty(g).is_some() {
            "void".to_string()
        } else {
            ret_llty(g)
        }
    }

    /// A `musttail` call of the function `func` with the same results as
    /// the function being emitted, and the return of its results. A
    /// function returning through `sret` passes its own result pointer on
    /// (LangRef allows `sret` in a `musttail` call of `tailcc`).
    fn musttail_call(&mut self, c: &mut FnCtx<'_>, func: &str, args: &[Operand]) {
        let g = self.funcs[func];
        let tys = g.param_tys();
        let rt = self.ret_ty(g);
        let mut a = Vec::new();
        if let Some(st) = self.sret_ty(g) {
            a.push(format!("ptr sret({st}) {SRET}"));
        }
        a.extend(self.typed_arg_list(c.f, args, Some(&tys)));
        let a = self.pass_args(c, &a, &rt);
        let callee = mangle(func);
        if rt == "void" {
            c.line(&format!("musttail call tailcc void {callee}({a})"));
            c.line("ret void");
        } else {
            let r = c.t();
            c.line(&format!("{r} = musttail call tailcc {rt} {callee}({a})"));
            c.line(&format!("ret {rt} {r}"));
        }
    }

    /// The arguments (`"ty value"`) of a `tailcc` call of a function
    /// returning `ret`, emitted next: with the overflow area
    /// ([`Gen::overflow`]), the stores of those past the registers into it (`split_args`,
    /// BUG-0065). Returns the arguments of the call.
    fn pass_args(&mut self, c: &mut FnCtx<'_>, args: &[String], ret: &str) -> String {
        if !self.overflow || !overflows(self.regs, args, ret) {
            return args.join(", ");
        }
        let tmp = c.t();
        let (stores, regs, words) = split_args(self.regs, args, ret, &tmp);
        for l in &stores {
            c.line(l);
        }
        self.xargs = self.xargs.max(words);
        regs
    }

    /// The parameters (`"ty name"`) of a `tailcc` function returning `ret`:
    /// the list of the definition's, and with the overflow area
    /// ([`Gen::overflow`]) the loads of those past the registers from it, which begin the
    /// function (`split_params`, BUG-0065).
    fn take_params(&mut self, params: &[String], ret: &str) -> (String, String) {
        if !self.overflow {
            return (params.join(", "), String::new());
        }
        let (regs, loads, words) = split_params(self.regs, params, ret);
        self.xargs = self.xargs.max(words);
        (regs, indented(&loads))
    }

    /// [`Self::pass_args`] for the stubs and helpers written as text: the
    /// stores as indented lines, and the arguments of the call.
    fn pass_args_text(&mut self, args: &[String], ret: &str, tmp: &str) -> (String, String) {
        if !self.overflow || !overflows(self.regs, args, ret) {
            return (String::new(), args.join(", "));
        }
        let (stores, regs, words) = split_args(self.regs, args, ret, tmp);
        self.xargs = self.xargs.max(words);
        (indented(&stores), regs)
    }

    fn gep(c: &mut FnCtx<'_>, base: &str, off: usize) -> String {
        if off == 0 {
            return base.to_string();
        }
        let p = c.t();
        c.line(&format!(
            "{p} = getelementptr inbounds i8, ptr {base}, i64 {off}"
        ));
        p
    }

    fn emit_dup(&mut self, c: &mut FnCtx<'_>, o: &str) {
        if self.opts.debug_rt {
            c.line(&format!("call void @cirka_dup(ptr {o})"));
            return;
        }
        let rc = c.t();
        let zero = c.t();
        let pos = c.t();
        let (live, inc, atom, done) = (
            self.fresh_label("dup.live"),
            self.fresh_label("dup.inc"),
            self.fresh_label("dup.atomic"),
            self.fresh_label("dup.done"),
        );
        c.line(&format!(
            "{rc} = load atomic i32, ptr {o} unordered, align 8{TBAA_HEADER}"
        ));
        // A static object (`rc` 0) needs nothing. It is tested before the
        // fast path, so that it jumps forward within the hot code instead
        // of to a cold block and back (FEAT-1017), and without a weight
        // (FEAT-1031): static objects (empty strings, literals, IO tokens,
        // fieldless constructors) are common in many programs, and a cold
        // edge makes LLVM lay out the code after the test for them apart.
        c.line(&format!("{zero} = icmp eq i32 {rc}, 0"));
        c.line(&format!("br i1 {zero}, label %{done}, label %{live}"));
        c.label(&live);
        c.line(&format!("{pos} = icmp sgt i32 {rc}, 0"));
        c.line(&format!(
            "br i1 {pos}, label %{inc}, label %{atom}, !prof !0"
        ));
        c.label(&inc);
        let rc1 = c.t();
        c.line(&format!("{rc1} = add i32 {rc}, 1"));
        c.line(&format!(
            "store atomic i32 {rc1}, ptr {o} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("br label %{done}"));
        // `rc` < 0: shared between threads.
        c.label(&atom);
        c.line(&format!("call void @cirka_dup(ptr {o})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
    }

    /// A fresh object of `size` bytes (the caller writes the header). A
    /// small object is popped from this thread's free list of its size
    /// class inline, counting the allocation as `cirka_alloc` does; an
    /// empty list (the first object of a class, the system allocator: its
    /// lists stay empty) calls `cirka_alloc` (FEAT-1027, 05-runtime.md §3).
    fn alloc_obj(&mut self, c: &mut FnCtx<'_>, size: usize) -> String {
        if self.opts.debug_rt || size > MAX_SMALL {
            let p = c.t();
            c.line(&format!("{p} = call ptr @cirka_alloc(i64 {size})"));
            return p;
        }
        let class = size.max(8).div_ceil(8) - 1;
        let tls = self.tls(c);
        let (hp, h, empty, next, ap, a, a1, q, p) = (
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
        );
        let (pop, call, done) = (
            self.fresh_label("alloc.pop"),
            self.fresh_label("alloc.call"),
            self.fresh_label("alloc.done"),
        );
        c.line(&format!(
            "{hp} = getelementptr inbounds i8, ptr {tls}, i64 {}",
            8 * class
        ));
        c.line(&format!("{h} = load ptr, ptr {hp}, align 8"));
        c.line(&format!("{empty} = icmp eq ptr {h}, null"));
        c.line(&format!(
            "br i1 {empty}, label %{call}, label %{pop}, !prof !1"
        ));
        c.label(&pop);
        c.line(&format!("{next} = load ptr, ptr {h}, align 8"));
        c.line(&format!("store ptr {next}, ptr {hp}, align 8"));
        c.line(&format!(
            "{ap} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_ALLOCS}"
        ));
        c.line(&format!("{a} = load i64, ptr {ap}, align 8"));
        c.line(&format!("{a1} = add i64 {a}, 1"));
        c.line(&format!("store i64 {a1}, ptr {ap}, align 8"));
        c.line(&format!("br label %{done}"));
        c.label(&call);
        c.line(&format!("{q} = call ptr @cirka_alloc(i64 {size})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
        c.line(&format!("{p} = phi ptr [ {h}, %{pop} ], [ {q}, %{call} ]"));
        p
    }

    /// Frees the dead object `o` (not null) of `size` bytes, whose fields
    /// were dropped. A small object goes onto this thread's free list of
    /// its size class inline once the runtime has found the region in use
    /// on this thread (`free_fast`), counting the free as `cirka_free_raw`
    /// does: the frees, and the most live objects before it. Otherwise
    /// `cirka_free_raw` (FEAT-1027, 05-runtime.md §3). The size must be the
    /// one the object was allocated with: a cell of a constructor is
    /// reused only for one of the same size (06-ir.md), and the region
    /// serves every small object while it is in use.
    fn free_obj(&mut self, c: &mut FnCtx<'_>, o: &str, size: usize) {
        if self.opts.debug_rt || size > MAX_SMALL {
            c.line(&format!("call void @cirka_free_raw(ptr {o})"));
            return;
        }
        let class = size.max(8).div_ceil(8) - 1;
        let tls = self.tls(c);
        let (fp, f, on, hp, h, ap, a, np, n, mp, m, live, gt, m1, n1) = (
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
            c.t(),
        );
        let (push, call, done) = (
            self.fresh_label("free.push"),
            self.fresh_label("free.call"),
            self.fresh_label("free.done"),
        );
        c.line(&format!(
            "{fp} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_FREE_FAST}"
        ));
        c.line(&format!("{f} = load i64, ptr {fp}, align 8"));
        c.line(&format!("{on} = icmp ne i64 {f}, 0"));
        c.line(&format!(
            "br i1 {on}, label %{push}, label %{call}, !prof !0"
        ));
        c.label(&push);
        c.line(&format!(
            "{hp} = getelementptr inbounds i8, ptr {tls}, i64 {}",
            8 * class
        ));
        c.line(&format!("{h} = load ptr, ptr {hp}, align 8"));
        c.line(&format!("store ptr {h}, ptr {o}, align 8"));
        c.line(&format!("store ptr {o}, ptr {hp}, align 8"));
        c.line(&format!(
            "{ap} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_ALLOCS}"
        ));
        c.line(&format!("{a} = load i64, ptr {ap}, align 8"));
        c.line(&format!(
            "{np} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_FREES}"
        ));
        c.line(&format!("{n} = load i64, ptr {np}, align 8"));
        c.line(&format!(
            "{mp} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_MAX_LIVE}"
        ));
        c.line(&format!("{m} = load i64, ptr {mp}, align 8"));
        c.line(&format!("{live} = sub i64 {a}, {n}"));
        c.line(&format!("{gt} = icmp sgt i64 {live}, {m}"));
        c.line(&format!("{m1} = select i1 {gt}, i64 {live}, i64 {m}"));
        c.line(&format!("store i64 {m1}, ptr {mp}, align 8"));
        c.line(&format!("{n1} = add i64 {n}, 1"));
        c.line(&format!("store i64 {n1}, ptr {np}, align 8"));
        c.line(&format!("br label %{done}"));
        c.label(&call);
        c.line(&format!("call void @cirka_free_raw(ptr {o})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
    }

    /// The address of this thread's runtime block (FEAT-1027).
    fn tls(&mut self, c: &mut FnCtx<'_>) -> String {
        self.uses_tls = true;
        let t = c.t();
        c.line(&format!(
            "{t} = call ptr @llvm.threadlocal.address.p0(ptr @cirka_tls_block)"
        ));
        t
    }

    fn emit_drop(&mut self, c: &mut FnCtx<'_>, o: &str) {
        if self.opts.debug_rt {
            c.line(&format!("call void @cirka_drop(ptr {o})"));
            return;
        }
        let rc = c.t();
        let zero = c.t();
        let gt1 = c.t();
        let live = self.fresh_label("drop.live");
        let dec = self.fresh_label("drop.dec");
        let slow = self.fresh_label("drop.slow");
        let free = self.fresh_label("drop.free");
        let shared = self.fresh_label("drop.shared");
        let done = self.fresh_label("drop.done");
        c.line(&format!(
            "{rc} = load atomic i32, ptr {o} unordered, align 8{TBAA_HEADER}"
        ));
        // A static object (`rc` 0) needs nothing: tested first and without
        // a weight, as in `emit_dup` (FEAT-1017, FEAT-1031).
        c.line(&format!("{zero} = icmp eq i32 {rc}, 0"));
        c.line(&format!("br i1 {zero}, label %{done}, label %{live}"));
        c.label(&live);
        c.line(&format!("{gt1} = icmp sgt i32 {rc}, 1"));
        c.line(&format!(
            "br i1 {gt1}, label %{dec}, label %{slow}, !prof !0"
        ));
        c.label(&dec);
        let rc1 = c.t();
        c.line(&format!("{rc1} = sub i32 {rc}, 1"));
        c.line(&format!(
            "store atomic i32 {rc1}, ptr {o} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("br label %{done}"));
        c.label(&slow);
        let is1 = c.t();
        c.line(&format!("{is1} = icmp eq i32 {rc}, 1"));
        c.line(&format!("br i1 {is1}, label %{free}, label %{shared}"));
        c.label(&free);
        c.line(&format!("call void @cirka_free_object(ptr {o})"));
        c.line(&format!("br label %{done}"));
        // `rc` < 0: shared between threads.
        c.label(&shared);
        c.line(&format!("call void @cirka_dec_ref_slow(ptr {o})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
    }

    fn store_field(c: &mut FnCtx<'_>, base: &str, slot: usize, ty: Ty, val: &str) {
        let p = Self::gep(c, base, 8 + 8 * slot);
        c.line(&format!(
            "store {} {val}, ptr {p}, align 8{TBAA_FIELD}",
            llty(ty)
        ));
    }

    fn load_field(c: &mut FnCtx<'_>, base: &str, slot: usize, ty: Ty) -> String {
        let p = Self::gep(c, base, 8 + 8 * slot);
        let r = c.t();
        c.line(&format!(
            "{r} = load {}, ptr {p}, align 8{TBAA_FIELD}",
            llty(ty)
        ));
        r
    }

    /// `cirka_errno` inline (FEAT-1027): the C library's `errno` of this
    /// thread through its address, which the runtime keeps in its thread
    /// block from the first system call that set it (FEAT-1021); the call
    /// when the address is not known yet. `false` for any other extern.
    ///
    /// Only on Linux: elsewhere the C library's numbers differ from
    /// Linux's, which `cirka_errno` returns on every OS (ADR-259), so the
    /// call is kept (ADR-268).
    fn errno_op(&mut self, c: &mut FnCtx<'_>, dst: &str, d: &cirka_mir::ExternDecl) -> bool {
        if d.symbol() != "cirka_errno"
            || self.target.os != target::Os::Linux
            || self.opts.debug_rt
            || d.kind != ExternKind::Call
            || d.c_sig.is_some()
            || !d.params.is_empty()
            || d.ret != Some(Ty::I64)
        {
            return false;
        }
        let tls = self.tls(c);
        let (ap, at, known, e, e64, called) = (c.t(), c.t(), c.t(), c.t(), c.t(), c.t());
        let (read, call, done) = (
            self.fresh_label("errno.read"),
            self.fresh_label("errno.call"),
            self.fresh_label("errno.done"),
        );
        c.line(&format!(
            "{ap} = getelementptr inbounds i8, ptr {tls}, i64 {TLS_ERRNO_AT}"
        ));
        c.line(&format!("{at} = load ptr, ptr {ap}, align 8"));
        c.line(&format!("{known} = icmp ne ptr {at}, null"));
        c.line(&format!(
            "br i1 {known}, label %{read}, label %{call}, !prof !0"
        ));
        c.label(&read);
        c.line(&format!("{e} = load i32, ptr {at}, align 4"));
        c.line(&format!("{e64} = sext i32 {e} to i64"));
        c.line(&format!("br label %{done}"));
        c.label(&call);
        c.line(&format!("{called} = call i64 @cirka_errno()"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
        c.line(&format!(
            "{dst} = phi i64 [ {e64}, %{read} ], [ {called}, %{call} ]"
        ));
        true
    }

    /// The byte operations of the support library (`cirka_bytes_copy`,
    /// `cirka_bytes_eq`, `cirka_bytes_index`: FEAT-0095) inline, with the
    /// meaning of the runtime functions (FEAT-0097): no call, one bounds
    /// check, and LLVM expands a copy or comparison of a constant length
    /// into loads and stores. `false` (nothing emitted) for any other
    /// extern.
    fn bytes_op(
        &mut self,
        c: &mut FnCtx<'_>,
        dst: &str,
        d: &cirka_mir::ExternDecl,
        args: &[Operand],
    ) -> bool {
        use Ty::{I64, Ptr};
        let sig: &[Ty] = match d.symbol() {
            "cirka_bytes_copy" | "cirka_bytes_eq" => &[Ptr, I64, Ptr, I64, I64],
            "cirka_bytes_index" => &[Ptr, I64, I64, I64],
            _ => return false,
        };
        let params: Vec<Ty> = d.params.iter().map(|p| p.0).collect();
        if d.kind != ExternKind::Call
            || d.c_sig.is_some()
            || params != sig
            || d.ret != Some(I64)
            || args.len() != sig.len()
        {
            return false;
        }
        let a: Vec<String> = args.iter().map(|o| self.operand(o)).collect();
        match d.symbol() {
            "cirka_bytes_copy" => {
                // dst[off..off + n] = src[i..i + n] when n > 0; then 0.
                let (to, off, from, i, n) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
                let go = self.fresh_label("bcopy.go");
                let done = self.fresh_label("bcopy.done");
                let pos = c.t();
                c.line(&format!("{pos} = icmp sgt i64 {n}, 0"));
                c.line(&format!("br i1 {pos}, label %{go}, label %{done}"));
                c.label(&go);
                let bad_to = Self::range_bad(c, to, off, n);
                let bad_from = Self::range_bad(c, from, i, n);
                let bad = c.t();
                c.line(&format!("{bad} = or i1 {bad_to}, {bad_from}"));
                self.check(c, &bad, "index out of bounds");
                let p = Self::byte_ptr(c, to, off);
                let q = Self::byte_ptr(c, from, i);
                c.line(&format!(
                    "call void @llvm.memmove.p0.p0.i64(ptr {p}, ptr {q}, i64 {n}, i1 false)"
                ));
                c.line(&format!("br label %{done}"));
                c.label(&done);
                c.line(&format!("{dst} = add i64 0, 0"));
            }
            "cirka_bytes_eq" => {
                // s[i..i + n] == t[j..j + n] (1 or 0); 1 when n <= 0.
                let (s, i, t, j, n) = (&a[0], &a[1], &a[2], &a[3], &a[4]);
                let go = self.fresh_label("beq.go");
                let done = self.fresh_label("beq.done");
                let pred = c.cur.clone();
                let pos = c.t();
                c.line(&format!("{pos} = icmp sgt i64 {n}, 0"));
                c.line(&format!("br i1 {pos}, label %{go}, label %{done}"));
                c.label(&go);
                let bad_s = Self::range_bad(c, s, i, n);
                let bad_t = Self::range_bad(c, t, j, n);
                let bad = c.t();
                c.line(&format!("{bad} = or i1 {bad_s}, {bad_t}"));
                self.check(c, &bad, "index out of bounds");
                let p = Self::byte_ptr(c, s, i);
                let q = Self::byte_ptr(c, t, j);
                let r = c.t();
                c.line(&format!(
                    "{r} = call i32 @memcmp(ptr {p}, ptr {q}, i64 {n})"
                ));
                let z = c.t();
                c.line(&format!("{z} = icmp eq i32 {r}, 0"));
                let zi = c.t();
                c.line(&format!("{zi} = zext i1 {z} to i64"));
                let last = c.cur.clone();
                c.line(&format!("br label %{done}"));
                c.label(&done);
                c.line(&format!(
                    "{dst} = phi i64 [ 1, %{pred} ], [ {zi}, %{last} ]"
                ));
            }
            _ => {
                // The first index in [i, j) of the byte b in s, or -1 (also
                // when b is no byte value).
                let (s, b, i, j) = (&a[0], &a[1], &a[2], &a[3]);
                let go = self.fresh_label("bidx.go");
                let search = self.fresh_label("bidx.search");
                let done = self.fresh_label("bidx.done");
                let pred = c.cur.clone();
                let some = c.t();
                c.line(&format!("{some} = icmp slt i64 {i}, {j}"));
                c.line(&format!("br i1 {some}, label %{go}, label %{done}"));
                c.label(&go);
                let n = c.t();
                c.line(&format!("{n} = sub i64 {j}, {i}"));
                let bad = Self::range_bad(c, s, i, &n);
                self.check(c, &bad, "index out of bounds");
                let byte = c.t();
                c.line(&format!("{byte} = icmp ult i64 {b}, 256"));
                let checked = c.cur.clone();
                c.line(&format!("br i1 {byte}, label %{search}, label %{done}"));
                c.label(&search);
                let res = self.byte_scan(c, s, b, i, j, &n);
                let found = c.cur.clone();
                c.line(&format!("br label %{done}"));
                c.label(&done);
                c.line(&format!(
                    "{dst} = phi i64 [ -1, %{pred} ], [ -1, %{checked} ], [ {res}, %{found} ]"
                ));
            }
        }
        true
    }

    /// The first index in `[i, j)` of the byte `b` (0..=255) in the BYTES
    /// object `s`, or -1, for `0 <= i < j <= len s` and `n = j - i`
    /// (FEAT-1019). 16 bytes at a time with vector compares, then the 16
    /// bytes that end at `j`; what is left after the first 64 bytes (a long
    /// search) goes to the C library's `memchr`. Fewer than 16 bytes are
    /// compared in the 16 bytes from `min(i, len - 16)`, outside lanes
    /// masked, and a string shorter than 16 bytes byte by byte. Every load
    /// is within `[0, len s)`. Ends in the block of the result.
    fn byte_scan(
        &mut self,
        c: &mut FnCtx<'_>,
        s: &str,
        b: &str,
        i: &str,
        j: &str,
        n: &str,
    ) -> String {
        let vloop = self.fresh_label("bscan.vloop");
        let vhit = self.fresh_label("bscan.vhit");
        let vnext = self.fresh_label("bscan.vnext");
        let after = self.fresh_label("bscan.after");
        let tailz = self.fresh_label("bscan.tailz");
        let tail = self.fresh_label("bscan.tail");
        let thit = self.fresh_label("bscan.thit");
        let libc = self.fresh_label("bscan.libc");
        let short = self.fresh_label("bscan.short");
        let window = self.fresh_label("bscan.window");
        let whit = self.fresh_label("bscan.whit");
        let bytes = self.fresh_label("bscan.bytes");
        let bnext = self.fresh_label("bscan.bnext");
        let found = self.fresh_label("bscan.found");
        let start = c.cur.clone();
        let base = Self::byte_ptr(c, s, "0");
        let p = c.t();
        c.line(&format!(
            "{p} = getelementptr inbounds i8, ptr {base}, i64 {i}"
        ));
        let b8 = c.t();
        c.line(&format!("{b8} = trunc i64 {b} to i8"));
        let ins = c.t();
        c.line(&format!(
            "{ins} = insertelement <16 x i8> poison, i8 {b8}, i64 0"
        ));
        let sp = c.t();
        c.line(&format!(
            "{sp} = shufflevector <16 x i8> {ins}, <16 x i8> poison, <16 x i32> zeroinitializer"
        ));
        let long = c.t();
        c.line(&format!("{long} = icmp sgt i64 {n}, 15"));
        // The paths for short ranges and long searches are laid out after
        // the 16-byte compares (FEAT-1025): a search that ends within the
        // first 64 bytes runs on a few straight cache lines.
        c.line(&format!(
            "br i1 {long}, label %{vloop}, label %{short}, !prof !0"
        ));
        // 16 bytes at a time from i, at most 64 bytes: a loop that stays a
        // loop (`!9`; unrolled, its four compares and their exits spread
        // the code of every search).
        c.label(&vloop);
        let k = c.t();
        let k2 = c.t();
        c.line(&format!(
            "{k} = phi i64 [ 0, %{start} ], [ {k2}, %{vnext} ]"
        ));
        let q = c.t();
        c.line(&format!(
            "{q} = getelementptr inbounds i8, ptr {p}, i64 {k}"
        ));
        let m = Self::match_lanes(c, &q, &sp);
        let hit = c.t();
        c.line(&format!("{hit} = icmp ne i16 {m}, 0"));
        c.line(&format!("br i1 {hit}, label %{vhit}, label %{vnext}"));
        c.label(&vhit);
        let t = Self::first_lane(c, &m);
        let ik = c.t();
        c.line(&format!("{ik} = add i64 {i}, {k}"));
        let r1 = c.t();
        c.line(&format!("{r1} = add i64 {ik}, {t}"));
        c.line(&format!("br label %{found}"));
        c.label(&vnext);
        c.line(&format!("{k2} = add i64 {k}, 16"));
        let rest = c.t();
        c.line(&format!("{rest} = sub i64 {n}, {k2}"));
        let more = c.t();
        c.line(&format!("{more} = icmp sgt i64 {rest}, 15"));
        let inline = c.t();
        c.line(&format!("{inline} = icmp ult i64 {k2}, 64"));
        let go = c.t();
        c.line(&format!("{go} = and i1 {more}, {inline}"));
        c.line(&format!(
            "br i1 {go}, label %{vloop}, label %{after}, !llvm.loop !9"
        ));
        c.label(&after);
        c.line(&format!(
            "br i1 {more}, label %{libc}, label %{tailz}, !prof !1"
        ));
        // Fewer than 16 bytes left: the 16 that end at j (the lanes before
        // k2 did not match).
        c.label(&tailz);
        let none = c.t();
        c.line(&format!("{none} = icmp eq i64 {rest}, 0"));
        c.line(&format!("br i1 {none}, label %{found}, label %{tail}"));
        c.label(&tail);
        let off = c.t();
        c.line(&format!("{off} = sub i64 {n}, 16"));
        let q2 = c.t();
        c.line(&format!(
            "{q2} = getelementptr inbounds i8, ptr {p}, i64 {off}"
        ));
        let m2 = Self::match_lanes(c, &q2, &sp);
        let hit2 = c.t();
        c.line(&format!("{hit2} = icmp ne i16 {m2}, 0"));
        c.line(&format!("br i1 {hit2}, label %{thit}, label %{found}"));
        c.label(&thit);
        let t2 = Self::first_lane(c, &m2);
        let io = c.t();
        c.line(&format!("{io} = add i64 {i}, {off}"));
        let r2 = c.t();
        c.line(&format!("{r2} = add i64 {io}, {t2}"));
        c.line(&format!("br label %{found}"));
        // A long search: the C library from i + 64.
        c.label(&libc);
        let q3 = c.t();
        c.line(&format!(
            "{q3} = getelementptr inbounds i8, ptr {p}, i64 {k2}"
        ));
        let b32 = c.t();
        c.line(&format!("{b32} = trunc i64 {b} to i32"));
        let r = c.t();
        c.line(&format!(
            "{r} = call ptr @memchr(ptr {q3}, i32 {b32}, i64 {rest})"
        ));
        let null = c.t();
        c.line(&format!("{null} = icmp eq ptr {r}, null"));
        let at = c.t();
        c.line(&format!("{at} = ptrtoint ptr {r} to i64"));
        let at0 = c.t();
        c.line(&format!("{at0} = ptrtoint ptr {base} to i64"));
        let kk = c.t();
        c.line(&format!("{kk} = sub i64 {at}, {at0}"));
        let r3 = c.t();
        c.line(&format!("{r3} = select i1 {null}, i64 -1, i64 {kk}"));
        c.line(&format!("br label %{found}"));
        // Fewer than 16 bytes.
        c.label(&short);
        let len = Self::load_field(c, s, 0, Ty::I64);
        let wide = c.t();
        c.line(&format!("{wide} = icmp sgt i64 {len}, 15"));
        c.line(&format!("br i1 {wide}, label %{window}, label %{bytes}"));
        // The 16 bytes from min(i, len - 16) hold [i, j); the lanes
        // outside it are masked.
        c.label(&window);
        let l16 = c.t();
        c.line(&format!("{l16} = sub i64 {len}, 16"));
        let lt = c.t();
        c.line(&format!("{lt} = icmp slt i64 {i}, {l16}"));
        let w = c.t();
        c.line(&format!("{w} = select i1 {lt}, i64 {i}, i64 {l16}"));
        let q4 = c.t();
        c.line(&format!(
            "{q4} = getelementptr inbounds i8, ptr {base}, i64 {w}"
        ));
        let m4 = Self::match_lanes(c, &q4, &sp);
        let m4w = c.t();
        c.line(&format!("{m4w} = zext i16 {m4} to i32"));
        let lo = c.t();
        c.line(&format!("{lo} = sub i64 {i}, {w}"));
        let hi = c.t();
        c.line(&format!("{hi} = sub i64 {j}, {w}"));
        let lo32 = c.t();
        c.line(&format!("{lo32} = trunc i64 {lo} to i32"));
        let hi32 = c.t();
        c.line(&format!("{hi32} = trunc i64 {hi} to i32"));
        let from = c.t();
        c.line(&format!("{from} = shl i32 -1, {lo32}"));
        let upto = c.t();
        c.line(&format!("{upto} = shl i32 1, {hi32}"));
        let below = c.t();
        c.line(&format!("{below} = sub i32 {upto}, 1"));
        let mask = c.t();
        c.line(&format!("{mask} = and i32 {from}, {below}"));
        let mm = c.t();
        c.line(&format!("{mm} = and i32 {m4w}, {mask}"));
        let hit4 = c.t();
        c.line(&format!("{hit4} = icmp ne i32 {mm}, 0"));
        c.line(&format!("br i1 {hit4}, label %{whit}, label %{found}"));
        c.label(&whit);
        let t4 = c.t();
        c.line(&format!(
            "{t4} = call i32 @llvm.cttz.i32(i32 {mm}, i1 true)"
        ));
        let t4w = c.t();
        c.line(&format!("{t4w} = zext i32 {t4} to i64"));
        let r4 = c.t();
        c.line(&format!("{r4} = add i64 {w}, {t4w}"));
        c.line(&format!("br label %{found}"));
        // A string shorter than 16 bytes: byte by byte.
        c.label(&bytes);
        let x = c.t();
        let x2 = c.t();
        c.line(&format!(
            "{x} = phi i64 [ {i}, %{short} ], [ {x2}, %{bnext} ]"
        ));
        let qx = c.t();
        c.line(&format!(
            "{qx} = getelementptr inbounds i8, ptr {base}, i64 {x}"
        ));
        let bx = c.t();
        c.line(&format!("{bx} = load i8, ptr {qx}, align 1"));
        let eq = c.t();
        c.line(&format!("{eq} = icmp eq i8 {bx}, {b8}"));
        c.line(&format!("br i1 {eq}, label %{found}, label %{bnext}"));
        c.label(&bnext);
        c.line(&format!("{x2} = add i64 {x}, 1"));
        let more2 = c.t();
        c.line(&format!("{more2} = icmp slt i64 {x2}, {j}"));
        c.line(&format!("br i1 {more2}, label %{bytes}, label %{found}"));
        c.label(&found);
        let res = c.t();
        c.line(&format!(
            "{res} = phi i64 [ {r1}, %{vhit} ], [ -1, %{tailz} ], [ -1, %{tail} ], [ {r2}, %{thit} ], [ {r3}, %{libc} ], [ -1, %{window} ], [ {r4}, %{whit} ], [ {x}, %{bytes} ], [ -1, %{bnext} ]"
        ));
        res
    }

    /// The lanes of the 16 bytes at `q` equal to the bytes of `sp` (an
    /// `i16`, bit k for byte k).
    fn match_lanes(c: &mut FnCtx<'_>, q: &str, sp: &str) -> String {
        let v = c.t();
        c.line(&format!("{v} = load <16 x i8>, ptr {q}, align 1"));
        let e = c.t();
        c.line(&format!("{e} = icmp eq <16 x i8> {v}, {sp}"));
        let m = c.t();
        c.line(&format!("{m} = bitcast <16 x i1> {e} to i16"));
        m
    }

    /// The first lane set in the lanes `m` (not 0), as an `i64`.
    fn first_lane(c: &mut FnCtx<'_>, m: &str) -> String {
        let t = c.t();
        c.line(&format!("{t} = call i16 @llvm.cttz.i16(i16 {m}, i1 true)"));
        let w = c.t();
        c.line(&format!("{w} = zext i16 {t} to i64"));
        w
    }

    /// Whether `[start, start + n)`, for `n > 0`, is not within the bytes of
    /// the BYTES object `o`: `start < 0 || n > len o - start` (the form of
    /// the checks of `cirka$bytes_write`, so that LLVM can merge them).
    fn range_bad(c: &mut FnCtx<'_>, o: &str, start: &str, n: &str) -> String {
        let len = Self::load_field(c, o, 0, Ty::I64);
        let neg = c.t();
        c.line(&format!("{neg} = icmp slt i64 {start}, 0"));
        let room = c.t();
        c.line(&format!("{room} = sub i64 {len}, {start}"));
        let over = c.t();
        c.line(&format!("{over} = icmp sgt i64 {n}, {room}"));
        let bad = c.t();
        c.line(&format!("{bad} = or i1 {neg}, {over}"));
        bad
    }

    /// The address of byte `i` of the BYTES object `o`.
    fn byte_ptr(c: &mut FnCtx<'_>, o: &str, i: &str) -> String {
        let data = Self::gep(c, o, 16);
        if i == "0" {
            return data;
        }
        let p = c.t();
        c.line(&format!(
            "{p} = getelementptr inbounds i8, ptr {data}, i64 {i}"
        ));
        p
    }

    /// `dst = o` when `o` is unique (rc == 1, inline), otherwise the copy
    /// made by the runtime function `copy` (FEAT-0063).
    fn unique(&mut self, c: &mut FnCtx<'_>, dst: &str, o: &str, copy: &str) {
        if self.opts.debug_rt {
            c.line(&format!("{dst} = call ptr @{copy}(ptr {o})"));
            return;
        }
        let rc = c.t();
        let is1 = c.t();
        let slow = self.fresh_label("uniq.copy");
        let done = self.fresh_label("uniq.done");
        let pred = c.cur.clone();
        c.line(&format!(
            "{rc} = load atomic i32, ptr {o} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("{is1} = icmp eq i32 {rc}, 1"));
        c.line(&format!(
            "br i1 {is1}, label %{done}, label %{slow}, !prof !0"
        ));
        c.label(&slow);
        let r = c.t();
        c.line(&format!("{r} = call ptr @{copy}(ptr {o})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
        c.line(&format!(
            "{dst} = phi ptr [ {o}, %{pred} ], [ {r}, %{slow} ]"
        ));
    }

    /// Marks `v` shared when the array `arr` it is stored into is shared:
    /// a store through a mutable borrow may write into an array received
    /// from another thread (05-runtime.md §9.3).
    fn mark_if_shared(&mut self, c: &mut FnCtx<'_>, arr: &str, v: &str) {
        let rc = c.t();
        let neg = c.t();
        let (mark, done) = (self.fresh_label("set.mark"), self.fresh_label("set.done"));
        c.line(&format!(
            "{rc} = load atomic i32, ptr {arr} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("{neg} = icmp slt i32 {rc}, 0"));
        c.line(&format!(
            "br i1 {neg}, label %{mark}, label %{done}, !prof !1"
        ));
        c.label(&mark);
        c.line(&format!("call void @cirka_mark_shared(ptr {v})"));
        c.line(&format!("br label %{done}"));
        c.label(&done);
    }

    /// Whether the arms of a switch are every constructor of one type.
    fn covers_all_ctors(&self, arms: &[(Case, BlockId)]) -> bool {
        let Some((Case::Ctor(first), _)) = arms.first() else {
            return false;
        };
        let mut seen = vec![false; self.m.types[first.ty as usize].ctors.len()];
        for (case, _) in arms {
            match case {
                Case::Ctor(c) if c.ty == first.ty && (c.ctor as usize) < seen.len() => {
                    seen[c.ctor as usize] = true;
                }
                _ => return false,
            }
        }
        seen.iter().all(|s| *s)
    }

    fn emit_panic(&mut self, c: &mut FnCtx<'_>, msg: &str) {
        let (g, len) = self.panic_msg(msg);
        c.line(&format!("call void @cirka_panic(ptr {g}, i64 {len})"));
        c.line("unreachable");
    }

    /// `if cond { panic(msg) }`, continuing in a fresh block. When the
    /// program unwinds exceptions, a failed check that is not an internal
    /// error raises `msg` instead (after dropping what the frame holds).
    fn check(&mut self, c: &mut FnCtx<'_>, cond: &str, msg: &str) {
        if self.unwinding && !msg.starts_with("internal error") {
            self.raise_if(c, cond, Some(msg));
            return;
        }
        let bad = self.fresh_label("chk.fail");
        let ok = self.fresh_label("chk.ok");
        c.line(&format!(
            "br i1 {cond}, label %{bad}, label %{ok}, !prof !1"
        ));
        c.label(&bad);
        self.emit_panic(c, msg);
        c.label(&ok);
    }

    /// The bounds check of an access to element `idx` of `obj`, whose
    /// length field divided by `2^shift` is its number of elements. An
    /// unchecked access (FEAT-0069) has none, except with the debug runtime,
    /// where a failure is reported as a compiler bug (16-performance.md §3).
    fn bounds(&mut self, c: &mut FnCtx<'_>, p: Prim, obj: &str, shift: u32, idx: &str) {
        let msg = if !p.is_unchecked() {
            "index out of bounds"
        } else if self.opts.debug_rt {
            "internal error: unchecked index out of bounds"
        } else {
            return;
        };
        let mut len = Self::load_field(c, obj, 0, Ty::I64);
        if shift > 0 {
            let words = c.t();
            c.line(&format!("{words} = lshr i64 {len}, {shift}"));
            len = words;
        }
        let bad = c.t();
        c.line(&format!("{bad} = icmp uge i64 {idx}, {len}"));
        self.check(c, &bad, msg);
    }

    fn function(&mut self, f: &'m Function) {
        let mut c = FnCtx::stub(f);
        c.cur = String::new();
        if self.unwinding {
            let raises: Vec<bool> = self
                .m
                .funcs
                .iter()
                .map(|g| self.raising.contains(g.name.as_str()))
                .collect();
            c.cleanups = cirka_mir::unwind::cleanups(self.m, f, &raises);
        }
        for b in &f.blocks {
            for i in &b.instrs {
                if let Instr::Let {
                    var: Some(v),
                    rhs: Rhs::DropReuse(_),
                } = i
                {
                    c.tokens.insert(*v);
                }
            }
        }
        // Projections: var -> (object, constructor, field).
        let mut projs: HashMap<Var, (Var, CtorRef, u32)> = HashMap::new();
        for b in &f.blocks {
            for i in &b.instrs {
                if let Instr::Let {
                    var: Some(v),
                    rhs: Rhs::Proj { obj, ctor, field },
                } = i
                {
                    projs.insert(*v, (*obj, *ctor, *field));
                }
            }
        }
        // Emit blocks; phi nodes are filled in afterwards via placeholders.
        let mut block_bodies = Vec::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            c.body.clear();
            c.cur = bb_label(bi);
            let n = b.instrs.len();
            let mut skip_term = false;
            let mut skip = 0;
            for (ii, ins) in b.instrs.iter().enumerate() {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                c.pos = (bi, ii);
                if let Some(k) = self.try_drop_spec(&mut c, &projs, &b.instrs[ii..]) {
                    skip = k - 1;
                    continue;
                }
                // `let (r1, ..) = call g(..); ret (r1, ..)` → musttail.
                if ii + 1 == n
                    && let (Instr::LetMulti { vars, func, args }, Terminator::RetMulti(os)) =
                        (ins, &b.term)
                    && vars.len() == os.len()
                    && vars.iter().zip(os).all(|(v, o)| o.var() == Some(*v))
                    && self.try_tail(
                        &mut c,
                        &Rhs::Call {
                            func: func.clone(),
                            args: args.clone(),
                        },
                    )
                {
                    skip_term = true;
                    continue;
                }
                // `let r = call/apply ...; ret r` → musttail.
                if ii + 1 == n
                    && let (Instr::Let { var: Some(r), rhs }, Terminator::Ret(Operand::Var(rv))) =
                        (ins, &b.term)
                    && r == rv
                    && self.try_tail(&mut c, rhs)
                {
                    skip_term = true;
                    continue;
                }
                self.instr(&mut c, ins);
            }
            if !skip_term {
                c.pos = (bi, n);
                self.term(&mut c, bi, &b.term);
            }
            block_bodies.push(std::mem::take(&mut c.body));
        }
        let pads = self.landing_pads(&mut c);
        let looped = !c.self_tail.is_empty();
        let in_suffix = if looped { ".in" } else { "" };
        // A function returning through `sret` takes the result pointer
        // first (BUG-0213); it is the same in every iteration of a loop.
        let mut params: Vec<String> = self
            .sret_ty(f)
            .map(|st| format!("ptr noalias sret({st}) {SRET}"))
            .into_iter()
            .collect();
        params.extend(
            f.params
                .iter()
                .map(|p| format!("{} {}{in_suffix}", llty(f.ty(p.var)), var(p.var))),
        );
        let rt = self.ret_ty(f);
        let (params, loads) = self.take_params(&params, &rt);
        let loads = format!("{}{loads}", c.sret_allocas());
        // LLVM 18's tail recursion elimination turns `ret` into `ret acc +
        // x` in a function that adds to the result of a call of itself,
        // also after a `musttail` call of another function, which breaks
        // the module. Such functions opt out of it (`#1`); their `musttail`
        // calls stay guaranteed (FEAT-0065: unboxed results made the
        // pattern common).
        let me = format!("{}(", mangle(&f.name));
        let lines = || block_bodies.iter().flat_map(|b| b.lines());
        let self_call = lines().any(|l| l.contains(&me) && !l.contains("musttail"));
        let other_tail = lines().any(|l| l.contains("musttail call") && !l.contains(&me));
        // A function that may raise is not `nounwind` (#4..#7).
        let unwinds = self.raising.contains(f.name.as_str());
        let attrs = 4 * unwinds as usize
            + match (f.cold, self_call && other_tail) {
                (false, false) => 0,
                (false, true) => 1,
                (true, false) => 2,
                (true, true) => 3,
            };
        let _ = writeln!(
            self.out,
            "define internal tailcc {rt} {}({params}) #{attrs}{} {{",
            mangle(&f.name),
            personality(c.has_pad)
        );
        // Several self tail calls meet in one latch block (FEAT-1005), as
        // the end of the body of a C or Rust loop does: with a backedge per
        // call, LLVM's loop simplification takes the calls that pass a
        // parameter unchanged for an inner loop, and the loop is laid out
        // with two taken branches per iteration instead of one.
        let latch = c.self_tail.len() >= 2;
        if latch {
            for b in &mut block_bodies {
                *b = b.replace("  br label %tailrec\n", "  br label %tailrec.latch\n");
            }
        }
        if looped {
            // entry → tailrec (the parameters as phis) → bb0.
            let _ = write!(self.out, "entry:\n{loads}  br label %tailrec\ntailrec:\n");
            for (k, p) in f.params.iter().enumerate() {
                let x = var(p.var);
                let mut parts = vec![format!("[ {x}.in, %entry ]")];
                if latch {
                    parts.push(format!("[ {x}.latch, %tailrec.latch ]"));
                } else {
                    for (vals, pred) in &c.self_tail {
                        parts.push(format!("[ {}, %{pred} ]", vals[k]));
                    }
                }
                let _ = writeln!(
                    self.out,
                    "  {x} = phi {} {}",
                    llty(f.ty(p.var)),
                    parts.join(", ")
                );
            }
            self.out.push_str("  br label %bb0\n");
        }
        for (bi, body) in block_bodies.iter().enumerate() {
            let _ = writeln!(self.out, "{}:", bb_label(bi));
            if bi == 0 && !looped {
                self.out.push_str(&loads);
            }
            // A join block no jump reaches (e.g. after a `panic`) has no
            // incoming values for its parameters: it is unreachable, and
            // its body (which may drop them) is not emitted (BUG-0012).
            if bi > 0 && !f.blocks[bi].params.is_empty() && !c.phis.contains_key(&bi) {
                self.out.push_str("  unreachable\n");
                continue;
            }
            if let Some(inc) = c.phis.get(&bi) {
                for (k, p) in f.blocks[bi].params.iter().enumerate() {
                    let parts: Vec<String> = inc
                        .iter()
                        .map(|(vals, pred)| format!("[ {}, %{pred} ]", vals[k]))
                        .collect();
                    let _ = writeln!(
                        self.out,
                        "  {} = phi {} {}",
                        var(*p),
                        llty(f.ty(*p)),
                        parts.join(", ")
                    );
                }
            }
            self.out.push_str(body);
        }
        if latch {
            self.out.push_str("tailrec.latch:\n");
            for (k, p) in f.params.iter().enumerate() {
                let parts: Vec<String> = c
                    .self_tail
                    .iter()
                    .map(|(vals, pred)| format!("[ {}, %{pred} ]", vals[k]))
                    .collect();
                let _ = writeln!(
                    self.out,
                    "  {}.latch = phi {} {}",
                    var(p.var),
                    llty(f.ty(p.var)),
                    parts.join(", ")
                );
            }
            self.out.push_str("  br label %tailrec\n");
        }
        self.out.push_str(&pads);
        self.out.push_str("}\n\n");
    }

    /// Drops what a frame holds where an exception leaves it (`held`, a
    /// cleanup set): each reference, and a reuse token's memory.
    fn drop_held(&mut self, c: &mut FnCtx<'_>, held: &[Held]) {
        for h in held {
            let v = var(h.var);
            if h.token {
                c.line(&format!("call void @cirka_free_raw(ptr {v})"));
                continue;
            }
            for _ in 0..h.count {
                self.emit_drop(c, &v);
            }
        }
    }

    /// A call that may raise (`raises`) at the instruction being emitted:
    /// an `invoke` whose landing pad drops what the frame holds there, or
    /// a `call` when it holds nothing (the unwinding passes the frame by).
    /// `lhs` is `"%x = "` or empty; `call` the callee and its arguments.
    fn emit_call(&mut self, c: &mut FnCtx<'_>, lhs: &str, call: &str, raises: bool) {
        let held = if raises && self.unwinding {
            c.held()
        } else {
            Vec::new()
        };
        if held.is_empty() {
            c.line(&format!("{lhs}call {call}"));
            return;
        }
        let pad = match c.pads.iter().find(|(h, _)| *h == held) {
            Some((_, l)) => l.clone(),
            None => {
                let l = self.fresh_label("unwind");
                c.pads.push((held, l.clone()));
                l
            }
        };
        c.has_pad = true;
        let ok = self.fresh_label("call.ok");
        c.line(&format!(
            "{lhs}invoke {call} to label %{ok} unwind label %{pad}"
        ));
        c.label(&ok);
    }

    /// The landing pads of the function (`emit_call`): each drops its set
    /// and resumes the unwinding. Returns their text.
    fn landing_pads(&mut self, c: &mut FnCtx<'_>) -> String {
        let pads = std::mem::take(&mut c.pads);
        let body = std::mem::take(&mut c.body);
        for (held, l) in &pads {
            c.label(l);
            c.line(&format!("%lp.{l} = landingpad {{ ptr, i32 }} cleanup"));
            self.drop_held(c, held);
            c.line(&format!("resume {{ ptr, i32 }} %lp.{l}"));
        }
        std::mem::replace(&mut c.body, body)
    }

    /// When `cond` holds, the frame drops what it holds at the instruction
    /// being emitted and raises the pending exception (`msg` None) or the
    /// static string `msg`; continues in a fresh block (05-runtime.md
    /// §6.2).
    fn raise_if(&mut self, c: &mut FnCtx<'_>, cond: &str, msg: Option<&str>) {
        let bad = self.fresh_label("exc");
        let ok = self.fresh_label("exc.ok");
        c.line(&format!(
            "br i1 {cond}, label %{bad}, label %{ok}, !prof !1"
        ));
        c.label(&bad);
        let held = c.held();
        self.drop_held(c, &held);
        match msg {
            None => c.line("call void @cirka.raise_pending()"),
            Some(m) => {
                let s = self.string_obj(m.as_bytes());
                c.line(&format!("call void @cirka.raise(ptr {s})"));
            }
        }
        c.line("unreachable");
        c.label(&ok);
    }

    /// Drop specialization (04-memory-model.md §2.1): `dup y1..yk` of
    /// pointer fields of `x` followed by `drop x` / `let t = drop_reuse x`
    /// becomes a uniqueness test. When `x` is unique the dups cancel with
    /// the drops of those fields, the other pointer fields are dropped and
    /// the cell is freed (or becomes the reuse token); otherwise the fields
    /// are dup'ed and `x` is decremented. Returns the number of
    /// instructions consumed.
    ///
    /// A dup'ed `y` may also be a field of a field `z` of `x` that is not
    /// dup'ed itself (BUG-0346): when `x` is unique its reference to `z`
    /// passes to this frame, so `z` gets the same test in place of its
    /// drop ([`Self::drop_spec_field`]). When `z` is dup'ed too, it lives
    /// on, and the dups of its fields stay plain dups.
    fn try_drop_spec(
        &mut self,
        c: &mut FnCtx<'_>,
        projs: &HashMap<Var, (Var, CtorRef, u32)>,
        instrs: &[Instr],
    ) -> Option<usize> {
        let mut dups = Vec::new();
        let mut k = 0;
        while let Some(Instr::Dup(y)) = instrs.get(k) {
            dups.push(*y);
            k += 1;
        }
        if dups.is_empty() {
            return None;
        }
        let (x, tok) = match instrs.get(k)? {
            Instr::Drop(x) if !c.tokens.contains(x) => (*x, None),
            Instr::Let {
                var: Some(t),
                rhs: Rhs::DropReuse(x),
            } => (*x, Some(*t)),
            _ => return None,
        };
        let mut ctor = None;
        let mut fields = Vec::new();
        let mut nested: Vec<SpecField> = Vec::new();
        for y in &dups {
            let (obj, cr, fi) = *projs.get(y)?;
            if obj == x {
                if ctor.is_some_and(|c0| c0 != cr) || fields.contains(&fi) {
                    return None;
                }
                ctor = Some(cr);
                fields.push(fi);
                continue;
            }
            // `y` is field `fi` of `obj`, itself field `zfi` of `x`.
            let (zo, zcr, zfi) = *projs.get(&obj)?;
            if zo != x || ctor.is_some_and(|c0| c0 != zcr) {
                return None;
            }
            ctor = Some(zcr);
            match nested.iter_mut().find(|n| n.field == zfi) {
                Some(n) => {
                    if n.var != obj || n.ctor != cr || n.fields.contains(&fi) {
                        return None;
                    }
                    n.fields.push(fi);
                    n.dups.push(*y);
                }
                None => nested.push(SpecField {
                    field: zfi,
                    var: obj,
                    ctor: cr,
                    fields: vec![fi],
                    dups: vec![*y],
                }),
            }
        }
        let ctor = ctor?;
        let def = self.m.ctor(ctor);
        // The unique path drops each pointer field; a field taken apart
        // is one of them.
        let is_ptr = |i: u32| def.fields.get(i as usize).is_some_and(|fd| fd.ty.is_ptr());
        if !nested.iter().all(|n| is_ptr(n.field)) {
            return None;
        }
        // A field of `x` that is dup'ed as well stays alive: the dups of
        // its fields do not depend on `x` and are done first.
        let (plain, nested): (Vec<SpecField>, Vec<SpecField>) =
            nested.into_iter().partition(|n| fields.contains(&n.field));
        let plain: Vec<Var> = plain.into_iter().flat_map(|n| n.dups).collect();
        for y in &plain {
            self.emit_dup(c, &var(*y));
        }
        let xo = var(x);
        let rc = c.t();
        let is1 = c.t();
        let (uniq, shared, done) = (
            self.fresh_label("dspec.uniq"),
            self.fresh_label("dspec.shared"),
            self.fresh_label("dspec.done"),
        );
        c.line(&format!(
            "{rc} = load atomic i32, ptr {xo} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("{is1} = icmp eq i32 {rc}, 1"));
        c.line(&format!("br i1 {is1}, label %{uniq}, label %{shared}"));
        c.label(&uniq);
        for (i, fd) in def.fields.iter().enumerate() {
            if fd.ty.is_ptr() && !fields.contains(&(i as u32)) {
                match nested.iter().find(|n| n.field == i as u32) {
                    // Owned now: `z`'s own test replaces its drop.
                    Some(n) => self.drop_spec_field(c, n),
                    None => {
                        let fv = Self::load_field(c, &xo, def.slot(i), Ty::Ptr);
                        self.emit_drop(c, &fv);
                    }
                }
            }
        }
        if tok.is_none() {
            self.free_obj(c, &xo, def.size());
        }
        let uniq_end = c.cur.clone();
        c.line(&format!("br label %{done}"));
        c.label(&shared);
        for y in dups.iter().filter(|y| !plain.contains(*y)) {
            self.emit_dup(c, &var(*y));
        }
        self.emit_drop(c, &xo);
        let shared_end = c.cur.clone();
        c.line(&format!("br label %{done}"));
        c.label(&done);
        if let Some(t) = tok {
            c.line(&format!(
                "{} = phi ptr [ {xo}, %{uniq_end} ], [ null, %{shared_end} ]",
                var(t)
            ));
        }
        Some(k + 1)
    }

    /// The drop of field `n.var` of a unique object being freed, whose
    /// fields `n.dups` were dup'ed (BUG-0346): when it is unique too, the
    /// dups cancel, its other pointer fields are dropped and its cell is
    /// freed; otherwise the fields are dup'ed and it is decremented.
    fn drop_spec_field(&mut self, c: &mut FnCtx<'_>, n: &SpecField) {
        let def = self.m.ctor(n.ctor);
        let zo = var(n.var);
        let rc = c.t();
        let is1 = c.t();
        let (uniq, shared, done) = (
            self.fresh_label("dspec.uniq"),
            self.fresh_label("dspec.shared"),
            self.fresh_label("dspec.done"),
        );
        c.line(&format!(
            "{rc} = load atomic i32, ptr {zo} unordered, align 8{TBAA_HEADER}"
        ));
        c.line(&format!("{is1} = icmp eq i32 {rc}, 1"));
        c.line(&format!("br i1 {is1}, label %{uniq}, label %{shared}"));
        c.label(&uniq);
        for (i, fd) in def.fields.iter().enumerate() {
            if fd.ty.is_ptr() && !n.fields.contains(&(i as u32)) {
                let fv = Self::load_field(c, &zo, def.slot(i), Ty::Ptr);
                self.emit_drop(c, &fv);
            }
        }
        self.free_obj(c, &zo, def.size());
        c.line(&format!("br label %{done}"));
        c.label(&shared);
        for y in &n.dups {
            self.emit_dup(c, &var(*y));
        }
        self.emit_drop(c, &zo);
        c.line(&format!("br label %{done}"));
        c.label(&done);
    }

    fn try_tail(&mut self, c: &mut FnCtx<'_>, rhs: &Rhs) -> bool {
        let f = c.f;
        match rhs {
            // A self tail call jumps back to the loop header (`tailrec`),
            // so that LLVM's loop optimizations see a loop (FEAT-0066).
            Rhs::Call { func, args } if *func == f.name && args.len() == f.params.len() => {
                let vals = args.iter().map(|a| self.operand(a)).collect();
                c.self_tail.push((vals, c.cur.clone()));
                c.line("br label %tailrec");
                true
            }
            Rhs::Call { func, args } => {
                let Some(g) = self.funcs.get(func.as_str()).copied() else {
                    return false;
                };
                // The same LLVM result type: a tuple of one is a struct.
                if g.is_multi() != f.is_multi() || g.results() != f.results() {
                    return false;
                }
                self.musttail_call(c, func, args);
                true
            }
            Rhs::Apply { clo, args } if f.ret == Ty::Ptr => {
                let mut a = vec![format!("ptr {}", var(*clo))];
                a.extend(self.typed_arg_list(f, args, None));
                let a = self.pass_args(c, &a, "ptr");
                let r = c.t();
                c.line(&format!(
                    "{r} = musttail call tailcc ptr @cirka_apply_{}({a})",
                    args.len()
                ));
                c.line(&format!("ret ptr {r}"));
                true
            }
            _ => false,
        }
    }

    fn instr(&mut self, c: &mut FnCtx<'_>, ins: &Instr) {
        match ins {
            Instr::Catch { vars, clo, args } => {
                // `invoke` of the application, whose landing pad catches
                // every exception of this runtime (05-runtime.md §6.2).
                let mut a = vec![format!("ptr {}", var(*clo))];
                a.extend(self.typed_arg_list(c.f, args, None));
                let a = self.pass_args(c, &a, "ptr");
                let r = c.t();
                let ok = self.fresh_label("catch.ok");
                let lp = self.fresh_label("catch.lp");
                let join = self.fresh_label("catch.join");
                c.line(&format!(
                    "{r} = invoke tailcc ptr @cirka_apply_{}({a}) to label %{ok} unwind label %{lp}",
                    args.len()
                ));
                c.label(&ok);
                c.line(&format!("br label %{join}"));
                c.label(&lp);
                let l = c.t();
                c.line(&format!("{l} = landingpad {{ ptr, i32 }} catch ptr null"));
                let ue = c.t();
                c.line(&format!("{ue} = extractvalue {{ ptr, i32 }} {l}, 0"));
                let e = c.t();
                c.line(&format!("{e} = call ptr @cirka_exception_take(ptr {ue})"));
                c.line(&format!("br label %{join}"));
                c.label(&join);
                c.line(&format!(
                    "{} = phi i64 [ 0, %{ok} ], [ 1, %{lp} ]",
                    var(vars[0])
                ));
                c.line(&format!(
                    "{} = phi ptr [ {r}, %{ok} ], [ {e}, %{lp} ]",
                    var(vars[1])
                ));
                c.has_pad = true;
            }
            Instr::Dup(v) => self.emit_dup(c, &var(*v)),
            Instr::Drop(v) => {
                if c.tokens.contains(v) {
                    c.line(&format!("call void @cirka_free_raw(ptr {})", var(*v)));
                } else {
                    self.emit_drop(c, &var(*v));
                }
            }
            Instr::Set {
                obj,
                ctor,
                field,
                val,
            } => {
                let def = self.m.ctor(*ctor);
                let ty = def.fields[*field as usize].ty;
                let v = self.operand(val);
                Self::store_field(c, &var(*obj), def.slot(*field as usize), ty, &v);
            }
            Instr::LetMulti { vars, func, args } => {
                let Some(g) = self.funcs.get(func.as_str()).copied() else {
                    panic!("ICE: call to unknown function {func}");
                };
                let tys = g.param_tys();
                let raises = self.raising.contains(func.as_str());
                if let Some(st) = self.sret_ty(g) {
                    // Through a stack slot of the caller (BUG-0213).
                    let slot = c.sret_slot(&st);
                    let mut a = vec![format!("ptr sret({st}) {slot}")];
                    a.extend(self.typed_arg_list(c.f, args, Some(&tys)));
                    let a = self.pass_args(c, &a, "void");
                    self.emit_call(c, "", &format!("tailcc void {}({a})", mangle(func)), raises);
                    for (i, (v, t)) in vars.iter().zip(&g.rets).enumerate() {
                        let p = c.t();
                        c.line(&format!(
                            "{p} = getelementptr inbounds {st}, ptr {slot}, i32 0, i32 {i}"
                        ));
                        c.line(&format!("{} = load {}, ptr {p}", var(*v), llty(*t)));
                    }
                    return;
                }
                let rt = ret_llty(g);
                let a = self.typed_arg_list(c.f, args, Some(&tys));
                let a = self.pass_args(c, &a, &rt);
                let r = c.t();
                self.emit_call(
                    c,
                    &format!("{r} = "),
                    &format!("tailcc {rt} {}({a})", mangle(func)),
                    raises,
                );
                for (i, v) in vars.iter().enumerate() {
                    c.line(&format!("{} = extractvalue {rt} {r}, {i}", var(*v)));
                }
            }
            Instr::Let { var: x, rhs } => {
                let dst = match x {
                    Some(v) => var(*v),
                    None => c.t(),
                };
                if let (Some(v), Rhs::Global(g)) = (x, rhs)
                    && self.static_globals.contains_key(g)
                {
                    c.static_objs.insert(*v);
                }
                self.rhs(c, &dst, x.is_some(), rhs);
            }
        }
    }

    fn rhs(&mut self, c: &mut FnCtx<'_>, dst: &str, bound: bool, rhs: &Rhs) {
        let f = c.f;
        let m = self.m;
        match rhs {
            Rhs::Lit(k) => {
                let v = self.operand(&Operand::Const(k.clone()));
                match k {
                    Const::Int(_, t) => c.line(&format!("{dst} = add {} {v}, 0", llty(*t))),
                    Const::Float(_) => c.line(&format!("{dst} = fadd double {v}, 0.0")),
                    Const::Str(_) => c.line(&format!("{dst} = getelementptr i8, ptr {v}, i64 0")),
                }
            }
            Rhs::Prim(p, args) => self.prim(c, dst, *p, args),
            Rhs::Alloc { ctor, args, reuse } => {
                let def = m.ctor(*ctor);
                if def.fields.is_empty() {
                    let s = self.static_con(*ctor);
                    c.line(&format!("{dst} = getelementptr i8, ptr {s}, i64 0"));
                    return;
                }
                let size = def.size();
                let obj = match reuse {
                    None => self.alloc_obj(c, size),
                    Some(tok) => {
                        let tok = var(*tok);
                        let isnull = c.t();
                        let fresh = self.fresh_label("alloc.fresh");
                        let reuse_l = self.fresh_label("alloc.reuse");
                        let join = self.fresh_label("alloc.join");
                        c.line(&format!("{isnull} = icmp eq ptr {tok}, null"));
                        c.line(&format!("br i1 {isnull}, label %{fresh}, label %{reuse_l}"));
                        c.label(&fresh);
                        let p1 = self.alloc_obj(c, size);
                        let fresh_end = c.cur.clone();
                        c.line(&format!("br label %{join}"));
                        c.label(&reuse_l);
                        c.line(&format!("br label %{join}"));
                        c.label(&join);
                        let p = c.t();
                        c.line(&format!(
                            "{p} = phi ptr [ {p1}, %{fresh_end} ], [ {tok}, %{reuse_l} ]"
                        ));
                        p
                    }
                };
                c.line(&format!(
                    "store atomic i64 {}, ptr {obj} unordered, align 8{TBAA_HEADER}",
                    header_word(1, def.tag, def.nptr(), kind::CON)
                ));
                for (i, a) in args.iter().enumerate() {
                    let v = self.operand(a);
                    Self::store_field(c, &obj, def.slot(i), def.fields[i].ty, &v);
                }
                c.line(&format!("{dst} = getelementptr i8, ptr {obj}, i64 0"));
            }
            Rhs::Proj { obj, ctor, field } => {
                let def = m.ctor(*ctor);
                let ty = def.fields[*field as usize].ty;
                let p = Self::gep(c, &var(*obj), 8 + 8 * def.slot(*field as usize));
                c.line(&format!(
                    "{dst} = load {}, ptr {p}, align 8{TBAA_FIELD}",
                    llty(ty)
                ));
            }
            Rhs::Call { func, args } => {
                let Some(g) = self.funcs.get(func.as_str()).copied() else {
                    panic!("ICE: call to unknown function {func}");
                };
                let tys = g.param_tys();
                let a = self.typed_arg_list(f, args, Some(&tys));
                let a = self.pass_args(c, &a, &ret_llty(g));
                let raises = self.raising.contains(func.as_str());
                self.emit_call(
                    c,
                    &format!("{dst} = "),
                    &format!("tailcc {} {}({a})", llty(g.ret), mangle(func)),
                    raises,
                );
            }
            Rhs::Apply { clo, args } => {
                let mut a = vec![format!("ptr {}", var(*clo))];
                a.extend(self.typed_arg_list(f, args, None));
                let a = self.pass_args(c, &a, "ptr");
                self.emit_call(
                    c,
                    &format!("{dst} = "),
                    &format!("tailcc ptr @cirka_apply_{}({a})", args.len()),
                    true,
                );
            }
            Rhs::MkClosure { func, args } | Rhs::MkThunk { func, args } => {
                let is_clo = matches!(rhs, Rhs::MkClosure { .. });
                let g = self.funcs[func.as_str()];
                let tys = g.param_tys();
                let arity = g.params.len() - args.len();
                let nptr = tys[..args.len()].iter().filter(|t| t.is_ptr()).count();
                // A thunk that raised keeps the exception in word 1
                // (05-runtime.md §6.4): with exceptions, a thunk without
                // captured values has room for it.
                let size = if !is_clo && args.is_empty() && self.unwinding {
                    24
                } else {
                    16 + 8 * args.len()
                };
                let obj = self.alloc_obj(c, size);
                let (k, tag, stub) = if is_clo {
                    self.clo_stubs.insert((func.clone(), args.len()));
                    (kind::FUN, arity as u32, clo_stub_name(func, args.len()))
                } else {
                    self.thunk_stubs.insert(func.clone(), ());
                    (
                        kind::THUNK,
                        0,
                        format!("@\"{}$thk\"", &mangle(func)[2..mangle(func).len() - 1]),
                    )
                };
                c.line(&format!(
                    "store atomic i64 {}, ptr {obj} unordered, align 8{TBAA_HEADER}",
                    header_word(1, tag, nptr, k)
                ));
                Self::store_field(c, &obj, 0, Ty::Ptr, &stub);
                for (i, a) in args.iter().enumerate() {
                    let v = self.operand(a);
                    let slot = capture_slot(&tys[..args.len()], i);
                    Self::store_field(c, &obj, 1 + slot, tys[i], &v);
                }
                c.line(&format!("{dst} = getelementptr i8, ptr {obj}, i64 0"));
            }
            Rhs::Force(v) if c.static_objs.contains(v) => {
                c.line(&format!("{dst} = getelementptr i8, ptr {}, i64 0", var(*v)));
            }
            Rhs::Force(v) => {
                let o = var(*v);
                let kp = Self::gep(c, &o, 7);
                let k = c.t();
                c.line(&format!(
                    "{k} = load atomic i8, ptr {kp} unordered, align 1"
                ));
                let rel = c.t();
                c.line(&format!("{rel} = sub i8 {k}, {}", kind::THUNK));
                let lazy = c.t();
                c.line(&format!("{lazy} = icmp ult i8 {rel}, 3"));
                let slow = self.fresh_label("force.slow");
                let done = self.fresh_label("force.done");
                let start = c.cur.clone();
                c.line(&format!("br i1 {lazy}, label %{slow}, label %{done}"));
                c.label(&slow);
                let r = c.t();
                c.line(&format!("{r} = call ptr @cirka_force(ptr {o})"));
                if self.unwinding {
                    // A thunk whose evaluation raised: null, with the
                    // exception pending (05-runtime.md §6.2).
                    let raised = c.t();
                    c.line(&format!("{raised} = icmp eq ptr {r}, null"));
                    self.raise_if(c, &raised, None);
                }
                let slow_end = c.cur.clone();
                c.line(&format!("br label %{done}"));
                c.label(&done);
                c.line(&format!(
                    "{dst} = phi ptr [ {o}, %{start} ], [ {r}, %{slow_end} ]"
                ));
            }
            Rhs::DropReuse(v) => {
                c.line(&format!(
                    "{dst} = call ptr @cirka_drop_reuse(ptr {})",
                    var(*v)
                ));
            }
            Rhs::Extern { func, args } => {
                let d = m.extern_decl(func).expect("ICE: undeclared extern");
                if self.bytes_op(c, dst, d, args) || self.errno_op(c, dst, d) {
                    return;
                }
                match (&d.kind, &d.c_sig) {
                    (ExternKind::Addr, _) => {
                        c.line(&format!("{dst} = ptrtoint ptr @{} to i64", d.symbol()));
                        return;
                    }
                    (ExternKind::Callback(_), _) => {
                        let env = self.operand(&args[0]);
                        c.line(&format!(
                            "{dst} = call i64 @cirka_callback_new(ptr @\"cb.{func}\", ptr {env})"
                        ));
                        return;
                    }
                    (_, Some(sig)) => {
                        self.c_call(c, dst, d, sig, args, bound);
                        return;
                    }
                    (_, None) => {}
                }
                let tys: Vec<Ty> = d.params.iter().map(|p| p.0).collect();
                let a = self.typed_args(f, args, Some(&tys));
                let func = if tys == [Ty::F64] && d.ret == Some(Ty::F64) {
                    libm_intrinsic(func)
                } else {
                    func.to_string()
                };
                match d.ret {
                    Some(t) => c.line(&format!("{dst} = call {} @{func}({a})", llty(t))),
                    None => {
                        c.line(&format!("call void @{func}({a})"));
                        if bound {
                            c.line(&format!("{dst} = add i64 0, 0"));
                        }
                    }
                }
                if self.unwinding && d.raises() {
                    // The runtime function reported an error through the
                    // pending slot (05-runtime.md §6.2).
                    let p = c.t();
                    c.line(&format!("{p} = call ptr @cirka_exception_pending()"));
                    let e = c.t();
                    c.line(&format!("{e} = icmp ne ptr {p}, null"));
                    self.raise_if(c, &e, None);
                }
            }
            Rhs::Global(gname) => {
                c.line(&format!(
                    "{dst} = getelementptr i8, ptr @\"g.{gname}\", i64 0"
                ));
            }
        }
    }

    /// A call of a foreign function: converts the `i64` / `f64` arguments
    /// to the C types (aggregates from their addresses) and the result
    /// back (08-ffi.md §7.2).
    fn c_call(
        &mut self,
        c: &mut FnCtx<'_>,
        dst: &str,
        d: &cirka_mir::ExternDecl,
        sig: &cirka_mir::CSig,
        args: &[Operand],
        bound: bool,
    ) {
        let mut ops: Vec<String> = args.iter().map(|a| self.operand(a)).collect();
        let dynamic = d.kind == ExternKind::Dynamic;
        let callee = if dynamic {
            let fp = ops.remove(0);
            let x = c.t();
            c.line(&format!("{x} = inttoptr i64 {fp} to ptr"));
            x
        } else if sig.variadic.is_none()
            && sig.params == [cirka_mir::CType::Scalar(cirka_mir::CTy::F64)]
            && sig.ret == cirka_mir::CType::Scalar(cirka_mir::CTy::F64)
        {
            format!("@{}", libm_intrinsic(d.symbol()))
        } else {
            format!("@{}", d.symbol())
        };
        let mut lines = Vec::new();
        let abi = self.target.c_abi;
        let defined = {
            let mut fresh = || c.t();
            let mut e = ffi::Emit {
                lines: &mut lines,
                fresh: &mut fresh,
            };
            ffi::call(
                self.m.ctypes(),
                abi,
                &mut e,
                dst,
                &callee,
                sig,
                dynamic,
                &ops,
            )
        };
        for l in &lines {
            c.line(l);
        }
        if bound && !defined {
            c.line(&format!("{dst} = add i64 0, 0"));
        }
    }

    fn prim(&mut self, c: &mut FnCtx<'_>, dst: &str, p: Prim, args: &[Operand]) {
        use Prim::*;
        // Unchecked accesses are emitted as their checked ones, without the
        // check (`bounds`).
        let access = p;
        let nz = matches!(p, DivNz | RemNz);
        let p = p.checked();
        let a: Vec<String> = args.iter().map(|o| self.operand(o)).collect();
        let bin = |c: &mut FnCtx<'_>, op: &str, ty: &str| {
            c.line(&format!("{dst} = {op} {ty} {}, {}", a[0], a[1]))
        };
        let cmp = |c: &mut FnCtx<'_>, op: &str, ty: &str| {
            let t = c.t();
            c.line(&format!("{t} = {op} {ty} {}, {}", a[0], a[1]));
            c.line(&format!("{dst} = zext i1 {t} to i64"));
        };
        match p {
            Add => bin(c, "add", "i64"),
            Sub => bin(c, "sub", "i64"),
            Mul => bin(c, "mul", "i64"),
            Div | Rem => {
                // A divisor proved non-zero (FEAT-0234) is checked only with
                // the debug runtime, as a compiler bug.
                if !nz || self.opts.debug_rt {
                    let z = c.t();
                    c.line(&format!("{z} = icmp eq i64 {}, 0", a[1]));
                    let msg = if nz {
                        "internal error: proved divisor is zero"
                    } else {
                        "divide by zero"
                    };
                    self.check(c, &z, msg);
                }
                // x / -1 overflows for i64::MIN; follow wrapping semantics.
                let m1 = c.t();
                c.line(&format!("{m1} = icmp eq i64 {}, -1", a[1]));
                let safe = c.t();
                c.line(&format!("{safe} = select i1 {m1}, i64 1, i64 {}", a[1]));
                let q = c.t();
                let op = if p == Div { "sdiv" } else { "srem" };
                c.line(&format!("{q} = {op} i64 {}, {safe}", a[0]));
                let alt = c.t();
                if p == Div {
                    c.line(&format!("{alt} = sub i64 0, {}", a[0]));
                } else {
                    c.line(&format!("{alt} = add i64 0, 0"));
                }
                c.line(&format!("{dst} = select i1 {m1}, i64 {alt}, i64 {q}"));
            }
            Neg => c.line(&format!("{dst} = sub i64 0, {}", a[0])),
            And => bin(c, "and", "i64"),
            Or => bin(c, "or", "i64"),
            Xor => bin(c, "xor", "i64"),
            Shl | Shr | LShr => {
                let s = c.t();
                c.line(&format!("{s} = and i64 {}, 63", a[1]));
                let op = match p {
                    Shl => "shl",
                    Shr => "ashr",
                    _ => "lshr",
                };
                c.line(&format!("{dst} = {op} i64 {}, {s}", a[0]));
            }
            Eq => cmp(c, "icmp eq", "i64"),
            Ne => cmp(c, "icmp ne", "i64"),
            Lt => cmp(c, "icmp slt", "i64"),
            Le => cmp(c, "icmp sle", "i64"),
            Gt => cmp(c, "icmp sgt", "i64"),
            Ge => cmp(c, "icmp sge", "i64"),
            FAdd => bin(c, "fadd", "double"),
            FSub => bin(c, "fsub", "double"),
            FMul => bin(c, "fmul", "double"),
            FDiv => bin(c, "fdiv", "double"),
            FNeg => c.line(&format!("{dst} = fneg double {}", a[0])),
            FEq => cmp(c, "fcmp oeq", "double"),
            FNe => cmp(c, "fcmp une", "double"),
            FLt => cmp(c, "fcmp olt", "double"),
            FLe => cmp(c, "fcmp ole", "double"),
            FGt => cmp(c, "fcmp ogt", "double"),
            FGe => cmp(c, "fcmp oge", "double"),
            I64ToF64 => c.line(&format!("{dst} = sitofp i64 {} to double", a[0])),
            F64ToI64 => c.line(&format!(
                "{dst} = call i64 @llvm.fptosi.sat.i64.f64(double {})",
                a[0]
            )),
            I64ToI32 => c.line(&format!("{dst} = trunc i64 {} to i32", a[0])),
            I32ToI64 => c.line(&format!("{dst} = sext i32 {} to i64", a[0])),
            I64ToI8 => c.line(&format!("{dst} = trunc i64 {} to i8", a[0])),
            I8ToI64 => c.line(&format!("{dst} = sext i8 {} to i64", a[0])),
            F64Bits => c.line(&format!("{dst} = bitcast double {} to i64", a[0])),
            BitsF64 => c.line(&format!("{dst} = bitcast i64 {} to double", a[0])),
            PtrEq => cmp(c, "icmp eq", "ptr"),
            IsUnique => {
                let rc = c.t();
                c.line(&format!(
                    "{rc} = load atomic i32, ptr {} unordered, align 8{TBAA_HEADER}",
                    a[0]
                ));
                let t = c.t();
                c.line(&format!("{t} = icmp eq i32 {rc}, 1"));
                c.line(&format!("{dst} = zext i1 {t} to i64"));
            }
            // The test of `force`: thunk, black hole and indirection are
            // consecutive kinds.
            IsValue => {
                let kp = Self::gep(c, &a[0], 7);
                let k = c.t();
                c.line(&format!(
                    "{k} = load atomic i8, ptr {kp} unordered, align 1"
                ));
                let rel = c.t();
                c.line(&format!("{rel} = sub i8 {k}, {}", kind::THUNK));
                let t = c.t();
                c.line(&format!("{t} = icmp uge i8 {rel}, 3"));
                c.line(&format!("{dst} = zext i1 {t} to i64"));
            }
            BytesNew => c.line(&format!("{dst} = call ptr @cirka_bytes_new(i64 {})", a[0])),
            BytesLen => {
                let l = Self::load_field(c, &a[0], 0, Ty::I64);
                c.line(&format!("{dst} = add i64 {l}, 0"));
            }
            BytesGet | BytesSet => {
                self.bounds(c, access, &a[0], 0, &a[1]);
                let base = Self::gep(c, &a[0], 16);
                let ep = c.t();
                c.line(&format!(
                    "{ep} = getelementptr inbounds i8, ptr {base}, i64 {}",
                    a[1]
                ));
                let p_ = ep;
                if p == BytesGet {
                    let b = c.t();
                    c.line(&format!("{b} = load i8, ptr {p_}, align 1{TBAA_ELEM}"));
                    c.line(&format!("{dst} = zext i8 {b} to i64"));
                } else {
                    let b = c.t();
                    c.line(&format!("{b} = trunc i64 {} to i8", a[2]));
                    c.line(&format!("store i8 {b}, ptr {p_}, align 1{TBAA_ELEM}"));
                    c.line(&format!("{dst} = add i64 0, 0"));
                }
            }
            BytesData => {
                let base = Self::gep(c, &a[0], 16);
                c.line(&format!("{dst} = ptrtoint ptr {base} to i64"));
            }
            ArrayNew => c.line(&format!(
                "{dst} = call ptr @cirka_array_new(i64 {}, ptr {})",
                a[0], a[1]
            )),
            ArrayUnique => self.unique(c, dst, &a[0], "cirka_array_unique"),
            BytesUnique => self.unique(c, dst, &a[0], "cirka_bytes_unique"),
            BytesResize => c.line(&format!(
                "{dst} = call ptr @cirka_bytes_resize(ptr {}, i64 {})",
                a[0], a[1]
            )),
            BytesGetI64 | BytesSetI64 | BytesGetF64 | BytesSetF64 | BytesSetI64Shared
            | BytesSetF64Shared => {
                // 8-byte words: index < len / 8.
                self.bounds(c, access, &a[0], 3, &a[1]);
                let base = Self::gep(c, &a[0], 16);
                let ty = if matches!(p, BytesGetF64 | BytesSetF64 | BytesSetF64Shared) {
                    "double"
                } else {
                    "i64"
                };
                let ep = c.t();
                c.line(&format!(
                    "{ep} = getelementptr inbounds {ty}, ptr {base}, i64 {}",
                    a[1]
                ));
                if matches!(p, BytesGetI64 | BytesGetF64) {
                    c.line(&format!("{dst} = load {ty}, ptr {ep}, align 8{TBAA_ELEM}"));
                } else {
                    c.line(&format!(
                        "store {ty} {}, ptr {ep}, align 8{TBAA_ELEM}",
                        a[2]
                    ));
                    c.line(&format!("{dst} = add i64 0, 0"));
                }
            }
            ArrayLen => {
                let l = Self::load_field(c, &a[0], 0, Ty::I64);
                c.line(&format!("{dst} = add i64 {l}, 0"));
            }
            ThunkInit => {
                // Captured variable `k` (preceded by pointers only) is
                // field 1 + k, after the code pointer.
                let idx = c.t();
                c.line(&format!("{idx} = add i64 {}, 2", a[1]));
                let ep = c.t();
                c.line(&format!(
                    "{ep} = getelementptr inbounds ptr, ptr {}, i64 {idx}",
                    a[0]
                ));
                let old = c.t();
                c.line(&format!("{old} = load ptr, ptr {ep}, align 8"));
                c.line(&format!("store ptr {}, ptr {ep}, align 8", a[2]));
                self.emit_drop(c, &old);
                c.line(&format!("{dst} = add i64 0, 0"));
            }
            CycleCandidate => {
                c.line(&format!("call void @cirka_cycle_candidate(ptr {})", a[0]));
                c.line(&format!("{dst} = add i64 0, 0"));
            }
            BytesGetUnchecked
            | BytesSetUnchecked
            | ArrayGetUnchecked
            | ArraySetUnchecked
            | BytesGetI64Unchecked
            | BytesSetI64Unchecked
            | BytesGetF64Unchecked
            | BytesSetF64Unchecked
            | ArraySetSharedUnchecked
            | BytesSetI64SharedUnchecked
            | BytesSetF64SharedUnchecked
            | DivNz
            | RemNz => unreachable!("normalized by checked()"),
            ArrayGet | ArraySet | ArraySetShared => {
                self.bounds(c, access, &a[0], 0, &a[1]);
                let base = Self::gep(c, &a[0], 16);
                let ep = c.t();
                c.line(&format!(
                    "{ep} = getelementptr inbounds ptr, ptr {base}, i64 {}",
                    a[1]
                ));
                if p == ArrayGet {
                    c.line(&format!("{dst} = load ptr, ptr {ep}, align 8{TBAA_ELEM}"));
                } else {
                    if p == ArraySetShared {
                        self.mark_if_shared(c, &a[0], &a[2]);
                    }
                    let old = c.t();
                    c.line(&format!("{old} = load ptr, ptr {ep}, align 8{TBAA_ELEM}"));
                    c.line(&format!("store ptr {}, ptr {ep}, align 8{TBAA_ELEM}", a[2]));
                    self.emit_drop(c, &old);
                    c.line(&format!("{dst} = add i64 0, 0"));
                }
            }
        }
    }

    fn term(&mut self, c: &mut FnCtx<'_>, bi: usize, t: &Terminator) {
        let f = c.f;
        let _ = bi;
        match t {
            Terminator::Raise(x) => {
                let f = if self.unwinding {
                    "cirka.raise"
                } else {
                    "cirka_raise_abort"
                };
                c.line(&format!("call void @{f}(ptr {})", var(*x)));
                c.line("unreachable");
            }
            Terminator::Ret(o) => {
                let v = self.operand(o);
                c.line(&format!("ret {} {v}", llty(f.ret)));
            }
            Terminator::RetMulti(os) if self.sret_ty(f).is_some() => {
                // Through the result pointer (BUG-0213).
                let rt = ret_llty(f);
                for (i, (o, t)) in os.iter().zip(&f.rets).enumerate() {
                    let v = self.operand(o);
                    let p = c.t();
                    c.line(&format!(
                        "{p} = getelementptr inbounds {rt}, ptr {SRET}, i32 0, i32 {i}"
                    ));
                    c.line(&format!("store {} {v}, ptr {p}", llty(*t)));
                }
                c.line("ret void");
            }
            Terminator::RetMulti(os) => {
                let rt = ret_llty(f);
                let mut agg = "poison".to_string();
                for (i, (o, t)) in os.iter().zip(&f.rets).enumerate() {
                    let v = self.operand(o);
                    let n = c.t();
                    c.line(&format!(
                        "{n} = insertvalue {rt} {agg}, {} {v}, {i}",
                        llty(*t)
                    ));
                    agg = n;
                }
                c.line(&format!("ret {rt} {agg}"));
            }
            Terminator::Jump(b, args) => {
                let vals: Vec<String> = args.iter().map(|a| self.operand(a)).collect();
                let pred = c.cur.clone();
                c.phis.entry(b.0 as usize).or_default().push((vals, pred));
                c.line(&format!("br label %{}", bb_label(b.0 as usize)));
            }
            Terminator::Switch {
                scrut,
                arms,
                default,
            } => {
                let s = var(*scrut);
                // A switch over every constructor of a type cannot miss:
                // its last arm takes the default, so one constructor needs
                // no test of the tag (FEAT-0093). The checking runtime keeps
                // the panic, which catches an unevaluated scrutinee.
                let (arms, default) = match (default, arms.split_last()) {
                    (None, Some((last, rest)))
                        if !self.opts.debug_rt && self.covers_all_ctors(arms) =>
                    {
                        (rest, Some(&last.1))
                    }
                    _ => (&arms[..], default.as_ref()),
                };
                if arms.is_empty()
                    && let Some(d) = default
                {
                    c.line(&format!("br label %{}", bb_label(d.0 as usize)));
                    return;
                }
                let dflt = match default {
                    Some(d) => bb_label(d.0 as usize),
                    None => self.fresh_label("sw.none"),
                };
                let sty = f.ty(*scrut);
                let (val, ty) = if sty == Ty::Ptr {
                    let tp = Self::gep(c, &s, 4);
                    let tag = c.t();
                    // No `!range`: it made mandelbrot 10% slower and helped
                    // nowhere (FEAT-0058).
                    c.line(&format!("{tag} = load i16, ptr {tp}, align 4{TBAA_HEADER}"));
                    (tag, "i16")
                } else {
                    (s.clone(), llty(sty))
                };
                let mut cases = Vec::new();
                for (case, b) in arms {
                    let k = match case {
                        Case::Ctor(ct) => self.m.ctor(*ct).tag as i64,
                        Case::Int(i) => *i,
                    };
                    cases.push(format!("{ty} {k}, label %{}", bb_label(b.0 as usize)));
                }
                c.line(&format!(
                    "switch {ty} {val}, label %{dflt} [ {} ]",
                    cases.join(" ")
                ));
                if default.is_none() {
                    c.label(&dflt);
                    self.emit_panic(c, "no matching switch arm");
                }
            }
            Terminator::TailCall { func, args }
                if *func == f.name && args.len() == f.params.len() =>
            {
                let vals = args.iter().map(|a| self.operand(a)).collect();
                c.self_tail.push((vals, c.cur.clone()));
                c.line("br label %tailrec");
            }
            Terminator::TailCall { func, args } => self.musttail_call(c, func, args),
            Terminator::Panic(msg) if self.unwinding => {
                let s = self.string_obj(msg.as_bytes());
                c.line(&format!("call void @cirka.raise(ptr {s})"));
                c.line("unreachable");
            }
            Terminator::Panic(msg) => self.emit_panic(c, msg),
            Terminator::Unreachable => c.line("unreachable"),
        }
    }

    /// `f$clo(env, a1..an)`: entry stub of closures over `f` with `ncap`
    /// captured values.
    fn closure_stub(&mut self, fname: &str, ncap: usize) {
        let g = self.funcs[fname];
        let tys = g.param_tys();
        let arity = g.params.len() - ncap;
        let mn = mangle(fname);
        let stub = clo_stub_name(fname, ncap);
        let mut c = FnCtx::stub(g);
        let raises = self.raising.contains(fname);
        let mut caps = Vec::new();
        for i in 0..ncap {
            let slot = capture_slot(&tys[..ncap], i);
            caps.push(Self::load_field(&mut c, "%env", 1 + slot, tys[i]));
        }
        let borrowed = g.params[..ncap].iter().any(|p| p.own == Own::Borrowed);
        let args: Vec<String> = (0..arity).map(|i| format!("ptr %a{i}")).collect();
        let mut call_args: Vec<String> = caps
            .iter()
            .enumerate()
            .map(|(i, v)| format!("{} {v}", llty(tys[i])))
            .collect();
        call_args.extend(args.iter().cloned());
        if !borrowed {
            let rc = c.t();
            c.line(&format!(
                "{rc} = load atomic i32, ptr %env unordered, align 8{TBAA_HEADER}"
            ));
            let u = c.t();
            c.line(&format!("{u} = icmp eq i32 {rc}, 1"));
            c.line(&format!("br i1 {u}, label %unique, label %shared"));
            c.label("unique");
            self.free_obj(&mut c, "%env", 16 + 8 * ncap);
            c.line("br label %go");
            c.label("shared");
            for (i, v) in caps.iter().enumerate() {
                if tys[i].is_ptr() {
                    self.emit_dup(&mut c, v);
                }
            }
            self.emit_drop(&mut c, "%env");
            c.line("br label %go");
            c.label("go");
            let ca = self.pass_args(&mut c, &call_args, &ret_llty(g));
            let r = c.t();
            c.line(&format!("{r} = musttail call tailcc ptr {mn}({ca})"));
            c.line(&format!("ret ptr {r}"));
        } else {
            for (i, v) in caps.iter().enumerate() {
                if tys[i].is_ptr() && g.params[i].own == Own::Owned {
                    self.emit_dup(&mut c, v);
                }
            }
            // The closure stays alive during the call (its borrowed
            // captured values are the callee's): the landing pad drops it
            // if the call raises.
            let ca = self.pass_args(&mut c, &call_args, &ret_llty(g));
            let r = c.t();
            if raises {
                c.line(&format!(
                    "{r} = invoke tailcc ptr {mn}({ca}) to label %ok unwind label %unwind"
                ));
                c.label("ok");
                c.has_pad = true;
            } else {
                c.line(&format!("{r} = call tailcc ptr {mn}({ca})"));
            }
            self.emit_drop(&mut c, "%env");
            c.line(&format!("ret ptr {r}"));
            if raises {
                c.label("unwind");
                c.line("%lp = landingpad { ptr, i32 } cleanup");
                self.emit_drop(&mut c, "%env");
                c.line("resume { ptr, i32 } %lp");
            }
        }
        let mut params = vec!["ptr %env".to_string()];
        params.extend(args.iter().cloned());
        let (params, loads) = self.take_params(&params, "ptr");
        let _ = writeln!(
            self.out,
            "define internal tailcc ptr {stub}({params}) #{}{} {{\nentry:\n{loads}{}}}\n",
            if raises { 4 } else { 0 },
            personality(c.has_pad),
            c.body
        );
    }

    /// `f$thk(t)`: C-ABI entry stub called by `cirka_force`.
    fn thunk_stub(&mut self, fname: &str) {
        let g = self.funcs[fname];
        let tys = g.param_tys();
        let mn = mangle(fname);
        let stub = format!("@\"{}$thk\"", &mn[2..mn.len() - 1]);
        let mut c = FnCtx::stub(g);
        let raises = self.raising.contains(fname);
        let mut call_args = Vec::new();
        for i in 0..tys.len() {
            let slot = capture_slot(&tys, i);
            let v = Self::load_field(&mut c, "%t", 1 + slot, tys[i]);
            if tys[i].is_ptr() && g.params[i].own == Own::Owned {
                // A thunk is evaluated once (it is a BLACKHOLE meanwhile), so
                // an owned captured value is moved out of it, not dup'ed:
                // `cirka_force` skips the null slot (04-memory-model.md §4).
                let p = Self::gep(&mut c, "%t", 8 + 8 * (1 + slot));
                c.line(&format!("store ptr null, ptr {p}, align 8"));
            }
            call_args.push(format!("{} {v}", llty(tys[i])));
        }
        let ca = self.pass_args(&mut c, &call_args, &ret_llty(g));
        let r = c.t();
        if raises {
            // The exception stops here (`cirka_force`'s Rust frames are
            // not unwound): it becomes pending and the result is null,
            // which `evaluate` takes for a raise (05-runtime.md §6.3, 6.4).
            c.line(&format!(
                "{r} = invoke tailcc ptr {mn}({ca}) to label %ok unwind label %raised"
            ));
            c.label("ok");
            c.line(&format!("ret ptr {r}"));
            c.label("raised");
            c.line("%lp = landingpad { ptr, i32 } catch ptr null");
            c.line("%ue = extractvalue { ptr, i32 } %lp, 0");
            c.line("call void @cirka_exception_pend(ptr %ue)");
            c.line("ret ptr null");
            c.has_pad = true;
        } else {
            c.line(&format!("{r} = call tailcc ptr {mn}({ca})"));
            c.line(&format!("ret ptr {r}"));
        }
        let _ = writeln!(
            self.out,
            "define internal ptr {stub}(ptr %t) #0{} {{\nentry:\n{}}}\n",
            personality(c.has_pad),
            c.body
        );
    }

    /// Generic eval/apply for `n` arguments. The exact call of a function
    /// of arity `n`, the common case, is a short entry that saves no
    /// registers (FEAT-1015); everything else (a partial application, an
    /// over-application, a PAP, a thunk) is `cirka_apply_{n}_slow`, which
    /// is not inlined into it.
    fn apply_helper(&mut self, n: usize) {
        let mut s = String::new();
        let args: Vec<String> = (1..=n).map(|i| format!("%a{i}")).collect();
        let typed = |f: &str, xs: &[String]| {
            let mut v = vec![format!("ptr {f}")];
            v.extend(xs.iter().map(|a| format!("ptr {a}")));
            v
        };
        // A call of `f` with `xs`: the stores of the arguments past the
        // registers (temporaries named after `tmp`), and the arguments of
        // the call (`pass_args`, BUG-0065).
        let call = |me: &mut Self, f: &str, xs: &[String], tmp: &str| {
            me.pass_args_text(&typed(f, xs), "ptr", tmp)
        };
        let (params, loads) = self.take_params(&typed("%f", &args), "ptr");
        // With exceptions, the helpers propagate those of the code they
        // call: not `nounwind` (#4), and the slow one cleans up what it
        // holds across a call (an over-application's remaining arguments)
        // and raises when a thunk it forces raised (05-runtime.md §6).
        let unw = self.unwinding;
        let attrs = if unw { "#4" } else { "#0" };
        let drops = |xs: &[String]| {
            xs.iter()
                .map(|a| format!("  call void @cirka_drop(ptr {a})\n"))
                .collect::<String>()
        };
        let _ = writeln!(
            s,
            "define internal tailcc ptr @cirka_apply_{n}({params}) hot {attrs} {{"
        );
        let _ = write!(
            s,
            "entry:\n{loads}  %kp = getelementptr inbounds i8, ptr %f, i64 7\n  %k = load atomic i8, ptr %kp unordered, align 1\n",
        );
        let _ = writeln!(
            s,
            "  %isfun = icmp eq i8 %k, {}\n  br i1 %isfun, label %fun, label %slow",
            kind::FUN
        );
        let _ = writeln!(
            s,
            "fun:\n  %arp = getelementptr inbounds i8, ptr %f, i64 4\n  %ar = load i16, ptr %arp, align 4\n  %ex = icmp eq i16 %ar, {n}\n  br i1 %ex, label %exact, label %slow"
        );
        let (st, a) = call(self, "%f", &args, "%ex");
        let _ = writeln!(
            s,
            "exact:\n  %cp = getelementptr inbounds i8, ptr %f, i64 8\n  %code = load ptr, ptr %cp, align 8\n{st}  %re = musttail call tailcc ptr %code({a})\n  ret ptr %re"
        );
        let (st, a) = call(self, "%f", &args, "%sl");
        let _ = writeln!(
            s,
            "slow:\n{st}  %rs = musttail call tailcc ptr @cirka_apply_{n}_slow({a})\n  ret ptr %rs\n}}\n"
        );
        let _ = writeln!(
            s,
            "define internal tailcc ptr @cirka_apply_{n}_slow({params}) noinline {attrs}{} {{",
            personality(unw && n > 1)
        );
        s.push_str("entry:\n");
        s.push_str(&loads);
        s.push_str(
            "  %kp = getelementptr inbounds i8, ptr %f, i64 7\n  %k = load atomic i8, ptr %kp unordered, align 1\n",
        );
        let _ = writeln!(
            s,
            "  switch i8 %k, label %other [ i8 {}, label %fun i8 {}, label %pap ]",
            kind::FUN,
            kind::PAP
        );
        // FUN
        s.push_str("fun:\n  %arp = getelementptr inbounds i8, ptr %f, i64 4\n  %ar16 = load i16, ptr %arp, align 4\n  %ar = zext i16 %ar16 to i64\n");
        s.push_str("  %cp = getelementptr inbounds i8, ptr %f, i64 8\n  %code = load ptr, ptr %cp, align 8\n");
        let mut cases = vec![format!("i64 {n}, label %exact")];
        for k in 1..n {
            cases.push(format!("i64 {k}, label %over{k}"));
        }
        let _ = writeln!(s, "  switch i64 %ar, label %under [ {} ]", cases.join(" "));
        let (st, a) = call(self, "%f", &args, "%ex");
        let _ = writeln!(
            s,
            "exact:\n{st}  %re = musttail call tailcc ptr %code({a})\n  ret ptr %re"
        );
        for k in 1..n {
            let (st1, a1) = call(self, "%f", &args[..k], &format!("%ov{k}"));
            let (st2, a2) = call(self, &format!("%ro{k}"), &args[k..], &format!("%ow{k}"));
            if unw {
                let _ = writeln!(
                    s,
                    "over{k}:\n{st1}  %ro{k} = invoke tailcc ptr %code({a1}) to label %over{k}.ok unwind label %over{k}.lp\nover{k}.ok:\n{st2}  %rr{k} = musttail call tailcc ptr @cirka_apply_{}({a2})\n  ret ptr %rr{k}\nover{k}.lp:\n  %lo{k} = landingpad {{ ptr, i32 }} cleanup\n{}  resume {{ ptr, i32 }} %lo{k}",
                    n - k,
                    drops(&args[k..])
                );
                continue;
            }
            let _ = writeln!(
                s,
                "over{k}:\n{st1}  %ro{k} = call tailcc ptr %code({a1})\n{st2}  %rr{k} = musttail call tailcc ptr @cirka_apply_{}({a2})\n  ret ptr %rr{k}",
                n - k
            );
        }
        s.push_str("under:\n");
        let _ = writeln!(s, "  %arr = alloca [{n} x ptr], align 8");
        for (i, a) in args.iter().enumerate() {
            let _ = writeln!(
                s,
                "  %ap{i} = getelementptr inbounds ptr, ptr %arr, i64 {i}\n  store ptr {a}, ptr %ap{i}, align 8"
            );
        }
        let _ = writeln!(
            s,
            "  %newpap = call ptr @cirka_mk_pap(ptr %f, i64 {n}, ptr %arr)\n  ret ptr %newpap"
        );
        // PAP
        s.push_str("pap:\n  %mp = getelementptr inbounds i8, ptr %f, i64 4\n  %m16 = load i16, ptr %mp, align 4\n  %m = zext i16 %m16 to i64\n");
        s.push_str(
            "  %gp = getelementptr inbounds i8, ptr %f, i64 8\n  %g = load ptr, ptr %gp, align 8\n",
        );
        s.push_str("  %garp = getelementptr inbounds i8, ptr %g, i64 4\n  %gar16 = load i16, ptr %garp, align 4\n  %gar = zext i16 %gar16 to i64\n");
        s.push_str("  %rem = sub i64 %gar, %m\n");
        let mut rcases = Vec::new();
        for k in 1..n {
            rcases.push(format!("i64 {k}, label %pover{k}"));
        }
        let _ = writeln!(
            s,
            "  switch i64 %rem, label %punpack [ {} ]",
            rcases.join(" ")
        );
        for k in 1..n {
            let (st1, a1) = call(self, "%f", &args[..k], &format!("%po{k}"));
            let (st2, a2) = call(self, &format!("%pr{k}"), &args[k..], &format!("%pw{k}"));
            if unw {
                let _ = writeln!(
                    s,
                    "pover{k}:\n{st1}  %pr{k} = invoke tailcc ptr @cirka_apply_{k}({a1}) to label %pover{k}.ok unwind label %pover{k}.lp\npover{k}.ok:\n{st2}  %prr{k} = musttail call tailcc ptr @cirka_apply_{}({a2})\n  ret ptr %prr{k}\npover{k}.lp:\n  %lq{k} = landingpad {{ ptr, i32 }} cleanup\n{}  resume {{ ptr, i32 }} %lq{k}",
                    n - k,
                    drops(&args[k..])
                );
                continue;
            }
            let _ = writeln!(
                s,
                "pover{k}:\n{st1}  %pr{k} = call tailcc ptr @cirka_apply_{k}({a1})\n{st2}  %prr{k} = musttail call tailcc ptr @cirka_apply_{}({a2})\n  ret ptr %prr{k}",
                n - k
            );
        }
        // rem >= n: unpack the PAP and apply the function to all arguments.
        let mut jcases = Vec::new();
        for j in 1..=MAX_CLOSURE_ARITY.saturating_sub(n) {
            jcases.push(format!("i64 {j}, label %unpack{j}"));
        }
        let (bad, _) = self.panic_msg("bad partial application");
        let _ = writeln!(
            s,
            "punpack:\n  switch i64 %m, label %bad [ {} ]",
            jcases.join(" ")
        );
        let _ = writeln!(
            s,
            "bad:\n  call void @cirka_panic(ptr {bad}, i64 23)\n  unreachable"
        );
        for j in 1..=MAX_CLOSURE_ARITY.saturating_sub(n) {
            let ys: Vec<String> = (1..=j).map(|i| format!("%y{j}_{i}")).collect();
            let _ = writeln!(s, "unpack{j}:");
            for (i, y) in ys.iter().enumerate() {
                let _ = writeln!(
                    s,
                    "  %yp{j}_{i} = getelementptr inbounds i8, ptr %f, i64 {}\n  {y} = load ptr, ptr %yp{j}_{i}, align 8",
                    16 + 8 * i
                );
            }
            let _ = writeln!(
                s,
                "  %rc{j} = load atomic i32, ptr %f unordered, align 8\n  %u{j} = icmp eq i32 %rc{j}, 1\n  br i1 %u{j}, label %uq{j}, label %sh{j}"
            );
            let _ = writeln!(
                s,
                "uq{j}:\n  call void @cirka_free_raw(ptr %f)\n  br label %go{j}"
            );
            let _ = writeln!(s, "sh{j}:\n  call void @cirka_dup(ptr %g)");
            for y in &ys {
                let _ = writeln!(s, "  call void @cirka_dup(ptr {y})");
            }
            let _ = writeln!(s, "  call void @cirka_drop(ptr %f)\n  br label %go{j}");
            let mut all = ys.clone();
            all.extend(args.iter().cloned());
            let (st, a) = call(self, "%g", &all, &format!("%gx{j}"));
            let _ = writeln!(
                s,
                "go{j}:\n{st}  %ru{j} = musttail call tailcc ptr @cirka_apply_{}({a})\n  ret ptr %ru{j}",
                j + n
            );
        }
        // THUNK / IND: evaluate, then apply.
        let (st, a) = call(self, "%v", &args, "%ot");
        if unw {
            // A thunk that raised: drop the arguments, raise.
            let _ = writeln!(
                s,
                "other:\n  %v = call ptr @cirka_force(ptr %f)\n  %raised = icmp eq ptr %v, null\n  br i1 %raised, label %other.exc, label %other.ok, !prof !1\nother.exc:\n{}  call void @cirka.raise_pending()\n  unreachable\nother.ok:\n{st}  %rv = musttail call tailcc ptr @cirka_apply_{n}({a})\n  ret ptr %rv\n}}\n",
                drops(&args)
            );
        } else {
            let _ = writeln!(
                s,
                "other:\n  %v = call ptr @cirka_force(ptr %f)\n{st}  %rv = musttail call tailcc ptr @cirka_apply_{n}({a})\n  ret ptr %rv\n}}\n"
            );
        }
        self.out.push_str(&s);
    }

    /// A static global (FEAT-1006): the constructor object itself, with
    /// reference count 0 (immortal, a constant: FEAT-1020) and its fields
    /// in slot order. A field narrower than a word holds its value in the
    /// low bytes, as a `store` of that width writes it.
    fn static_global(&mut self, name: &str, sc: &StaticCon) {
        let def = self.m.ctor(sc.ctor);
        let mut slots = vec![(String::new(), String::new()); def.fields.len()];
        for (i, f) in sc.fields.iter().enumerate() {
            let ty = def.fields[i].ty;
            slots[def.slot(i)] = match f {
                StaticField::Const(Const::Int(n, _)) => {
                    let w = match ty {
                        Ty::I32 => *n as u32 as u64,
                        Ty::I8 => *n as u8 as u64,
                        _ => *n as u64,
                    };
                    ("i64".to_string(), (w as i64).to_string())
                }
                StaticField::Const(Const::Float(x)) => {
                    ("double".to_string(), format!("0x{:016X}", x.to_bits()))
                }
                StaticField::Const(Const::Str(b)) => ("ptr".to_string(), self.string_obj(b)),
                StaticField::Global(h) => ("ptr".to_string(), format!("@\"g.{h}\"")),
                StaticField::Fieldless(c) => ("ptr".to_string(), self.static_con(*c)),
            };
        }
        let tys: Vec<&str> = slots.iter().map(|(t, _)| t.as_str()).collect();
        let vals: Vec<String> = slots.iter().map(|(t, v)| format!("{t} {v}")).collect();
        let _ = writeln!(
            self.globals,
            "@\"g.{name}\" = internal constant {{ i64, {} }} {{ i64 {}, {} }}, align {}",
            tys.join(", "),
            header_word(0, def.tag, def.nptr(), kind::CON),
            vals.join(", "),
            static_align(8 + 8 * slots.len())
        );
    }

    fn entry_and_cafs(&mut self) {
        let m = self.m;
        for gl in &m.globals {
            if let Some(sc) = self.static_globals.get(&gl.name).cloned() {
                self.static_global(&gl.name, &sc);
                continue;
            }
            let mn = mangle(&gl.init);
            let stub = format!("@\"{}$thk\"", &mn[2..mn.len() - 1]);
            // With exceptions, word 1 keeps the exception of a CAF whose
            // evaluation raised (05-runtime.md §6.4).
            let (ty, extra) = if self.unwinding {
                ("{ i64, ptr, ptr }", ", ptr null")
            } else {
                ("{ i64, ptr }", "")
            };
            let _ = writeln!(
                self.globals,
                "@\"g.{}\" = internal global {ty} {{ i64 {}, ptr {stub}{extra} }}, align 16",
                gl.name,
                header_word(0, 0, 0, kind::THUNK)
            );
        }
        let roots: Vec<String> = m
            .globals
            .iter()
            .filter(|g| !self.static_globals.contains_key(&g.name))
            .map(|g| format!("ptr @\"g.{}\"", g.name))
            .collect();
        // Hidden in a library: the runtime linked with it reaches them,
        // and nothing outside does (ADR-236).
        let vis = if self.opts.library { "hidden " } else { "" };
        let _ = writeln!(
            self.globals,
            "@cirka_caf_roots = {vis}global [{} x ptr] [{}], align 8\n@cirka_caf_count = {vis}global i64 {}",
            roots.len(),
            roots.join(", "),
            roots.len()
        );
        if self.opts.library {
            self.library_entry();
        } else if let Some(main) = self.funcs.get("main") {
            let ret = main.ret;
            // An exception nothing caught stops at `cirka_main`, after every
            // frame cleaned up: it is reported and the exit code is 1
            // (05-runtime.md §6.3).
            let catches = self.raising.contains("main");
            let _ = writeln!(
                self.out,
                "define i64 @cirka_main(){}{} {{\nentry:",
                target_group(self.target),
                personality(catches)
            );
            // The uncaught-exception hook, first (05-runtime.md §6.5): only
            // in a program that has one.
            let hook = m
                .uncaught_hook
                .as_deref()
                .and_then(|h| self.funcs.get(h).copied());
            if hook.is_some() {
                self.out
                    .push_str("  call void @cirka_exception_hook(ptr @cirka.uncaught_hook)\n");
            }
            if self.unwinding {
                self.out.push_str("  call void @cirka_exception_enable()\n");
            }
            if m.collect_cycles {
                self.out.push_str("  call void @cirka_cycles_enable()\n");
            }
            if catches {
                let _ = writeln!(
                    self.out,
                    "  %r = invoke tailcc {} {}() to label %ok unwind label %uncaught\nuncaught:\n  %lp = landingpad {{ ptr, i32 }} catch ptr null\n  %ue = extractvalue {{ ptr, i32 }} %lp, 0\n  %code = call i64 @cirka_uncaught(ptr %ue)\n  ret i64 %code\nok:",
                    llty(ret),
                    mangle("main")
                );
            } else {
                let _ = writeln!(
                    self.out,
                    "  %r = call tailcc {} {}()",
                    llty(ret),
                    mangle("main")
                );
            }
            match ret {
                Ty::I64 => self.out.push_str("  ret i64 %r\n}\n"),
                Ty::I32 | Ty::I8 => {
                    let _ = writeln!(
                        self.out,
                        "  %x = sext {} %r to i64\n  ret i64 %x\n}}",
                        llty(ret)
                    );
                }
                _ => self.out.push_str("  ret i64 0\n}\n"),
            }
            if let Some(h) = hook {
                self.uncaught_hook_entry(h);
            }
        }
        self.out.push_str(concat!(
            "\n!0 = !{!\"branch_weights\", i32 2000, i32 1}\n",
            "!1 = !{!\"branch_weights\", i32 1, i32 2000}\n",
            // TBAA (07-backend.md §2.1): object headers and fields never
            // overlap within a live object.
            "!2 = !{!\"cirka\"}\n",
            "!3 = !{!\"cirka.header\", !2, i64 0}\n",
            "!4 = !{!\"cirka.field\", !2, i64 0}\n",
            "!5 = !{!3, !3, i64 0}\n",
            "!6 = !{!4, !4, i64 0}\n",
            "!7 = !{!\"cirka.elem\", !2, i64 0}\n",
            "!8 = !{!7, !7, i64 0}\n",
            // The loop of the inline byte search is not unrolled (FEAT-1025).
            "!9 = distinct !{!9, !10}\n",
            "!10 = !{!\"llvm.loop.unroll.disable\"}\n",
        ));
        // The C ABI entry through which the runtime applies a closure (a
        // new thread runs its IO action, 05-runtime.md §9.1; the event
        // loop runs a callback). `hot`, as the closure calls: LLVM puts
        // them in `.text.hot.`, next to the runtime's functions that run
        // for each operation (FEAT-1023).
        if self.unwinding {
            // An exception nothing caught in a thread, a callback of the
            // event loop or a job of the pool ends the process (05-runtime.md
            // §6.3): the runtime's frames are not unwound.
            let _ = writeln!(
                self.out,
                "define {vis}ptr @cirka_call_1(ptr %f, ptr %a) hot #0 personality ptr @cirka_personality {{\nentry:\n  %r = invoke tailcc ptr @cirka_apply_1(ptr %f, ptr %a) to label %ok unwind label %uncaught\nok:\n  ret ptr %r\nuncaught:\n  %lp = landingpad {{ ptr, i32 }} catch ptr null\n  %ue = extractvalue {{ ptr, i32 }} %lp, 0\n  call void @cirka_uncaught_exit(ptr %ue)\n  unreachable\n}}",
            );
            // Raising (07-backend.md §2): the runtime puts the value in the
            // thread's exception state, and the unwinder runs the landing
            // pads up to the `catch` (it returns only if none catches).
            let g = target_group(self.target);
            let _ = write!(
                self.out,
                concat!(
                    "define internal void @cirka.raise(ptr %v) cold noinline noreturn{g} {{\n",
                    "entry:\n  %ue = call ptr @cirka_exception_begin(ptr %v)\n",
                    "  %r = call i32 @_Unwind_RaiseException(ptr %ue)\n",
                    "  call void @cirka_exception_fatal(i32 %r)\n  unreachable\n}}\n",
                    "define internal void @cirka.raise_pending() cold noinline noreturn{g} {{\n",
                    "entry:\n  %v = call ptr @cirka_exception_take_pending()\n",
                    "  call void @cirka.raise(ptr %v)\n  unreachable\n}}\n",
                ),
                g = g
            );
        } else {
            let _ = writeln!(
                self.out,
                "define {vis}ptr @cirka_call_1(ptr %f, ptr %a) hot #0 {{\nentry:\n  %r = call tailcc ptr @cirka_apply_1(ptr %f, ptr %a)\n  ret ptr %r\n}}",
            );
        }
        let ts = if self.opts.tsan {
            " sanitize_thread"
        } else {
            ""
        };
        // The attributes a target needs on every function (empty on
        // x86_64-unknown-linux-gnu): `ts` is extended with them.
        let (uw, fp) = target_fn_attrs(self.target);
        let ts = format!("{ts}{fp}");
        let _ = writeln!(self.out, "attributes #0 = {{ nounwind{uw}{ts} }}");
        let _ = writeln!(
            self.out,
            "attributes #1 = {{ nounwind{uw} \"disable-tail-calls\"=\"true\"{ts} }}"
        );
        let _ = writeln!(
            self.out,
            "attributes #2 = {{ cold noinline nounwind{uw}{ts} }}"
        );
        let _ = writeln!(
            self.out,
            "attributes #3 = {{ cold noinline nounwind{uw} \"disable-tail-calls\"=\"true\"{ts} }}"
        );
        if self.unwinding {
            // #0..#3 for the functions that may raise (`unwind::may_raise`):
            // with unwind tables instead of `nounwind`.
            let _ = writeln!(self.out, "attributes #4 = {{ uwtable{ts} }}");
            let _ = writeln!(
                self.out,
                "attributes #5 = {{ uwtable \"disable-tail-calls\"=\"true\"{ts} }}"
            );
            let _ = writeln!(self.out, "attributes #6 = {{ cold noinline uwtable{ts} }}");
            let _ = writeln!(
                self.out,
                "attributes #7 = {{ cold noinline uwtable \"disable-tail-calls\"=\"true\"{ts} }}"
            );
        }
        // The functions without another group (`cirka_main`, raising).
        if !uw.is_empty() || !fp.is_empty() {
            let _ = writeln!(self.out, "attributes #8 = {{{uw}{fp} }}");
        }
    }

    /// The entries of a library (ADR-236..238) in place of `cirka_main`:
    /// `cirka_module_init`, which the runtime's first `cirka_rt_init` calls,
    /// does what `cirka_main` does before `main` (the uncaught-exception
    /// hook, the unwinding mode, the cycle collector); `cirka_tls_addr` gives
    /// the runtime the calling thread's block, which a library's runtime
    /// does not address itself (ADR-237). Both are hidden: only the runtime
    /// linked into the same object calls them.
    fn library_entry(&mut self) {
        let m = self.m;
        let hook = m
            .uncaught_hook
            .as_deref()
            .and_then(|h| self.funcs.get(h).copied());
        self.out
            .push_str("define hidden void @cirka_module_init() nounwind {\nentry:\n");
        if hook.is_some() {
            self.out
                .push_str("  call void @cirka_exception_hook(ptr @cirka.uncaught_hook)\n");
        }
        if self.unwinding {
            self.out.push_str("  call void @cirka_exception_enable()\n");
        }
        if m.collect_cycles {
            self.out.push_str("  call void @cirka_cycles_enable()\n");
        }
        self.out.push_str("  ret void\n}\n");
        self.uses_tls = true;
        self.out.push_str(TLS_ADDR_FN);
        if let Some(h) = hook {
            self.uncaught_hook_entry(h);
        }
    }

    /// `@cirka.uncaught_hook`, the C ABI entry through which the runtime
    /// calls the uncaught-exception hook `h` (`Module::uncaught_hook`,
    /// 05-runtime.md §6.5, 07-backend.md §2) with an exception (owned) and
    /// gets the exit code. The entry drops the exception after a hook that
    /// borrows it. In a program that unwinds exceptions, what the hook
    /// raises and does not catch stops here (the runtime's Rust frames are
    /// not unwound) and is reported without the hook
    /// (`cirka_uncaught_nested`), with exit code 1.
    fn uncaught_hook_entry(&mut self, h: &Function) {
        let call = format!("tailcc i64 {}(ptr %v)", mangle(&h.name));
        let drop = if h.params.first().is_some_and(|p| p.own == Own::Borrowed) {
            "  call void @cirka_drop(ptr %v)\n"
        } else {
            ""
        };
        self.externs
            .entry("cirka_exception_hook".into())
            .or_insert_with(|| "declare void @cirka_exception_hook(ptr) nounwind".into());
        if self.unwinding && self.raising.contains(h.name.as_str()) {
            self.externs
                .entry("cirka_uncaught_nested".into())
                .or_insert_with(|| "declare i64 @cirka_uncaught_nested(ptr) nounwind".into());
            let _ = writeln!(
                self.out,
                "define internal i64 @cirka.uncaught_hook(ptr %v) #2 personality ptr @cirka_personality {{\nentry:\n  %r = invoke {call} to label %ok unwind label %nested\nok:\n{drop}  ret i64 %r\nnested:\n  %lp = landingpad {{ ptr, i32 }} catch ptr null\n  %ue = extractvalue {{ ptr, i32 }} %lp, 0\n{drop}  %c = call i64 @cirka_uncaught_nested(ptr %ue)\n  ret i64 %c\n}}"
            );
        } else {
            let _ = writeln!(
                self.out,
                "define internal i64 @cirka.uncaught_hook(ptr %v) #2 {{\nentry:\n  %r = call {call}\n{drop}  ret i64 %r\n}}"
            );
        }
    }
}

/// Slot (word index after the code pointer) of captured value `i` given
/// the captured types: pointers first, then scalars.
fn capture_slot(tys: &[Ty], i: usize) -> usize {
    if tys[i].is_ptr() {
        tys[..i].iter().filter(|t| t.is_ptr()).count()
    } else {
        tys.iter().filter(|t| t.is_ptr()).count() + tys[..i].iter().filter(|t| !t.is_ptr()).count()
    }
}

/// The LLVM intrinsic for a pure libm function on doubles (one instruction
/// for `sqrt`, and no `errno`: FEAT-0063), or the function itself.
fn libm_intrinsic(func: &str) -> String {
    match func {
        "sqrt" | "fabs" | "floor" | "ceil" | "trunc" => format!("llvm.{func}.f64"),
        f => f.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "type L { Nil = 0 {}, Cons = 1 { h: i64, t: ptr } }

fn len(l: ptr @borrowed, n: i64) -> i64 {
entry:
  switch l { L.Nil => nil, L.Cons => cons }
nil:
  ret n
cons:
  let t = proj l L.Cons.t
  let n1 = prim add(n, 1)
  tailcall len(t, n1)
}

fn main() -> i64 {
entry:
  let e = alloc L.Nil()
  let l = alloc L.Cons(7, e)
  let r = call len(l, 0)
  drop l
  ret r
}
";

    fn ir() -> String {
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), SRC).unwrap();
        emit(&m, Options::default())
    }

    /// Optimization hints (16-performance.md §3, FEAT-0058).
    #[test]
    fn emits_optimization_hints() {
        let ir = ir();
        // Functions do not unwind while panics abort.
        assert!(
            ir.contains("define internal tailcc i64 @\"_C3len\"(ptr %v0.in, i64 %v1.in) #0 {"),
            "{ir}"
        );
        assert!(ir.contains("attributes #0 = { nounwind }"), "{ir}");
        // Fresh objects alias nothing; panics are cold.
        assert!(
            ir.contains("declare noalias nonnull ptr @cirka_alloc(i64) nounwind"),
            "{ir}"
        );
        assert!(ir.contains("cold noreturn nounwind"), "{ir}");
        // Headers and fields have distinct TBAA tags. Counts are read
        // with an atomic (`unordered`) load: another thread may change
        // the count of a shared object meanwhile (05-runtime.md §9.3).
        assert!(ir.contains("load atomic i32, ptr %v"), "{ir}");
        assert!(
            ir.lines()
                .any(|l| l.contains("load atomic i32")
                    && l.contains(" unordered, align 8, !tbaa !5")),
            "{ir}"
        );
        assert!(!ir.lines().any(|l| l.contains("= load i32")), "{ir}");
        // Header stores are atomic too: LLVM forwards a stored header to a
        // later atomic load (a known count folds a drop) only from an
        // atomic store.
        assert!(
            !ir.lines()
                .any(|l| (l.contains("store i32") || l.contains("store i64"))
                    && l.ends_with("!tbaa !5")),
            "{ir}"
        );
        assert!(
            ir.lines()
                .any(|l| l.contains("store atomic i64") && l.contains(" unordered, align 8")),
            "{ir}"
        );
        assert!(
            ir.lines()
                .any(|l| l.contains("load ptr") && l.ends_with("!tbaa !6")),
            "{ir}"
        );
        assert!(ir.contains("!5 = !{!3, !3, i64 0}") && ir.contains("!6 = !{!4, !4, i64 0}"));
        assert!(
            ir.lines()
                .any(|l| l.contains("load i16") && l.ends_with("!tbaa !5")),
            "{ir}"
        );
    }

    /// A switch over every constructor (FEAT-0093) has no default to
    /// panic in: one constructor needs no test of the tag. An incomplete
    /// switch and the checking runtime keep the panic.
    #[test]
    fn exhaustive_switches_need_no_default() {
        let src = "type B { B = 0 { x: i64 } }
type L { Nil = 0 {}, Cons = 1 { h: i64, t: ptr } }

fn get(b: ptr @borrowed) -> i64 {
entry:
  switch b { B.B => one }
one:
  let x = proj b B.B.x
  ret x
}

fn head(l: ptr @borrowed) -> i64 {
entry:
  switch l { L.Cons => cons }
cons:
  let h = proj l L.Cons.h
  ret h
}

fn main() -> i64 {
entry:
  let b = alloc B.B(7)
  let r = call get(b)
  drop b
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let func = function_ir;
        let ir = emit(&m, Options::default());
        let get = func(&ir, "get");
        assert!(
            !get.contains("load i16") && !get.contains("switch"),
            "{get}"
        );
        assert!(!get.contains("cirka_panic"), "{get}");
        // `head` covers `Cons` only: a `Nil` panics.
        let head = func(&ir, "head");
        assert!(head.contains("switch i16"), "{head}");
        assert!(head.contains("cirka_panic"), "{head}");
        let checked = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        let get = func(&checked, "get");
        assert!(
            get.contains("switch i16") && get.contains("cirka_panic"),
            "{get}"
        );
    }

    /// Drop specialization of fields of fields (BUG-0346): `take` matches
    /// a pair and the box in it and keeps a field of each. After Perceus
    /// and the sinking of dups both dups come right before the drop of the
    /// pair, and the pair and then the box get a uniqueness test. When both
    /// are unique, neither field is counted and both cells are freed in
    /// place; a shared box has its field dup'ed and is decremented; a
    /// shared pair has both fields dup'ed.
    #[test]
    fn specializes_the_drops_of_fields_of_fields() {
        let src = "type C { C = 0 { h: ptr, t: ptr } }
type B { B = 0 { p: ptr, n: i64 } }
type I { I = 0 { v: i64 } }
type P { P = 0 { a: ptr, b: ptr, k: i64 } }

fn take(x: ptr) -> ptr {
entry:
  switch x { C.C => c }
c:
  let h = proj x C.C.h
  let b = proj x C.C.t
  switch b { B.B => inner }
inner:
  let p = proj b B.B.p
  let n = proj b B.B.n
  let r = alloc P.P(p, h, n)
  ret r
}

fn main() -> i64 {
entry:
  let i1 = alloc I.I(1)
  let i2 = alloc I.I(2)
  let b1 = alloc B.B(i2, 10)
  let x1 = alloc C.C(i1, b1)
  let r = call take(x1)
  switch r { P.P => out }
out:
  let k = proj r P.P.k
  ret k
}
";
        let mut m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        cirka_mir::perceus::run(&mut m);
        let errs = cirka_mir::verify::verify_module(&m);
        assert!(
            errs.is_empty(),
            "{}",
            cirka_mir::verify::render_errors(&errs)
        );
        let r = cirka_mir::interp::run(&m, b"", 1_000_000).unwrap();
        assert_eq!((r.exit_code, r.leaked), (10, 0));
        // Two uniqueness tests in the optimized runtime's code too.
        let take = function_ir(&emit(&m, Options::default()), "take");
        let tests = take
            .lines()
            .filter(|l| l.starts_with("dspec.uniq") && l.ends_with(':'))
            .count();
        assert_eq!(tests, 2, "{take}");
        // The checking runtime's code calls the runtime for every count,
        // which makes the paths easy to tell apart.
        let checked = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        let take = function_ir(&checked, "take");
        let lines: Vec<&str> = take.lines().collect();
        let labels = |prefix: &str| -> Vec<usize> {
            (0..lines.len())
                .filter(|&i| lines[i].starts_with(prefix) && lines[i].ends_with(':'))
                .collect()
        };
        // In the text: the pair's unique path (holding the box's test: its
        // unique path, shared path and join), then the pair's shared path
        // and join.
        let (uniq, shared, done) = (
            labels("dspec.uniq"),
            labels("dspec.shared"),
            labels("dspec.done"),
        );
        assert_eq!((uniq.len(), shared.len(), done.len()), (2, 2, 2), "{take}");
        let count = |from: usize, to: usize, what: &str| {
            lines[from..to].iter().filter(|l| l.contains(what)).count()
        };
        // Both unique: no count is touched, and both cells are freed.
        assert_eq!(count(uniq[0], shared[0], "@cirka_dup("), 0, "{take}");
        assert_eq!(count(uniq[0], shared[0], "@cirka_drop("), 0, "{take}");
        assert_eq!(count(uniq[1], shared[0], "@cirka_free_raw("), 1, "{take}");
        assert_eq!(count(done[0], shared[1], "@cirka_free_raw("), 1, "{take}");
        // The box shared: its field is dup'ed and the box decremented.
        assert_eq!(count(shared[0], done[0], "@cirka_dup("), 1, "{take}");
        assert_eq!(count(shared[0], done[0], "@cirka_drop("), 1, "{take}");
        // The pair shared: both fields are dup'ed and the pair decremented.
        assert_eq!(count(shared[1], done[1], "@cirka_dup("), 2, "{take}");
        assert_eq!(count(shared[1], done[1], "@cirka_drop("), 1, "{take}");
        // No other dup is left in the function.
        assert_eq!(count(0, lines.len(), "@cirka_dup("), 3, "{take}");
    }

    /// The definition of the function `name` in the LLVM IR `ir`.
    fn function_ir(ir: &str, name: &str) -> String {
        let sig = format!("@\"_C{}{name}\"(", name.len());
        let start = ir
            .lines()
            .position(|l| l.starts_with("define") && l.contains(&sig))
            .unwrap();
        ir.lines()
            .skip(start)
            .take_while(|l| *l != "}")
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A small object is popped from this thread's free list of its size
    /// class inline (FEAT-1027): the list of 24-byte objects (class 2) at
    /// offset 16 of the runtime's thread block and the counter of
    /// allocations at `TLS_ALLOCS`, with `cirka_alloc` only when the list
    /// is empty. An object over `MAX_SMALL` bytes and the debug runtime
    /// call `cirka_alloc`.
    #[test]
    fn allocates_small_objects_inline() {
        let fields: Vec<String> = (0..33).map(|i| format!("f{i}: i64")).collect();
        let args: Vec<String> = (0..33).map(|i| i.to_string()).collect();
        let src = format!(
            "type Pair {{ P = 0 {{ a: i64, b: i64 }} }}
type Big {{ B = 0 {{ {} }} }}

fn main() -> i64 {{
entry:
  let p = alloc Pair.P(1, 2)
  let q = alloc Big.B({})
  drop p
  drop q
  ret 0
}}
",
            fields.join(", "),
            args.join(", ")
        );
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains(
                "@cirka_tls_block = external hidden thread_local(localexec) global [0 x i8], align 64"
            ),
            "{ir}"
        );
        let main = function_ir(&ir, "main");
        let lines: Vec<&str> = main.lines().map(str::trim).collect();
        let tls = lines
            .iter()
            .find(|l| l.ends_with("= call ptr @llvm.threadlocal.address.p0(ptr @cirka_tls_block)"))
            .map(|l| l.split(" = ").next().unwrap())
            .unwrap_or_else(|| panic!("{main}"));
        let head = format!("getelementptr inbounds i8, ptr {tls}, i64 16");
        let i = lines
            .iter()
            .position(|l| l.ends_with(&head))
            .unwrap_or_else(|| panic!("{main}"));
        assert!(lines[i + 1].contains("= load ptr, ptr"), "{main}");
        assert!(
            lines[i + 3].starts_with("br i1 ") && lines[i + 3].ends_with("!prof !1"),
            "{main}"
        );
        assert!(
            main.contains(&format!(
                "getelementptr inbounds i8, ptr {tls}, i64 {TLS_ALLOCS}"
            )),
            "{main}"
        );
        assert!(main.contains("call ptr @cirka_alloc(i64 24)"), "{main}");
        assert!(main.contains("call ptr @cirka_alloc(i64 272)"), "{main}");
        assert_eq!(main.matches("@cirka_tls_block").count(), 1, "{main}");

        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        let main = function_ir(&debug, "main");
        assert!(!main.contains("@cirka_tls_block"), "{main}");
        assert!(main.contains("call ptr @cirka_alloc(i64 24)"), "{main}");
        // Nothing reads the thread block, which is not declared either: an
        // unused declaration does not link with GNU ld (BUG-0044).
        assert!(!debug.contains("@cirka_tls_block"), "{debug}");
    }

    /// A program whose code never reads the runtime's thread block does not
    /// declare it: GNU ld rejects the undefined symbol LLVM writes for an
    /// unused hidden declaration (no TLS type) against the runtime's TLS
    /// definition (BUG-0044).
    #[test]
    fn thread_block_declared_only_when_read() {
        let src = "fn main() -> i64 {
entry:
  ret 7
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(!ir.contains("@cirka_tls_block"), "{ir}");
    }

    /// A dead cell of a known constructor (drop specialization) and the
    /// environment of a closure called once (its stub) go onto this
    /// thread's free list of their size class inline once the runtime set
    /// `free_fast`, counting the free (FEAT-1027); `cirka_free_raw` before
    /// that and with the debug runtime.
    #[test]
    fn frees_known_sizes_inline() {
        let src = "type L { Nil = 0 {}, Cons = 1 { h: i64, t: ptr } }

fn tail(l: ptr @owned) -> ptr {
entry:
  let t = proj l L.Cons.t
  dup t
  drop l
  ret t
}

fn add(x: i64, l: ptr @owned) -> ptr {
entry:
  let r = alloc L.Cons(x, l)
  ret r
}

fn main() -> i64 {
entry:
  let n = alloc L.Nil()
  let c = mkclosure add(5)
  let l = apply c(n)
  let t = call tail(l)
  drop t
  ret 0
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        // The cell of `L.Cons` (24 bytes: class 2, offset 16) in `tail`, and
        // the closure of one capture (24 bytes) in the stub of `add`.
        let stub = ir
            .split("\n\n")
            .find(|f| f.starts_with("define internal tailcc ptr") && f.contains("add"))
            .unwrap_or_else(|| panic!("{ir}"))
            .to_string();
        for (name, body) in [("tail", function_ir(&ir, "tail")), ("stub", stub)] {
            let lines: Vec<&str> = body.lines().map(str::trim).collect();
            let tls = lines
                .iter()
                .find(|l| {
                    l.ends_with("= call ptr @llvm.threadlocal.address.p0(ptr @cirka_tls_block)")
                })
                .map(|l| l.split(" = ").next().unwrap())
                .unwrap_or_else(|| panic!("{name}: {body}"));
            let flag = format!("getelementptr inbounds i8, ptr {tls}, i64 {TLS_FREE_FAST}");
            let i = lines
                .iter()
                .position(|l| l.ends_with(&flag))
                .unwrap_or_else(|| panic!("{name}: {body}"));
            assert!(
                lines[i + 3].starts_with("br i1 ") && lines[i + 3].ends_with("!prof !0"),
                "{name}: {body}"
            );
            for off in [16, TLS_ALLOCS, TLS_FREES, TLS_MAX_LIVE] {
                let g = format!("getelementptr inbounds i8, ptr {tls}, i64 {off}");
                assert!(body.contains(&g), "{name}: {g}: {body}");
            }
            assert!(body.contains("select i1"), "{name}: {body}");
            assert_eq!(
                body.matches("call void @cirka_free_raw(ptr").count(),
                1,
                "{name}: only the path before `free_fast`: {body}"
            );
        }
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        let tail = function_ir(&debug, "tail");
        assert!(!tail.contains("@cirka_tls_block"), "{tail}");
        assert!(tail.contains("call void @cirka_free_raw(ptr"), "{tail}");
    }

    /// `cirka_errno` reads the C library's `errno` inline through the
    /// address in the runtime's thread block (FEAT-1027), and calls the
    /// runtime function only while that is not known.
    #[test]
    fn reads_errno_inline() {
        let src = "extern fn cirka_errno() -> i64

fn main() -> i64 {
entry:
  let e = extern cirka_errno()
  ret e
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let main = function_ir(&ir, "main");
        assert!(main.contains(&format!("i64 {TLS_ERRNO_AT}")), "{main}");
        assert!(main.contains("= load i32, ptr"), "{main}");
        assert_eq!(main.matches("call i64 @cirka_errno()").count(), 1, "{main}");
        let call = main.find("call i64 @cirka_errno()").unwrap();
        let read = main.find("= load i32, ptr").unwrap();
        assert!(read < call, "the read comes first: {main}");
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        let main = function_ir(&debug, "main");
        assert!(!main.contains("@cirka_tls_block"), "{main}");
        assert!(main.contains("call i64 @cirka_errno()"), "{main}");
    }

    /// The byte operations of the support library are emitted inline
    /// (FEAT-0097): no call of the runtime functions, but `llvm.memmove`,
    /// `memcmp` and `memchr`, each after its own bounds check.
    #[test]
    fn emits_byte_operations_inline() {
        let src = "extern fn cirka_bytes_copy(ptr, i64, ptr, i64, i64) -> i64
extern fn cirka_bytes_eq(ptr, i64, ptr, i64, i64) -> i64
extern fn cirka_bytes_index(ptr, i64, i64, i64) -> i64

fn main() -> i64 {
entry:
  let b = prim bytes_new(8)
  let _ = extern cirka_bytes_copy(b, 2, \"tag7\", 0, 4)
  let e = extern cirka_bytes_eq(b, 2, \"tag7\", 0, 4)
  let k = extern cirka_bytes_index(b, 103, 0, 8)
  drop b
  let r = prim add(e, k)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let main = function_ir(&ir, "main");
        for call in [
            "@cirka_bytes_copy(",
            "@cirka_bytes_eq(",
            "@cirka_bytes_index(",
        ] {
            assert!(!main.contains(call), "{call}: {main}");
        }
        for op in [
            "call void @llvm.memmove.p0.p0.i64(ptr",
            "call i32 @memcmp(ptr",
            "call ptr @memchr(ptr",
        ] {
            assert!(main.contains(op), "{op}: {main}");
        }
        for decl in [
            "declare i32 @memcmp(ptr, ptr, i64)",
            "declare ptr @memchr(ptr, i32, i64)",
        ] {
            assert!(ir.contains(decl), "{decl}: {ir}");
        }
        // One bounds check for each, which panics like the runtime
        // functions (only `main`'s own checks: every module declares
        // `cirka_panic`).
        let checks = main.matches("call void @cirka_panic(ptr @panic.").count();
        assert_eq!(checks, 3, "{main}");
    }

    /// The byte search compares 16 bytes at a time (FEAT-1019): vector
    /// loads and compares, the mask's lowest set bit, a masked window for
    /// short ranges, and `memchr` only in the block reached after 64 bytes
    /// without a match.
    #[test]
    fn byte_search_compares_16_bytes_at_a_time() {
        let src = "extern fn cirka_bytes_index(ptr, i64, i64, i64) -> i64

fn main() -> i64 {
entry:
  let b = prim bytes_new(100)
  let k = extern cirka_bytes_index(b, 103, 3, 90)
  drop b
  ret k
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let main = function_ir(&ir, "main");
        for op in [
            "= load <16 x i8>, ptr ",
            "= icmp eq <16 x i8> ",
            "= bitcast <16 x i1> ",
            "call i16 @llvm.cttz.i16(i16 ",
            "call i32 @llvm.cttz.i32(i32 ",
        ] {
            assert!(main.contains(op), "{op}: {main}");
        }
        for decl in [
            "declare i16 @llvm.cttz.i16(i16, i1)",
            "declare i32 @llvm.cttz.i32(i32, i1)",
        ] {
            assert!(ir.contains(decl), "{decl}: {ir}");
        }
        // The blocks of `main`, by label: `memchr` is called once, in the
        // block for the rest of a long search.
        let mut label = "entry";
        let mut calls = Vec::new();
        for l in main.lines() {
            if let Some(name) = l.strip_suffix(':') {
                label = name;
            } else if l.contains("call ptr @memchr(") {
                calls.push(label.to_string());
            }
        }
        assert_eq!(calls.len(), 1, "{main}");
        assert!(calls[0].starts_with("bscan.libc"), "{calls:?}: {main}");
    }

    /// The 16-byte compares of the byte search are a loop LLVM does not
    /// unroll, and the paths for short ranges and long searches are
    /// unlikely (FEAT-1025).
    #[test]
    fn byte_search_keeps_its_loop_and_cold_paths_aside() {
        let src = "extern fn cirka_bytes_index(ptr, i64, i64, i64) -> i64

fn main() -> i64 {
entry:
  let b = prim bytes_new(100)
  let k = extern cirka_bytes_index(b, 103, 3, 90)
  drop b
  ret k
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let main = function_ir(&ir, "main");
        // The conditional branch to the blocks named `a` and `b`.
        let branch = |a: &str, b: &str| {
            main.lines()
                .find(|l| {
                    l.contains("br i1 ")
                        && l.contains(&format!("label %{a}"))
                        && l.contains(&format!("label %{b}"))
                })
                .unwrap_or_else(|| panic!("no branch to {a} and {b}: {main}"))
        };
        // The back edge of the compares carries the loop's metadata.
        let back = branch("bscan.vloop", "bscan.after");
        assert!(back.ends_with(", !llvm.loop !9"), "{back}");
        let long = branch("bscan.vloop", "bscan.short");
        assert!(long.ends_with(", !prof !0"), "{long}");
        let rest = branch("bscan.libc", "bscan.tailz");
        assert!(rest.ends_with(", !prof !1"), "{rest}");
        assert!(ir.contains("\n!9 = distinct !{!9, !10}\n"), "{ir}");
        assert!(
            ir.contains("\n!10 = !{!\"llvm.loop.unroll.disable\"}\n"),
            "{ir}"
        );
    }

    /// Numeric loops (FEAT-0063): libm calls become intrinsics, the
    /// uniqueness check is inline with the copy on the cold side, and
    /// element accesses have their own TBAA tag.
    #[test]
    fn emits_numeric_fast_paths() {
        let src = "extern fn sqrt(f64) -> f64

fn main() -> i64 {
entry:
  let b = prim bytes_new(16)
  let c = prim bytes_unique(b)
  let x = prim bytes_get_f64(c, 0)
  let y = extern sqrt(x)
  let _ = prim bytes_set_f64(c, 1, y)
  drop c
  ret 0
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(ir.contains("call double @llvm.sqrt.f64(double"), "{ir}");
        assert!(!ir.contains("call double @sqrt("), "{ir}");
        assert!(ir.contains("!prof !0"), "{ir}");
        assert!(ir.contains("call ptr @cirka_bytes_unique"), "{ir}");
        assert!(ir.contains("phi ptr"), "{ir}");
        assert!(
            ir.lines()
                .any(|l| l.contains("load double") && l.ends_with("!tbaa !8")),
            "{ir}"
        );
        assert!(
            ir.lines()
                .any(|l| l.contains("store double") && l.ends_with("!tbaa !8")),
            "{ir}"
        );
        // The debug runtime keeps the plain call (it counts copies).
        let dbg = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        assert!(!dbg.contains("phi ptr"), "{dbg}");
    }

    /// Multiple results (FEAT-0065) are returned as a literal struct,
    /// built with `insertvalue` and taken apart with `extractvalue`; tail
    /// calls between functions with the same results stay `musttail`.
    #[test]
    fn emits_struct_returns() {
        let src = "fn pair(x: ptr @borrowed, n: i64) -> (ptr, i64) {
entry:
  let s = lit \"s\"
  ret (s, n)
}

fn tail(x: ptr @borrowed, n: i64) -> (ptr, i64) {
entry:
  tailcall pair(x, n)
}

fn tail2(x: ptr @borrowed, n: i64) -> (ptr, i64) {
entry:
  let (a, b) = call pair(x, n)
  ret (a, b)
}

fn main() -> i64 {
entry:
  let s = lit \"t\"
  let (a, b) = call tail2(s, 5)
  drop s
  drop a
  ret b
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        assert!(cirka_mir::verify::verify_module(&m).is_empty());
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains("define internal tailcc { ptr, i64 } @\"_C4pair\"(ptr %v0, i64 %v1) #0 {"),
            "{ir}"
        );
        assert!(
            ir.contains("= insertvalue { ptr, i64 } poison, ptr %v2, 0"),
            "{ir}"
        );
        assert!(ir.contains(", i64 %v1, 1\n  ret { ptr, i64 } %t"), "{ir}");
        assert_eq!(
            ir.matches("= musttail call tailcc { ptr, i64 } @\"_C4pair\"(ptr %v0, i64 %v1)")
                .count(),
            2,
            "{ir}"
        );
        assert!(
            ir.contains("= call tailcc { ptr, i64 } @\"_C5tail2\"(ptr %v0, i64 5)"),
            "{ir}"
        );
        assert!(ir.contains("%v1 = extractvalue { ptr, i64 } %t"), "{ir}");
        assert!(ir.contains("%v2 = extractvalue { ptr, i64 } %t"), "{ir}");
    }

    /// Multiple results that the return registers cannot hold go through
    /// an explicit `sret` pointer (BUG-0213): the function returns `void`
    /// and stores them, a caller passes a stack slot of its entry block and
    /// loads them, and a tail call between two such functions stays
    /// `musttail` and passes the caller's own result pointer on.
    #[test]
    fn wide_results_go_through_sret() {
        let src = "fn quad(n: i64) -> (i64, i64, i64, i64) {
entry:
  ret (n, n, n, n)
}

fn fwd(n: i64) -> (i64, i64, i64, i64) {
entry:
  tailcall quad(n)
}

fn fwd2(n: i64) -> (i64, i64, i64, i64) {
entry:
  let (a, b, c, d) = call quad(n)
  ret (a, b, c, d)
}

fn three(n: i64) -> (i64, i64, i64) {
entry:
  ret (n, n, n)
}

fn main() -> i64 {
entry:
  let (a, b, c, d) = call fwd2(5)
  let (e, f, g) = call three(a)
  let s = prim add(d, g)
  ret s
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        assert!(cirka_mir::verify::verify_module(&m).is_empty());
        let ir = emit(&m, Options::default());
        let st = "{ i64, i64, i64, i64 }";
        assert!(
            ir.contains(&format!(
                "define internal tailcc void @\"_C4quad\"(ptr noalias sret({st}) %sret, i64 %v0) #0 {{"
            )),
            "{ir}"
        );
        assert!(
            ir.contains(&format!(
                "= getelementptr inbounds {st}, ptr %sret, i32 0, i32 3\n  store i64 %v0, ptr %t"
            )),
            "{ir}"
        );
        // `tailcall` and `let (..) = call; ret (..)` alike.
        assert_eq!(
            ir.matches(&format!(
                "  musttail call tailcc void @\"_C4quad\"(ptr sret({st}) %sret, i64 %v0)\n  ret void\n"
            ))
            .count(),
            2,
            "{ir}"
        );
        assert!(
            ir.contains(&format!("bb0:\n  %sret.slot0 = alloca {st}\n")),
            "{ir}"
        );
        assert!(
            ir.contains(&format!(
                "  call tailcc void @\"_C4fwd2\"(ptr sret({st}) %sret.slot0, i64 5)\n"
            )),
            "{ir}"
        );
        assert!(ir.contains("%v3 = load i64, ptr %t"), "{ir}");
        // Three integers still fit in RAX, RDX and RCX.
        assert!(
            ir.contains("define internal tailcc { i64, i64, i64 } @\"_C5three\"(i64 %v0) #0 {"),
            "{ir}"
        );
        assert!(
            ir.contains("= call tailcc { i64, i64, i64 } @\"_C5three\"(i64 %v0)"),
            "{ir}"
        );
        assert!(!ir.contains("ret { i64, i64, i64, i64 }"), "{ir}");
    }

    /// The results that the return registers hold (BUG-0213): three
    /// integers or pointers and two floating-point values on x86-64, eight
    /// of each on AArch64.
    #[test]
    fn sret_past_the_return_registers() {
        let x86 = target::default_target();
        let arm = target::TARGETS
            .iter()
            .find(|t| t.c_abi == target::CAbi::DarwinAarch64)
            .unwrap();
        let win = target::TARGETS
            .iter()
            .find(|t| t.c_abi == target::CAbi::Win64)
            .unwrap();
        let (p, i, f) = (Ty::Ptr, Ty::I64, Ty::F64);
        for t in [x86, win] {
            assert!(!needs_sret(t, &[p, i, p]));
            assert!(!needs_sret(t, &[p, f, i, f, Ty::I8]));
            assert!(needs_sret(t, &[p, i, p, Ty::I32]));
            assert!(needs_sret(t, &[f, f, f]));
            assert!(needs_sret(t, &[p, f, i, f, Ty::I8, f]));
        }
        assert!(!needs_sret(arm, &[i; 8]));
        assert!(!needs_sret(arm, &[f; 8]));
        assert!(needs_sret(arm, &[p; 9]));
    }

    /// A function adding to its own result that also tail-calls another
    /// one opts out of LLVM's tail recursion elimination (FEAT-0065).
    #[test]
    fn opts_out_of_accumulator_tail_recursion() {
        let src = "fn g(n: i64) -> i64 {
entry:
  ret n
}

fn f(n: i64) -> i64 {
entry:
  switch n { 0 => base, default => rec }
base:
  tailcall g(n)
rec:
  let m = prim sub(n, 1)
  let r = call f(m)
  let s = prim add(r, 1)
  ret s
}

fn main() -> i64 {
entry:
  let r = call f(3)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains("define internal tailcc i64 @\"_C1f\"(i64 %v0) #1 {"),
            "{ir}"
        );
        assert!(
            ir.contains("define internal tailcc i64 @\"_C1g\"(i64 %v0) #0 {"),
            "{ir}"
        );
        assert!(ir.contains("\"disable-tail-calls\"=\"true\""), "{ir}");
    }

    /// A program is one LLVM module entered through `cirka_main`: everything
    /// else is internal, so LLVM sees all the callers of a function.
    #[test]
    fn only_the_entry_point_is_external() {
        let src = r"
fn f(x: i64) -> i64 {
entry:
  ret x
}

fn main() -> i64 {
entry:
  let r = call f(3)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let external: Vec<&str> = ir
            .lines()
            .filter(|l| l.starts_with("define ") && !l.starts_with("define internal "))
            .collect();
        assert_eq!(
            external,
            vec![
                "define i64 @cirka_main() {",
                "define ptr @cirka_call_1(ptr %f, ptr %a) hot #0 {"
            ],
            "{ir}"
        );
    }

    /// The exact call of the generic apply is a short entry, the rest a
    /// helper that is not inlined into it (FEAT-1015).
    #[test]
    fn apply_has_a_short_entry_for_the_exact_call() {
        let src = r"
fn main() -> i64 {
entry:
  ret 0
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let body = |name: &str| -> String {
            let start = ir
                .find(&format!("define internal tailcc ptr @{name}("))
                .unwrap_or_else(|| panic!("no {name}\n{ir}"));
            let rest = &ir[start..];
            rest[..rest.find("\n}").unwrap()].to_string()
        };
        let fast = body("cirka_apply_2");
        let exact = "%re = musttail call tailcc ptr %code(ptr %f, ptr %a1, ptr %a2)";
        assert!(fast.contains(exact), "{fast}");
        let slow_call = "musttail call tailcc ptr @cirka_apply_2_slow(ptr %f, ptr %a1, ptr %a2)";
        assert!(fast.contains(slow_call), "{fast}");
        assert!(!fast.contains("cirka_mk_pap"), "{fast}");
        let slow = body("cirka_apply_2_slow");
        assert!(slow.contains("noinline"), "{slow}");
        assert!(slow.contains("cirka_mk_pap"), "{slow}");
    }

    /// `dup` and `drop` test for a static object (`rc` 0) right after
    /// loading the count, before their fast paths: it jumps forward past
    /// the update instead of to a cold block and back, and the cold blocks
    /// only free or reach a shared object (FEAT-1017). The test has no
    /// weight: a static object is not rare (FEAT-1031).
    #[test]
    fn dup_and_drop_leave_static_objects_first() {
        let src = r"
type Int { I = 0 { v: i64 } }

fn keep(x: ptr @borrowed, y: ptr) -> ptr {
entry:
  dup x
  drop y
  ret x
}

fn main() -> i64 {
entry:
  let a = alloc Int.I(1)
  let b = alloc Int.I(2)
  let r = call keep(a, b)
  drop r
  drop a
  ret 0
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let start = ir
            .find("@\"_C4keep\"(")
            .unwrap_or_else(|| panic!("no keep\n{ir}"));
        let body = &ir[start..];
        let body = &body[..body.find("\n}").unwrap()];
        let lines: Vec<&str> = body.lines().map(str::trim).collect();
        let loads: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].contains("= load atomic i32, ptr"))
            .collect();
        assert_eq!(loads.len(), 2, "{body}");
        for (&i, op) in loads.iter().zip(["dup", "drop"]) {
            let rc = lines[i].split(" = ").next().unwrap();
            assert_eq!(
                lines[i + 1].split(" = ").nth(1),
                Some(&*format!("icmp eq i32 {rc}, 0")),
                "{body}"
            );
            let br = lines[i + 2];
            assert!(
                br.starts_with("br i1 ")
                    && br.contains(&format!("label %{op}.done"))
                    && br.contains(&format!("label %{op}.live"))
                    && !br.contains("!prof"),
                "{body}"
            );
        }
        assert!(!body.contains("drop.other"), "{body}");
    }

    /// String literals, fieldless constructors and static globals are LLVM
    /// constants: nothing writes an object with count 0, and LLVM folds the
    /// lengths, bytes and tags read from them (FEAT-1020). A CAF, which its
    /// evaluation overwrites, stays a mutable global.
    #[test]
    fn static_objects_are_constants() {
        let src = r#"
type Int { I = 0 { v: i64 } }
type Bool { False = 0 {}, True = 1 {} }
extern fn cirka_write_bytes(ptr) -> void
extern fn cirka_write_i64(i64) -> void
global k = k_init
global noisy = noisy_init

fn k_init() -> ptr {
entry:
  let r = alloc Int.I(7)
  ret r
}

fn noisy_init() -> ptr {
entry:
  let _ = extern cirka_write_i64(1)
  let r = alloc Int.I(5)
  ret r
}

fn main() -> i64 {
entry:
  let _ = extern cirka_write_bytes("hi\n")
  let t = alloc Bool.True()
  drop t
  let g = global k
  let a = force g
  drop a
  let h = global noisy
  let b = force h
  drop b
  ret 0
}
"#;
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let def = |name: &str| {
            ir.lines()
                .find(|l| l.starts_with(name))
                .unwrap_or_else(|| panic!("no {name}\n{ir}"))
                .to_string()
        };
        for d in [def("@str.0 = "), def("@con.1.1 = "), def("@\"g.k\" = ")] {
            assert!(d.contains(" constant ") && !d.contains(" global "), "{d}");
        }
        let caf = def("@\"g.noisy\" = ");
        assert!(caf.starts_with("@\"g.noisy\" = internal global "), "{caf}");
        // "hi\n" is a 19-byte object, `k` a 16-byte one (FEAT-1030).
        assert!(def("@str.0 = ").ends_with(", align 32"), "{ir}");
        assert!(def("@\"g.k\" = ").ends_with(", align 16"), "{ir}");
        assert!(caf.ends_with(", align 16"), "{caf}");
    }

    /// A static object is aligned to the smallest power of two that holds
    /// it, from a word to a cache line: one of up to 64 bytes lies within
    /// one cache line wherever it is placed (FEAT-1030).
    #[test]
    fn static_objects_stay_within_a_line() {
        for size in 1..=64 {
            let a = static_align(size);
            assert!(a.is_power_of_two() && (8..=64).contains(&a), "{size}");
            assert!(size <= a, "{size} bytes in {a}");
        }
        assert_eq!(static_align(8), 8);
        assert_eq!(static_align(16), 16);
        assert_eq!(static_align(17), 32);
        assert_eq!(static_align(94), 64);
    }

    /// A thread-sanitized build instruments every generated function;
    /// stores through a mutable borrow mark the value shared when the
    /// array is (05-runtime.md §9.3, §9.7).
    #[test]
    fn tsan_attributes_and_shared_array_stores() {
        let src = r"
type Int { I = 0 { v: i64 } }

fn set(a: ptr @borrowed, x: ptr @borrowed) -> i64 {
entry:
  dup x
  let _ = prim array_set_shared(a, 0, x)
  ret 0
}

fn main() -> i64 {
entry:
  let z = alloc Int.I(0)
  dup z
  let a = prim array_new(1, z)
  let _ = call set(a, z)
  drop a
  drop z
  ret 0
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let plain = emit(&m, Options::default());
        assert!(plain.contains("attributes #0 = { nounwind }"), "{plain}");
        assert!(
            plain.contains("call void @cirka_mark_shared(ptr"),
            "{plain}"
        );
        let ts = emit(
            &m,
            Options {
                tsan: true,
                ..Options::default()
            },
        );
        for g in 0..4 {
            assert!(
                ts.lines()
                    .any(|l| l.starts_with(&format!("attributes #{g} = {{"))
                        && l.contains("sanitize_thread")),
                "{ts}"
            );
        }
    }

    /// A cold function is not inlined and is laid out away from the hot
    /// code (FEAT-0070).
    #[test]
    fn cold_functions_get_their_attributes() {
        let src = r"
cold fn f(x: i64) -> i64 {
entry:
  ret x
}

fn main() -> i64 {
entry:
  let r = call f(3)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains("define internal tailcc i64 @\"_C1f\"(i64 %v0) #2 {"),
            "{ir}"
        );
        assert!(
            ir.contains("attributes #2 = { cold noinline nounwind }"),
            "{ir}"
        );
    }

    /// A self tail call jumps back to a loop header whose phis are the
    /// parameters, so LLVM sees a loop (FEAT-0066).
    #[test]
    fn self_tail_calls_become_loops() {
        let src = "fn sum(n: i64, acc: i64) -> i64 {
entry:
  switch n { 0 => done, default => rec }
done:
  ret acc
rec:
  let m = prim sub(n, 1)
  let a = prim add(acc, n)
  tailcall sum(m, a)
}

fn main() -> i64 {
entry:
  let r = call sum(10, 0)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains("define internal tailcc i64 @\"_C3sum\"(i64 %v0.in, i64 %v1.in) #0 {"),
            "{ir}"
        );
        assert!(
            ir.contains(
                "entry:\n  br label %tailrec\ntailrec:\n  %v0 = phi i64 [ %v0.in, %entry ], "
            ),
            "{ir}"
        );
        assert!(ir.contains("br label %tailrec"), "{ir}");
        assert!(
            !ir.contains("tailrec.latch"),
            "one call needs no latch: {ir}"
        );
        assert_eq!(
            ir.matches("musttail call tailcc i64 @\"_C3sum\"").count(),
            1,
            "{ir}"
        );
    }

    /// Several self tail calls jump to one latch block whose phis merge
    /// their arguments, like the end of a loop body in C (FEAT-1005).
    #[test]
    fn self_tail_calls_meet_in_one_latch() {
        let src = "fn part(i: i64, j: i64, n: i64) -> i64 {
entry:
  let e = prim ge(j, n)
  switch e { 0 => body, default => done }
done:
  ret i
body:
  let o = prim and(j, 1)
  let j2 = prim add(j, 1)
  switch o { 0 => skip, default => take }
skip:
  tailcall part(i, j2, n)
take:
  let i2 = prim add(i, 1)
  tailcall part(i2, j2, n)
}

fn main() -> i64 {
entry:
  let r = call part(0, 0, 10)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains(
                "tailrec:\n  %v0 = phi i64 [ %v0.in, %entry ], [ %v0.latch, %tailrec.latch ]\n"
            ),
            "{ir}"
        );
        assert_eq!(ir.matches("br label %tailrec.latch").count(), 2, "{ir}");
        assert!(
            ir.contains("tailrec.latch:\n  %v0.latch = phi i64 [ %v0, %"),
            "{ir}"
        );
        assert!(ir.contains("  br label %tailrec\n}"), "{ir}");
    }

    /// A global whose init only builds a constructor from constants, other
    /// globals and constructors without fields is that static object
    /// (FEAT-1006): no thunk, no stub, no CAF root, and its `force` is a
    /// copy. A global whose init does more stays a CAF.
    #[test]
    fn constant_constructor_globals_are_static_objects() {
        let src = "type Int { I = 0 { v: i64 } }
type Bool { False = 0 {}, True = 1 {} }
type Rec { R = 0 { name: ptr, small: i32, x: f64, flag: ptr, next: ptr } }
extern fn cirka_write_i64(i64) -> void
global k = k_init
global rec = rec_init
global noisy = noisy_init

fn k_init() -> ptr {
entry:
  let r = alloc Int.I(-1)
  ret r
}

fn rec_init() -> ptr {
entry:
  let t = alloc Bool.True()
  let me = global rec
  let r = alloc Rec.R(\"ab\", -3, 0.5, t, me)
  ret r
}

fn noisy_init() -> ptr {
entry:
  let _ = extern cirka_write_i64(1)
  let r = alloc Int.I(5)
  ret r
}

fn main() -> i64 {
entry:
  let g = global k
  let a = force g
  let v = proj a Int.I.v
  drop a
  let h = global noisy
  let b = force h
  let w = proj b Int.I.v
  drop b
  let s = prim add(v, w)
  ret s
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        let k = format!(
            "@\"g.k\" = internal constant {{ i64, i64 }} {{ i64 {}, i64 -1 }}, align 16",
            header_word(0, 0, 0, kind::CON)
        );
        assert!(ir.contains(&k), "{ir}");
        // Pointer fields first (the string, `True`, itself), then `small`
        // (an i32 in the low bytes of its word) and `x`.
        let rec = format!(
            "@\"g.rec\" = internal constant {{ i64, ptr, ptr, ptr, i64, double }} {{ i64 {}, ptr @",
            header_word(0, 0, 3, kind::CON)
        );
        assert!(ir.contains(&rec), "{ir}");
        assert!(
            ir.contains("ptr @\"g.rec\", i64 4294967293, double 0x3FE0000000000000 }, align 64"),
            "{ir}"
        );
        assert!(
            ir.contains("@cirka_caf_roots = global [1 x ptr] [ptr @\"g.noisy\"]"),
            "{ir}"
        );
        assert!(
            !ir.contains("k_init$thk") && !ir.contains("rec_init$thk"),
            "{ir}"
        );
        assert!(ir.contains("noisy_init$thk"), "{ir}");
        // `force` of the static object is a copy; the CAF's is not.
        assert!(
            ir.contains("%v1 = getelementptr i8, ptr %v0, i64 0"),
            "{ir}"
        );
        assert!(!ir.contains("@cirka_force(ptr %v0)"), "{ir}");
        assert!(ir.contains("@cirka_force(ptr %v3)"), "{ir}");
    }

    /// Unchecked accesses (FEAT-0069) have no bounds check, except with the
    /// debug runtime, where a failure is a compiler bug.
    #[test]
    fn unchecked_accesses_skip_the_bounds_check() {
        let src = "fn main() -> i64 {
entry:
  let a = prim bytes_new(32)
  let s = prim bytes_set_i64_unchecked(a, 3, 6)
  let x = prim bytes_get_i64_unchecked(a, 3)
  let y = prim bytes_get_i64(a, 2)
  let v = prim is_value(a)
  drop a
  let xy = prim add(x, y)
  let r = prim add(xy, v)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        // The panics with message `msg` in `main`.
        let checks = |ir: &str, msg: &str| {
            let Some(g) = ir.lines().find_map(|l| {
                l.strip_suffix(&format!("c\"{msg}\""))
                    .and_then(|l| l.split(' ').next())
                    .map(str::to_string)
            }) else {
                return 0;
            };
            let main = ir.split("@\"_C4main\"").nth(1).unwrap();
            let main = &main[..main.find("\n}").unwrap()];
            main.matches(&format!("@cirka_panic(ptr {g},")).count()
        };
        let release = emit(&m, Options::default());
        assert_eq!(checks(&release, "index out of bounds"), 1, "{release}");
        assert!(!release.contains("internal error"), "{release}");
        // `is_value` tests the kind as `force` does (not thunk, black hole
        // or indirection).
        assert!(
            release.contains("= sub i8 %t") && release.contains("= icmp uge i8 %t"),
            "{release}"
        );
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        assert_eq!(checks(&debug, "index out of bounds"), 1, "{debug}");
        assert_eq!(
            checks(&debug, "internal error: unchecked index out of bounds"),
            2,
            "{debug}"
        );
    }

    /// Functions shared by the exception tests: `check` raises, `sum` holds
    /// `a` across the call of `check`, `say` cannot raise.
    const EXC_SRC: &str = "type Int { I = 0 { v: i64 } }
global bad = bad_caf

fn say(n: i64) -> i64 {
entry:
  ret n
}

fn check(n: i64) -> ptr {
entry:
  let neg = prim lt(n, 0)
  switch neg { 1 => bad, default => good }
good:
  let r = alloc Int.I(n)
  ret r
bad:
  let e = alloc Int.I(n)
  raise e
}

fn sum(a: ptr @owned, n: i64) -> ptr {
entry:
  let c = call check(n)
  let x = proj a Int.I.v
  let y = proj c Int.I.v
  drop a
  drop c
  let s = prim add(x, y)
  let r = alloc Int.I(s)
  ret r
}

fn bad_caf() -> ptr {
entry:
  panic \"bad\"
}

fn quot(n: i64, w: ptr @owned) -> ptr {
entry:
  let a = alloc Int.I(n)
  let q = prim div(100, n)
  let r = call sum(a, q)
  drop w
  ret r
}

fn lazy(w: ptr @owned) -> ptr {
entry:
  let t = mkthunk bad_caf()
  let v = force t
  drop w
  ret v
}
";

    /// The text of function `name`'s definition (up to its closing brace).
    fn def<'a>(ir: &'a str, name: &str) -> &'a str {
        let head = format!("define internal tailcc ptr {}(", mangle(name));
        let head = if ir.contains(&head) {
            head
        } else {
            format!("define internal tailcc i64 {}(", mangle(name))
        };
        let at = ir.find(&head).unwrap_or_else(|| panic!("{name}: {ir}"));
        let rest = &ir[at..];
        &rest[..rest.find("\n}").unwrap()]
    }

    /// A program without `catch` keeps the code of a program without
    /// exceptions (FEAT-0040, 07-backend.md §2): no landing pads, every
    /// function `nounwind`, and `raise` reports the value and ends the
    /// program.
    #[test]
    fn exceptions_abort_without_catch() {
        let src = format!(
            "{EXC_SRC}
fn main() -> i64 {{
entry:
  let u = alloc Int.I(0)
  let r = call quot(5, u)
  let x = proj r Int.I.v
  drop r
  let _ = call say(x)
  ret x
}}
"
        );
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        assert!(!m.catches());
        let ir = emit(&m, Options::default());
        for bad in ["invoke ", "landingpad", "personality", "@cirka_exception_"] {
            assert!(!ir.contains(bad), "{bad}: {ir}");
        }
        assert!(def(&ir, "check").contains("call void @cirka_raise_abort(ptr %v"));
        assert!(def(&ir, "sum").lines().next().unwrap().ends_with(") #0 {"));
        assert!(
            ir.contains("@\"g.bad\" = internal global { i64, ptr } "),
            "{ir}"
        );
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        assert!(
            def(&debug, "lazy").contains("@cirka_alloc(i64 16)"),
            "{debug}"
        );
    }

    /// A program with `catch` unwinds (FEAT-0040, 07-backend.md §2): the
    /// functions that may raise are not `nounwind`, a call across which a
    /// frame holds references is an `invoke` whose landing pad drops them,
    /// `catch` catches every exception of the runtime, and a thunk has room
    /// for the exception it raised.
    #[test]
    fn exceptions_unwind_with_catch() {
        let src = format!(
            "{EXC_SRC}
fn main() -> i64 {{
entry:
  let u = alloc Int.I(0)
  let f = mkclosure quot(5)
  let (st, v) = catch apply f(u)
  drop v
  ret st
}}
"
        );
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        assert!(m.catches());
        let ir = emit(&m, Options::default());
        // `say` cannot raise; `check` raises its value.
        assert!(
            def(&ir, "say").lines().next().unwrap().ends_with(") #0 {"),
            "{ir}"
        );
        let check = def(&ir, "check");
        assert!(check.lines().next().unwrap().ends_with(") #4 {"), "{check}");
        assert!(check.contains("call void @cirka.raise(ptr %v"), "{check}");
        // `sum` holds `a` across the call of `check`.
        let sum = def(&ir, "sum");
        assert!(
            sum.lines()
                .next()
                .unwrap()
                .ends_with(") #4 personality ptr @cirka_personality {"),
            "{sum}"
        );
        assert!(sum.contains("invoke tailcc ptr @\"_C5check\"("), "{sum}");
        assert!(sum.contains("landingpad { ptr, i32 } cleanup"), "{sum}");
        assert!(sum.contains("resume { ptr, i32 }"), "{sum}");
        // A division by zero drops `a` and raises the message.
        let quot = def(&ir, "quot");
        assert!(quot.contains("call void @cirka.raise(ptr @"), "{quot}");
        // `panic` raises its message.
        assert!(
            def(&ir, "bad_caf").contains("call void @cirka.raise(ptr @"),
            "{ir}"
        );
        // `lazy` raises the exception of the thunk it forces.
        assert!(
            def(&ir, "lazy").contains("call void @cirka.raise_pending()"),
            "{ir}"
        );
        // `catch`.
        let main = def(&ir, "main");
        assert!(
            main.contains("landingpad { ptr, i32 } catch ptr null"),
            "{main}"
        );
        assert!(main.contains("@cirka_exception_take(ptr"), "{main}");
        // The entry point turns on the unwinding and reports an exception
        // nothing caught.
        assert!(ir.contains("call void @cirka_exception_enable()"), "{ir}");
        // A thunk keeps the exception it raised.
        assert!(
            ir.contains("@\"g.bad\" = internal global { i64, ptr, ptr } "),
            "{ir}"
        );
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..Options::default()
            },
        );
        assert!(
            def(&debug, "lazy").contains("@cirka_alloc(i64 24)"),
            "{debug}"
        );
    }

    /// A program around `main` with the uncaught-exception hook `hook`,
    /// whose parameter is `own`ed or borrowed and which may raise.
    fn hook_module(main: &str, own: &str, raises: bool) -> Module {
        let drop = if own == "owned" { "  drop e\n" } else { "" };
        let body = if raises {
            "  let x = alloc Int.I(1)\n  raise x"
        } else {
            "  ret 3"
        };
        let src = format!(
            "{EXC_SRC}
fn hook(e: ptr @{own}) -> i64 {{
entry:
{drop}{body}
}}

fn main() -> i64 {{
entry:
{main}
}}
"
        );
        let mut m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        m.uncaught_hook = Some("hook".into());
        m
    }

    /// The uncaught-exception hook (FEAT-0145, 07-backend.md §2): its entry
    /// `@cirka.uncaught_hook` and its registration, first in `cirka_main`,
    /// exist only in a program that has one, in either mode. The entry
    /// drops the exception after a hook that borrows it; in a program that
    /// unwinds, it catches what a hook that may raise raises, for
    /// `cirka_uncaught_nested`.
    #[test]
    fn uncaught_hook_entry_and_registration() {
        let abort_main = "  let u = alloc Int.I(0)\n  let r = call quot(5, u)\n  let x = proj r Int.I.v\n  drop r\n  ret x";
        let catch_main = "  let u = alloc Int.I(0)\n  let f = mkclosure quot(5)\n  let (st, v) = catch apply f(u)\n  drop v\n  ret st";
        let entry = |ir: &str| -> String {
            let at = ir
                .find("define internal i64 @cirka.uncaught_hook(ptr %v)")
                .unwrap_or_else(|| panic!("{ir}"));
            ir[at..at + ir[at..].find("\n}").unwrap()].to_string()
        };
        let call = "%r = call tailcc i64 @\"_C4hook\"(ptr %v)\n";
        let registration = "entry:\n  call void @cirka_exception_hook(ptr @cirka.uncaught_hook)\n";
        // Without catch: a plain call, registered first.
        let m = hook_module(abort_main, "owned", true);
        assert!(!m.catches());
        let ir = emit(&m, Options::default());
        let e = entry(&ir);
        assert!(
            e.starts_with("define internal i64 @cirka.uncaught_hook(ptr %v) #2 {"),
            "{e}"
        );
        assert!(e.contains(&format!("{call}  ret i64 %r")), "{e}");
        assert!(
            ir.contains(&format!("define i64 @cirka_main() {{\n{registration}")),
            "{ir}"
        );
        assert!(
            ir.contains("declare void @cirka_exception_hook(ptr) nounwind"),
            "{ir}"
        );
        for bad in [
            "invoke ",
            "cirka_uncaught_nested",
            "@cirka_exception_enable",
        ] {
            assert!(!ir.contains(bad), "{bad}: {ir}");
        }
        // A borrowed exception is dropped after the call.
        let ir = emit(
            &hook_module(abort_main, "borrowed", false),
            Options::default(),
        );
        let e = entry(&ir);
        assert!(
            e.contains(&format!(
                "{call}  call void @cirka_drop(ptr %v)\n  ret i64 %r"
            )),
            "{e}"
        );
        // With catch: the entry catches what the hook raises.
        let m = hook_module(catch_main, "borrowed", true);
        assert!(m.catches());
        let ir = emit(&m, Options::default());
        let e = entry(&ir);
        assert!(
            e.starts_with(
                "define internal i64 @cirka.uncaught_hook(ptr %v) #2 personality ptr @cirka_personality {"
            ),
            "{e}"
        );
        assert!(
            e.contains(
                "%r = invoke tailcc i64 @\"_C4hook\"(ptr %v) to label %ok unwind label %nested\nok:\n  call void @cirka_drop(ptr %v)\n  ret i64 %r"
            ),
            "{e}"
        );
        assert!(
            e.contains(
                "landingpad { ptr, i32 } catch ptr null\n  %ue = extractvalue { ptr, i32 } %lp, 0\n  call void @cirka_drop(ptr %v)\n  %c = call i64 @cirka_uncaught_nested(ptr %ue)\n  ret i64 %c"
            ),
            "{e}"
        );
        assert!(
            ir.contains("declare i64 @cirka_uncaught_nested(ptr) nounwind"),
            "{ir}"
        );
        assert!(
            ir.contains(&format!(
                "{registration}  call void @cirka_exception_enable()\n"
            )),
            "{ir}"
        );
        // A hook that cannot raise is called.
        let ir = emit(&hook_module(catch_main, "owned", false), Options::default());
        assert!(entry(&ir).contains(&format!("{call}  ret i64 %r")), "{ir}");
        assert!(!ir.contains("cirka_uncaught_nested"), "{ir}");
        // Without a hook, in either mode: neither the entry nor the
        // registration.
        for main in [abort_main, catch_main] {
            let mut m = hook_module(main, "owned", false);
            m.uncaught_hook = None;
            let ir = emit(&m, Options::default());
            for bad in [
                "cirka.uncaught_hook",
                "cirka_exception_hook",
                "cirka_uncaught_nested",
            ] {
                assert!(!ir.contains(bad), "{bad}: {ir}");
            }
        }
    }

    /// `--unwind` generates the unwinding mode's code without a `catch`.
    #[test]
    fn unwind_option_forces_the_unwinding_mode() {
        let src = format!(
            "{EXC_SRC}
fn main() -> i64 {{
entry:
  let u = alloc Int.I(0)
  let r = call quot(5, u)
  let x = proj r Int.I.v
  drop r
  ret x
}}
"
        );
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        assert!(!m.catches());
        let ir = emit(
            &m,
            Options {
                unwind: true,
                ..Options::default()
            },
        );
        assert!(ir.contains("call void @cirka_exception_enable()"), "{ir}");
        assert!(
            def(&ir, "sum").contains("invoke tailcc ptr @\"_C5check\"("),
            "{ir}"
        );
        assert!(
            def(&ir, "check").contains("call void @cirka.raise(ptr %v"),
            "{ir}"
        );
        assert!(!ir.contains("@cirka_raise_abort"), "{ir}");
    }

    /// Where `tailcc` arguments go in the unwinding mode (BUG-0065): six
    /// integer and eight floating-point ones in registers, one integer
    /// register fewer when the result is returned in memory (counted
    /// conservatively), the others in the overflow area in order.
    #[test]
    fn arguments_past_the_registers_go_to_the_overflow_area() {
        let ptrs = ["ptr"; 8];
        assert_eq!(
            arg_places(&ptrs, "ptr"),
            [None, None, None, None, None, None, Some(0), Some(1)]
        );
        let mixed = [
            "double", "i64", "double", "double", "double", "double", "double", "double", "double",
            "double", "i32", "i8",
        ];
        let places = arg_places(&mixed, "i64");
        assert_eq!(places.iter().filter(|p| p.is_none()).count(), 11);
        assert_eq!(places[9], Some(0));
        assert!(returns_in_memory("{ ptr, i64, ptr }"));
        assert!(returns_in_memory("{ double, double, double }"));
        assert!(!returns_in_memory("{ ptr, double }"));
        assert!(!returns_in_memory("ptr"));
        assert_eq!(arg_places(&["i64"; 6], "{ i64, i64, i64 }")[5], Some(0));
        assert_eq!(arg_places(&["i64"; 6], "{ i64, i64 }")[5], None);
    }

    /// In the unwinding mode no `tailcc` function takes arguments on the
    /// stack: those past the registers are stored into the thread's
    /// overflow area just before a call and loaded at the callee's entry
    /// (BUG-0065). A program without `catch` passes them on the stack, as
    /// before.
    #[test]
    fn unwinding_passes_no_arguments_on_the_stack() {
        let src = |body: &str| {
            format!(
                "type Int {{ I = 0 {{ v: i64 }} }}

fn eight(a: ptr @owned, b: ptr @owned, c: ptr @owned, d: ptr @owned, e: ptr @owned, f: ptr @owned, g: ptr @owned, h: ptr @owned) -> ptr {{
entry:
  drop a
  drop b
  drop c
  drop d
  drop e
  drop f
  drop g
  raise h
}}

fn mid(k: ptr @owned, w: ptr @owned) -> ptr {{
entry:
  drop w
  let u = alloc Int.I(8)
  let r = apply k(u)
  ret r
}}

fn main() -> i64 {{
entry:
  let a = alloc Int.I(1)
  let b = alloc Int.I(2)
  let c = alloc Int.I(3)
  let d = alloc Int.I(4)
  let e = alloc Int.I(5)
  let f = alloc Int.I(6)
  let g = alloc Int.I(7)
  let k = mkclosure eight(a, b, c, d, e, f, g)
  let m = mkclosure mid(k)
  let u = alloc Int.I(0)
{body}
}}
"
            )
        };
        let unw = src("  let (st, v) = catch apply m(u)\n  drop v\n  ret st");
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &unw).unwrap();
        let ir = emit(&m, Options::default());
        let params = |line: &str| line.split_once('(').unwrap().1.matches(", ").count() + 1;
        for l in ir
            .lines()
            .filter(|l| l.starts_with("define internal tailcc"))
        {
            assert!(params(l) <= ARG_GPRS, "{l}");
        }
        let eight = def(&ir, "eight");
        assert_eq!(params(eight.lines().next().unwrap()), 6, "{eight}");
        assert!(
            eight.contains("%v6 = load ptr, ptr %xin.x0, align 8"),
            "{eight}"
        );
        assert!(
            eight.contains("%v7 = load ptr, ptr %xin.x1, align 8"),
            "{eight}"
        );
        // The closure's entry stores the last two before its tail call.
        let stub = ir
            .split("\n\n")
            .find(|f| f.starts_with("define internal tailcc ptr @\"_C5eight$clo7\""))
            .unwrap_or_else(|| panic!("{ir}"));
        let call = stub
            .find("musttail call tailcc ptr @\"_C5eight\"(")
            .unwrap();
        assert_eq!(
            stub[..call].matches("store ptr %a0, ptr").count(),
            1,
            "{stub}"
        );
        assert!(
            ir.contains(
                "@cirka.xargs = internal thread_local(localexec) global [3 x i64] zeroinitializer"
            ),
            "{ir}"
        );
        // Without `catch`: the arguments on the stack, no area.
        let abort = src("  let r = apply m(u)\n  drop r\n  ret 0");
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &abort).unwrap();
        let ir = emit(&m, Options::default());
        assert_eq!(params(def(&ir, "eight").lines().next().unwrap()), 8, "{ir}");
        assert!(!ir.contains("@cirka.xargs"), "{ir}");
    }

    /// Library mode (ADR-236, ADR-237): no `cirka_main` (`main` is an
    /// ordinary internal function); the module's set-up, the address of
    /// the thread block, `cirka_call_1` and the CAF table are hidden; the
    /// thread-local data is local-dynamic, never local-exec.
    #[test]
    fn library_mode_has_hidden_entries_and_no_cirka_main() {
        let src = r"
fn f(x: i64) -> i64 {
entry:
  ret x
}

fn main() -> i64 {
entry:
  let r = call f(3)
  ret r
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let lib = Options {
            library: true,
            ..Options::default()
        };
        let ir = emit(&m, lib);
        let external: Vec<&str> = ir
            .lines()
            .filter(|l| l.starts_with("define ") && !l.starts_with("define internal "))
            .collect();
        assert_eq!(
            external,
            vec![
                "define hidden void @cirka_module_init() nounwind {",
                "define hidden ptr @cirka_tls_addr() nounwind {",
                "define hidden ptr @cirka_call_1(ptr %f, ptr %a) hot #0 {"
            ],
            "{ir}"
        );
        assert!(!ir.contains("@cirka_main"), "{ir}");
        assert!(
            ir.contains("define internal tailcc i64 @\"_C4main\"("),
            "{ir}"
        );
        assert!(
            ir.contains(
                "@cirka_tls_block = external hidden thread_local(localdynamic) global [0 x i8], align 64\n"
            ),
            "{ir}"
        );
        assert!(!ir.contains("localexec"), "{ir}");
        assert!(
            ir.contains(concat!(
                "define hidden ptr @cirka_tls_addr() nounwind {\nentry:\n",
                "  %p = call ptr @llvm.threadlocal.address.p0(ptr @cirka_tls_block)\n",
                "  ret ptr %p\n}\n"
            )),
            "{ir}"
        );
        assert!(
            ir.contains(
                "@cirka_caf_roots = hidden global [0 x ptr] [], align 8\n@cirka_caf_count = hidden global i64 0\n"
            ),
            "{ir}"
        );
        // Nothing to set up in this module.
        assert!(
            ir.contains(
                "define hidden void @cirka_module_init() nounwind {\nentry:\n  ret void\n}\n"
            ),
            "{ir}"
        );
        // The debug runtime's code reads no block itself, but the runtime
        // does, through `cirka_tls_addr`: the block is declared.
        let debug = emit(
            &m,
            Options {
                debug_rt: true,
                ..lib
            },
        );
        assert!(
            debug.contains("define hidden ptr @cirka_tls_addr()"),
            "{debug}"
        );
        assert!(
            debug.contains("@cirka_tls_block = external hidden thread_local(localdynamic)"),
            "{debug}"
        );
    }

    /// A library's `cirka_module_init` does what `cirka_main` does before
    /// `main` (ADR-238): the hook first, then the unwinding mode; the
    /// module's own thread-local area is local-dynamic too.
    #[test]
    fn library_module_init_sets_up_what_cirka_main_does() {
        let catch_main = "  let u = alloc Int.I(0)\n  let f = mkclosure quot(5)\n  let (st, v) = catch apply f(u)\n  drop v\n  ret st";
        let m = hook_module(catch_main, "owned", false);
        let lib = Options {
            library: true,
            ..Options::default()
        };
        let ir = emit(&m, lib);
        assert!(
            ir.contains(concat!(
                "define hidden void @cirka_module_init() nounwind {\nentry:\n",
                "  call void @cirka_exception_hook(ptr @cirka.uncaught_hook)\n",
                "  call void @cirka_exception_enable()\n",
                "  ret void\n}\n"
            )),
            "{ir}"
        );
        assert!(
            ir.contains("define internal i64 @cirka.uncaught_hook(ptr %v)"),
            "{ir}"
        );
        assert!(
            ir.contains("define hidden ptr @cirka_call_1(ptr %f, ptr %a) hot #0 personality ptr @cirka_personality {"),
            "{ir}"
        );
        assert!(!ir.contains("@cirka_main"), "{ir}");
        assert!(!ir.contains("localexec"), "{ir}");
    }

    /// The lines that library mode changes (ADR-236) keep their text in an
    /// executable's IR, which has no hidden symbol and none of the
    /// library's entries. (The golden IR files of the executable path,
    /// unit P2C-2, pin the rest.)
    #[test]
    fn executable_ir_keeps_the_lines_library_mode_changes() {
        let src = "fn main() -> i64 {
entry:
  ret 7
}
";
        let m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        let ir = emit(&m, Options::default());
        assert!(
            ir.contains(
                "@cirka_caf_roots = global [0 x ptr] [], align 8\n@cirka_caf_count = global i64 0\n"
            ),
            "{ir}"
        );
        assert!(
            ir.contains("define ptr @cirka_call_1(ptr %f, ptr %a) hot #0 {\nentry:\n  %r = call tailcc ptr @cirka_apply_1(ptr %f, ptr %a)\n  ret ptr %r\n}\nattributes #0 = { nounwind }\n"),
            "{ir}"
        );
        assert!(!ir.contains("hidden"), "{ir}");
        assert!(!ir.contains("cirka_module_init"), "{ir}");
        assert!(!ir.contains("cirka_tls_addr"), "{ir}");
        let catch_main = "  let u = alloc Int.I(0)\n  let f = mkclosure quot(5)\n  let (st, v) = catch apply f(u)\n  drop v\n  ret st";
        let ir = emit(&hook_module(catch_main, "owned", false), Options::default());
        assert!(
            ir.contains("define ptr @cirka_call_1(ptr %f, ptr %a) hot #0 personality ptr @cirka_personality {\nentry:\n  %r = invoke tailcc ptr @cirka_apply_1(ptr %f, ptr %a) to label %ok unwind label %uncaught\nok:\n  ret ptr %r\nuncaught:\n  %lp = landingpad { ptr, i32 } catch ptr null\n  %ue = extractvalue { ptr, i32 } %lp, 0\n  call void @cirka_uncaught_exit(ptr %ue)\n  unreachable\n}\ndefine internal void @cirka.raise(ptr %v)"),
            "{ir}"
        );
        assert!(ir.contains("define i64 @cirka_main()"), "{ir}");
    }

    /// The C entry of an export (08-ffi.md §10, ADR-248), pinned in both
    /// modes: without unwinding, a plain call between
    /// `cirka_export_enter` and `cirka_export_leave` (the fatal paths see
    /// the thread's export); in the unwinding mode with a handler that may
    /// raise, an `invoke` whose catch-all pad ends the process through
    /// `cirka_export_uncaught` with the symbol.
    #[test]
    fn export_entries_never_let_an_exception_reach_c() {
        let src = "type Int { I = 0 { v: i64 } }

fn h(x: i64) -> i64 {
entry:
  let neg = prim lt(x, 0)
  switch neg { 1 => bad, default => good }
good:
  ret x
bad:
  let e = alloc Int.I(x)
  raise e
}

fn main() -> i64 {
entry:
  ret 0
}
";
        let mut m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), src).unwrap();
        m.exports.push(cirka_mir::Export {
            symbol: "ex".into(),
            handler: "h".into(),
            c_sig: cirka_mir::CSig::scalars(&[cirka_mir::CTy::I64], cirka_mir::CTy::I64),
        });
        let entry = |ir: &str| {
            let at = ir
                .find("define i64 @ex(")
                .unwrap_or_else(|| panic!("no entry: {ir}"));
            let rest = &ir[at..];
            rest[..rest.find("\n}\n").unwrap() + 3].to_string()
        };
        let plain = emit(&m, Options::default());
        assert_eq!(
            entry(&plain),
            "define i64 @ex(i64 %c0) #0 {\nentry:\n  \
             %prev = call ptr @cirka_export_enter(ptr @\"cirka.export.ex\")\n  \
             %t1 = call tailcc i64 @\"_C1h\"(i64 %c0)\n  \
             call void @cirka_export_leave(ptr %prev)\n  \
             ret i64 %t1\n}\n"
        );
        assert!(
            plain.contains("call void @cirka_raise_abort(ptr %v"),
            "{plain}"
        );
        let unwinding = emit(
            &m,
            Options {
                unwind: true,
                ..Options::default()
            },
        );
        assert_eq!(
            entry(&unwinding),
            "define i64 @ex(i64 %c0) #0 personality ptr @cirka_personality {\nentry:\n  \
             %prev = call ptr @cirka_export_enter(ptr @\"cirka.export.ex\")\n  \
             %t1 = invoke tailcc i64 @\"_C1h\"(i64 %c0) to label %ok unwind label %uncaught\n  \
             ok:\n  \
             call void @cirka_export_leave(ptr %prev)\n  \
             ret i64 %t1\n\
             uncaught:\n  \
             %lp = landingpad { ptr, i32 } catch ptr null\n  \
             %ue = extractvalue { ptr, i32 } %lp, 0\n  \
             call void @cirka_export_uncaught(ptr @\"cirka.export.ex\", ptr %ue)\n  \
             unreachable\n}\n"
        );
        for ir in [&plain, &unwinding] {
            for d in EXPORT_DECLS {
                assert!(ir.contains(&format!("declare {d}\n")), "{d}: {ir}");
            }
            assert!(
                ir.contains(
                    "@\"cirka.export.ex\" = private unnamed_addr constant [3 x i8] c\"ex\\00\"\n"
                ),
                "{ir}"
            );
        }
        // Without exports, none of it.
        m.exports.clear();
        let none = emit(&m, Options::default());
        assert!(!none.contains("cirka_export"), "{none}");
    }

    /// `module_symbols` names every C symbol that a generated module
    /// declares or defines with external linkage, in every mode: the front
    /// ends refuse exports by them (E1274).
    #[test]
    fn module_symbols_cover_the_generated_declarations() {
        let known = module_symbols();
        assert!(known.contains(&"memcmp") && known.contains(&"cirka_alloc"));
        assert!(!known.iter().any(|n| n.starts_with("llvm.")));
        let src = format!("{EXC_SRC}\nfn main() -> i64 {{\nentry:\n  ret 0\n}}\n");
        let mut m = cirka_mir::parse::parse(cirka_diagnostics::FileId(0), &src).unwrap();
        m.exports.push(cirka_mir::Export {
            symbol: "ex".into(),
            handler: "say".into(),
            c_sig: cirka_mir::CSig::scalars(&[cirka_mir::CTy::I64], cirka_mir::CTy::I64),
        });
        for (unwind, library) in [(false, false), (true, false), (false, true), (true, true)] {
            let ir = emit(
                &m,
                Options {
                    unwind,
                    library,
                    debug_rt: library,
                    ..Options::default()
                },
            );
            for line in ir.lines() {
                let global = (line.starts_with("declare ") || line.starts_with("define "))
                    && !line.contains(" internal ")
                    && !line.contains(" private ");
                let external = line.starts_with('@') && line.contains(" = external ");
                if !global && !external {
                    continue;
                }
                let Some(at) = line.find('@') else { continue };
                let rest = &line[at + 1..];
                if rest.starts_with('"') || rest.starts_with("llvm.") {
                    continue;
                }
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                assert!(
                    name == "ex" || known.contains(&name.as_str()),
                    "{name} ({unwind}, {library}): {line}"
                );
            }
        }
    }
}
