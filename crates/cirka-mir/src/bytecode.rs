//! Bytecode of the MIR VM (06-ir.md §2.6, FEAT-1035).
//!
//! [`compile`] turns a verified module into one flat instruction list per
//! function, in one linear pass over the MIR. Names (functions, externs,
//! constructors, globals, strings) become indices; every variable of a
//! function is a register at its own index (`Var.0`), so the frame of a
//! call is laid out as the reference interpreter's and its cleanup sets
//! (`unwind::cleanups`) apply as they are. Constants get registers after
//! the variables, filled once per call from the function's initial frame
//! (the VM links them when it starts); the parallel moves of a jump use
//! scratch registers after those. Jumps hold the index of their target
//! instruction.
//!
//! The compiler is pure: it does not touch a heap. The VM
//! (`interp::vm`) links the constants and runs the code.

use crate::ir::*;
use crate::perceus::{Sigs, instr_uses, term_uses};
use std::collections::HashMap;

/// A register: an index into the frame of a call.
pub type Reg = u32;

/// No target / no register.
pub const NONE: u32 = u32::MAX;

/// A constant that the VM puts in a register of every frame of a function.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    Int(i64),
    Float(f64),
    /// A static string, by index in [`Program::strings`].
    Str(u32),
    /// The static object of a constructor without fields.
    Fieldless(CtorRef),
    /// The object of a global, by index in [`Program::globals`].
    Global(u32),
}

/// The hashable identity of a [`ConstVal`] (floats by their bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ConstKey {
    Int(i64),
    Float(u64),
    Str(u32),
    Fieldless(u32, u32),
    Global(u32),
}

impl ConstVal {
    fn key(&self) -> ConstKey {
        match self {
            ConstVal::Int(i) => ConstKey::Int(*i),
            ConstVal::Float(x) => ConstKey::Float(x.to_bits()),
            ConstVal::Str(s) => ConstKey::Str(*s),
            ConstVal::Fieldless(c) => ConstKey::Fieldless(c.ty, c.ctor),
            ConstVal::Global(g) => ConstKey::Global(*g),
        }
    }
}

/// The key of a switch arm: a constructor's tag or an integer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmKey {
    Tag(u32),
    Int(i64),
}

/// A constructor with fields, as `alloc` and `proj` need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtorInfo {
    pub ctor: CtorRef,
    pub tag: u32,
    /// Object size in bytes (`CtorDef::size`).
    pub size: u32,
}

/// One instruction. Operand lists (`args`, `n`) are ranges of the
/// function's [`Func::pool`]; `func` is an index in `Module::funcs`, `ctor`
/// in [`Program::ctors`], `ext` in `Module::externs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Mov {
        dst: Reg,
        src: Reg,
    },
    // i64 arithmetic and comparisons (the hot primitives, inline).
    AddI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    SubI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    MulI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    EqI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    NeI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LtI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LeI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GtI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GeI {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    // f64 arithmetic and comparisons (FEAT-1035: through `Bin`, each was a
    // second dispatch on the primitive and both readings of each operand).
    AddF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    SubF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    MulF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    DivF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LtF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    LeF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GtF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    GeF {
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// Another binary primitive that cannot fail ([`pure_binary`]).
    Bin {
        prim: Prim,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    /// A unary primitive that cannot fail ([`pure_unary`]).
    Un {
        prim: Prim,
        dst: Reg,
        a: Reg,
    },
    /// Any other primitive (at most 3 operands), through the machine.
    Prim {
        prim: Prim,
        dst: Reg,
        args: u32,
        n: u32,
    },
    Alloc {
        dst: Reg,
        ctor: u32,
        args: u32,
        n: u32,
    },
    AllocReuse {
        dst: Reg,
        tok: Reg,
        ctor: u32,
        args: u32,
        n: u32,
    },
    Proj {
        dst: Reg,
        obj: Reg,
        ctor: u32,
        field: u32,
    },
    Set {
        obj: Reg,
        field: u32,
        val: Reg,
    },
    Dup {
        r: Reg,
    },
    Drop {
        r: Reg,
    },
    /// `drop` of a reuse token: frees the memory without its fields.
    FreeToken {
        r: Reg,
    },
    DropReuse {
        dst: Reg,
        src: Reg,
    },
    Force {
        dst: Reg,
        src: Reg,
    },
    Call {
        dst: Reg,
        func: u32,
        args: u32,
        n: u32,
    },
    /// `let (d1, .., dk) = call f(..)`: the `nd` result registers are at
    /// `dsts` in the pool.
    CallMulti {
        dsts: u32,
        nd: u32,
        func: u32,
        args: u32,
        n: u32,
    },
    Apply {
        dst: Reg,
        clo: Reg,
        args: u32,
        n: u32,
    },
    Catch {
        st: Reg,
        v: Reg,
        clo: Reg,
        args: u32,
        n: u32,
    },
    MkClosure {
        dst: Reg,
        func: u32,
        args: u32,
        n: u32,
    },
    MkThunk {
        dst: Reg,
        func: u32,
        args: u32,
        n: u32,
    },
    /// `dst` is [`NONE`] for an extern returning `void`.
    Extern {
        dst: Reg,
        ext: u32,
        args: u32,
        n: u32,
    },
    // Terminators.
    Jump {
        target: u32,
    },
    /// The `narms` arms are at `arms` in [`Func::arms`]; `default` is a
    /// target or [`NONE`].
    Switch {
        scrut: Reg,
        arms: u32,
        narms: u32,
        default: u32,
    },
    Ret {
        src: Reg,
    },
    RetMulti {
        args: u32,
        n: u32,
    },
    TailCall {
        func: u32,
        args: u32,
        n: u32,
    },
    /// `let r = apply c(..); ret r`.
    TailApply {
        clo: Reg,
        args: u32,
        n: u32,
    },
    /// Raises a message, by index in [`Program::msgs`].
    Panic {
        msg: u32,
    },
    Raise {
        src: Reg,
    },
    Unreachable,
}

/// The bytecode of one function.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Func {
    pub code: Vec<Op>,
    /// The MIR position (block, instruction index) of each instruction,
    /// for the cleanup sets of exceptions. A terminator has the index
    /// after the block's last instruction.
    pub locs: Vec<(u32, u32)>,
    /// Operand registers of the instructions with operand lists.
    pub pool: Vec<Reg>,
    /// Switch arms: key and target.
    pub arms: Vec<(ArmKey, u32)>,
    /// The registers of the parameters.
    pub params: Vec<Reg>,
    /// Frame size.
    pub nregs: u32,
    /// The constant registers and their values.
    pub consts: Vec<(Reg, ConstVal)>,
    /// The registers of the variables that some path may read before it
    /// defines them (see [`maybe_undefined`]): a tail call that reuses the
    /// frame sets them to 0, as a new frame has them.
    pub reset: Vec<Reg>,
}

/// A compiled module.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    /// By index in `Module::funcs`.
    pub funcs: Vec<Func>,
    pub ctors: Vec<CtorInfo>,
    pub strings: Vec<Vec<u8>>,
    pub msgs: Vec<String>,
    /// Global names.
    pub globals: Vec<String>,
}

impl Program {
    /// Total number of instructions.
    pub fn len(&self) -> usize {
        self.funcs.iter().map(|f| f.code.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Whether `p` is a binary primitive that never fails and touches no
/// object (computed by [`eval_binary`]).
pub fn pure_binary(p: Prim) -> bool {
    use Prim::*;
    matches!(
        p,
        Add | Sub
            | Mul
            | And
            | Or
            | Xor
            | Shl
            | Shr
            | LShr
            | Eq
            | Ne
            | Lt
            | Le
            | Gt
            | Ge
            | FAdd
            | FSub
            | FMul
            | FDiv
            | FEq
            | FNe
            | FLt
            | FLe
            | FGt
            | FGe
    )
}

/// Whether `p` is a unary primitive that never fails and touches no
/// object (computed by [`eval_unary`]).
pub fn pure_unary(p: Prim) -> bool {
    use Prim::*;
    matches!(
        p,
        Neg | FNeg
            | I64ToF64
            | F64ToI64
            | I64ToI32
            | I32ToI64
            | I64ToI8
            | I8ToI64
            | F64Bits
            | BitsF64
    )
}

/// The result of a pure primitive: an integer or a float.
pub enum Num {
    I(i64),
    F(f64),
}

/// [`pure_binary`] primitives, given each operand both as an integer and
/// as a float (the interpreter's `Val::int` and `Val::float`).
pub fn eval_binary(p: Prim, xi: i64, yi: i64, xf: f64, yf: f64) -> Num {
    use Prim::*;
    let b = |c: bool| Num::I(c as i64);
    match p {
        Add => Num::I(xi.wrapping_add(yi)),
        Sub => Num::I(xi.wrapping_sub(yi)),
        Mul => Num::I(xi.wrapping_mul(yi)),
        And => Num::I(xi & yi),
        Or => Num::I(xi | yi),
        Xor => Num::I(xi ^ yi),
        Shl => Num::I(xi.wrapping_shl(yi as u32)),
        Shr => Num::I(xi.wrapping_shr(yi as u32)),
        LShr => Num::I(((xi as u64).wrapping_shr(yi as u32)) as i64),
        Eq => b(xi == yi),
        Ne => b(xi != yi),
        Lt => b(xi < yi),
        Le => b(xi <= yi),
        Gt => b(xi > yi),
        Ge => b(xi >= yi),
        FAdd => Num::F(xf + yf),
        FSub => Num::F(xf - yf),
        FMul => Num::F(xf * yf),
        FDiv => Num::F(xf / yf),
        FEq => b(xf == yf),
        FNe => b(xf != yf),
        FLt => b(xf < yf),
        FLe => b(xf <= yf),
        FGt => b(xf > yf),
        FGe => b(xf >= yf),
        _ => Num::I(0),
    }
}

/// [`pure_unary`] primitives.
pub fn eval_unary(p: Prim, xi: i64, xf: f64) -> Num {
    use Prim::*;
    match p {
        Neg => Num::I(xi.wrapping_neg()),
        FNeg => Num::F(-xf),
        I64ToF64 => Num::F(xi as f64),
        F64ToI64 => Num::I(xf as i64),
        I64ToI32 | I32ToI64 => Num::I(xi as i32 as i64),
        I64ToI8 | I8ToI64 => Num::I(xi as i8 as i64),
        F64Bits => Num::I(xf.to_bits() as i64),
        BitsF64 => Num::F(f64::from_bits(xi as u64)),
        _ => Num::I(0),
    }
}

/// Module-wide state of the compiler.
struct Compiler<'m> {
    m: &'m Module,
    sigs: Sigs,
    funcs: HashMap<&'m str, usize>,
    externs: HashMap<&'m str, usize>,
    globals: HashMap<&'m str, u32>,
    strings: HashMap<Vec<u8>, u32>,
    ctors: HashMap<CtorRef, u32>,
    prog: Program,
}

/// The function being compiled.
#[derive(Default)]
struct FnState {
    out: Func,
    const_regs: HashMap<ConstKey, Reg>,
    /// Scratch registers of parallel moves.
    temps: Vec<Reg>,
    /// The register of results nobody reads (`let _ = ..`).
    sink: Option<Reg>,
    /// Variables that hold reuse tokens.
    tokens: Vec<bool>,
    /// Current MIR position.
    loc: (u32, u32),
    /// Instructions whose targets are block indices still (to patch).
    jumps: Vec<usize>,
    /// The index of the function in `Module::funcs`.
    fi: u32,
    /// Whether a tail call of the function itself may become a jump to
    /// the entry (its entry block has no parameters).
    self_loop: bool,
}

impl FnState {
    fn new_reg(&mut self) -> Reg {
        let r = self.out.nregs;
        self.out.nregs += 1;
        r
    }

    fn emit(&mut self, op: Op) {
        self.out.code.push(op);
        self.out.locs.push(self.loc);
    }

    fn sink(&mut self) -> Reg {
        if let Some(r) = self.sink {
            return r;
        }
        let r = self.new_reg();
        self.sink = Some(r);
        r
    }

    fn temp(&mut self, i: usize) -> Reg {
        while self.temps.len() <= i {
            let r = self.new_reg();
            self.temps.push(r);
        }
        self.temps[i]
    }
}

/// Compiles a verified module. Fails on a name that does not resolve (a
/// module the verifier would reject).
pub fn compile(m: &Module) -> Result<Program, String> {
    let mut c = Compiler {
        m,
        sigs: Sigs::new(m),
        funcs: m.func_index(),
        externs: m
            .externs
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.as_str(), i))
            .collect(),
        globals: m
            .globals
            .iter()
            .enumerate()
            .map(|(i, g)| (g.name.as_str(), i as u32))
            .collect(),
        strings: HashMap::new(),
        ctors: HashMap::new(),
        prog: Program {
            globals: m.globals.iter().map(|g| g.name.clone()).collect(),
            ..Program::default()
        },
    };
    for f in &m.funcs {
        let out = c.function(f)?;
        c.prog.funcs.push(out);
    }
    Ok(c.prog)
}

impl Compiler<'_> {
    fn func(&self, name: &str) -> Result<u32, String> {
        self.funcs
            .get(name)
            .map(|&i| i as u32)
            .ok_or_else(|| format!("unknown function {name}"))
    }

    fn string(&mut self, s: &[u8]) -> u32 {
        if let Some(&i) = self.strings.get(s) {
            return i;
        }
        let i = self.prog.strings.len() as u32;
        self.prog.strings.push(s.to_vec());
        self.strings.insert(s.to_vec(), i);
        i
    }

    fn ctor(&mut self, c: CtorRef) -> Result<u32, String> {
        if let Some(&i) = self.ctors.get(&c) {
            return Ok(i);
        }
        let def = self
            .m
            .types
            .get(c.ty as usize)
            .and_then(|t| t.ctors.get(c.ctor as usize))
            .ok_or("unknown constructor")?;
        let i = self.prog.ctors.len() as u32;
        self.prog.ctors.push(CtorInfo {
            ctor: c,
            tag: def.tag,
            size: def.size() as u32,
        });
        self.ctors.insert(c, i);
        Ok(i)
    }

    fn const_reg(&mut self, st: &mut FnState, k: ConstVal) -> Reg {
        let key = k.key();
        if let Some(&r) = st.const_regs.get(&key) {
            return r;
        }
        let r = st.new_reg();
        st.out.consts.push((r, k));
        st.const_regs.insert(key, r);
        r
    }

    fn operand(&mut self, st: &mut FnState, o: &Operand) -> Reg {
        match o {
            Operand::Var(v) => v.0,
            Operand::Const(Const::Int(i, _)) => self.const_reg(st, ConstVal::Int(*i)),
            Operand::Const(Const::Float(x)) => self.const_reg(st, ConstVal::Float(*x)),
            Operand::Const(Const::Str(s)) => {
                let k = self.string(s);
                self.const_reg(st, ConstVal::Str(k))
            }
        }
    }

    /// Puts the registers of `os` in the pool: (start, count).
    fn operands(&mut self, st: &mut FnState, os: &[Operand]) -> (u32, u32) {
        let regs: Vec<Reg> = os.iter().map(|o| self.operand(st, o)).collect();
        let start = st.out.pool.len() as u32;
        st.out.pool.extend_from_slice(&regs);
        (start, regs.len() as u32)
    }

    /// The arguments of a call of `g`: as many as it has parameters (the
    /// interpreter pairs them up).
    fn call_args(&mut self, st: &mut FnState, g: u32, os: &[Operand]) -> (u32, u32) {
        let np = self.m.funcs[g as usize].params.len();
        self.operands(st, &os[..os.len().min(np)])
    }

    fn function(&mut self, f: &Function) -> Result<Func, String> {
        let nvars = f.var_names.len();
        let mut st = FnState {
            tokens: vec![false; nvars],
            fi: self.func(&f.name)?,
            self_loop: f.blocks.first().is_some_and(|b| b.params.is_empty()),
            ..FnState::default()
        };
        st.out.nregs = nvars as u32;
        st.out.params = f.params.iter().map(|p| p.var.0).collect();
        st.out.reset = maybe_undefined(&self.sigs, f);
        for b in &f.blocks {
            for i in &b.instrs {
                if let Instr::Let {
                    var: Some(x),
                    rhs: Rhs::DropReuse(_),
                } = i
                {
                    st.tokens[x.0 as usize] = true;
                }
            }
        }
        let mut block_pc = Vec::with_capacity(f.blocks.len());
        for (bi, b) in f.blocks.iter().enumerate() {
            block_pc.push(st.out.code.len() as u32);
            self.block(f, &mut st, bi, b)?;
        }
        // Block indices to instruction indices.
        let target = |b: u32| -> Result<u32, String> {
            block_pc
                .get(b as usize)
                .copied()
                .ok_or_else(|| format!("{}: jump to an unknown block", f.name))
        };
        for &pc in &st.jumps {
            match &mut st.out.code[pc] {
                Op::Jump { target: t } => *t = target(*t)?,
                Op::Switch {
                    arms,
                    narms,
                    default,
                    ..
                } => {
                    if *default != NONE {
                        *default = target(*default)?;
                    }
                    for k in *arms..*arms + *narms {
                        let arm = &mut st.out.arms[k as usize];
                        arm.1 = target(arm.1)?;
                    }
                }
                _ => {}
            }
        }
        Ok(st.out)
    }

    fn block(
        &mut self,
        f: &Function,
        st: &mut FnState,
        bi: usize,
        b: &Block,
    ) -> Result<(), String> {
        let n = b.instrs.len();
        for (ii, ins) in b.instrs.iter().enumerate() {
            st.loc = (bi as u32, ii as u32);
            if ii + 1 == n && self.tail(st, ins, &b.term)? {
                return Ok(());
            }
            self.instr(st, ins)?;
        }
        st.loc = (bi as u32, n as u32);
        self.term(f, st, &b.term)
    }

    /// The tail calls the interpreter recognizes: `let r = call f(..);
    /// ret r`, `let (..) = call f(..); ret (..)` and `let r = apply c(..);
    /// ret r`. Emits it and returns true for one.
    fn tail(&mut self, st: &mut FnState, ins: &Instr, term: &Terminator) -> Result<bool, String> {
        match (ins, term) {
            (Instr::LetMulti { vars, func, args }, Terminator::RetMulti(os))
                if vars.len() == os.len()
                    && vars.iter().zip(os).all(|(v, o)| o.var() == Some(*v)) =>
            {
                let g = self.func(func)?;
                self.tail_call(st, g, args);
                Ok(true)
            }
            (Instr::Let { var: Some(r), rhs }, Terminator::Ret(Operand::Var(rv))) if r == rv => {
                match rhs {
                    Rhs::Call { func, args } => {
                        let g = self.func(func)?;
                        self.tail_call(st, g, args);
                        Ok(true)
                    }
                    Rhs::Apply { clo, args } => {
                        let (args, n) = self.operands(st, args);
                        st.emit(Op::TailApply {
                            clo: clo.0,
                            args,
                            n,
                        });
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            _ => Ok(false),
        }
    }

    /// A tail call of `g` with the operands `os`. A call of the function
    /// itself with all its parameters becomes a loop: the parallel moves of
    /// the arguments to the parameters, the variables of `Func::reset`
    /// back to 0, and a jump to the entry. That is the interpreter's new
    /// frame for every register a path may read before writing it (see
    /// `vm_push`), and a jump takes fuel as a call does (FEAT-1035).
    fn tail_call(&mut self, st: &mut FnState, g: u32, os: &[Operand]) {
        let np = st.out.params.len();
        if st.self_loop && g == st.fi && os.len() >= np {
            let srcs: Vec<Reg> = os[..np].iter().map(|o| self.operand(st, o)).collect();
            let moves: Vec<(Reg, Reg)> = st
                .out
                .params
                .iter()
                .copied()
                .zip(srcs)
                .filter(|(d, s)| d != s)
                .collect();
            emit_moves(st, &moves);
            if !st.out.reset.is_empty() {
                let zero = self.const_reg(st, ConstVal::Int(0));
                for r in st.out.reset.clone() {
                    st.emit(Op::Mov { dst: r, src: zero });
                }
            }
            st.jumps.push(st.out.code.len());
            st.emit(Op::Jump { target: 0 });
            return;
        }
        let (args, n) = self.call_args(st, g, os);
        st.emit(Op::TailCall { func: g, args, n });
    }

    fn instr(&mut self, st: &mut FnState, ins: &Instr) -> Result<(), String> {
        match ins {
            Instr::Dup(v) => st.emit(Op::Dup { r: v.0 }),
            Instr::Drop(v) => {
                if st.tokens[v.0 as usize] {
                    st.emit(Op::FreeToken { r: v.0 });
                } else {
                    st.emit(Op::Drop { r: v.0 });
                }
            }
            Instr::Set {
                obj, field, val, ..
            } => {
                let val = self.operand(st, val);
                st.emit(Op::Set {
                    obj: obj.0,
                    field: *field,
                    val,
                });
            }
            Instr::Catch { vars, clo, args } => {
                let (args, n) = self.operands(st, args);
                st.emit(Op::Catch {
                    st: vars[0].0,
                    v: vars[1].0,
                    clo: clo.0,
                    args,
                    n,
                });
            }
            Instr::LetMulti { vars, func, args } => {
                let g = self.func(func)?;
                let (args, n) = self.call_args(st, g, args);
                let dsts = st.out.pool.len() as u32;
                st.out.pool.extend(vars.iter().map(|v| v.0));
                st.emit(Op::CallMulti {
                    dsts,
                    nd: vars.len() as u32,
                    func: g,
                    args,
                    n,
                });
            }
            Instr::Let { var, rhs } => {
                let dst = match var {
                    Some(x) => x.0,
                    None => st.sink(),
                };
                self.rhs(st, dst, var.is_none(), rhs)?;
            }
        }
        Ok(())
    }

    fn rhs(&mut self, st: &mut FnState, dst: Reg, void: bool, rhs: &Rhs) -> Result<(), String> {
        let m = self.m;
        match rhs {
            Rhs::Lit(c) => {
                let src = self.operand(st, &Operand::Const(c.clone()));
                st.emit(Op::Mov { dst, src });
            }
            Rhs::Prim(p, args) => self.prim(st, dst, *p, args)?,
            Rhs::Alloc { ctor, args, reuse } => {
                if m.types
                    .get(ctor.ty as usize)
                    .and_then(|t| t.ctors.get(ctor.ctor as usize))
                    .is_some_and(|d| d.fields.is_empty())
                {
                    // One static object; a reuse token is not used (as in
                    // the interpreter).
                    let src = self.const_reg(st, ConstVal::Fieldless(*ctor));
                    st.emit(Op::Mov { dst, src });
                    return Ok(());
                }
                let ci = self.ctor(*ctor)?;
                let (args, n) = self.operands(st, args);
                st.emit(match reuse {
                    Some(tok) => Op::AllocReuse {
                        dst,
                        tok: tok.0,
                        ctor: ci,
                        args,
                        n,
                    },
                    None => Op::Alloc {
                        dst,
                        ctor: ci,
                        args,
                        n,
                    },
                });
            }
            Rhs::Proj { obj, ctor, field } => {
                let ci = self.ctor(*ctor)?;
                st.emit(Op::Proj {
                    dst,
                    obj: obj.0,
                    ctor: ci,
                    field: *field,
                });
            }
            Rhs::Call { func, args } => {
                let g = self.func(func)?;
                let (args, n) = self.call_args(st, g, args);
                st.emit(Op::Call {
                    dst,
                    func: g,
                    args,
                    n,
                });
            }
            Rhs::Apply { clo, args } => {
                let (args, n) = self.operands(st, args);
                st.emit(Op::Apply {
                    dst,
                    clo: clo.0,
                    args,
                    n,
                });
            }
            Rhs::MkClosure { func, args } | Rhs::MkThunk { func, args } => {
                let g = self.func(func)?;
                if args.len() > m.funcs[g as usize].params.len() {
                    return Err(format!("{func} captures more than its parameters"));
                }
                let (args, n) = self.operands(st, args);
                st.emit(if matches!(rhs, Rhs::MkClosure { .. }) {
                    Op::MkClosure {
                        dst,
                        func: g,
                        args,
                        n,
                    }
                } else {
                    Op::MkThunk {
                        dst,
                        func: g,
                        args,
                        n,
                    }
                });
            }
            Rhs::Force(v) => st.emit(Op::Force { dst, src: v.0 }),
            Rhs::DropReuse(v) => st.emit(Op::DropReuse { dst, src: v.0 }),
            Rhs::Extern { func, args } => {
                let Some(&ext) = self.externs.get(func.as_str()) else {
                    return Err(format!("undeclared extern {func}"));
                };
                let (args, n) = self.operands(st, args);
                st.emit(Op::Extern {
                    dst: if void { NONE } else { dst },
                    ext: ext as u32,
                    args,
                    n,
                });
            }
            Rhs::Global(g) => {
                let Some(&gi) = self.globals.get(g.as_str()) else {
                    return Err(format!("unknown global {g}"));
                };
                let src = self.const_reg(st, ConstVal::Global(gi));
                st.emit(Op::Mov { dst, src });
            }
        }
        Ok(())
    }

    /// Instruction selection for primitives: the hot integer operations
    /// inline, the other pure ones by kind, the rest through the machine.
    fn prim(
        &mut self,
        st: &mut FnState,
        dst: Reg,
        p: Prim,
        args: &[Operand],
    ) -> Result<(), String> {
        if args.len() == 2 && pure_binary(p) {
            let a = self.operand(st, &args[0]);
            let b = self.operand(st, &args[1]);
            st.emit(match p {
                Prim::Add => Op::AddI { dst, a, b },
                Prim::Sub => Op::SubI { dst, a, b },
                Prim::Mul => Op::MulI { dst, a, b },
                Prim::Eq => Op::EqI { dst, a, b },
                Prim::Ne => Op::NeI { dst, a, b },
                Prim::Lt => Op::LtI { dst, a, b },
                Prim::Le => Op::LeI { dst, a, b },
                Prim::Gt => Op::GtI { dst, a, b },
                Prim::Ge => Op::GeI { dst, a, b },
                Prim::FAdd => Op::AddF { dst, a, b },
                Prim::FSub => Op::SubF { dst, a, b },
                Prim::FMul => Op::MulF { dst, a, b },
                Prim::FDiv => Op::DivF { dst, a, b },
                Prim::FLt => Op::LtF { dst, a, b },
                Prim::FLe => Op::LeF { dst, a, b },
                Prim::FGt => Op::GtF { dst, a, b },
                Prim::FGe => Op::GeF { dst, a, b },
                prim => Op::Bin { prim, dst, a, b },
            });
            return Ok(());
        }
        if args.len() == 1 && pure_unary(p) {
            let a = self.operand(st, &args[0]);
            st.emit(Op::Un { prim: p, dst, a });
            return Ok(());
        }
        if args.len() > 3 {
            return Err(format!("{} with {} operands", p.name(), args.len()));
        }
        let (args, n) = self.operands(st, args);
        st.emit(Op::Prim {
            prim: p,
            dst,
            args,
            n,
        });
        Ok(())
    }

    fn term(&mut self, f: &Function, st: &mut FnState, t: &Terminator) -> Result<(), String> {
        match t {
            Terminator::Ret(o) => {
                let src = self.operand(st, o);
                st.emit(Op::Ret { src });
            }
            Terminator::RetMulti(os) => {
                let (args, n) = self.operands(st, os);
                st.emit(Op::RetMulti { args, n });
            }
            Terminator::Jump(b, args) => {
                let Some(target) = f.blocks.get(b.0 as usize) else {
                    return Err(format!("{}: jump to an unknown block", f.name));
                };
                let srcs: Vec<Reg> = args.iter().map(|o| self.operand(st, o)).collect();
                let moves: Vec<(Reg, Reg)> = target
                    .params
                    .iter()
                    .zip(srcs)
                    .map(|(p, s)| (p.0, s))
                    .filter(|(d, s)| d != s)
                    .collect();
                emit_moves(st, &moves);
                st.jumps.push(st.out.code.len());
                st.emit(Op::Jump { target: b.0 });
            }
            Terminator::Switch {
                scrut,
                arms,
                default,
            } => {
                let start = st.out.arms.len() as u32;
                for (c, b) in arms {
                    let key = match c {
                        Case::Ctor(c) => ArmKey::Tag(
                            self.m
                                .types
                                .get(c.ty as usize)
                                .and_then(|t| t.ctors.get(c.ctor as usize))
                                .ok_or("unknown constructor")?
                                .tag,
                        ),
                        Case::Int(k) => ArmKey::Int(*k),
                    };
                    st.out.arms.push((key, b.0));
                }
                st.jumps.push(st.out.code.len());
                st.emit(Op::Switch {
                    scrut: scrut.0,
                    arms: start,
                    narms: arms.len() as u32,
                    default: default.map_or(NONE, |b| b.0),
                });
            }
            Terminator::TailCall { func, args } => {
                let g = self.func(func)?;
                self.tail_call(st, g, args);
            }
            Terminator::Panic(msg) => {
                let k = self.prog.msgs.len() as u32;
                self.prog.msgs.push(msg.clone());
                st.emit(Op::Panic { msg: k });
            }
            Terminator::Raise(x) => st.emit(Op::Raise { src: x.0 }),
            Terminator::Unreachable => st.emit(Op::Unreachable),
        }
        Ok(())
    }
}

/// The variables of `f` that some path may read before it defines them,
/// by a forward analysis of the variables defined on every path (the
/// parameters at the entry, what each instruction defines, and a block's
/// parameters on the `jump`s to it: only a `jump` writes them, and the
/// verifier lets the default target of a `switch` have parameters). The
/// verifier lets such a variable through when its count is 0 on every
/// path into a join (BUG-0147); the interpreter then reads the 0 of a new
/// frame. Unreachable blocks read nothing. The sets are bit sets, one word
/// per 64 variables.
pub fn maybe_undefined(sigs: &Sigs, f: &Function) -> Vec<Reg> {
    let nvars = f.var_names.len();
    let nb = f.blocks.len();
    if nb == 0 {
        return Vec::new();
    }
    let words = nvars.div_ceil(64);
    fn set(d: &mut [u64], v: Var) {
        let i = v.0 as usize;
        if let Some(w) = d.get_mut(i / 64) {
            *w |= 1u64 << (i % 64);
        }
    }
    fn has(d: &[u64], i: usize) -> bool {
        d.get(i / 64).is_some_and(|&w| w & (1u64 << (i % 64)) != 0)
    }
    // Per block: the variables defined on every path to its start (None
    // while no path has reached it).
    let mut at: Vec<Option<Vec<u64>>> = vec![None; nb];
    let mut entry = vec![0u64; words];
    for p in &f.params {
        set(&mut entry, p.var);
    }
    for v in &f.blocks[0].params {
        set(&mut entry, *v);
    }
    at[0] = Some(entry);
    let mut work = vec![0usize];
    while let Some(b) = work.pop() {
        let Some(mut d) = at[b].clone() else {
            continue;
        };
        let blk = &f.blocks[b];
        for ins in &blk.instrs {
            for v in ins.defs() {
                set(&mut d, *v);
            }
        }
        let jump = matches!(blk.term, Terminator::Jump(..));
        for t in blk.term.successors() {
            let t = t.0 as usize;
            if t >= nb {
                continue;
            }
            let mut td = d.clone();
            if jump {
                for v in &f.blocks[t].params {
                    set(&mut td, *v);
                }
            }
            if let Some(cur) = &mut at[t] {
                let mut changed = false;
                for (c, n) in cur.iter_mut().zip(&td) {
                    let both = *c & *n;
                    if both != *c {
                        *c = both;
                        changed = true;
                    }
                }
                if changed {
                    work.push(t);
                }
            } else {
                at[t] = Some(td);
                work.push(t);
            }
        }
    }
    let mut reset = vec![0u64; words];
    let mut read = |d: &[u64], v: Var| {
        let i = v.0 as usize;
        if i < nvars && !has(d, i) {
            set(&mut reset, v);
        }
    };
    for (b, blk) in f.blocks.iter().enumerate() {
        let Some(d0) = &at[b] else {
            continue;
        };
        let mut d = d0.clone();
        for ins in &blk.instrs {
            for (v, _) in instr_uses(sigs, ins) {
                read(&d[..], v);
            }
            for v in ins.defs() {
                set(&mut d, *v);
            }
        }
        for (v, _) in term_uses(sigs, &blk.term) {
            read(&d[..], v);
        }
    }
    let params: Vec<Reg> = f.params.iter().map(|p| p.var.0).collect();
    (0..nvars as Reg)
        .filter(|&r| has(&reset, r as usize) && !params.contains(&r))
        .collect()
}

/// The moves of a jump to its target's parameters, which happen at once
/// (the destinations are distinct). A move goes when no pending move
/// still reads its destination; the moves left then form cycles, and each
/// cycle goes through one scratch register. Linear in the number of moves.
fn emit_moves(st: &mut FnState, moves: &[(Reg, Reg)]) {
    // Per register: the pending moves that read it, and the move writing it.
    let mut readers: HashMap<Reg, Vec<usize>> = HashMap::new();
    let mut writer: HashMap<Reg, usize> = HashMap::new();
    for (i, &(d, s)) in moves.iter().enumerate() {
        readers.entry(s).or_default().push(i);
        writer.insert(d, i);
    }
    let mut uses: HashMap<Reg, usize> = readers.iter().map(|(r, v)| (*r, v.len())).collect();
    let mut src: Vec<Reg> = moves.iter().map(|m| m.1).collect();
    let mut done = vec![false; moves.len()];
    let mut ready: Vec<usize> = (0..moves.len())
        .filter(|&i| !uses.contains_key(&moves[i].0))
        .collect();
    let mut left = moves.len();
    let mut next = 0;
    while left > 0 {
        while let Some(i) = ready.pop() {
            let (dst, s) = (moves[i].0, src[i]);
            st.emit(Op::Mov { dst, src: s });
            done[i] = true;
            left -= 1;
            if let Some(u) = uses.get_mut(&s) {
                *u -= 1;
                if *u == 0
                    && let Some(&w) = writer.get(&s)
                    && !done[w]
                {
                    ready.push(w);
                }
            }
        }
        if left == 0 {
            break;
        }
        // Only cycles are left: each pending destination has exactly one
        // pending reader. Save one destination and let its reader read the
        // copy; the cycle then unwinds before the scratch is needed again.
        while done[next] {
            next += 1;
        }
        let d = moves[next].0;
        let t = st.temp(0);
        st.emit(Op::Mov { dst: t, src: d });
        for &i in readers.get(&d).map_or(&[][..], |v| &v[..]) {
            if !done[i] {
                src[i] = t;
            }
        }
        uses.insert(d, 0);
        uses.insert(t, 1);
        ready.push(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirka_diagnostics::FileId;

    fn compiled(src: &str) -> (Module, Program) {
        let m = crate::parse(FileId(0), src).expect("parse");
        let p = compile(&m).expect("compile");
        (m, p)
    }

    fn func<'p>(m: &Module, p: &'p Program, name: &str) -> &'p Func {
        &p.funcs[m.func_index()[name]]
    }

    const LOOP: &str = r#"
fn count(n: i64) -> i64 {
entry:
  jump loop(0, 0)
loop(i: i64, s: i64):
  let c = prim lt(i, n)
  switch c { 1 => body, default => done }
body:
  let s1 = prim add(s, i)
  let i1 = prim add(i, 1)
  jump loop(i1, s1)
done:
  ret s
}

fn swap(a: i64, b: i64, k: i64) -> i64 {
entry:
  jump loop(a, b, k)
loop(x: i64, y: i64, j: i64):
  let z = prim eq(j, 0)
  switch z { 1 => done, default => again }
again:
  let j1 = prim sub(j, 1)
  jump loop(y, x, j1)
done:
  let r = prim shl(x, 1)
  ret r
}

fn main() -> i64 {
entry:
  let r = call count(10)
  ret r
}
"#;

    /// Integer primitives become inline instructions; others go by kind.
    #[test]
    fn instruction_selection() {
        let (m, p) = compiled(LOOP);
        let f = func(&m, &p, "count");
        assert!(matches!(f.code[3], Op::LtI { .. }), "{:?}", f.code);
        assert!(f.code.iter().any(|o| matches!(o, Op::AddI { .. })));
        let g = func(&m, &p, "swap");
        assert!(g.code.iter().any(|o| matches!(
            o,
            Op::Bin {
                prim: Prim::Shl,
                ..
            }
        )));
        assert!(g.code.iter().any(|o| matches!(o, Op::EqI { .. })));
        // `let r = call count(10); ret r` is a tail call.
        let main = func(&m, &p, "main");
        assert!(matches!(main.code[..], [Op::TailCall { n: 1, .. }]));
    }

    /// Variables keep their index as register; constants come after them,
    /// one register per distinct constant.
    #[test]
    fn register_allocation() {
        let (m, p) = compiled(LOOP);
        let src = m.func("count").unwrap();
        let f = func(&m, &p, "count");
        let nvars = src.var_names.len() as u32;
        assert_eq!(f.params, vec![src.params[0].var.0]);
        // The constants 0 and 1, each once.
        let consts: Vec<&ConstVal> = f.consts.iter().map(|(_, c)| c).collect();
        assert_eq!(consts, vec![&ConstVal::Int(0), &ConstVal::Int(1)]);
        assert!(f.consts.iter().all(|(r, _)| *r >= nvars && *r < f.nregs));
        // `jump loop(0, 0)` moves the same constant register twice.
        let zero = f.consts[0].0;
        assert!(matches!(f.code[0], Op::Mov { src, .. } if src == zero));
    }

    /// Jumps hold instruction indices; the swap of block parameters goes
    /// through scratch registers.
    #[test]
    fn jump_targets_and_parallel_moves() {
        let (m, p) = compiled(LOOP);
        let f = func(&m, &p, "count");
        // entry: mov, mov, jump -> loop at 3.
        assert!(matches!(f.code[2], Op::Jump { target: 3 }), "{:?}", f.code);
        let Op::Switch {
            arms,
            narms,
            default,
            ..
        } = f.code[4]
        else {
            panic!("{:?}", f.code)
        };
        assert_eq!(narms, 1);
        let body = f.arms[arms as usize].1 as usize;
        assert!(matches!(f.code[body], Op::AddI { .. }));
        assert!(matches!(f.code[default as usize], Op::Ret { .. }));
        // The back edge goes to the loop header.
        assert!(f.code.iter().any(|o| matches!(o, Op::Jump { target: 3 })));

        let src = m.func("swap").unwrap();
        let g = func(&m, &p, "swap");
        let nvars = src.var_names.len() as u32;
        let back = g
            .code
            .iter()
            .rposition(|o| matches!(o, Op::Jump { .. }))
            .unwrap();
        // loop(y, x, j1): j <- j1 directly, and the swap of x and y through
        // one scratch register.
        let moves: Vec<(Reg, Reg)> = g.code[back - 4..back]
            .iter()
            .map(|o| match o {
                Op::Mov { dst, src } => (*dst, *src),
                o => panic!("{o:?}"),
            })
            .collect();
        assert!(matches!(g.code[back - 5], Op::SubI { .. }), "{:?}", g.code);
        assert_eq!(moves.iter().filter(|(d, _)| *d >= nvars).count(), 1);
        assert_eq!(moves.iter().filter(|(_, s)| *s >= nvars).count(), 1);
        let Terminator::Jump(to, args) = &src.blocks[2].term else {
            panic!("{:?}", src.blocks[2].term)
        };
        let params = &src.blocks[to.0 as usize].params;
        let after = simulate(g.nregs, &g.code[back - 4..back]);
        for (p, a) in params.iter().zip(args) {
            let a = a.var().unwrap();
            assert_eq!(after[p.0 as usize], a.0 as usize, "{:?}", g.code);
        }
    }

    /// Runs the moves in `code` on registers that start out holding their
    /// own index.
    fn simulate(nregs: u32, code: &[Op]) -> Vec<usize> {
        let mut r: Vec<usize> = (0..nregs as usize).collect();
        for op in code {
            if let Op::Mov { dst, src } = op {
                r[*dst as usize] = r[*src as usize];
            }
        }
        r
    }

    /// Parallel moves with two cycles, a chain and a fan-out happen at
    /// once, with one scratch register.
    #[test]
    fn parallel_moves_break_cycles() {
        let mut st = FnState::default();
        st.out.nregs = 10;
        // (0 1) and (2 3 4) are cycles; 5 <- 0 reads a cycle member; 6 <- 7
        // and 7 <- 8 make a chain.
        let moves = [
            (0, 1),
            (1, 0),
            (2, 3),
            (3, 4),
            (4, 2),
            (5, 0),
            (6, 7),
            (7, 8),
        ];
        emit_moves(&mut st, &moves);
        assert_eq!(st.temps.len(), 1);
        // Each move once, plus one save per cycle.
        assert_eq!(st.out.code.len(), moves.len() + 2);
        let after = simulate(st.out.nregs, &st.out.code);
        for (d, s) in moves {
            assert_eq!(after[d as usize], s as usize, "{:?}", st.out.code);
        }
    }

    /// Only a variable that a path may read before defining it is reset by
    /// a tail call (BUG-0147); the parameters never are.
    #[test]
    fn maybe_undefined_variables() {
        let (m, p) = compiled(
            "fn f(n: i64, acc: i64) -> i64 {\nentry:\n  let c = prim eq(n, 0)\n  switch c { 1 => skip, default => def }\ndef:\n  let x = prim mul(n, 10)\n  jump j\nskip:\n  jump j\nj:\n  let r = prim add(acc, x)\n  ret r\n}\nfn main() -> i64 {\nentry:\n  let a = call f(1, 0)\n  ret a\n}\n",
        );
        let f = &m.funcs[m.func_index()["f"]];
        let x = f.var_names.iter().position(|v| v == "x").unwrap() as Reg;
        assert_eq!(func(&m, &p, "f").reset, vec![x]);
        assert!(func(&m, &p, "main").reset.is_empty());
    }

    /// A block parameter is defined on a `jump` to the block, not on the
    /// edge from a `switch`'s default (BUG-0147); a tail call of the
    /// function itself becomes moves, the reset and a jump to the entry.
    #[test]
    fn switch_default_parameters_and_self_tail_calls() {
        let (m, p) = compiled(
            "fn f(n: i64, acc: i64) -> i64 {\nentry:\n  let c = prim eq(n, 0)\n  switch c { 1 => s, default => a }\na:\n  let x0 = prim mul(n, 10)\n  jump j(x0)\ns:\n  switch c { 0 => a, default => j }\nj(x: i64):\n  let r = prim add(acc, x)\n  let z = prim eq(n, 0)\n  switch z { 1 => out, default => again }\nout:\n  ret r\nagain:\n  let n1 = prim sub(n, 1)\n  tailcall f(n1, r)\n}\nfn main() -> i64 {\nentry:\n  let a = call f(1, 0)\n  ret a\n}\n",
        );
        // `compiled` does not verify. The verifier rejects this shape now
        // (BUG-0147); the reset stays as defence in depth.
        let errs = crate::verify::render_errors(&crate::verify::verify_module(&m));
        assert!(
            errs.contains("`x`, which is not defined on every path into block `j`"),
            "{errs}"
        );
        let src = &m.funcs[m.func_index()["f"]];
        let x = src.var_names.iter().position(|v| v == "x").unwrap() as Reg;
        let f = func(&m, &p, "f");
        assert_eq!(f.reset, vec![x]);
        assert!(!f.code.iter().any(|o| matches!(o, Op::TailCall { .. })));
        let back = f
            .code
            .iter()
            .rposition(|o| matches!(o, Op::Jump { target: 0 }))
            .expect("a jump to the entry");
        assert!(
            matches!(f.code[back - 1], Op::Mov { dst, .. } if dst == x),
            "{:?}",
            f.code
        );
        // `main` calls another function: a real tail call.
        let main = func(&m, &p, "main");
        assert!(matches!(main.code[..], [Op::TailCall { n: 2, .. }]));
    }

    /// Names resolve to indices; an unknown function is an error.
    #[test]
    fn names_resolve() {
        let (m, p) = compiled(
            r#"
type L { Nil = 0 {}, Cons = 1 { h: i64, t: ptr } }
extern fn cirka_write_i64(i64) -> void

fn main() -> i64 {
entry:
  let n = alloc L.Nil()
  let c = alloc L.Cons(7, n)
  let h = proj c L.Cons.h
  let _ = extern cirka_write_i64(h)
  drop c
  ret 0
}
"#,
        );
        let f = func(&m, &p, "main");
        assert!(matches!(f.code[0], Op::Mov { .. }));
        assert!(
            f.consts
                .iter()
                .any(|(_, c)| matches!(c, ConstVal::Fieldless(_)))
        );
        assert_eq!(p.ctors.len(), 1);
        assert_eq!(p.ctors[0].tag, 1);
        assert_eq!(p.ctors[0].size, 24);
        assert!(f.code.iter().any(|o| matches!(
            o,
            Op::Extern {
                dst: NONE,
                ext: 0,
                n: 1,
                ..
            }
        )));

        let mut bad = crate::parse(
            FileId(0),
            "fn nope() -> i64 {\nentry:\n  ret 0\n}\nfn main() -> i64 {\nentry:\n  let r = call nope()\n  let s = prim add(r, 1)\n  ret s\n}\n",
        )
        .expect("parse");
        bad.funcs[0].name = "renamed".into();
        assert!(compile(&bad).unwrap_err().contains("nope"));
    }
}
