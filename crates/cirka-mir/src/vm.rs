//! The MIR bytecode VM (06-ir.md §2.6, FEAT-1035).
//!
//! [`run`] compiles the module to bytecode (`crate::bytecode`) and runs it
//! on the reference interpreter's machine: the same heap and object
//! representation, reference counting, eval/apply, thunk update,
//! exceptions, cleanup sets and runtime functions, so that the output and
//! the allocation and free counts are those of the interpreter (and of
//! native code). Only the execution of function bodies differs: a flat
//! instruction list per function, operands in registers of one frame
//! stack, names resolved to indices, numbers unboxed, constants in place,
//! and direct jumps. Freed heap slots are used again, so a use after free
//! is not always detected here; the interpreter (`interp::run`) is the
//! checking mode. Nothing here is `unsafe`.
//!
//! This module is a child of `interp` so that it shares the machine's
//! private parts; `cirka_mir::vm` names it.

use super::{Exit, Interp, KEEP_FIELDS, Obj, Payload, R, Rets, RunResult, Step, Val, fault};
use crate::bytecode::{self, ArmKey, ConstVal, NONE, Num, Op, Program, Reg};
use crate::ir::*;
use std::rc::Rc;

/// A program compiled and linked to a machine: the bytecode and, per
/// function, its constant registers and their values (what a new frame
/// gets, with the parameters and `Func::reset`).
pub struct Image {
    prog: Program,
    consts: Vec<Vec<(usize, Val)>>,
}

/// Links the constants of `prog` to values: static strings, constructors
/// without fields and the objects of globals, made once.
fn link(it: &mut Interp<'_>, prog: Program) -> Result<Image, String> {
    let strings: Vec<u32> = prog.strings.iter().map(|s| it.string(s)).collect();
    let mut globals: Vec<Option<u32>> = vec![None; prog.globals.len()];
    let mut consts = Vec::with_capacity(prog.funcs.len());
    for f in &prog.funcs {
        let mut init = vec![Val::I(0); f.nregs as usize];
        for (r, c) in &f.consts {
            init[*r as usize] = match c {
                ConstVal::Int(i) => Val::I(*i),
                ConstVal::Float(x) => Val::F(*x),
                ConstVal::Str(k) => Val::P(strings[*k as usize]),
                ConstVal::Fieldless(c) => Val::P(it.fieldless(*c)),
                ConstVal::Global(g) => {
                    let p = match globals[*g as usize] {
                        Some(p) => p,
                        None => {
                            let name = &prog.globals[*g as usize];
                            let p = it.global(name).map_err(|e| match e {
                                Exit::Fault(f) => format!("memory fault: {}", f.0),
                                _ => format!("global {name} could not be made"),
                            })?;
                            globals[*g as usize] = Some(p);
                            p
                        }
                    };
                    Val::P(p)
                }
            };
        }
        consts.push(
            f.consts
                .iter()
                .map(|(r, _)| (*r as usize, init[*r as usize]))
                .collect(),
        );
    }
    Ok(Image { prog, consts })
}

/// Compiles and runs `main` on the VM, on a thread with a large stack (as
/// [`super::run`]). The module must be verified (see [`super::execute`]).
pub fn run(m: &Module, stdin: &[u8], fuel: u64) -> Result<RunResult, String> {
    run_with_args::<&str>(m, &[], stdin, fuel)
}

/// Like [`run`], with program arguments.
pub fn run_with_args<A: AsRef<[u8]> + Sync>(
    m: &Module,
    args: &[A],
    stdin: &[u8],
    fuel: u64,
) -> Result<RunResult, String> {
    super::execute(
        m,
        super::RunMode::Fast,
        args,
        super::Io::Captured(stdin),
        fuel,
    )
}

/// Like [`run`], with the C libraries `libraries` that the program does
/// not name (see [`super::run_linked`]).
pub fn run_linked(
    m: &Module,
    libraries: &[std::path::PathBuf],
    stdin: &[u8],
    fuel: u64,
) -> Result<RunResult, String> {
    super::execute_linked::<&str>(
        m,
        super::RunMode::Fast,
        &[],
        super::Io::Captured(stdin),
        fuel,
        libraries,
    )
}

/// Makes the machine `it` run the bytecode `prog`: every call of a
/// function then runs its bytecode, and freed heap slots are used again.
pub(super) fn attach(it: &mut Interp<'_>, prog: Program) -> Result<(), String> {
    it.recycle = true;
    let img = link(it, prog)?;
    it.vm = Some(Rc::new(img));
    Ok(())
}

/// How an instruction ends when it does not go on to the next one.
enum Flow {
    /// The function returns.
    Ret(Rets),
    /// A tail call of `.0`: the arguments are in `vm_tmp`.
    Tail(usize),
}

impl Interp<'_> {
    /// Register `r` of the frame at `base`, the top frame (`vm_top` is its
    /// end; above it lie old frames, so a register number past the frame,
    /// a compiler bug, is caught in debug builds only).
    #[inline(always)]
    fn reg(&self, base: usize, r: Reg) -> Val {
        debug_assert!(
            base + (r as usize) < self.vm_top,
            "register {r} past the frame"
        );
        self.regs[base + r as usize]
    }

    #[inline(always)]
    fn set_reg(&mut self, base: usize, r: Reg, v: Val) {
        debug_assert!(
            base + (r as usize) < self.vm_top,
            "register {r} past the frame"
        );
        self.regs[base + r as usize] = v;
    }

    /// Stores the result `r` of an instruction in `dst`.
    #[inline(always)]
    fn put(&mut self, base: usize, dst: Reg, r: R<Val>) -> R<()> {
        r.map(|v| self.set_reg(base, dst, v))
    }

    /// The values of the operand list `args..args+n` of `f`.
    fn vals(&self, f: &bytecode::Func, base: usize, args: u32, n: u32) -> Vec<Val> {
        f.pool[args as usize..(args + n) as usize]
            .iter()
            .map(|&r| self.reg(base, r))
            .collect()
    }

    /// One unit of fuel: taken by every function entry (a direct call, a
    /// tail call, and every call the machine makes: closures, thunks, the
    /// hook), jump, switch and `apply`. The VM does not count every
    /// instruction, but a loop that never ends passes one of these.
    #[inline(always)]
    fn tick(&mut self) -> R<()> {
        if self.fuel == 0 {
            return Err(Exit::Panic("interpreter fuel exhausted".into()));
        }
        self.fuel -= 1;
        self.stats.steps += 1;
        Ok(())
    }

    /// Runs function `fi` of the image with `args` (every call the machine
    /// makes when the VM runs: `main`, closures, thunks, the hook).
    pub(super) fn vm_enter(&mut self, img: &Image, fi: usize, args: Vec<Val>) -> R<Rets> {
        self.tick()?;
        let base = self.vm_push(img, fi);
        for (p, a) in img.prog.funcs[fi].params.iter().zip(args) {
            self.regs[base + *p as usize] = a;
        }
        let r = self.exec(img, fi, base);
        self.vm_top = base;
        r
    }

    /// Puts a frame of function `fi` on top of the register file (at
    /// `vm_top`) and returns its base; the caller writes the parameters
    /// and pops the frame by setting `vm_top` back to the base.
    ///
    /// Only the constant registers and the variables that some path may
    /// read before defining them (`Func::reset`, set to 0 as the
    /// interpreter's new frame has them) are written, not the whole frame:
    /// the other registers hold what older frames left there, and no path
    /// reads them before writing them. That is what `maybe_undefined`
    /// computes for the variables; the scratch registers of parallel moves
    /// and the register of unused results are written before they are read,
    /// and the cleanup sets of exceptions name only variables that hold
    /// references, which the verifier requires on every path into a join
    /// (FEAT-1035: copying the whole initial frame was a `memcpy` per call).
    #[inline]
    fn vm_push(&mut self, img: &Image, fi: usize) -> usize {
        let base = self.vm_top;
        let f = &img.prog.funcs[fi];
        let top = base + f.nregs as usize;
        if self.regs.len() < top {
            self.regs.resize(top, Val::I(0));
        }
        for &(r, v) in &img.consts[fi] {
            self.regs[base + r] = v;
        }
        for &r in &f.reset {
            self.regs[base + r as usize] = Val::I(0);
        }
        self.vm_top = top;
        base
    }

    /// A direct call of `g` with the operand list `args..args+n` of `f`
    /// (frame at `base`): the callee's frame goes on top.
    fn vm_call(
        &mut self,
        img: &Image,
        f: &bytecode::Func,
        base: usize,
        g: u32,
        args: u32,
        n: u32,
    ) -> R<Rets> {
        self.tick()?;
        self.check_stack()?;
        let callee = &img.prog.funcs[g as usize];
        let nb = self.vm_push(img, g as usize);
        let pool = &f.pool[args as usize..(args + n) as usize];
        for (&p, &r) in callee.params.iter().zip(pool) {
            let v = self.regs[base + r as usize];
            self.regs[nb + p as usize] = v;
        }
        let r = self.exec(img, g as usize, nb);
        self.vm_top = nb;
        r
    }

    /// Replaces the frame of function `from` at `base` with one of `g`
    /// whose parameters are the values in `vm_tmp` (a tail call).
    ///
    /// The frame is reused, not copied from `g`'s initial frame (a tail
    /// call of a large function copied its whole initial frame on every
    /// iteration, FEAT-1035): its size changes to `g`'s, the constant
    /// registers of `g` are written unless `g` is `from` (nothing else
    /// writes a constant register), and the variables that some path of
    /// `g` may read before defining them (`Func::reset`, BUG-0147) are set
    /// to 0, as in a new frame. The other registers keep what the previous
    /// call left; by that analysis no path reads them before writing them.
    /// The cleanup sets of exceptions name only variables that hold
    /// references, which the verifier requires on every path into a join.
    fn vm_reframe(&mut self, img: &Image, from: usize, g: usize, base: usize) {
        let tmp = std::mem::take(&mut self.vm_tmp);
        let gf = &img.prog.funcs[g];
        if g != from {
            let top = base + gf.nregs as usize;
            if self.regs.len() < top {
                self.regs.resize(top, Val::I(0));
            }
            self.vm_top = top;
            for &(r, v) in &img.consts[g] {
                self.regs[base + r] = v;
            }
        }
        for &r in &gf.reset {
            self.regs[base + r as usize] = Val::I(0);
        }
        for (p, v) in gf.params.iter().zip(&tmp) {
            self.regs[base + *p as usize] = *v;
        }
        self.vm_tmp = tmp;
    }

    /// Copies the operand list into `vm_tmp`.
    fn load_tmp(&mut self, f: &bytecode::Func, base: usize, args: u32, n: u32) {
        let mut tmp = std::mem::take(&mut self.vm_tmp);
        tmp.clear();
        tmp.extend(
            f.pool[args as usize..(args + n) as usize]
                .iter()
                .map(|&r| self.regs[base + r as usize]),
        );
        self.vm_tmp = tmp;
    }

    /// When `e` is an exception leaving function `fi` at instruction `pc`,
    /// drops what the frame holds there (as the interpreter does).
    fn vm_unwind(&mut self, img: &Image, fi: usize, base: usize, pc: usize, e: Exit) -> Exit {
        if let Exit::Raise(_) = e {
            let (bi, ii) = img.prog.funcs[fi].locs[pc];
            let n = self.m.funcs[fi].var_names.len();
            let frame = self.regs[base..base + n].to_vec();
            if let Err(e2) = self.clean_up(fi, &frame, bi as usize, ii as usize) {
                return e2;
            }
        }
        e
    }

    /// The bytecode interpreter loop for the frame at `base`.
    fn exec(&mut self, img: &Image, mut fi: usize, base: usize) -> R<Rets> {
        let mut f = &img.prog.funcs[fi];
        let mut pc = 0usize;
        loop {
            let op = f.code[pc];
            pc += 1;
            let r: R<()> = match op {
                Op::Mov { dst, src } => {
                    let v = self.reg(base, src);
                    self.set_reg(base, dst, v);
                    Ok(())
                }
                Op::AddI { dst, a, b } => {
                    let v = self
                        .reg(base, a)
                        .int()
                        .wrapping_add(self.reg(base, b).int());
                    self.set_reg(base, dst, Val::I(v));
                    Ok(())
                }
                Op::SubI { dst, a, b } => {
                    let v = self
                        .reg(base, a)
                        .int()
                        .wrapping_sub(self.reg(base, b).int());
                    self.set_reg(base, dst, Val::I(v));
                    Ok(())
                }
                Op::MulI { dst, a, b } => {
                    let v = self
                        .reg(base, a)
                        .int()
                        .wrapping_mul(self.reg(base, b).int());
                    self.set_reg(base, dst, Val::I(v));
                    Ok(())
                }
                Op::EqI { dst, a, b } => {
                    let v = self.reg(base, a).int() == self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::NeI { dst, a, b } => {
                    let v = self.reg(base, a).int() != self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::LtI { dst, a, b } => {
                    let v = self.reg(base, a).int() < self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::LeI { dst, a, b } => {
                    let v = self.reg(base, a).int() <= self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::GtI { dst, a, b } => {
                    let v = self.reg(base, a).int() > self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::GeI { dst, a, b } => {
                    let v = self.reg(base, a).int() >= self.reg(base, b).int();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::AddF { dst, a, b } => {
                    let v = self.reg(base, a).float() + self.reg(base, b).float();
                    self.set_reg(base, dst, Val::F(v));
                    Ok(())
                }
                Op::SubF { dst, a, b } => {
                    let v = self.reg(base, a).float() - self.reg(base, b).float();
                    self.set_reg(base, dst, Val::F(v));
                    Ok(())
                }
                Op::MulF { dst, a, b } => {
                    let v = self.reg(base, a).float() * self.reg(base, b).float();
                    self.set_reg(base, dst, Val::F(v));
                    Ok(())
                }
                Op::DivF { dst, a, b } => {
                    let v = self.reg(base, a).float() / self.reg(base, b).float();
                    self.set_reg(base, dst, Val::F(v));
                    Ok(())
                }
                Op::LtF { dst, a, b } => {
                    let v = self.reg(base, a).float() < self.reg(base, b).float();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::LeF { dst, a, b } => {
                    let v = self.reg(base, a).float() <= self.reg(base, b).float();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::GtF { dst, a, b } => {
                    let v = self.reg(base, a).float() > self.reg(base, b).float();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::GeF { dst, a, b } => {
                    let v = self.reg(base, a).float() >= self.reg(base, b).float();
                    self.set_reg(base, dst, Val::I(v as i64));
                    Ok(())
                }
                Op::Bin { prim, dst, a, b } => {
                    let (x, y) = (self.reg(base, a), self.reg(base, b));
                    let v = num(bytecode::eval_binary(
                        prim,
                        x.int(),
                        y.int(),
                        x.float(),
                        y.float(),
                    ));
                    self.set_reg(base, dst, v);
                    Ok(())
                }
                Op::Un { prim, dst, a } => {
                    let x = self.reg(base, a);
                    let v = num(bytecode::eval_unary(prim, x.int(), x.float()));
                    self.set_reg(base, dst, v);
                    Ok(())
                }
                Op::Prim { prim, dst, args, n } => {
                    let mut buf = [Val::I(0); 3];
                    for k in 0..n as usize {
                        buf[k] = self.reg(base, f.pool[args as usize + k]);
                    }
                    let r = match self.vm_fast_prim(prim, &buf) {
                        Some(r) => r,
                        None => self.prim(prim, &buf[..n as usize]),
                    };
                    self.put(base, dst, r)
                }
                Op::Alloc { dst, ctor, args, n } => {
                    let c = img.prog.ctors[ctor as usize];
                    let p = self.vm_alloc(
                        f,
                        base,
                        args,
                        n,
                        kind::CON,
                        c.tag,
                        Payload::Con,
                        c.size as usize,
                    );
                    self.set_reg(base, dst, Val::P(p));
                    Ok(())
                }
                Op::AllocReuse {
                    dst,
                    tok,
                    ctor,
                    args,
                    n,
                } => {
                    let r = self.vm_alloc_reuse(img, f, base, ctor, self.reg(base, tok), args, n);
                    self.put(base, dst, r)
                }
                Op::Proj {
                    dst,
                    obj,
                    ctor,
                    field,
                } => {
                    let r = self.vm_proj(img, self.reg(base, obj), ctor, field);
                    self.put(base, dst, r)
                }
                Op::Set { obj, field, val } => {
                    let v = self.reg(base, val);
                    self.vm_set(self.reg(base, obj), field, v)
                }
                Op::Dup { r } => self.dup(self.reg(base, r)),
                Op::Drop { r } => self.drop_val(self.reg(base, r)),
                Op::FreeToken { r } => self.vm_free_token(self.reg(base, r)),
                Op::DropReuse { dst, src } => {
                    let r = self.vm_drop_reuse(self.reg(base, src));
                    self.put(base, dst, r)
                }
                Op::Force { dst, src } => {
                    let r = self.force(self.reg(base, src));
                    self.put(base, dst, r)
                }
                Op::Call { dst, func, args, n } => {
                    match self.vm_call(img, f, base, func, args, n) {
                        Ok(Rets::One(v)) => {
                            self.set_reg(base, dst, v);
                            Ok(())
                        }
                        Ok(Rets::Many(_)) => {
                            fault("a call of a function with multiple results needs `let (..)`")
                        }
                        Err(e) => Err(e),
                    }
                }
                Op::CallMulti {
                    dsts,
                    nd,
                    func,
                    args,
                    n,
                } => match self.vm_call(img, f, base, func, args, n) {
                    Ok(Rets::Many(vs)) if vs.len() == nd as usize => {
                        for (k, v) in vs.into_iter().enumerate() {
                            self.set_reg(base, f.pool[dsts as usize + k], v);
                        }
                        Ok(())
                    }
                    Ok(_) => fault(format!(
                        "`{}` returned the wrong number of values",
                        self.m.funcs[func as usize].name
                    )),
                    Err(e) => Err(e),
                },
                Op::Apply { dst, clo, args, n } => {
                    let c = self.reg(base, clo);
                    let vals = self.vals(f, base, args, n);
                    let r = self.tick().and_then(|()| self.apply(c, vals));
                    self.put(base, dst, r)
                }
                Op::Catch {
                    st,
                    v,
                    clo,
                    args,
                    n,
                } => {
                    let c = self.reg(base, clo);
                    let vals = self.vals(f, base, args, n);
                    let r = match self.apply(c, vals) {
                        Ok(x) => Ok((0, x)),
                        Err(Exit::Raise(e)) => Ok((1, e)),
                        Err(e) => Err(e),
                    };
                    r.map(|(s, x)| {
                        self.set_reg(base, st, Val::I(s));
                        self.set_reg(base, v, x);
                    })
                }
                Op::MkClosure { dst, func, args, n } => {
                    let arity = self.m.funcs[func as usize].params.len() - n as usize;
                    let size = 16 + 8 * n as usize;
                    let p = self.vm_alloc(
                        f,
                        base,
                        args,
                        n,
                        kind::FUN,
                        arity as u32,
                        Payload::Code(func as usize),
                        size,
                    );
                    self.set_reg(base, dst, Val::P(p));
                    Ok(())
                }
                Op::MkThunk { dst, func, args, n } => {
                    // As the interpreter: with exceptions, a thunk without
                    // captures has room for the one it may keep.
                    let min = if self.unwinding { 24 } else { 16 };
                    let size = (16 + 8 * n as usize).max(min);
                    let p = self.vm_alloc(
                        f,
                        base,
                        args,
                        n,
                        kind::THUNK,
                        0,
                        Payload::Code(func as usize),
                        size,
                    );
                    self.set_reg(base, dst, Val::P(p));
                    Ok(())
                }
                Op::Extern { dst, ext, args, n } => {
                    let m = self.m;
                    let d = &m.externs[ext as usize];
                    self.load_tmp(f, base, args, n);
                    let tmp = std::mem::take(&mut self.vm_tmp);
                    let r = self.call_extern(d, &tmp);
                    self.vm_tmp = tmp;
                    match r {
                        Ok(v) => {
                            if dst != NONE {
                                self.set_reg(base, dst, v);
                            }
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                Op::Jump { target } => {
                    self.tick()?;
                    pc = target as usize;
                    continue;
                }
                Op::Switch {
                    scrut,
                    arms,
                    narms,
                    default,
                } => {
                    self.tick()?;
                    let next = self.vm_switch(f, self.reg(base, scrut), arms, narms, default)?;
                    pc = next as usize;
                    continue;
                }
                Op::Ret { src } => return Ok(Rets::One(self.reg(base, src))),
                Op::RetMulti { args, n } => {
                    return Ok(Rets::Many(self.vals(f, base, args, n)));
                }
                Op::TailCall { func, args, n } => {
                    self.tick()?;
                    self.load_tmp(f, base, args, n);
                    self.vm_reframe(img, fi, func as usize, base);
                    fi = func as usize;
                    f = &img.prog.funcs[fi];
                    pc = 0;
                    continue;
                }
                Op::TailApply { clo, args, n } => {
                    self.tick()?;
                    let c = self.reg(base, clo);
                    let vals = self.vals(f, base, args, n);
                    match self.vm_tail_apply(c, vals)? {
                        Flow::Ret(r) => return Ok(r),
                        Flow::Tail(g) => {
                            self.vm_reframe(img, fi, g, base);
                            fi = g;
                            f = &img.prog.funcs[fi];
                            pc = 0;
                            continue;
                        }
                    }
                }
                Op::Panic { msg } => {
                    return Err(self.error(&img.prog.msgs[msg as usize], false));
                }
                Op::Raise { src } => return Err(self.vm_raise(self.reg(base, src))),
                Op::Unreachable => return fault("reached `unreachable`"),
            };
            if let Err(e) = r {
                return Err(self.vm_unwind(img, fi, base, pc - 1, e));
            }
        }
    }

    /// A new object (the interpreter's `alloc`, with the same counts)
    /// whose fields are the operand list `args..args+n` of `f`. A freed
    /// slot is used again with the buffer its last object had for its
    /// fields, so that an allocation in a steady state calls no allocator.
    fn vm_alloc(
        &mut self,
        f: &bytecode::Func,
        base: usize,
        args: u32,
        n: u32,
        kind: u8,
        tag: u32,
        payload: Payload,
        size: usize,
    ) -> u32 {
        self.stats.allocs += 1;
        self.live += 1;
        self.stats.max_live = self.stats.max_live.max(self.live);
        let pool = &f.pool[args as usize..(args + n) as usize];
        let regs = &self.regs;
        if let Some(p) = self.free_slots.pop() {
            let o = &mut self.heap[p as usize];
            o.rc = 1;
            o.kind = kind;
            o.tag = tag;
            // A buffer left by a large object (an array freed by `free_raw`)
            // is given back rather than kept by a small one.
            if o.fields.capacity() > KEEP_FIELDS.max(n as usize) {
                o.fields = Vec::new();
            } else {
                o.fields.clear();
            }
            o.fields
                .extend(pool.iter().map(|&r| regs[base + r as usize]));
            o.payload = payload;
            o.freed = false;
            o.size = size;
            return p;
        }
        let fields = pool.iter().map(|&r| regs[base + r as usize]).collect();
        self.heap.push(Obj {
            rc: 1,
            kind,
            tag,
            fields,
            payload,
            freed: false,
            size,
        });
        self.heap.len() as u32 - 1
    }

    /// `alloc .. reuse tok` (the interpreter's rule: the token's memory
    /// when there is one, else a new object), with the fields from the
    /// operand list `args..args+n` of `f`.
    fn vm_alloc_reuse(
        &mut self,
        img: &Image,
        f: &bytecode::Func,
        base: usize,
        ctor: u32,
        tok: Val,
        args: u32,
        n: u32,
    ) -> R<Val> {
        let c = img.prog.ctors[ctor as usize];
        if let Val::P(t) = tok {
            if self.heap[t as usize].freed {
                return fault(format!("use after free of object #{t}"));
            }
            let pool = &f.pool[args as usize..(args + n) as usize];
            let regs = &self.regs;
            let o = &mut self.heap[t as usize];
            if o.size != c.size as usize {
                return fault("reuse token size mismatch");
            }
            o.rc = 1;
            o.kind = kind::CON;
            o.tag = c.tag;
            o.fields.clear();
            o.fields
                .extend(pool.iter().map(|&r| regs[base + r as usize]));
            o.payload = Payload::Con;
            self.stats.reuses += 1;
            return Ok(Val::P(t));
        }
        Ok(Val::P(self.vm_alloc(
            f,
            base,
            args,
            n,
            kind::CON,
            c.tag,
            Payload::Con,
            c.size as usize,
        )))
    }

    /// The common primitives on arrays, byte strings and integers without
    /// the general path (`prim`): their result when every check passes,
    /// before anything changes; otherwise `None`, and `prim` does the
    /// primitive and reports its failure as always (FEAT-1035).
    fn vm_fast_prim(&mut self, p: Prim, a: &[Val; 3]) -> Option<R<Val>> {
        use Prim::*;
        let ptr = match a[0] {
            Val::P(x) => x as usize,
            _ => usize::MAX,
        };
        match p {
            Div | DivNz if a[1].int() != 0 => Some(Ok(Val::I(a[0].int().wrapping_div(a[1].int())))),
            Rem | RemNz if a[1].int() != 0 => Some(Ok(Val::I(a[0].int().wrapping_rem(a[1].int())))),
            PtrEq => Some(Ok(Val::I((a[0] == a[1]) as i64))),
            IsUnique => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                Some(Ok(Val::I((o.rc == 1) as i64)))
            }
            BytesGetI64 | BytesGetI64Unchecked | BytesGetF64 | BytesGetF64Unchecked => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                let Payload::Bytes(bs) = &o.payload else {
                    return None;
                };
                let k = a[1].int();
                if k < 0 || k as usize >= bs.len() / 8 {
                    return None;
                }
                let at = 8 * k as usize;
                let w = i64::from_le_bytes(<[u8; 8]>::try_from(&bs[at..at + 8]).ok()?);
                Some(Ok(if matches!(p, BytesGetI64 | BytesGetI64Unchecked) {
                    Val::I(w)
                } else {
                    Val::F(f64::from_bits(w as u64))
                }))
            }
            BytesSetI64
            | BytesSetF64
            | BytesSetI64Shared
            | BytesSetF64Shared
            | BytesSetI64Unchecked
            | BytesSetF64Unchecked
            | BytesSetI64SharedUnchecked
            | BytesSetF64SharedUnchecked => {
                let shared_ok = matches!(
                    p,
                    BytesSetI64Shared
                        | BytesSetF64Shared
                        | BytesSetI64SharedUnchecked
                        | BytesSetF64SharedUnchecked
                );
                let w = if matches!(
                    p,
                    BytesSetI64
                        | BytesSetI64Shared
                        | BytesSetI64Unchecked
                        | BytesSetI64SharedUnchecked
                ) {
                    a[2].int()
                } else {
                    a[2].float().to_bits() as i64
                };
                let o = self.heap.get_mut(ptr)?;
                if o.freed || (o.rc != 1 && !shared_ok) {
                    return None;
                }
                let k = a[1].int();
                let Payload::Bytes(bs) = &mut o.payload else {
                    return None;
                };
                if k < 0 || k as usize >= bs.len() / 8 {
                    return None;
                }
                let at = 8 * k as usize;
                bs[at..at + 8].copy_from_slice(&w.to_le_bytes());
                Some(Ok(Val::I(0)))
            }
            BytesGet | BytesGetUnchecked => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                let Payload::Bytes(bs) = &o.payload else {
                    return None;
                };
                let k = a[1].int();
                if k < 0 || k as usize >= bs.len() {
                    return None;
                }
                Some(Ok(Val::I(bs[k as usize] as i64)))
            }
            BytesSet | BytesSetUnchecked => {
                let o = self.heap.get_mut(ptr)?;
                if o.freed || o.rc != 1 {
                    return None;
                }
                let k = a[1].int();
                let Payload::Bytes(bs) = &mut o.payload else {
                    return None;
                };
                if k < 0 || k as usize >= bs.len() {
                    return None;
                }
                bs[k as usize] = a[2].int() as u8;
                Some(Ok(Val::I(0)))
            }
            BytesLen => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                let Payload::Bytes(bs) = &o.payload else {
                    return None;
                };
                Some(Ok(Val::I(bs.len() as i64)))
            }
            ArrayLen => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                Some(Ok(Val::I(o.fields.len() as i64)))
            }
            ArrayGet | ArrayGetUnchecked => {
                let o = self.heap.get(ptr)?;
                if o.freed {
                    return None;
                }
                let k = a[1].int();
                if k < 0 || k as usize >= o.fields.len() {
                    return None;
                }
                Some(Ok(o.fields[k as usize]))
            }
            ArraySet | ArraySetShared | ArraySetUnchecked | ArraySetSharedUnchecked => {
                let shared_ok = matches!(p, ArraySetShared | ArraySetSharedUnchecked);
                let o = self.heap.get_mut(ptr)?;
                if o.freed || (o.rc != 1 && !shared_ok) {
                    return None;
                }
                let k = a[1].int();
                if k < 0 || k as usize >= o.fields.len() {
                    return None;
                }
                let old = std::mem::replace(&mut o.fields[k as usize], a[2]);
                Some(self.drop_val(old).map(|()| Val::I(0)))
            }
            _ => None,
        }
    }

    fn vm_proj(&self, img: &Image, obj: Val, ctor: u32, field: u32) -> R<Val> {
        let Val::P(p) = obj else {
            return fault("proj on a non-pointer");
        };
        let c = img.prog.ctors[ctor as usize];
        let o = self.obj(p)?;
        if o.kind != kind::CON || o.tag != c.tag {
            return fault(format!(
                "proj {} on an object with tag {}",
                self.m.ctor_name(c.ctor),
                o.tag
            ));
        }
        match o.fields.get(field as usize) {
            Some(v) => Ok(*v),
            None => fault("proj of a missing field"),
        }
    }

    fn vm_set(&mut self, obj: Val, field: u32, v: Val) -> R<()> {
        let Val::P(p) = obj else {
            return fault("set on a non-pointer");
        };
        let o = self.obj_mut(p)?;
        if o.rc != 1 {
            return fault(format!("set on a shared object (rc={})", o.rc));
        }
        match o.fields.get_mut(field as usize) {
            Some(x) => {
                *x = v;
                Ok(())
            }
            None => fault("set of a missing field"),
        }
    }

    fn vm_drop_reuse(&mut self, v: Val) -> R<Val> {
        let Val::P(p) = v else {
            return Ok(Val::Null);
        };
        if self.obj(p)?.rc == 1 {
            let mut fields = std::mem::take(&mut self.heap[p as usize].fields);
            for &fv in &fields {
                self.drop_val(fv)?;
            }
            // The token keeps the buffer (empty) for `alloc .. reuse`.
            fields.clear();
            self.heap[p as usize].fields = fields;
            self.rc_ops += 1;
            Ok(Val::P(p))
        } else {
            self.drop_val(Val::P(p))?;
            Ok(Val::Null)
        }
    }

    /// The target of a switch on `v` (as the interpreter: by tag for an
    /// object, by value otherwise).
    fn vm_switch(&self, f: &bytecode::Func, v: Val, arms: u32, narms: u32, default: u32) -> R<u32> {
        let arms = &f.arms[arms as usize..(arms + narms) as usize];
        let found = match v {
            Val::P(p) => {
                let o = self.obj(p)?;
                if o.kind != kind::CON {
                    return fault(format!(
                        "switch on a non-constructor object (kind {})",
                        o.kind
                    ));
                }
                let tag = o.tag;
                arms.iter().find(|(k, _)| *k == ArmKey::Tag(tag))
            }
            v => {
                let i = v.int();
                arms.iter().find(|(k, _)| *k == ArmKey::Int(i))
            }
        };
        match found {
            Some((_, t)) => Ok(*t),
            None if default != NONE => Ok(default),
            None => Err(Exit::Panic("no matching switch arm".into())),
        }
    }

    /// `let r = apply c(args); ret r` (the interpreter's tail apply): the
    /// closure's code becomes a tail call unless a borrowed capture keeps
    /// the closure alive across the call.
    fn vm_tail_apply(&mut self, c: Val, vals: Vec<Val>) -> R<Flow> {
        match self.apply_step(c, vals)? {
            Step::Value(v) => Ok(Flow::Ret(Rets::One(v))),
            Step::Call(gi, all, None) => {
                self.vm_tmp = all;
                Ok(Flow::Tail(gi))
            }
            Step::Call(gi, all, Some(p)) => {
                let r = self.call(gi, all);
                let r = self.drop_on_raise(r, &[Val::P(p)])?;
                self.drop_val(Val::P(p))?;
                Ok(Flow::Ret(Rets::One(r)))
            }
        }
    }

    /// `raise x` (the interpreter's rule for programs that unwind and for
    /// those that do not).
    fn vm_raise(&mut self, v: Val) -> Exit {
        if self.unwinding {
            return Exit::Raise(v);
        }
        match self.raise_message(v) {
            Ok(msg) => Exit::Panic(msg),
            Err(e) => e,
        }
    }

    /// The message with which a program that does not unwind ends at
    /// `raise v`, once `v` is consumed; `Exit::Abort` when the hook
    /// reports it instead.
    fn raise_message(&mut self, v: Val) -> R<String> {
        if self.m.uncaught_hook.is_some() && !self.in_hook && !self.is_message(v)? {
            return Err(Exit::Abort(v));
        }
        let msg = self.exception_message(v)?;
        self.drop_val(v)?;
        Ok(msg)
    }

    /// `drop` of a reuse token: frees its memory, not its fields.
    fn vm_free_token(&mut self, v: Val) -> R<()> {
        if let Val::P(p) = v {
            self.obj(p)?;
            self.free_raw(p);
        }
        Ok(())
    }
}

/// A pure primitive's result as a value.
#[inline(always)]
fn num(n: Num) -> Val {
    match n {
        Num::I(i) => Val::I(i),
        Num::F(x) => Val::F(x),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirka_diagnostics::FileId;

    const CHURN: &str = r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn churn(n: i64) -> i64 {
entry:
  jump loop(0, 0)
loop(i: i64, s: i64):
  let c = prim lt(i, n)
  switch c { 1 => body, default => done }
body:
  let b = alloc Int.I(i)
  let v = proj b Int.I.v
  drop b
  let s1 = prim add(s, v)
  let i1 = prim add(i, 1)
  jump loop(i1, s1)
done:
  ret s
}

fn main() -> i64 {
entry:
  let s = call churn(10000)
  let _ = extern cirka_write_i64(s)
  let _ = extern cirka_write_char(10)
  ret 0
}
"#;

    fn module(src: &str) -> Module {
        crate::parse(FileId(0), src).expect("parse")
    }

    /// The VM's output and counts are the interpreter's.
    #[test]
    fn same_as_interpreter() {
        let m = module(CHURN);
        let a = super::super::run(&m, b"", u64::MAX).unwrap();
        let b = run(&m, b"", u64::MAX).unwrap();
        assert_eq!(b.stdout, "49995000\n");
        assert_eq!(a.stdout, b.stdout);
        assert_eq!(a.exit_code, b.exit_code);
        assert_eq!((a.stats.allocs, a.stats.frees), (10000, 10000));
        assert_eq!((b.stats.allocs, b.stats.frees), (10000, 10000));
        assert_eq!(a.stats.max_live, b.stats.max_live);
        assert_eq!(b.leaked, 0);
    }

    /// Freed slots are used again: the heap does not grow with the number
    /// of allocations.
    #[test]
    fn slots_are_recycled() {
        let m = module(CHURN);
        let mut it = Interp::new(&m);
        it.recycle = true;
        let img = link(&mut it, bytecode::compile(&m).unwrap()).unwrap();
        it.vm = Some(Rc::new(img));
        let main = m.func_index()["main"];
        assert!(it.call(main, vec![]).is_ok());
        assert_eq!(it.stats.allocs, 10000);
        assert!(it.heap.len() < 16, "{} heap slots", it.heap.len());
        assert_eq!(it.vm_top, 0);
    }

    /// Runs `src` on the interpreter and on the VM: the same output, exit
    /// code, counts and leaks, or the same error. Returns the VM's run.
    fn same_run(src: &str) -> Result<RunResult, String> {
        let m = module(src);
        // Both modes agree only on verified MIR (`execute`).
        let errs = crate::verify::verify_module(&m);
        assert!(errs.is_empty(), "{}", crate::verify::render_errors(&errs));
        same_run_module(&m)
    }

    /// Like [`same_run`], for MIR that the verifier rejects with an error
    /// containing `why`: a variable that one path into a join does not
    /// define (BUG-0147). The VM's reset of such variables
    /// (`bytecode::maybe_undefined`) stays as defence in depth, so it still
    /// matches the interpreter.
    fn same_run_rejected(src: &str, why: &str) -> Result<RunResult, String> {
        let m = module(src);
        let errs = crate::verify::render_errors(&crate::verify::verify_module(&m));
        assert!(errs.contains(why), "{errs}");
        same_run_module(&m)
    }

    fn same_run_module(m: &Module) -> Result<RunResult, String> {
        let a = super::super::run(m, b"", u64::MAX);
        let b = run(m, b"", u64::MAX);
        match (&a, &b) {
            (Ok(a), Ok(b)) => {
                assert_eq!(a.stdout, b.stdout);
                assert_eq!(a.stderr, b.stderr);
                assert_eq!(a.exit_code, b.exit_code);
                assert_eq!(a.leaked, b.leaked);
                assert_eq!(a.orderly, b.orderly);
                let counts = |r: &RunResult| {
                    (
                        r.stats.allocs,
                        r.stats.frees,
                        r.stats.reuses,
                        r.stats.max_live,
                    )
                };
                assert_eq!(counts(a), counts(b));
            }
            (Err(x), Err(y)) => assert_eq!(x, y),
            _ => panic!("interpreter {a:?}, vm {b:?}"),
        }
        b
    }

    /// Tail calls between functions of different frame sizes and
    /// constants reuse the frame (FEAT-1035): the constants of the callee
    /// are in place, whichever function ran in the frame before.
    #[test]
    fn tail_calls_between_frames() {
        let r = same_run(
            r#"
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn even(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => done, default => more }
done:
  ret acc
more:
  let n1 = prim sub(n, 1)
  let a1 = prim add(acc, 3)
  tailcall odd(n1, a1)
}

fn odd(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => done, default => more }
done:
  let r = prim mul(acc, 1000)
  ret r
more:
  let n1 = prim sub(n, 1)
  let x = prim mul(acc, 7)
  let y = prim rem(x, 1000003)
  let z = prim add(y, 11)
  let w = prim div(z, 1)
  tailcall even(n1, w)
}

fn main() -> i64 {
entry:
  let a = call even(1001, 5)
  let _ = extern cirka_write_i64(a)
  let _ = extern cirka_write_char(10)
  let b = call even(1000, 5)
  let _ = extern cirka_write_i64(b)
  let _ = extern cirka_write_char(10)
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(r.exit_code, 0);
        assert_eq!(r.stdout.lines().count(), 2, "{}", r.stdout);
    }

    /// The primitives the VM does without `prim` give the interpreter's
    /// results, and the interpreter's errors when a check fails.
    #[test]
    fn fast_primitives() {
        let r = same_run(
            r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn main() -> i64 {
entry:
  let s = prim bytes_new(16)
  let _ = prim bytes_set_f64(s, 1, 2.5)
  let x = prim bytes_get_f64(s, 1)
  let y = prim fmul(x, 4.0)
  let i = prim f64_to_i64(y)
  let _ = extern cirka_write_i64(i)
  let _ = extern cirka_write_char(10)
  let _ = prim bytes_set_i64(s, 0, 47)
  let j = prim bytes_get_i64(s, 0)
  let q = prim div(j, 5)
  let k = prim rem(j, 5)
  let _ = extern cirka_write_i64(q)
  let _ = extern cirka_write_i64(k)
  let _ = extern cirka_write_char(10)
  let _ = prim bytes_set(s, 3, 7)
  let b = prim bytes_get(s, 3)
  let l = prim bytes_len(s)
  let _ = extern cirka_write_i64(b)
  let _ = extern cirka_write_i64(l)
  let _ = extern cirka_write_char(10)
  drop s
  let z = alloc Int.I(1)
  let a = prim array_new(3, z)
  let e = alloc Int.I(9)
  let _ = prim array_set(a, 2, e)
  let g = prim array_get(a, 2)
  let v = proj g Int.I.v
  let n = prim array_len(a)
  let u = prim is_unique(a)
  let _ = extern cirka_write_i64(v)
  let _ = extern cirka_write_i64(n)
  let _ = extern cirka_write_i64(u)
  let _ = extern cirka_write_char(10)
  drop a
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(r.stdout, "10\n92\n716\n931\n");
        assert_eq!(r.leaked, 0);
        for bad in [
            "let s = prim bytes_new(16)\n  let x = prim bytes_get_f64(s, 2)\n  drop s",
            "let s = prim bytes_new(16)\n  let _ = prim bytes_set_i64(s, -1, 3)\n  drop s",
            "let s = prim bytes_new(4)\n  let x = prim bytes_get(s, 4)\n  drop s",
            "let s = prim bytes_new(8)\n  dup s\n  let _ = prim bytes_set_f64(s, 0, 1.0)\n  drop s\n  drop s",
            "let x = prim div(7, 0)",
            "let x = prim rem(7, 0)",
            "let s = prim bytes_new(16)\n  let x = prim bytes_get_i64_unchecked(s, 5)\n  drop s",
            "let z = alloc Int.I(1)\n  let a = prim array_new(1, z)\n  dup a\n  let e = alloc Int.I(2)\n  let _ = prim array_set(a, 0, e)\n  drop a\n  drop a",
            "let z = alloc Int.I(1)\n  let l = prim bytes_len(z)\n  drop z",
            "let _ = prim bytes_set(\"abc\", 0, 1)",
        ] {
            let src = format!(
                "type Int {{ I = 0 {{ v: i64 }} }}\nfn main() -> i64 {{\nentry:\n  {bad}\n  ret 0\n}}\n"
            );
            let r = same_run(&src);
            assert!(!matches!(&r, Ok(r) if r.exit_code == 0), "{src}: {r:?}");
        }
    }

    /// The variants of the primitives the VM does in place (unchecked,
    /// shared, static strings, the edges of division) give the
    /// interpreter's results.
    #[test]
    fn fast_primitive_variants() {
        let r = same_run(
            r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn out(x: i64) -> i64 {
entry:
  let _ = extern cirka_write_i64(x)
  let _ = extern cirka_write_char(32)
  ret 0
}

fn main() -> i64 {
entry:
  let big = prim sub(0, 9223372036854775807)
  let min = prim sub(big, 1)
  let a = prim div(min, -1)
  let _ = call out(a)
  let b = prim rem(min, -1)
  let _ = call out(b)
  let c = prim div(-7, 2)
  let _ = call out(c)
  let d = prim rem(-7, 2)
  let _ = call out(d)
  let e = prim div_nz(-7, 3)
  let _ = call out(e)
  let f = prim rem_nz(-7, 3)
  let _ = call out(f)
  let s = prim bytes_new(16)
  dup s
  let _ = prim bytes_set_i64_shared(s, 1, 99)
  let g = prim bytes_get_i64_unchecked(s, 1)
  let _ = call out(g)
  let _ = prim bytes_set_f64_shared(s, 0, 1.5)
  let h = prim bytes_get_f64_unchecked(s, 0)
  let h2 = prim fmul(h, 2.0)
  let hi = prim f64_to_i64(h2)
  let _ = call out(hi)
  let u = prim is_unique(s)
  let _ = call out(u)
  drop s
  drop s
  let k = prim bytes_get("abc", 1)
  let _ = call out(k)
  let ls = prim bytes_len("abc")
  let _ = call out(ls)
  let us = prim is_unique("abc")
  let _ = call out(us)
  let z = alloc Int.I(1)
  let arr = prim array_new(2, z)
  dup arr
  let e2 = alloc Int.I(5)
  let _ = prim array_set_shared(arr, 0, e2)
  let g2 = prim array_get_unchecked(arr, 0)
  let v2 = proj g2 Int.I.v
  let _ = call out(v2)
  let pe = prim ptr_eq(arr, arr)
  let _ = call out(pe)
  drop arr
  drop arr
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(
            r.stdout,
            "-9223372036854775808 0 -3 -1 -2 -1 99 3 0 98 3 0 5 1 "
        );
        assert_eq!(r.leaked, 0);
    }

    /// A variable that one path into a join defines and another does not
    /// (the verifier now rejects it, BUG-0147; the VM still resets it) reads
    /// 0 after a tail call, as in the interpreter's new frame, not what
    /// the previous call left in the reused frame.
    #[test]
    fn tail_call_resets_maybe_undefined_variables() {
        let r = same_run_rejected(
            r#"
extern fn cirka_write_i64(i64) -> void

fn f(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => skip, default => def }
def:
  let x = prim mul(n, 10)
  jump j
skip:
  jump j
j:
  let r = prim add(acc, x)
  let z = prim eq(n, 0)
  switch z { 1 => out, default => again }
out:
  ret r
again:
  let n1 = prim sub(n, 1)
  tailcall f(n1, r)
}

fn main() -> i64 {
entry:
  let a = call f(1, 0)
  let _ = extern cirka_write_i64(a)
  ret 0
}
"#,
            "`x`, which is not defined on every path into block `j`",
        )
        .unwrap();
        assert_eq!(r.stdout, "10");
        // The pointer variant: the stale handle would lead into a freed
        // slot that a new object took; both modes fault at the `proj`.
        let r = same_run_rejected(
            r#"
type Int { I = 0 { v: i64 } }
type Box { B = 0 { v: ptr } }
extern fn cirka_write_i64(i64) -> void

fn f(n: i64, b: ptr @owned) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => skip, default => def }
def:
  let y = proj b Box.B.v
  jump j
skip:
  jump j
j:
  let w = proj y Int.I.v
  drop b
  let z = prim eq(n, 0)
  switch z { 1 => out, default => again }
out:
  ret w
again:
  let n1 = prim sub(n, 1)
  let i = alloc Int.I(n)
  let nb = alloc Box.B(i)
  tailcall f(n1, nb)
}

fn main() -> i64 {
entry:
  let i = alloc Int.I(7)
  let b = alloc Box.B(i)
  let a = call f(1, b)
  let _ = extern cirka_write_i64(a)
  ret 0
}
"#,
            "`y`, which is not defined on every path into block `j`",
        );
        assert!(!matches!(&r, Ok(r) if r.exit_code == 0), "{r:?}");
    }

    /// Freed objects give their slot and the buffer of their fields to
    /// the next objects; dropping a shared object frees nothing.
    #[test]
    fn freed_slots_keep_their_buffers() {
        let r = same_run(
            r#"
type Pair { P = 0 { a: ptr, b: ptr } }
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn main() -> i64 {
entry:
  let x = alloc Int.I(4)
  dup x
  let p = alloc Pair.P(x, x)
  dup p
  drop p
  let pa = proj p Pair.P.a
  let t = drop_reuse p
  let a = alloc Int.I(6)
  let b = alloc Int.I(7)
  let q = alloc Pair.P(a, b) reuse t
  let qa = proj q Pair.P.a
  let w = proj qa Int.I.v
  drop q
  let y = alloc Int.I(5)
  let v = proj y Int.I.v
  drop y
  let _ = extern cirka_write_i64(w)
  let _ = extern cirka_write_char(10)
  let _ = extern cirka_write_i64(v)
  let _ = extern cirka_write_char(10)
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(r.stdout, "6\n5\n");
        assert_eq!((r.stats.allocs, r.stats.reuses, r.leaked), (5, 1, 0));
    }

    /// A block parameter that only a `jump` writes is not defined on the
    /// edge from a `switch`'s default (the verifier now rejects it,
    /// BUG-0147; the VM still resets it): after a tail call it reads 0 as
    /// in the interpreter.
    #[test]
    fn switch_default_into_a_block_with_parameters() {
        let r = same_run_rejected(
            r#"
extern fn cirka_write_i64(i64) -> void

fn f(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => s, default => a }
a:
  let x0 = prim mul(n, 10)
  jump j(x0)
s:
  let d = prim eq(n, 0)
  switch d { 0 => k, default => j }
k:
  ret acc
j(x: i64):
  let r = prim add(acc, x)
  let z = prim eq(n, 0)
  switch z { 1 => out, default => again }
out:
  ret r
again:
  let n1 = prim sub(n, 1)
  tailcall f(n1, r)
}

fn main() -> i64 {
entry:
  let a = call f(1, 0)
  let _ = extern cirka_write_i64(a)
  ret 0
}
"#,
            "`x`, which is not defined on every path into block `j`",
        )
        .unwrap();
        assert_eq!(r.stdout, "10");
    }

    /// Deep recursion grows the register file; a new frame lies where
    /// older frames left values. A direct call (`vm_push`, which writes only
    /// the constants and `Func::reset`) and a tail call into a function with
    /// more registers (`g != from`) both reach them: the variables a path
    /// may read before defining them still read 0.
    #[test]
    fn frames_over_old_registers() {
        let r = same_run_rejected(
            r#"
extern fn cirka_write_i64(i64) -> void
extern fn cirka_write_char(i64) -> void

fn deep(n: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => done, default => more }
done:
  ret 0
more:
  let a = prim mul(n, 1000)
  let b = prim add(a, 7)
  let d = prim add(b, a)
  let n1 = prim sub(n, 1)
  let s = call deep(n1)
  let r = prim add(s, d)
  ret r
}

fn small(n: i64) -> i64 {
entry:
  tailcall big(n, 1)
}

fn big(n: i64, acc: i64) -> i64 {
entry:
  let c = prim eq(n, 0)
  switch c { 1 => skip, default => def }
def:
  let x = prim mul(n, 10)
  jump j
skip:
  jump j
j:
  let y = prim add(acc, x)
  let p = prim mul(y, 3)
  let q = prim sub(p, acc)
  ret q
}

fn main() -> i64 {
entry:
  let a = call deep(20000)
  let _ = extern cirka_write_i64(a)
  let _ = extern cirka_write_char(10)
  let b2 = call big(0, 1)
  let _ = extern cirka_write_i64(b2)
  let _ = extern cirka_write_char(10)
  let b = call small(0)
  let _ = extern cirka_write_i64(b)
  let _ = extern cirka_write_char(10)
  let e = call small(4)
  let _ = extern cirka_write_i64(e)
  let _ = extern cirka_write_char(10)
  ret 0
}
"#,
            "`x`, which is not defined on every path into block `j`",
        )
        .unwrap();
        assert_eq!(r.stdout.lines().nth(1), Some("2"));
        assert_eq!(r.stdout.lines().nth(2), Some("2"));
        assert_eq!(r.stdout.lines().nth(3), Some("122"));
    }

    /// Exercises `TailApply` (`let r = apply c(..); ret r` of a closure),
    /// which reuses the frame through `vm_reframe`; the result must match
    /// the interpreter's.
    #[test]
    fn tail_apply_reuses_the_frame() {
        let r = same_run(
            r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void

fn step(k: ptr @owned, x: ptr @owned) -> ptr {
entry:
  let a = proj k Int.I.v
  let b = proj x Int.I.v
  drop k
  drop x
  let c = prim eq(b, 0)
  switch c { 1 => done, default => more }
done:
  let r1 = alloc Int.I(a)
  ret r1
more:
  let s = prim add(a, b)
  let b1 = prim sub(b, 1)
  let k1 = alloc Int.I(s)
  let x1 = alloc Int.I(b1)
  let f = mkclosure step(k1)
  let r2 = apply f(x1)
  ret r2
}

fn main() -> i64 {
entry:
  let k = alloc Int.I(0)
  let x = alloc Int.I(100)
  let r = call step(k, x)
  let v = proj r Int.I.v
  drop r
  let _ = extern cirka_write_i64(v)
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(r.stdout, "5050");
        assert_eq!(r.leaked, 0);
    }

    /// Exercises the branches that keep a large field buffer out of a free
    /// slot (`KEEP_FIELDS`): a dropped array gives its buffer back, and a
    /// slot freed through a reuse token (which keeps the buffer) gets a new
    /// small one when a small object takes it (the branch in `vm_alloc`).
    /// The output, counts and leaks are the same whether a buffer is kept
    /// or not, so this checks that the branches run correctly, not the
    /// memory they keep.
    #[test]
    fn large_field_buffers_are_not_kept() {
        let r = same_run(
            r#"
type Int { I = 0 { v: i64 } }
extern fn cirka_write_i64(i64) -> void

fn main() -> i64 {
entry:
  let z = alloc Int.I(3)
  let a = prim array_new(100, z)
  drop a
  let z2 = alloc Int.I(4)
  let b = prim array_new(100, z2)
  let tok = drop_reuse b
  drop tok
  let y = alloc Int.I(5)
  let v = proj y Int.I.v
  drop y
  let _ = extern cirka_write_i64(v)
  ret 0
}
"#,
        )
        .unwrap();
        assert_eq!(r.stdout, "5");
        assert_eq!(r.leaked, 0);
    }

    /// The fuel stops a loop that never ends.
    #[test]
    fn fuel_runs_out() {
        let m = module("fn main() -> i64 {\nentry:\n  jump spin\nspin:\n  jump spin\n}\n");
        let r = run(&m, b"", 1000).unwrap();
        assert_eq!(r.exit_code, 1);
        assert!(r.stderr.contains("fuel exhausted"), "{}", r.stderr);
    }

    /// Runs `src` with little fuel on the interpreter and the VM: both stop
    /// cleanly because the fuel ran out (perhaps at different points).
    fn both_run_out(src: &str) {
        let m = module(src);
        let a = super::super::run(&m, b"", 1000).unwrap();
        let b = run(&m, b"", 1000).unwrap();
        for r in [&a, &b] {
            assert_eq!(r.exit_code, 1);
            assert!(!r.orderly);
            assert!(r.stderr.contains("fuel exhausted"), "{}", r.stderr);
        }
    }

    /// A loop whose back edge is a switch takes fuel.
    #[test]
    fn fuel_on_switch_loop() {
        both_run_out(
            "fn main() -> i64 {\nentry:\n  jump spin\nspin:\n  let c = prim add(1, 0)\n  switch c { 1 => spin, default => spin }\n}\n",
        );
    }

    /// Recursion through `force` (the machine's calls) takes fuel.
    #[test]
    fn fuel_on_force_recursion() {
        both_run_out(
            "fn t() -> ptr {\nentry:\n  let x = mkthunk t()\n  let r = force x\n  ret r\n}\nfn main() -> i64 {\nentry:\n  let r = call t()\n  drop r\n  ret 0\n}\n",
        );
    }
}
