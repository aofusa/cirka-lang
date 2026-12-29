//! MIR data structures (06-ir.md §2).
//!
//! MIR is first-order, in A-normal form, strict, and makes ownership
//! explicit. Every function is top level; variables are function-local and
//! defined exactly once (block parameters play the role of phi nodes).

use cirka_diagnostics::Span;
use std::collections::HashMap;
use std::fmt;

/// Runtime representation of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    /// A pointer to a boxed object (RC managed unless static).
    Ptr,
    I64,
    I32,
    I8,
    F64,
}

impl Ty {
    pub fn name(self) -> &'static str {
        match self {
            Ty::Ptr => "ptr",
            Ty::I64 => "i64",
            Ty::I32 => "i32",
            Ty::I8 => "i8",
            Ty::F64 => "f64",
        }
    }

    pub fn from_name(s: &str) -> Option<Ty> {
        Some(match s {
            "ptr" => Ty::Ptr,
            "i64" => Ty::I64,
            "i32" => Ty::I32,
            "i8" => Ty::I8,
            "f64" => Ty::F64,
            _ => return None,
        })
    }

    pub fn is_ptr(self) -> bool {
        self == Ty::Ptr
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Ownership of a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Own {
    Owned,
    Borrowed,
}

/// A function-local variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Var(pub u32);

/// A basic block index within a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

/// A constant operand.
#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    Int(i64, Ty),
    Float(f64),
    /// A static immortal `BYTES` object.
    Str(Vec<u8>),
}

impl Const {
    pub fn ty(&self) -> Ty {
        match self {
            Const::Int(_, t) => *t,
            Const::Float(_) => Ty::F64,
            Const::Str(_) => Ty::Ptr,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Var(Var),
    Const(Const),
}

impl Operand {
    pub fn var(&self) -> Option<Var> {
        match self {
            Operand::Var(v) => Some(*v),
            Operand::Const(_) => None,
        }
    }
}

/// Reference to a constructor `Type.Ctor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CtorRef {
    pub ty: u32,
    pub ctor: u32,
}

/// Right-hand side of a `let`.
#[derive(Clone, Debug, PartialEq)]
pub enum Rhs {
    Lit(Const),
    Prim(Prim, Vec<Operand>),
    Alloc {
        ctor: CtorRef,
        args: Vec<Operand>,
        reuse: Option<Var>,
    },
    Proj {
        obj: Var,
        ctor: CtorRef,
        field: u32,
    },
    Call {
        func: String,
        args: Vec<Operand>,
    },
    Apply {
        clo: Var,
        args: Vec<Operand>,
    },
    MkClosure {
        func: String,
        args: Vec<Operand>,
    },
    MkThunk {
        func: String,
        args: Vec<Operand>,
    },
    Force(Var),
    DropReuse(Var),
    Extern {
        func: String,
        args: Vec<Operand>,
    },
    /// Address of a global (static immortal thunk / CAF).
    Global(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Instr {
    /// `let x = rhs`; `var` is `None` for `let _ = extern f(..)` returning void.
    Let {
        var: Option<Var>,
        rhs: Rhs,
    },
    /// `let (x1, .., xn) = call f(args)`: a direct call of a known function
    /// with multiple results (n >= 2, FEAT-0065). Every result is owned.
    LetMulti {
        vars: Vec<Var>,
        func: String,
        args: Vec<Operand>,
    },
    /// `let (st, v) = catch apply c(args)` (FEAT-0040): applies the closure
    /// `c` to `args` like `apply` (consuming both) and catches an exception
    /// raised inside the application. `vars` is `[st, v]`: `st` (`i64`) is
    /// 0 when the application returned, with `v` its result, and 1 when it
    /// raised, with `v` the exception value. `v` is owned.
    Catch {
        vars: [Var; 2],
        clo: Var,
        args: Vec<Operand>,
    },
    Dup(Var),
    Drop(Var),
    /// Destructive update `set obj T.C.field = val` (owned unique objects only).
    Set {
        obj: Var,
        ctor: CtorRef,
        field: u32,
        val: Operand,
    },
}

impl Instr {
    /// Variables defined by the instruction.
    pub fn defs(&self) -> &[Var] {
        match self {
            Instr::Let { var, .. } => var.as_slice(),
            Instr::LetMulti { vars, .. } => vars,
            Instr::Catch { vars, .. } => vars,
            _ => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Case {
    Ctor(CtorRef),
    Int(i64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Terminator {
    Ret(Operand),
    /// `ret (a1, .., an)` of a function with multiple results (FEAT-0065);
    /// consumes each pointer operand like `ret`.
    RetMulti(Vec<Operand>),
    Jump(BlockId, Vec<Operand>),
    Switch {
        scrut: Var,
        arms: Vec<(Case, BlockId)>,
        default: Option<BlockId>,
    },
    TailCall {
        func: String,
        args: Vec<Operand>,
    },
    /// Raises a message (a static string) as an exception (FEAT-0040;
    /// ended the program before).
    Panic(String),
    /// `raise x`: raises the owned value `x` as an exception (FEAT-0040).
    /// Like `ret`, every other owned reference is consumed before.
    Raise(Var),
    Unreachable,
}

impl Terminator {
    pub fn successors(&self) -> Vec<BlockId> {
        match self {
            Terminator::Jump(b, _) => vec![*b],
            Terminator::Switch { arms, default, .. } => {
                let mut v: Vec<BlockId> = arms.iter().map(|a| a.1).collect();
                v.extend(default.iter().copied());
                v
            }
            _ => vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub label: String,
    pub params: Vec<Var>,
    pub instrs: Vec<Instr>,
    pub term: Terminator,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub var: Var,
    pub own: Own,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    /// The single result type (when `rets` is empty; otherwise `rets[0]`).
    pub ret: Ty,
    /// Multiple results (FEAT-0065): empty for a function with one result
    /// (`ret`), otherwise the n >= 2 result types (`-> (ptr, i64)`).
    pub rets: Vec<Ty>,
    pub blocks: Vec<Block>,
    /// Names of variables (index = `Var.0`).
    pub var_names: Vec<String>,
    /// Types of variables (index = `Var.0`).
    pub var_tys: Vec<Ty>,
    /// Rarely entered (FEAT-0070): kept out of its callers and laid out
    /// away from the hot code. Written `cold fn` in the text format.
    pub cold: bool,
    pub span: Span,
}

impl Function {
    pub fn new(name: impl Into<String>, ret: Ty) -> Function {
        Function {
            name: name.into(),
            params: Vec::new(),
            ret,
            rets: Vec::new(),
            blocks: Vec::new(),
            var_names: Vec::new(),
            var_tys: Vec::new(),
            cold: false,
            span: Span::DUMMY,
        }
    }

    /// A function with multiple results `rets` (n >= 2).
    pub fn new_multi(name: impl Into<String>, rets: Vec<Ty>) -> Function {
        let mut f = Function::new(name, rets.first().copied().unwrap_or(Ty::Ptr));
        f.rets = rets;
        f
    }

    /// Whether the function returns multiple values.
    pub fn is_multi(&self) -> bool {
        !self.rets.is_empty()
    }

    /// The result types: `[ret]` or `rets`.
    pub fn results(&self) -> &[Ty] {
        if self.rets.is_empty() {
            std::slice::from_ref(&self.ret)
        } else {
            &self.rets
        }
    }

    pub fn new_var(&mut self, name: impl Into<String>, ty: Ty) -> Var {
        self.var_names.push(name.into());
        self.var_tys.push(ty);
        Var(self.var_names.len() as u32 - 1)
    }

    /// A fresh variable whose printed name is unique within the function.
    pub fn fresh_var(&mut self, hint: &str, ty: Ty) -> Var {
        let n = self.var_names.len();
        self.new_var(format!("{hint}%{n}"), ty)
    }

    /// A block label based on `base` that no block of the function has.
    pub fn fresh_label(&self, base: &str) -> String {
        let taken = |l: &str| self.blocks.iter().any(|b| b.label == l);
        let mut label = base.to_string();
        let mut i = 1;
        while taken(&label) {
            label = format!("{base}{i}");
            i += 1;
        }
        label
    }

    pub fn ty(&self, v: Var) -> Ty {
        self.var_tys[v.0 as usize]
    }

    pub fn var_name(&self, v: Var) -> &str {
        &self.var_names[v.0 as usize]
    }

    pub fn block(&self, b: BlockId) -> &Block {
        &self.blocks[b.0 as usize]
    }

    pub fn param_tys(&self) -> Vec<Ty> {
        self.params.iter().map(|p| self.ty(p.var)).collect()
    }

    /// Variables that hold static immortal objects, whose `dup` and `drop`
    /// do nothing (FEAT-0089): the results of `alloc` of a constructor
    /// without fields (`fieldless`), string constants and `global` (a
    /// CAF's thunk or a static object, FEAT-1006), and the parameters of
    /// blocks to which every jump passes such a variable or a string
    /// constant.
    pub fn static_vars(&self, fieldless: impl Fn(CtorRef) -> bool) -> Vec<bool> {
        let mut st = vec![false; self.var_names.len()];
        for b in &self.blocks {
            for i in &b.instrs {
                if let Instr::Let { var: Some(v), rhs } = i {
                    st[v.0 as usize] = match rhs {
                        Rhs::Alloc { ctor, .. } => fieldless(*ctor),
                        Rhs::Lit(Const::Str(_)) | Rhs::Global(_) => true,
                        _ => false,
                    };
                }
            }
        }
        // Block parameters are static until a jump passes them something
        // else (assumed first, for the parameters of loops).
        let mut jumped = vec![false; self.blocks.len()];
        for b in &self.blocks {
            if let Terminator::Jump(t, _) = &b.term
                && let Some(j) = jumped.get_mut(t.0 as usize)
            {
                *j = true;
            }
        }
        for (bi, b) in self.blocks.iter().enumerate().skip(1) {
            if jumped[bi] {
                for p in &b.params {
                    st[p.0 as usize] = self.ty(*p).is_ptr();
                }
            }
        }
        let mut changed = true;
        while changed {
            changed = false;
            for b in &self.blocks {
                let Terminator::Jump(t, args) = &b.term else {
                    continue;
                };
                let Some(target) = self.blocks.get(t.0 as usize) else {
                    continue;
                };
                for (p, a) in target.params.iter().zip(args) {
                    let ok = match a {
                        Operand::Var(v) => st[v.0 as usize],
                        Operand::Const(c) => matches!(c, Const::Str(_)),
                    };
                    if !ok && st[p.0 as usize] {
                        st[p.0 as usize] = false;
                        changed = true;
                    }
                }
            }
        }
        st
    }

    /// Predecessor lists for every block.
    pub fn predecessors(&self) -> Vec<Vec<BlockId>> {
        let mut preds = vec![Vec::new(); self.blocks.len()];
        for (i, b) in self.blocks.iter().enumerate() {
            for s in b.term.successors() {
                if let Some(p) = preds.get_mut(s.0 as usize)
                    && !p.contains(&BlockId(i as u32))
                {
                    p.push(BlockId(i as u32));
                }
            }
        }
        preds
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CtorDef {
    pub name: String,
    pub tag: u32,
    pub fields: Vec<Field>,
}

impl CtorDef {
    /// Number of pointer fields (stored first).
    pub fn nptr(&self) -> usize {
        self.fields.iter().filter(|f| f.ty.is_ptr()).count()
    }

    /// Slot index (in 8-byte words after the header) of field `i`:
    /// pointer fields come first, then scalars, each in declaration order.
    pub fn slot(&self, i: usize) -> usize {
        let f = &self.fields[i];
        if f.ty.is_ptr() {
            self.fields[..i].iter().filter(|g| g.ty.is_ptr()).count()
        } else {
            self.nptr() + self.fields[..i].iter().filter(|g| !g.ty.is_ptr()).count()
        }
    }

    /// Object size in bytes (8-byte header + 8 bytes per field).
    pub fn size(&self) -> usize {
        8 + 8 * self.fields.len()
    }

    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TypeDef {
    pub name: String,
    pub ctors: Vec<CtorDef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExternDecl {
    pub name: String,
    pub params: Vec<(Ty, Own)>,
    /// `None` = `void`.
    pub ret: Option<Ty>,
    /// The C signature of a foreign function: the parameters are `i64`
    /// (integers, pointers, addresses of aggregates) or `f64`, and the
    /// backend converts them to these C types at the call (and the result
    /// back; an aggregate result goes to an address before the arguments).
    pub c_sig: Option<cirka_core::CSig>,
    /// The C symbol when other than `name` (08-ffi.md §7.2).
    pub link: Option<String>,
    pub kind: cirka_core::ExternKind,
}

impl ExternDecl {
    /// The C symbol called or referred to.
    pub fn symbol(&self) -> &str {
        self.link.as_deref().unwrap_or(&self.name)
    }

    /// Whether a call reports errors through the thread's pending slot
    /// when the program unwinds exceptions (a runtime function named by
    /// `raising_extern`, called without a C signature).
    pub fn raises(&self) -> bool {
        self.kind == cirka_core::ExternKind::Call
            && self.c_sig.is_none()
            && raising_extern(self.symbol())
    }
}

/// A static immortal thunk evaluated on first use (a CAF), or a static
/// constructor object when `init` only builds one from constants
/// ([`Module::static_globals`], FEAT-1006).
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalDecl {
    pub name: String,
    /// A function with no parameters that computes the value.
    pub init: String,
}

/// A field of a static constructor object (FEAT-1006): every one is a
/// scalar or an immortal object.
#[derive(Clone, Debug, PartialEq)]
pub enum StaticField {
    /// An integer, a float, or a string constant (a static object).
    Const(Const),
    /// Another global (a CAF's static thunk or a static object).
    Global(String),
    /// A constructor without fields (a static object).
    Fieldless(CtorRef),
}

/// The value of a static global: one constructor and its fields in
/// declaration order.
#[derive(Clone, Debug, PartialEq)]
pub struct StaticCon {
    pub ctor: CtorRef,
    pub fields: Vec<StaticField>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Module {
    pub types: Vec<TypeDef>,
    /// C structs and unions of the FFI (08-ffi.md §7.2).
    pub caggs: Vec<cirka_core::CAgg>,
    pub externs: Vec<ExternDecl>,
    pub globals: Vec<GlobalDecl>,
    pub funcs: Vec<Function>,
    /// Run the cycle collector (`--cycles=collect`, 04-memory-model.md §5):
    /// otherwise `cycle_candidate` does nothing.
    pub collect_cycles: bool,
    /// The C libraries of the program (`-l<lib>`; `Program::libs`).
    pub libs: Vec<String>,
    /// The function `(ptr) -> i64` the runtime calls with an exception no
    /// handler caught that is not a message of the runtime; it reports it
    /// and returns the exit code (`Program::uncaught_hook`, 05-runtime.md
    /// §6.5, ADR-132). Not part of the text form.
    pub uncaught_hook: Option<String>,
    /// The functions exported to C (`Program::exports`, 08-ffi.md §10):
    /// the backend defines a C entry for each. Not part of the text form.
    pub exports: Vec<cirka_core::Export>,
    /// The declarations whose C types use C `long` or `wchar_t`
    /// (`Program::c_long_uses`, BUG-0200): the backend refuses them for a
    /// target whose C `long` is 32 bits. Not part of the text form.
    pub c_long_uses: Vec<cirka_core::CLongUse>,
    /// The globals that Core → MIR used without `force`, as static
    /// constants of Core (`cirka_core::value::static_globals`, BUG-0339):
    /// the verifier checks that each is a static constructor object
    /// ([`Module::static_globals`]), since a CAF used so would be used
    /// unevaluated. Not part of the text form.
    pub unforced: std::collections::BTreeSet<String>,
}

impl Module {
    pub fn ctypes(&self) -> cirka_core::CTypes<'_> {
        cirka_core::CTypes(&self.caggs)
    }

    pub fn ctor(&self, c: CtorRef) -> &CtorDef {
        &self.types[c.ty as usize].ctors[c.ctor as usize]
    }

    /// Whether the constructor has no fields: its objects are one static
    /// immortal object (the backend and the interpreter allocate none).
    pub fn fieldless(&self, c: CtorRef) -> bool {
        self.ctor(c).fields.is_empty()
    }

    pub fn ctor_name(&self, c: CtorRef) -> String {
        let t = &self.types[c.ty as usize];
        format!("{}.{}", t.name, t.ctors[c.ctor as usize].name)
    }

    pub fn find_ctor(&self, ty: &str, ctor: &str) -> Option<CtorRef> {
        let ti = self.types.iter().position(|t| t.name == ty)?;
        let ci = self.types[ti].ctors.iter().position(|c| c.name == ctor)?;
        Some(CtorRef {
            ty: ti as u32,
            ctor: ci as u32,
        })
    }

    pub fn func(&self, name: &str) -> Option<&Function> {
        self.funcs.iter().find(|f| f.name == name)
    }

    pub fn func_index(&self) -> HashMap<&str, usize> {
        self.funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.as_str(), i))
            .collect()
    }

    pub fn extern_decl(&self, name: &str) -> Option<&ExternDecl> {
        self.externs.iter().find(|e| e.name == name)
    }

    /// Whether the program catches exceptions (a `catch apply` anywhere):
    /// it then unwinds them (05-runtime.md §6.1, ADR-125). Otherwise an
    /// exception ends the program where it is raised, and nothing is
    /// cleaned up: no handler could observe the cleanup.
    pub fn catches(&self) -> bool {
        self.funcs.iter().any(|f| {
            f.blocks
                .iter()
                .any(|b| b.instrs.iter().any(|i| matches!(i, Instr::Catch { .. })))
        })
    }

    /// The globals that are static constructor objects instead of CAFs
    /// (FEAT-1006, 06-ir.md §2.2): their init function only builds one
    /// constructor with fields and returns it, and each argument is a
    /// constant, another global or a constructor without fields. Nothing
    /// such an object reaches is ever freed, and evaluating the init
    /// function would have no effect besides the allocation.
    pub fn static_globals(&self) -> HashMap<String, StaticCon> {
        let funcs = self.func_index();
        self.globals
            .iter()
            .filter_map(|g| {
                let f = &self.funcs[*funcs.get(g.init.as_str())?];
                Some((g.name.clone(), self.static_value(f)?))
            })
            .collect()
    }

    fn static_value(&self, f: &Function) -> Option<StaticCon> {
        if !f.params.is_empty() || !f.rets.is_empty() || f.blocks.len() != 1 {
            return None;
        }
        let b = &f.blocks[0];
        if !b.params.is_empty() {
            return None;
        }
        let Terminator::Ret(Operand::Var(r)) = &b.term else {
            return None;
        };
        let (last, defs) = b.instrs.split_last()?;
        let Instr::Let {
            var: Some(v),
            rhs:
                Rhs::Alloc {
                    ctor,
                    args,
                    reuse: None,
                },
        } = last
        else {
            return None;
        };
        let def = self.ctor(*ctor);
        if v != r || def.fields.is_empty() || args.len() != def.fields.len() {
            return None;
        }
        let mut known: HashMap<Var, StaticField> = HashMap::new();
        for i in defs {
            let Instr::Let { var: Some(x), rhs } = i else {
                return None;
            };
            let field = match rhs {
                Rhs::Lit(c) => StaticField::Const(c.clone()),
                Rhs::Global(g) => StaticField::Global(g.clone()),
                Rhs::Alloc {
                    ctor: k,
                    args,
                    reuse: None,
                } if args.is_empty() && self.fieldless(*k) => StaticField::Fieldless(*k),
                _ => return None,
            };
            known.insert(*x, field);
        }
        let fields = args
            .iter()
            .zip(&def.fields)
            .map(|(a, fd)| {
                let field = match a {
                    Operand::Const(c) => StaticField::Const(c.clone()),
                    Operand::Var(x) => known.get(x)?.clone(),
                };
                let ptr = match &field {
                    StaticField::Const(c) => c.ty().is_ptr(),
                    StaticField::Global(_) | StaticField::Fieldless(_) => true,
                };
                (ptr == fd.ty.is_ptr()).then_some(field)
            })
            .collect::<Option<Vec<_>>>()?;
        Some(StaticCon {
            ctor: *ctor,
            fields,
        })
    }
}

/// Primitive operations. Primitives never consume their pointer arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Prim {
    // i64 arithmetic
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    LShr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    // f64
    FAdd,
    FSub,
    FMul,
    FDiv,
    FNeg,
    FEq,
    FNe,
    FLt,
    FLe,
    FGt,
    FGe,
    // conversions
    I64ToF64,
    F64ToI64,
    I64ToI32,
    I32ToI64,
    I64ToI8,
    I8ToI64,
    F64Bits,
    BitsF64,
    // objects
    PtrEq,
    IsUnique,
    BytesNew,
    BytesLen,
    BytesGet,
    BytesSet,
    BytesData,
    ArrayNew,
    ArrayLen,
    ArrayGet,
    ArraySet,
    ArrayUnique,
    BytesGetI64,
    BytesSetI64,
    BytesGetF64,
    BytesSetF64,
    BytesUnique,
    /// `bytes_resize(b, n)`: consumes `b`; `b` with `max(n, 0)` bytes, in
    /// place when unique and the allocator can (FEAT-0096).
    BytesResize,
    ArraySetShared,
    BytesSetI64Shared,
    BytesSetF64Shared,
    /// `thunk_init(t, k, v)`: stores `v` in the `k`-th captured variable of
    /// the thunk `t` just allocated by `letrec` of values (knot-tying,
    /// FEAT-0126), replacing a placeholder. The captures before `k` must
    /// all be pointers.
    ThunkInit,
    /// `cycle_candidate(x)`: records `x` as a root of the cycle collector
    /// (04-memory-model.md §5); a no-op unless the program collects cycles.
    CycleCandidate,
    // The accesses above without the bounds check, where the index is known
    // to be in bounds (FEAT-0069, `bounds.rs`). See [`Prim::checked`].
    BytesGetUnchecked,
    BytesSetUnchecked,
    ArrayGetUnchecked,
    ArraySetUnchecked,
    BytesGetI64Unchecked,
    BytesSetI64Unchecked,
    BytesGetF64Unchecked,
    BytesSetF64Unchecked,
    ArraySetSharedUnchecked,
    BytesSetI64SharedUnchecked,
    BytesSetF64SharedUnchecked,
    /// `div` / `rem` by a divisor known to be non-zero (FEAT-0234): no
    /// zero check (except with the debug runtime).
    DivNz,
    RemNz,
    /// `is_value(x)`: 1 when `force x` would return `x` itself (not a thunk,
    /// a thunk being evaluated or an indirection); `x` is borrowed. Tests
    /// whether the length of a lazy array parameter can be read (FEAT-0069).
    IsValue,
}

impl Prim {
    pub const ALL: &'static [Prim] = &[
        Prim::Add,
        Prim::Sub,
        Prim::Mul,
        Prim::Div,
        Prim::Rem,
        Prim::Neg,
        Prim::And,
        Prim::Or,
        Prim::Xor,
        Prim::Shl,
        Prim::Shr,
        Prim::LShr,
        Prim::Eq,
        Prim::Ne,
        Prim::Lt,
        Prim::Le,
        Prim::Gt,
        Prim::Ge,
        Prim::FAdd,
        Prim::FSub,
        Prim::FMul,
        Prim::FDiv,
        Prim::FNeg,
        Prim::FEq,
        Prim::FNe,
        Prim::FLt,
        Prim::FLe,
        Prim::FGt,
        Prim::FGe,
        Prim::I64ToF64,
        Prim::F64ToI64,
        Prim::I64ToI32,
        Prim::I32ToI64,
        Prim::I64ToI8,
        Prim::I8ToI64,
        Prim::F64Bits,
        Prim::BitsF64,
        Prim::PtrEq,
        Prim::IsUnique,
        Prim::BytesNew,
        Prim::BytesLen,
        Prim::BytesGet,
        Prim::BytesSet,
        Prim::BytesData,
        Prim::ArrayNew,
        Prim::ArrayLen,
        Prim::ArrayGet,
        Prim::ArraySet,
        Prim::ArrayUnique,
        Prim::BytesGetI64,
        Prim::BytesSetI64,
        Prim::BytesGetF64,
        Prim::BytesSetF64,
        Prim::BytesUnique,
        Prim::BytesResize,
        Prim::ArraySetShared,
        Prim::BytesSetI64Shared,
        Prim::BytesSetF64Shared,
        Prim::ThunkInit,
        Prim::CycleCandidate,
        Prim::BytesGetUnchecked,
        Prim::BytesSetUnchecked,
        Prim::ArrayGetUnchecked,
        Prim::ArraySetUnchecked,
        Prim::BytesGetI64Unchecked,
        Prim::BytesSetI64Unchecked,
        Prim::BytesGetF64Unchecked,
        Prim::BytesSetF64Unchecked,
        Prim::ArraySetSharedUnchecked,
        Prim::BytesSetI64SharedUnchecked,
        Prim::BytesSetF64SharedUnchecked,
        Prim::DivNz,
        Prim::RemNz,
        Prim::IsValue,
    ];

    pub fn name(self) -> &'static str {
        use Prim::*;
        match self {
            Add => "add",
            Sub => "sub",
            Mul => "mul",
            Div => "div",
            Rem => "rem",
            Neg => "neg",
            And => "and",
            Or => "or",
            Xor => "xor",
            Shl => "shl",
            Shr => "shr",
            LShr => "lshr",
            Eq => "eq",
            Ne => "ne",
            Lt => "lt",
            Le => "le",
            Gt => "gt",
            Ge => "ge",
            FAdd => "fadd",
            FSub => "fsub",
            FMul => "fmul",
            FDiv => "fdiv",
            FNeg => "fneg",
            FEq => "feq",
            FNe => "fne",
            FLt => "flt",
            FLe => "fle",
            FGt => "fgt",
            FGe => "fge",
            I64ToF64 => "i64_to_f64",
            F64ToI64 => "f64_to_i64",
            I64ToI32 => "i64_to_i32",
            I32ToI64 => "i32_to_i64",
            I64ToI8 => "i64_to_i8",
            I8ToI64 => "i8_to_i64",
            F64Bits => "f64_bits",
            BitsF64 => "bits_f64",
            PtrEq => "ptr_eq",
            IsUnique => "is_unique",
            BytesNew => "bytes_new",
            BytesLen => "bytes_len",
            BytesGet => "bytes_get",
            BytesSet => "bytes_set",
            BytesData => "bytes_data",
            ArrayNew => "array_new",
            ArrayLen => "array_len",
            ArrayGet => "array_get",
            ArraySet => "array_set",
            ArrayUnique => "array_unique",
            BytesGetI64 => "bytes_get_i64",
            BytesSetI64 => "bytes_set_i64",
            BytesGetF64 => "bytes_get_f64",
            BytesSetF64 => "bytes_set_f64",
            BytesUnique => "bytes_unique",
            BytesResize => "bytes_resize",
            ArraySetShared => "array_set_shared",
            BytesSetI64Shared => "bytes_set_i64_shared",
            BytesSetF64Shared => "bytes_set_f64_shared",
            ThunkInit => "thunk_init",
            CycleCandidate => "cycle_candidate",
            BytesGetUnchecked => "bytes_get_unchecked",
            BytesSetUnchecked => "bytes_set_unchecked",
            ArrayGetUnchecked => "array_get_unchecked",
            ArraySetUnchecked => "array_set_unchecked",
            BytesGetI64Unchecked => "bytes_get_i64_unchecked",
            BytesSetI64Unchecked => "bytes_set_i64_unchecked",
            BytesGetF64Unchecked => "bytes_get_f64_unchecked",
            BytesSetF64Unchecked => "bytes_set_f64_unchecked",
            ArraySetSharedUnchecked => "array_set_shared_unchecked",
            BytesSetI64SharedUnchecked => "bytes_set_i64_shared_unchecked",
            BytesSetF64SharedUnchecked => "bytes_set_f64_shared_unchecked",
            DivNz => "div_nz",
            RemNz => "rem_nz",
            IsValue => "is_value",
        }
    }

    /// The bounds-checked access that `self` performs without the check
    /// (FEAT-0069); `self` for every other primitive. Apart from the check,
    /// an unchecked access behaves exactly like its checked one.
    pub fn checked(self) -> Prim {
        use Prim::*;
        match self {
            BytesGetUnchecked => BytesGet,
            BytesSetUnchecked => BytesSet,
            ArrayGetUnchecked => ArrayGet,
            ArraySetUnchecked => ArraySet,
            BytesGetI64Unchecked => BytesGetI64,
            BytesSetI64Unchecked => BytesSetI64,
            BytesGetF64Unchecked => BytesGetF64,
            BytesSetF64Unchecked => BytesSetF64,
            ArraySetSharedUnchecked => ArraySetShared,
            BytesSetI64SharedUnchecked => BytesSetI64Shared,
            BytesSetF64SharedUnchecked => BytesSetF64Shared,
            DivNz => Div,
            RemNz => Rem,
            p => p,
        }
    }

    /// The access without the bounds check, for a bounds-checked access.
    pub fn unchecked(self) -> Option<Prim> {
        use Prim::*;
        Some(match self {
            BytesGet => BytesGetUnchecked,
            BytesSet => BytesSetUnchecked,
            ArrayGet => ArrayGetUnchecked,
            ArraySet => ArraySetUnchecked,
            BytesGetI64 => BytesGetI64Unchecked,
            BytesSetI64 => BytesSetI64Unchecked,
            BytesGetF64 => BytesGetF64Unchecked,
            BytesSetF64 => BytesSetF64Unchecked,
            ArraySetShared => ArraySetSharedUnchecked,
            BytesSetI64Shared => BytesSetI64SharedUnchecked,
            BytesSetF64Shared => BytesSetF64SharedUnchecked,
            Div => DivNz,
            Rem => RemNz,
            _ => return None,
        })
    }

    pub fn is_unchecked(self) -> bool {
        self.checked() != self
    }

    pub fn from_name(s: &str) -> Option<Prim> {
        Prim::ALL.iter().copied().find(|p| p.name() == s)
    }

    /// Parameter types and result type.
    pub fn signature(self) -> (&'static [Ty], Ty) {
        use Prim::*;
        use Ty::*;
        match self.checked() {
            Add | Sub | Mul | Div | Rem | And | Or | Xor | Shl | Shr | LShr | Eq | Ne | Lt | Le
            | Gt | Ge => (&[I64, I64], I64),
            Neg => (&[I64], I64),
            FAdd | FSub | FMul | FDiv => (&[F64, F64], F64),
            FNeg => (&[F64], F64),
            FEq | FNe | FLt | FLe | FGt | FGe => (&[F64, F64], I64),
            I64ToF64 => (&[I64], F64),
            F64ToI64 => (&[F64], I64),
            I64ToI32 => (&[I64], I32),
            I32ToI64 => (&[I32], I64),
            I64ToI8 => (&[I64], I8),
            I8ToI64 => (&[I8], I64),
            F64Bits => (&[F64], I64),
            BitsF64 => (&[I64], F64),
            PtrEq => (&[Ptr, Ptr], I64),
            IsUnique => (&[Ptr], I64),
            // bytes_new(len): a fresh zeroed BYTES object (owned).
            BytesNew => (&[I64], Ptr),
            BytesLen => (&[Ptr], I64),
            BytesGet => (&[Ptr, I64], I64),
            // bytes_set(b, i, v): in-place store; `b` must be unique.
            BytesSet => (&[Ptr, I64, I64], I64),
            // Raw pointer to the first byte (for C FFI); not an object.
            BytesData => (&[Ptr], I64),
            // array_new(len, init): every element is `init` (dup'ed len times).
            ArrayNew => (&[I64, Ptr], Ptr),
            ArrayLen => (&[Ptr], I64),
            // array_get returns a borrowed element (dup it to keep it).
            ArrayGet => (&[Ptr, I64], Ptr),
            // array_set(a, i, v): consumes `v`, drops the old element; `a` must be unique.
            ArraySet => (&[Ptr, I64, Ptr], I64),
            // array_unique(a): consumes `a`; returns it when unique, otherwise
            // a fresh copy (elements dup'ed) and `a` is dropped.
            ArrayUnique => (&[Ptr], Ptr),
            // 8-byte words (element `i` at byte offset 8*i) of a BYTES
            // object: the representation of unboxed arrays (FEAT-0123).
            BytesGetI64 => (&[Ptr, I64], I64),
            // bytes_set_i64(b, i, v): in-place store; `b` must be unique.
            BytesSetI64 => (&[Ptr, I64, I64], I64),
            BytesGetF64 => (&[Ptr, I64], F64),
            BytesSetF64 => (&[Ptr, I64, F64], I64),
            // bytes_unique(b): like array_unique for BYTES.
            BytesUnique => (&[Ptr], Ptr),
            // bytes_resize(b, n): consumes b (FEAT-0096).
            BytesResize => (&[Ptr, I64], Ptr),
            // Stores through a mutable borrow (FEAT-0124): the object may be
            // shared with its borrowed owner; otherwise like the plain stores.
            ArraySetShared => (&[Ptr, I64, Ptr], I64),
            BytesSetI64Shared => (&[Ptr, I64, I64], I64),
            BytesSetF64Shared => (&[Ptr, I64, F64], I64),
            ThunkInit => (&[Ptr, I64, Ptr], I64),
            CycleCandidate => (&[Ptr], I64),
            IsValue => (&[Ptr], I64),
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
            | RemNz => unreachable!("checked() maps unchecked accesses"),
        }
    }

    /// Whether the result is a borrowed pointer into an argument (like `proj`).
    pub fn result_borrowed(self) -> bool {
        matches!(self.checked(), Prim::ArrayGet)
    }

    /// Indices of pointer arguments that are consumed.
    pub fn consumes(self) -> &'static [usize] {
        match self.checked() {
            Prim::ArrayNew => &[1],
            Prim::ArraySet | Prim::ArraySetShared | Prim::ThunkInit => &[2],
            Prim::ArrayUnique | Prim::BytesUnique | Prim::BytesResize => &[0],
            _ => &[],
        }
    }
}

/// Kinds of heap objects (05-runtime.md §1). Must match `cirka-runtime`.
pub mod kind {
    pub const CON: u8 = 0;
    pub const FUN: u8 = 1;
    pub const PAP: u8 = 2;
    pub const THUNK: u8 = 3;
    pub const BLACKHOLE: u8 = 4;
    pub const IND: u8 = 5;
    pub const ARRAY: u8 = 6;
    pub const BYTES: u8 = 7;
    pub const BIGINT: u8 = 8;
    pub const FOREIGN: u8 = 9;
    pub const MUTVAR: u8 = 10;
    pub const MVAR: u8 = 11;
    pub const DENSE: u8 = 12;
}

/// Maximum arity of a function called through a closure (`apply`).
pub const MAX_CLOSURE_ARITY: usize = 8;

/// Runtime functions that report an exception through the thread's
/// pending slot instead of ending the program when it unwinds exceptions
/// (05-runtime.md §6.2): the generated code raises it after the call.
pub fn raising_extern(name: &str) -> bool {
    matches!(
        name,
        "cirka_panic_bytes" | "cirka_bytes_copy" | "cirka_bytes_eq" | "cirka_bytes_index"
    ) || DENSE_RAISING_EXTERNS.contains(&name)
}

/// The entry points of the dense arrays that report errors (19-dense-simd.md
/// §8.3): all but `cirka_dense_writable`, `cirka_dense_touch` and
/// `cirka_dense_kernels`. They return 0, 0.0 or null with the error pending.
pub const DENSE_RAISING_EXTERNS: &[&str] = &[
    "cirka_dense_new",
    "cirka_dense_len",
    "cirka_dense_bytes",
    "cirka_dense_code",
    "cirka_dense_unique",
    "cirka_dense_copy",
    "cirka_dense_get_f",
    "cirka_dense_get_i",
    "cirka_dense_set_f",
    "cirka_dense_set_i",
    "cirka_dense_byte",
    "cirka_dense_from_bytes",
    "cirka_dense_from_words",
    "cirka_dense_to_words",
    "cirka_dense_convert",
    "cirka_dense_map",
    "cirka_dense_rmsnorm",
    "cirka_dense_rope_cache",
    "cirka_dense_rope",
    "cirka_dense_dot",
    "cirka_dense_gemv",
    "cirka_dense_gemm",
    "cirka_dense_addr",
    "cirka_dense_store",
    "cirka_dense_load",
];
