//! Reuse analysis and dup/drop fusion (04-memory-model.md §2.3), run after
//! [`crate::perceus::insert_rc`].
//!
//! - **Reuse (FBIP)**: `drop x`, where `x` is known to be a constructor of
//!   size S, followed in the same block by an `alloc` of a (non-nullary)
//!   constructor of size S becomes `let t = drop_reuse x` and the allocation
//!   `reuse t`. When `x` is unique at run time its memory is recycled. The
//!   token also goes to the arms of a `switch` that ends the block
//!   (FEAT-0079) and on to the block where the arms join (FEAT-1034).
//!   The constructor of `x` is known as the verifier knows it: from a
//!   `proj` or `alloc`, or a `switch` arm into the block, in the block or
//!   in the blocks above it that each enter the next alone (ADR-424).
//! - **Fusion**: `dup x` followed by `drop x` in the same block cancel out
//!   when nothing in between consumes `x` (for projections only when they
//!   are adjacent, since a projection relies on its source while borrowed).
//!
//! Drop specialization (`dup` of the fields followed by `drop` /
//! `drop_reuse` of the object) is done by the LLVM backend, which turns the
//! sequence into a uniqueness test (07-backend.md).

use crate::ir::*;
use crate::perceus::{Mode, Sigs, instr_uses, term_uses};
use std::collections::HashMap;

/// Runs reuse analysis and fusion on every function.
pub fn optimize(m: &mut Module) {
    let sigs = Sigs::new(m);
    let types = m.types.clone();
    let tm = Module {
        types,
        ..Module::default()
    };
    for f in &mut m.funcs {
        fuse(&sigs, f);
        reuse(&tm, f);
        sink_dups(&sigs, f);
    }
}

/// The constructors known for variables, with an undo log, so that the
/// blocks below a block in the tree of single predecessors ([`Forest`])
/// start from what it knows at its end without copying it.
#[derive(Default)]
struct Known {
    map: HashMap<Var, CtorRef>,
    log: Vec<(Var, Option<CtorRef>)>,
}

impl Known {
    fn get(&self, v: &Var) -> Option<CtorRef> {
        self.map.get(v).copied()
    }

    fn insert(&mut self, v: Var, c: CtorRef) {
        let old = self.map.insert(v, c);
        self.log.push((v, old));
    }

    /// What `ins` tells, as the verifier reads it: a `proj` of `obj` as
    /// `K` means `obj` is a `K`; an `alloc` of `K` is a `K`.
    fn learn(&mut self, ins: &Instr) {
        match ins {
            Instr::Let {
                var: Some(_),
                rhs: Rhs::Proj { obj, ctor, .. },
            } => self.insert(*obj, *ctor),
            Instr::Let {
                var: Some(v),
                rhs: Rhs::Alloc { ctor, .. },
            } => self.insert(*v, *ctor),
            _ => {}
        }
    }

    fn mark(&self) -> usize {
        self.log.len()
    }

    fn undo(&mut self, mark: usize) {
        while self.log.len() > mark {
            let (v, old) = self.log.pop().unwrap();
            match old {
                Some(c) => self.map.insert(v, c),
                None => self.map.remove(&v),
            };
        }
    }
}

/// The tree of single predecessors, mirroring the verifier's rule for
/// known constructors (06-ir.md §2.3, ADR-424): a block other than the
/// entry whose only predecessor is another block `P` starts with what is
/// known at the end of `P`, plus the constructor of the `switch` arm that
/// enters it (when it is the only edge into it). Every other block (the
/// entry, a join, a loop header) starts with the arm's constructor only,
/// which a join never has.
struct Forest {
    parent: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    arm: Vec<Option<(Var, CtorRef)>>,
}

impl Forest {
    fn new(f: &Function, preds: &[Vec<BlockId>]) -> Forest {
        let n = f.blocks.len();
        let mut arm = vec![None; n];
        for b in &f.blocks {
            if let Terminator::Switch {
                scrut,
                arms,
                default,
            } = &b.term
            {
                let mut targets: Vec<BlockId> = arms.iter().map(|a| a.1).collect();
                targets.extend(default.iter().copied());
                for (c, t) in arms {
                    let ti = t.0 as usize;
                    if let Case::Ctor(c) = c
                        && ti != 0
                        && ti < n
                        && targets.iter().filter(|x| *x == t).count() == 1
                        && preds[ti].len() == 1
                    {
                        arm[ti] = Some((*scrut, *c));
                    }
                }
            }
        }
        let mut parent = vec![None; n];
        let mut children = vec![Vec::new(); n];
        for (b, ps) in preds.iter().enumerate().skip(1) {
            if let [p] = ps[..] {
                let p = p.0 as usize;
                if p != b && p < n {
                    parent[b] = Some(p);
                    children[p].push(b);
                }
            }
        }
        Forest {
            parent,
            children,
            arm,
        }
    }

    /// Calls `visit` on every block with the constructors known at its
    /// start; `visit` learns what the block tells (`Known::learn`), and its
    /// children see that. Depth first, without recursion; the blocks no
    /// root reaches (a cycle of unreachable blocks) start with their arm's
    /// constructor only.
    fn walk(&self, mut visit: impl FnMut(usize, &mut Known)) {
        enum Step {
            Enter(usize),
            Leave(usize),
        }
        let n = self.parent.len();
        let mut seen = vec![false; n];
        let mut known = Known::default();
        let roots = (0..n).filter(|b| self.parent[*b].is_none()).chain(0..n);
        for root in roots {
            if seen[root] {
                continue;
            }
            let mut stack = vec![Step::Enter(root)];
            while let Some(step) = stack.pop() {
                match step {
                    Step::Leave(mark) => known.undo(mark),
                    Step::Enter(b) => {
                        if seen[b] {
                            continue;
                        }
                        seen[b] = true;
                        let mark = known.mark();
                        if let Some((v, c)) = self.arm[b] {
                            known.insert(v, c);
                        }
                        visit(b, &mut known);
                        stack.push(Step::Leave(mark));
                        stack.extend(self.children[b].iter().rev().map(|c| Step::Enter(*c)));
                    }
                }
            }
        }
    }
}

fn reuse(m: &Module, f: &mut Function) {
    let preds = f.predecessors();
    let forest = Forest::new(f, &preds);
    let mut claimed: Vec<Vec<bool>> = f
        .blocks
        .iter()
        .map(|b| vec![false; b.instrs.len()])
        .collect();
    // (block, drop index, alloc index) within one block.
    let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
    // Drops of known constructors left without an allocation in their block:
    // (block, drop index, size).
    let mut open: Vec<(usize, usize, usize)> = Vec::new();
    forest.walk(|bi, known| {
        let instrs = &f.blocks[bi].instrs;
        for (i, ins) in instrs.iter().enumerate() {
            known.learn(ins);
            let Instr::Drop(x) = ins else { continue };
            let Some(c) = known.get(x) else { continue };
            let def = m.ctor(c);
            if def.fields.is_empty() {
                continue;
            }
            let size = def.size();
            match find_alloc(m, instrs, i + 1, size, &claimed[bi]) {
                Some(j) => {
                    claimed[bi][j] = true;
                    pairs.push((bi, i, j));
                }
                None => open.push((bi, i, size)),
            }
        }
    });
    // In the order of the blocks, whatever order the walk took (the
    // tokens are named in this order too).
    pairs.sort_unstable();
    open.sort_unstable();
    // A drop before a `switch` whose arms each allocate: the arms that
    // allocate a constructor of the same size reuse the token, the others
    // free it (`drop` of a token). Only arms entered from this block alone.
    // When no arm allocates, the token goes on to the block where the arms
    // join (`join_after`), up to a few times.
    let mut split: Vec<(usize, usize, Vec<(usize, Option<usize>)>)> = Vec::new();
    for (bi, i, size) in open {
        let mut at = bi;
        let mut leaving: Vec<(usize, Option<usize>)> = Vec::new();
        let mut found = None;
        for _ in 0..4 {
            if let Some(uses) = arm_uses(m, f, &preds, &claimed, at, size, 0)
                && uses.iter().any(|(_, j)| j.is_some())
            {
                found = Some(uses);
                break;
            }
            let Some((j, left)) = join_after(f, &preds, at) else {
                break;
            };
            leaving.extend(left.into_iter().map(|t| (t, None)));
            if let Some(k) = find_alloc(m, &f.blocks[j].instrs, 0, size, &claimed[j]) {
                found = Some(vec![(j, Some(k))]);
                break;
            }
            at = j;
        }
        let Some(mut uses) = found else {
            continue;
        };
        for (t, j) in &uses {
            if let Some(j) = j {
                claimed[*t][*j] = true;
            }
        }
        uses.extend(leaving);
        split.push((bi, i, uses));
    }
    // Rewrite.
    for (bi, i, j) in pairs {
        let Instr::Drop(x) = f.blocks[bi].instrs[i] else {
            continue;
        };
        let tok = f.fresh_var("ru", Ty::Ptr);
        let b = &mut f.blocks[bi];
        b.instrs[i] = Instr::Let {
            var: Some(tok),
            rhs: Rhs::DropReuse(x),
        };
        set_reuse(&mut b.instrs[j], tok);
    }
    // Token drops are inserted last: they shift the indices of a block.
    let mut frees: Vec<(usize, Var)> = Vec::new();
    for (bi, i, uses) in split {
        let Instr::Drop(x) = f.blocks[bi].instrs[i] else {
            continue;
        };
        let tok = f.fresh_var("ru", Ty::Ptr);
        f.blocks[bi].instrs[i] = Instr::Let {
            var: Some(tok),
            rhs: Rhs::DropReuse(x),
        };
        for (t, j) in uses {
            match j {
                Some(j) => set_reuse(&mut f.blocks[t].instrs[j], tok),
                None => frees.push((t, tok)),
            }
        }
    }
    for (t, tok) in frees {
        f.blocks[t].instrs.insert(0, Instr::Drop(tok));
    }
}

/// Where the token of a drop at the end of block `b` goes: for each arm of
/// its `switch` (entered from `b` alone), the allocation of the same size
/// that reuses it, or `None` (the token is freed at the arm's start). An arm
/// without such an allocation that ends in a `switch` passes the token on
/// (up to a few levels). `None` when `b` does not end in a suitable switch.
fn arm_uses(
    m: &Module,
    f: &Function,
    preds: &[Vec<BlockId>],
    claimed: &[Vec<bool>],
    b: usize,
    size: usize,
    depth: u32,
) -> Option<Vec<(usize, Option<usize>)>> {
    let Terminator::Switch { arms, default, .. } = &f.blocks[b].term else {
        return None;
    };
    let mut targets: Vec<usize> = arms.iter().map(|a| a.1.0 as usize).collect();
    targets.extend(default.iter().map(|d| d.0 as usize));
    let n = targets.len();
    targets.sort();
    targets.dedup();
    if targets.len() != n || targets.iter().any(|t| preds[*t].len() != 1 || *t == b) {
        return None;
    }
    let mut uses = Vec::new();
    for t in targets {
        if let Some(j) = find_alloc(m, &f.blocks[t].instrs, 0, size, &claimed[t]) {
            uses.push((t, Some(j)));
            continue;
        }
        match (depth < 3)
            .then(|| arm_uses(m, f, preds, claimed, t, size, depth + 1))
            .flatten()
        {
            Some(inner) if inner.iter().any(|(_, j)| j.is_some()) => uses.extend(inner),
            _ => uses.push((t, None)),
        }
    }
    Some(uses)
}

/// Where a reuse token at the end of block `b` goes when nothing there
/// allocates: the block `J` that `b` jumps to, or that every arm of `b`'s
/// `switch` (entered from `b` alone) jumps to, when `J` is entered from
/// nowhere else. Arms that leave the function free the token: they are the
/// second part. A diamond of a branch of an `IO` action that fails (the
/// boxed world token is dropped before the branch and a box is allocated
/// after it, FEAT-1034).
fn join_after(f: &Function, preds: &[Vec<BlockId>], b: usize) -> Option<(usize, Vec<usize>)> {
    match &f.blocks[b].term {
        Terminator::Jump(j, _) => {
            let j = j.0 as usize;
            (preds[j].len() == 1 && j != b).then_some((j, Vec::new()))
        }
        Terminator::Switch { arms, default, .. } => {
            let mut targets: Vec<usize> = arms.iter().map(|a| a.1.0 as usize).collect();
            targets.extend(default.iter().map(|d| d.0 as usize));
            let n = targets.len();
            targets.sort();
            targets.dedup();
            if targets.len() != n || targets.iter().any(|t| preds[*t].len() != 1 || *t == b) {
                return None;
            }
            let mut join = None;
            let mut passing = Vec::new();
            let mut leaving = Vec::new();
            for t in targets {
                match &f.blocks[t].term {
                    Terminator::Jump(j, _) => {
                        let j = j.0 as usize;
                        if join.is_some_and(|x| x != j) {
                            return None;
                        }
                        join = Some(j);
                        passing.push(t);
                    }
                    term if term.successors().is_empty() => leaving.push(t),
                    _ => return None,
                }
            }
            let j = join?;
            let mut from: Vec<usize> = preds[j].iter().map(|p| p.0 as usize).collect();
            from.sort();
            (from == passing && j != b).then_some((j, leaving))
        }
        _ => None,
    }
}

/// The first unclaimed allocation of a non-nullary constructor of `size`
/// bytes in `instrs[from..]`.
fn find_alloc(
    m: &Module,
    instrs: &[Instr],
    from: usize,
    size: usize,
    claimed: &[bool],
) -> Option<usize> {
    instrs
        .iter()
        .enumerate()
        .skip(from)
        .find_map(|(j, ins)| match ins {
            Instr::Let {
                rhs: Rhs::Alloc {
                    ctor, reuse: None, ..
                },
                ..
            } if !claimed[j] => {
                let d = m.ctor(*ctor);
                (!d.fields.is_empty() && d.size() == size).then_some(j)
            }
            _ => None,
        })
}

fn set_reuse(ins: &mut Instr, tok: Var) {
    if let Instr::Let {
        rhs: Rhs::Alloc { reuse, .. },
        ..
    } = ins
    {
        *reuse = Some(tok);
    }
}

/// The variables defined by a projection (or a primitive whose result is
/// borrowed from its argument), in one pass over the function (BUG-0070:
/// asking per variable made it variables × instructions).
fn projections(f: &Function) -> Vec<bool> {
    let mut proj = vec![false; f.var_names.len()];
    for i in f.blocks.iter().flat_map(|b| &b.instrs) {
        if let Instr::Let { var: Some(x), rhs } = i
            && match rhs {
                Rhs::Proj { .. } => true,
                Rhs::Prim(p, _) => p.result_borrowed(),
                _ => false,
            }
        {
            proj[x.0 as usize] = true;
        }
    }
    proj
}

fn fuse(sigs: &Sigs, f: &mut Function) {
    let proj = projections(f);
    for b in &mut f.blocks {
        let mut removed = vec![false; b.instrs.len()];
        for i in 0..b.instrs.len() {
            let Instr::Dup(x) = b.instrs[i] else { continue };
            if removed[i] {
                continue;
            }
            for j in i + 1..b.instrs.len() {
                if removed[j] {
                    continue;
                }
                match &b.instrs[j] {
                    Instr::Drop(y) if *y == x => {
                        removed[i] = true;
                        removed[j] = true;
                        break;
                    }
                    ins => {
                        // A projection may only be fused when adjacent.
                        if proj[x.0 as usize] {
                            break;
                        }
                        if instr_uses(sigs, ins)
                            .iter()
                            .any(|(v, m)| *v == x && *m == Mode::Consume)
                        {
                            break;
                        }
                    }
                }
            }
        }
        let mut k = 0;
        b.instrs.retain(|_| {
            k += 1;
            !removed[k - 1]
        });
    }
}

/// Moves `dup y`, where `y` is a projection of `x`, down to just before the
/// `drop x` / `drop_reuse x` that follows it in the same block, so that the
/// backend sees `dup y..; drop x` and can specialize the drop. A dup is only
/// moved past instructions that do not consume `y` (`y` stays valid through
/// `x` until the drop).
///
/// When `x` is itself a projection of `w` and no `drop x` is found, the dup
/// goes to the `drop w` instead (a field of a field, BUG-0346), past
/// instructions that consume none of `y`, `x` and `w`. A dup whose block
/// drops neither goes on to the blocks that follow in a straight line
/// ([`sink_dups_across`]).
fn sink_dups(sigs: &Sigs, f: &mut Function) {
    let mut parent: HashMap<Var, Var> = HashMap::new();
    for b in &f.blocks {
        for i in &b.instrs {
            if let Instr::Let {
                var: Some(y),
                rhs: Rhs::Proj { obj, .. },
            } = i
            {
                parent.insert(*y, *obj);
            }
        }
    }
    for b in &mut f.blocks {
        let mut i = 0;
        while i < b.instrs.len() {
            let Instr::Dup(y) = b.instrs[i] else {
                i += 1;
                continue;
            };
            let Some(&x) = parent.get(&y) else {
                i += 1;
                continue;
            };
            // Find the drop of x, or else of x's own object (the scan for
            // x may stop past it, where y is consumed after the drop).
            let target = match scan_drop(sigs, &b.instrs, i + 1, y, &[x], &[x]) {
                Scan::Found(j) => Some(j),
                Scan::Blocked | Scan::End => parent.get(&x).and_then(|&w| {
                    match scan_drop(sigs, &b.instrs, i + 1, y, &[x, w], &[w]) {
                        Scan::Found(j) => Some(j),
                        _ => None,
                    }
                }),
            };
            match target {
                // Only dups lie in between: already in place (moving would
                // just swap dups forever).
                Some(j)
                    if b.instrs[i + 1..j]
                        .iter()
                        .all(|x| matches!(x, Instr::Dup(_))) =>
                {
                    i += 1
                }
                Some(j) if j > i + 1 => {
                    let d = b.instrs.remove(i);
                    b.instrs.insert(j - 1, d);
                    // Re-examine the instruction now at i.
                }
                _ => i += 1,
            }
        }
    }
    sink_dups_across(sigs, f, &parent);
}

/// What [`scan_drop`] found.
enum Scan {
    /// The `drop` / `drop_reuse` of a target, at this index.
    Found(usize),
    /// An instruction that consumes `y` or one of its sources first.
    Blocked,
    /// Neither, up to the end of the block.
    End,
}

/// Scans `instrs` from index `from` for the `drop` / `drop_reuse` of one
/// of `targets`, stopping at an instruction that consumes `y` or one of
/// the sources `srcs` it relies on.
fn scan_drop(
    sigs: &Sigs,
    instrs: &[Instr],
    from: usize,
    y: Var,
    srcs: &[Var],
    targets: &[Var],
) -> Scan {
    for (j, ins) in instrs.iter().enumerate().skip(from) {
        let dropped = match ins {
            Instr::Drop(v)
            | Instr::Let {
                rhs: Rhs::DropReuse(v),
                ..
            } => Some(*v),
            _ => None,
        };
        if dropped.is_some_and(|v| targets.contains(&v)) {
            return Scan::Found(j);
        }
        if instr_uses(sigs, ins)
            .iter()
            .any(|(v, m)| (*v == y || srcs.contains(v)) && *m == Mode::Consume)
        {
            return Scan::Blocked;
        }
    }
    Scan::End
}

/// How many blocks a dup may move down (BUG-0346).
const SINK_HOPS: usize = 4;

/// Moves `dup y` (`y` a projection of `x`, maybe of a projection `x` of
/// `w`) whose block drops neither `x` nor `w` down to just before the first
/// such drop in the blocks that follow it in a straight line: each the only
/// successor of the one before (a `jump`, or a `switch` whose arms all go
/// there, as a match of a single constructor does) and entered from it
/// alone, never the entry (BUG-0346). As in one block, the dup only moves
/// past instructions and terminators that consume none of `y`, `x` and
/// `w`, so `y` stays valid; the blocks it enters are dominated by its own,
/// so `y` is defined there. The backend then sees the dup next to the drop
/// and specializes it (04-memory-model.md §2.1).
fn sink_dups_across(sigs: &Sigs, f: &mut Function, parent: &HashMap<Var, Var>) {
    let preds = f.predecessors();
    // (block, index) of a dup, and (block, index) of the drop it goes before.
    let mut moves: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (i, ins) in b.instrs.iter().enumerate() {
            let Instr::Dup(y) = *ins else { continue };
            let Some(&x) = parent.get(&y) else { continue };
            let srcs: Vec<Var> = std::iter::once(x).chain(parent.get(&x).copied()).collect();
            if !matches!(
                scan_drop(sigs, &b.instrs, i + 1, y, &srcs, &srcs),
                Scan::End
            ) {
                continue;
            }
            let mut at = bi;
            for _ in 0..SINK_HOPS {
                let term = &f.blocks[at].term;
                if term_uses(sigs, term)
                    .iter()
                    .any(|(v, m)| (*v == y || srcs.contains(v)) && *m == Mode::Consume)
                {
                    break;
                }
                let succs = term.successors();
                let Some(&t) = succs.first() else { break };
                let ti = t.0 as usize;
                if ti == 0 || succs.iter().any(|s| *s != t) || preds[ti] != [BlockId(at as u32)] {
                    break;
                }
                match scan_drop(sigs, &f.blocks[ti].instrs, 0, y, &srcs, &srcs) {
                    Scan::Found(j) => {
                        moves.push((bi, i, ti, j));
                        break;
                    }
                    Scan::Blocked => break,
                    Scan::End => at = ti,
                }
            }
        }
    }
    if moves.is_empty() {
        return;
    }
    let n = f.blocks.len();
    let mut removed: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut inserted: Vec<Vec<(usize, Instr)>> = vec![Vec::new(); n];
    for (bi, i, ti, j) in moves {
        inserted[ti].push((j, f.blocks[bi].instrs[i].clone()));
        removed[bi].push(i);
    }
    for (b, (gone, mut new)) in f.blocks.iter_mut().zip(removed.into_iter().zip(inserted)) {
        if gone.is_empty() && new.is_empty() {
            continue;
        }
        // Stable: dups going before the same drop keep their order.
        new.sort_by_key(|(j, _)| *j);
        let mut new = new.into_iter().peekable();
        let old = std::mem::take(&mut b.instrs);
        for (k, ins) in old.into_iter().enumerate() {
            while let Some((_, d)) = new.next_if(|(j, _)| *j == k) {
                b.instrs.push(d);
            }
            if !gone.contains(&k) {
                b.instrs.push(ins);
            }
        }
    }
}
