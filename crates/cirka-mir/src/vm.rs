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

use super::{Exit, Interp, Payload, R, Rets, RunResult, Step, Val, fault, load_libs};
use crate::bytecode::{self, ArmKey, ConstVal, NONE, Num, Op, Program, Reg};
use crate::ir::*;
use std::rc::Rc;

/// A program compiled and linked to a machine: the bytecode and, per
/// function, its initial frame (constants in their registers).
pub struct Image {
    prog: Program,
    inits: Vec<Vec<Val>>,
}

/// Puts the constants of `prog` in initial frames: static strings,
/// constructors without fields and the objects of globals, made once.
fn link(it: &mut Interp<'_>, prog: Program) -> Result<Image, String> {
    let strings: Vec<u32> = prog.strings.iter().map(|s| it.string(s)).collect();
    let mut globals: Vec<Option<u32>> = vec![None; prog.globals.len()];
    let mut inits = Vec::with_capacity(prog.funcs.len());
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
        inits.push(init);
    }
    Ok(Image { prog, inits })
}

/// Compiles and runs `main` on the VM, on a thread with a large stack (as
/// [`super::run`]).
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
    load_libs(m)?;
    let prog = bytecode::compile(m)?;
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn_scoped(s, move || {
                let mut it = Interp::new(m).with_stdin(stdin).with_args(args);
                it.fuel = fuel;
                it.recycle = true;
                let img = link(&mut it, prog)?;
                it.vm = Some(Rc::new(img));
                it.run_main()
            })
            .expect("spawn VM thread")
            .join()
            .unwrap_or_else(|_| Err("VM panicked".into()))
    })
}

/// How an instruction ends when it does not go on to the next one.
enum Flow {
    /// The function returns.
    Ret(Rets),
    /// A tail call of `.0`: the arguments are in `vm_tmp`.
    Tail(usize),
}

impl Interp<'_> {
    #[inline(always)]
    fn reg(&self, base: usize, r: Reg) -> Val {
        self.regs[base + r as usize]
    }

    #[inline(always)]
    fn set_reg(&mut self, base: usize, r: Reg, v: Val) {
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
        let base = self.regs.len();
        self.regs.extend_from_slice(&img.inits[fi]);
        for (p, a) in img.prog.funcs[fi].params.iter().zip(args) {
            self.regs[base + *p as usize] = a;
        }
        let r = self.exec(img, fi, base);
        self.regs.truncate(base);
        r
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
        let callee = &img.prog.funcs[g as usize];
        let nb = self.regs.len();
        self.regs.extend_from_slice(&img.inits[g as usize]);
        for k in 0..n as usize {
            let v = self.regs[base + f.pool[args as usize + k] as usize];
            self.regs[nb + callee.params[k] as usize] = v;
        }
        let r = self.exec(img, g as usize, nb);
        self.regs.truncate(nb);
        r
    }

    /// Replaces the frame at `base` with one of `g` whose parameters are
    /// the values in `vm_tmp` (a tail call).
    fn vm_reframe(&mut self, img: &Image, g: usize, base: usize) {
        let tmp = std::mem::take(&mut self.vm_tmp);
        self.regs.truncate(base);
        self.regs.extend_from_slice(&img.inits[g]);
        for (p, v) in img.prog.funcs[g].params.iter().zip(&tmp) {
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
                    let v = self.reg(base, a).int().wrapping_add(self.reg(base, b).int());
                    self.set_reg(base, dst, Val::I(v));
                    Ok(())
                }
                Op::SubI { dst, a, b } => {
                    let v = self.reg(base, a).int().wrapping_sub(self.reg(base, b).int());
                    self.set_reg(base, dst, Val::I(v));
                    Ok(())
                }
                Op::MulI { dst, a, b } => {
                    let v = self.reg(base, a).int().wrapping_mul(self.reg(base, b).int());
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
                    let r = self.prim(prim, &buf[..n as usize]);
                    self.put(base, dst, r)
                }
                Op::Alloc { dst, ctor, args, n } => {
                    let c = img.prog.ctors[ctor as usize];
                    let vals = self.vals(f, base, args, n);
                    let p = self.alloc(kind::CON, c.tag, vals, Payload::Con, c.size as usize);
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
                    let vals = self.vals(f, base, args, n);
                    let r = self.vm_alloc_reuse(img, ctor, self.reg(base, tok), vals);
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
                Op::Call {
                    dst,
                    func,
                    args,
                    n,
                } => match self.vm_call(img, f, base, func, args, n) {
                    Ok(Rets::One(v)) => {
                        self.set_reg(base, dst, v);
                        Ok(())
                    }
                    Ok(Rets::Many(_)) => {
                        fault("a call of a function with multiple results needs `let (..)`")
                    }
                    Err(e) => Err(e),
                },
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
                Op::MkClosure {
                    dst,
                    func,
                    args,
                    n,
                } => {
                    let vals = self.vals(f, base, args, n);
                    let arity = self.m.funcs[func as usize].params.len() - n as usize;
                    let size = 16 + 8 * n as usize;
                    let p = self.alloc(
                        kind::FUN,
                        arity as u32,
                        vals,
                        Payload::Code(func as usize),
                        size,
                    );
                    self.set_reg(base, dst, Val::P(p));
                    Ok(())
                }
                Op::MkThunk {
                    dst,
                    func,
                    args,
                    n,
                } => {
                    let vals = self.vals(f, base, args, n);
                    // As the interpreter: with exceptions, a thunk without
                    // captures has room for the one it may keep.
                    let min = if self.unwinding { 24 } else { 16 };
                    let size = (16 + 8 * n as usize).max(min);
                    let p = self.alloc(kind::THUNK, 0, vals, Payload::Code(func as usize), size);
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
                    self.vm_reframe(img, func as usize, base);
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
                            self.vm_reframe(img, g, base);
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

    /// `alloc .. reuse tok` (the interpreter's rule: the token's memory
    /// when there is one, else a new object).
    fn vm_alloc_reuse(&mut self, img: &Image, ctor: u32, tok: Val, vals: Vec<Val>) -> R<Val> {
        let c = img.prog.ctors[ctor as usize];
        if let Val::P(t) = tok {
            let o = self.obj_mut(t)?;
            if o.size != c.size as usize {
                return fault("reuse token size mismatch");
            }
            o.rc = 1;
            o.kind = kind::CON;
            o.tag = c.tag;
            o.fields = vals;
            o.payload = Payload::Con;
            self.stats.reuses += 1;
            return Ok(Val::P(t));
        }
        Ok(Val::P(self.alloc(
            kind::CON,
            c.tag,
            vals,
            Payload::Con,
            c.size as usize,
        )))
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
            let fields = std::mem::take(&mut self.heap[p as usize].fields);
            for fv in fields {
                self.drop_val(fv)?;
            }
            self.rc_ops += 1;
            Ok(Val::P(p))
        } else {
            self.drop_val(Val::P(p))?;
            Ok(Val::Null)
        }
    }

    /// The target of a switch on `v` (as the interpreter: by tag for an
    /// object, by value otherwise).
    fn vm_switch(
        &self,
        f: &bytecode::Func,
        v: Val,
        arms: u32,
        narms: u32,
        default: u32,
    ) -> R<u32> {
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
        assert!(it.regs.is_empty());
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
