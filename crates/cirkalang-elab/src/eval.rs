//! Normalization by evaluation: evaluation, quoting, weak-head
//! normalization with on-demand unfolding of definitions, and unification
//! with pattern-unification of metavariables.

use crate::tt::*;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Metavariable solutions.
#[derive(Default)]
pub struct Metas {
    pub sol: RefCell<Vec<Option<Val>>>,
    /// Metas made by pruning another one: new → the pruned one.
    pub pruned_from: RefCell<HashMap<MetaId, MetaId>>,
    /// The base-only metas (BUG-0081): those that a trait constraint is
    /// about (the `a` of `Num a` where a function with that constraint is
    /// applied), and the metas in their solutions. Instances are chosen by
    /// base types, and a method makes values of the type without checking
    /// any refinement (`x - x`, `fromInt 0`): such a meta is solved by a
    /// type without refinements ([`Ev::solve`]), so that the result of
    /// `sum ys` with `ys : List {d : Int | d /= 0}` is an `Int`, not a
    /// refined value that would be trusted.
    pub base_only: RefCell<HashSet<MetaId>>,
    /// The solved metas whose solution [`Ev::mark_base_only`] has walked to
    /// the end (BUG-0126). Walking it again marks nothing new: a solution
    /// never changes, the unsolved metas in it were marked base-only, and
    /// those of them solved since had their solutions walked when they were
    /// solved ([`Ev::solve`]). The same holds of the solution applied to
    /// variables: its value has the parts of the solution instantiated with
    /// fresh variables, or fewer (a match that the variables select an
    /// alternative of was walked with all of them).
    pub base_marked: RefCell<HashSet<MetaId>>,
    /// The changes made inside [`Metas::trial`], each with what it replaced
    /// (BUG-0327), recorded only while a trial is under way.
    trail: RefCell<Vec<Undo>>,
    /// How many trials are under way, one inside another ([`Metas::as_kept`]
    /// counts as one).
    trials: Cell<u32>,
    /// Set inside [`Metas::as_kept`]: a trial that fails keeps its changes.
    keep: Cell<bool>,
}

/// A change to [`Metas`] recorded on the trail ([`Metas::trial`]).
enum Undo {
    /// The solution of the meta was the one kept here.
    Sol(MetaId, Option<Val>),
    /// The meta was not base-only.
    BaseOnly(MetaId),
    /// The meta's solution was not walked.
    BaseMarked(MetaId),
    /// The meta was not made by pruning.
    PrunedFrom(MetaId),
}

impl Metas {
    pub fn fresh(&self) -> MetaId {
        let mut s = self.sol.borrow_mut();
        s.push(None);
        (s.len() - 1) as MetaId
    }

    /// Runs `f`, a step of unification that may fail part way (BUG-0327):
    /// when it fails, the store is left as it was before, without the
    /// solutions it made, the metas it made (pruning) and the marks it
    /// added. The first-order approximation solves the head first (`?r :=
    /// Sound` for `?r a =? Sound s`) and may then fail on the arguments
    /// (`a =? s`): a solution kept so would be a type that nothing
    /// justifies, shown in the error instead of the unknown result, and
    /// seen by the callers that go on after a failure. Changes are recorded
    /// on a trail only while a trial is under way; when the outermost one
    /// succeeds, the trail is dropped.
    pub fn trial<T, E>(&self, f: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        let mark = self.trail.borrow().len();
        let len = self.sol.borrow().len();
        self.trials.set(self.trials.get() + 1);
        let r = f();
        let depth = self.trials.get() - 1;
        self.trials.set(depth);
        if r.is_err() && !self.keep.get() {
            self.undo_to(mark, len);
        } else if depth == 0 {
            self.trail.borrow_mut().clear();
        }
        r
    }

    /// Runs `f` with the trials inside it keeping their changes when they
    /// fail, as unification did before BUG-0327, and then undoes every
    /// change `f` made (solutions, marks and the metas it made): the store
    /// is left as it was before. The error of a mismatch shows the types
    /// so (`Elab::sub_or_err`): a head that a failed first-order step
    /// solved (`?f := IO` for `?f T` against `IO U`) is the type found,
    /// and tells what differs. It counts as a trial under way, so that the
    /// trail it undoes is not dropped inside it.
    /// Nothing inside it may write the solutions directly (`sol`): only
    /// through the functions that record the change ([`Metas::set`] and
    /// the others), or it is not undone.
    pub fn as_kept<T>(&self, f: impl FnOnce() -> T) -> T {
        let mark = self.trail.borrow().len();
        let len = self.sol.borrow().len();
        self.trials.set(self.trials.get() + 1);
        let keep = self.keep.replace(true);
        let r = f();
        self.keep.set(keep);
        self.trials.set(self.trials.get() - 1);
        self.undo_to(mark, len);
        r
    }

    /// The length of the trail and the number of trials under way.
    #[cfg(test)]
    pub(crate) fn trail_state(&self) -> (usize, u32) {
        (self.trail.borrow().len(), self.trials.get())
    }

    /// Undoes the changes recorded after `mark`, the latest first, and
    /// removes the metas made since the store had `len` of them.
    fn undo_to(&self, mark: usize, len: usize) {
        let undo: Vec<Undo> = self.trail.borrow_mut().drain(mark..).collect();
        for u in undo.into_iter().rev() {
            match u {
                Undo::Sol(m, old) => self.sol.borrow_mut()[m as usize] = old,
                Undo::BaseOnly(m) => {
                    self.base_only.borrow_mut().remove(&m);
                }
                Undo::BaseMarked(m) => {
                    self.base_marked.borrow_mut().remove(&m);
                }
                Undo::PrunedFrom(m) => {
                    self.pruned_from.borrow_mut().remove(&m);
                }
            }
        }
        self.sol.borrow_mut().truncate(len);
    }

    /// Records `u` while a trial is under way ([`Metas::trial`]).
    fn record(&self, u: Undo) {
        if self.trials.get() > 0 {
            self.trail.borrow_mut().push(u);
        }
    }

    /// Solves `m` as `v`.
    pub fn set(&self, m: MetaId, v: Val) {
        let old = self.sol.borrow_mut()[m as usize].replace(v);
        self.record(Undo::Sol(m, old));
    }

    /// Makes `m` base-only ([`Metas::base_only`]).
    pub fn make_base_only(&self, m: MetaId) {
        if self.base_only.borrow_mut().insert(m) {
            self.record(Undo::BaseOnly(m));
        }
    }

    /// Remembers the solution of `m` as walked ([`Metas::base_marked`]).
    pub fn mark_walked(&self, m: MetaId) {
        if self.base_marked.borrow_mut().insert(m) {
            self.record(Undo::BaseMarked(m));
        }
    }

    /// A fresh meta made by pruning `from` ([`Metas::pruned_from`]).
    pub fn fresh_pruned(&self, from: MetaId) -> MetaId {
        let m = self.fresh();
        self.pruned_from.borrow_mut().insert(m, from);
        self.record(Undo::PrunedFrom(m));
        m
    }

    /// The meta the elaborator created that `m` stands for (itself, or the
    /// one it was pruned from).
    pub fn origin(&self, mut m: MetaId) -> MetaId {
        let p = self.pruned_from.borrow();
        while let Some(&o) = p.get(&m) {
            m = o;
        }
        m
    }

    pub fn get(&self, m: MetaId) -> Option<Val> {
        self.sol.borrow().get(m as usize).cloned().flatten()
    }

    /// Whether `m` is solved ([`Metas::get`] without copying the solution).
    pub fn is_solved(&self, m: MetaId) -> bool {
        matches!(self.sol.borrow().get(m as usize), Some(Some(_)))
    }

    /// Whether `m` is base-only ([`Metas::base_only`]).
    pub fn is_base_only(&self, m: MetaId) -> bool {
        self.base_only.borrow().contains(&m)
    }
}

/// Whether `v` is a variable without eliminations.
fn is_bare_var(v: &Val) -> bool {
    matches!(v, Val::Neutral(Head::Var(_), sp) if sp.is_empty())
}

/// The environment in which [`Ev::mark_term`] walks a term: that of a
/// closure, borrowed, and the fresh variables bound under it.
struct WalkEnv<'a> {
    base: &'a [Val],
    extra: Vec<Val>,
}

impl WalkEnv<'_> {
    fn len(&self) -> usize {
        self.base.len() + self.extra.len()
    }

    /// The value at level `l` (counted from the start of the environment).
    fn at(&self, l: usize) -> Option<&Val> {
        match l.checked_sub(self.base.len()) {
            None => self.base.get(l),
            Some(k) => self.extra.get(k),
        }
    }

    /// The value of the de Bruijn index `i` (`None` where [`Ev::eval`]
    /// gives an error).
    fn var(&self, i: u32) -> Option<&Val> {
        let l = self.len().checked_sub(1 + i as usize)?;
        self.at(l)
    }

    fn to_vec(&self) -> Env {
        self.base.iter().chain(&self.extra).cloned().collect()
    }
}

/// How `quote_with` unfolds definitions.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unfold {
    No,
    Full,
    Folded,
    /// No unfolding, but a match that evaluation left stuck on a
    /// definition or a primitive ([`Ev::case_in_eval`]) is selected
    /// ([`Ev::select_stuck`]), and the read back is demanded: the
    /// matches that the evaluation of a closure meets reduce. [`Ev::quote`]
    /// and the comparison of two matches stuck on one variable
    /// ([`Ev::unify_spines`]) read back so (BUG-0250): as values read
    /// before the matches were left stuck.
    Conv,
}

/// Default evaluation budget per definition (spec §4.1).
pub const FUEL: u64 = 1_000_000;

/// The most refinements, one inside another, that a type is searched for
/// ([`Ev::refinements`]), and that unfolding a type alias may give at its
/// definition (more is an alias that refines itself without end, E1220).
pub const REFINEMENT_DEPTH: usize = 64;

pub struct Ev<'a> {
    pub prog: &'a Program,
    pub metas: &'a Metas,
    pub fuel: &'a Cell<u64>,
    pub out_of_fuel: &'a Cell<bool>,
    /// Refinements are compared where they are inside other types: those
    /// of the parameter and result types of function types exactly (`{d :
    /// Int | d /= 0} -> Int` is not `Int -> Int`, FEAT-0306), those inside
    /// the arguments of data types and primitive type formers by the
    /// variance of the argument in [`Ev::sub`] (`List {d : Int | d /= 0}`
    /// is a `List Int`, not the other way round, BUG-0080) and exactly in
    /// [`Ev::unify`] (data and neutral arguments, constructor arguments,
    /// the bodies of lambdas, the first-order approximation). Set for the
    /// elaborator, which coerces a function value where it is used at a
    /// type with other refinements (12-cirkalang.md §9.1); not for Lint,
    /// lowering and the checker, which see elaborated programs, where
    /// `subsetOf a p` is `a`.
    pub strict_refinements: bool,
    /// Set, besides `out_of_fuel`, when a walk stopped at the stack budget
    /// ([`Ev::with_stack_flag`]).
    pub stack_flag: Option<&'a Cell<bool>>,
    /// How many unfoldings ([`Ev::unfold`]) are under way: the reduction
    /// that a consumer demanded (BUG-0250). Inside one, a match whose
    /// scrutinee is headed by a definition or a primitive reduces the
    /// scrutinee first, as before; outside, evaluation leaves such a
    /// match stuck ([`Ev::case_in_eval`]), and [`Ev::whnf`] reduces it
    /// when something asks for it.
    demand: Cell<u32>,
}

#[derive(Debug)]
pub enum UnifyError {
    Mismatch,
    /// Meta solution failed (occurs/scope check).
    Meta,
}

impl<'a> Ev<'a> {
    pub fn new(
        prog: &'a Program,
        metas: &'a Metas,
        fuel: &'a Cell<u64>,
        out_of_fuel: &'a Cell<bool>,
    ) -> Ev<'a> {
        Ev {
            prog,
            metas,
            fuel,
            out_of_fuel,
            strict_refinements: false,
            stack_flag: None,
            demand: Cell::new(0),
        }
    }

    /// Runs `f` as [`Metas::as_kept`] does, and then restores the fuel and
    /// the flags of running out of fuel and of stack as they were: what `f`
    /// did leaves no trace (BUG-0327).
    pub fn as_kept<T>(&self, f: impl FnOnce() -> T) -> T {
        let fuel = self.fuel.get();
        let out_of_fuel = self.out_of_fuel.get();
        let stack = self.stack_flag.map(Cell::get);
        let r = self.metas.as_kept(f);
        self.fuel.set(fuel);
        self.out_of_fuel.set(out_of_fuel);
        if let (Some(flag), Some(s)) = (self.stack_flag, stack) {
            flag.set(s);
        }
        r
    }

    /// The same evaluator, telling `flag` when a walk stopped at the stack
    /// budget rather than for want of fuel: the elaborator reports that as
    /// the definition nested too deeply (E1010), not as E1220 (BUG-0069).
    pub fn with_stack_flag(mut self, flag: &'a Cell<bool>) -> Self {
        self.stack_flag = Some(flag);
        self
    }

    /// A walk stopped at the stack budget of the front end (BUG-0070): the
    /// evaluation is out of fuel, and [`Ev::stack_flag`] is told.
    fn stopped_by_stack(&self) {
        self.out_of_fuel.set(true);
        if let Some(f) = self.stack_flag {
            f.set(true);
        }
    }

    /// The same evaluator with [`Ev::strict_refinements`].
    pub fn with_strict_refinements(mut self) -> Self {
        self.strict_refinements = true;
        self
    }

    fn tick(&self) -> bool {
        let f = self.fuel.get();
        if f == 0 {
            self.out_of_fuel.set(true);
            return false;
        }
        self.fuel.set(f - 1);
        true
    }

    // ---- evaluation ----

    pub fn eval(&self, env: &[Val], t: &Term) -> Val {
        match t {
            Term::Var(i) => {
                let n = env.len() as i64 - 1 - *i as i64;
                if n < 0 {
                    return Val::Error;
                }
                env[n as usize].clone()
            }
            Term::Global(g) => self.global(*g),
            Term::Type => Val::Type,
            Term::LType => Val::LType,
            Term::Lit(l) => Val::Lit(l.clone()),
            Term::Error => Val::Error,
            Term::Pi(x, m, i, a, b) => Val::Pi(
                x.clone(),
                *m,
                *i,
                Rc::new(self.eval(env, a)),
                Closure {
                    env: env.to_vec(),
                    body: b.clone(),
                },
            ),
            Term::Lam(x, m, i, a, b) => Val::Lam(
                x.clone(),
                *m,
                *i,
                Rc::new(self.eval(env, a)),
                Closure {
                    env: env.to_vec(),
                    body: b.clone(),
                },
            ),
            Term::App(f, a, i) => {
                let fv = self.eval(env, f);
                let av = self.eval(env, a);
                self.apply(fv, av, *i)
            }
            Term::Let(_, _, _, v, b) => {
                let vv = self.eval(env, v);
                let mut e = env.to_vec();
                e.push(vv);
                self.eval(&e, b)
            }
            Term::Case(c) => {
                let s = self.eval(env, &c.scrut);
                self.case_in_eval(s, env, c)
            }
            Term::Meta(m) => match self.metas.get(*m) {
                Some(v) => v,
                None => Val::Neutral(Head::Meta(*m), Vec::new()),
            },
            Term::InsertedMeta(m, mask) => {
                let v = match self.metas.get(*m) {
                    Some(v) => v,
                    None => Val::Neutral(Head::Meta(*m), Vec::new()),
                };
                let args = mask
                    .iter()
                    .enumerate()
                    .filter(|&(l, bound)| *bound && l < env.len())
                    .map(|(l, _)| (env[l].clone(), Icit::Expl))
                    .collect();
                self.apply_all(v, args)
            }
        }
    }

    fn global(&self, g: GName) -> Val {
        match self.prog.get(g) {
            Global::Con { .. } => Val::Con(g, Vec::new()),
            Global::Data { .. } => Val::Data(g, Vec::new()),
            _ => Val::Neutral(Head::Global(g), Vec::new()),
        }
    }

    pub fn inst(&self, c: &Closure, v: Val) -> Val {
        let mut e = c.env.clone();
        e.push(v);
        self.eval(&e, &c.body)
    }

    /// [`Ev::inst`] of a closure that is not used afterwards (its
    /// environment is not copied).
    fn inst_owned(&self, c: Closure, v: Val) -> Val {
        let Closure { mut env, body } = c;
        env.push(v);
        self.eval(&env, &body)
    }

    /// Applies `f` to `args` in order. The arguments of nested lambdas
    /// extend one environment: a meta's solution `λx0 .. xk. t` applied to
    /// the variables of its context evaluates `t` once, instead of making
    /// a closure (and copying the environment) per variable.
    pub fn apply_all(&self, f: Val, args: Vec<(Val, Icit)>) -> Val {
        let mut f = f;
        let mut args = args.into_iter().peekable();
        while let Some((a, i)) = args.next() {
            f = match f {
                Val::Lam(_, _, _, _, c) => {
                    let Closure { mut env, mut body } = c;
                    env.push(a);
                    while args.peek().is_some() {
                        let Term::Lam(_, _, _, _, b) = &*body else {
                            break;
                        };
                        let b = b.clone();
                        if let Some((a, _)) = args.next() {
                            env.push(a);
                        }
                        body = b;
                    }
                    self.eval(&env, &body)
                }
                other => self.apply(other, a, i),
            };
        }
        f
    }

    pub fn apply(&self, f: Val, a: Val, i: Icit) -> Val {
        match f {
            Val::Lam(_, _, _, _, c) => self.inst_owned(c, a),
            Val::Neutral(h, mut sp) => {
                sp.push(Elim::App(a, i));
                Val::Neutral(h, sp)
            }
            Val::Con(c, mut args) => {
                args.push(a);
                Val::Con(c, args)
            }
            Val::Data(d, mut args) => {
                args.push((a, i));
                Val::Data(d, args)
            }
            _ => Val::Error,
        }
    }

    /// Selects a case alternative, or gets stuck. A scrutinee headed by a
    /// definition or a primitive is reduced first (`not (primEqInt 2 0)`):
    /// the caller demands the selection (the checker's translation of a
    /// match on a known constructor).
    pub fn case(&self, s: Val, env: &[Val], c: &Rc<Case>) -> Val {
        self.select(s, env, c, true)
    }

    /// The match that evaluation meets (BUG-0250). Under an unfolding (a
    /// reduction that a consumer demanded: [`Ev::whnf`], conversion, the
    /// search for a refinement) it is [`Ev::case`], as before. Outside,
    /// a scrutinee headed by a definition or a primitive is not reduced:
    /// the match is left stuck on it (`Elim::Case` in its spine), and
    /// [`Ev::unfold`] reduces it when a type depends on it. The elaborator
    /// evaluates the values of `let`s, the scrutinees of matches and the
    /// arguments of dependent functions, and TT Lint every argument: a
    /// match on a closed call there (`if (play g 400 == g)` in a test, `a
    /// && b` on closed values) would run the program during checking,
    /// without a bound on its memory (the fuel counts unfoldings, not the
    /// size of the values built).
    fn case_in_eval(&self, s: Val, env: &[Val], c: &Rc<Case>) -> Val {
        self.select(s, env, c, self.demand.get() > 0)
    }

    /// [`Ev::case`], reducing a scrutinee headed by a global only with
    /// `reduce`.
    fn select(&self, s: Val, env: &[Val], c: &Rc<Case>, reduce: bool) -> Val {
        let s = match self.force(s) {
            v @ Val::Neutral(Head::Global(_), _) if reduce => self.whnf(v),
            v => v,
        };
        match s {
            Val::Con(k, args) => {
                let nparams = match self.prog.get(k) {
                    Global::Con { nparams, .. } => *nparams,
                    _ => 0,
                };
                for a in &c.alts {
                    if let Alt::Con { con, body, .. } = a
                        && *con == k
                    {
                        let mut e = env.to_vec();
                        e.extend(args.into_iter().skip(nparams));
                        return self.eval(&e, body);
                    }
                }
                match &c.default {
                    Some(d) => self.eval(env, d),
                    None => Val::Error,
                }
            }
            Val::Lit(l) => {
                for a in &c.alts {
                    if let Alt::Lit { lit, body } = a
                        && *lit == l
                    {
                        return self.eval(env, body);
                    }
                }
                match &c.default {
                    Some(d) => self.eval(env, d),
                    None => Val::Error,
                }
            }
            Val::Neutral(h, mut sp) => {
                sp.push(Elim::Case(Rc::new(env.to_vec()), c.clone()));
                Val::Neutral(h, sp)
            }
            _ => Val::Error,
        }
    }

    fn apply_elims(&self, mut v: Val, sp: Vec<Elim>) -> Val {
        let mut apps = Vec::new();
        for e in sp {
            match e {
                Elim::App(a, i) => apps.push((a, i)),
                Elim::Case(env, c) => {
                    if !apps.is_empty() {
                        v = self.apply_all(v, std::mem::take(&mut apps));
                    }
                    v = self.case_in_eval(v, &env, &c);
                }
            }
        }
        if apps.is_empty() {
            v
        } else {
            self.apply_all(v, apps)
        }
    }

    /// Replaces solved metas in the head.
    pub fn force(&self, v: Val) -> Val {
        match v {
            Val::Neutral(Head::Meta(m), sp) => match self.metas.get(m) {
                Some(s) => {
                    let r = self.apply_elims(s, sp);
                    self.force(r)
                }
                None => Val::Neutral(Head::Meta(m), sp),
            },
            v => v,
        }
    }

    /// Unfolds one definition or reduces one primitive at the head, and
    /// applies the eliminations of the spine to the result: also the
    /// matches that evaluation left stuck on the head ([`Ev::case_in_eval`]).
    /// The reduction is demanded (BUG-0250): the matches that the
    /// evaluation of the body meets reduce their scrutinees.
    pub fn unfold(&self, v: &Val) -> Option<Val> {
        let Val::Neutral(Head::Global(g), sp) = v else {
            return None;
        };
        self.demand.set(self.demand.get() + 1);
        let r = match self.prog.get(*g) {
            Global::Def { body: Some(b), .. } => {
                if self.tick() {
                    let f = self.eval(&Vec::new(), b);
                    Some(self.apply_elims(f, sp.clone()))
                } else {
                    Some(Val::Error)
                }
            }
            Global::Prim { prim, .. } => self.prim_reduce(*prim, sp),
            _ => None,
        };
        self.demand.set(self.demand.get() - 1);
        r
    }

    /// Weak head normal form: forces metas and unfolds definitions.
    pub fn whnf(&self, v: Val) -> Val {
        let mut v = self.force(v);
        loop {
            match self.unfold(&v) {
                Some(u) => v = self.force(u),
                None => return v,
            }
        }
    }

    /// [`Ev::force`] of a borrowed value, copied only when a solved meta is
    /// at its head: anything else forces to itself. A copy of a value is
    /// deep (its spine, its arguments), and the checks that only look at
    /// the head of a type are on the hot path of elaboration.
    pub fn force_ref<'v>(&self, v: &'v Val) -> Cow<'v, Val> {
        match v {
            Val::Neutral(Head::Meta(m), _) if self.metas.is_solved(*m) => {
                Cow::Owned(self.force(v.clone()))
            }
            _ => Cow::Borrowed(v),
        }
    }

    /// [`Ev::whnf`] of a borrowed value, copied only when a solved meta is
    /// at its head or a definition or a primitive at its head unfolds: a
    /// value already in weak head normal form (`Int`, `IO a`, a variable,
    /// a function type) is not (see [`Ev::force_ref`]).
    pub fn whnf_ref<'v>(&self, v: &'v Val) -> Cow<'v, Val> {
        let v = self.force_ref(v);
        match self.unfold(&v) {
            None => v,
            Some(u) => Cow::Owned(self.whnf(u)),
        }
    }

    fn prim_reduce(&self, p: Prim, sp: &[Elim]) -> Option<Val> {
        // A coerced function value is the value: `primCoerce {a} {b} w f x…`
        // is `f x…` (its arguments are not evaluated).
        if p == Prim::Coerce {
            return match sp {
                [
                    Elim::App(..),
                    Elim::App(..),
                    Elim::App(..),
                    Elim::App(f, _),
                    rest @ ..,
                ] => Some(self.apply_elims(f.clone(), rest.to_vec())),
                _ => None,
            };
        }
        // A match that evaluation left stuck on the primitive
        // ([`Ev::case_in_eval`]) is applied to what the primitive reduces
        // to: the arguments are those before it.
        let n = sp
            .iter()
            .position(|e| matches!(e, Elim::Case(..)))
            .unwrap_or(sp.len());
        let (sp, rest) = sp.split_at(n);
        // Only these primitives reduce. The others stay stuck whatever
        // their arguments, which are then not evaluated: evaluating them
        // can be long (the loop that fills a unique array whose size a
        // refinement reads, FEAT-0254).
        if !matches!(
            p,
            Prim::AddInt
                | Prim::SubInt
                | Prim::MulInt
                | Prim::NegInt
                | Prim::EqInt
                | Prim::LtInt
                | Prim::LeInt
                | Prim::Rewrite
                | Prim::Refine
                | Prim::Subset
        ) {
            return None;
        }
        let args: Vec<Val> = sp
            .iter()
            .map(|e| match e {
                Elim::App(a, _) => Some(self.whnf(a.clone())),
                Elim::Case(..) => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let int = |i: usize| match args.get(i) {
            Some(Val::Lit(Lit::Int(n))) => Some(*n),
            _ => None,
        };
        let b = |x: bool| {
            self.prog_builtins()
                .map(|(t, f)| Val::Con(if x { t } else { f }, Vec::new()))
        };
        let r = match (p, args.len()) {
            (Prim::AddInt, 2) => Val::Lit(Lit::Int(int(0)?.wrapping_add(int(1)?))),
            (Prim::SubInt, 2) => Val::Lit(Lit::Int(int(0)?.wrapping_sub(int(1)?))),
            (Prim::MulInt, 2) => Val::Lit(Lit::Int(int(0)?.wrapping_mul(int(1)?))),
            (Prim::NegInt, 1) => Val::Lit(Lit::Int(int(0)?.wrapping_neg())),
            (Prim::EqInt, 2) => b(int(0)? == int(1)?)?,
            (Prim::LtInt, 2) => b(int(0)? < int(1)?)?,
            (Prim::LeInt, 2) => b(int(0)? <= int(1)?)?,
            // `rewrite` on `Refl` is the value itself.
            (Prim::Rewrite, 6) => match &args[4] {
                Val::Con(c, _) if Some(*c) == self.prog.builtins.refl => args[5].clone(),
                _ => return None,
            },
            (Prim::Refine, 4) => args[3].clone(),
            (Prim::Subset, 2) => args[0].clone(),
            _ => return None,
        };
        if rest.is_empty() {
            Some(r)
        } else {
            Some(self.apply_elims(r, rest.to_vec()))
        }
    }

    fn prog_builtins(&self) -> Option<(GName, GName)> {
        Some((self.prog.builtins.true_?, self.prog.builtins.false_?))
    }

    /// The base type `a` and the predicate `p` of the refinement type
    /// `subsetOf a p` (`{x : a | p x}`, spec-v0.0.4.md §3): metas are
    /// forced and type aliases unfolded ([`Ev::unalias`]), so that a
    /// refinement written through an alias (`nz : Type; nz = {d : Int | d
    /// /= 0}`) is found wherever refinements are searched: where values are
    /// checked, assumed and coerced, and by the strict comparison
    /// (BUG-0082). `subsetOf` itself is not unfolded (that reduces it to
    /// `a`).
    pub fn refinement(&self, v: &Val) -> Option<(Val, Val)> {
        // A chain of refinements through aliases may be long (`t n`
        // unfolding to `{x : t (n - 1) | ...}`): it is followed one layer
        // per call, by recursion in the callers. A deep one is not followed
        // past the stack budget of the front end (BUG-0070), as running out
        // of fuel (E1220).
        if cirka_diagnostics::stack::exhausted() {
            self.stopped_by_stack();
            return None;
        }
        let v = self.unalias(v);
        let Val::Neutral(Head::Global(g), sp) = v.as_ref() else {
            return None;
        };
        if Some(*g) != self.prog.builtins.subset_of {
            return None;
        }
        match sp.as_slice() {
            [Elim::App(a, _), Elim::App(p, _)] => Some((a.clone(), p.clone())),
            _ => None,
        }
    }

    /// The refinements of `ty`, outermost first (`(base, predicate)` of
    /// each layer, [`Ev::refinement`]), and the type under them. At most
    /// [`REFINEMENT_DEPTH`] layers: a type alias that refines itself
    /// without end (`t Z = {x : t Z | p}`) runs out of fuel there (E1220),
    /// instead of filling memory.
    pub fn refinements(&self, ty: &Val) -> (Vec<(Val, Val)>, Val) {
        let mut layers = Vec::new();
        let mut base = self.force(ty.clone());
        while let Some((b, pred)) = self.refinement(&base) {
            if layers.len() == REFINEMENT_DEPTH {
                self.out_of_fuel.set(true);
                break;
            }
            layers.push((b.clone(), pred));
            base = self.force(b);
        }
        (layers, base)
    }

    /// `v` with solved metas forced and the type aliases at its head
    /// unfolded ([`Ev::is_alias`]) until something else is there: a
    /// refinement (`subsetOf a p`), a data type, a primitive type, a
    /// function type, a variable, or a computation stuck on a variable.
    /// A match that evaluation left stuck on a global (`if (n > 0) {
    /// refined(d : Int | d > n) } else { Int }` with `n` known,
    /// [`Ev::case_in_eval`]) is reduced too: it may give a refinement.
    /// Bounded by the fuel, as `whnf` is: an alias that does not end
    /// (`t : Type; t = t`) runs out of it (E1220). A value whose head is
    /// not an alias is not copied.
    pub fn unalias<'v>(&self, v: &'v Val) -> Cow<'v, Val> {
        let mut v = self.force_ref(v);
        loop {
            let u = match v.as_ref() {
                Val::Neutral(Head::Global(g), sp) if self.reduces_as_type(*g, sp) => {
                    self.unfold(&v)
                }
                _ => None,
            };
            match u {
                Some(u) => v = Cow::Owned(self.force(u)),
                None => return v,
            }
        }
    }

    /// Whether [`Ev::unalias`] unfolds `g` applied to `sp`: a type alias
    /// ([`Ev::is_alias`]), or a match that evaluation left stuck on `g`
    /// ([`Ev::case_in_eval`]).
    fn reduces_as_type(&self, g: GName, sp: &[Elim]) -> bool {
        has_case(sp) || self.is_alias(g, sp)
    }

    /// Whether `g` applied to `sp` is a type alias: a definition with a
    /// body whose type, applied to these arguments, is `Type` or `LType`
    /// (`nz : Type`, or `bounded : Int -> Type` applied to one argument).
    /// Never a primitive: `subsetOf a p` is the refinement itself, and the
    /// other primitive types do not reduce.
    pub fn is_alias(&self, g: GName, sp: &[Elim]) -> bool {
        let Global::Def { ty, body: Some(_) } = self.prog.get(g) else {
            return false;
        };
        // Most definitions are functions on values: those whose types end
        // in a data type or a primitive type are told apart without
        // evaluating their types.
        let mut end = ty;
        while let Term::Pi(_, _, _, _, b) = end {
            end = b;
        }
        while let Term::App(f, _, _) = end {
            end = f;
        }
        if let Term::Global(h) = end
            && matches!(self.prog.get(*h), Global::Data { .. } | Global::Prim { .. })
        {
            return false;
        }
        let mut t = self.eval(&Vec::new(), ty);
        for e in sp {
            let Elim::App(a, _) = e else {
                return false;
            };
            match self.whnf(t) {
                Val::Pi(_, _, _, _, c) => t = self.inst_owned(c, a.clone()),
                _ => return false,
            }
        }
        matches!(self.whnf(t), Val::Type | Val::LType)
    }

    // ---- base-only metas (BUG-0081) ----

    /// Whether `v` is an unsolved base-only meta, applied to arguments or
    /// not ([`Metas::base_only`]).
    pub fn is_base_only(&self, v: &Val) -> bool {
        matches!(self.force_ref(v).as_ref(),
            Val::Neutral(Head::Meta(m), _) if self.metas.is_base_only(*m))
    }

    /// Makes every unsolved meta in `v` (at level `lvl`) base-only
    /// ([`Metas::base_only`]): those of the goal of a trait constraint, and
    /// those in the solution of a base-only meta. Solved metas are looked
    /// through. Past the stack budget of the front end, the metas deeper in
    /// `v` would stay free to take refined types: the evaluation is then out
    /// of fuel, as for the other walks over types, and reported as nested
    /// too deeply (E1010, `Ev::stopped_by_stack`, BUG-0069).
    ///
    /// The walk marks the metas of the value that `v` forces to, and of the
    /// bodies of its function types and lambdas instantiated with a fresh
    /// variable. It reads `v` in place (BUG-0126): a closure's body is
    /// walked as a term in its environment ([`Ev::mark_term`]), evaluated
    /// only where evaluating could drop a part of it, and the solution of a
    /// meta is walked once ([`Metas::base_marked`]).
    pub fn mark_base_only(&self, lvl: u32, v: &Val) {
        if cirka_diagnostics::stack::exhausted() {
            self.stopped_by_stack();
            return;
        }
        match v {
            Val::Neutral(Head::Meta(m), sp) if self.metas.is_solved(*m) => {
                if sp.is_empty() {
                    self.mark_solution(lvl, *m);
                    return;
                }
                // A walked solution applied to variables gives nothing new
                // ([`Metas::base_marked`]). Applied to other arguments, it
                // may drop some of them, or select one alternative of a
                // match: the value is walked.
                let vars = sp
                    .iter()
                    .all(|e| matches!(e, Elim::App(a, _) if is_bare_var(a)));
                if vars && self.solution_marked(*m) {
                    return;
                }
                let f = self.force(v.clone());
                self.mark_base_only(lvl, &f);
            }
            Val::Neutral(h, sp) => {
                if let Head::Meta(m) = h {
                    self.metas.make_base_only(*m);
                }
                for e in sp {
                    match e {
                        Elim::App(a, _) => self.mark_base_only(lvl, a),
                        Elim::Case(env, c) => {
                            for a in env.iter() {
                                self.mark_base_only(lvl, a);
                            }
                            // The metas in the alternatives of the match.
                            case_any(c, &mut |t| {
                                if let Term::Meta(m) | Term::InsertedMeta(m, _) = t {
                                    self.mark_meta(lvl, *m);
                                }
                                false
                            });
                        }
                    }
                }
            }
            Val::Data(_, args) => {
                for (a, _) in args {
                    self.mark_base_only(lvl, a);
                }
            }
            Val::Con(_, args) => {
                for a in args {
                    self.mark_base_only(lvl, a);
                }
            }
            Val::Pi(_, _, _, a, c) | Val::Lam(_, _, _, a, c) => {
                self.mark_base_only(lvl, a);
                let mut env = WalkEnv {
                    base: &c.env,
                    extra: vec![Val::var(lvl)],
                };
                self.mark_term(&mut env, lvl + 1, &c.body);
            }
            _ => {}
        }
    }

    /// [`Ev::mark_base_only`] of the meta `m` alone (not applied).
    fn mark_meta(&self, lvl: u32, m: MetaId) {
        if self.metas.is_solved(m) {
            self.mark_solution(lvl, m);
        } else {
            self.metas.make_base_only(m);
        }
    }

    /// Whether the solution of `m` has been walked ([`Metas::base_marked`]).
    fn solution_marked(&self, m: MetaId) -> bool {
        self.metas.base_marked.borrow().contains(&m)
    }

    /// [`Ev::mark_base_only`] of the solution of the solved meta `m`, once
    /// ([`Metas::base_marked`]). A solution is closed: the level does not
    /// change what is marked.
    fn mark_solution(&self, lvl: u32, m: MetaId) {
        if self.solution_marked(m) {
            return;
        }
        let Some(s) = self.metas.get(m) else {
            return;
        };
        self.mark_base_only(lvl, &s);
        // A walk stopped at the stack budget marked only a part.
        if !self.out_of_fuel.get() {
            self.metas.mark_walked(m);
        }
    }

    /// [`Ev::mark_base_only`] of the value of `t` in `env` (at level
    /// `lvl`), without evaluating `t` where its value keeps every part of
    /// it: binders, variables, globals, unsolved metas and applications of
    /// those that only add to a spine. A function type or a lambda is
    /// walked as its value would be, its body in `env` extended with a
    /// fresh variable. The rest (a match, a `let`, the application of a
    /// lambda or of a solved meta, which may drop a part of their
    /// arguments or alternatives) is evaluated and its value walked. So
    /// the metas marked are those of the value.
    fn mark_term(&self, env: &mut WalkEnv<'_>, lvl: u32, t: &Term) {
        if cirka_diagnostics::stack::exhausted() {
            self.stopped_by_stack();
            return;
        }
        // A chain of binders (a solution `\x0 .. xk. t` over the variables
        // of the context of its meta) extends one environment.
        let pushed = env.extra.len();
        let mut lvl = lvl;
        let mut t = t;
        while let Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) = t {
            self.mark_term(env, lvl, a);
            env.extra.push(Val::var(lvl));
            lvl += 1;
            t = &**b;
        }
        match t {
            Term::Var(i) => {
                if let Some(v) = env.var(*i) {
                    self.mark_base_only(lvl, v);
                }
            }
            Term::Global(_) | Term::Type | Term::LType | Term::Lit(_) | Term::Error => {}
            Term::Meta(m) => self.mark_meta(lvl, *m),
            Term::InsertedMeta(m, mask) => {
                // The arguments that `eval` applies the meta to.
                let args: Vec<&Val> = mask
                    .iter()
                    .enumerate()
                    .filter(|&(l, bound)| *bound && l < env.len())
                    .filter_map(|(l, _)| env.at(l))
                    .collect();
                if !self.metas.is_solved(*m) {
                    self.metas.make_base_only(*m);
                    for a in args {
                        self.mark_base_only(lvl, a);
                    }
                } else if self.solution_marked(*m) && args.into_iter().all(is_bare_var) {
                    // A walked solution applied to variables: nothing new
                    // ([`Metas::base_marked`]).
                } else {
                    self.mark_evaluated(env, lvl, t);
                }
            }
            Term::App(..) => {
                let mut head = t;
                let mut args = Vec::new();
                while let Term::App(f, a, _) = head {
                    args.push(&**a);
                    head = &**f;
                }
                if self.keeps_arguments(env, head) {
                    self.mark_term(env, lvl, head);
                    for a in args {
                        self.mark_term(env, lvl, a);
                    }
                } else if !self.marked_on_vars(env, head, &args) {
                    self.mark_evaluated(env, lvl, t);
                }
            }
            // (A function type or a lambda is not reached here: the binders
            // are walked above.)
            Term::Pi(..) | Term::Lam(..) | Term::Let(..) | Term::Case(..) => {
                self.mark_evaluated(env, lvl, t)
            }
        }
        env.extra.truncate(pushed);
    }

    /// Whether applying the value of `head` in `env` adds the arguments to
    /// a spine and drops nothing ([`Ev::apply`]): a global (a constructor, a
    /// data type or a neutral), an unsolved meta, or a variable bound to a
    /// neutral without a solved meta at its head, a constructor or a data
    /// type.
    fn keeps_arguments(&self, env: &WalkEnv<'_>, head: &Term) -> bool {
        match head {
            Term::Global(_) => true,
            Term::Meta(m) => !self.metas.is_solved(*m),
            Term::Var(i) => match env.var(*i) {
                Some(Val::Neutral(Head::Meta(m), _)) => !self.metas.is_solved(*m),
                Some(Val::Neutral(..) | Val::Con(..) | Val::Data(..)) => true,
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether `head` applied to `args` is a walked solution
    /// ([`Metas::base_marked`]) applied to variables of `env` bound to
    /// variables: its value has nothing more to mark.
    fn marked_on_vars(&self, env: &WalkEnv<'_>, head: &Term, args: &[&Term]) -> bool {
        let var = |a: &&Term| matches!(a, Term::Var(i) if env.var(*i).is_some_and(is_bare_var));
        matches!(head, Term::Meta(m) if self.solution_marked(*m)) && args.iter().all(var)
    }

    /// [`Ev::mark_base_only`] of the value of `t` in `env`.
    fn mark_evaluated(&self, env: &WalkEnv<'_>, lvl: u32, t: &Term) {
        let v = self.eval(&env.to_vec(), t);
        self.mark_base_only(lvl, &v);
    }

    /// After `m` is solved: the metas in the solution of a base-only meta
    /// are base-only too.
    fn propagate_base_only(&self, m: MetaId) {
        if self.metas.is_base_only(m) {
            self.mark_solution(0, m);
        }
    }

    /// Whether `v` (at level `lvl`) has a refinement anywhere: `subsetOf a
    /// p`, also written through a type alias ([`Ev::unalias`]), in it, in
    /// the arguments of type formers, constructors and neutrals, in function
    /// types and in the bodies of lambdas. A function on types not applied
    /// to all its parameters (`nzOf` in `Wrap nzOf`, with `nzOf a = {d :
    /// Int | d /= 0}`) has one when its body gives one: instance search
    /// applies it (a constraint `Dflt (f Int)` of `impl Dflt (Wrap f)`). A
    /// match stuck on a variable has one when its environment has one or its
    /// alternatives may give one ([`Ev::gives_refinement`]). An unsolved
    /// meta has none. Past the stack budget of the front end, the answer is
    /// yes (and the evaluation is out of fuel, E1220).
    pub fn refined_anywhere(&self, lvl: u32, v: &Val) -> bool {
        if cirka_diagnostics::stack::exhausted() {
            self.stopped_by_stack();
            return true;
        }
        let v = self.unalias(v);
        match v.as_ref() {
            Val::Neutral(h, sp) => {
                if matches!(h, Head::Global(g) if Some(*g) == self.prog.builtins.subset_of) {
                    return true;
                }
                if let Some(f) = self.type_function_value(&v) {
                    return self.refined_anywhere(lvl, &f);
                }
                sp.iter().any(|e| match e {
                    Elim::App(a, _) => self.refined_anywhere(lvl, a),
                    Elim::Case(env, c) => self.case_refined(lvl, env, c),
                })
            }
            Val::Data(_, args) => args.iter().any(|(a, _)| self.refined_anywhere(lvl, a)),
            Val::Con(_, args) => args.iter().any(|a| self.refined_anywhere(lvl, a)),
            Val::Pi(_, _, _, a, c) | Val::Lam(_, _, _, a, c) => {
                self.refined_anywhere(lvl, a)
                    || self.refined_anywhere(lvl + 1, &self.inst(c, Val::var(lvl)))
            }
            Val::Type | Val::LType | Val::Lit(_) | Val::Error => false,
        }
    }

    /// The value of `v` when it is a definition of a function on types
    /// ([`Ev::type_valued`]) applied to fewer arguments than make it a type
    /// (which [`Ev::unalias`] unfolds): the function, `\a => {d : Int | d /=
    /// 0}` for `nzOf`. `None` for anything else.
    fn type_function_value(&self, v: &Val) -> Option<Val> {
        let Val::Neutral(Head::Global(g), sp) = v else {
            return None;
        };
        if !matches!(self.prog.get(*g), Global::Def { body: Some(_), .. })
            || !self.type_valued(*g)
            || !sp.iter().all(|e| matches!(e, Elim::App(..)))
        {
            return None;
        }
        self.unfold(v)
    }

    /// Whether a match stuck on a neutral, with the environment `env`, may
    /// give a refinement ([`Ev::refined_anywhere`]): its environment has
    /// one, or its alternatives name a global that gives one
    /// ([`Ev::gives_refinement`]).
    fn case_refined(&self, lvl: u32, env: &Env, c: &Rc<Case>) -> bool {
        if env.iter().any(|a| self.refined_anywhere(lvl, a)) {
            return true;
        }
        let mut seen = HashSet::new();
        term_any(
            &Term::Case(c.clone()),
            &mut |t| matches!(t, Term::Global(g) if self.gives_refinement_in(*g, &mut seen)),
        )
    }

    /// Whether the global `g`, named in a type, may give a refinement:
    /// `subsetOf` (`{x : A | p}`), or a definition of a type
    /// ([`Ev::type_valued`]) whose body names a global that does. A
    /// definition that only names itself and types without refinements
    /// does not (`tuple (S n) = Pair Int (tuple n)`). Read from the bodies
    /// as written, without evaluating them. Past the stack budget of the
    /// front end, the answer is yes (and the evaluation is out of fuel,
    /// E1220).
    pub fn gives_refinement(&self, g: GName) -> bool {
        self.gives_refinement_in(g, &mut HashSet::new())
    }

    /// [`Ev::gives_refinement`], with the definitions already looked at in
    /// `seen` (each body is read once: one that gives a refinement ends the
    /// search).
    fn gives_refinement_in(&self, g: GName, seen: &mut HashSet<GName>) -> bool {
        if Some(g) == self.prog.builtins.subset_of {
            return true;
        }
        if !seen.insert(g) {
            return false;
        }
        if cirka_diagnostics::stack::exhausted() {
            self.stopped_by_stack();
            return true;
        }
        match self.prog.get(g) {
            Global::Def { body: Some(b), .. } if self.type_valued(g) => term_any(
                b,
                &mut |t| matches!(t, Term::Global(h) if self.gives_refinement_in(*h, seen)),
            ),
            _ => false,
        }
    }

    /// Whether `g` is a definition whose value, applied to all its
    /// parameters, is a type: a type alias (`nz : Type`, `bounded : Int ->
    /// Type`), whose body may be a refinement.
    pub fn type_valued(&self, g: GName) -> bool {
        let Global::Def { ty, .. } = self.prog.get(g) else {
            return false;
        };
        let mut end = ty;
        while let Term::Pi(_, _, _, _, b) = end {
            end = b;
        }
        matches!(end, Term::Type | Term::LType)
    }

    /// The first refinement in `v` that [`Ev::refined_anywhere`] finds, as
    /// `subsetOf a p` (type aliases unfolded), outside function types and
    /// lambdas, for the diagnostics.
    pub fn first_refinement(&self, v: &Val) -> Option<Val> {
        if cirka_diagnostics::stack::exhausted() {
            return None;
        }
        let v = self.unalias(v);
        let subset = self.prog.builtins.subset_of;
        if matches!(v.as_ref(), Val::Neutral(Head::Global(g), _) if Some(*g) == subset) {
            return Some(v.into_owned());
        }
        match v.as_ref() {
            Val::Neutral(_, sp) => sp.iter().find_map(|e| match e {
                Elim::App(a, _) => self.first_refinement(a),
                Elim::Case(..) => None,
            }),
            Val::Data(_, args) => args.iter().find_map(|(a, _)| self.first_refinement(a)),
            Val::Con(_, args) => args.iter().find_map(|a| self.first_refinement(a)),
            _ => None,
        }
    }

    /// `v` (at level `lvl`) without refinements, for a base-only meta
    /// ([`Metas::base_only`]) to take. With `everywhere`, every refinement
    /// is left out, type aliases unfolded where they give one: the default
    /// of such a meta (`coerce.rs`). Otherwise only those that [`Ev::sub`]
    /// may forget where a value of type `v` is used as a value of the
    /// result: the refinement of the type itself and those inside the
    /// covariant arguments of type formers (`List {d : Int | d /= 0}` gives
    /// `List Int`). `None` when a refinement is elsewhere (inside an
    /// invariant or contravariant argument, a function type, a function on
    /// types or a stuck match), where the type without it would not be one
    /// that a value of type `v` is.
    pub fn strip_refinements(&self, lvl: u32, v: &Val, everywhere: bool) -> Option<Val> {
        self.strip(lvl, v, Variance::Co, everywhere)
    }

    fn strip(&self, lvl: u32, v: &Val, pol: Variance, all: bool) -> Option<Val> {
        if !self.refined_anywhere(lvl, v) {
            return Some(v.clone());
        }
        if cirka_diagnostics::stack::exhausted() {
            return None;
        }
        let v = self.unalias(v);
        if let Some((base, _)) = self.refinement(&v) {
            if !all && pol != Variance::Co {
                return None;
            }
            return self.strip(lvl, &base, pol, all);
        }
        let arg = |a: &Val, inner: Variance| {
            let pol = if all { Variance::Co } else { pol.then(inner) };
            self.strip(lvl, a, pol, all)
        };
        Some(match v.as_ref() {
            Val::Data(d, args) => {
                let mut out = Vec::with_capacity(args.len());
                for (k, (a, i)) in args.iter().enumerate() {
                    out.push((arg(a, self.prog.variance(*d, k))?, *i));
                }
                Val::Data(*d, out)
            }
            Val::Neutral(h, sp) => {
                // A function on types whose body gives a refinement: where
                // it is applied is not known here.
                if let Some(f) = self.type_function_value(&v) {
                    return if all {
                        self.strip(lvl, &f, pol, all)
                    } else {
                        None
                    };
                }
                let former = match h {
                    Head::Global(g) if self.prog.is_prim_type(*g) => Some(*g),
                    _ => None,
                };
                let mut out = Vec::with_capacity(sp.len());
                for (k, e) in sp.iter().enumerate() {
                    out.push(match e {
                        Elim::App(a, i) => {
                            let inner = former.map_or(Variance::Inv, |g| self.prog.variance(g, k));
                            Elim::App(arg(a, inner)?, *i)
                        }
                        Elim::Case(env, c) if !self.case_refined(lvl, env, c) => e.clone(),
                        Elim::Case(..) => return None,
                    });
                }
                Val::Neutral(h.clone(), out)
            }
            Val::Con(c, args) => {
                let mut out = Vec::with_capacity(args.len());
                for a in args {
                    out.push(arg(a, Variance::Inv)?);
                }
                Val::Con(*c, out)
            }
            Val::Pi(x, m, i, a, c) | Val::Lam(x, m, i, a, c) if all => {
                let a = Rc::new(self.strip(lvl, a, Variance::Co, true)?);
                let b = self.strip(lvl + 1, &self.inst(c, Val::var(lvl)), Variance::Co, true)?;
                // The body read back under the binder, in an environment
                // of the variables of the context.
                let c = Closure {
                    env: (0..lvl).map(Val::var).collect(),
                    body: Rc::new(self.quote(lvl + 1, &b)),
                };
                if matches!(v.as_ref(), Val::Pi(..)) {
                    Val::Pi(x.clone(), *m, *i, a, c)
                } else {
                    Val::Lam(x.clone(), *m, *i, a, c)
                }
            }
            _ => return None,
        })
    }

    /// The predicate `p` of a precondition: the type `{u : () | p}`
    /// (`subsetOf () p`, not reduced) of an erased implicit parameter,
    /// which `requires` declares in the v2 syntax (12-cirkalang.md §9.1).
    pub fn precondition(&self, m: Mult, i: Icit, dom: &Val) -> Option<Val> {
        if m != Mult::Zero || i != Icit::Impl {
            return None;
        }
        let b = &self.prog.builtins;
        let (sub, unit) = (b.subset_of?, b.unit?);
        // Asked of the erased implicit parameters of every function type
        // compared: nothing is copied but the predicate found. A match that
        // evaluation left stuck on a closed call is selected
        // (`{0 r : if c then {u : () | p} else ()}`, BUG-0250): the type is
        // a precondition as before the match was left stuck.
        let dom = self.force_ref(dom);
        let stuck = matches!(dom.as_ref(), Val::Neutral(Head::Global(_), sp) if has_case(sp));
        let dom = if stuck {
            Cow::Owned(self.select_stuck(dom.into_owned()))
        } else {
            dom
        };
        let Val::Neutral(Head::Global(g), spine) = dom.as_ref() else {
            return None;
        };
        let [Elim::App(a, _), Elim::App(p, _)] = spine.as_slice() else {
            return None;
        };
        if *g != sub {
            return None;
        }
        let is_unit = matches!(
            self.whnf_ref(a).as_ref(),
            Val::Data(d, ps) if *d == unit && ps.is_empty()
        );
        is_unit.then(|| p.clone())
    }

    // ---- quoting ----

    /// Reads back a value as a term at level `lvl` (no unfolding). A match
    /// that evaluation left stuck on a closed call ([`Ev::case_in_eval`])
    /// is selected, and the read back is demanded ([`Unfold::Conv`]): the
    /// term is the one read back before such matches were left stuck
    /// (BUG-0250). The terms read back go into the elaborated program (the
    /// solutions of implicit and instance arguments, which lowering takes
    /// only with matches on variables), into keys and into diagnostics.
    pub fn quote(&self, lvl: u32, v: &Val) -> Term {
        self.demanded(|| self.quote_with(lvl, v, Unfold::Conv))
    }

    /// Reads back a value as it is: no unfolding, and a match left stuck on
    /// a closed call ([`Ev::case_in_eval`]) kept, read back with nothing
    /// demanded. It uses no fuel, so its result does not depend on the fuel
    /// left, and it is never `Error` for running out of it (BUG-0250, round
    /// 5). Keys of values use it (the checker's translation to SMT,
    /// [`Ev::folded_key`]): read back by [`Ev::quote`], two different
    /// values whose selection ran out of fuel would both be `Error`, and
    /// share a key. Equal values may have different keys (a match stuck on
    /// a closed call, and the alternative it selects): that only shares
    /// less.
    pub fn quote_structural(&self, lvl: u32, v: &Val) -> Term {
        let demand = self.demand.replace(0);
        let t = self.quote_with(lvl, v, Unfold::No);
        self.demand.set(demand);
        t
    }

    /// Reads back with definitions unfolded (normal form).
    pub fn normalize(&self, lvl: u32, v: &Val) -> Term {
        self.quote_with(lvl, v, Unfold::Full)
    }

    /// The data type `d` applied to `args`, compared after evaluation: its
    /// arguments in normal form. The cycle checks of the types of exports
    /// use it (E1277 in the elaborator, the C header's `spell`) to see the
    /// same instantiated type again (`Node CInt` behind `Ptr (Node CInt)`).
    /// The arguments are read back at the level [`DATA_KEY_LVL`], above any
    /// context: distinct variables stay distinct.
    pub fn data_key(&self, d: GName, args: &[(Val, Icit)]) -> DataKey {
        let args = args
            .iter()
            .map(|(a, _)| self.normalize(DATA_KEY_LVL, a))
            .collect();
        (d, args)
    }

    /// A key of the type `v` as it is written, its definitions not
    /// unfolded: `v` read back at [`DATA_KEY_LVL`] (as [`Ev::data_key`]
    /// reads), printed. The walks of the types of exports (E1277 in the
    /// elaborator, the C header's `spell`) remember what they found for a
    /// function pointer type by it (BUG-0199). Unlike a normal form, it
    /// does not grow when aliases nest: with `f16` an alias of
    /// `FunPtr (f15 -> f15 -> f15 -> f15 -> CInt)`, and so on down to `f0`,
    /// the normal form of `f16` has about 4^16 nodes (what
    /// [`Ev::data_key`] would build for `FunPtr f16`), while this key of
    /// the argument of its `FunPtr` is the few nodes of
    /// `f15 -> f15 -> f15 -> f15 -> CInt`.
    ///
    /// Equal keys mean equal types: the values read back to the same term,
    /// the variables of distinct levels stay distinct, and the printing of
    /// a term (its derived `Debug`) is one to one, but for the literals
    /// that the evaluator does not tell apart (every `NaN` prints alike).
    /// `Term`'s `==` would not do: it takes the literals `0.0` and `-0.0`
    /// for one. Two spellings of one type (an alias and its body) get
    /// different keys, which only shares less.
    pub fn folded_key(&self, v: &Val) -> String {
        format!("{:?}", self.quote_structural(DATA_KEY_LVL, v))
    }

    /// Reads back with the definitions unfolded that reduce to a value
    /// with a head (a constructor, a literal, a type or a function), and
    /// the others (stuck on a variable) kept folded: `plus (S k) m` becomes
    /// `S (plus k m)` and `plus m k` stays. Used to find subterms of goals
    /// (`rewrite`, `with`).
    pub fn normalize_folded(&self, lvl: u32, v: &Val) -> Term {
        self.demanded(|| self.quote_with(lvl, v, Unfold::Folded))
    }

    /// `f` run as a demanded reduction ([`Ev::case_in_eval`]): the matches
    /// that evaluation meets reduce their scrutinees.
    fn demanded<T>(&self, f: impl FnOnce() -> T) -> T {
        self.demand.set(self.demand.get() + 1);
        let r = f();
        self.demand.set(self.demand.get() - 1);
        r
    }

    /// A match that evaluation left stuck on a call of a definition or a
    /// primitive ([`Ev::case_in_eval`]) selected: [`Ev::select_closed`],
    /// or `v` as it is.
    fn select_stuck(&self, v: Val) -> Val {
        self.select_closed(&v).unwrap_or(v)
    }

    /// A match that evaluation left stuck on a call of a definition or a
    /// primitive ([`Ev::case_in_eval`]) selected, when the call reduces: the
    /// call is reduced to weak head normal form, and the eliminations from
    /// the first match on are applied to it under demand, so only the
    /// alternative selected is evaluated. That is the value that evaluation
    /// gave before matches were left stuck (BUG-0250): the scrutinee was
    /// reduced, and the alternative was not reduced further. `None` when
    /// `v` has no such match, or the call does not reduce (a primitive on a
    /// variable, `primEqInt n 0`): the match is stuck on a variable, as it
    /// was before.
    fn select_closed(&self, v: &Val) -> Option<Val> {
        let Val::Neutral(Head::Global(g), sp) = v else {
            return None;
        };
        let n = sp.iter().position(|e| matches!(e, Elim::Case(..)))?;
        let (args, rest) = sp.split_at(n);
        self.demanded(|| {
            let u = self.unfold(&Val::Neutral(Head::Global(*g), args.to_vec()))?;
            let s = self.whnf(u);
            Some(self.apply_elims(s, rest.to_vec()))
        })
    }

    /// Unfolds definitions one at a time, stopping before an unfolding that
    /// gets stuck on a `case` (so `rev (x :: xs)` becomes
    /// `append (rev xs) [x]`, not a stuck match on `xs`).
    ///
    /// A match that evaluation left stuck on a closed call is selected first
    /// ([`Ev::select_stuck`], BUG-0250): the value is the one that the
    /// evaluation gave before the match was left stuck, and the steps start
    /// from it.
    fn whnf_folded(&self, v: Val) -> Val {
        let mut v = self.select_stuck(self.force(v));
        loop {
            let Some(u) = self.unfold(&v) else {
                return v;
            };
            let u = self.force(u);
            if matches!(&u, Val::Neutral(_, sp) if sp.iter().any(|e| matches!(e, Elim::Case(..)))) {
                return v;
            }
            v = u;
        }
    }

    fn quote_with(&self, lvl: u32, v: &Val, unfold: Unfold) -> Term {
        let v = match unfold {
            Unfold::Full => self.whnf(v.clone()),
            Unfold::Folded => self.whnf_folded(v.clone()),
            Unfold::No => self.force(v.clone()),
            Unfold::Conv => self.select_stuck(self.force(v.clone())),
        };
        match &v {
            Val::Neutral(h, sp) => {
                let mut t = match h {
                    Head::Var(x) => Term::Var(lvl.saturating_sub(x + 1)),
                    Head::Meta(m) => Term::Meta(*m),
                    Head::Global(g) => Term::Global(*g),
                };
                for e in sp {
                    t = match e {
                        Elim::App(a, i) => {
                            Term::App(Rc::new(t), Rc::new(self.quote_with(lvl, a, unfold)), *i)
                        }
                        Elim::Case(env, c) => {
                            Term::Case(Rc::new(self.quote_case(lvl, t, env, c, unfold)))
                        }
                    };
                }
                t
            }
            Val::Con(c, args) => {
                let (np, icits) = match self.prog.get(*c) {
                    Global::Con {
                        nparams,
                        field_icits,
                        ..
                    } => (*nparams, field_icits.clone()),
                    _ => (0, Vec::new()),
                };
                let mut t = Term::Global(*c);
                for (k, a) in args.iter().enumerate() {
                    let i = if k < np {
                        Icit::Impl
                    } else {
                        icits.get(k - np).copied().unwrap_or(Icit::Expl)
                    };
                    t = Term::App(Rc::new(t), Rc::new(self.quote_with(lvl, a, unfold)), i);
                }
                t
            }
            Val::Data(d, args) => {
                let mut t = Term::Global(*d);
                for (a, i) in args {
                    t = Term::App(Rc::new(t), Rc::new(self.quote_with(lvl, a, unfold)), *i);
                }
                t
            }
            Val::Lam(x, m, i, a, c) => Term::Lam(
                x.clone(),
                *m,
                *i,
                Rc::new(self.quote_with(lvl, a, unfold)),
                Rc::new(self.quote_with(lvl + 1, &self.inst(c, Val::var(lvl)), unfold)),
            ),
            Val::Pi(x, m, i, a, c) => {
                // A precondition is read back as written: `subsetOf () p`
                // would reduce to `()`, which unification does not take
                // for it (a goal of `with` or `rewrite` keeps it, and a
                // mismatch shows it unfolded). A match left stuck on a
                // closed call in it is selected ([`Unfold::Conv`],
                // BUG-0250), as everywhere a value is read back.
                let dom = if matches!(unfold, Unfold::Full | Unfold::Folded)
                    && self.precondition(*m, *i, a).is_some()
                {
                    Unfold::Conv
                } else {
                    unfold
                };
                Term::Pi(
                    x.clone(),
                    *m,
                    *i,
                    Rc::new(self.quote_with(lvl, a, dom)),
                    Rc::new(self.quote_with(lvl + 1, &self.inst(c, Val::var(lvl)), unfold)),
                )
            }
            Val::Type => Term::Type,
            Val::LType => Term::LType,
            Val::Lit(l) => Term::Lit(l.clone()),
            Val::Error => Term::Error,
        }
    }

    fn quote_case(&self, lvl: u32, scrut: Term, env: &Env, c: &Case, unfold: Unfold) -> Case {
        let ret = self.quote_with(lvl, &self.eval(env, &c.ret), unfold);
        let alts = c
            .alts
            .iter()
            .map(|a| match a {
                Alt::Con {
                    con, fields, body, ..
                } => {
                    let mut e = env.clone();
                    let mut fs = Vec::new();
                    for (k, (x, m, ty)) in fields.iter().enumerate() {
                        let tv = self.eval(&e, ty);
                        fs.push((x.clone(), *m, self.quote_with(lvl + k as u32, &tv, unfold)));
                        e.push(Val::var(lvl + k as u32));
                    }
                    let b = self.eval(&e, body);
                    Alt::Con {
                        con: *con,
                        fields: fs,
                        refine: Vec::new(),
                        body: self.quote_with(lvl + fields.len() as u32, &b, unfold),
                    }
                }
                Alt::Lit { lit, body } => Alt::Lit {
                    lit: lit.clone(),
                    body: self.quote_with(lvl, &self.eval(env, body), unfold),
                },
            })
            .collect();
        let default = c
            .default
            .as_ref()
            .map(|d| self.quote_with(lvl, &self.eval(env, d), unfold));
        Case {
            scrut,
            ret,
            alts,
            default,
        }
    }

    // ---- unification ----

    /// Subsumption: `actual` can be used where `expected` is wanted
    /// (spec-v0.0.2.md §5.1). `Type ⊑ LType`, function types are
    /// contravariant in their domains, and everything else is unified.
    /// With [`Ev::strict_refinements`], the arguments of a data type or a
    /// primitive type former are compared by their variance
    /// ([`Ev::sub_args`], BUG-0080). An unsolved meta checked against
    /// `LType` is taken to be `Type` (type variables are shareable by
    /// default) unless `ltype_default`.
    pub fn sub(
        &self,
        lvl: u32,
        expected: &Val,
        actual: &Val,
        ltype_default: bool,
    ) -> Result<(), UnifyError> {
        let e = self.force_ref(expected);
        let a = self.force_ref(actual);
        match (e.as_ref(), a.as_ref()) {
            (Val::LType, Val::Type) => Ok(()),
            (Val::LType, Val::Neutral(Head::Meta(_), _)) if !ltype_default => {
                self.unify(lvl, &Val::Type, &a)
            }
            (Val::Pi(_, m1, i1, d1, c1), Val::Pi(_, m2, i2, d2, c2)) if m1 == m2 && i1 == i2 => {
                match self.unify_preconditions(lvl, *m1, *i1, d1, d2) {
                    Some(r) => r?,
                    None => self.sub_part(lvl, d2, d1, ltype_default)?,
                }
                let x = Val::var(lvl);
                self.sub_part(
                    lvl + 1,
                    &self.inst(c1, x.clone()),
                    &self.inst(c2, x),
                    ltype_default,
                )
            }
            _ if self.strict_refinements => self.sub_args(lvl, &e, &a, ltype_default),
            _ => self.unify(lvl, &e, &a),
        }
    }

    /// [`Ev::sub`] of two types that are not both function types, with
    /// [`Ev::strict_refinements`] (BUG-0080). The arguments of the same
    /// type former are compared by its variance ([`Program::variance`],
    /// [`Ev::sub_arg`]). A meta applied to arguments against a type former
    /// applied to some is solved as [`Ev::unify`] solves it, with its last
    /// argument compared by variance too ([`Ev::sub_flex`]). A type alias
    /// is unfolded when that gives types to compare so (`MyList {d : Int |
    /// d /= 0}` is a `List {d : Int | d /= 0}`). Anything else is unified.
    fn sub_args(&self, lvl: u32, e: &Val, a: &Val, ltype_default: bool) -> Result<(), UnifyError> {
        match (e, a) {
            (Val::Data(d1, xs), Val::Data(d2, ys)) if d1 == d2 && xs.len() == ys.len() => {
                for (k, ((x, _), (y, _))) in xs.iter().zip(ys).enumerate() {
                    self.sub_arg(lvl, self.prog.variance(*d1, k), x, y, ltype_default)?;
                }
                Ok(())
            }
            (Val::Neutral(Head::Global(g1), s1), Val::Neutral(Head::Global(g2), s2))
                if g1 == g2 && self.prog.is_prim_type(*g1) && s1.len() == s2.len() =>
            {
                for (k, (x, y)) in s1.iter().zip(s2).enumerate() {
                    match (x, y) {
                        (Elim::App(x, _), Elim::App(y, _)) => {
                            let v = self.prog.variance(*g1, k);
                            self.sub_arg(lvl, v, x, y, ltype_default)?
                        }
                        _ => return Err(UnifyError::Mismatch),
                    }
                }
                Ok(())
            }
            (Val::Neutral(Head::Meta(m), sp), r) if self.former_applied(r) => {
                self.sub_flex(lvl, *m, sp, r, true, ltype_default)
            }
            (r, Val::Neutral(Head::Meta(m), sp)) if self.former_applied(r) => {
                self.sub_flex(lvl, *m, sp, r, false, ltype_default)
            }
            _ => {
                // A type alias, unfolded, may be a type former to compare
                // by variance, also against a meta applied to arguments
                // (`myIO (List Int)` against `?m (List nz)`, as `IO (List
                // Int)` is). Otherwise the unifier unfolds definitions as
                // it needs to: a type function applied to a meta (`F ?a =?
                // F Int`) is solved by its arguments, not by its body stuck
                // on the meta.
                if self.aliased(e) || self.aliased(a) {
                    let (ue, ua) = (self.unalias(e), self.unalias(a));
                    if self.rigid_type(&ue) && self.rigid_type(&ua) {
                        return self.sub(lvl, &ue, &ua, ltype_default);
                    }
                    match (ue.as_ref(), ua.as_ref()) {
                        (Val::Neutral(Head::Meta(m), sp), r)
                            if self.former_applied(r)
                                && (applied(sp) || self.metas.is_base_only(*m)) =>
                        {
                            return self.sub_flex(lvl, *m, sp, r, true, ltype_default);
                        }
                        (r, Val::Neutral(Head::Meta(m), sp))
                            if self.former_applied(r) && applied(sp) =>
                        {
                            return self.sub_flex(lvl, *m, sp, r, false, ltype_default);
                        }
                        _ => {}
                    }
                }
                self.unify(lvl, e, a)
            }
        }
    }

    /// Whether `v` is a type alias applied to its arguments, or a match
    /// left stuck on a global ([`Ev::reduces_as_type`]).
    fn aliased(&self, v: &Val) -> bool {
        matches!(v, Val::Neutral(Head::Global(g), sp) if self.reduces_as_type(*g, sp))
    }

    /// Whether `v` is a type whose shape [`Ev::sub`] compares: a sort, a
    /// function type, or a type former applied to arguments.
    fn rigid_type(&self, v: &Val) -> bool {
        match v {
            Val::Type | Val::LType | Val::Pi(..) | Val::Data(..) => true,
            Val::Neutral(Head::Global(g), _) => self.prog.is_prim_type(*g),
            _ => false,
        }
    }

    /// Whether `v` is a type former applied to arguments, whose variance
    /// [`Ev::sub_args`] knows.
    fn former_applied(&self, v: &Val) -> bool {
        match v {
            Val::Data(_, args) => !args.is_empty(),
            Val::Neutral(Head::Global(g), sp) => {
                self.prog.is_prim_type(*g) && matches!(sp.last(), Some(Elim::App(..)))
            }
            _ => false,
        }
    }

    /// `?m sp` against `rigid`, a type former applied to arguments, where
    /// `?m sp` is the expected type when `flex_expected` (BUG-0080). Solved
    /// by pattern unification, as [`Ev::unify`] solves it, or else
    /// first-order (as [`Ev::first_order`]: `?m := IO` for `?m Int`
    /// against `IO {r : Int | r > 0}`), with the last arguments compared
    /// by the variance of the type former instead of exactly: `pure (pos
    /// 3)` is an `IO Int`. A base-only meta ([`Metas::base_only`]) that is
    /// the expected type takes the type without the refinements that may
    /// be forgotten there ([`Ev::strip_refinements`]): `?a` against `List
    /// {d : Int | d /= 0}` is `List Int` (BUG-0081); as the type found, it
    /// takes no refinement ([`Ev::solve`]).
    fn sub_flex(
        &self,
        lvl: u32,
        m: MetaId,
        sp: &[Elim],
        rigid: &Val,
        flex_expected: bool,
        ltype_default: bool,
    ) -> Result<(), UnifyError> {
        let strip = flex_expected && self.metas.is_base_only(m);
        let solved = if strip {
            match self.strip_refinements(lvl, rigid, false) {
                Some(r) => self.solve(lvl, m, sp, &r),
                None if self.is_pattern(sp) => Err(UnifyError::Mismatch),
                None => Err(UnifyError::Meta),
            }
        } else {
            self.solve(lvl, m, sp, rigid)
        };
        match solved {
            Ok(()) => return Ok(()),
            // A base-only meta that pattern unification would solve, but
            // not with a refined type: no first-order approximation
            // ([`Ev::solve`]).
            Err(UnifyError::Mismatch) => return Err(UnifyError::Mismatch),
            Err(UnifyError::Meta) => {}
        }
        let Some((Elim::App(x, _), init)) = sp.split_last() else {
            return Err(UnifyError::Meta);
        };
        let (g, f, y, k) = match rigid {
            Val::Data(d, args) => {
                let Some(((y, _), rest)) = args.split_last() else {
                    return Err(UnifyError::Meta);
                };
                (*d, Val::Data(*d, rest.to_vec()), y, rest.len())
            }
            Val::Neutral(Head::Global(g), s) => {
                let Some((Elim::App(y, _), rest)) = s.split_last() else {
                    return Err(UnifyError::Meta);
                };
                let f = Val::Neutral(Head::Global(*g), rest.to_vec());
                (*g, f, y, rest.len())
            }
            _ => return Err(UnifyError::Meta),
        };
        let f = if strip {
            self.strip_refinements(lvl, &f, false)
                .ok_or(UnifyError::Mismatch)?
        } else {
            f
        };
        // Undone when the arguments differ (BUG-0327, [`Metas::trial`]).
        self.metas.trial(|| {
            self.unify(lvl, &Val::Neutral(Head::Meta(m), init.to_vec()), &f)?;
            let v = self.prog.variance(g, k);
            if flex_expected {
                self.sub_arg(lvl, v, x, y, ltype_default)
            } else {
                self.sub_arg(lvl, v, y, x, ltype_default)
            }
        })
    }

    /// [`Ev::sub`] on the arguments `expected` and `actual` of a type
    /// former, at a place of variance `v` (BUG-0080): at a covariant one as
    /// [`Ev::sub_co`], at a contravariant one the other way round, and at
    /// an invariant one exactly ([`Ev::unify_part`]).
    fn sub_arg(
        &self,
        lvl: u32,
        v: Variance,
        expected: &Val,
        actual: &Val,
        ltype_default: bool,
    ) -> Result<(), UnifyError> {
        match v {
            Variance::Co => self.sub_co(lvl, expected, actual, ltype_default),
            Variance::Contra => self.sub_co(lvl, actual, expected, ltype_default),
            Variance::Inv => self.unify_part(lvl, expected, actual),
        }
    }

    /// [`Ev::sub`] at a covariant place (BUG-0080): the refinement of
    /// `actual` may be forgotten (a `{d : Int | d /= 0}` is an `Int`), but
    /// none added (an `Int` used as a `{d : Int | d /= 0}` would need a
    /// check of each value there), except by a meta, which takes a refined
    /// type as it is: a base-only one ([`Metas::base_only`]) takes the base
    /// type instead, forgetting the refinement (BUG-0081). Two refinements
    /// have the same predicate, on bases compared the same way: that one
    /// predicate implies another is not proved here.
    fn sub_co(
        &self,
        lvl: u32,
        expected: &Val,
        actual: &Val,
        ltype_default: bool,
    ) -> Result<(), UnifyError> {
        let (e, a) = (self.force_ref(expected), self.force_ref(actual));
        match (self.refinement(&e), self.refinement(&a)) {
            (Some((eb, p)), Some((ab, q))) => {
                self.sub_co(lvl, &eb, &ab, ltype_default)?;
                self.unify(lvl, &p, &q)
            }
            (None, Some((ab, _))) => match e.as_ref() {
                Val::Neutral(Head::Meta(m), _) if !self.metas.is_base_only(*m) => {
                    self.unify(lvl, &e, &a)
                }
                _ => self.sub_co(lvl, &e, &ab, ltype_default),
            },
            (Some(_), None) => self.unify_refined(lvl, &e, &a, false),
            (None, None) => self.sub(lvl, &e, &a, ltype_default),
        }
    }

    /// [`Ev::sub`] on the parameter or result types of two function types:
    /// with [`Ev::strict_refinements`], their refinements must be the same
    /// ([`Ev::unify_part`]).
    fn sub_part(
        &self,
        lvl: u32,
        expected: &Val,
        actual: &Val,
        ltype_default: bool,
    ) -> Result<(), UnifyError> {
        if !self.strict_refinements {
            return self.sub(lvl, expected, actual, ltype_default);
        }
        let (e, a) = (self.force_ref(expected), self.force_ref(actual));
        match (self.refinement(&e), self.refinement(&a)) {
            (Some((eb, p)), Some((ab, q))) => {
                self.sub_part(lvl, &eb, &ab, ltype_default)?;
                self.unify(lvl, &p, &q)
            }
            (None, None) => self.sub(lvl, &e, &a, ltype_default),
            _ => self.unify_part(lvl, &e, &a),
        }
    }

    /// [`Ev::unify`] on two parts of types where refinements are compared
    /// exactly: the parameter or result types of two function types, the
    /// arguments of data types, constructors and neutrals (`IO`, a type
    /// variable applied), the bodies of lambdas, the last arguments of the
    /// first-order approximation, and the invariant arguments compared by
    /// [`Ev::sub_arg`]. With [`Ev::strict_refinements`], their refinements
    /// must be the same. A meta takes a refined type as it is; a refinement
    /// on one side only is a mismatch. A refinement written through a type alias
    /// is the refinement it unfolds to ([`Ev::refinement`]): `nz -> Int`
    /// is `{d : Int | d /= 0} -> Int` (BUG-0082; before, an alias was not
    /// unfolded here, because the refinements written through one were not
    /// seen where values were checked against them).
    fn unify_part(&self, lvl: u32, x: &Val, y: &Val) -> Result<(), UnifyError> {
        if !self.strict_refinements {
            return self.unify(lvl, x, y);
        }
        let (x, y) = (self.force_ref(x), self.force_ref(y));
        match (self.refinement(&x), self.refinement(&y)) {
            (Some((a, p)), Some((b, q))) => {
                self.unify_part(lvl, &a, &b)?;
                self.unify(lvl, &p, &q)
            }
            (None, None) => self.unify(lvl, &x, &y),
            (Some(_), None) => self.unify_refined(lvl, &x, &y, false),
            (None, Some(_)) => self.unify_refined(lvl, &y, &x, true),
        }
    }

    /// `refined =? other` ([`Ev::unify_part`]; `other =? refined` when
    /// `flipped`), where only `refined` is a refinement type: a meta takes
    /// it, but a base-only one ([`Metas::base_only`]) does not (BUG-0081).
    fn unify_refined(
        &self,
        lvl: u32,
        refined: &Val,
        other: &Val,
        flipped: bool,
    ) -> Result<(), UnifyError> {
        let (x, y) = if flipped {
            (other, refined)
        } else {
            (refined, other)
        };
        match other {
            Val::Neutral(Head::Meta(m), _) if self.metas.is_base_only(*m) => {
                Err(UnifyError::Mismatch)
            }
            Val::Neutral(Head::Meta(_), _) | Val::Error => self.unify(lvl, x, y),
            _ => Err(UnifyError::Mismatch),
        }
    }

    pub fn unify(&self, lvl: u32, a: &Val, b: &Val) -> Result<(), UnifyError> {
        let a = self.force_ref(a);
        let b = self.force_ref(b);
        // Two calls of one definition or primitive with a match left stuck
        // on them (BUG-0250): a match stuck only because its scrutinee is a
        // closed call is selected first ([`Ev::select_closed`]), as it was
        // when evaluation selected it. Only matches stuck on a variable
        // compare their alternatives ([`Ev::unify_spines`]): compared so,
        // the alternative that the closed call does not select would be
        // evaluated (E1220 or long, where it was never evaluated before).
        // Against anything else, the lazy unfolding below selects it.
        if let (Val::Neutral(Head::Global(g1), s1), Val::Neutral(Head::Global(g2), s2)) =
            (a.as_ref(), b.as_ref())
            && g1 == g2
            && (has_case(s1) || has_case(s2))
        {
            let (sa, sb) = (self.select_closed(&a), self.select_closed(&b));
            if sa.is_some() || sb.is_some() {
                let x = sa.unwrap_or_else(|| a.as_ref().clone());
                let y = sb.unwrap_or_else(|| b.as_ref().clone());
                return self.unify(lvl, &x, &y);
            }
        }
        match self.unify_shallow(lvl, &a, &b) {
            Ok(()) => Ok(()),
            Err(e) => {
                // Unfold definitions and try again: of two definitions, the
                // higher one alone (lazy delta reduction, as in Lean and
                // Coq). With `double n = twice n`, `double ?n =? twice n`
                // becomes `twice ?n =? twice n`, which solves `?n := n`;
                // unfolding both would compare two matches stuck on `?n`
                // and `n` (FEAT-0305: whether `twice` was defined then
                // depended on the order of the declarations).
                let (ua, ub) = match (self.height(&a), self.height(&b)) {
                    (Some(x), Some(y)) if x > y => (self.unfold(&a), None),
                    (Some(x), Some(y)) if x < y => (None, self.unfold(&b)),
                    _ => (self.unfold(&a), self.unfold(&b)),
                };
                match (ua, ub) {
                    (None, None) => Err(e),
                    (Some(x), None) => self.unify(lvl, &x, &b),
                    (None, Some(y)) => self.unify(lvl, &a, &y),
                    (Some(x), Some(y)) => self.unify(lvl, &x, &y),
                }
            }
        }
    }

    /// The height of the definition at the head of `v`, when it has a body
    /// (`Program::heights`).
    fn height(&self, v: &Val) -> Option<u32> {
        match v {
            Val::Neutral(Head::Global(g), _) => match self.prog.get(*g) {
                Global::Def { body: Some(_), .. } => Some(self.prog.height(*g)),
                _ => None,
            },
            _ => None,
        }
    }

    fn unify_shallow(&self, lvl: u32, a: &Val, b: &Val) -> Result<(), UnifyError> {
        use Val::*;
        match (a, b) {
            (Error, _) | (_, Error) => Ok(()),
            (Type, Type) | (LType, LType) => Ok(()),
            (Lit(x), Lit(y)) if x == y => Ok(()),
            (Lam(_, _, _, _, c1), Lam(_, _, _, _, c2)) => {
                let x = Val::var(lvl);
                self.unify_part(lvl + 1, &self.inst(c1, x.clone()), &self.inst(c2, x))
            }
            (Lam(_, _, i, _, c), f) | (f, Lam(_, _, i, _, c)) => {
                let x = Val::var(lvl);
                self.unify_part(
                    lvl + 1,
                    &self.inst(c, x.clone()),
                    &self.apply(f.clone(), x, *i),
                )
            }
            (Pi(_, m1, i1, a1, c1), Pi(_, m2, i2, a2, c2)) => {
                if m1 != m2 || i1 != i2 {
                    return Err(UnifyError::Mismatch);
                }
                match self.unify_preconditions(lvl, *m1, *i1, a1, a2) {
                    Some(r) => r?,
                    None => self.unify_part(lvl, a1, a2)?,
                }
                let x = Val::var(lvl);
                self.unify_part(lvl + 1, &self.inst(c1, x.clone()), &self.inst(c2, x))
            }
            // A constructor at the type level (in an index) may hold a
            // type, as a parameter (`MkProxy {nz}`): with
            // `strict_refinements`, its refinements are the same too
            // (BUG-0080).
            (Con(c1, a1), Con(c2, a2)) if c1 == c2 && a1.len() == a2.len() => {
                for (x, y) in a1.iter().zip(a2) {
                    self.unify_part(lvl, x, y)?;
                }
                Ok(())
            }
            // With `strict_refinements`, the refinements in the arguments
            // of a data type are the same (`unify_part`, BUG-0080): `List
            // {d : Int | d /= 0}` is not `List Int` (`sub` lets one be
            // forgotten where the variance allows).
            (Data(d1, a1), Data(d2, a2)) if d1 == d2 && a1.len() == a2.len() => {
                for ((x, _), (y, _)) in a1.iter().zip(a2) {
                    self.unify_part(lvl, x, y)?;
                }
                Ok(())
            }
            (Neutral(Head::Meta(m1), s1), Neutral(Head::Meta(m2), s2)) if m1 == m2 => {
                self.unify_spines(lvl, s1, s2)
            }
            // Two different metas: the one that sees more variables takes
            // the other as its solution (`?b =? ?c x` under a binder `x`
            // that `?b` cannot mention).
            (Neutral(Head::Meta(m1), s1), Neutral(Head::Meta(m2), s2)) => {
                let (first, sf, rhs_f, second, ss, rhs_s) = if s1.len() >= s2.len() {
                    (*m1, s1, b, *m2, s2, a)
                } else {
                    (*m2, s2, a, *m1, s1, b)
                };
                self.solve(lvl, first, sf, rhs_f)
                    .or_else(|_| self.solve(lvl, second, ss, rhs_s))
                    .or_else(|_| self.first_order(lvl, first, sf, rhs_f))
            }
            (Neutral(Head::Meta(m), sp), t) | (t, Neutral(Head::Meta(m), sp)) => {
                match self.solve(lvl, *m, sp, t) {
                    // A base-only meta and a refined type (BUG-0081).
                    Err(UnifyError::Mismatch) => Err(UnifyError::Mismatch),
                    Err(UnifyError::Meta) => self.first_order(lvl, *m, sp, t),
                    Ok(()) => Ok(()),
                }
            }
            (Neutral(h1, s1), Neutral(h2, s2)) if h1 == h2 => self.unify_spines(lvl, s1, s2),
            _ => Err(UnifyError::Mismatch),
        }
    }

    /// The types `d1` and `d2` of two parameters with multiplicity `m`
    /// and plicity `i`, when one is a precondition ([`Ev::precondition`]):
    /// the same precondition. `subsetOf () p` reduces to `()`, which would
    /// make any two preconditions the same (and a precondition the same
    /// as none): a function that assumes more would be used where one that
    /// assumes less is wanted, unchecked (12-cirkalang.md §9.1). The
    /// predicates are unified instead, and a precondition is the same only
    /// as a precondition or a type not known yet. `None` when neither is a
    /// precondition.
    fn unify_preconditions(
        &self,
        lvl: u32,
        m: Mult,
        i: Icit,
        d1: &Val,
        d2: &Val,
    ) -> Option<Result<(), UnifyError>> {
        let other = match (self.precondition(m, i, d1), self.precondition(m, i, d2)) {
            (None, None) => return None,
            (Some(p), Some(q)) => return Some(self.unify(lvl, &p, &q)),
            (Some(_), None) => d2,
            (None, Some(_)) => d1,
        };
        Some(match self.force_ref(other).as_ref() {
            Val::Neutral(Head::Meta(_), _) | Val::Error => self.unify(lvl, d1, d2),
            _ => Err(UnifyError::Mismatch),
        })
    }

    fn unify_spines(&self, lvl: u32, s1: &[Elim], s2: &[Elim]) -> Result<(), UnifyError> {
        if s1.len() != s2.len() {
            return Err(UnifyError::Mismatch);
        }
        for (x, y) in s1.iter().zip(s2) {
            match (x, y) {
                (Elim::App(a, _), Elim::App(b, _)) => self.unify_part(lvl, a, b)?,
                // The alternatives are read back as they read before
                // matches were left stuck (BUG-0250): demanded, with the
                // matches stuck on closed calls selected ([`Unfold::Conv`]).
                // The match itself is stuck on a variable: one stuck on a
                // closed call was selected before ([`Ev::unify`]).
                // Read with no unfolding, `if b then (if primEqInt 1 1 then
                // 5 else 6) else 0` kept its inner match and was not
                // `if b then 5 else 0`.
                (Elim::Case(e1, c1), Elim::Case(e2, c2)) => {
                    let (t1, t2) = self.demanded(|| {
                        (
                            self.quote_case(lvl, Term::Error, e1, c1, Unfold::Conv),
                            self.quote_case(lvl, Term::Error, e2, c2, Unfold::Conv),
                        )
                    });
                    if !case_eq(&t1, &t2) {
                        return Err(UnifyError::Mismatch);
                    }
                }
                _ => return Err(UnifyError::Mismatch),
            }
        }
        Ok(())
    }

    /// `?m sp a =? h args b` outside the pattern fragment: the first-order
    /// approximation `?m sp =? h args`, `a =? b` (a type constructor
    /// variable applied to an unknown argument, `?m ?a =? IO Unit`), with
    /// the refinements of `a` and `b` the same ([`Ev::unify_part`]).
    fn first_order(&self, lvl: u32, m: MetaId, sp: &[Elim], rhs: &Val) -> Result<(), UnifyError> {
        let Some((Elim::App(a, _), init)) = sp.split_last() else {
            return Err(UnifyError::Meta);
        };
        let (f, b) = match rhs {
            Val::Data(d, args) if !args.is_empty() => {
                let mut xs = args.clone();
                let Some((b, _)) = xs.pop() else {
                    return Err(UnifyError::Meta);
                };
                (Val::Data(*d, xs), b)
            }
            Val::Neutral(h, s) => match s.split_last() {
                Some((Elim::App(b, _), rest)) => {
                    (Val::Neutral(h.clone(), rest.to_vec()), b.clone())
                }
                _ => return Err(UnifyError::Meta),
            },
            _ => return Err(UnifyError::Meta),
        };
        // `?m sp := h args` is undone when `a =? b` fails (BUG-0327,
        // [`Metas::trial`]).
        self.metas.trial(|| {
            self.unify(lvl, &Val::Neutral(Head::Meta(m), init.to_vec()), &f)?;
            self.unify_part(lvl, a, &b)
        })
    }

    /// Solves `?m sp =? rhs` by pattern unification (`Err(Meta)` when `sp`
    /// is not a pattern or the occurs or scope check fails). A base-only
    /// meta ([`Metas::base_only`], BUG-0081) is not solved by a type with a
    /// refinement anywhere (`Err(Mismatch)`, the only mismatch it gives,
    /// after which the first-order approximation is not tried: it would
    /// take the type former for the meta applied to variables, `?a xs :=
    /// List` for `?a xs =? List {d : Int | d /= 0}`). [`Ev::unify`] then
    /// compares the base type of a refinement at the top (`?a := Int` for
    /// `{d : Int | d /= 0}`), and [`Ev::sub`] gives it the type without the
    /// refinements that it may forget ([`Ev::sub_flex`], [`Ev::sub_co`]);
    /// where a refinement is compared exactly (inside an invariant
    /// argument), that is a mismatch. The metas in the solution of a
    /// base-only meta are base-only too.
    fn solve(&self, lvl: u32, m: MetaId, sp: &[Elim], rhs: &Val) -> Result<(), UnifyError> {
        let mut ren: HashMap<u32, u32> = HashMap::new();
        let mut icits = Vec::new();
        for e in sp {
            let Elim::App(a, i) = e else {
                return Err(UnifyError::Meta);
            };
            match self.force(a.clone()) {
                Val::Neutral(Head::Var(x), s) if s.is_empty() && !ren.contains_key(&x) => {
                    let d = ren.len() as u32;
                    ren.insert(x, d);
                    icits.push(*i);
                }
                _ => return Err(UnifyError::Meta),
            }
        }
        if self.metas.is_base_only(m) && self.refined_anywhere(lvl, rhs) {
            return Err(UnifyError::Mismatch);
        }
        let dom = ren.len() as u32;
        // Read back as before matches were left stuck (BUG-0250): demanded,
        // with the matches stuck on closed calls selected. Kept, the
        // alternatives not selected could mention variables outside the
        // solution's scope, and the meta would not be solved. The metas
        // pruned on the way are restored when a scope or occurs check fails
        // after them (BUG-0327, [`Metas::trial`]).
        let body = self
            .metas
            .trial(|| self.demanded(|| self.rename(m, dom, lvl, &ren, rhs)))?;
        let mut t = body;
        for (k, i) in icits.iter().enumerate().rev() {
            t = Term::Lam(
                format!("x{k}").into(),
                Mult::Many,
                *i,
                Rc::new(Term::Error),
                Rc::new(t),
            );
        }
        let v = self.eval(&Vec::new(), &t);
        self.metas.set(m, v);
        self.propagate_base_only(m);
        Ok(())
    }

    /// Whether the spine `sp` is a pattern ([`Ev::solve`]): distinct
    /// variables.
    fn is_pattern(&self, sp: &[Elim]) -> bool {
        let mut seen = HashSet::new();
        sp.iter().all(|e| match e {
            Elim::App(a, _) => matches!(self.force(a.clone()),
                Val::Neutral(Head::Var(x), s) if s.is_empty() && seen.insert(x)),
            Elim::Case(..) => false,
        })
    }

    /// `?m2 x1 .. xn` where some `xi` are out of the solution's scope and
    /// all are distinct variables: solves `?m2 := \xs. ?m3 (kept xs)` with a
    /// fresh `?m3` and renames `?m3 (kept xs)` (pruning).
    fn prune(
        &self,
        m: MetaId,
        dom: u32,
        cod: u32,
        ren: &HashMap<u32, u32>,
        m2: MetaId,
        sp: &[Elim],
    ) -> Result<Option<Term>, UnifyError> {
        let mut vars = Vec::new();
        for e in sp {
            let Elim::App(a, i) = e else { return Ok(None) };
            match self.force(a.clone()) {
                Val::Neutral(Head::Var(x), s)
                    if s.is_empty() && !vars.iter().any(|(y, _)| *y == x) =>
                {
                    vars.push((x, *i));
                }
                _ => return Ok(None),
            }
        }
        if vars.iter().all(|(x, _)| ren.contains_key(x)) {
            return Ok(None);
        }
        let m3 = self.metas.fresh_pruned(m2);
        // As in `prune_meta_var`: the solution of `?m2` takes the arguments
        // up to the last one out of scope, and passes the others on to `?m3`
        // (η-reduced), so that `?m2` applied to fewer arguments than `sp`
        // has is not left as a lambda with no parameter type (BUG-0285).
        let cut = vars
            .iter()
            .rposition(|(x, _)| !ren.contains_key(x))
            .map_or(0, |p| p + 1);
        let n = cut as u32;
        let mut body = Term::Meta(m3);
        for (k, (x, i)) in vars[..cut].iter().enumerate() {
            if ren.contains_key(x) {
                body = Term::App(Rc::new(body), Rc::new(Term::Var(n - 1 - k as u32)), *i);
            }
        }
        for (k, (_, i)) in vars[..cut].iter().enumerate().rev() {
            body = Term::Lam(
                format!("x{k}").into(),
                Mult::Many,
                *i,
                Rc::new(Term::Error),
                Rc::new(body),
            );
        }
        let v = self.eval(&Vec::new(), &body);
        self.metas.set(m2, v);
        self.propagate_base_only(m2);
        let mut t = Term::Meta(m3);
        for (x, i) in &vars {
            if let Some(y) = ren.get(x) {
                t = Term::App(Rc::new(t), Rc::new(Term::Var(dom - 1 - y)), *i);
            }
        }
        let _ = (m, cod);
        Ok(Some(t))
    }

    /// Makes the unsolved metas in `v` (at level `lvl`) independent of the
    /// variable `x` where they are applied to it (BUG-0022): `?m .. x ..`
    /// is solved as `\ys. ?m' (ys without the positions of x)`. A match on
    /// `x` then refines it without leaving the metas applied to a pattern,
    /// which pattern unification cannot solve.
    pub fn prune_var(&self, lvl: u32, v: &Val, x: u32) {
        match self.force(v.clone()) {
            Val::Neutral(h, sp) => {
                if let Head::Meta(m) = h {
                    self.prune_meta_var(m, &sp, x);
                }
                for e in &sp {
                    if let Elim::App(a, _) = e {
                        self.prune_var(lvl, a, x);
                    }
                }
            }
            Val::Con(_, args) => {
                for a in &args {
                    self.prune_var(lvl, a, x);
                }
            }
            Val::Data(_, args) => {
                for (a, _) in &args {
                    self.prune_var(lvl, a, x);
                }
            }
            Val::Lam(_, _, _, a, c) | Val::Pi(_, _, _, a, c) => {
                self.prune_var(lvl, &a, x);
                self.prune_var(lvl + 1, &self.inst(&c, Val::var(lvl)), x);
            }
            _ => {}
        }
    }

    /// Solves the unsolved `?m` applied to `sp` as a fresh meta applied to
    /// the arguments of `sp` other than the variable `x`.
    fn prune_meta_var(&self, m: MetaId, sp: &[Elim], x: u32) {
        let mut icits = Vec::new();
        let mut keep = Vec::new();
        for e in sp {
            let Elim::App(a, i) = e else { return };
            icits.push(*i);
            keep.push(!matches!(self.force(a.clone()), Val::Neutral(Head::Var(y), s) if y == x && s.is_empty()));
        }
        if keep.iter().all(|k| *k) || self.metas.sol.borrow()[m as usize].is_some() {
            return;
        }
        // The solution takes the arguments up to the last one dropped; those
        // after it are passed on to `?m'` as they are (η-reduced). A meta may
        // be applied to more arguments than the variables it was made in
        // (`?m ?a`, the monad of a statement of a `do` block): a solution
        // taking those too would be left, where the meta stands alone (the
        // implicit monad argument of `>>=`), as a lambda whose parameter has
        // no type (`Term::Error`), and the TT Lint would fail (BUG-0285).
        let cut = keep.iter().rposition(|k| !*k).map_or(0, |p| p + 1);
        icits.truncate(cut);
        keep.truncate(cut);
        let m3 = self.metas.fresh_pruned(m);
        let n = cut as u32;
        let mut body = Term::Meta(m3);
        for (k, i) in icits.iter().enumerate() {
            if keep[k] {
                body = Term::App(Rc::new(body), Rc::new(Term::Var(n - 1 - k as u32)), *i);
            }
        }
        for (k, i) in icits.iter().enumerate().rev() {
            body = Term::Lam(
                format!("x{k}").into(),
                Mult::Many,
                *i,
                Rc::new(Term::Error),
                Rc::new(body),
            );
        }
        let v = self.eval(&Vec::new(), &body);
        self.metas.set(m, v);
        self.propagate_base_only(m);
    }

    /// Renames `v` (at level `cod`) into the solution context of `dom`
    /// variables, with occurs and scope checks. A match left stuck on a
    /// closed call is selected first ([`Ev::select_stuck`], BUG-0250).
    fn rename(
        &self,
        m: MetaId,
        dom: u32,
        cod: u32,
        ren: &HashMap<u32, u32>,
        v: &Val,
    ) -> Result<Term, UnifyError> {
        let v = self.select_stuck(self.force(v.clone()));
        let lift = |ren: &HashMap<u32, u32>| {
            let mut r = ren.clone();
            r.insert(cod, dom);
            r
        };
        Ok(match &v {
            Val::Neutral(h, sp) => {
                if let Head::Meta(m2) = h
                    && *m2 != m
                    && let Some(t) = self.prune(m, dom, cod, ren, *m2, sp)?
                {
                    return Ok(t);
                }
                let mut t = match h {
                    Head::Meta(m2) if *m2 == m => return Err(UnifyError::Meta),
                    Head::Meta(m2) => Term::Meta(*m2),
                    Head::Var(x) => match ren.get(x) {
                        Some(y) => Term::Var(dom - 1 - y),
                        None => return Err(UnifyError::Meta),
                    },
                    Head::Global(g) => Term::Global(*g),
                };
                for e in sp {
                    t = match e {
                        Elim::App(a, i) => {
                            Term::App(Rc::new(t), Rc::new(self.rename(m, dom, cod, ren, a)?), *i)
                        }
                        Elim::Case(env, c) => {
                            Term::Case(Rc::new(self.rename_case(m, dom, cod, ren, t, env, c)?))
                        }
                    };
                }
                t
            }
            Val::Con(c, args) => {
                let (np, icits) = match self.prog.get(*c) {
                    Global::Con {
                        nparams,
                        field_icits,
                        ..
                    } => (*nparams, field_icits.clone()),
                    _ => (0, Vec::new()),
                };
                let mut t = Term::Global(*c);
                for (k, a) in args.iter().enumerate() {
                    let i = if k < np {
                        Icit::Impl
                    } else {
                        icits.get(k - np).copied().unwrap_or(Icit::Expl)
                    };
                    t = Term::App(Rc::new(t), Rc::new(self.rename(m, dom, cod, ren, a)?), i);
                }
                t
            }
            Val::Data(d, args) => {
                let mut t = Term::Global(*d);
                for (a, i) in args {
                    t = Term::App(Rc::new(t), Rc::new(self.rename(m, dom, cod, ren, a)?), *i);
                }
                t
            }
            Val::Lam(x, mm, i, a, c) => Term::Lam(
                x.clone(),
                *mm,
                *i,
                Rc::new(self.rename(m, dom, cod, ren, a)?),
                Rc::new(self.rename(
                    m,
                    dom + 1,
                    cod + 1,
                    &lift(ren),
                    &self.inst(c, Val::var(cod)),
                )?),
            ),
            Val::Pi(x, mm, i, a, c) => Term::Pi(
                x.clone(),
                *mm,
                *i,
                Rc::new(self.rename(m, dom, cod, ren, a)?),
                Rc::new(self.rename(
                    m,
                    dom + 1,
                    cod + 1,
                    &lift(ren),
                    &self.inst(c, Val::var(cod)),
                )?),
            ),
            Val::Type => Term::Type,
            Val::LType => Term::LType,
            Val::Lit(l) => Term::Lit(l.clone()),
            Val::Error => Term::Error,
        })
    }

    /// [`Self::rename`] of a case stuck on the neutral `scrut` (a method
    /// selected from a dictionary that is still a meta, `2 + 5` before the
    /// `Add Int` instance is found, BUG-0026), as [`Self::quote_case`]
    /// quotes it: each field of an alternative binds the next variable.
    #[allow(clippy::too_many_arguments)]
    fn rename_case(
        &self,
        m: MetaId,
        dom: u32,
        cod: u32,
        ren: &HashMap<u32, u32>,
        scrut: Term,
        env: &Env,
        c: &Case,
    ) -> Result<Case, UnifyError> {
        let ret = self.rename(m, dom, cod, ren, &self.eval(env, &c.ret))?;
        let mut alts = Vec::new();
        for a in &c.alts {
            alts.push(match a {
                Alt::Con {
                    con, fields, body, ..
                } => {
                    let mut e = env.clone();
                    let mut r = ren.clone();
                    let mut fs = Vec::new();
                    for (k, (x, mm, ty)) in fields.iter().enumerate() {
                        let k = k as u32;
                        let tv = self.eval(&e, ty);
                        fs.push((x.clone(), *mm, self.rename(m, dom + k, cod + k, &r, &tv)?));
                        e.push(Val::var(cod + k));
                        r.insert(cod + k, dom + k);
                    }
                    let n = fields.len() as u32;
                    let b = self.eval(&e, body);
                    Alt::Con {
                        con: *con,
                        fields: fs,
                        refine: Vec::new(),
                        body: self.rename(m, dom + n, cod + n, &r, &b)?,
                    }
                }
                Alt::Lit { lit, body } => Alt::Lit {
                    lit: lit.clone(),
                    body: self.rename(m, dom, cod, ren, &self.eval(env, body))?,
                },
            });
        }
        let default = match &c.default {
            Some(d) => Some(self.rename(m, dom, cod, ren, &self.eval(env, d))?),
            None => None,
        };
        Ok(Case {
            scrut,
            ret,
            alts,
            default,
        })
    }
}

/// Whether the spine `sp` applies its head to arguments: not empty, and
/// with no `case` on it (`?m (List nz)`, not a computation stuck on `?m`).
/// Whether the spine has a match: on a neutral headed by a global, one
/// that evaluation left stuck ([`Ev::case_in_eval`]) or one stuck on a
/// primitive whose arguments do not reduce.
fn has_case(sp: &[Elim]) -> bool {
    sp.iter().any(|e| matches!(e, Elim::Case(..)))
}

fn applied(sp: &[Elim]) -> bool {
    !sp.is_empty() && sp.iter().all(|e| matches!(e, Elim::App(..)))
}

/// Structural equality of quoted cases (names ignored).
fn case_eq(a: &Case, b: &Case) -> bool {
    term_eq(&a.ret, &b.ret)
        && a.alts.len() == b.alts.len()
        && a.alts.iter().zip(&b.alts).all(|(x, y)| match (x, y) {
            (
                Alt::Con {
                    con: c1, body: b1, ..
                },
                Alt::Con {
                    con: c2, body: b2, ..
                },
            ) => c1 == c2 && term_eq(b1, b2),
            (Alt::Lit { lit: l1, body: b1 }, Alt::Lit { lit: l2, body: b2 }) => {
                l1 == l2 && term_eq(b1, b2)
            }
            _ => false,
        })
        && match (&a.default, &b.default) {
            (Some(x), Some(y)) => term_eq(x, y),
            (None, None) => true,
            _ => false,
        }
}

/// Alpha-equivalence of terms (binder names and annotations of lambdas
/// ignored).
pub fn term_eq(a: &Term, b: &Term) -> bool {
    use Term::*;
    match (a, b) {
        (Var(x), Var(y)) => x == y,
        (Global(x), Global(y)) => x == y,
        (Type, Type) | (LType, LType) | (Error, Error) => true,
        (Lit(x), Lit(y)) => x == y,
        (Meta(x), Meta(y)) => x == y,
        (Pi(_, m1, i1, a1, b1), Pi(_, m2, i2, a2, b2)) => {
            m1 == m2 && i1 == i2 && term_eq(a1, a2) && term_eq(b1, b2)
        }
        (Lam(_, _, i1, _, b1), Lam(_, _, i2, _, b2)) => i1 == i2 && term_eq(b1, b2),
        (App(f1, a1, _), App(f2, a2, _)) => term_eq(f1, f2) && term_eq(a1, a2),
        (Let(_, _, _, v1, b1), Let(_, _, _, v2, b2)) => term_eq(v1, v2) && term_eq(b1, b2),
        (Case(c1), Case(c2)) => term_eq(&c1.scrut, &c2.scrut) && case_eq(c1, c2),
        _ => false,
    }
}
