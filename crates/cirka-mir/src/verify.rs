//! MIR verifier (06-ir.md §2.3): types, scopes and ownership.
//!
//! Ownership is checked by a forward data-flow analysis over basic blocks.
//! Every pointer variable carries an *owned count* (how many references the
//! function currently owns through it). Borrowed variables (borrowed
//! parameters, `proj` / `array_get` results) are usable while their source
//! is alive; consuming them requires a preceding `dup`.
//!
//! - owned references must be consumed exactly once on every path
//!   (`ret`, owned call argument, constructor field, `drop`, ...),
//! - consumed variables must not be used again,
//! - borrowed variables must not be consumed without `dup`,
//! - reuse tokens are used by at most one `alloc` of the same size,
//! - a variable is used only where it is defined on every path from the
//!   entry (BUG-0147): the entry state of a join is the intersection of
//!   the defined sets of its incoming paths,
//! - a `jump` does not redefine a block parameter that is still owned (a
//!   loop that never consumes the old value; BUG-0271),
//! - `let _` does not discard an owned result (BUG-0272).
//!
//! Static objects ([`Function::static_vars`]: constructors without fields,
//! string constants and block parameters that only receive them) are
//! immortal: like constants, they may be used and consumed any number of
//! times, and need no `drop` (FEAT-0089).
//!
//! The cost is about linear in the size of a function (BUG-0281): the
//! owned counts are a persistent map (`varmap::VarMap`, keyed by the
//! variables' ranks in the order of definitions, `def_order`), so a state
//! is copied in O(1), an instruction changes O(log n) nodes, a join visits
//! only what the two states do not share, and the held references of a
//! raising point are found without visiting the uncounted variables. The
//! join and the block that dropped a variable, which only the message of
//! a use of an undefined variable needs, are tracked only in a second
//! pass that runs when the first one finds such a use (`run`).

use crate::ir::*;
use cirka_diagnostics::Diagnostic;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use varmap::VarMap;

#[cfg(test)]
mod reference;
#[cfg(test)]
mod tests;
mod varmap;

/// Verifies a whole module; returns all errors found.
pub fn verify_module(m: &Module) -> Vec<Diagnostic> {
    let mut errs = check_module(m);
    // In this crate's tests, every module verified is also verified by
    // the reference copy of the old verifier (BUG-0281).
    #[cfg(test)]
    tests::assert_same_diagnostics(m, &errs);
    errs.extend(check_unforced(m));
    errs
}

/// Every global that Core → MIR used without `force` (`Module::unforced`)
/// is a static constructor object (BUG-0339): the backends make those from
/// [`Module::static_globals`] after every MIR pass, and a CAF used so would
/// be used unevaluated, which breaks memory safety. Linear in the globals.
fn check_unforced(m: &Module) -> Vec<Diagnostic> {
    if m.unforced.is_empty() {
        return Vec::new();
    }
    let made = m.static_globals();
    m.unforced
        .iter()
        .filter(|g| !made.contains_key(g.as_str()))
        .map(|g| {
            Diagnostic::error(format!(
                "global `{g}` is used without `force`, but it is not a static constructor object"
            ))
            .with_code("M0104")
        })
        .collect()
}

fn check_module(m: &Module) -> Vec<Diagnostic> {
    let mut errs = Vec::new();
    let sigs: HashMap<&str, &Function> = m.funcs.iter().map(|f| (f.name.as_str(), f)).collect();
    if sigs.len() != m.funcs.len() {
        errs.push(Diagnostic::error("duplicate function names").with_code("M0100"));
    }
    for g in &m.globals {
        match sigs.get(g.init.as_str()) {
            Some(f) if f.params.is_empty() && f.results() == [Ty::Ptr] => {}
            _ => errs.push(
                Diagnostic::error(format!(
                    "global `{}`: initializer `{}` must be a function with no parameters returning ptr",
                    g.name, g.init
                ))
                .with_code("M0101"),
            ),
        }
    }
    for e in &m.externs {
        if let Err(msg) = extern_shape(m, e, &sigs) {
            errs.push(Diagnostic::error(format!("extern `{}`: {msg}", e.name)).with_code("M0102"));
        }
    }
    for (what, msg) in m.ctypes().check_decls() {
        errs.push(Diagnostic::error(format!("{what}: {msg}")).with_code("M0102"));
    }
    let uses: Vec<cirka_core::ctype::LinkUse<'_>> = m
        .externs
        .iter()
        .map(|e| cirka_core::ctype::LinkUse {
            name: &e.name,
            symbol: e.symbol(),
            kind: &e.kind,
            sig: e.c_sig.as_ref(),
        })
        .collect();
    for (what, msg) in cirka_core::ctype::check_links(&uses) {
        errs.push(Diagnostic::error(format!("{what}: {msg}")).with_code("M0102"));
    }
    // The C entry of an export calls its handler with the C arguments
    // (08-ffi.md §10), as a callback's trampoline does without the
    // environment.
    for x in &m.exports {
        use cirka_core::{CTy, CType, ExternKind};
        let rep = |c: &CType| match c {
            CType::Scalar(s) if s.is_float() => Ty::F64,
            _ => Ty::I64,
        };
        let sig = &x.c_sig;
        let agg_ret = sig.ret.is_agg();
        let mut params = Vec::new();
        if agg_ret {
            params.push(Ty::I64);
        }
        params.extend(sig.params.iter().map(rep));
        let res = match &sig.ret {
            CType::Scalar(CTy::Void) => Ty::I64,
            _ if agg_ret => Ty::I64,
            r => rep(r),
        };
        let ok = m.ctypes().check_sig(sig, &ExternKind::Call).is_ok()
            && sig.variadic.is_none()
            && sigs
                .get(x.handler.as_str())
                .is_some_and(|f| f.param_tys() == params && f.results() == [res]);
        if !ok {
            errs.push(
                Diagnostic::error(format!(
                    "export `{}`: handler `{}` must take ({}) and return {res}",
                    x.symbol,
                    x.handler,
                    params
                        .iter()
                        .map(|t| t.name())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .with_code("M0103"),
            );
        }
    }
    if let Some(h) = &m.uncaught_hook {
        // The runtime calls it with an exception and ends the program
        // with its result (05-runtime.md §6.5).
        match sigs.get(h.as_str()) {
            Some(f) if f.param_tys() == [Ty::Ptr] && f.results() == [Ty::I64] => {}
            _ => errs.push(
                Diagnostic::error(format!(
                    "uncaught-exception hook `{h}` must be a function taking ptr and returning i64"
                ))
                .with_code("M0103"),
            ),
        }
    }
    let unwinding = m.catches();
    for f in &m.funcs {
        let mut v = FnVerifier::new(m, f, &sigs);
        v.unwinding = unwinding;
        v.run();
        errs.extend(v.errs);
    }
    errs
}

/// The owned references `f` (a verified function of `m`) holds at each
/// instruction marked in `points` (by block and instruction): before the
/// instruction for [`Point::Before`], after it took its operands and before
/// it defines its results for [`Point::After`] (`unwind::cleanups`).
///
/// [`Point::Before`]: crate::unwind::Point::Before
/// [`Point::After`]: crate::unwind::Point::After
pub fn owned_at(
    m: &Module,
    f: &Function,
    points: &[Vec<crate::unwind::Point>],
) -> crate::unwind::Cleanups {
    let sigs: HashMap<&str, &Function> = m.funcs.iter().map(|g| (g.name.as_str(), g)).collect();
    let mut v = FnVerifier::new(m, f, &sigs);
    v.points = points;
    v.unwinding = true;
    v.run();
    #[cfg(test)]
    tests::assert_same_owned_at(m, f, points, &v.held);
    v.held
}

/// The MIR types of an extern agree with its C signature and kind
/// (08-ffi.md §7.2): `i64` for integers, pointers and the addresses of
/// aggregates, `f64` for floating point, no result for `void` and for an
/// aggregate result (written to the address before the arguments).
fn extern_shape(m: &Module, e: &ExternDecl, sigs: &HashMap<&str, &Function>) -> Result<(), String> {
    use cirka_core::{CTy, CType, ExternKind};
    let rep = |c: &CType| match c {
        CType::Scalar(s) if s.is_float() => Ty::F64,
        _ => Ty::I64,
    };
    if e.link.is_some() && e.c_sig.is_none() && e.kind != ExternKind::Addr {
        return Err("a link name needs a C signature".into());
    }
    let sig = match (&e.kind, &e.c_sig) {
        (ExternKind::Call, None) => return Ok(()),
        (ExternKind::Addr, sig) => {
            if let Some(s) = sig {
                m.ctypes().check_sig(s, &e.kind)?;
            }
            if !e.params.is_empty() || e.ret != Some(Ty::I64) {
                return Err("an address takes no parameters and is i64".into());
            }
            return Ok(());
        }
        (_, None) => return Err("needs a C signature".into()),
        (_, Some(s)) => s,
    };
    m.ctypes().check_sig(sig, &e.kind)?;
    let agg_ret = sig.ret.is_agg();
    let ret = match &sig.ret {
        CType::Scalar(CTy::Void) => None,
        _ if agg_ret => None,
        r => Some(rep(r)),
    };
    let mut want = Vec::new();
    if e.kind == ExternKind::Dynamic {
        want.push(Ty::I64);
    }
    if agg_ret {
        want.push(Ty::I64);
    }
    want.extend(sig.params.iter().map(rep));
    if let ExternKind::Callback(h) = &e.kind {
        if e.params != [(Ty::Ptr, Own::Owned)] || e.ret != Some(Ty::I64) {
            return Err("a callback takes its environment (ptr @owned) and is i64".into());
        }
        let Some(f) = sigs.get(h.as_str()) else {
            return Err(format!("unknown handler `{h}`"));
        };
        let mut params = vec![Ty::Ptr];
        params.extend(want);
        let res = ret.unwrap_or(Ty::I64);
        if f.param_tys() != params || f.results() != [res] {
            return Err(format!(
                "handler `{h}` must take ({}) and return {res}",
                params
                    .iter()
                    .map(|t| t.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        return Ok(());
    }
    let have: Vec<Ty> = e.params.iter().map(|p| p.0).collect();
    if have != want || e.ret != ret {
        return Err("does not match its C signature".into());
    }
    Ok(())
}

/// `i64` or `(ptr, i64)`.
/// `(t1, .., tn)`: the results of a function returning a tuple (n >= 1).
fn show_tuple(tys: &[Ty]) -> String {
    let v: Vec<&str> = tys.iter().map(|t| t.name()).collect();
    format!("({})", v.join(", "))
}

/// The results of `f` as its signature writes them.
fn show_results(f: &Function) -> String {
    if f.is_multi() {
        show_tuple(&f.rets)
    } else {
        f.ret.to_string()
    }
}

/// What a call needs to know of the callee.
struct CallSig {
    tys: Vec<Ty>,
    owns: Vec<Own>,
    /// The result types: one, or the elements of the tuple.
    rets: Vec<Ty>,
    /// Whether the results are a tuple (`-> (t1, .., tn)`, n >= 1).
    multi: bool,
    shown: String,
}

/// Renders verifier errors to a single string (for tests and ICE reports).
pub fn render_errors(errs: &[Diagnostic]) -> String {
    let sm = cirka_diagnostics::SourceMap::new();
    errs.iter()
        .map(|d| cirka_diagnostics::render(d, &sm, cirka_diagnostics::Style::Plain))
        .collect()
}

#[derive(Clone)]
struct State {
    /// Defined variables and their owned counts.
    vars: VarMap,
    /// Variables known to hold a given constructor, keyed as `vars`; the
    /// value is an index into `FnVerifier::ctors`. An edge into a block
    /// entered from its source alone keeps it (`FnVerifier::carries`,
    /// ADR-424); every other edge clears it. Persistent like `vars`, so a
    /// long chain of such blocks copies nothing.
    known: VarMap,
    /// Variables dropped from `vars` at a join because one path into it
    /// does not define them: the join block and that predecessor (block
    /// indices), for the diagnostic of a later use (BUG-0147). Empty
    /// unless `FnVerifier::track_partial`.
    partial: BTreeMap<Var, (usize, usize)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Origin {
    Scalar,
    /// Owned pointer (params @owned, results of allocating instructions).
    Owned,
    /// Borrowed parameter: alive for the whole function.
    BorrowedParam,
    /// Borrowed from another variable (`proj`, `array_get`).
    BorrowedFrom(Var),
    /// Reuse token from `drop_reuse`.
    Token,
    /// Static immortal object (no reference count).
    Static,
}

struct FnVerifier<'a> {
    m: &'a Module,
    f: &'a Function,
    sigs: &'a HashMap<&'a str, &'a Function>,
    origin: Vec<Origin>,
    /// Size in bytes of a reuse token (0 = unknown).
    token_size: HashMap<Var, usize>,
    errs: Vec<Diagnostic>,
    cur_block: usize,
    /// The raising positions whose ownership state to record (FEAT-0040,
    /// `unwind::cleanups`), by block and instruction; empty when only
    /// verifying.
    points: &'a [Vec<crate::unwind::Point>],
    cur_instr: usize,
    held: crate::unwind::Cleanups,
    /// Whether the program unwinds exceptions (`Module::catches`): `panic`
    /// then raises, and must not hold anything either (06-ir.md §2.5).
    unwinding: bool,
    /// The number of distinct predecessors of each block.
    npreds: Vec<usize>,
    /// The constructors of `State::known`, by index, and their indices.
    ctors: Vec<CtorRef>,
    ctor_ids: HashMap<CtorRef, u32>,
    /// The rank of each block in a reverse post-order (`reverse_post_order`).
    block_rank: Vec<usize>,
    /// The key of each variable in `State::vars`: its rank in the order of
    /// the definitions (the parameters, then the blocks in reverse
    /// post-order), so that the variables a region defines come after
    /// those of the blocks that dominate it (06-ir.md §2.3.1).
    key: Vec<u32>,
    /// The variable of each key.
    var_of: Vec<Var>,
    /// Whether `State::partial` is tracked (the second pass of `run`).
    track_partial: bool,
    /// Whether a variable was used where it is not defined.
    undefined_use: bool,
}

impl<'a> FnVerifier<'a> {
    fn new(m: &'a Module, f: &'a Function, sigs: &'a HashMap<&'a str, &'a Function>) -> Self {
        let mut origin = vec![Origin::Scalar; f.var_names.len()];
        for p in &f.params {
            if f.ty(p.var).is_ptr() {
                origin[p.var.0 as usize] = match p.own {
                    Own::Owned => Origin::Owned,
                    Own::Borrowed => Origin::BorrowedParam,
                };
            }
        }
        for b in &f.blocks {
            for p in &b.params {
                if f.ty(*p).is_ptr() {
                    origin[p.0 as usize] = Origin::Owned;
                }
            }
            for ins in &b.instrs {
                if let Instr::Let { var: Some(v), rhs } = ins
                    && f.ty(*v).is_ptr()
                {
                    origin[v.0 as usize] = match rhs {
                        Rhs::Proj { obj, .. } => Origin::BorrowedFrom(*obj),
                        Rhs::Prim(p, args) if p.result_borrowed() => match args.first() {
                            Some(Operand::Var(o)) => Origin::BorrowedFrom(*o),
                            _ => Origin::Owned,
                        },
                        Rhs::DropReuse(_) => Origin::Token,
                        _ => Origin::Owned,
                    };
                }
                let multi: &[Var] = match ins {
                    Instr::LetMulti { vars, .. } => vars,
                    Instr::Catch { vars, .. } => vars,
                    _ => &[],
                };
                for v in multi {
                    if f.ty(*v).is_ptr() {
                        origin[v.0 as usize] = Origin::Owned;
                    }
                }
            }
        }
        for (v, s) in f.static_vars(|c| m.fieldless(c)).into_iter().enumerate() {
            if s {
                origin[v] = Origin::Static;
            }
        }
        // As `Function::predecessors`, without its cost per edge: the
        // successors of a block come one after the other, so a block is
        // counted once per predecessor.
        let n = f.blocks.len();
        let mut npreds = vec![0usize; n];
        let mut last = vec![usize::MAX; n];
        for (i, b) in f.blocks.iter().enumerate() {
            for s in b.term.successors() {
                let s = s.0 as usize;
                if s < n && last[s] != i {
                    last[s] = i;
                    npreds[s] += 1;
                }
            }
        }
        let block_rank = reverse_post_order(f);
        let (key, var_of) = def_order(f, &block_rank);
        FnVerifier {
            m,
            f,
            sigs,
            origin,
            token_size: HashMap::new(),
            errs: Vec::new(),
            cur_block: 0,
            points: &[],
            cur_instr: 0,
            held: HashMap::new(),
            unwinding: false,
            npreds,
            ctors: Vec::new(),
            ctor_ids: HashMap::new(),
            block_rank,
            key,
            var_of,
            track_partial: false,
            undefined_use: false,
        }
    }

    /// Records the owned references of `st` at the current instruction if
    /// it is a raising position of kind `when`.
    fn record(&mut self, st: &State, when: crate::unwind::Point) {
        let at = self
            .points
            .get(self.cur_block)
            .and_then(|b| b.get(self.cur_instr));
        if at != Some(&when) {
            return;
        }
        let (origin, var_of) = (&self.origin, &self.var_of);
        let mut held: Vec<crate::unwind::Held> = Vec::new();
        st.vars.for_each_held(|k, count| {
            let v = var_of[k as usize];
            held.push(crate::unwind::Held {
                var: v,
                count,
                token: origin[v.0 as usize] == Origin::Token,
            })
        });
        held.sort_by_key(|h| h.var);
        if !held.is_empty() {
            self.held.insert((self.cur_block, self.cur_instr), held);
        }
    }

    /// The key of `v` in `State::vars`.
    fn key(&self, v: Var) -> u32 {
        self.key[v.0 as usize]
    }

    fn name(&self, v: Var) -> &str {
        self.f.var_name(v)
    }

    /// Records that `v` holds the constructor `c`.
    fn learn(&mut self, st: &mut State, v: Var, c: CtorRef) {
        let next = self.ctors.len() as u32;
        let id = *self.ctor_ids.entry(c).or_insert(next);
        if id == next {
            self.ctors.push(c);
        }
        st.known.insert(self.key(v), id);
    }

    /// The constructor `v` is known to hold.
    fn known(&self, st: &State, v: Var) -> Option<CtorRef> {
        st.known.get(self.key(v)).map(|i| self.ctors[i as usize])
    }

    /// Whether the constructors known at the end of the current block stay
    /// known on its edge to `b` (ADR-424, 06-ir.md §2.3): `b` is entered
    /// from the current block alone, and is neither that block nor the
    /// entry. A variable is defined once and `b` is entered only from
    /// here, so what holds at the end of this block holds at the start of
    /// `b`; a join (a loop header among them) starts with nothing known.
    fn carries(&self, b: BlockId) -> bool {
        let b = b.0 as usize;
        b != self.cur_block && b != 0 && self.npreds.get(b) == Some(&1)
    }

    fn error(&mut self, msg: impl Into<String>) {
        let label = self
            .f
            .blocks
            .get(self.cur_block)
            .map(|b| b.label.as_str())
            .unwrap_or("?");
        let d = Diagnostic::error(format!(
            "in function `{}`, block `{}`: {}",
            self.f.name,
            label,
            msg.into()
        ))
        .with_code("M0100");
        if !self.errs.contains(&d) {
            self.errs.push(d);
        }
    }

    fn run(&mut self) {
        self.pass();
        if self.undefined_use {
            // The message of a use of an undefined variable names the join
            // that dropped it (`State::partial`), which the first pass does
            // not track. The second pass repeats the first exactly, with
            // `partial`; nothing else depends on it.
            self.errs.clear();
            self.held.clear();
            self.token_size.clear();
            self.track_partial = true;
            self.pass();
        }
    }

    fn pass(&mut self) {
        let f = self.f;
        // Each pass starts afresh: the first errors name the entry block.
        self.cur_block = 0;
        self.cur_instr = 0;
        if f.blocks.is_empty() {
            self.error("function has no blocks");
            return;
        }
        if !f.blocks[0].params.is_empty() {
            self.error("the entry block must not have parameters");
        }
        // Each variable defined once.
        let mut defs = vec![0u32; f.var_names.len()];
        for p in &f.params {
            defs[p.var.0 as usize] += 1;
        }
        for b in &f.blocks {
            for p in &b.params {
                defs[p.0 as usize] += 1;
            }
            for ins in &b.instrs {
                for v in ins.defs() {
                    defs[v.0 as usize] += 1;
                }
            }
        }
        for (i, d) in defs.iter().enumerate() {
            if *d > 1 {
                self.error(format!(
                    "variable `{}` is defined {} times",
                    f.var_names[i], d
                ));
            }
        }

        let mut entry = State {
            vars: VarMap::default(),
            known: VarMap::default(),
            partial: BTreeMap::new(),
        };
        for p in &f.params {
            let owned = matches!(self.origin[p.var.0 as usize], Origin::Owned) as u32;
            entry.vars.insert(self.key(p.var), owned);
        }
        let n = f.blocks.len();
        // Blocks are processed in reverse post-order, so a join is
        // processed after all its forward predecessors; a block is
        // processed again only when a later path narrows its entry state
        // (a back edge), which happens a bounded number of times.
        let rank = self.block_rank.clone();
        let mut states: Vec<Option<State>> = vec![None; n];
        // The predecessor whose path first reached each block.
        let mut first = vec![0usize; n];
        states[0] = Some(entry);
        let mut work: BTreeSet<(usize, usize)> = BTreeSet::new();
        work.insert((rank[0], 0));
        while let Some((_, bi)) = work.pop_first() {
            self.cur_block = bi;
            let mut st = states[bi].clone().unwrap();
            for (ii, ins) in f.blocks[bi].instrs.iter().enumerate() {
                self.cur_instr = ii;
                self.instr(&mut st, ins);
            }
            let outs = self.term(&mut st, &f.blocks[bi].term);
            for (succ, out) in outs {
                let si = succ.0 as usize;
                if si >= n {
                    continue;
                }
                match states[si].take() {
                    None => {
                        states[si] = Some(out);
                        first[si] = bi;
                        work.insert((rank[si], si));
                    }
                    Some(mut prev) => {
                        if self.join(&mut prev, &out, bi, si, first[si]) {
                            work.insert((rank[si], si));
                        }
                        states[si] = Some(prev);
                    }
                }
            }
        }
    }

    /// Merges the state `out` that block `from` passes to block `to` into
    /// the entry state `prev` of `to`. Owned counts must agree; a variable
    /// that `out` does not define is no longer defined at `to` (BUG-0147).
    /// Returns whether `prev` narrowed, so that `to` must be processed
    /// again. `first` is the predecessor whose path first reached `to`.
    fn join(
        &mut self,
        prev: &mut State,
        out: &State,
        from: usize,
        to: usize,
        first: usize,
    ) -> bool {
        let old = prev.vars.clone();
        // Removes the variables with count 0 that `out` does not define,
        // visiting only what `prev` and `out` do not share.
        let meet = prev.vars.meet(&out.vars);
        if meet.differs {
            // An error: as before BUG-0281, on the whole maps.
            let label = self.f.blocks[to].label.clone();
            let var_of = &self.var_of;
            let by_var = |m: &VarMap| -> BTreeMap<Var, u32> {
                m.entries()
                    .into_iter()
                    .map(|(k, c)| (var_of[k as usize], c))
                    .collect()
            };
            let (a, b) = (by_var(&old), by_var(&out.vars));
            let mut diffs = Vec::new();
            for v in a.keys().chain(b.keys()) {
                let x = a.get(v).copied().unwrap_or(0);
                let y = b.get(v).copied().unwrap_or(0);
                if x != y && !diffs.contains(v) {
                    diffs.push(*v);
                }
            }
            let names: Vec<String> = diffs
                .iter()
                .map(|v| format!("`{}`", self.name(*v)))
                .collect();
            if !names.is_empty() {
                self.error(format!(
                    "ownership of {} differs between predecessors of block `{label}`",
                    names.join(", ")
                ));
            }
        }
        // Owned variables that differ were reported above; they stay, so
        // that one error does not cascade into undefined uses.
        let mut changed = meet.removed;
        if self.track_partial {
            let mut gone = Vec::new();
            old.for_each(|k, c| {
                if c == 0 && !out.vars.contains(k) {
                    gone.push(k);
                }
            });
            for k in gone {
                prev.partial.insert(self.var_of[k as usize], (to, from));
            }
        }
        // Keeps the constructors `out` knows too. Only a block entered from
        // one block has any, and it gets the same ones each time.
        let mut gone = Vec::new();
        prev.known.for_each(|k, c| {
            if out.known.get(k) != Some(c) {
                gone.push(k);
            }
        });
        changed |= !gone.is_empty();
        for k in gone {
            prev.known.remove(k);
        }
        if self.track_partial {
            for (v, w) in &out.partial {
                if !prev.vars.contains(self.key(*v)) {
                    prev.partial.entry(*v).or_insert(*w);
                }
            }
            // A variable that `from` defines but `to` never had: missing
            // since the first path. Recorded for the diagnostic only; the
            // state does not change.
            let mut missing = Vec::new();
            out.vars.for_each(|k, _| {
                if !prev.vars.contains(k) {
                    missing.push(k);
                }
            });
            for k in missing {
                prev.partial
                    .entry(self.var_of[k as usize])
                    .or_insert((to, first));
            }
        }
        changed
    }

    fn alive(&self, st: &State, v: Var, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        match st.vars.get(self.key(v)) {
            None => false,
            Some(c) if c > 0 => true,
            Some(_) => match self.origin[v.0 as usize] {
                Origin::Scalar | Origin::BorrowedParam | Origin::Static => true,
                Origin::BorrowedFrom(p) => self.alive(st, p, depth + 1),
                Origin::Owned | Origin::Token => false,
            },
        }
    }

    fn check_defined(&mut self, st: &State, v: Var) -> bool {
        if st.vars.contains(self.key(v)) {
            return true;
        }
        if !self.track_partial {
            // `run` runs a second pass for the message.
            self.undefined_use = true;
            return false;
        }
        match st.partial.get(&v) {
            Some(&(join, pred)) => {
                let (join, pred) = (
                    self.f.blocks[join].label.clone(),
                    self.f.blocks[pred].label.clone(),
                );
                self.error(format!(
                    "use of `{}`, which is not defined on every path into block `{join}` (not on the path from block `{pred}`)",
                    self.name(v)
                ));
            }
            None => self.error(format!("use of undefined variable `{}`", self.name(v))),
        }
        false
    }

    /// A non-consuming use.
    fn borrow(&mut self, st: &State, v: Var) {
        if !self.check_defined(st, v) {
            return;
        }
        if self.f.ty(v).is_ptr() && !self.alive(st, v, 0) {
            match self.origin[v.0 as usize] {
                Origin::BorrowedFrom(p) => {
                    let pn = self.name(p).to_string();
                    self.error(format!(
                        "use of `{}` after its source `{pn}` was consumed",
                        self.name(v)
                    ))
                }
                _ => self.error(format!("use of consumed variable `{}`", self.name(v))),
            }
        }
    }

    /// A consuming use.
    fn consume(&mut self, st: &mut State, v: Var) {
        if !self.check_defined(st, v) {
            return;
        }
        if !self.f.ty(v).is_ptr() || matches!(self.origin[v.0 as usize], Origin::Static) {
            return;
        }
        let k = self.key(v);
        let c = st.vars.get(k).unwrap();
        if c > 0 {
            st.vars.insert(k, c - 1);
            return;
        }
        match self.origin[v.0 as usize] {
            Origin::BorrowedParam | Origin::BorrowedFrom(_) => self.error(format!(
                "borrowed variable `{}` is consumed without `dup`",
                self.name(v)
            )),
            _ => self.error(format!(
                "variable `{}` is consumed more than once (double drop or use after free)",
                self.name(v)
            )),
        }
    }

    fn operand(&mut self, st: &mut State, o: &Operand, expect: Option<Ty>, consume: bool) {
        let ty = match o {
            Operand::Var(v) => {
                if consume {
                    self.consume(st, *v);
                } else {
                    self.borrow(st, *v);
                }
                self.f.ty(*v)
            }
            Operand::Const(c) => c.ty(),
        };
        if let Some(e) = expect
            && e != ty
        {
            let what = match o {
                Operand::Var(v) => format!("`{}`", self.name(*v)),
                Operand::Const(c) => crate::print::print_const(c),
            };
            self.error(format!("type mismatch: {what} has type {ty}, expected {e}"));
        }
    }

    fn define(&mut self, st: &mut State, v: Var) {
        let owned = match self.origin[v.0 as usize] {
            Origin::Owned | Origin::Token => 1,
            _ => 0,
        };
        st.vars.insert(self.key(v), owned);
        st.partial.remove(&v);
    }

    fn args(&mut self, st: &mut State, args: &[Operand], tys: &[Ty], owns: &[Own]) {
        // Borrowed arguments are checked first: they must be alive at the
        // call even when the same variable is also passed owned.
        for (i, a) in args.iter().enumerate() {
            if owns.get(i) == Some(&Own::Borrowed) {
                self.operand(st, a, tys.get(i).copied(), false);
            }
        }
        for (i, a) in args.iter().enumerate() {
            if owns.get(i) != Some(&Own::Borrowed) {
                self.operand(st, a, tys.get(i).copied(), true);
            }
        }
    }

    /// Parameter types, ownership and result types of a known function.
    fn call_sig(&mut self, func: &str) -> Option<CallSig> {
        match self.sigs.get(func) {
            Some(g) => Some(CallSig {
                tys: g.param_tys(),
                owns: g.params.iter().map(|p| p.own).collect(),
                rets: g.results().to_vec(),
                multi: g.is_multi(),
                shown: show_results(g),
            }),
            None => {
                self.error(format!("call to unknown function `{func}`"));
                None
            }
        }
    }

    fn instr(&mut self, st: &mut State, ins: &Instr) {
        let f = self.f;
        self.record(st, crate::unwind::Point::Before);
        match ins {
            Instr::Dup(v) => {
                self.borrow(st, *v);
                if matches!(self.origin[v.0 as usize], Origin::Token) {
                    self.error(format!("`dup` of reuse token `{}`", self.name(*v)));
                }
                let k = self.key(*v);
                if let Some(c) = st.vars.get(k)
                    && !matches!(self.origin[v.0 as usize], Origin::Static)
                {
                    st.vars.insert(k, c + 1);
                }
            }
            Instr::Drop(v) => self.consume(st, *v),
            Instr::Catch { vars, clo, args } => {
                if args.is_empty() || args.len() > MAX_CLOSURE_ARITY {
                    self.error(format!(
                        "`catch apply` takes 1 to {MAX_CLOSURE_ARITY} arguments"
                    ));
                }
                self.operand(st, &Operand::Var(*clo), Some(Ty::Ptr), true);
                let tys = vec![Ty::Ptr; args.len()];
                let owns = vec![Own::Owned; args.len()];
                self.args(st, args, &tys, &owns);
                for (v, t) in vars.iter().zip([Ty::I64, Ty::Ptr]) {
                    if f.ty(*v) != t {
                        self.error(format!(
                            "`{}` is declared {} but `catch apply` binds {t} there",
                            self.name(*v),
                            f.ty(*v)
                        ));
                    }
                }
                for v in vars {
                    self.define(st, *v);
                }
            }
            Instr::LetMulti { vars, func, args } => {
                if let Some(CallSig {
                    tys,
                    owns,
                    rets,
                    multi,
                    ..
                }) = self.call_sig(func)
                {
                    if args.len() != tys.len() {
                        self.error(format!(
                            "`{func}` expects {} arguments, got {}",
                            tys.len(),
                            args.len()
                        ));
                    }
                    self.args(st, args, &tys, &owns);
                    self.record(st, crate::unwind::Point::After);
                    if !multi {
                        self.error(format!(
                            "`{func}` returns a single value; bind it with `let x = call`"
                        ));
                    } else if vars.len() != rets.len() {
                        self.error(format!(
                            "`{func}` returns {} values, but {} variables are bound",
                            rets.len(),
                            vars.len()
                        ));
                    }
                    for (v, t) in vars.iter().zip(&rets) {
                        if f.ty(*v) != *t {
                            self.error(format!(
                                "`{}` is declared {} but the value has type {t}",
                                self.name(*v),
                                f.ty(*v)
                            ));
                        }
                    }
                }
                if vars.is_empty() {
                    self.error("`let (..) = call` needs at least one variable");
                }
                for v in vars {
                    self.define(st, *v);
                }
            }
            Instr::Set {
                obj,
                ctor,
                field,
                val,
            } => {
                let fty = self.m.ctor(*ctor).fields[*field as usize].ty;
                if st.vars.get(self.key(*obj)).unwrap_or(0) == 0 {
                    self.error(format!(
                        "`set` needs an owned object, but `{}` is not owned here",
                        self.name(*obj)
                    ));
                }
                self.operand(st, val, Some(fty), true);
            }
            Instr::Let { var, rhs } => {
                let result_ty = self.rhs(st, rhs, *var);
                self.record(st, crate::unwind::Point::After);
                match (var, result_ty) {
                    (Some(v), Some(t)) => {
                        if f.ty(*v) != t {
                            self.error(format!(
                                "`{}` is declared {} but the value has type {t}",
                                self.name(*v),
                                f.ty(*v)
                            ));
                        }
                    }
                    (Some(v), None) => self.error(format!(
                        "`{}` is bound to a call returning void",
                        self.name(*v)
                    )),
                    // Nothing can drop an owned result that `let _`
                    // discards (BUG-0272).
                    (None, Some(Ty::Ptr)) if discards_owned(self.m, rhs) => self.error(
                        "`let _` discards an owned result, which is never dropped (missing drop / leak)",
                    ),
                    (None, _) => {}
                }
                if let Some(v) = var {
                    self.define(st, *v);
                    if let Rhs::Proj { obj, ctor, .. } = rhs {
                        self.learn(st, *obj, *ctor);
                    }
                    if let Rhs::Alloc { ctor, .. } = rhs {
                        self.learn(st, *v, *ctor);
                    }
                }
            }
        }
    }

    /// Checks a right-hand side and returns its type (None = void).
    fn rhs(&mut self, st: &mut State, rhs: &Rhs, var: Option<Var>) -> Option<Ty> {
        let m = self.m;
        match rhs {
            Rhs::Lit(c) => Some(c.ty()),
            Rhs::Prim(p, args) => {
                let (ptys, ret) = p.signature();
                if args.len() != ptys.len() {
                    self.error(format!(
                        "primitive `{}` expects {} arguments, got {}",
                        p.name(),
                        ptys.len(),
                        args.len()
                    ));
                }
                for (i, a) in args.iter().enumerate() {
                    if !p.consumes().contains(&i) {
                        self.operand(st, a, ptys.get(i).copied(), false);
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    if p.consumes().contains(&i) {
                        self.operand(st, a, ptys.get(i).copied(), true);
                    }
                }
                Some(ret)
            }
            Rhs::Alloc { ctor, args, reuse } => {
                let def = m.ctor(*ctor);
                if args.len() != def.fields.len() {
                    self.error(format!(
                        "constructor `{}` has {} fields, got {} arguments",
                        m.ctor_name(*ctor),
                        def.fields.len(),
                        args.len()
                    ));
                }
                let tys: Vec<Ty> = def.fields.iter().map(|f| f.ty).collect();
                let owns = vec![Own::Owned; args.len()];
                self.args(st, args, &tys, &owns);
                if let Some(tok) = reuse {
                    if !matches!(self.origin[tok.0 as usize], Origin::Token) {
                        self.error(format!(
                            "`reuse {}` needs a token produced by `drop_reuse`",
                            self.name(*tok)
                        ));
                    }
                    if def.fields.is_empty() {
                        self.error("a nullary constructor is static and cannot reuse memory");
                    }
                    let size = self.token_size.get(tok).copied().unwrap_or(0);
                    if size == 0 {
                        self.error(format!(
                            "size of reuse token `{}` is unknown (match the object first)",
                            self.name(*tok)
                        ));
                    } else if size != def.size() {
                        self.error(format!(
                            "reuse token `{}` has size {size} but `{}` needs {}",
                            self.name(*tok),
                            m.ctor_name(*ctor),
                            def.size()
                        ));
                    }
                    self.consume(st, *tok);
                }
                Some(Ty::Ptr)
            }
            Rhs::Proj { obj, ctor, field } => {
                self.operand(st, &Operand::Var(*obj), Some(Ty::Ptr), false);
                if let Some(k) = self.known(st, *obj)
                    && k != *ctor
                {
                    let (a, b) = (m.ctor_name(k), m.ctor_name(*ctor));
                    self.error(format!(
                        "`proj` of `{}` as `{b}`, but it is known to be `{a}`",
                        self.name(*obj)
                    ));
                }
                Some(m.ctor(*ctor).fields[*field as usize].ty)
            }
            Rhs::Call { func, args } => {
                let CallSig {
                    tys,
                    owns,
                    rets,
                    multi,
                    shown,
                } = self.call_sig(func)?;
                if args.len() != tys.len() {
                    self.error(format!(
                        "`{func}` expects {} arguments, got {}",
                        tys.len(),
                        args.len()
                    ));
                }
                self.args(st, args, &tys, &owns);
                if multi {
                    self.error(format!(
                        "`{func}` returns {shown}; bind it with `let (..) = call`"
                    ));
                }
                Some(rets[0])
            }
            Rhs::Apply { clo, args } => {
                if args.is_empty() || args.len() > MAX_CLOSURE_ARITY {
                    self.error(format!("`apply` takes 1 to {MAX_CLOSURE_ARITY} arguments"));
                }
                self.operand(st, &Operand::Var(*clo), Some(Ty::Ptr), true);
                let tys = vec![Ty::Ptr; args.len()];
                let owns = vec![Own::Owned; args.len()];
                self.args(st, args, &tys, &owns);
                Some(Ty::Ptr)
            }
            Rhs::MkClosure { func, args } => {
                if let Some(CallSig {
                    tys,
                    owns,
                    rets,
                    multi,
                    ..
                }) = self.call_sig(func)
                {
                    if args.len() >= tys.len() {
                        self.error(format!(
                            "`mkclosure {func}` captures {} values but `{func}` has only {} parameters",
                            args.len(),
                            tys.len()
                        ));
                    } else {
                        let rest = &tys[args.len()..];
                        if rest.len() > MAX_CLOSURE_ARITY {
                            self.error(format!(
                                "closure arity {} exceeds {MAX_CLOSURE_ARITY}",
                                rest.len()
                            ));
                        }
                        if rest.iter().any(|t| !t.is_ptr())
                            || owns[args.len()..].iter().any(|o| *o != Own::Owned)
                        {
                            self.error(format!("closure parameters of `{func}` must be owned ptr"));
                        }
                    }
                    if multi || rets != [Ty::Ptr] {
                        self.error(format!("closure function `{func}` must return ptr"));
                    }
                    let owns = vec![Own::Owned; args.len()];
                    self.args(st, args, &tys, &owns);
                }
                Some(Ty::Ptr)
            }
            Rhs::MkThunk { func, args } => {
                if let Some(CallSig {
                    tys, rets, multi, ..
                }) = self.call_sig(func)
                {
                    if args.len() != tys.len() {
                        self.error(format!(
                            "`mkthunk {func}` must capture all {} parameters",
                            tys.len()
                        ));
                    }
                    if multi || rets != [Ty::Ptr] {
                        self.error(format!("thunk function `{func}` must return ptr"));
                    }
                    let owns = vec![Own::Owned; args.len()];
                    self.args(st, args, &tys, &owns);
                }
                Some(Ty::Ptr)
            }
            Rhs::Force(v) => {
                self.operand(st, &Operand::Var(*v), Some(Ty::Ptr), true);
                Some(Ty::Ptr)
            }
            Rhs::DropReuse(v) => {
                let size = self.known(st, *v).map(|c| m.ctor(c).size()).unwrap_or(0);
                self.operand(st, &Operand::Var(*v), Some(Ty::Ptr), true);
                if let Some(t) = var {
                    self.token_size.insert(t, size);
                }
                Some(Ty::Ptr)
            }
            Rhs::Extern { func, args } => {
                let Some(d) = m.extern_decl(func) else {
                    self.error(format!("undeclared extern `{func}`"));
                    return Some(Ty::I64);
                };
                if args.len() != d.params.len() {
                    self.error(format!(
                        "extern `{func}` expects {} arguments, got {}",
                        d.params.len(),
                        args.len()
                    ));
                }
                let tys: Vec<Ty> = d.params.iter().map(|p| p.0).collect();
                let owns: Vec<Own> = d.params.iter().map(|p| p.1).collect();
                self.args(st, args, &tys, &owns);
                d.ret
            }
            Rhs::Global(g) => {
                if !m.globals.iter().any(|x| &x.name == g) {
                    self.error(format!("unknown global `{g}`"));
                }
                Some(Ty::Ptr)
            }
        }
    }

    fn check_all_consumed(&mut self, st: &State, what: &str) {
        let mut owned = Vec::new();
        st.vars
            .for_each_held(|k, _| owned.push(self.var_of[k as usize]));
        owned.sort();
        let leaked: Vec<String> = owned
            .iter()
            .map(|v| format!("`{}`", self.name(*v)))
            .collect();
        if !leaked.is_empty() {
            self.error(format!(
                "owned {} {} not consumed before {what} (missing drop / leak)",
                leaked.join(", "),
                if leaked.len() == 1 { "is" } else { "are" }
            ));
        }
    }

    fn term(&mut self, st: &mut State, t: &Terminator) -> Vec<(BlockId, State)> {
        let f = self.f;
        match t {
            Terminator::Ret(o) => {
                if f.is_multi() {
                    self.error(format!(
                        "`ret` of one value in a function returning {}",
                        show_results(f)
                    ));
                }
                self.operand(st, o, Some(f.ret), true);
                self.check_all_consumed(st, "`ret`");
                vec![]
            }
            Terminator::RetMulti(os) => {
                if !f.is_multi() {
                    self.error("`ret (..)` in a function returning a single value");
                } else if os.len() != f.rets.len() {
                    self.error(format!(
                        "`ret` of {} values in a function returning {}",
                        os.len(),
                        f.rets.len()
                    ));
                }
                let tys = f.results().to_vec();
                for (i, o) in os.iter().enumerate() {
                    self.operand(st, o, tys.get(i).copied(), true);
                }
                self.check_all_consumed(st, "`ret`");
                vec![]
            }
            Terminator::TailCall { func, args } => {
                if let Some(CallSig {
                    tys,
                    owns,
                    rets,
                    multi,
                    shown,
                }) = self.call_sig(func)
                {
                    if args.len() != tys.len() {
                        self.error(format!(
                            "`{func}` expects {} arguments, got {}",
                            tys.len(),
                            args.len()
                        ));
                    }
                    if multi != f.is_multi() || rets != f.results() {
                        self.error(format!(
                            "tail call to `{func}` returning {shown} from a function returning {}",
                            show_results(f)
                        ));
                    }
                    if owns.contains(&Own::Borrowed) {
                        // A borrowed argument would outlive the caller's frame
                        // only if the caller keeps ownership; that is fine only
                        // for values the caller itself borrows.
                        for (i, a) in args.iter().enumerate() {
                            if owns[i] == Own::Borrowed
                                && let Operand::Var(v) = a
                                && st.vars.get(self.key(*v)).unwrap_or(0) > 0
                            {
                                self.error(format!(
                                    "`tailcall {func}` passes owned `{}` to a borrowed parameter (it could never be dropped)",
                                    self.name(*v)
                                ));
                            }
                        }
                    }
                    self.args(st, args, &tys, &owns);
                }
                self.check_all_consumed(st, "`tailcall`");
                vec![]
            }
            Terminator::Jump(b, args) => {
                let Some(target) = f.blocks.get(b.0 as usize) else {
                    self.error("jump to unknown block");
                    return vec![];
                };
                if args.len() != target.params.len() {
                    self.error(format!(
                        "jump to `{}` passes {} arguments, block takes {}",
                        target.label,
                        args.len(),
                        target.params.len()
                    ));
                }
                let tys: Vec<Ty> = target.params.iter().map(|p| f.ty(*p)).collect();
                let owns = vec![Own::Owned; args.len()];
                self.args(st, args, &tys, &owns);
                // The jump redefines the target's parameters. One still
                // owned here holds a reference from an earlier pass through
                // the target (a loop) that nothing can drop any more; the
                // join below cannot see it, because the redefinition gives
                // the parameter the same count on every edge (BUG-0271).
                // Uncounted values (scalars, static objects) have count 0.
                for p in &target.params {
                    if st.vars.get(self.key(*p)).unwrap_or(0) > 0 {
                        self.error(format!(
                            "`jump {}` redefines `{}` while it is still owned (it could never be dropped)",
                            target.label,
                            self.name(*p)
                        ));
                    }
                }
                let mut out = State {
                    vars: st.vars.clone(),
                    known: if self.carries(*b) {
                        st.known.clone()
                    } else {
                        VarMap::default()
                    },
                    partial: st.partial.clone(),
                };
                for p in &target.params {
                    self.define(&mut out, *p);
                }
                vec![(*b, out)]
            }
            Terminator::Switch {
                scrut,
                arms,
                default,
            } => {
                self.borrow(st, *scrut);
                let sty = f.ty(*scrut);
                let mut outs = Vec::new();
                let mut targets: HashMap<BlockId, usize> = HashMap::new();
                for b in arms.iter().map(|a| &a.1).chain(default) {
                    *targets.entry(*b).or_insert(0) += 1;
                }
                // An edge keeps `known` only into a block entered from here
                // alone (ADR-424).
                let edge = |st: &State, carry: bool| State {
                    vars: st.vars.clone(),
                    known: if carry {
                        st.known.clone()
                    } else {
                        VarMap::default()
                    },
                    partial: st.partial.clone(),
                };
                for (case, b) in arms {
                    match case {
                        Case::Ctor(_) if sty != Ty::Ptr => {
                            self.error("constructor case on a non-pointer value")
                        }
                        Case::Int(_) if sty == Ty::Ptr || sty == Ty::F64 => {
                            self.error("integer case on a non-integer value")
                        }
                        _ => {}
                    }
                    let mut out = edge(&*st, self.carries(*b));
                    let single =
                        targets.get(b) == Some(&1) && self.npreds.get(b.0 as usize) == Some(&1);
                    if let (Case::Ctor(c), true) = (case, single) {
                        self.learn(&mut out, *scrut, *c);
                    }
                    if !f
                        .blocks
                        .get(b.0 as usize)
                        .is_some_and(|x| x.params.is_empty())
                    {
                        self.error("switch targets must not have block parameters");
                    }
                    outs.push((*b, out));
                }
                if let Some(d) = default {
                    // Only `jump` passes block arguments (BUG-0147).
                    if !f
                        .blocks
                        .get(d.0 as usize)
                        .is_some_and(|x| x.params.is_empty())
                    {
                        self.error("switch targets must not have block parameters");
                    }
                    outs.push((*d, edge(&*st, self.carries(*d))));
                }
                if arms.is_empty() && default.is_none() {
                    self.error("switch without arms");
                }
                outs
            }
            Terminator::Raise(x) => {
                self.operand(st, &Operand::Var(*x), Some(Ty::Ptr), true);
                self.check_all_consumed(st, "`raise`");
                vec![]
            }
            Terminator::Panic(_) => {
                if self.unwinding {
                    self.check_all_consumed(st, "`panic`");
                }
                vec![]
            }
            Terminator::Unreachable => vec![],
        }
    }
}

/// Whether `rhs`, whose type is `ptr`, gives an owned reference: not a
/// borrowed one (`proj`, `array_get`) nor a static object (a constructor
/// without fields, a string constant, a `global`; [`Function::static_vars`]).
fn discards_owned(m: &Module, rhs: &Rhs) -> bool {
    match rhs {
        Rhs::Proj { .. } | Rhs::Lit(_) | Rhs::Global(_) => false,
        Rhs::Prim(p, _) => !p.result_borrowed(),
        Rhs::Alloc { ctor, .. } => !m.fieldless(*ctor),
        Rhs::Call { .. }
        | Rhs::Apply { .. }
        | Rhs::MkClosure { .. }
        | Rhs::MkThunk { .. }
        | Rhs::Force(_)
        | Rhs::DropReuse(_)
        | Rhs::Extern { .. } => true,
    }
}

/// The keys of the variables of `f` in `State::vars`, and the variable of
/// each key: the ranks of the variables in the order of the definitions,
/// the parameters first, then the blocks in reverse post-order (`rank`),
/// then the unreachable blocks, then the variables never defined. A
/// variable defined twice takes the rank of its first definition.
fn def_order(f: &Function, rank: &[usize]) -> (Vec<u32>, Vec<Var>) {
    let n = f.var_names.len();
    let mut key = vec![u32::MAX; n];
    let mut var_of = Vec::with_capacity(n);
    let mut def = |v: Var| {
        if key[v.0 as usize] == u32::MAX {
            key[v.0 as usize] = var_of.len() as u32;
            var_of.push(v);
        }
    };
    for p in &f.params {
        def(p.var);
    }
    let mut order: Vec<usize> = (0..f.blocks.len()).collect();
    order.sort_by_key(|b| (rank[*b], *b));
    for b in order {
        let b = &f.blocks[b];
        for p in &b.params {
            def(*p);
        }
        for ins in &b.instrs {
            for v in ins.defs() {
                def(*v);
            }
        }
    }
    for v in 0..n {
        def(Var(v as u32));
    }
    (key, var_of)
}

/// The rank of each block in a reverse post-order of the blocks reachable
/// from the entry (`usize::MAX` for unreachable blocks).
fn reverse_post_order(f: &Function) -> Vec<usize> {
    let n = f.blocks.len();
    let succs: Vec<Vec<usize>> = f
        .blocks
        .iter()
        .map(|b| {
            b.term
                .successors()
                .into_iter()
                .map(|s| s.0 as usize)
                .filter(|s| *s < n)
                .collect()
        })
        .collect();
    let mut post = Vec::with_capacity(n);
    let mut seen = vec![false; n];
    // Iterative depth-first search: (block, next successor to visit).
    let mut stack: Vec<(usize, usize)> = Vec::new();
    if n > 0 {
        seen[0] = true;
        stack.push((0, 0));
    }
    while let Some(top) = stack.last_mut() {
        let (b, i) = *top;
        if let Some(&s) = succs[b].get(i) {
            top.1 += 1;
            if !seen[s] {
                seen[s] = true;
                stack.push((s, 0));
            }
        } else {
            post.push(b);
            stack.pop();
        }
    }
    let mut rank = vec![usize::MAX; n];
    for (r, b) in post.iter().rev().enumerate() {
        rank[*b] = r;
    }
    rank
}
