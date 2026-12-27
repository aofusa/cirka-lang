//! Foreign calls (08-ffi.md §7.2): C signatures lowered to LLVM as clang
//! lowers them for x86_64 System V. Aggregates in registers are moved as
//! one LLVM value per eightbyte (`i64`, `i24`, `double`, `<2 x float>`),
//! aggregates in memory as `byval` arguments and `sret` results. The Core
//! value of an aggregate is the address of its bytes.
//!
//! Other targets (07-backend.md §6): scalars are lowered for each C
//! convention ([`CAbi`]); a signature with an aggregate is rejected before
//! code generation (`check_target`) where the convention is not System V.

use crate::target::CAbi;
use cirka_mir::{CSig, CTy, CType, CTypes, Pass};
use std::fmt::Write;

/// A C signature lowered to LLVM.
pub(crate) struct Lowered {
    /// How each C parameter is passed.
    pub params: Vec<Pass>,
    pub ret: Pass,
}

pub(crate) fn lower(ct: CTypes<'_>, sig: &CSig) -> Lowered {
    let (params, ret) = ct
        .assign(&sig.params, &sig.ret)
        .expect("ICE: C signature with an unknown type (MIR verification)");
    Lowered { params, ret }
}

/// Size and alignment of an aggregate (`[N x i8]` with `align A`).
pub(crate) fn size_align(ct: CTypes<'_>, t: &CType) -> (u64, u64) {
    ct.size_align(t)
        .expect("ICE: C aggregate without a layout (MIR verification)")
}

/// The LLVM type of a C scalar.
pub(crate) fn c_ll(t: CTy) -> &'static str {
    use CTy::*;
    match t {
        I8 | U8 => "i8",
        I16 | U16 => "i16",
        I32 | U32 => "i32",
        I64 | U64 => "i64",
        F32 => "float",
        F64 => "double",
        Ptr => "ptr",
        Void => "void",
    }
}

/// The extension attribute System V (as clang and gcc implement it)
/// expects for a small integer, with a trailing space. Apple's AArch64
/// convention extends them too (the caller, to 32 bits); Microsoft x64
/// does not (clang marks none there, and a callee's result has undefined
/// upper bits: the code extends it itself).
fn ext(t: CTy, abi: CAbi) -> &'static str {
    use CTy::*;
    if abi == CAbi::Win64 {
        return "";
    }
    match t {
        I8 | I16 => "signext ",
        U8 | U16 => "zeroext ",
        _ => "",
    }
}

/// A C parameter type with its extension attribute.
pub(crate) fn c_param(t: CTy, abi: CAbi) -> String {
    match ext(t, abi) {
        "" => c_ll(t).to_string(),
        a => format!("{} {}", c_ll(t), a.trim_end()),
    }
}

/// The LLVM result type, and its attributes (with a trailing space).
pub(crate) fn ret_ty(low: &Lowered, abi: CAbi) -> (String, &'static str) {
    match &low.ret {
        Pass::Scalar(t) => (c_ll(*t).to_string(), ext(*t, abi)),
        Pass::Memory => ("void".into(), ""),
        Pass::Regs(ps) => match ps.as_slice() {
            [p] => (p.llvm(), ""),
            _ => {
                let ts: Vec<String> = ps.iter().map(|p| p.llvm()).collect();
                (format!("{{ {} }}", ts.join(", ")), "")
            }
        },
    }
}

/// The declaration `declare ... @sym(...)` of a C function.
pub(crate) fn declaration(ct: CTypes<'_>, abi: CAbi, sym: &str, sig: &CSig) -> String {
    let low = lower(ct, sig);
    let (rt, rattr) = ret_ty(&low, abi);
    let mut ps = Vec::new();
    if low.ret == Pass::Memory {
        let (n, a) = size_align(ct, &sig.ret);
        ps.push(format!("ptr sret([{n} x i8]) align {}", a.max(8)));
    }
    let fixed = sig.variadic.unwrap_or(sig.params.len());
    for (t, pass) in sig.params.iter().zip(&low.params).take(fixed) {
        match pass {
            Pass::Scalar(s) => ps.push(c_param(*s, abi)),
            Pass::Regs(pieces) => ps.extend(pieces.iter().map(|p| p.llvm())),
            Pass::Memory => {
                let (n, a) = size_align(ct, t);
                ps.push(format!("ptr byval([{n} x i8]) align {}", a.max(8)));
            }
        }
    }
    if sig.variadic.is_some() {
        ps.push("...".into());
    }
    format!("declare {rattr}{rt} @{sym}({})", ps.join(", "))
}

/// Emits code into `lines` with fresh temporaries from `fresh`.
pub(crate) struct Emit<'a> {
    pub lines: &'a mut Vec<String>,
    pub fresh: &'a mut dyn FnMut() -> String,
}

impl Emit<'_> {
    fn t(&mut self) -> String {
        (self.fresh)()
    }

    fn line(&mut self, s: String) {
        self.lines.push(s);
    }

    /// `base + off` as a pointer.
    fn at(&mut self, base: &str, off: u64) -> String {
        if off == 0 {
            return base.to_string();
        }
        let p = self.t();
        self.line(format!(
            "{p} = getelementptr inbounds i8, ptr {base}, i64 {off}"
        ));
        p
    }

    fn inttoptr(&mut self, v: &str) -> String {
        let p = self.t();
        self.line(format!("{p} = inttoptr i64 {v} to ptr"));
        p
    }
}

/// A call of a C function. `callee` is `@sym` or a pointer value; `ops`
/// are the Core operands (`i64` / `double` text): the result's address
/// first for an aggregate result, then one per C parameter. A scalar
/// result is defined as `dst` (`i64` / `double`); returns whether it was.
#[allow(clippy::too_many_arguments)]
pub(crate) fn call(
    ct: CTypes<'_>,
    abi: CAbi,
    e: &mut Emit<'_>,
    dst: &str,
    callee: &str,
    sig: &CSig,
    explicit_type: bool,
    ops: &[String],
) -> bool {
    let low = lower(ct, sig);
    let agg_ret = sig.ret.is_agg();
    let out = if agg_ret {
        Some(e.inttoptr(&ops[0]))
    } else {
        None
    };
    let args = &ops[usize::from(agg_ret)..];
    let mut parts = Vec::new();
    let mut tys: Vec<String> = Vec::new();
    if low.ret == Pass::Memory {
        let (n, a) = size_align(ct, &sig.ret);
        parts.push(format!(
            "ptr sret([{n} x i8]) align {} {}",
            a.max(8),
            out.as_ref().unwrap()
        ));
        tys.push("ptr".into());
    }
    let fixed = sig.variadic.unwrap_or(sig.params.len());
    for (i, ((t, pass), o)) in sig.params.iter().zip(&low.params).zip(args).enumerate() {
        let is_fixed = i < fixed;
        match pass {
            Pass::Scalar(s) => {
                let v = match s {
                    CTy::I64 | CTy::U64 | CTy::F64 => o.clone(),
                    CTy::Ptr => e.inttoptr(o),
                    CTy::F32 => {
                        let x = e.t();
                        e.line(format!("{x} = fptrunc double {o} to float"));
                        x
                    }
                    s => {
                        let x = e.t();
                        e.line(format!("{x} = trunc i64 {o} to {}", c_ll(*s)));
                        x
                    }
                };
                parts.push(format!("{} {v}", c_param(*s, abi)));
                if is_fixed {
                    tys.push(c_ll(*s).into());
                }
            }
            Pass::Regs(pieces) => {
                let (_, a) = size_align(ct, t);
                let p = e.inttoptr(o);
                for (k, piece) in pieces.iter().enumerate() {
                    let at = e.at(&p, 8 * k as u64);
                    let v = e.t();
                    let ty = piece.llvm();
                    e.line(format!("{v} = load {ty}, ptr {at}, align {a}"));
                    parts.push(format!("{ty} {v}"));
                    if is_fixed {
                        tys.push(ty);
                    }
                }
            }
            Pass::Memory => {
                let (n, a) = size_align(ct, t);
                let p = e.inttoptr(o);
                parts.push(format!("ptr byval([{n} x i8]) align {} {p}", a.max(8)));
                if is_fixed {
                    tys.push("ptr".into());
                }
            }
        }
    }
    let (rt, rattr) = ret_ty(&low, abi);
    let fnty = if sig.variadic.is_some() {
        if tys.is_empty() {
            format!("{rt} (...)")
        } else {
            format!("{rt} ({}, ...)", tys.join(", "))
        }
    } else if explicit_type {
        format!("{rt} ({})", tys.join(", "))
    } else {
        rt.clone()
    };
    let call = format!("call {rattr}{fnty} {callee}({})", parts.join(", "));
    match &low.ret {
        Pass::Scalar(CTy::Void) | Pass::Memory => {
            e.line(call);
            false
        }
        Pass::Scalar(CTy::I64 | CTy::U64 | CTy::F64) => {
            e.line(format!("{dst} = {call}"));
            true
        }
        Pass::Scalar(s) => {
            let x = e.t();
            e.line(format!("{x} = {call}"));
            let conv = match s {
                CTy::Ptr => format!("ptrtoint ptr {x} to i64"),
                CTy::F32 => format!("fpext float {x} to double"),
                s if s.is_signed() => format!("sext {} {x} to i64", c_ll(*s)),
                s => format!("zext {} {x} to i64", c_ll(*s)),
            };
            e.line(format!("{dst} = {conv}"));
            true
        }
        Pass::Regs(pieces) => {
            let (_, a) = size_align(ct, &sig.ret);
            let out = out.unwrap();
            let r = e.t();
            e.line(format!("{r} = {call}"));
            if let [p] = pieces.as_slice() {
                e.line(format!("store {} {r}, ptr {out}, align {a}", p.llvm()));
            } else {
                for (k, p) in pieces.iter().enumerate() {
                    let v = e.t();
                    e.line(format!("{v} = extractvalue {rt} {r}, {k}"));
                    let at = e.at(&out, 8 * k as u64);
                    e.line(format!("store {} {v}, ptr {at}, align {a}", p.llvm()));
                }
            }
            false
        }
    }
}

/// What a C entry of the generated code is (08-ffi.md §7.2, §10).
pub(crate) enum Entry<'a> {
    /// The trampoline of a callback (`:callback h` of the extern `name`):
    /// it takes the environment in `r10` (`nest`) and passes it first,
    /// duplicated when the handler owns it.
    Callback { name: &'a str, dup_env: bool },
    /// The C function `symbol` of an export (ADR-248): it checks that
    /// the runtime can run Cirka code (`cirka_export_enter`), marks the
    /// thread as running the export until it returns
    /// (`cirka_export_leave`), and ends the process for an exception that
    /// would reach C (`cirka_export_uncaught`). Its name, a C string, is
    /// `@"cirka.export.<symbol>"` (`export_name`).
    Export { symbol: &'a str },
}

/// The definition of the C string holding the symbol of an export.
pub(crate) fn export_name(symbol: &str) -> String {
    format!(
        "@\"cirka.export.{symbol}\" = private unnamed_addr constant [{} x i8] c\"{symbol}\\00\"\n",
        symbol.len() + 1
    )
}

/// A C entry of the generated code (`entry`): the trampoline
/// `@"cb.<name>"` of a callback, a C function receiving the environment in
/// `r10` (`nest`) from the runtime's stub, or the C function of an export
/// (without the environment). It calls the handler `handler` (a `tailcc`
/// MIR function taking the environment of a callback, the result's address
/// for an aggregate result, and the Core values of the C arguments).
/// `catches`: the handler may raise, and an exception it raises cannot
/// unwind into C: the entry catches it and ends the process
/// (`cirka_uncaught_exit`, 05-runtime.md §6.3; `cirka_export_uncaught` for
/// an export). The C parameters and result follow the target's C
/// convention (`target.c_abi`, ADR-243). `overflow`: the handler takes its
/// arguments past the registers in the overflow area (`split_args`; in the
/// unwinding mode, BUG-0065, and on Microsoft x64 and AArch64, ADR-243,
/// ADR-389). Returns the
/// definition and the words of the area it uses.
#[allow(clippy::too_many_arguments)]
pub(crate) fn trampoline(
    ct: CTypes<'_>,
    target: &crate::Target,
    entry: Entry<'_>,
    sig: &CSig,
    handler: &str,
    handler_ret: &str,
    catches: bool,
    overflow: bool,
) -> (String, usize) {
    let low = lower(ct, sig);
    let abi = target.c_abi;
    let (rt, rattr) = ret_ty(&low, abi);
    let mut params = Vec::new();
    let mut body = Vec::new();
    let mut n = 0usize;
    let mut fresh = || {
        n += 1;
        format!("%t{n}")
    };
    let mut args = Vec::new();
    let mut e = Emit {
        lines: &mut body,
        fresh: &mut fresh,
    };
    let (export, dup_env) = match &entry {
        Entry::Callback { dup_env, .. } => {
            params.push("ptr nest %env".to_string());
            args.push("ptr %env".to_string());
            (None, *dup_env)
        }
        Entry::Export { symbol } => {
            let s = format!("@\"cirka.export.{symbol}\"");
            e.line(format!("%prev = call ptr @cirka_export_enter(ptr {s})"));
            (Some(s), false)
        }
    };
    let out = match &low.ret {
        Pass::Memory => {
            let (n, a) = size_align(ct, &sig.ret);
            params.push(format!("ptr sret([{n} x i8]) align {} %sret", a.max(8)));
            Some("%sret".to_string())
        }
        Pass::Regs(_) => {
            let (n, a) = size_align(ct, &sig.ret);
            e.line(format!("%out = alloca [{n} x i8], align {}", a.max(8)));
            Some("%out".to_string())
        }
        Pass::Scalar(_) => None,
    };
    if let Some(o) = &out {
        let x = e.t();
        e.line(format!("{x} = ptrtoint ptr {o} to i64"));
        args.push(format!("i64 {x}"));
    }
    for (i, (t, pass)) in sig.params.iter().zip(&low.params).enumerate() {
        match pass {
            Pass::Scalar(s) => {
                let c = format!("%c{i}");
                params.push(format!("{} {c}", c_param(*s, abi)));
                let v = match s {
                    CTy::I64 | CTy::U64 => format!("i64 {c}"),
                    CTy::F64 => format!("double {c}"),
                    CTy::Ptr => {
                        let x = e.t();
                        e.line(format!("{x} = ptrtoint ptr {c} to i64"));
                        format!("i64 {x}")
                    }
                    CTy::F32 => {
                        let x = e.t();
                        e.line(format!("{x} = fpext float {c} to double"));
                        format!("double {x}")
                    }
                    s => {
                        let x = e.t();
                        let op = if s.is_signed() { "sext" } else { "zext" };
                        e.line(format!("{x} = {op} {} {c} to i64", c_ll(*s)));
                        format!("i64 {x}")
                    }
                };
                args.push(v);
            }
            Pass::Regs(pieces) => {
                let (n, a) = size_align(ct, t);
                let m = format!("%m{i}");
                e.line(format!("{m} = alloca [{n} x i8], align {}", a.max(8)));
                for (k, p) in pieces.iter().enumerate() {
                    let c = format!("%c{i}.{k}");
                    params.push(format!("{} {c}", p.llvm()));
                    let at = e.at(&m, 8 * k as u64);
                    e.line(format!("store {} {c}, ptr {at}, align {a}", p.llvm()));
                }
                let x = e.t();
                e.line(format!("{x} = ptrtoint ptr {m} to i64"));
                args.push(format!("i64 {x}"));
            }
            Pass::Memory => {
                let (n, a) = size_align(ct, t);
                let c = format!("%c{i}");
                params.push(format!("ptr byval([{n} x i8]) align {} {c}", a.max(8)));
                let x = e.t();
                e.line(format!("{x} = ptrtoint ptr {c} to i64"));
                args.push(format!("i64 {x}"));
            }
        }
    }
    if dup_env {
        e.line("call void @cirka_dup(ptr %env)".into());
    }
    let r = e.t();
    let (stores, args, words) = if overflow {
        crate::split_args(
            crate::ArgRegs::of(target),
            &args,
            handler_ret,
            &format!("{r}.a"),
        )
    } else {
        (Vec::new(), args.join(", "), 0)
    };
    for l in stores {
        e.line(l);
    }
    if catches {
        e.line(format!(
            "{r} = invoke tailcc {handler_ret} {handler}({args}) to label %ok unwind label %uncaught"
        ));
        e.line("ok:".into());
    } else {
        e.line(format!("{r} = call tailcc {handler_ret} {handler}({args})"));
    }
    if export.is_some() {
        e.line("call void @cirka_export_leave(ptr %prev)".into());
    }
    match &low.ret {
        Pass::Scalar(CTy::Void) | Pass::Memory => e.line("ret void".into()),
        Pass::Scalar(s) => {
            let v = match s {
                CTy::I64 | CTy::U64 | CTy::F64 => r.clone(),
                CTy::Ptr => {
                    let x = e.t();
                    e.line(format!("{x} = inttoptr i64 {r} to ptr"));
                    x
                }
                CTy::F32 => {
                    let x = e.t();
                    e.line(format!("{x} = fptrunc double {r} to float"));
                    x
                }
                s => {
                    let x = e.t();
                    e.line(format!("{x} = trunc i64 {r} to {}", c_ll(*s)));
                    x
                }
            };
            e.line(format!("ret {} {v}", c_ll(*s)));
        }
        Pass::Regs(pieces) => {
            let (_, a) = size_align(ct, &sig.ret);
            let out = out.unwrap();
            let mut acc = "undef".to_string();
            for (k, p) in pieces.iter().enumerate() {
                let at = e.at(&out, 8 * k as u64);
                let v = e.t();
                e.line(format!("{v} = load {}, ptr {at}, align {a}", p.llvm()));
                if pieces.len() == 1 {
                    acc = v;
                } else {
                    let x = e.t();
                    e.line(format!(
                        "{x} = insertvalue {rt} {acc}, {} {v}, {k}",
                        p.llvm()
                    ));
                    acc = x;
                }
            }
            e.line(format!("ret {rt} {acc}"));
        }
    }
    let mut s = String::new();
    let head = match &entry {
        Entry::Callback { name, .. } => format!("define internal {rattr}{rt} @\"cb.{name}\""),
        Entry::Export { symbol } => format!("define {rattr}{rt} @{symbol}"),
    };
    let _ = writeln!(
        s,
        "{head}({}) #0{} {{\nentry:",
        params.join(", "),
        if catches {
            " personality ptr @cirka_personality"
        } else {
            ""
        }
    );
    for l in body {
        let _ = writeln!(s, "  {l}");
    }
    if catches {
        s.push_str("uncaught:\n  %lp = landingpad { ptr, i32 } catch ptr null\n  %ue = extractvalue { ptr, i32 } %lp, 0\n");
        match &export {
            Some(name) => {
                let _ = writeln!(s, "  call void @cirka_export_uncaught(ptr {name}, ptr %ue)");
            }
            None => s.push_str("  call void @cirka_uncaught_exit(ptr %ue)\n"),
        }
        s.push_str("  unreachable\n");
    }
    s.push_str("}\n");
    (s, words)
}
