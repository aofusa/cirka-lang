//! Perceus reference counting (04-memory-model.md §2.1): inserts precise
//! `dup` / `drop` instructions into MIR that does not contain any.
//!
//! Input semantics: every pointer variable denotes a reference; the pass
//! decides where references are copied and released.
//!
//! - Owned variables (owned parameters, block parameters, results of
//!   allocating instructions) hold exactly one reference while they are live.
//!   A consuming use that is not the last use is preceded by `dup`; a
//!   borrowing last use is followed by `drop`; dead definitions are dropped
//!   immediately.
//! - Borrowed variables (borrowed parameters, `proj` / `array_get` results)
//!   are never dropped; each consuming use is preceded by `dup`. A use of a
//!   projected variable counts as a (borrowing) use of its source object, so
//!   the source stays alive as long as the projection is used (Lean 4's
//!   borrowed projections; drop specialization later fuses the pairs).
//! - Projections that are consumed somewhere are owned instead, dup'ed at
//!   their definition (Koka's order), and so are the other projections of a
//!   source that would otherwise stay alive across such a consumption
//!   ([`VarInfo::make_eager`], [`VarInfo::free_sources`]).
//! - Variables that die on a `switch` edge are dropped at the start of the
//!   target block (the edge is split when the target has other predecessors).
//! - Static objects (constructors without fields, string constants, and
//!   block parameters that only receive them; [`Function::static_vars`])
//!   are immortal: they get no `dup` or `drop`, and block parameters and
//!   definitions of them that nothing uses then are removed (FEAT-0089).
//!
//! Functions that already contain `dup`, `drop`, `drop_reuse` or `reuse` are
//! considered hand-annotated and left unchanged.

use crate::ir::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How an instruction uses a variable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Consume,
    Borrow,
}

/// Ownership signatures of functions and externs (`None` for unknown callees).
pub struct Sigs {
    pub funcs: HashMap<String, Vec<Own>>,
    pub externs: HashMap<String, Vec<Own>>,
    /// Constructors without fields (static objects).
    pub fieldless: HashSet<CtorRef>,
}

impl Sigs {
    pub fn new(m: &Module) -> Sigs {
        Sigs {
            funcs: m
                .funcs
                .iter()
                .map(|f| (f.name.clone(), f.params.iter().map(|p| p.own).collect()))
                .collect(),
            externs: m
                .externs
                .iter()
                .map(|e| (e.name.clone(), e.params.iter().map(|p| p.1).collect()))
                .collect(),
            fieldless: m
                .types
                .iter()
                .enumerate()
                .flat_map(|(ty, t)| {
                    t.ctors
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.fields.is_empty())
                        .map(move |(ctor, _)| CtorRef {
                            ty: ty as u32,
                            ctor: ctor as u32,
                        })
                })
                .collect(),
        }
    }

    /// The static variables of `f` ([`Function::static_vars`]).
    pub fn static_vars(&self, f: &Function) -> Vec<bool> {
        f.static_vars(|c| self.fieldless.contains(&c))
    }

    fn func_own(&self, f: &str, i: usize) -> Mode {
        own_mode(self.funcs.get(f).and_then(|o| o.get(i)))
    }

    fn extern_own(&self, f: &str, i: usize) -> Mode {
        own_mode(self.externs.get(f).and_then(|o| o.get(i)))
    }
}

fn own_mode(o: Option<&Own>) -> Mode {
    match o {
        Some(Own::Borrowed) => Mode::Borrow,
        _ => Mode::Consume,
    }
}

fn push_ops(out: &mut Vec<(Var, Mode)>, ops: &[Operand], mode: impl Fn(usize) -> Mode) {
    for (i, o) in ops.iter().enumerate() {
        if let Operand::Var(v) = o {
            out.push((*v, mode(i)));
        }
    }
}

/// Variables used by a right-hand side, with their use mode.
pub fn rhs_uses(sigs: &Sigs, rhs: &Rhs) -> Vec<(Var, Mode)> {
    let mut u = Vec::new();
    match rhs {
        Rhs::Lit(_) | Rhs::Global(_) => {}
        Rhs::Prim(p, args) => push_ops(&mut u, args, |i| {
            if p.consumes().contains(&i) {
                Mode::Consume
            } else {
                Mode::Borrow
            }
        }),
        Rhs::Alloc { args, reuse, .. } => {
            push_ops(&mut u, args, |_| Mode::Consume);
            if let Some(t) = reuse {
                u.push((*t, Mode::Consume));
            }
        }
        Rhs::Proj { obj, .. } => u.push((*obj, Mode::Borrow)),
        Rhs::Call { func, args } => push_ops(&mut u, args, |i| sigs.func_own(func, i)),
        Rhs::Apply { clo, args } => {
            u.push((*clo, Mode::Consume));
            push_ops(&mut u, args, |_| Mode::Consume);
        }
        Rhs::MkClosure { args, .. } | Rhs::MkThunk { args, .. } => {
            push_ops(&mut u, args, |_| Mode::Consume)
        }
        Rhs::Force(v) | Rhs::DropReuse(v) => u.push((*v, Mode::Consume)),
        Rhs::Extern { func, args } => push_ops(&mut u, args, |i| sigs.extern_own(func, i)),
    }
    u
}

/// Variables used by an instruction.
pub fn instr_uses(sigs: &Sigs, ins: &Instr) -> Vec<(Var, Mode)> {
    match ins {
        Instr::Let { rhs, .. } => rhs_uses(sigs, rhs),
        Instr::LetMulti { func, args, .. } => {
            let mut u = Vec::new();
            push_ops(&mut u, args, |i| sigs.func_own(func, i));
            u
        }
        Instr::Catch { clo, args, .. } => {
            let mut u = vec![(*clo, Mode::Consume)];
            push_ops(&mut u, args, |_| Mode::Consume);
            u
        }
        Instr::Dup(v) => vec![(*v, Mode::Borrow)],
        Instr::Drop(v) => vec![(*v, Mode::Consume)],
        Instr::Set { obj, val, .. } => {
            let mut u = vec![(*obj, Mode::Borrow)];
            if let Operand::Var(v) = val {
                u.push((*v, Mode::Consume));
            }
            u
        }
    }
}

/// Variables used by a terminator.
pub fn term_uses(sigs: &Sigs, t: &Terminator) -> Vec<(Var, Mode)> {
    let mut u = Vec::new();
    match t {
        Terminator::Ret(Operand::Var(v)) | Terminator::Raise(v) => u.push((*v, Mode::Consume)),
        Terminator::Ret(_) | Terminator::Panic(_) | Terminator::Unreachable => {}
        Terminator::RetMulti(os) => push_ops(&mut u, os, |_| Mode::Consume),
        Terminator::Jump(_, args) => push_ops(&mut u, args, |_| Mode::Consume),
        Terminator::Switch { scrut, .. } => u.push((*scrut, Mode::Borrow)),
        Terminator::TailCall { func, args } => push_ops(&mut u, args, |i| sigs.func_own(func, i)),
    }
    u
}

/// True if the function already contains reference-counting instructions.
pub fn has_rc(f: &Function) -> bool {
    f.blocks.iter().any(|b| {
        b.instrs.iter().any(|i| {
            matches!(
                i,
                Instr::Dup(_)
                    | Instr::Drop(_)
                    | Instr::Let {
                        rhs: Rhs::DropReuse(_) | Rhs::Alloc { reuse: Some(_), .. },
                        ..
                    }
            )
        })
    })
}

/// The whole Perceus pipeline on MIR without reference counting:
/// borrow inference, dup/drop insertion, reuse analysis and fusion, then
/// the loop versions (unique arrays, FEAT-0067; bounds checks, FEAT-0069;
/// direct entry into the unique version, FEAT-0070).
pub fn run(m: &mut Module) {
    crate::borrow::infer_borrow(m);
    insert_rc(m);
    crate::reuse::optimize(m);
    let specialized = crate::uniq::specialize_loops(m);
    crate::bounds::hoist_checks(m);
    crate::uniq::enter_specialized(m, &specialized);
}

/// Inserts dup/drop into every function of `m` that has none.
pub fn insert_rc(m: &mut Module) {
    name_discarded(m);
    let sigs = Sigs::new(m);
    for f in &mut m.funcs {
        if !has_rc(f) {
            insert_fn(&sigs, f);
        }
    }
}

/// Gives the owned result of each `let _` a variable of its own, so that
/// [`insert_fn`] drops it right after its definition like any other dead
/// definition (BUG-0272). Results that are not counted stay unnamed:
/// scalars, borrowed results (`proj`, `array_get`) and static objects
/// (constructors without fields, string constants, `global`s).
/// Functions with hand-written reference counting are left unchanged.
fn name_discarded(m: &mut Module) {
    let rets: HashMap<String, Option<Ty>> = m
        .funcs
        .iter()
        .map(|f| (f.name.clone(), (!f.is_multi()).then_some(f.ret)))
        .collect();
    let externs: HashMap<String, Option<Ty>> =
        m.externs.iter().map(|e| (e.name.clone(), e.ret)).collect();
    let fieldless = Sigs::new(m).fieldless;
    let owned = |rhs: &Rhs| match rhs {
        Rhs::Lit(_) | Rhs::Global(_) | Rhs::Proj { .. } => false,
        Rhs::Prim(p, _) => p.signature().1 == Ty::Ptr && !p.result_borrowed(),
        Rhs::Alloc { ctor, .. } => !fieldless.contains(ctor),
        Rhs::Call { func, .. } => rets.get(func).copied().flatten() == Some(Ty::Ptr),
        Rhs::Extern { func, .. } => externs.get(func).copied().flatten() == Some(Ty::Ptr),
        Rhs::Apply { .. }
        | Rhs::MkClosure { .. }
        | Rhs::MkThunk { .. }
        | Rhs::Force(_)
        | Rhs::DropReuse(_) => true,
    };
    for f in &mut m.funcs {
        if has_rc(f) {
            continue;
        }
        let mut found = Vec::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (ii, ins) in b.instrs.iter().enumerate() {
                if let Instr::Let { var: None, rhs } = ins
                    && owned(rhs)
                {
                    found.push((bi, ii));
                }
            }
        }
        for (bi, ii) in found {
            let v = f.fresh_var("discard", Ty::Ptr);
            if let Instr::Let { var, .. } = &mut f.blocks[bi].instrs[ii] {
                *var = Some(v);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Scalar,
    Owned,
    Borrowed,
}

/// Per-variable ownership kind and projection parent.
pub struct VarInfo {
    pub kind: Vec<Kind>,
    pub parent: Vec<Option<Var>>,
    /// Projections that are dup'ed right after their definition and then
    /// treated as owned (see [`VarInfo::make_eager`]).
    pub eager: Vec<bool>,
    /// The source object of each eager projection.
    pub source: Vec<Option<Var>>,
}

impl VarInfo {
    pub fn new(f: &Function) -> VarInfo {
        let n = f.var_names.len();
        let mut kind = vec![Kind::Scalar; n];
        let mut parent = vec![None; n];
        for p in &f.params {
            if f.ty(p.var).is_ptr() {
                kind[p.var.0 as usize] = match p.own {
                    Own::Owned => Kind::Owned,
                    Own::Borrowed => Kind::Borrowed,
                };
            }
        }
        for b in &f.blocks {
            for p in &b.params {
                if f.ty(*p).is_ptr() {
                    kind[p.0 as usize] = Kind::Owned;
                }
            }
            for ins in &b.instrs {
                if let Instr::Let { var: Some(v), rhs } = ins
                    && f.ty(*v).is_ptr()
                {
                    let src = match rhs {
                        Rhs::Proj { obj, .. } => Some(*obj),
                        Rhs::Prim(p, args) if p.result_borrowed() => {
                            args.first().and_then(|a| a.var())
                        }
                        _ => None,
                    };
                    kind[v.0 as usize] = if src.is_some() {
                        Kind::Borrowed
                    } else {
                        Kind::Owned
                    };
                    parent[v.0 as usize] = src;
                }
                let multi: &[Var] = match ins {
                    Instr::LetMulti { vars, .. } => vars,
                    Instr::Catch { vars, .. } => vars,
                    _ => &[],
                };
                for v in multi {
                    if f.ty(*v).is_ptr() {
                        kind[v.0 as usize] = Kind::Owned;
                    }
                }
            }
        }
        VarInfo {
            kind,
            parent,
            eager: vec![false; n],
            source: vec![None; n],
        }
    }

    /// Projections that are consumed somewhere are dup'ed immediately
    /// (Koka's order): they become independent owned values, so their
    /// source can die (or be reused) right after the match.
    pub fn make_eager(&mut self, sigs: &Sigs, f: &Function) {
        let mut consumed = vec![false; self.kind.len()];
        for b in &f.blocks {
            let mut uses: Vec<(Var, Mode)> = term_uses(sigs, &b.term);
            for i in &b.instrs {
                uses.extend(instr_uses(sigs, i));
            }
            for (v, m) in uses {
                if m == Mode::Consume {
                    consumed[v.0 as usize] = true;
                }
            }
        }
        for v in 0..self.kind.len() {
            if consumed[v] && self.parent[v].is_some() {
                self.own_eagerly(v);
            }
        }
    }

    fn own_eagerly(&mut self, v: usize) {
        self.kind[v] = Kind::Owned;
        self.source[v] = self.parent[v].take();
        self.eager[v] = true;
    }

    /// Where an eager projection is consumed while the object it was
    /// projected from (or the owner of that object, through borrowed
    /// projections) is still live, makes eager the projections of the owner
    /// that keep it alive, when the owner is owned and used only through
    /// projections and `switch`es (BUG-0036). The owner, and with it a
    /// second reference to the consumed field, then dies before the
    /// consumption, so that an in-place update of the field does not copy
    /// it. Projections last used before the consumption stay borrowed.
    /// True if anything changed (`lv` is then out of date).
    pub fn free_sources(&mut self, sigs: &Sigs, f: &Function, lv: &Liveness) -> bool {
        let n = self.kind.len();
        // Uses other than as the source of a projection or a scrutinee.
        let mut other = vec![false; n];
        for b in &f.blocks {
            if !matches!(b.term, Terminator::Switch { .. }) {
                for (v, _) in term_uses(sigs, &b.term) {
                    other[v.0 as usize] = true;
                }
            }
            for i in &b.instrs {
                let source = match i {
                    Instr::Let {
                        rhs: Rhs::Proj { obj, .. },
                        ..
                    } => Some(*obj),
                    Instr::Let {
                        rhs: Rhs::Prim(p, args),
                        ..
                    } if p.result_borrowed() => args.first().and_then(|a| a.var()),
                    _ => None,
                };
                for (v, _) in instr_uses(sigs, i) {
                    other[v.0 as usize] |= Some(v) != source;
                }
            }
        }
        let mut children: HashMap<Var, Vec<Var>> = HashMap::new();
        for v in 0..n {
            if let Some(p) = self.parent[v] {
                children.entry(p).or_default().push(Var(v as u32));
            }
        }
        let mut eager = BTreeSet::new();
        let check = |uses: Vec<(Var, Mode)>, live: &Set, eager: &mut BTreeSet<Var>| {
            for (v, m) in uses {
                if m != Mode::Consume {
                    continue;
                }
                let Some(mut p) = self.source[v.0 as usize] else {
                    continue;
                };
                // A borrowed projection lives as long as its source.
                while let Some(q) = self.parent[p.0 as usize] {
                    p = q;
                }
                if self.kind[p.0 as usize] == Kind::Owned
                    && live.contains(&p)
                    && !other[p.0 as usize]
                {
                    let kept = children.get(&p).into_iter().flatten();
                    eager.extend(kept.filter(|x| live.contains(x)));
                }
            }
        };
        for (bi, b) in f.blocks.iter().enumerate() {
            let mut live = lv.live_out[bi].clone();
            check(term_uses(sigs, &b.term), &live, &mut eager);
            for (v, _) in ptr_uses(f, self, term_uses(sigs, &b.term)) {
                live.insert(v);
            }
            for ins in b.instrs.iter().rev() {
                check(instr_uses(sigs, ins), &live, &mut eager);
                for d in ins.defs() {
                    live.remove(d);
                }
                for (v, _) in ptr_uses(f, self, instr_uses(sigs, ins)) {
                    live.insert(v);
                }
            }
        }
        for &v in &eager {
            self.own_eagerly(v.0 as usize);
        }
        !eager.is_empty()
    }

    fn kind(&self, v: Var) -> Kind {
        self.kind[v.0 as usize]
    }

    /// Adds borrowing uses of the projection sources of every used variable.
    pub fn expand(&self, uses: &mut Vec<(Var, Mode)>) {
        let n = uses.len();
        for i in 0..n {
            let mut v = uses[i].0;
            let mut depth = 0;
            while let Some(p) = self.parent[v.0 as usize] {
                uses.push((p, Mode::Borrow));
                v = p;
                depth += 1;
                if depth > 1000 {
                    break;
                }
            }
        }
    }
}

type Set = BTreeSet<Var>;

/// Liveness of pointer variables (with projection-expanded uses).
pub struct Liveness {
    /// Live variables at block entry (excluding the block's parameters).
    pub live_in: Vec<Set>,
    /// Live variables at the end of each block (after the terminator's uses).
    pub live_out: Vec<Set>,
}

fn ptr_uses(f: &Function, info: &VarInfo, mut uses: Vec<(Var, Mode)>) -> Vec<(Var, Mode)> {
    info.expand(&mut uses);
    uses.retain(|(v, _)| f.ty(*v).is_ptr());
    uses
}

pub fn liveness(sigs: &Sigs, f: &Function, info: &VarInfo) -> Liveness {
    let n = f.blocks.len();
    let mut live_in = vec![Set::new(); n];
    let mut live_out = vec![Set::new(); n];
    let mut changed = true;
    while changed {
        changed = false;
        for bi in (0..n).rev() {
            let b = &f.blocks[bi];
            let mut out = Set::new();
            for s in b.term.successors() {
                if let Some(li) = live_in.get(s.0 as usize) {
                    out.extend(li.iter().copied());
                }
            }
            let mut live = out.clone();
            for (v, _) in ptr_uses(f, info, term_uses(sigs, &b.term)) {
                live.insert(v);
            }
            for ins in b.instrs.iter().rev() {
                for d in ins.defs() {
                    live.remove(d);
                }
                for (v, _) in ptr_uses(f, info, instr_uses(sigs, ins)) {
                    live.insert(v);
                }
            }
            for p in &b.params {
                live.remove(p);
            }
            if live != live_in[bi] || out != live_out[bi] {
                live_in[bi] = live;
                live_out[bi] = out;
                changed = true;
            }
        }
    }
    Liveness { live_in, live_out }
}

/// Dups needed before and drops needed after one instruction / terminator.
fn plan(info: &VarInfo, uses: &[(Var, Mode)], live_after: &Set) -> (Vec<Var>, Vec<Var>) {
    let mut counts: BTreeMap<Var, (u32, u32)> = BTreeMap::new();
    let mut order = Vec::new();
    for (v, m) in uses {
        let e = counts.entry(*v).or_insert_with(|| {
            order.push(*v);
            (0, 0)
        });
        match m {
            Mode::Consume => e.0 += 1,
            Mode::Borrow => e.1 += 1,
        }
    }
    let mut dups = Vec::new();
    let mut drops = Vec::new();
    for v in order {
        let (cc, bc) = counts[&v];
        match info.kind(v) {
            Kind::Scalar => {}
            Kind::Borrowed => dups.extend(std::iter::repeat_n(v, cc as usize)),
            Kind::Owned => {
                let keep = live_after.contains(&v);
                if cc == 0 {
                    if !keep {
                        drops.push(v);
                    }
                } else if keep || bc > 0 {
                    dups.extend(std::iter::repeat_n(v, cc as usize));
                    if !keep {
                        drops.push(v);
                    }
                } else {
                    dups.extend(std::iter::repeat_n(v, cc as usize - 1));
                }
            }
        }
    }
    (dups, drops)
}

fn owned_dead(info: &VarInfo, vars: &[Var], live: &Set) -> Vec<Var> {
    vars.iter()
        .copied()
        .filter(|v| info.kind(*v) == Kind::Owned && !live.contains(v))
        .collect()
}

/// Inserts dup/drop into one function.
pub fn insert_fn(sigs: &Sigs, f: &mut Function) {
    let mut info = VarInfo::new(f);
    // Static objects have no reference count (FEAT-0089).
    for (v, s) in sigs.static_vars(f).into_iter().enumerate() {
        if s {
            info.kind[v] = Kind::Scalar;
        }
    }
    info.make_eager(sigs, f);
    let mut lv = liveness(sigs, f, &info);
    while info.free_sources(sigs, f, &lv) {
        lv = liveness(sigs, f, &info);
    }
    let n = f.blocks.len();
    let preds = f.predecessors();
    // Drops to prepend to blocks (from switch edges).
    let mut entry_drops: Vec<Vec<Var>> = vec![Vec::new(); n];
    let mut new_blocks: Vec<Block> = Vec::new();
    let mut blocks = std::mem::take(&mut f.blocks);
    for (bi, b) in blocks.iter_mut().enumerate() {
        let instrs = std::mem::take(&mut b.instrs);
        // Live sets after each instruction, computed backwards.
        let mut live = lv.live_out[bi].clone();
        for (v, _) in ptr_uses(f, &info, term_uses(sigs, &b.term)) {
            live.insert(v);
        }
        let before_term = live.clone();
        // Of the variables an instruction uses or defines, those live
        // after it: all that `plan` and `owned_dead` ask about. (A copy of
        // the whole live set per instruction made a block of n
        // instructions with n live variables cost n² time and memory, as
        // a long list literal does; BUG-0070.)
        let mut after: Vec<Set> = vec![Set::new(); instrs.len()];
        for (i, ins) in instrs.iter().enumerate().rev() {
            let uses = ptr_uses(f, &info, instr_uses(sigs, ins));
            let asked = uses.iter().map(|(v, _)| v).chain(ins.defs());
            after[i] = asked.filter(|v| live.contains(v)).copied().collect();
            for d in ins.defs() {
                live.remove(d);
            }
            for (v, _) in uses {
                live.insert(v);
            }
        }
        let mut out = Vec::new();
        // Dead parameters.
        let params: Vec<Var> = if bi == 0 {
            f.params.iter().map(|p| p.var).collect()
        } else {
            b.params.clone()
        };
        for v in owned_dead(&info, &params, &live) {
            out.push(Instr::Drop(v));
        }
        for (i, ins) in instrs.into_iter().enumerate() {
            let uses = ptr_uses(f, &info, instr_uses(sigs, &ins));
            let (dups, drops) = plan(&info, &uses, &after[i]);
            let defs = ins.defs().to_vec();
            out.extend(dups.into_iter().map(Instr::Dup));
            out.push(ins);
            for &d in &defs {
                if info.eager[d.0 as usize] {
                    out.push(Instr::Dup(d));
                }
            }
            let ptr_defs: Vec<Var> = defs.into_iter().filter(|d| f.ty(*d).is_ptr()).collect();
            out.extend(
                owned_dead(&info, &ptr_defs, &after[i])
                    .into_iter()
                    .map(Instr::Drop),
            );
            out.extend(drops.into_iter().map(Instr::Drop));
        }
        // Terminator.
        let term = std::mem::replace(&mut b.term, Terminator::Unreachable);
        let tuses = ptr_uses(f, &info, term_uses(sigs, &term));
        match term {
            Terminator::Switch {
                scrut,
                arms,
                default,
            } => {
                let held: Vec<Var> = before_term
                    .iter()
                    .copied()
                    .filter(|v| info.kind(*v) == Kind::Owned)
                    .collect();
                let mut targets: Vec<BlockId> = arms.iter().map(|a| a.1).collect();
                targets.extend(default.iter().copied());
                let mut fix = |t: BlockId, new_blocks: &mut Vec<Block>| -> BlockId {
                    let ti = t.0 as usize;
                    let drops = owned_dead(&info, &held, &lv.live_in[ti]);
                    if drops.is_empty() {
                        return t;
                    }
                    let single =
                        targets.iter().filter(|x| **x == t).count() == 1 && preds[ti].len() == 1;
                    if single {
                        entry_drops[ti] = drops;
                        t
                    } else {
                        let id = BlockId((n + new_blocks.len()) as u32);
                        new_blocks.push(Block {
                            label: format!("{}.e{}", b.label, new_blocks.len()),
                            params: vec![],
                            instrs: drops.into_iter().map(Instr::Drop).collect(),
                            term: Terminator::Jump(t, vec![]),
                        });
                        id
                    }
                };
                let arms = arms
                    .iter()
                    .map(|(c, t)| (c.clone(), fix(*t, &mut new_blocks)))
                    .collect();
                let default = default.map(|d| fix(d, &mut new_blocks));
                b.term = Terminator::Switch {
                    scrut,
                    arms,
                    default,
                };
            }
            Terminator::Jump(t, args) => {
                let (dups, drops) = plan(&info, &tuses, &lv.live_out[bi]);
                out.extend(dups.into_iter().map(Instr::Dup));
                out.extend(drops.into_iter().map(Instr::Drop));
                b.term = Terminator::Jump(t, args);
            }
            Terminator::TailCall { func, args } => {
                let (dups, drops) = plan(&info, &tuses, &Set::new());
                out.extend(dups.into_iter().map(Instr::Dup));
                if drops.is_empty() {
                    b.term = Terminator::TailCall { func, args };
                } else {
                    // Borrowed arguments must outlive the call: turn the
                    // tail call into call + drops + ret.
                    if f.is_multi() {
                        let rets = f.rets.clone();
                        let vars: Vec<Var> = rets.iter().map(|t| f.fresh_var("r", *t)).collect();
                        out.push(Instr::LetMulti {
                            vars: vars.clone(),
                            func,
                            args,
                        });
                        out.extend(drops.into_iter().map(Instr::Drop));
                        b.term = Terminator::RetMulti(vars.into_iter().map(Operand::Var).collect());
                    } else {
                        let r = f.fresh_var("r", f.ret);
                        out.push(Instr::Let {
                            var: Some(r),
                            rhs: Rhs::Call { func, args },
                        });
                        out.extend(drops.into_iter().map(Instr::Drop));
                        b.term = Terminator::Ret(Operand::Var(r));
                    }
                }
            }
            t => {
                let (dups, drops) = plan(&info, &tuses, &Set::new());
                out.extend(dups.into_iter().map(Instr::Dup));
                out.extend(drops.into_iter().map(Instr::Drop));
                b.term = t;
            }
        }
        b.instrs = out;
    }
    for (bi, d) in entry_drops.into_iter().enumerate() {
        if !d.is_empty() {
            let b = &mut blocks[bi];
            let mut instrs: Vec<Instr> = d.into_iter().map(Instr::Drop).collect();
            instrs.append(&mut b.instrs);
            b.instrs = instrs;
        }
    }
    blocks.extend(new_blocks);
    f.blocks = blocks;
    prune_static(sigs, f);
}

/// Removes the block parameters that only carry static objects and that
/// nothing uses (their `drop` is gone), their arguments, and the
/// definitions of static objects that nothing uses then (an `alloc` of a
/// constructor without fields, a string constant; FEAT-0089).
fn prune_static(sigs: &Sigs, f: &mut Function) {
    let statics = sigs.static_vars(f);
    loop {
        let mut uses = vec![0u32; f.var_names.len()];
        for b in &f.blocks {
            for i in &b.instrs {
                for (v, _) in instr_uses(sigs, i) {
                    uses[v.0 as usize] += 1;
                }
            }
            for (v, _) in term_uses(sigs, &b.term) {
                uses[v.0 as usize] += 1;
            }
        }
        let unused = |v: &Var| statics[v.0 as usize] && uses[v.0 as usize] == 0;
        let dead: Vec<Vec<bool>> = f
            .blocks
            .iter()
            .map(|b| b.params.iter().map(unused).collect())
            .collect();
        let mut changed = false;
        for b in &mut f.blocks {
            if let Terminator::Jump(t, args) = &mut b.term
                && let Some(d) = dead.get(t.0 as usize)
                && d.contains(&true)
            {
                let mut k = d.iter();
                args.retain(|_| !k.next().copied().unwrap_or(false));
                changed = true;
            }
            let before = b.instrs.len();
            b.instrs.retain(|i| match i {
                Instr::Let {
                    var: Some(v),
                    rhs: Rhs::Alloc { reuse: None, .. } | Rhs::Lit(_),
                } => !unused(v),
                _ => true,
            });
            changed |= b.instrs.len() != before;
        }
        for (b, d) in f.blocks.iter_mut().zip(&dead) {
            let mut k = d.iter();
            b.params.retain(|_| !k.next().copied().unwrap_or(false));
        }
        if !changed {
            break;
        }
    }
}

/// Removes all reference-counting instructions (used to test the pass on
/// hand-annotated programs).
pub fn strip_rc(m: &mut Module) {
    for f in &mut m.funcs {
        for b in &mut f.blocks {
            b.instrs.retain(|i| {
                !matches!(
                    i,
                    Instr::Dup(_)
                        | Instr::Drop(_)
                        | Instr::Let {
                            rhs: Rhs::DropReuse(_),
                            ..
                        }
                )
            });
            for i in &mut b.instrs {
                if let Instr::Let {
                    rhs: Rhs::Alloc { reuse, .. },
                    ..
                } = i
                {
                    *reuse = None;
                }
            }
        }
    }
}
