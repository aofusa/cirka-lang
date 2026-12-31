//! Core optimization passes (FEAT-0033, 06-ir.md §1.3).
//!
//! Pipeline: `dce` (unreachable top-level bindings) → `resolve_cleanups`
//! (which every build runs, also unoptimized) → `uniquify` (every binder
//! gets a program-wide unique id, which makes substitution capture-free) →
//! `simplify` iterated to a fixed point (at most [`MAX_ITERS`] rounds) → …
//! → `dce`.
//!
//! The simplifier performs β-reduction (term and type), inlining of small
//! non-recursive top-level functions at call sites, inlining of
//! single-occurrence lazy `let`s (occurrence analysis, using the knowledge
//! that a variable bound with multiplicity 1 is used exactly once),
//! case-of-known-constructor / literal, let floating out of application
//! heads, `let` right-hand sides and case scrutinees, constant folding and
//! dead-binding elimination.
//!
//! Every transformation preserves the lazy semantics: a lazy `let` is only
//! moved to its single use (where its thunk would have been forced) and
//! strict evaluation (`let!`, strict fields, `case`) is never removed unless
//! the expression is known to be a total, effect-free value.
//!
//! Every pass is followed by Core Lint on each changed binding. A binding
//! that fails Lint is an internal error in debug builds; release builds
//! keep the binding as it was before the pass.

use crate::expr::*;
use crate::lint;
use crate::ty::*;
use cirka_diagnostics::Diagnostic;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

/// Maximum number of simplifier rounds.
pub const MAX_ITERS: usize = 6;
/// Maximum rounds of specialization: the depth of nested dictionaries that
/// are built from each other at compile time.
const MAX_SPEC_ROUNDS: usize = 8;
/// Top-level functions at most this big (in expression nodes) are inlined
/// at every call site; bigger ones only when called exactly once.
pub const INLINE_SIZE: usize = 60;
/// Case-of-case on inner alternatives that build known constructors may
/// copy the outer alternatives at most this much (in expression nodes)
/// beyond one copy each.
const KNOWN_COPIES: usize = 4 * INLINE_SIZE;
/// What those copies may add up to in one binding in one simplifier
/// round: a copy is made before the cases inside it are simplified, and
/// each of them may be copied again (nested binds after an `either`
/// would double the work at every level, BUG-0048).
///
/// It is also what the copies of every path of case-of-case may add to a
/// binding over the whole pipeline beyond its size without them (see
/// `Simp::case_allow`), which stops the copies when later rounds would
/// make them again: each test of a chain of literal tests selects the
/// rest of the chain from two returns, small when it is copied, and the
/// copies are copied again inside (BUG-0281).
pub const CASE_COPY_BUDGET: usize = KNOWN_COPIES;

/// Counts of the transformations performed (for tests and measurements).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub iterations: usize,
    pub beta: usize,
    pub inlined: usize,
    pub inlined_once: usize,
    pub unpacked_fields: usize,
    pub known_case: usize,
    pub floated: usize,
    pub folded: usize,
    pub dead: usize,
    pub removed_globals: usize,
    /// Functions split into a worker and a wrapper.
    pub worker_wrapper: usize,
    /// Dictionary fields moved to globals of their own.
    pub dict_fields: usize,
    /// Functions given a state-token worker (`io::io_arity`).
    pub io_arity: usize,
    /// Local functions lifted to top level.
    pub lifted: usize,
    /// Copies of overloaded functions specialized to constant dictionaries.
    pub specialized: usize,
    /// Copies of recursive functions specialized to known function
    /// arguments (`sat`).
    pub fun_args: usize,
    /// Functions split to return the fields of a constructed product.
    pub product_results: usize,
    /// The rounds of its shape iteration (BUG-0255).
    pub cpr_rounds: crate::cpr::Rounds,
    /// Products built by branches and taken apart right away that pass
    /// their fields to a join point (FEAT-1009).
    pub product_joins: usize,
    /// Thunks replaced by eager evaluation (`let!`).
    pub strictified: usize,
    /// Uniqueness checks of values known to be unique (`uniq`).
    pub unique_checks: usize,
    /// Lazy bindings moved into the only `case` alternative using them, and
    /// strict bindings of constructor values made lazy (`float_in`).
    pub floated_in: usize,
    /// The most rounds that one call of float-in took for its joint fixed
    /// point of evaluated parameters and results
    /// (`ww::whnf_params_and_results_counted`, BUG-0339).
    pub float_in_rounds: usize,
    /// The work of that fixed point (`ww::JointCost::work`), summed over
    /// the calls of float-in.
    pub float_in_work: u64,
    /// The work of the first round's parameter analysis alone
    /// (`ww::JointCost::first`, what it cost before BUG-0339's joint
    /// analysis), summed over the calls of float-in.
    pub float_in_first_work: u64,
    /// The parameters the simplifier took as evaluated from the start
    /// because their joint facts were true (BUG-0344, [`simplify_rounds`]):
    /// the function, the position and the function's number of value
    /// parameters (`ww::value_params`), from every call of the simplifier.
    pub seeded: BTreeSet<(String, usize, usize)>,
    /// The work of the joint analyses that gave those facts
    /// (`ww::JointCost::work`), summed over the calls of the simplifier.
    pub seed_work: u64,
    /// The seeds that the optimized program lost ([`lost_seeds`]): a
    /// function that still has its name and number of value parameters,
    /// whose joint fact at that position is false at the end. A cost (the
    /// forces the seed dropped are not needed, and Core → MIR forces the
    /// argument where it needs its value), never an error.
    pub seeds_lost: Vec<(String, usize)>,
    /// Thunks replaced by evaluating cheap expressions now (`speculate`).
    pub speculated: usize,
    /// Copies of loops specialized to literal arguments (`unroll`).
    pub unrolled: usize,
    /// Constant constructor applications bound to globals, which become
    /// static objects (`statics`).
    pub static_cons: usize,
    /// Bindings restored because Lint rejected them (release builds only).
    pub reverted: usize,
    /// The binding that nests too deeply for the optimizations to recurse
    /// over within the stack budget ([`too_deep_to_optimize`]): the
    /// program was left unoptimized.
    pub too_deep: Option<Deepest>,
}

/// The binding of a program that nests deepest, and how deeply
/// ([`deepest`], BUG-0069).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deepest {
    pub binding: String,
    /// The levels of nesting below its expression ([`depth`]).
    pub depth: usize,
}

/// The stack that the optimizations may need for each level of nesting of
/// an expression (BUG-0069). They recurse over expressions unguarded,
/// some passes more than once per level (the simplifier's continuations).
/// In a debug build on a 16 MiB stack, a chain of 512 `+` went through and
/// one of 1,024 overflowed: 16 to 32 KiB per term of the chain, which is
/// at least one level. This leaves twice that, and release builds take
/// less.
pub const STACK_PER_LEVEL: usize = 64 << 10;

/// How many levels of nesting the optimizations can recurse over on the
/// current thread: `2 * room / STACK_PER_LEVEL`, where `room` is what is
/// left of the front ends' half of the budget
/// (`cirka_diagnostics::stack::room`) and the other half is below it.
/// `None` when the thread declared no budget (no limit is known).
pub fn levels_in_place() -> Option<usize> {
    cirka_diagnostics::stack::room().map(|room| room.saturating_mul(2) / STACK_PER_LEVEL)
}

/// The stack on which the optimizations, and the passes after them, can
/// recurse over a binding `depth` levels deep: [`STACK_PER_LEVEL`] for
/// each level, twice over (room for what inlining adds and for the
/// passes after it), plus two levels for the frames above them.
pub fn stack_for_depth(depth: usize) -> usize {
    depth
        .saturating_add(2)
        .saturating_mul(2)
        .saturating_mul(STACK_PER_LEVEL)
}

/// The binding of `p` that nests deeper than the optimizations can
/// recurse over within `limit` levels, if any: the deepest one. A long
/// chain of operators or a long list literal nests as deeply as it is
/// long in Core; the front ends let through as much as half their budget
/// allows, and the optimizations need more stack per level than they do.
pub fn deeper_than(p: &Program, limit: usize) -> Option<Deepest> {
    if p.binds.iter().any(|b| nests_deeper(&b.expr, limit)) {
        deepest(p)
    } else {
        None
    }
}

/// [`deeper_than`] the levels the current thread allows
/// ([`levels_in_place`]). Without a declared budget, never.
fn too_deep_to_optimize(p: &Program) -> Option<Deepest> {
    deeper_than(p, levels_in_place()?)
}

/// The binding of `p` that nests deepest (the first of those), found
/// without recursion.
pub fn deepest(p: &Program) -> Option<Deepest> {
    let mut best: Option<Deepest> = None;
    for b in &p.binds {
        let depth = depth(&b.expr);
        if best.as_ref().is_none_or(|d| depth > d.depth) {
            best = Some(Deepest {
                binding: b.name.clone(),
                depth,
            });
        }
    }
    best
}

/// The levels of nesting below `e` (0 for a variable or a literal),
/// found without recursion: [`nests_deeper`]`(e, limit)` is
/// `depth(e) > limit`.
pub fn depth(e: &Expr) -> usize {
    let mut most = 0;
    let mut todo = vec![(e, 0usize)];
    while let Some((e, d)) = todo.pop() {
        most = most.max(d);
        push_children(e, d + 1, &mut todo);
    }
    most
}

/// Pushes the subexpressions of `e`, at depth `d`, onto `todo`.
fn push_children<'e>(e: &'e Expr, d: usize, todo: &mut Vec<(&'e Expr, usize)>) {
    match e {
        Expr::Var(_) | Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => {}
        Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
            todo.extend(a.iter().map(|x| (x, d)))
        }
        Expr::App(g, a) => {
            todo.push((&**g, d));
            todo.push((&**a, d));
        }
        Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) | Expr::Lam(_, x) => {
            todo.push((&**x, d))
        }
        Expr::Let(Bind::NonRec(_, r), b) | Expr::LetStrict(_, r, b) => {
            todo.push((&**r, d));
            todo.push((&**b, d));
        }
        Expr::Let(Bind::Rec(bs), b) => {
            todo.extend(bs.iter().map(|(_, r)| (r, d)));
            todo.push((&**b, d));
        }
        Expr::Case(s, _, _, alts) => {
            todo.push((&**s, d));
            todo.extend(alts.iter().map(|a| (&a.rhs, d)));
        }
    }
}

/// Whether `e` nests more than `limit` levels deep, found without
/// recursion.
pub(crate) fn nests_deeper(e: &Expr, limit: usize) -> bool {
    let mut todo = vec![(e, 0usize)];
    while let Some((e, d)) = todo.pop() {
        if d > limit {
            return true;
        }
        push_children(e, d + 1, &mut todo);
    }
    false
}

/// Runs the optimization pipeline.
pub fn optimize(p: &mut Program) -> Result<(), Diagnostic> {
    optimize_with_stats(p).map(|_| ())
}

/// Runs the optimization pipeline and reports what it did.
pub fn optimize_with_stats(p: &mut Program) -> Result<Stats, Diagnostic> {
    optimize_reporting(p, &mut |_: &str, _: f64| {})
}

/// The time since the last lap, reported to `report` under a pass name.
struct Laps<'a> {
    last: std::time::Instant,
    report: &'a mut dyn FnMut(&str, f64),
}

impl Laps<'_> {
    fn lap(&mut self, pass: &str) {
        let now = std::time::Instant::now();
        (self.report)(pass, (now - self.last).as_secs_f64());
        self.last = now;
    }
}

/// [`optimize_with_stats`] that also reports how long each pass took,
/// with the simplifier rounds that follow it (`--time-passes`, FEAT-0309).
pub fn optimize_reporting(
    p: &mut Program,
    report: &mut dyn FnMut(&str, f64),
) -> Result<Stats, Diagnostic> {
    // A program too deep to recurse over is compiled as without
    // optimizations: they are optional, and that path recurses less
    // (BUG-0069). The shared driver runs a deeper program on a thread
    // with a stack sized for it (`stack_for_depth`); this is what is left
    // when it cannot, and it warns of it.
    if let Some(deep) = too_deep_to_optimize(p) {
        crate::io::split_actions(p)?;
        return Ok(Stats {
            too_deep: Some(deep),
            ..Stats::default()
        });
    }
    let mut laps = Laps {
        last: std::time::Instant::now(),
        report,
    };
    // Libraries are large; optimize only what `main` can reach.
    let mut st = Stats {
        removed_globals: dce_globals(p),
        ..Stats::default()
    };
    // The analyses below must see the `catch` a `cleanup` becomes. (The
    // pipeline has replaced them already, at every level.)
    resolve_cleanups(p)?;
    let mut next = p.max_id() + 1;
    for b in &mut p.binds {
        b.expr = freshen(&b.expr, &mut next);
    }
    lint_all(p, "uniquify")?;
    laps.lap("dead globals and uniquify");
    let unpacked = crate::unpack::unpack_strict_fields(p, &mut next);
    if unpacked > 0 {
        st.unpacked_fields += unpacked;
        lint_all(p, "unpack")?;
    }
    st.dict_fields = crate::strict::float_dict_fields(p);
    if st.dict_fields > 0 {
        lint_all(p, "dict-fields")?;
    }
    laps.lap("unpack and dictionary fields");
    // What the copies of case-of-case added to each binding, over all the
    // calls of the simplifier below (`Simp::case_allow`, BUG-0281).
    let mut copied = CaseCopies::default();
    simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    laps.lap("simplifier");
    // What the simplifier inlined at its only call is dead now. Only the
    // fields of dictionaries have been made globals so far, and they go
    // with their dictionaries: no later pass makes the name of a removed
    // binding again (FEAT-0255). Later, `simplify_rounds` skips the dead.
    st.removed_globals += dce_globals(p);
    // Functions returning IO take the state token (BUG-0011).
    copied.adopt(p);
    st.io_arity = crate::io::io_arity(p, &mut next);
    copied.adopt_workers(p);
    if st.io_arity > 0 {
        lint_all(p, "io-arity")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("dead globals and IO arity");
    // Local loops become top-level functions the analyses below reach.
    st.lifted = crate::strict::lambda_lift(p, &mut next);
    if st.lifted > 0 {
        lint_all(p, "lambda-lift")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("lambda lifting");
    // Overloaded functions called with known dictionaries; each round
    // reaches the calls exposed by the last, among them the uses of the
    // dictionaries that specialized instances with a context have become
    // (the dictionary of `List (List Int)` needs that of `List Int` first).
    for _ in 0..MAX_SPEC_ROUNDS {
        let n = crate::spec::specialize(p, &mut next);
        if n == 0 {
            break;
        }
        st.specialized += n;
        lint_all(p, "specialize")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
        let f = crate::strict::float_dict_fields(p);
        if f > 0 {
            st.dict_fields += f;
            lint_all(p, "dict-fields")?;
            simplify_rounds(p, &mut st, &mut next, &mut copied)?;
        }
    }
    laps.lap("specialization");
    // Recursive functions called with known functions for parameters they
    // pass along unchanged (FEAT-0061); a second round reaches the calls in
    // the copies.
    let copies = st.fun_args;
    for _ in 0..2 {
        let n = crate::sat::specialize_fun_args(p, &mut next);
        if n == 0 {
            break;
        }
        st.fun_args += n;
        lint_all(p, "fun-args")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    // The lambdas of the known values the copies received (the handlers
    // of effects, spec-v0.0.7.md §2.7) are bound as local functions in
    // them: those the simplifier did not inline become top-level
    // functions, called directly instead of allocated on every call.
    if st.fun_args > copies {
        let n = crate::strict::lambda_lift(p, &mut next);
        if n > 0 {
            st.lifted += n;
            lint_all(p, "lambda-lift")?;
            simplify_rounds(p, &mut st, &mut next, &mut copied)?;
        }
    }
    laps.lap("function arguments");
    // Worker/wrapper splits strict functions over boxed numbers; the
    // simplifier then inlines the wrappers and removes the boxes.
    copied.adopt(p);
    let split = crate::ww::worker_wrapper(p, &mut next);
    copied.adopt_workers(p);
    if split > 0 {
        st.worker_wrapper += split;
        lint_all(p, "worker-wrapper")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("worker/wrapper");
    // Functions returning a constructed product return its fields
    // (FEAT-0065); the inlined wrappers meet the cases at the call sites.
    copied.adopt(p);
    (st.product_results, st.cpr_rounds) = crate::cpr::product_results_counted(p, &mut next);
    copied.adopt_workers(p);
    if st.product_results > 0 {
        lint_all(p, "cpr")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
        // The inlined wrappers pass unboxed values where boxes were: a
        // second split unboxes the parameters that became evaluated.
        copied.adopt(p);
        let split = crate::ww::worker_wrapper(p, &mut next);
        copied.adopt_workers(p);
        if split > 0 {
            st.worker_wrapper += split;
            lint_all(p, "worker-wrapper")?;
            simplify_rounds(p, &mut st, &mut next, &mut copied)?;
        }
    }
    laps.lap("product results");
    st.strictified = crate::strict::strictify(p, &mut next);
    if st.strictified > 0 {
        lint_all(p, "strictify")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("strictify");
    // Copies scrutinized in their alternative become strict; a second
    // round then sinks what only the other alternatives still use. The
    // simplifier runs after any change, also when float-in only made
    // constructor bindings lazy: the dead ones go then (BUG-0032).
    for _ in 0..2 {
        let mut cost = crate::ww::JointCost::default();
        let n = crate::strict::float_in_counted(p, &mut next, &mut cost);
        st.float_in_rounds = st.float_in_rounds.max(cost.rounds);
        st.float_in_work += cost.work;
        st.float_in_first_work += cost.first;
        if n == 0 {
            break;
        }
        st.floated_in += n;
        lint_all(p, "float-in")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("float-in");
    // Cheap bindings, arguments and fields that cannot fail are evaluated
    // now instead of becoming thunks (FEAT-0083); after float-in, so that
    // only the paths using them pay.
    st.speculated = crate::strict::speculate(p, &mut next);
    if st.speculated > 0 {
        lint_all(p, "speculate")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("speculation");
    // The passes above evaluate lazily bound arguments early, which makes
    // them values: unbox the parameters that only now are always passed
    // evaluated (FEAT-0068).
    copied.adopt(p);
    let split = crate::ww::worker_wrapper(p, &mut next);
    copied.adopt_workers(p);
    if split > 0 {
        st.worker_wrapper += split;
        lint_all(p, "worker-wrapper")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("worker/wrapper (again)");
    // Products that branches build and a case takes apart right away pass
    // their fields to a join point instead of being allocated (FEAT-1009).
    st.product_joins = crate::join::product_joins(p, &mut next);
    if st.product_joins > 0 {
        lint_all(p, "join")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("product joins");
    // Loops whose `Int#` parameters start from literals and end on literal
    // bounds run the same way every time: copied per tuple of literals,
    // they become straight-line code (FEAT-0094).
    st.unrolled = crate::unroll::unroll_literal_loops(p, &mut next);
    if st.unrolled > 0 {
        lint_all(p, "unroll")?;
        simplify_rounds(p, &mut st, &mut next, &mut copied)?;
    }
    laps.lap("unrolling");
    st.unique_checks = crate::uniq::redundant_unique(p);
    if st.unique_checks > 0 {
        lint_all(p, "uniq")?;
    }
    // Constant constructor applications become static objects (BUG-0048);
    // last, since the simplifier would put their values back.
    st.static_cons = crate::statics::static_cons(p);
    if st.static_cons > 0 {
        lint_all(p, "statics")?;
    }
    st.removed_globals += dce_globals(p);
    lint_all(p, "dce")?;
    // The seeds the facts no longer give (BUG-0344): counted, never an
    // error.
    st.seeds_lost = lost_seeds(p, &st.seeded);
    laps.lap("unique checks, statics and dead globals");
    Ok(st)
}

/// The seeds of `seeded` ([`Stats::seeded`], BUG-0344) that `p` lost: those
/// whose function `p` still has, with the same number of value parameters
/// (`ww::value_params`), and whose joint fact at that position
/// (`ww::whnf_params_and_results`) is false now, in order. The copies and
/// later workers of a seeded function (specialization, worker/wrapper,
/// lambda lifting) have other names and are not checked.
///
/// A lost seed is a cost, never an error (no assertion, in any build): the
/// simplifier dropped forces of an argument that is evaluated at every
/// entry, or a thunk that only builds a constructor of evaluated atoms
/// (06-ir.md, invariant (I)), and Core → MIR, which judges by the facts of
/// the final program, forces it where it needs its value. Where
/// `force_fields` opened a lazily bound constructor that stays bound above
/// the call (aCHC's `seq` of a constructor that something else mentions),
/// the seed is lost by design; a lost seed in a CirkaLang program is
/// unexplained. The IR gate prints them (`IRSEEDLOST`, 10-testing.md
/// §6.2).
pub fn lost_seeds(p: &Program, seeded: &BTreeSet<(String, usize, usize)>) -> Vec<(String, usize)> {
    if seeded.is_empty() {
        return Vec::new();
    }
    let (facts, _) = crate::ww::whnf_params_and_results(p);
    let arity: HashMap<&str, usize> = p
        .binds
        .iter()
        .map(|b| (b.name.as_str(), crate::ww::value_params(&b.expr).0.len()))
        .collect();
    seeded
        .iter()
        .filter(|(f, i, n)| {
            arity.get(f.as_str()) == Some(n)
                && facts
                    .get(f)
                    .is_some_and(|fs| fs.get(*i).is_some_and(|ok| !*ok))
        })
        .map(|(f, i, _)| (f.clone(), *i))
        .collect()
}

/// A global bound to `Λtvs. K ts args` (atoms).
pub(crate) type KnownGlobal = (Vec<TyVar>, String, Vec<Type>, Vec<Expr>);

/// Runs the simplifier to a fixed point (at most [`MAX_ITERS`] rounds).
///
/// What the simplifier does to a binding depends only on its expression,
/// the data types, and the inlining candidates and known globals among
/// the globals it names (a binding it leaves unchanged inlined nothing).
/// A binding the last round left unchanged is therefore skipped while
/// those stay the same (FEAT-0255): the later rounds only go through
/// what changed and its callers.
///
/// `copied` keeps what the copies of case-of-case added to each binding
/// (`Simp::case_allow`) from one call to the next.
///
/// Each binding's parameters whose joint facts are true for the program
/// the call is given ([`seed_params`], BUG-0344) count as evaluated from the
/// start (`Simp::evaluated`), in every round of the call.
pub(crate) fn simplify_rounds(
    p: &mut Program,
    st: &mut Stats,
    next: &mut u32,
    copied: &mut CaseCopies,
) -> Result<(), Diagnostic> {
    copied.adopt(p);
    let seeds = seed_params(p, st);
    // Bindings the last round left unchanged, with the globals they name.
    let mut stable: HashMap<String, Vec<String>> = HashMap::new();
    let mut last: Option<(HashMap<String, Expr>, HashMap<String, KnownGlobal>)> = None;
    for _ in 0..MAX_ITERS {
        st.iterations += 1;
        let inl = inline_candidates(p);
        let values = crate::value::Values::new(p);
        let kg = known_globals(p, &values);
        // The globals whose candidate or known value changed.
        let moved: HashSet<&str> = match &last {
            Some((inl0, kg0)) => changed_keys(inl0, &inl)
                .chain(changed_keys(kg0, &kg))
                .collect(),
            None => HashSet::new(),
        };
        let mut changed = false;
        // The simplifier only changes the expressions of bindings.
        let ix = lint::LintIndex::new(p);
        // Bindings that became dead (e.g. functions inlined at their only
        // call) are left for `dce`: removing them now would let later
        // passes reuse their names.
        let live = live_globals(p);
        for i in 0..p.binds.len() {
            let name = &p.binds[i].name;
            if live.as_ref().is_some_and(|l| !l.contains(name))
                || stable
                    .get(name)
                    .is_some_and(|gs| gs.iter().all(|g| !moved.contains(g.as_str())))
            {
                continue;
            }
            // The binding stays in place while the simplifier works on a
            // copy (it only reads the program): one copy, not two.
            let mut occ = HashMap::new();
            occ_analyze(&p.binds[i].expr, &mut occ);
            let work = p.binds[i].expr.clone();
            // The copies a binding holds are part of it: no more than its
            // size (copies that later rounds removed are given back).
            let whole = size(&work);
            let spent = copied
                .spent
                .get(&p.binds[i].name)
                .copied()
                .unwrap_or(0)
                .min(whole);
            let base = whole - spent;
            let own = copied.own.get(&p.binds[i].name).copied().unwrap_or(0);
            // The seeds of this binding that are still its value
            // parameters, by binder id: a lambda moved into the chain, or a
            // parameter of a copy, has another id and is not seeded.
            let evaluated: HashSet<u32> = match seeds.get(&p.binds[i].name) {
                Some(ids) => crate::ww::value_params(&work)
                    .0
                    .iter()
                    .map(|x| x.id.id)
                    .filter(|x| ids.contains(x))
                    .collect(),
                None => HashSet::new(),
            };
            let mut s = Simp {
                p,
                inl: &inl,
                occ,
                sub: HashMap::new(),
                env: HashMap::new(),
                tys: HashMap::new(),
                known: HashMap::new(),
                unevaluated: HashMap::new(),
                evaluated,
                known_globals: &kg,
                values: &values,
                next: *next,
                changed: false,
                st: Stats::default(),
                copies: 0,
                copied: &copied.spent,
                case_spent: spent,
                case_allow: CASE_COPY_BUDGET + base,
                case_own: own,
                charge: std::cell::Cell::new(0),
            };
            let new = s.expr(work);
            *next = s.next;
            let (spent, own) = (s.case_spent, s.case_own);
            if !s.changed {
                let mut gs = Vec::new();
                globals_in(&p.binds[i].expr, &mut gs);
                stable.insert(p.binds[i].name.clone(), gs);
                continue;
            }
            stable.remove(&p.binds[i].name);
            let local = s.st;
            let old = std::mem::replace(&mut p.binds[i].expr, new);
            let errs = lint::lint_bind_in(p, &ix, i);
            if errs.is_empty() {
                changed = true;
                add_stats(st, &local);
                copied.spent.insert(p.binds[i].name.clone(), spent);
                copied.own.insert(p.binds[i].name.clone(), own);
            } else if cfg!(debug_assertions) {
                return Err(ice("simplify", &p.binds[i].name, &errs, &p.binds[i].expr));
            } else {
                p.binds[i].expr = old;
                st.reverted += 1;
            }
        }
        if !changed {
            break;
        }
        last = Some((inl, kg));
    }
    Ok(())
}

/// The seeds of one call of [`simplify_rounds`] (BUG-0344): for each
/// binding that the roots reach in `p` ([`live_globals`]), the ids of its
/// boxed value parameters (`ww::value_params`) whose joint facts
/// (`ww::whnf_params_and_results_counted`, which Core → MIR and float-in
/// take) are true, each recorded in `st.seeded` with its position and the
/// binding's number of value parameters, and the work in `st.seed_work`.
///
/// A true fact says that every call of the function in a live binding
/// passes the argument evaluated, by the judgment of Core → MIR, and that
/// nothing else uses the function; so at every entry of it, at run time,
/// the argument is evaluated, or a thunk that only builds a constructor of
/// evaluated atoms (06-ir.md, invariant (I); see `Simp::known`). The
/// simplifier's later rewrites keep that: none makes a call pass a value
/// that may fail or diverge. (The one rewrite that drops a force Core →
/// MIR makes, the `case` of a newtype turned into a cast, gives no fact:
/// the joint walks skip what such a `case` binds, `ww::unforced_newtype_case`.)
/// Forcing such an argument has no effect and
/// cannot fail, so the forces the seed drops change nothing but the cost.
///
/// Facts are computed once per call, on the program it is given: the
/// facts of dead bindings are vacuous, and they get no seed. Without
/// `main` (no roots, every binding counts) nothing is seeded. Unboxed
/// parameters are not: the simplifier counts them evaluated already.
fn seed_params(p: &Program, st: &mut Stats) -> HashMap<String, HashSet<u32>> {
    let mut seeds = HashMap::new();
    let Some(live) = live_globals(p) else {
        return seeds;
    };
    let mut cost = crate::ww::JointCost::default();
    let (facts, _) = crate::ww::whnf_params_and_results_counted(p, Some(&live), &mut cost);
    st.seed_work += cost.work;
    for b in &p.binds {
        if !live.contains(&b.name) {
            continue;
        }
        let Some(fs) = facts.get(&b.name) else {
            continue;
        };
        let xs = crate::ww::value_params(&b.expr).0;
        if xs.len() != fs.len() {
            continue;
        }
        let mut ids = HashSet::new();
        for (i, (x, ok)) in xs.iter().zip(fs).enumerate() {
            if *ok && !x.ty.is_unboxed() {
                ids.insert(x.id.id);
                st.seeded.insert((b.name.clone(), i, xs.len()));
            }
        }
        if !ids.is_empty() {
            seeds.insert(b.name.clone(), ids);
        }
    }
    seeds
}

/// What the copies of case-of-case have added to each binding
/// (`Simp::case_allow`, BUG-0281), kept over the whole pipeline.
#[derive(Default)]
pub(crate) struct CaseCopies {
    /// The size of the copies each binding holds, with those of the
    /// functions inlined into it.
    pub(crate) spent: HashMap<String, usize>,
    /// The size of the copies each binding made itself (not those it
    /// inherited or inlined): while they are below [`CASE_COPY_BUDGET`],
    /// the rest of it stays available (`Simp::room`).
    pub(crate) own: HashMap<String, usize>,
    /// The bindings of the program at the last call of [`Self::adopt`].
    seen: HashSet<String>,
}

impl CaseCopies {
    /// Carries the copies over to the bindings the passes made since the
    /// last call from the body of another (06-ir.md §1.3): a specialized
    /// or unrolled copy of a body holds the copies of the body, and a
    /// lambda-lifted function may hold any of its owner's (each is capped
    /// by its own size when the simplifier reads it). Each pass names what
    /// it makes after its origin (`f$s1`, `f$f1`, `f$l1`, `f$x`,
    /// `f$k0_1`): a new binding takes the copies of the longest prefix
    /// before a `$` that names an older binding, and the origin keeps
    /// them. Worker splits are told apart by the pass that makes them,
    /// not by the name (a lifted local may be called `w`): see
    /// [`Self::adopt_workers`].
    pub(crate) fn adopt(&mut self, p: &Program) {
        for (new, origin) in self.new_bindings(p) {
            if let Some(&n) = self.spent.get(&origin) {
                self.spent.insert(new, n);
            }
        }
        self.seen = p.binds.iter().map(|b| b.name.clone()).collect();
    }

    /// Like [`Self::adopt`], right after a pass that splits functions into
    /// a worker and a wrapper (worker/wrapper `f$w`, the state token
    /// `f$io`, CPR `f$c`), with `adopt` called right before it: each new
    /// binding is a worker that took the whole body of its origin, now a
    /// small wrapper that holds no copies. The worker takes them, and the
    /// copies it made itself.
    pub(crate) fn adopt_workers(&mut self, p: &Program) {
        let moves = self.new_bindings(p);
        for (new, origin) in &moves {
            if let Some(&n) = self.spent.get(origin) {
                self.spent.insert(new.clone(), n);
            }
            if let Some(&n) = self.own.get(origin) {
                self.own.insert(new.clone(), n);
            }
        }
        for (_, origin) in moves {
            self.spent.remove(&origin);
            self.own.remove(&origin);
        }
        self.seen = p.binds.iter().map(|b| b.name.clone()).collect();
    }

    /// The bindings of `p` made since the last call, with their origins.
    fn new_bindings(&self, p: &Program) -> Vec<(String, String)> {
        p.binds
            .iter()
            .filter(|b| !self.seen.contains(&b.name))
            .filter_map(|b| {
                let (origin, _) = origin_of(&b.name, &self.seen)?;
                Some((b.name.clone(), origin.to_string()))
            })
            .collect()
    }
}

/// The longest prefix of `name` before a `$` that names a binding of
/// `seen`, and the rest of `name` (starting with that `$`).
fn origin_of<'n>(name: &'n str, seen: &HashSet<String>) -> Option<(&'n str, &'n str)> {
    name.char_indices()
        .rev()
        .filter(|&(_, c)| c == '$')
        .map(|(i, _)| name.split_at(i))
        .find(|(o, _)| seen.contains(*o))
}

/// Globals bound to a constructor of atoms, possibly under type
/// abstractions (`$fMonad = Λr. Monad$Dict …`, the dictionary of a class
/// instance for a type constructor): known under the corresponding type
/// application (BUG-0011). Only those whose building evaluates nothing
/// ([`crate::value::Values::value`], BUG-0339): the simplifier takes a
/// known global as evaluated (a strict binding of it is a substitution,
/// a `case` on it picks the alternative). A dictionary has only lazy
/// fields and stays known; `w = W bad` with a strict field and a CAF
/// `bad` is a CAF whose evaluation may fail, and is not.
pub(crate) fn known_globals(
    p: &Program,
    values: &crate::value::Values,
) -> HashMap<String, KnownGlobal> {
    p.binds
        .iter()
        .filter_map(|b| {
            let mut tvs = Vec::new();
            let mut e = &b.expr;
            while let Expr::TyLam(v, _, x) = e {
                tvs.push(v.clone());
                e = x;
            }
            match e {
                Expr::Con(k, ts, a)
                    if a.iter().all(|e| e.is_atom()) && values.value(e, &crate::value::any_var) =>
                {
                    Some((b.name.clone(), (tvs, k.clone(), ts.clone(), a.clone())))
                }
                _ => None,
            }
        })
        .collect()
}

/// The keys whose values differ between `a` and `b` (or are in one only).
fn changed_keys<'a, V: PartialEq>(
    a: &'a HashMap<String, V>,
    b: &'a HashMap<String, V>,
) -> impl Iterator<Item = &'a str> {
    a.iter()
        .filter(|(k, v)| b.get(*k) != Some(*v))
        .map(|(k, _)| k.as_str())
        .chain(b.keys().filter(|k| !a.contains_key(*k)).map(|k| k.as_str()))
}

fn add_stats(st: &mut Stats, o: &Stats) {
    st.beta += o.beta;
    st.inlined += o.inlined;
    st.inlined_once += o.inlined_once;
    st.known_case += o.known_case;
    st.floated += o.floated;
    st.folded += o.folded;
    st.dead += o.dead;
}

fn ice(pass: &str, name: &str, errs: &[Diagnostic], e: &Expr) -> Diagnostic {
    Diagnostic::ice(format!(
        "Core Lint failed after pass `{pass}` in `{name}`:\n{}\n{}",
        lint::render_errors(errs),
        crate::print::print_expr(e)
    ))
}

/// Lint of the whole program after a pass (debug builds only).
pub(crate) fn lint_all(p: &Program, pass: &str) -> Result<(), Diagnostic> {
    if !cfg!(debug_assertions) {
        return Ok(());
    }
    let errs = lint::lint_program(p);
    if errs.is_empty() {
        Ok(())
    } else {
        Err(Diagnostic::ice(format!(
            "Core Lint failed after pass `{pass}`:\n{}",
            lint::render_errors(&errs)
        )))
    }
}

// ---------------------------------------------------------------------
// Generic helpers

/// Number of expression nodes.
pub fn size(e: &Expr) -> usize {
    let mut n = 0;
    walk(e, &mut |_| n += 1);
    n
}

/// Calls `f` on `e` and every sub-expression.
pub(crate) fn walk(e: &Expr, f: &mut impl FnMut(&Expr)) {
    f(e);
    match e {
        Expr::Var(_) | Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => {}
        Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
            a.iter().for_each(|x| walk(x, f))
        }
        Expr::App(g, a) => {
            walk(g, f);
            walk(a, f);
        }
        Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) | Expr::Lam(_, x) => walk(x, f),
        Expr::Let(Bind::NonRec(_, r), b) | Expr::LetStrict(_, r, b) => {
            walk(r, f);
            walk(b, f);
        }
        Expr::Let(Bind::Rec(bs), b) => {
            bs.iter().for_each(|(_, r)| walk(r, f));
            walk(b, f);
        }
        Expr::Case(s, _, _, alts) => {
            walk(s, f);
            alts.iter().for_each(|a| walk(&a.rhs, f));
        }
    }
}

/// Rebuilds `e` with `f` applied to each direct sub-expression.
pub(crate) fn map_children(e: Expr, f: &mut impl FnMut(Expr) -> Expr) -> Expr {
    let bx = |f: &mut dyn FnMut(Expr) -> Expr, x: Box<Expr>| Box::new(f(*x));
    match e {
        Expr::Var(_) | Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => e,
        Expr::Con(c, ts, a) => Expr::Con(c, ts, a.into_iter().map(&mut *f).collect()),
        Expr::Prim(o, ts, a) => Expr::Prim(o, ts, a.into_iter().map(&mut *f).collect()),
        Expr::Extern(n, a) => Expr::Extern(n, a.into_iter().map(&mut *f).collect()),
        Expr::App(g, a) => {
            let g = bx(f, g);
            Expr::App(g, bx(f, a))
        }
        Expr::TyApp(x, t) => Expr::TyApp(bx(f, x), t),
        Expr::TyLam(v, k, x) => Expr::TyLam(v, k, bx(f, x)),
        Expr::Cast(x, t) => Expr::Cast(bx(f, x), t),
        Expr::Lam(b, x) => Expr::Lam(b, bx(f, x)),
        Expr::Let(Bind::NonRec(b, r), x) => {
            let r = bx(f, r);
            Expr::Let(Bind::NonRec(b, r), bx(f, x))
        }
        Expr::LetStrict(b, r, x) => {
            let r = bx(f, r);
            Expr::LetStrict(b, r, bx(f, x))
        }
        Expr::Let(Bind::Rec(bs), x) => {
            let bs = bs.into_iter().map(|(b, r)| (b, f(r))).collect();
            Expr::Let(Bind::Rec(bs), bx(f, x))
        }
        Expr::Case(s, b, t, alts) => {
            let s = bx(f, s);
            let alts = alts
                .into_iter()
                .map(|a| Alt {
                    con: a.con,
                    rhs: f(a.rhs),
                })
                .collect();
            Expr::Case(s, b, t, alts)
        }
    }
}

/// Replaces every occurrence of variable `x` by `with`. Binders are unique
/// (after `uniquify`), so no capture can happen.
pub(crate) fn replace_var(e: Expr, x: u32, with: &Expr) -> Expr {
    match e {
        Expr::Var(v) if v.id == x => with.clone(),
        e => map_children(e, &mut |c| replace_var(c, x, with)),
    }
}

/// Occurrences of `x` in `e`: count and whether one is under a lambda.
fn occ_of(e: &Expr, x: u32) -> Occ {
    let mut m = HashMap::new();
    occ_analyze(e, &mut m);
    m.get(&x).copied().unwrap_or_default()
}

pub(crate) fn occurs(e: &Expr, x: u32) -> bool {
    let mut found = false;
    walk(e, &mut |s| {
        if let Expr::Var(v) = s
            && v.id == x
        {
            found = true;
        }
    });
    found
}

/// Free term variables of `e`.
pub(crate) fn free_vars(e: &Expr) -> HashSet<u32> {
    fn binders(e: &Expr, out: &mut HashSet<u32>) {
        walk(e, &mut |s| match s {
            Expr::Lam(b, _) | Expr::LetStrict(b, _, _) | Expr::Let(Bind::NonRec(b, _), _) => {
                out.insert(b.id.id);
            }
            Expr::Let(Bind::Rec(bs), _) => out.extend(bs.iter().map(|(b, _)| b.id.id)),
            Expr::Case(_, b, _, alts) => {
                out.insert(b.id.id);
                for a in alts {
                    if let AltCon::Con(_, fs) = &a.con {
                        out.extend(fs.iter().map(|f| f.id.id));
                    }
                }
            }
            _ => {}
        });
    }
    // Binders are unique, so "free" = used and not bound anywhere inside.
    let mut bound = HashSet::new();
    binders(e, &mut bound);
    let mut out = HashSet::new();
    walk(e, &mut |s| {
        if let Expr::Var(v) = s
            && !bound.contains(&v.id)
        {
            out.insert(v.id);
        }
    });
    out
}

/// Type substitution `e[t/v]` in every type annotation of `e`.
pub(crate) fn subst_ty(e: &Expr, v: &TyVar, t: &Type) -> Expr {
    let st = |ty: &Type| ty.subst(v, t);
    let sb = |b: &Binder| Binder::new(b.id.clone(), b.mult, b.ty.subst(v, t));
    let r = |x: &Expr| Box::new(subst_ty(x, v, t));
    match e {
        Expr::Var(_) | Expr::Global(_) | Expr::Lit(_) => e.clone(),
        Expr::Panic(m, ty) => Expr::Panic(m.clone(), st(ty)),
        Expr::Con(c, ts, a) => Expr::Con(
            c.clone(),
            ts.iter().map(st).collect(),
            a.iter().map(|x| subst_ty(x, v, t)).collect(),
        ),
        Expr::Prim(o, ts, a) => Expr::Prim(
            *o,
            ts.iter().map(st).collect(),
            a.iter().map(|x| subst_ty(x, v, t)).collect(),
        ),
        Expr::Extern(n, a) => {
            Expr::Extern(n.clone(), a.iter().map(|x| subst_ty(x, v, t)).collect())
        }
        Expr::App(f, a) => Expr::App(r(f), r(a)),
        Expr::TyApp(f, ty) => Expr::TyApp(r(f), st(ty)),
        Expr::Cast(x, ty) => Expr::Cast(r(x), st(ty)),
        Expr::Lam(b, x) => Expr::Lam(sb(b), r(x)),
        Expr::TyLam(w, k, x) => {
            if w == v {
                e.clone()
            } else if t.mentions(w) {
                let w2 = TyVar::fresh(&w.name);
                let x2 = subst_ty(x, w, &Type::Var(w2.clone()));
                Expr::TyLam(w2, k.clone(), Box::new(subst_ty(&x2, v, t)))
            } else {
                Expr::TyLam(w.clone(), k.clone(), r(x))
            }
        }
        Expr::Let(Bind::NonRec(b, x), body) => Expr::Let(Bind::NonRec(sb(b), r(x)), r(body)),
        Expr::LetStrict(b, x, body) => Expr::LetStrict(sb(b), r(x), r(body)),
        Expr::Let(Bind::Rec(bs), body) => Expr::Let(
            Bind::Rec(bs.iter().map(|(b, x)| (sb(b), subst_ty(x, v, t))).collect()),
            r(body),
        ),
        Expr::Case(s, b, res, alts) => Expr::Case(
            r(s),
            sb(b),
            st(res),
            alts.iter()
                .map(|a| Alt {
                    con: match &a.con {
                        AltCon::Con(c, fs) => AltCon::Con(c.clone(), fs.iter().map(sb).collect()),
                        c => c.clone(),
                    },
                    rhs: subst_ty(&a.rhs, v, t),
                })
                .collect(),
        ),
    }
}

/// A lambda, possibly under casts and type abstractions.
fn is_lam(e: &Expr) -> bool {
    match e {
        Expr::Lam(..) => true,
        Expr::Cast(x, _) | Expr::TyLam(_, _, x) => is_lam(x),
        _ => false,
    }
}

/// Whether the first thing `e` evaluates is a call of the variable `x`
/// (under casts and type applications) with atoms for arguments: `e`
/// itself, or the right side of its first strict binding.
fn calls_first(e: &Expr, x: u32) -> bool {
    let e = match e {
        Expr::LetStrict(_, r, _) => r,
        e => e,
    };
    let mut h = e;
    let mut applied = false;
    loop {
        match h {
            Expr::App(f, a) if a.is_atom() => {
                applied = true;
                h = f;
            }
            Expr::Cast(y, _) | Expr::TyApp(y, _) => h = y,
            Expr::Var(v) => return applied && v.id == x,
            _ => return false,
        }
    }
}

/// `cast e t`, collapsing `cast (cast e t0) t` to `cast e t` (casts only
/// change types, and the lint checks the end-to-end cast).
fn cast(e: Expr, t: Type) -> Expr {
    match e {
        Expr::Cast(x, _) => Expr::Cast(x, t),
        Expr::Let(b, body) => Expr::Let(b, Box::new(cast(*body, t))),
        Expr::LetStrict(b, r, body) => Expr::LetStrict(b, r, Box::new(cast(*body, t))),
        Expr::Case(s, b, _, alts) => Expr::Case(
            s,
            b,
            t.clone(),
            alts.into_iter()
                .map(|a| Alt {
                    con: a.con,
                    rhs: cast(a.rhs, t.clone()),
                })
                .collect(),
        ),
        Expr::Panic(m, _) => Expr::Panic(m, t),
        e => Expr::Cast(Box::new(e), t),
    }
}

/// A copy of `e` with fresh ids for every term binder and fresh type
/// variables for every `Λ`.
pub fn freshen(e: &Expr, next: &mut u32) -> Expr {
    fn nb(b: &Binder, next: &mut u32, m: &mut HashMap<u32, u32>) -> Binder {
        let id = *next;
        *next += 1;
        m.insert(b.id.id, id);
        Binder::new(Id::new(b.id.name.clone(), id), b.mult, b.ty.clone())
    }
    fn go(e: &Expr, next: &mut u32, m: &mut HashMap<u32, u32>) -> Expr {
        match e {
            Expr::Var(v) => match m.get(&v.id) {
                Some(n) => Expr::Var(Id::new(v.name.clone(), *n)),
                None => e.clone(),
            },
            Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => e.clone(),
            Expr::Con(c, ts, a) => Expr::Con(
                c.clone(),
                ts.clone(),
                a.iter().map(|x| go(x, next, m)).collect(),
            ),
            Expr::Prim(o, ts, a) => {
                Expr::Prim(*o, ts.clone(), a.iter().map(|x| go(x, next, m)).collect())
            }
            Expr::Extern(n, a) => {
                Expr::Extern(n.clone(), a.iter().map(|x| go(x, next, m)).collect())
            }
            Expr::App(f, a) => {
                let f = go(f, next, m);
                Expr::App(Box::new(f), Box::new(go(a, next, m)))
            }
            Expr::TyApp(f, t) => Expr::TyApp(Box::new(go(f, next, m)), t.clone()),
            Expr::Cast(x, t) => Expr::Cast(Box::new(go(x, next, m)), t.clone()),
            Expr::TyLam(v, k, x) => {
                let v2 = TyVar::fresh(&v.name);
                let x2 = subst_ty(x, v, &Type::Var(v2.clone()));
                Expr::TyLam(v2, k.clone(), Box::new(go(&x2, next, m)))
            }
            Expr::Lam(b, x) => {
                let b = nb(b, next, m);
                Expr::Lam(b, Box::new(go(x, next, m)))
            }
            Expr::Let(Bind::NonRec(b, r), x) => {
                let r = go(r, next, m);
                let b = nb(b, next, m);
                Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(go(x, next, m)))
            }
            Expr::LetStrict(b, r, x) => {
                let r = go(r, next, m);
                let b = nb(b, next, m);
                Expr::LetStrict(b, Box::new(r), Box::new(go(x, next, m)))
            }
            Expr::Let(Bind::Rec(bs), x) => {
                let nbs: Vec<Binder> = bs.iter().map(|(b, _)| nb(b, next, m)).collect();
                let rs: Vec<Expr> = bs.iter().map(|(_, r)| go(r, next, m)).collect();
                Expr::Let(
                    Bind::Rec(nbs.into_iter().zip(rs).collect()),
                    Box::new(go(x, next, m)),
                )
            }
            Expr::Case(s, b, t, alts) => {
                let s = go(s, next, m);
                let b = nb(b, next, m);
                let alts = alts
                    .iter()
                    .map(|a| {
                        let con = match &a.con {
                            AltCon::Con(c, fs) => {
                                AltCon::Con(c.clone(), fs.iter().map(|f| nb(f, next, m)).collect())
                            }
                            c => c.clone(),
                        };
                        Alt {
                            con,
                            rhs: go(&a.rhs, next, m),
                        }
                    })
                    .collect();
                Expr::Case(Box::new(s), b, t.clone(), alts)
            }
        }
    }
    go(e, next, &mut HashMap::new())
}

// ---------------------------------------------------------------------
// Occurrence analysis

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Occ {
    count: u32,
    /// Some occurrence is inside a lambda (or a recursive binding), where
    /// it may be evaluated many times.
    in_lam: bool,
}

/// Occurrence counts of every variable (ids are unique within a binding).
/// An occurrence is "under a lambda" when a lambda (or recursive binding)
/// lies between it and its binder.
fn occ_analyze(e: &Expr, m: &mut HashMap<u32, Occ>) {
    fn binders(e: &Expr) -> Vec<u32> {
        match e {
            Expr::Lam(b, _) | Expr::LetStrict(b, _, _) | Expr::Let(Bind::NonRec(b, _), _) => {
                vec![b.id.id]
            }
            Expr::Let(Bind::Rec(bs), _) => bs.iter().map(|(b, _)| b.id.id).collect(),
            Expr::Case(_, b, _, alts) => {
                let mut v = vec![b.id.id];
                for a in alts {
                    if let AltCon::Con(_, fs) = &a.con {
                        v.extend(fs.iter().map(|f| f.id.id));
                    }
                }
                v
            }
            _ => vec![],
        }
    }
    fn go(e: &Expr, depth: u32, m: &mut HashMap<u32, Occ>, bd: &mut HashMap<u32, u32>) {
        for b in binders(e) {
            bd.insert(b, depth);
            m.entry(b).or_default();
        }
        match e {
            Expr::Var(v) => {
                let under = depth > bd.get(&v.id).copied().unwrap_or(0);
                let o = m.entry(v.id).or_default();
                o.count = o.count.saturating_add(1);
                o.in_lam |= under;
            }
            Expr::Lam(b, x) => {
                // The parameter is bound inside the lambda.
                bd.insert(b.id.id, depth + 1);
                go(x, depth + 1, m, bd);
            }
            Expr::Let(Bind::Rec(bs), x) => {
                bs.iter().for_each(|(_, r)| go(r, depth + 1, m, bd));
                go(x, depth, m, bd);
            }
            Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => {}
            Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
                a.iter().for_each(|x| go(x, depth, m, bd))
            }
            Expr::App(f, a) => {
                go(f, depth, m, bd);
                go(a, depth, m, bd);
            }
            Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) => go(x, depth, m, bd),
            Expr::Let(Bind::NonRec(_, r), x) | Expr::LetStrict(_, r, x) => {
                go(r, depth, m, bd);
                go(x, depth, m, bd);
            }
            Expr::Case(s, _, _, alts) => {
                go(s, depth, m, bd);
                alts.iter().for_each(|a| go(&a.rhs, depth, m, bd));
            }
        }
    }
    go(e, 0, m, &mut HashMap::new());
}

// ---------------------------------------------------------------------
// Inlining candidates and global DCE

fn globals_in(e: &Expr, out: &mut Vec<String>) {
    walk(e, &mut |s| {
        if let Expr::Global(g) = s {
            out.push(g.clone());
        }
    });
}

/// The global that `e` names when it is an alias: a global under type
/// abstractions, type applications and casts.
fn alias_target(e: &Expr) -> &str {
    let mut a = e;
    while let Expr::TyLam(_, _, x) | Expr::TyApp(x, _) | Expr::Cast(x, _) = a {
        a = x;
    }
    match a {
        Expr::Global(g) => g,
        _ => "",
    }
}

fn is_alias(e: &Expr) -> bool {
    !alias_target(e).is_empty()
}

/// A constant: a literal (a string too: a static object), or a constructor
/// applied to literals that are not strings (`I# 1`), possibly under
/// casts. Bound at the top level it would be a CAF, a static thunk that
/// every use forces (FEAT-1004). A literal is replaced by its value
/// wherever it occurs; a constructor where it is taken apart (the
/// scrutinee of a `case`, a strict `let`), so that its box goes away.
/// Elsewhere the shared CAF stays: a copy would allocate a box at every
/// use, and in the field of a dictionary it would not be an atom (the
/// floating of dictionary fields would define the field again).
fn is_constant(e: &Expr) -> bool {
    match e {
        Expr::Lit(_) => true,
        Expr::Con(_, _, args) => args
            .iter()
            .all(|a| matches!(a, Expr::Lit(l) if !matches!(l, Lit::Str(_)))),
        Expr::Cast(x, _) => is_constant(x),
        _ => false,
    }
}

/// Top-level functions that may be inlined at call sites: non-recursive
/// lambdas (possibly under `Λ`s) that are small or called exactly once.
///
/// The simplifier simplifies an inlined body again and inlines the
/// candidates in it, so a call inside an inlined function is copied to
/// each of that function's call sites: a worker called once, by its
/// wrapper, is inlined into every caller of the wrapper, and with it the
/// workers that worker calls, which is code exponential in the depth of
/// the calls (BUG-0021). A function called once is therefore inlined only
/// while its copies stay within [`COPY_BUDGET`]. A small function is
/// inlined at all its calls, but the inlined copies of its callers copy
/// them too: in a chain of small functions each calling the next twice
/// (the copies of an unrolled loop that continues from two branches,
/// FEAT-0094) the last is copied 2^n times within one round, before their
/// growing sizes stop it in the next (BUG-0039). The copies beyond its own
/// calls are therefore limited too, by [`SMALL_COPY_BUDGET`].
fn inline_candidates(p: &Program) -> HashMap<String, Expr> {
    let refs: HashMap<&str, Vec<String>> = p
        .binds
        .iter()
        .map(|b| {
            let mut v = Vec::new();
            globals_in(&b.expr, &mut v);
            (b.name.as_str(), v)
        })
        .collect();
    let names: HashSet<&str> = p.binds.iter().map(|b| b.name.as_str()).collect();
    let is_wrapper = |b: &TopBind| {
        let mut body = &b.expr;
        while let Expr::TyLam(_, _, x) = body {
            body = x;
        }
        names.contains(format!("{}$w", b.name).as_str())
            || names.contains(format!("{}$c", b.name).as_str())
            || crate::io::is_wrapper(&b.name, body)
    };
    let wrappers: HashSet<&str> = p
        .binds
        .iter()
        .filter(|b| is_wrapper(b))
        .map(|b| b.name.as_str())
        .collect();
    let breakers = loop_breakers(p, &refs, &wrappers);
    let mut copies = Copies {
        callers: HashMap::new(),
        kinds: HashMap::new(),
        memo: HashMap::new(),
        visiting: Vec::new(),
    };
    for (b, v) in &refs {
        for g in v {
            copies.callers.entry(g.as_str()).or_default().push(b);
        }
    }
    for b in &p.binds {
        let mut body = &b.expr;
        while let Expr::TyLam(_, _, x) = body {
            body = x;
        }
        // Aliases (`(+) = primIntAdd`, or a cast of one such as
        // `primBindIO = cast prim$io_bind`) are inlined like small functions.
        let alias = is_alias(&b.expr) && alias_target(&b.expr) != b.name;
        let constant = is_constant(&b.expr);
        if b.name == "main" || !(matches!(body, Expr::Lam(..)) || alias || constant) {
            continue;
        }
        // A wrapper of the worker/wrapper split only calls its worker: it
        // is always inlined, even though the worker may call it back.
        let wrapper = wrappers.contains(b.name.as_str());
        // A worker returning an unboxed tuple stays a call: its returns may
        // only be taken apart by a `case` on the call (06-ir.md §1.7). Its
        // wrappers (which only unbox and call) are inlined.
        if crate::cpr::returns_utup(&b.ty) && !wrapper {
            continue;
        }
        let size = size(&b.expr);
        let once = copies.callers.get(b.name.as_str()).map(Vec::len) == Some(1);
        let breaker = breakers.contains(&b.name);
        let kind = if wrapper || (alias && !breaker) || constant {
            Inline::Always
        } else if size <= INLINE_SIZE && !breaker {
            Inline::Small(size)
        } else if once && !breaker {
            Inline::Once(size)
        } else {
            continue;
        };
        copies.kinds.insert(&b.name, kind);
    }
    p.binds
        .iter()
        .filter(|b| copies.inlined(&b.name))
        .map(|b| (b.name.clone(), b.expr.clone()))
        .collect()
}

/// The extra expression nodes that inlining a function called once may
/// make when its call is copied: its size times the copies beyond the
/// first. Small enough that the copies of copies stop after a few levels,
/// big enough for the loop bodies and string appends that benefit
/// (BUG-0021).
pub const COPY_BUDGET: usize = 500;

/// The extra expression nodes that inlining a small function may make
/// through the copies of its inlined callers: its size times its copies
/// beyond its own calls (BUG-0039). Far above what ordinary code reaches
/// (a small helper of a small function called in dozens of places), so
/// only the chains whose copies double at each call stop.
pub const SMALL_COPY_BUDGET: usize = 4_000;

/// How a candidate for inlining is inlined.
#[derive(Clone, Copy)]
enum Inline {
    /// At every call site (wrappers and aliases).
    Always,
    /// Small: at every call site, while the copies its inlined callers
    /// make of its calls stay within [`SMALL_COPY_BUDGET`] (its size).
    Small(usize),
    /// Called once: inlined while its copies stay within [`COPY_BUDGET`]
    /// (its size).
    Once(usize),
}

/// The copies of the calls of each global after inlining (see
/// [`inline_candidates`]).
struct Copies<'a> {
    /// The bindings each global occurs in, once per occurrence.
    callers: HashMap<&'a str, Vec<&'a str>>,
    kinds: HashMap<&'a str, Inline>,
    memo: HashMap<&'a str, usize>,
    visiting: Vec<&'a str>,
}

impl<'a> Copies<'a> {
    fn inlined(&mut self, g: &str) -> bool {
        match self.kinds.get(g) {
            None => false,
            Some(Inline::Always) => true,
            Some(&Inline::Small(size)) => {
                let Some((&g, _)) = self.kinds.get_key_value(g) else {
                    return false;
                };
                let own = self.callers.get(g).map_or(0, Vec::len);
                let n = self.copies(g);
                n.saturating_sub(own).saturating_mul(size) <= SMALL_COPY_BUDGET
            }
            Some(&Inline::Once(size)) => {
                let Some((&g, _)) = self.kinds.get_key_value(g) else {
                    return false;
                };
                let n = self.copies(g);
                n.saturating_sub(1).saturating_mul(size) <= COPY_BUDGET
            }
        }
    }

    /// The number of copies of the occurrences of `g`: an occurrence in an
    /// inlined function counts once per copy of that function.
    fn copies(&mut self, g: &'a str) -> usize {
        if let Some(&n) = self.memo.get(g) {
            return n;
        }
        if self.visiting.contains(&g) {
            // A wrapper and its worker calling each other.
            return 1;
        }
        self.visiting.push(g);
        let callers = self.callers.get(g).cloned().unwrap_or_default();
        let mut n = 0usize;
        for b in callers {
            let k = if b != g && self.inlined(b) {
                self.copies(b)
            } else {
                1
            };
            n = n.saturating_add(k);
        }
        self.visiting.pop();
        self.memo.insert(g, n);
        n
    }
}

/// The top-level bindings that stay calls so that inlining terminates (as
/// GHC's loop breakers): without them the references between the others
/// have no cycle. A self-recursive binding is one; of a group of mutually
/// recursive bindings the largest is taken, which leaves the smaller ones
/// to be inlined into it, so the group becomes a loop. Wrappers are always
/// inlined, so references are followed through them.
fn loop_breakers(
    p: &Program,
    refs: &HashMap<&str, Vec<String>>,
    wrappers: &HashSet<&str>,
) -> HashSet<String> {
    let nodes: Vec<&TopBind> = p
        .binds
        .iter()
        .filter(|b| !wrappers.contains(b.name.as_str()))
        .collect();
    let index: HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    let succ: Vec<Vec<usize>> = nodes
        .iter()
        .map(|b| {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            let mut stack: Vec<&str> = refs[b.name.as_str()].iter().map(String::as_str).collect();
            while let Some(g) = stack.pop() {
                if !seen.insert(g) {
                    continue;
                }
                if wrappers.contains(g) {
                    if let Some(v) = refs.get(g) {
                        stack.extend(v.iter().map(String::as_str));
                    }
                } else if let Some(&i) = index.get(g) {
                    out.push(i);
                }
            }
            out.sort_unstable();
            out
        })
        .collect();
    let mut breakers = HashSet::new();
    let mut work: Vec<Vec<usize>> = vec![(0..nodes.len()).collect()];
    while let Some(set) = work.pop() {
        for scc in components(&succ, &set) {
            if let [v] = scc[..] {
                if succ[v].contains(&v) {
                    breakers.insert(nodes[v].name.clone());
                }
                continue;
            }
            let largest = scc
                .iter()
                .copied()
                .max_by_key(|&v| (size(&nodes[v].expr), std::cmp::Reverse(&nodes[v].name)))
                .expect("a component is not empty");
            breakers.insert(nodes[largest].name.clone());
            work.push(scc.into_iter().filter(|&v| v != largest).collect());
        }
    }
    breakers
}

/// The strongly connected components of the graph `succ` restricted to
/// `set` (Tarjan's algorithm with an explicit stack).
fn components(succ: &[Vec<usize>], set: &[usize]) -> Vec<Vec<usize>> {
    const UNSEEN: usize = usize::MAX;
    let n = succ.len();
    let mut member = vec![false; n];
    for &v in set {
        member[v] = true;
    }
    let mut index = vec![UNSEEN; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut next = 0;
    let mut out = Vec::new();
    for &root in set {
        if index[root] != UNSEEN {
            continue;
        }
        // (node, position in its successors); a node's entry sets its index.
        let mut calls = vec![(root, 0usize)];
        while let Some(&(v, i)) = calls.last() {
            if i == 0 && index[v] == UNSEEN {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                on_stack[v] = true;
            }
            if let Some(&w) = succ[v].get(i) {
                calls.last_mut().expect("the top of the stack").1 += 1;
                if !member[w] {
                    continue;
                }
                if index[w] == UNSEEN {
                    calls.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                calls.pop();
                if let Some(&(u, _)) = calls.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut c = Vec::new();
                    loop {
                        let w = stack.pop().expect("the root of the component");
                        on_stack[w] = false;
                        c.push(w);
                        if w == v {
                            break;
                        }
                    }
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Removes top-level bindings unreachable from `main` (when there is one)
/// and from the handlers of callbacks. The uncaught-exception hook goes
/// too, with its field, when nothing they reach raises a value
/// ([`live_globals`]).
pub fn dce_globals(p: &mut Program) -> usize {
    let Some(live) = live_globals(p) else {
        return 0;
    };
    // Every exception the program may raise is a message of the runtime,
    // which the runtime reports itself: no hook is registered, and the
    // code is that of a program without one (05-runtime.md §6.5).
    if p.uncaught_hook.as_ref().is_some_and(|h| !live.contains(h)) {
        p.uncaught_hook = None;
    }
    let before = p.binds.len();
    p.binds.retain(|b| live.contains(&b.name));
    before - p.binds.len()
}

/// The top-level bindings that `main` and the callback handlers reach;
/// `None` without `main`. When one of them raises a value (`raise`,
/// `raise_io`, which may be one of the frontend's), the uncaught-exception
/// hook (`Program::uncaught_hook`, 06-ir.md §1.8) and what it reaches are
/// live as well: the runtime calls it, and no binding names it. A program
/// whose failures are all messages of the runtime (`panic`, `error` through
/// `cirka_panic_bytes`, runtime errors) keeps no hook.
///
/// One judgment for every pass that leaves the dead bindings alone:
/// [`dce_globals`] removes them, the simplifier skips them, and float-in's
/// joint analysis of evaluated parameters and results
/// (`ww::whnf_params_and_results`) counts only the calls and returns of
/// the live ones, and float-in rewrites only those (BUG-0339). A binding
/// in this set names only bindings in it.
pub(crate) fn live_globals(p: &Program) -> Option<HashSet<String>> {
    p.bind("main")?;
    let index: HashMap<&str, &TopBind> = p.binds.iter().map(|b| (b.name.as_str(), b)).collect();
    let mut live: HashSet<String> = HashSet::new();
    let mut roots = vec!["main".to_string()];
    roots.extend(p.callback_handlers().map(str::to_string));
    reach(&index, roots, &mut live);
    if let Some(h) = &p.uncaught_hook
        && !live.contains(h)
        && live
            .iter()
            .any(|g| index.get(g.as_str()).is_some_and(|b| raises(&b.expr)))
    {
        reach(&index, vec![h.clone()], &mut live);
    }
    Some(live)
}

/// Adds to `live` the bindings that `roots` name and those they reach.
fn reach(index: &HashMap<&str, &TopBind>, mut roots: Vec<String>, live: &mut HashSet<String>) {
    while let Some(g) = roots.pop() {
        if live.contains(&g) {
            continue;
        }
        if let Some(b) = index.get(g.as_str()) {
            globals_in(&b.expr, &mut roots);
        }
        live.insert(g);
    }
}

/// Whether `e` raises a value (`raise`, `raise_io`).
fn raises(e: &Expr) -> bool {
    let mut found = false;
    walk(e, &mut |x| {
        found |= matches!(x, Expr::Prim(PrimOp::Raise | PrimOp::RaiseIO, ..));
    });
    found
}

/// Replaces every `cleanup (T) act h w` (06-ir.md §1.8, ADR-135) once the
/// bindings `main` does not reach are gone ([`dce_globals`]):
///
/// ```text
/// catch (T) act (λ(x : Any) (w' : Unit#). let! _ = h x w' in raise_io (T) x w') w
/// ```
///
/// when the program still has a `catch`, and `let! w' = w in act w'`
/// otherwise. A program without `catch` ends where an exception is raised
/// (abort mode, 05-runtime.md §6.1): nothing would see what a cleanup did,
/// and a `catch` made for it would make the whole program unwind. Every
/// build runs this before the optimizations, whatever their level: no
/// `cleanup` reaches MIR. Returns the number of `cleanup`s replaced.
pub fn resolve_cleanups(p: &mut Program) -> Result<usize, Diagnostic> {
    dce_globals(p);
    if !has_prim(p, PrimOp::Cleanup) {
        return Ok(0);
    }
    let catches = has_catch(p);
    let mut next = p.max_id() + 1;
    let mut n = 0;
    for b in &mut p.binds {
        let e = std::mem::replace(&mut b.expr, Expr::Lit(Lit::Unit));
        b.expr = resolve_cleanup(e, catches, &mut next, &mut n);
    }
    lint_all(p, "resolve-cleanups")?;
    Ok(n)
}

/// Whether `p` has a `catch` (06-ir.md §1.8): once the bindings `main` does
/// not reach are gone, whether the program unwinds (05-runtime.md §6.1).
/// [`resolve_cleanups`] makes a `catch` of a `cleanup` only in such a
/// program, so the answer is the same before and after it; the strictness
/// analysis counts the writes to the program's memory as effects only there
/// (`ww::Effects`). No optimization adds a `catch`.
pub(crate) fn has_catch(p: &Program) -> bool {
    has_prim(p, PrimOp::Catch)
}

/// Whether some binding of `p` uses the primitive `op`.
fn has_prim(p: &Program, op: PrimOp) -> bool {
    p.binds.iter().any(|b| {
        let mut found = false;
        walk(&b.expr, &mut |e| {
            found |= matches!(e, Expr::Prim(o, ..) if *o == op);
        });
        found
    })
}

/// [`resolve_cleanups`] in `e` (the inner `cleanup`s first). Each rewrite
/// passes Lint when the `cleanup` did: `act` and `h` stay ω (in `catch`, or
/// gone), and the token keeps a single use (a linear `w` stays valid).
fn resolve_cleanup(e: Expr, catches: bool, next: &mut u32, n: &mut usize) -> Expr {
    let e = map_children(e, &mut |c| resolve_cleanup(c, catches, next, n));
    let Expr::Prim(PrimOp::Cleanup, ts, args) = e else {
        return e;
    };
    // Lint rejects other shapes: lowering them to MIR reports the ICE.
    let [act, h, w] = match <[Expr; 3]>::try_from(args) {
        Ok(a) if ts.len() == 1 => a,
        Ok(a) => return Expr::Prim(PrimOp::Cleanup, ts, a.into()),
        Err(a) => return Expr::Prim(PrimOp::Cleanup, ts, a),
    };
    *n += 1;
    let mut fresh = |name: &str, ty: Type| {
        *next += 1;
        Binder::new(Id::new(name, *next), Mult::Many, ty)
    };
    let w1 = fresh("w", Type::unit());
    if !catches {
        let run = Expr::app(act, [Expr::var(&w1.id)]);
        return Expr::LetStrict(w1, Box::new(w), Box::new(run));
    }
    let x = fresh("exn", Type::Any);
    let u = fresh("u", Type::unit());
    let (xv, wv) = (Expr::var(&x.id), Expr::var(&w1.id));
    let release = Expr::app(h, [xv.clone(), wv.clone()]);
    let again = Expr::Prim(PrimOp::RaiseIO, ts.clone(), vec![xv, wv]);
    let body = Expr::LetStrict(u, Box::new(release), Box::new(again));
    let handler = Expr::Lam(x, Box::new(Expr::Lam(w1, Box::new(body))));
    Expr::Prim(PrimOp::Catch, ts, vec![act, handler, w])
}

// ---------------------------------------------------------------------
// The simplifier

struct Simp<'a> {
    p: &'a Program,
    inl: &'a HashMap<String, Expr>,
    occ: HashMap<u32, Occ>,
    /// Pending substitutions: atoms (copied at every occurrence) or
    /// single-occurrence expressions (moved to their occurrence).
    sub: HashMap<u32, Expr>,
    /// Multiplicity and unboxedness of every binder seen so far.
    env: HashMap<u32, (Mult, bool)>,
    /// The type of every binder seen so far (a cast of a variable to its
    /// own type is removed).
    tys: HashMap<u32, Type>,
    /// Variables known to be bound to a constructor applied to atoms.
    /// A variable in `known` is evaluated (BUG-0340): a `case` of it picks
    /// the alternative and a strict binding of it is a substitution, so
    /// nothing evaluates it again. Bound by `let!` or in an alternative of
    /// a `case`, it is; bound lazily, only when building the constructor
    /// evaluates nothing ([`Simp::remember`]): a strict field holding a
    /// variable that may be a thunk evaluates that variable when the
    /// constructor is evaluated; such a one is in `unevaluated`.
    ///
    /// One exception (BUG-0344, the widened invariant (I) of 06-ir.md):
    /// in the scope where [`Simp::force_fields`] opened a lazily bound
    /// constructor `w = K ys`, `w` is known but stays a thunk. Every
    /// computed field of it has been evaluated there by the `let!`s
    /// force_fields made, so forcing `w` only builds `K` of evaluated
    /// atoms: it cannot fail, diverge or have an effect, and gives one
    /// determined value. Whatever the simplifier does with a known `w`
    /// (`value()`, case-of-known-constructor, `let! b = w` as a
    /// substitution, `total`) only drops or moves such a force. Core → MIR
    /// judges `w` again by its own facts and forces it where it needs its
    /// value.
    known: HashMap<u32, (String, Vec<Type>, Vec<Expr>)>,
    /// Variables bound lazily to a constructor applied to atoms that is
    /// not a value (BUG-0340): not evaluated yet, so not in `known`.
    /// Evaluating one only evaluates its computed fields in order and
    /// builds it, so a `case` or a strict binding of it binds those
    /// fields by `let!` and then takes it apart ([`Simp::force_fields`]).
    unevaluated: HashMap<u32, (String, Vec<Type>, Vec<Expr>)>,
    /// Variables known to be evaluated (`let!` and case binders, lambdas),
    /// and the parameters of the binding seeded by their true joint facts
    /// ([`seed_params`], BUG-0344): at every entry each is evaluated, or a thunk
    /// that only builds a constructor of evaluated atoms (06-ir.md,
    /// invariant (I)), so dropping a force of it changes nothing.
    evaluated: HashSet<u32>,
    /// Top-level bindings that are constructors applied to atoms
    /// (e.g. type-class dictionaries).
    known_globals: &'a HashMap<String, KnownGlobal>,
    /// The one judgment of values (BUG-0339).
    values: &'a crate::value::Values,
    next: u32,
    changed: bool,
    st: Stats,
    /// The size of the copies case-of-case made in this round
    /// ([`CASE_COPY_BUDGET`]).
    copies: usize,
    /// What the copies of case-of-case have added to each binding so far
    /// in the pipeline, with those of the functions inlined into it.
    copied: &'a HashMap<String, usize>,
    /// What they have added to this binding, this round included.
    case_spent: usize,
    /// What they may add to this binding: [`CASE_COPY_BUDGET`] beyond its
    /// size without them, at the start of the round. Charged on every
    /// path, it bounds the binding to twice that size and a constant.
    case_allow: usize,
    /// The copies this binding made itself so far in the pipeline (not
    /// those it inherited or inlined): [`CASE_COPY_BUDGET`] less them
    /// stays available whatever it inherited ([`Self::room`]).
    case_own: usize,
    /// The size of the copies of the step `case_of_case_ok` accepted last,
    /// charged by `case` without measuring them again.
    charge: std::cell::Cell<usize>,
}

/// The rest of a binding sequence being built by case-of-known-constructor.
enum K {
    Expr(Expr),
    Fields(VecDeque<(Binder, Expr, bool)>, Option<(Binder, Expr)>, Expr),
}

/// The rest `k` has a `case` on the variable `x`.
fn k_scrutinizes(k: &K, x: u32) -> bool {
    let on_x = |e: &Expr| {
        let mut found = false;
        walk(e, &mut |s| {
            if let Expr::Case(sc, ..) = s
                && matches!(&**sc, Expr::Var(v) if v.id == x)
            {
                found = true;
            }
        });
        found
    };
    match k {
        K::Expr(e) => on_x(e),
        K::Fields(items, cb, rhs) => {
            items.iter().any(|(_, a, _)| on_x(a))
                || cb.as_ref().is_some_and(|(_, c)| on_x(c))
                || on_x(rhs)
        }
    }
}

const MANY: Occ = Occ {
    count: u32::MAX,
    in_lam: true,
};

impl Simp<'_> {
    fn hit(&mut self) {
        self.changed = true;
    }

    fn bind(&mut self, b: &Binder) {
        self.env.insert(b.id.id, (b.mult, b.ty.is_unboxed()));
        self.tys.insert(b.id.id, b.ty.clone());
    }

    fn occ(&self, x: u32) -> Occ {
        self.occ.get(&x).copied().unwrap_or(MANY)
    }

    fn uses_linear(&self, e: &Expr) -> bool {
        free_vars(e)
            .iter()
            .any(|v| self.env.get(v).is_some_and(|(m, _)| *m == Mult::One))
    }

    fn is_unboxed_var(&self, e: &Expr) -> bool {
        matches!(e, Expr::Var(v) if self.env.get(&v.id).is_some_and(|(_, u)| *u))
    }

    /// `x` is substituted by atom `a`: its occurrences become `a`'s, and
    /// the occurrence of `a` that bound `x` disappears.
    fn transfer_occ(&mut self, x: u32, a: &Expr) {
        self.transfer_occ_by(x, a, 1);
    }

    /// Like `transfer_occ`, but `removed` occurrences of `a` disappear (0
    /// when `a` stays where it was, e.g. the field of a known constructor
    /// that remains bound).
    fn transfer_occ_by(&mut self, x: u32, a: &Expr, removed: u32) {
        let mut a = a;
        while let Expr::TyApp(e, _) | Expr::Cast(e, _) = a {
            a = e;
        }
        if let Expr::Var(y) = a {
            let ox = self.occ(x);
            let oy = self.occ.entry(y.id).or_default();
            oy.count = oy.count.saturating_add(ox.count).saturating_sub(removed);
            oy.in_lam |= ox.in_lam;
        }
    }

    /// Whether building `e` evaluates nothing ([`crate::value::Values::value`],
    /// BUG-0339), counting as evaluated the variables this pass knows to
    /// be: those in `evaluated`, the unboxed ones and the known
    /// constructors (evaluated by the invariant of `known`).
    fn value(&self, e: &Expr) -> bool {
        self.values.value(e, &|v: &Id| {
            self.evaluated.contains(&v.id)
                || self.known.contains_key(&v.id)
                || self.env.get(&v.id).is_some_and(|(_, u)| *u)
        })
    }

    /// Records what `x = r` tells of `x`: a lambda is evaluated, a
    /// constructor of atoms is known. `strict` says whether the binding
    /// evaluates `r` (`let!`): the constructor is then evaluated, its strict
    /// fields with it. Bound lazily (BUG-0340), a constructor is known only
    /// when it is a value ([`Self::value`]): `let w = W x` with a strict
    /// field and `x` maybe a thunk is not evaluated, and taking it apart
    /// without evaluating it would not evaluate `x`. It is recorded in
    /// `unevaluated` then: a `case` of `w` binds `x` by `let!` first.
    fn remember(&mut self, x: u32, r: &Expr, strict: bool) {
        // A lambda is a value: its variable is evaluated.
        if is_lam(r) {
            self.evaluated.insert(x);
        }
        if let Expr::Con(k, ts, a) = r
            && a.iter().all(|e| e.is_atom())
        {
            let evaluated = strict || self.value(r);
            self.record_con(x, (k.clone(), ts.clone(), a.clone()), evaluated);
        }
        // A cast that keeps the type of a known constructor (the identity
        // of an erased proof: `primRewrite`); of one not evaluated yet, the
        // same unless the binding evaluates it.
        if let Expr::Cast(y, t) = r {
            if let Some(con) = self.cast_known(y, t) {
                self.known.insert(x, con);
            } else if let Some(con) = self.cast_in(&self.unevaluated, y, t) {
                self.record_con(x, con, strict);
            }
        }
        // A constructor packed into `Any` (an existential field, like the
        // handler in a list of handlers, spec-v0.0.7.md §2.7): the cast
        // that unpacks it to its own type meets a known constructor. A
        // constructor bound lazily only when it is a value, as above; a
        // known variable is evaluated already.
        if let Expr::Cast(y, Type::Any) = r {
            match &**y {
                Expr::Con(k, ts, a) if a.iter().all(|e| e.is_atom()) => {
                    let evaluated = strict || self.value(y);
                    self.record_con(x, (k.clone(), ts.clone(), a.clone()), evaluated);
                }
                Expr::Var(v) => {
                    if let Some(con) = self.known.get(&v.id).cloned() {
                        self.known.insert(x, con);
                    } else if let Some(con) = self.unevaluated.get(&v.id).cloned() {
                        self.record_con(x, con, strict);
                    }
                }
                _ => {}
            }
        }
    }

    /// Records that `x` is bound to the constructor `con` of atoms: in
    /// `known` when `x` is evaluated, else in `unevaluated` (BUG-0340),
    /// when the fields its building computes are known (not a newtype's).
    fn record_con(&mut self, x: u32, con: (String, Vec<Type>, Vec<Expr>), evaluated: bool) {
        if evaluated {
            self.known.insert(x, con);
        } else if self.values.computed_fields(&con.0).is_some() {
            self.unevaluated.insert(x, con);
        }
    }

    /// The strict bindings that evaluate the computed fields of `x`, bound
    /// lazily to a constructor that is not evaluated yet (`unevaluated`,
    /// BUG-0340), with the constructor whose fields they replace.
    /// Evaluating `x` only evaluates those fields in order and builds the
    /// constructor, so once they are bound `x` may be taken apart: each
    /// computed field whose atom is not known to be evaluated
    /// ([`Self::value`]) gets `let! u = a` (in field order) and `u` in
    /// its place; a lazy field keeps its atom. `None` when `x` is not
    /// there, or it or a field is linear (as `known_scrut` refuses them:
    /// the binding of `x` that stays would use the field as well) or
    /// erased.
    ///
    /// The caller makes `x` known in the scope of those `let!`s, though `x`
    /// stays bound to a thunk above them (BUG-0344's widened invariant (I),
    /// 06-ir.md; see [`Simp::known`]): an occurrence of `x` or of an alias
    /// of it in the scope, passed to a function whose parameter is seeded,
    /// is such a thunk, whose computed fields are evaluated by then, so
    /// forcing it only allocates. Core → MIR keeps the force (its facts
    /// see the thunk): the seed is lost, a cost and no error, which
    /// [`lost_seeds`] counts.
    #[allow(clippy::type_complexity)]
    fn force_fields(
        &mut self,
        x: u32,
    ) -> Option<(Vec<(Binder, Expr)>, (String, Vec<Type>, Vec<Expr>))> {
        let (k, ts, args) = self.unevaluated.get(&x)?.clone();
        let many = |v: &u32| self.env.get(v).is_some_and(|(m, _)| *m == Mult::Many);
        if !many(&x) || args.iter().any(|a| free_vars(a).iter().any(|v| !many(v))) {
            return None;
        }
        let computes = self.values.computed_fields(&k)?.to_vec();
        let fts = self.field_types(&k, &ts)?;
        if computes.len() != args.len() || fts.len() != args.len() {
            return None;
        }
        let mut binds = Vec::new();
        let mut atoms = Vec::with_capacity(args.len());
        for ((a, comp), ft) in args.into_iter().zip(computes).zip(fts) {
            if !comp || self.value(&a) {
                atoms.push(a);
                continue;
            }
            let u = Binder::new(Id::new("u", self.next), Mult::Many, ft);
            self.next += 1;
            self.bind(&u);
            self.evaluated.insert(u.id.id);
            atoms.push(Expr::Var(u.id.clone()));
            binds.push((u, a));
        }
        Some((binds, (k, ts, atoms)))
    }

    fn expr(&mut self, e: Expr) -> Expr {
        match e {
            Expr::Var(x) => match self.sub.get(&x.id) {
                Some(r) if r.is_atom() => r.clone(),
                Some(_) => self.sub.remove(&x.id).unwrap(),
                None => Expr::Var(x),
            },
            // An alias (`(+) = primIntAdd`) is replaced by what it names
            // wherever it occurs, not only when called: passed to a
            // higher-order function, the function it names is known
            // (FEAT-0061, `sat.rs`). A polymorphic alias only under its
            // type applications (`alias_at_types`): alone it would leave a
            // `Λ` where an atom was (the field of a dictionary). A literal
            // constant is replaced by its value likewise (`is_constant`).
            Expr::Global(g) => match self.inl.get(&g) {
                Some(body)
                    if (is_alias(body) && !matches!(body, Expr::TyLam(..)))
                        || (is_constant(body) && body.is_atom()) =>
                {
                    self.hit();
                    self.st.inlined += 1;
                    let copy = freshen(body, &mut self.next);
                    self.expr(copy)
                }
                _ => Expr::Global(g),
            },
            Expr::Lit(_) | Expr::Panic(..) => e,
            Expr::Con(c, ts, mut a) => {
                // A newtype constructor is a cast: it cancels with the casts
                // of its patterns, and the value underneath shows through.
                if a.len() == 1
                    && let Some(t) = self.newtype_cast_type(&c, &ts)
                {
                    let x = self.expr(a.remove(0));
                    self.hit();
                    return self.cast_to(x, t);
                }
                Expr::Con(c, ts, a.into_iter().map(|x| self.expr(x)).collect())
            }
            Expr::Extern(n, a) => Expr::Extern(n, a.into_iter().map(|x| self.expr(x)).collect()),
            Expr::Prim(op, ts, a) => {
                let a: Vec<Expr> = a.into_iter().map(|x| self.expr(x)).collect();
                match fold(op, &a) {
                    Some(l) => {
                        self.hit();
                        self.st.folded += 1;
                        Expr::Lit(l)
                    }
                    None => Expr::Prim(op, ts, a),
                }
            }
            Expr::App(f, a) => {
                let f = self.callee(*f);
                let a = self.expr(*a);
                self.apply(f, a)
            }
            Expr::TyApp(f, t) => {
                let e = Expr::TyApp(f, t);
                if let Some(r) = self.alias_at_types(&e) {
                    return r;
                }
                let Expr::TyApp(f, t) = e else { unreachable!() };
                let f = self.expr(*f);
                self.ty_apply(f, t)
            }
            Expr::Lam(b, x) => {
                self.bind(&b);
                Expr::Lam(b, Box::new(self.expr(*x)))
            }
            Expr::TyLam(v, k, x) => Expr::TyLam(v, k, Box::new(self.expr(*x))),
            Expr::Cast(x, t) => {
                let x = self.expr(*x);
                self.cast_to(x, t)
            }
            Expr::Let(Bind::NonRec(b, r), body) => {
                let o = self.occ(b.id.id);
                if o.count == 0 && b.mult != Mult::One {
                    self.hit();
                    self.st.dead += 1;
                    return self.expr(*body);
                }
                let r = self.expr(*r);
                self.let_lazy(b, r, K::Expr(*body))
            }
            Expr::Let(Bind::Rec(bs), body) => {
                for (b, _) in &bs {
                    self.bind(b);
                }
                let bs: Vec<(Binder, Expr)> =
                    bs.into_iter().map(|(b, r)| (b, self.expr(r))).collect();
                let body = self.expr(*body);
                if bs.iter().all(|(b, _)| !occurs(&body, b.id.id)) {
                    self.hit();
                    self.st.dead += 1;
                    return body;
                }
                Expr::Let(Bind::Rec(bs), Box::new(body))
            }
            Expr::LetStrict(b, r, body) => {
                let r = self.constant_value(*r);
                let r = self.expr(r);
                self.let_strict(b, r, K::Expr(*body))
            }
            Expr::Case(s, b, res, alts) => {
                let s = self.constant_value(*s);
                let s = self.expr(s);
                self.case(s, b, res, alts)
            }
        }
    }

    /// The value of a constant global taken apart here (`is_constant`):
    /// the scrutinee or the bound value of a strict `let` (FEAT-1004).
    fn constant_value(&mut self, e: Expr) -> Expr {
        if let Expr::Global(g) = &e
            && let Some(body) = self.inl.get(g)
            && is_constant(body)
        {
            self.hit();
            self.st.inlined += 1;
            return freshen(body, &mut self.next);
        }
        e
    }

    /// `g @t₁ .. @tₙ` for a polymorphic alias `g = Λa₁..aₖ. h ..` with
    /// k ≤ n: what `g` names at those types (FEAT-0061).
    fn alias_at_types(&mut self, e: &Expr) -> Option<Expr> {
        let mut ts = Vec::new();
        let mut h = e;
        while let Expr::TyApp(x, t) = h {
            ts.push(t.clone());
            h = x;
        }
        ts.reverse();
        let Expr::Global(g) = h else { return None };
        let body = self.inl.get(g)?;
        if !is_alias(body) {
            return None;
        }
        let mut k = 0;
        let mut b = body;
        while let Expr::TyLam(_, _, x) = b {
            k += 1;
            b = x;
        }
        if k == 0 || k > ts.len() {
            return None;
        }
        self.hit();
        self.st.inlined += 1;
        let mut r = freshen(body, &mut self.next);
        for t in ts {
            r = self.ty_apply(r, t);
        }
        Some(self.expr(r))
    }

    /// Simplifies the head of an application, inlining a top-level
    /// function there.
    fn callee(&mut self, f: Expr) -> Expr {
        match f {
            Expr::Global(g) => match self.inl.get(&g) {
                Some(body) => {
                    self.hit();
                    self.st.inlined += 1;
                    // The copies the body holds now count for this binding
                    // (no more than the body: a wrapper holds none).
                    let held = self.copied.get(&g).copied().unwrap_or(0);
                    self.case_spent += held.min(size(body));
                    let copy = freshen(body, &mut self.next);
                    self.expr(copy)
                }
                None => Expr::Global(g),
            },
            Expr::TyApp(h, t) => {
                let h = self.callee(*h);
                self.ty_apply(h, t)
            }
            Expr::Cast(h, t) => {
                let h = self.callee(*h);
                cast(h, t)
            }
            f => self.expr(f),
        }
    }

    fn run(&mut self, k: K) -> Expr {
        match k {
            K::Expr(e) => self.expr(e),
            K::Fields(mut items, cb, rhs) => match items.pop_front() {
                None => match cb {
                    Some((b, con)) => {
                        let con = self.expr(con);
                        self.let_lazy(b, con, K::Expr(rhs))
                    }
                    None => self.expr(rhs),
                },
                Some((f, a, strict)) => {
                    let rest = K::Fields(items, cb, rhs);
                    // An unboxed field is evaluated, whatever the data type
                    // says about its strictness.
                    if strict || f.ty.is_unboxed() {
                        self.let_strict(f, a, rest)
                    } else {
                        self.let_lazy(f, a, rest)
                    }
                }
            },
        }
    }

    /// `f a` with both simplified.
    fn apply(&mut self, f: Expr, a: Expr) -> Expr {
        match f {
            Expr::Lam(b, body) => self.beta(b, *body, a),
            Expr::Let(bind, body) => {
                self.hit();
                self.st.floated += 1;
                Expr::Let(bind, Box::new(self.apply(*body, a)))
            }
            Expr::LetStrict(b, r, body) => {
                self.hit();
                self.st.floated += 1;
                Expr::LetStrict(b, r, Box::new(self.apply(*body, a)))
            }
            // `(cast (λb. body) (t1 -> t2)) a` = `cast (body[b := cast a]) t2`:
            // a cast only changes types (IO over `Unit# -> a`), so the
            // application goes through it (BUG-0011).
            Expr::Cast(h, Type::Fun(_, t1, t2)) if matches!(*h, Expr::Lam(..)) => {
                let Expr::Lam(b, body) = *h else {
                    unreachable!()
                };
                let a = if b.ty.alpha_eq(&t1) {
                    a
                } else {
                    cast(a, b.ty.clone())
                };
                let r = self.beta(b, *body, a);
                cast(r, *t2)
            }
            // `(case s of p -> e) a` = `case s of p -> e a` (`a` an atom).
            Expr::Case(s, b, Type::Fun(_, _, r), alts) if a.is_atom() => {
                self.hit();
                self.st.floated += 1;
                let alts = alts
                    .into_iter()
                    .map(|alt| Alt {
                        con: alt.con,
                        rhs: self.apply(alt.rhs, a.clone()),
                    })
                    .collect();
                Expr::Case(s, b, *r, alts)
            }
            Expr::Panic(m, Type::Fun(_, _, r)) => Expr::Panic(m, *r),
            Expr::Cast(h, t) if matches!(*h, Expr::Let(..) | Expr::LetStrict(..)) => {
                let f = match *h {
                    Expr::Let(bind, body) => Expr::Let(bind, Box::new(cast(*body, t))),
                    Expr::LetStrict(b, r, body) => Expr::LetStrict(b, r, Box::new(cast(*body, t))),
                    _ => unreachable!(),
                };
                self.apply(f, a)
            }
            f => Expr::App(Box::new(f), Box::new(a)),
        }
    }

    /// `(λb. body) a` (both simplified).
    fn beta(&mut self, b: Binder, body: Expr, a: Expr) -> Expr {
        let x = b.id.id;
        let done = |s: &mut Self, e: Expr| {
            s.hit();
            s.st.beta += 1;
            e
        };
        if a.is_atom() {
            self.known_replace(x, &a);
            return done(self, replace_var(body, x, &a));
        }
        if b.ty.is_unboxed() {
            // Unboxed arguments are evaluated before the call.
            return done(self, Expr::LetStrict(b, Box::new(a), Box::new(body)));
        }
        if b.mult == Mult::Many || a.is_value() {
            return done(
                self,
                Expr::Let(Bind::NonRec(b, Box::new(a)), Box::new(body)),
            );
        }
        // A linear (or erased) argument that cannot become a lazy `let`:
        // substitute it at its single occurrence.
        let o = occ_of(&body, x);
        if o.count == 1 && !o.in_lam {
            // Known constructors never hold a non-atomic field.
            let holds_x = |fs: &[Expr]| fs.iter().any(|f| matches!(f, Expr::Var(v) if v.id == x));
            self.known.retain(|_, (_, _, fs)| !holds_x(fs.as_slice()));
            self.unevaluated
                .retain(|_, (_, _, fs)| !holds_x(fs.as_slice()));
            return done(self, replace_var(body, x, &a));
        }
        if o.count == 0 && b.mult == Mult::Zero {
            return done(self, body);
        }
        Expr::App(Box::new(Expr::Lam(b, Box::new(body))), Box::new(a))
    }

    /// `x` is replaced by the atom `a` in an expression already simplified:
    /// the known constructors recorded there name `a` too (BUG-0016).
    fn known_replace(&mut self, x: u32, a: &Expr) {
        let cons = self.known.values_mut().chain(self.unevaluated.values_mut());
        for (_, _, fs) in cons {
            for f in fs.iter_mut() {
                if matches!(f, Expr::Var(v) if v.id == x) {
                    *f = a.clone();
                }
            }
        }
    }

    fn ty_apply(&mut self, f: Expr, t: Type) -> Expr {
        match f {
            Expr::TyLam(v, _, body) => {
                self.hit();
                self.st.beta += 1;
                subst_ty(&body, &v, &t)
            }
            Expr::Let(bind, body) => {
                self.hit();
                self.st.floated += 1;
                Expr::Let(bind, Box::new(self.ty_apply(*body, t)))
            }
            Expr::LetStrict(b, r, body) => {
                self.hit();
                self.st.floated += 1;
                Expr::LetStrict(b, r, Box::new(self.ty_apply(*body, t)))
            }
            f => Expr::TyApp(Box::new(f), t),
        }
    }

    /// Lazy `let b = r in k` with `r` simplified.
    fn let_lazy(&mut self, b: Binder, r: Expr, k: K) -> Expr {
        if let Expr::Let(inner, r2) = r {
            // let b = (let y = e in r2) in k  ⇒  let y = e in let b = r2 in k
            self.hit();
            self.st.floated += 1;
            return Expr::Let(inner, Box::new(self.let_lazy(b, *r2, k)));
        }
        if let Expr::Con(c, ts, args) = &r
            && args.iter().any(|a| !a.is_atom())
            && args.iter().all(|a| a.is_atom() || self.cheap(a))
            && let Some(fts) = self.strict_field_types(c, ts)
        {
            // let b = K e (e total)  ⇒  let! u = e in let b = K u: no thunk
            // for a constructor whose strict fields are cheap to compute.
            // Each `u` is bound by `let!`, so it is evaluated where `b` is
            // bound: `K u` is a value for `remember` (BUG-0340).
            self.hit();
            self.st.floated += 1;
            let Expr::Con(c, ts, args) = r else {
                unreachable!()
            };
            let mut binds = Vec::new();
            let mut atoms = Vec::new();
            for (a, ft) in args.into_iter().zip(fts) {
                if a.is_atom() {
                    atoms.push(a);
                } else {
                    let u = Binder::new(Id::new("u", self.next), Mult::Many, ft);
                    self.next += 1;
                    self.bind(&u);
                    self.evaluated.insert(u.id.id);
                    atoms.push(Expr::Var(u.id.clone()));
                    binds.push((u, a));
                }
            }
            let mut body = self.let_lazy(b, Expr::Con(c, ts, atoms), k);
            for (u, a) in binds.into_iter().rev() {
                body = Expr::LetStrict(u, Box::new(a), Box::new(body));
            }
            return body;
        }
        if let Expr::Con(c, ts, args) = &r
            && c.ends_with("$Dict")
            && b.mult == Mult::Many
            && args.iter().any(|a| !a.is_atom())
            && !args.iter().any(|a| self.uses_linear(a))
            && k_scrutinizes(&k, b.id.id)
            && let Some(fts) = self.field_types(c, ts)
        {
            // let d = K e₁ … in … case d of K f₁ … → …  ⇒
            // let v₁ = e₁; … in let d = K v₁ …: a dictionary built where it
            // is used (an inlined instance with a context) becomes a known
            // constructor, so its methods are selected statically
            // (FEAT-0156). Its fields are lazy: binding them makes the same
            // thunks and closures. Only when the rest takes `d` apart, or
            // the single uses of the `vᵢ` in `K` would move back.
            self.hit();
            self.st.floated += 1;
            let Expr::Con(c, ts, args) = r else {
                unreachable!()
            };
            let mut binds = Vec::new();
            let mut atoms = Vec::new();
            for (a, ft) in args.into_iter().zip(fts) {
                if a.is_atom() {
                    atoms.push(a);
                } else {
                    let v = Binder::new(Id::new("v", self.next), Mult::Many, ft);
                    self.next += 1;
                    self.bind(&v);
                    atoms.push(Expr::Var(v.id.clone()));
                    binds.push((v, a));
                }
            }
            let mut body = self.let_lazy(b, Expr::Con(c, ts, atoms), k);
            for (v, a) in binds.into_iter().rev() {
                body = Expr::Let(Bind::NonRec(v, Box::new(a)), Box::new(body));
            }
            return body;
        }
        self.bind(&b);
        let x = b.id.id;
        if r.is_atom() {
            self.hit();
            self.st.inlined_once += 1;
            self.transfer_occ(x, &r);
            self.sub.insert(x, r);
            return self.run(k);
        }
        let o = self.occ(x);
        // Constructor values stay bound: that costs the same allocation and
        // keeps `case x` (case-of-known-constructor) and atomic fields.
        // A lambda may also move into a lambda: it is a value, so no work is
        // repeated (the continuations of IO's bind, BUG-0011).
        if o.count == 1 && (!o.in_lam || is_lam(&r)) && !matches!(r, Expr::Con(..)) {
            // Moved to its only use, where the thunk would be forced.
            self.hit();
            self.st.inlined_once += 1;
            self.sub.insert(x, r);
            return self.run(k);
        }
        self.remember(x, &r, false);
        let body = self.run(k);
        Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(body))
    }

    /// `let! b = r in k` with `r` simplified.
    fn let_strict(&mut self, b: Binder, r: Expr, k: K) -> Expr {
        match r {
            Expr::Let(inner, r2) => {
                self.hit();
                self.st.floated += 1;
                return Expr::Let(inner, Box::new(self.let_strict(b, *r2, k)));
            }
            Expr::LetStrict(b2, r2, rest) => {
                self.hit();
                self.st.floated += 1;
                return Expr::LetStrict(b2, r2, Box::new(self.let_strict(b, *rest, k)));
            }
            _ => {}
        }
        // A lambda needs no evaluation, so its strict binding is a lazy one
        // and can be inlined at a single use (the steps of a `do` block).
        if is_lam(&r) {
            return self.let_lazy(b, r, k);
        }
        // let! t = e in let! x = (cast t τ) a.. in k  ⇒
        // let! x = (cast e τ) a.. in k  when `t` is used only there
        // (BUG-0034). Calling `t` is the first thing the rest evaluates
        // (the arguments are atoms), so `e` is evaluated at the same point;
        // a function chosen by a `case` (the action of `if c then print x
        // else pure ()` as a step of a `do` block) is then applied in the
        // branches instead of being built as a closure and called.
        let o = self.occ(b.id.id);
        if o.count == 1
            && !o.in_lam
            && b.mult != Mult::One
            && !self.uses_linear(&r)
            && matches!(&k, K::Expr(e) if calls_first(e, b.id.id))
        {
            self.hit();
            self.st.inlined_once += 1;
            self.bind(&b);
            self.sub.insert(b.id.id, r);
            return self.run(k);
        }
        // Neither does a cast of a known constructor to its own type.
        if let Expr::Cast(y, t) = &r
            && self.cast_known(y, t).is_some()
        {
            return self.let_lazy(b, r, k);
        }
        // The same for a constructor not evaluated yet (packed into `Any`,
        // BUG-0340) once its computed fields are bound by `let!`
        // ([`Self::force_fields`]): it is known in the rest.
        if let Expr::Cast(y, t) = &r
            && let Expr::Var(v) = &**y
            && self.cast_in(&self.unevaluated, y, t).is_some()
        {
            let w = v.id;
            if let Some((binds, con)) = self.force_fields(w) {
                self.hit();
                self.known.insert(w, con);
                let body = self.let_lazy(b, r, k);
                self.known.remove(&w);
                return strict_binds(binds, body);
            }
        }
        // The same under a cast to `Any` (a constructor packed into an
        // existential field, spec-v0.0.7.md §2.7): it stays known.
        if let Expr::Cast(inner, Type::Any) = &r
            && let Expr::Con(c, ts, args) = &**inner
            && args.iter().any(|a| !a.is_atom())
            && args
                .iter()
                .all(|a| a.is_atom() || self.con_value(a) || is_lam(a))
            && !args.iter().any(|a| self.uses_linear(a))
            && let Some(fts) = self.field_types(c, ts)
        {
            self.hit();
            self.st.floated += 1;
            let Expr::Cast(inner, t) = r else {
                unreachable!()
            };
            let Expr::Con(c, ts, args) = *inner else {
                unreachable!()
            };
            let mut binds = Vec::new();
            let mut atoms = Vec::new();
            for (a, ft) in args.into_iter().zip(fts) {
                if a.is_atom() {
                    atoms.push(a);
                } else {
                    let u = Binder::new(Id::new("v", self.next), Mult::Many, ft);
                    self.next += 1;
                    self.bind(&u);
                    atoms.push(Expr::Var(u.id.clone()));
                    binds.push((u, a));
                }
            }
            let packed = Expr::Cast(Box::new(Expr::Con(c, ts, atoms)), t);
            let mut body = self.let_strict(b, packed, k);
            for (u, a) in binds.into_iter().rev() {
                body = Expr::Let(Bind::NonRec(u, Box::new(a)), Box::new(body));
            }
            return body;
        }
        if let Expr::Con(c, ts, args) = &r
            && args.iter().any(|a| !a.is_atom())
            && args
                .iter()
                .all(|a| a.is_atom() || self.con_value(a) || is_lam(a))
            && !args.iter().any(|a| self.uses_linear(a))
            && let Some(fts) = self.field_types(c, ts)
        {
            // let! b = K (K' x) (λy. e)  ⇒
            // let u = K' x; v = λy. e in let! b = K u v: the constructor
            // arguments are values (built eagerly, no thunk), and `b`
            // becomes a known constructor (a dictionary built at its use).
            self.hit();
            self.st.floated += 1;
            let Expr::Con(c, ts, args) = r else {
                unreachable!()
            };
            let mut binds = Vec::new();
            let mut atoms = Vec::new();
            for (a, ft) in args.into_iter().zip(fts) {
                if a.is_atom() {
                    atoms.push(a);
                } else {
                    let u = Binder::new(Id::new("v", self.next), Mult::Many, ft);
                    self.next += 1;
                    self.bind(&u);
                    atoms.push(Expr::Var(u.id.clone()));
                    binds.push((u, a));
                }
            }
            let mut body = self.let_strict(b, Expr::Con(c, ts, atoms), k);
            for (u, a) in binds.into_iter().rev() {
                body = Expr::Let(Bind::NonRec(u, Box::new(a)), Box::new(body));
            }
            return body;
        }
        if let Expr::Con(c, ts, args) = &r
            && args.iter().any(|a| !a.is_atom())
            && let Some(fts) = self.strict_field_types(c, ts)
        {
            // let! b = K e  ⇒  let! u = e in let! b = K u  (strict fields
            // are evaluated before construction anyway), so that `b` is a
            // known constructor.
            self.hit();
            self.st.floated += 1;
            let Expr::Con(c, ts, args) = r else {
                unreachable!()
            };
            let mut binds = Vec::new();
            let mut atoms = Vec::new();
            for (a, ft) in args.into_iter().zip(fts) {
                if a.is_atom() {
                    atoms.push(a);
                } else {
                    let u = Binder::new(Id::new("u", self.next), Mult::Many, ft);
                    self.next += 1;
                    self.bind(&u);
                    atoms.push(Expr::Var(u.id.clone()));
                    binds.push((u, a));
                }
            }
            let mut body = self.let_strict(b, Expr::Con(c, ts, atoms), k);
            for (u, a) in binds.into_iter().rev() {
                body = Expr::LetStrict(u, Box::new(a), Box::new(body));
            }
            return body;
        }
        // let! b = (case s of .. -> I# a | .. -> y) in k  ⇒
        // let! u = (case s of .. -> a | .. -> case y of I# v -> v) in
        // let b = I# u in k  for a box type: the branches no longer box
        // their results, and a `case b` in `k` meets the constructor
        // (Core has no join points to carry the unboxed value, FEAT-0080).
        if b.mult == Mult::Many
            && matches!(r, Expr::Case(..))
            && let Some((kc, ft)) = crate::ww::box_of(self.p, &b.ty)
            && box_tails(&r, &kc) == Some(true)
        {
            self.hit();
            self.st.floated += 1;
            let r2 = self.unbox_tails(r, &kc, &ft, &b.ty);
            let u = Binder::new(Id::new("u", self.next), Mult::Many, ft);
            self.next += 1;
            self.bind(&u);
            let con = Expr::Con(kc, Vec::new(), vec![Expr::Var(u.id.clone())]);
            let rest = self.let_lazy(b, con, k);
            return Expr::LetStrict(u, Box::new(r2), Box::new(rest));
        }
        self.bind(&b);
        let x = b.id.id;
        let evaluated_var = matches!(&r, Expr::Var(v)
            if self.known.contains_key(&v.id) || self.evaluated.contains(&v.id));
        if matches!(r, Expr::Lit(_))
            || self.is_unboxed_var(&r)
            || evaluated_var
            || self.known_global(&r).is_some()
        {
            // Already evaluated: plain substitution.
            self.hit();
            self.st.inlined_once += 1;
            self.transfer_occ(x, &r);
            self.sub.insert(x, r);
            return self.run(k);
        }
        // let! b = w  with `w` bound lazily to a constructor not evaluated
        // yet (BUG-0340): its computed fields are bound by `let!`
        // ([`Self::force_fields`]), then `b` is `w`, known as that
        // constructor in the rest (where the `u`s are in scope).
        if let Expr::Var(v) = &r
            && self.unevaluated.contains_key(&v.id)
        {
            let w = v.id;
            if let Some((binds, con)) = self.force_fields(w) {
                self.hit();
                self.st.inlined_once += 1;
                self.transfer_occ(x, &r);
                self.sub.insert(x, r);
                self.known.insert(w, con);
                let body = self.run(k);
                self.known.remove(&w);
                return strict_binds(binds, body);
            }
        }
        self.remember(x, &r, true);
        self.evaluated.insert(x);
        let body = self.run(k);
        // let! b = f a in b  ⇒  f a: a call returns its value in WHNF
        // (06-ir.md §3), so the binding only takes the call out of the tail
        // position, and a self-call out of reach of CPR. The check of a
        // refined result leaves this form (`primRefine` around the
        // self-call of a CirkaLang function with `ensures`, FEAT-0254).
        if matches!(&body, Expr::Var(v) if v.id == x)
            && matches!(r, Expr::App(..) | Expr::Prim(..) | Expr::Extern(..))
        {
            self.hit();
            self.st.dead += 1;
            return r;
        }
        if self.occ(x).count == 0 && b.mult != Mult::One && self.total(&r) && !self.uses_linear(&r)
        {
            self.hit();
            self.st.dead += 1;
            return body;
        }
        // let! b = (case s of p -> e) in case b of ...  ⇒
        // case s of p -> let! b = e in case b of ...  (one alternative:
        // nothing is duplicated; the next iteration may find `e` to be a
        // known constructor). Both sides are simplified output here.
        // let! b = (case s of p -> e) in let! y = (case b of ...) in k  ⇒
        // let! y = (let! b = (case s of p -> e) in case b of ...) in k
        // when `k` does not use `b`: the rule below then applies inside
        // (FEAT-0064: the pair returned by an inlined `read`).
        if let (Expr::Case(_, _, _, alts), Expr::LetStrict(_, r2, k2)) = (&r, &body)
            && alts.len() == 1
            && matches!(&**r2, Expr::Case(sc, _, _, _) if matches!(&**sc, Expr::Var(v) if v.id == x))
            && !occurs(k2, x)
        {
            self.hit();
            self.st.floated += 1;
            let Expr::LetStrict(y, r2, k2) = body else {
                unreachable!()
            };
            let inner = Expr::LetStrict(b, Box::new(r), r2);
            return Expr::LetStrict(y, Box::new(inner), k2);
        }
        if let (Expr::Case(_, _, _, alts), Expr::Case(sc, _, res, _)) = (&r, &body)
            && alts.len() == 1
            && matches!(&**sc, Expr::Var(v) if v.id == x)
        {
            self.hit();
            self.st.floated += 1;
            let res = res.clone();
            let Expr::Case(s, cb, _, alts) = r else {
                unreachable!()
            };
            let alt = alts.into_iter().next().unwrap();
            let rhs = Expr::LetStrict(b, Box::new(alt.rhs), Box::new(body));
            return Expr::Case(s, cb, res, vec![Alt { con: alt.con, rhs }]);
        }
        // let! b = (case s of p -> e) in k  ⇒  case s of p -> let! b = e in k
        // for any `k` of a known type when `s` is a variable (FEAT-0066):
        // the same evaluation order (nothing is duplicated, and no use
        // moves), `e` may be a constructor that the next iteration makes
        // known (an element read and boxed by `(!)`), and no join point
        // separates the fields' last use from `k` (reuse).
        if let Expr::Case(s, _, _, alts) = &r
            && alts.len() == 1
            && (matches!(&**s, Expr::Var(_)) || single_con_tail(&alts[0].rhs))
            && b.mult == Mult::Many
            && let Some(res) = crate::strict::type_of(self.p, &HashMap::new(), &body)
        {
            self.hit();
            self.st.floated += 1;
            let Expr::Case(s, cb, _, alts) = r else {
                unreachable!()
            };
            let alt = alts.into_iter().next().unwrap();
            let rhs = Expr::LetStrict(b, Box::new(alt.rhs), Box::new(body));
            return Expr::Case(s, cb, res, vec![Alt { con: alt.con, rhs }]);
        }
        // let! b = (case s of p -> e) in case b of alts  ⇒
        // case (case s of p -> e) of alts  when `b` has no other use and
        // the next iteration can push `alts` into the inner case: the same
        // evaluation order, and `if` on a comparison needs no `Bool`
        // (FEAT-0074).
        if let (Expr::Case(_, _, _, inner), Expr::Case(sc, cb, _, alts)) = (&r, &body)
            && matches!(&**sc, Expr::Var(v) if v.id == x)
            && !alts.iter().any(|a| occurs(&a.rhs, x))
            && self.case_of_case_ok(cb, alts, inner)
        {
            self.hit();
            self.st.floated += 1;
            let Expr::Case(_, cb, res, alts) = body else {
                unreachable!()
            };
            return Expr::Case(Box::new(r), cb, res, alts);
        }
        // let! b = (case ..) in let! y = p in .. case b of alts  ⇒
        // let! y = p in .. let! b = (case ..) in case b of alts  when each
        // `p` is a total primitive operation on atoms without `b`, so that
        // the rule above applies (FEAT-0082: the index of a loop's next
        // iteration is computed between the step that builds the
        // accumulator and the wrapper that takes it apart). Computing `p`
        // first is not observable: it cannot fail and has no effect.
        if let Expr::Case(_, _, _, inner) = &r
            && let Some(n) = self.cheap_lets_before_case(&body, x, inner)
        {
            self.hit();
            self.st.floated += 1;
            let mut lets = Vec::with_capacity(n);
            let mut rest = body;
            for _ in 0..n {
                let Expr::LetStrict(y, p, k) = rest else {
                    unreachable!()
                };
                lets.push((y, p));
                rest = *k;
            }
            let mut out = Expr::LetStrict(b, Box::new(r), Box::new(rest));
            for (y, p) in lets.into_iter().rev() {
                out = Expr::LetStrict(y, p, Box::new(out));
            }
            return out;
        }
        Expr::LetStrict(b, Box::new(r), Box::new(body))
    }

    /// The number of strict bindings `let! y = p` that `body` starts with
    /// before a `case x` whose alternatives case-of-case can push into
    /// `inner` (see `let_strict`), each `p` a total primitive operation on
    /// atoms that does not use `x`; `None` when there is none or they do
    /// not end in such a `case`.
    fn cheap_lets_before_case(&self, body: &Expr, x: u32, inner: &[Alt]) -> Option<usize> {
        let mut n = 0;
        let mut e = body;
        while let Expr::LetStrict(y, p, k) = e {
            let prim = matches!(&**p, Expr::Prim(_, _, a) if a.iter().all(Expr::is_atom));
            if !prim || y.mult != Mult::Many || !self.total(p) || occurs(p, x) {
                return None;
            }
            n += 1;
            e = k;
        }
        let Expr::Case(sc, cb, _, alts) = e else {
            return None;
        };
        (n > 0
            && matches!(&**sc, Expr::Var(v) if v.id == x)
            && !alts.iter().any(|a| occurs(&a.rhs, x))
            && self.case_of_case_ok(cb, alts, inner))
        .then_some(n)
    }

    /// `e` with each return `K a` of box constructor `kc` replaced by `a`
    /// and each returned variable unboxed (see `let_strict`).
    fn unbox_tails(&mut self, e: Expr, kc: &str, ft: &Type, bty: &Type) -> Expr {
        match e {
            Expr::Con(_, _, mut args) => args.pop().unwrap(),
            Expr::Panic(m, _) => Expr::Panic(m, ft.clone()),
            Expr::Let(bd, body) => Expr::Let(bd, Box::new(self.unbox_tails(*body, kc, ft, bty))),
            Expr::LetStrict(x, r, body) => {
                Expr::LetStrict(x, r, Box::new(self.unbox_tails(*body, kc, ft, bty)))
            }
            Expr::Case(s, cb, _, alts) => Expr::Case(
                s,
                cb,
                ft.clone(),
                alts.into_iter()
                    .map(|a| Alt {
                        con: a.con,
                        rhs: self.unbox_tails(a.rhs, kc, ft, bty),
                    })
                    .collect(),
            ),
            e => {
                let sb = Binder::new(Id::new("s", self.next), Mult::Many, bty.clone());
                let v = Binder::new(Id::new("v", self.next + 1), Mult::Many, ft.clone());
                self.next += 2;
                let rhs = Expr::Var(v.id.clone());
                Expr::Case(
                    Box::new(e),
                    sb,
                    ft.clone(),
                    vec![Alt {
                        con: AltCon::Con(kc.to_string(), vec![v]),
                        rhs,
                    }],
                )
            }
        }
    }

    /// Whether `case (case .. of alts2) as b of alts` may become a case in
    /// each alternative of the inner one: no linear binders, and either a
    /// single inner alternative or inner results whose shape is known
    /// (constructors, possibly under lets, literals or panics: the copies
    /// of `alts` reduce), unless `alts` is small.
    fn case_of_case_ok(&self, b: &Binder, alts: &[Alt], alts2: &[Alt]) -> bool {
        self.charge.set(0);
        let linear = |a: &Alt| match &a.con {
            AltCon::Con(_, fs) => fs.iter().any(|f| f.mult != Mult::Many),
            _ => false,
        };
        if b.mult != Mult::Many || alts2.iter().any(linear) {
            return false;
        }
        // A constructor under lets (`let t = K .. in K2 t`, FEAT-0090): the
        // case of it floats the lets out and meets the constructor.
        let known = alts2
            .iter()
            .all(|a| matches!(a.rhs, Expr::Lit(_) | Expr::Panic(..)) || single_con_tail(&a.rhs));
        // Linear fields of the outer alternatives: only when every copy is
        // reduced right away by case-of-known-constructor (a linear `Unique`
        // buffer threaded through a record, FEAT-0079).
        if alts.iter().any(linear) && !known {
            return false;
        }
        if alts2.len() == 1 {
            return true;
        }
        // A pending single-use substitution would be consumed by the first
        // copy of `alts`; keep those cases as they are.
        let pending = alts.iter().any(|a| {
            free_vars(&a.rhs)
                .iter()
                .any(|x| self.sub.get(x).is_some_and(|r| !r.is_atom()))
        });
        if pending {
            return false;
        }
        let small = alts.iter().map(|a| size(&a.rhs)).sum::<usize>() <= INLINE_SIZE;
        // An unboxed tuple taken apart: the inner returns jump to a join
        // point with its fields (FEAT-1009), so a copy of `alts` in each of
        // them saves no allocation.
        let tuple = matches!(alts, [Alt { con: AltCon::Con(c, _), .. }] if crate::cpr::is_utup(c));
        // Each copy reduces, but an outer alternative that several inner
        // returns select is copied for each: the rest of a `do` block after
        // an `either` whose branches both end in the box of an IO result
        // (BUG-0048). Unbounded, nested binds copy the rest exponentially;
        // a product join passes an evaluated field instead (`join.rs`).
        let known = known && {
            let c = known_copies(alts, alts2);
            c <= KNOWN_COPIES && self.copies + c <= CASE_COPY_BUDGET
        };
        // Whichever test accepts, the copies are charged to the binding
        // (`case_allow`): each test measures the alternatives before they
        // are simplified, and the copies of a chain of tests that each
        // select the rest twice (the length and the bytes of a string
        // literal, the two comparisons of `&&`) are copied again inside,
        // 2^n copies of small rests (BUG-0281).
        if !((known && !tuple) || small || (!tuple && self.few_copies(alts, alts2))) {
            return false;
        }
        let room = self.room();
        let c = self.case_copies(alts, alts2, room);
        self.charge.set(c);
        c <= room
    }

    /// What the copies of case-of-case may still add to this binding: what
    /// is left of `case_allow`, but never less than what is left of
    /// [`CASE_COPY_BUDGET`] after the copies the binding made itself. A
    /// lifted loop that inherits all its owner's copies (as many as its
    /// size: no allowance left) can still make small copies later passes
    /// open up in it; the floor adds at most the budget to a binding.
    fn room(&self) -> usize {
        let left = self.case_allow.saturating_sub(self.case_spent);
        left.max(CASE_COPY_BUDGET.saturating_sub(self.case_own))
    }

    /// The size the copies of the outer alternatives `alts` add beyond one
    /// each when case-of-case pushes them into the inner alternatives
    /// `alts2`: an alternative selected by `n` returns is copied `n - 1`
    /// times more, and a return whose shape is not known (a call, a
    /// variable, a nested case: its own case-of-case charges what it
    /// copies again) selects every alternative. Each copy is measured with
    /// the functions it will inline ([`Self::copy_size`]). Above `limit`,
    /// the result is only known to be above it.
    fn case_copies(&self, alts: &[Alt], alts2: &[Alt], limit: usize) -> usize {
        let mut copies = vec![0usize; alts.len()];
        for a in alts2 {
            match selected(alts, &a.rhs) {
                Some(Some(i)) => copies[i] += 1,
                Some(None) => {}
                None => copies.iter_mut().for_each(|n| *n += 1),
            }
        }
        alts.iter()
            .zip(copies)
            .filter(|(_, n)| *n > 1)
            .map(|(a, n)| (n - 1).saturating_mul(self.copy_size(&a.rhs, limit / (n - 1))))
            .fold(0, usize::saturating_add)
    }

    /// The size of a copy of `e`: its nodes and, at every depth, the bodies
    /// of the functions in it that this round inlines, since a call copied
    /// before it is simplified is inlined in every copy (`ToMir.moreAliases`,
    /// called once, at the end of a chain of tests, BUG-0281). Counting
    /// stops as soon as it passes `limit` (so it ends, also through a
    /// cycle of bodies, after at most `limit + 1` nodes); a limit of 0
    /// gives 1.
    fn copy_size(&self, e: &Expr, limit: usize) -> usize {
        let mut n = 0;
        self.count_copy(e, limit, &mut n);
        n
    }

    /// Adds the nodes of `e` and of the bodies it inlines to `n` while
    /// `n` is at most `limit` (see `copy_size`). A call reached at
    /// `n == limit` is followed: its body makes the count pass the limit.
    fn count_copy(&self, e: &Expr, limit: usize, n: &mut usize) {
        if *n > limit {
            return;
        }
        *n += 1;
        match e {
            Expr::Global(g) => {
                if let Some(body) = self.inl.get(g) {
                    self.count_copy(body, limit, n);
                }
            }
            Expr::Var(_) | Expr::Lit(_) | Expr::Panic(..) => {}
            Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
                for x in a {
                    self.count_copy(x, limit, n);
                }
            }
            Expr::App(g, a) => {
                self.count_copy(g, limit, n);
                self.count_copy(a, limit, n);
            }
            Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) | Expr::Lam(_, x) => {
                self.count_copy(x, limit, n)
            }
            Expr::Let(Bind::NonRec(_, r), b) | Expr::LetStrict(_, r, b) => {
                self.count_copy(r, limit, n);
                self.count_copy(b, limit, n);
            }
            Expr::Let(Bind::Rec(bs), b) => {
                for (_, r) in bs {
                    self.count_copy(r, limit, n);
                }
                self.count_copy(b, limit, n);
            }
            Expr::Case(s, _, _, alts) => {
                self.count_copy(s, limit, n);
                for a in alts {
                    self.count_copy(&a.rhs, limit, n);
                }
            }
        }
    }

    /// Whether every return of the inner alternatives `alts2` is known,
    /// also under nested cases (`a && b` inlined: `case a of True -> case
    /// b' of {1 -> True; _ -> False}; False -> False`), and the outer
    /// alternatives `alts` that more than one return selects are small:
    /// case-of-case then leaves one alternative per return, so only those
    /// are copied (FEAT-1029). The condition of an `if` on `&&`, `||` or
    /// an inlined test returning `Bool` becomes branches, without the
    /// static `Bool` object read back to branch again.
    fn few_copies(&self, alts: &[Alt], alts2: &[Alt]) -> bool {
        let mut tails = Vec::new();
        if !alts2.iter().all(|a| known_tails(&a.rhs, &mut tails)) {
            return false;
        }
        let mut copies = vec![0usize; alts.len()];
        for c in &tails {
            let pick = alts
                .iter()
                .position(|a| matches!(&a.con, AltCon::Con(k, _) if k == c))
                .or_else(|| alts.iter().position(|a| a.con == AltCon::Default));
            match pick {
                Some(i) => copies[i] += 1,
                // An incomplete match keeps the whole case.
                None => return false,
            }
        }
        alts.iter()
            .zip(copies)
            .map(|(a, n)| n.saturating_sub(1) * size(&a.rhs))
            .sum::<usize>()
            <= INLINE_SIZE
    }

    /// `cast(e, t)`, without the cast of a constructor or a variable to
    /// its own type (what is left of the cast of a λ that an application
    /// went through, e.g. the result of `IO1`'s bind, FEAT-0090).
    fn cast_to(&mut self, e: Expr, t: Type) -> Expr {
        match cast(e, t) {
            Expr::Cast(x, t) => {
                if let Expr::Var(v) = &*x
                    && self.tys.get(&v.id).is_some_and(|vt| vt.alpha_eq(&t))
                {
                    self.hit();
                    return *x;
                }
                if let Expr::Con(k, ts, _) = &*x
                    && self
                        .p
                        .ctor(k)
                        .is_some_and(|(d, _)| Type::Con(d.name.clone(), ts.clone()).alpha_eq(&t))
                {
                    self.hit();
                    return *x;
                }
                Expr::Cast(x, t)
            }
            e => e,
        }
    }

    /// The type built by newtype constructor `c`, when it can be a cast
    /// (the field has the kind of the newtype and is not unboxed).
    fn newtype_cast_type(&self, c: &str, ts: &[Type]) -> Option<Type> {
        let (d, i) = self.p.ctor(c)?;
        (d.newtype && !d.linear && !d.ctors[i].fields[0].is_unboxed())
            .then(|| Type::Con(d.name.clone(), ts.to_vec()))
    }

    /// The field type of newtype `t` when `alts` is its one constructor
    /// alternative.
    fn newtype_field(&self, t: &Type, alts: &[Alt]) -> Option<Type> {
        let [
            Alt {
                con: AltCon::Con(k, fs),
                ..
            },
        ] = alts
        else {
            return None;
        };
        let Type::Con(n, ts) = t else { return None };
        let (d, i) = self.p.ctor(k)?;
        if !d.newtype || d.name != *n || fs.len() != 1 || ts.len() != d.params.len() {
            return None;
        }
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|(v, _)| v.clone())
            .zip(ts.iter().cloned())
            .collect();
        Some(d.ctors[i].fields[0].subst_all(&s))
    }

    /// The known constructor of `x` when `cast x t` keeps its type: `t` is
    /// its data type at the same type arguments.
    fn cast_known(&self, x: &Expr, t: &Type) -> Option<(String, Vec<Type>, Vec<Expr>)> {
        self.cast_in(&self.known, x, t)
    }

    /// The constructor `table` records for `x` when `cast x t` keeps its
    /// type ([`Self::cast_known`] for `known`, BUG-0340 for `unevaluated`).
    fn cast_in(
        &self,
        table: &HashMap<u32, (String, Vec<Type>, Vec<Expr>)>,
        x: &Expr,
        t: &Type,
    ) -> Option<(String, Vec<Type>, Vec<Expr>)> {
        let Expr::Var(v) = x else { return None };
        let con = table.get(&v.id)?;
        let (d, _) = self.p.ctor(&con.0)?;
        match t {
            Type::Con(n, ts)
                if *n == d.name
                    && ts.len() == con.1.len()
                    && ts.iter().zip(&con.1).all(|(a, b)| a.alpha_eq(b)) =>
            {
                Some(con.clone())
            }
            _ => None,
        }
    }

    /// Field types of constructor `c` at type arguments `ts` when all its
    /// fields are strict and not linear.
    fn strict_field_types(&self, c: &str, ts: &[Type]) -> Option<Vec<Type>> {
        let (d, i) = self.p.ctor(c)?;
        if !d.ctors[i].strict.iter().all(|s| *s) {
            return None;
        }
        self.field_types(c, ts)
    }

    /// The field types of constructor `c` at type arguments `ts`.
    fn field_types(&self, c: &str, ts: &[Type]) -> Option<Vec<Type>> {
        let (d, i) = self.p.ctor(c)?;
        let k = &d.ctors[i];
        if d.linear || d.params.len() != ts.len() {
            return None;
        }
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|p| p.0.clone())
            .zip(ts.iter().cloned())
            .collect();
        Some(k.fields.iter().map(|f| f.subst_all(&s)).collect())
    }

    /// A constructor of atoms that is a value (BUG-0339) if its variables
    /// are evaluated: building it then evaluates nothing, so it may be
    /// bound lazily in front of the strict binding that holds it. One that
    /// holds a CAF in a strict field is not: bound lazily, it would not be
    /// evaluated when the strict binding is dropped unused.
    ///
    /// The variables count as evaluated (`any_var`), though one may be a
    /// thunk in aCHC (BUG-0340), because the floats that use this keep
    /// the strict binding `let! b = K u` and record nothing of `u`:
    /// - `u` is not known: on the next round `let_lazy` judges
    ///   `let u = K' x` with the variables it knows ([`Self::remember`]).
    /// - If `K`'s field is lazy, `K' x` was built lazily before as well;
    ///   if it is strict, `let! b = K u` evaluates `u`, and `x` with it.
    /// - Unused, `let! b = K u` is not dropped: [`Self::total`] does not
    ///   take an unevaluated `u` in a strict field for total.
    fn con_value(&self, a: &Expr) -> bool {
        matches!(a, Expr::Con(..)) && a.is_value() && self.values.value(a, &crate::value::any_var)
    }

    /// Evaluating `e` terminates without effects (so an unused `let!` of it
    /// can be removed). A field that building a constructor leaves
    /// suspended may hold any expression ([`Self::suspended_fields`],
    /// BUG-0348): building the constructor evaluates nothing of it.
    fn total(&self, e: &Expr) -> bool {
        self.total_in(e, true)
    }

    /// [`Self::total`] without suspended fields: evaluating `e` builds no
    /// thunk either, so it is cheap enough to do where nothing demanded it
    /// (`let_lazy`, which builds the strict fields of a constructor right
    /// away instead of one thunk for the whole).
    fn cheap(&self, e: &Expr) -> bool {
        self.total_in(e, false)
    }

    /// [`Self::total`] (`suspend`) or [`Self::cheap`].
    fn total_in(&self, e: &Expr, suspend: bool) -> bool {
        match e {
            Expr::Lit(_) | Expr::Lam(..) => true,
            Expr::TyLam(_, _, x) | Expr::Cast(x, _) => self.total_in(x, suspend),
            // A variable already in WHNF (`let!`, a lambda) needs no work.
            Expr::Var(v) => self.is_unboxed_var(e) || self.evaluated.contains(&v.id),
            Expr::Prim(op, _, a) => !op.effectful() && a.iter().all(|x| self.total_in(x, suspend)),
            Expr::Con(c, ts, a) => {
                let strict = self
                    .p
                    .ctor(c)
                    .map(|(d, i)| d.ctors[i].strict.clone())
                    .unwrap_or_default();
                let suspended = if suspend && a.iter().any(|x| !x.is_atom()) {
                    self.suspended_fields(c, ts)
                } else {
                    Vec::new()
                };
                a.iter().enumerate().all(|(i, x)| {
                    self.total_in(x, suspend)
                        || (!strict.get(i).copied().unwrap_or(true) && x.is_atom())
                        || suspended.get(i).copied().unwrap_or(false)
                })
            }
            _ => false,
        }
    }

    /// Which fields of constructor `c` at type arguments `ts` building it
    /// leaves suspended (BUG-0348, 06-ir.md §1.3): a lazy field of a
    /// pointer type. Core → MIR builds what such a field gets as a thunk
    /// when it is not a value (`lazy`), and a value evaluates nothing, so
    /// building the constructor computes nothing of the field. Not the
    /// field of a newtype (the newtype is its field, evaluated with it),
    /// nor of an unboxed tuple (the results of a worker), nor one of an
    /// unboxed type (always computed, BUG-0046), nor any of a linear data
    /// type (`field_types` gives nothing). Empty when nothing is known of
    /// `c`. A suspended field that uses a linear variable is still kept by
    /// the caller's `uses_linear`.
    fn suspended_fields(&self, c: &str, ts: &[Type]) -> Vec<bool> {
        let Some((d, i)) = self.p.ctor(c) else {
            return Vec::new();
        };
        if d.newtype || crate::cpr::is_utup(c) {
            return Vec::new();
        }
        let Some(fts) = self.field_types(c, ts) else {
            return Vec::new();
        };
        let k = &d.ctors[i];
        fts.iter()
            .enumerate()
            .map(|(j, t)| !k.computes(j) && crate::value::boxed(self.p, t))
            .collect()
    }

    fn case(&mut self, s: Expr, b: Binder, res: Type, alts: Vec<Alt>) -> Expr {
        match s {
            Expr::Let(inner, s2) => {
                self.hit();
                self.st.floated += 1;
                Expr::Let(inner, Box::new(self.case(*s2, b, res, alts)))
            }
            Expr::LetStrict(b2, r2, s2) => {
                self.hit();
                self.st.floated += 1;
                Expr::LetStrict(b2, r2, Box::new(self.case(*s2, b, res, alts)))
            }
            Expr::Case(s2, b2, _, alts2) if self.case_of_case_ok(&b, &alts, &alts2) => {
                // case (case s2 of p -> e) of alts  ⇒  case s2 of p -> case e of alts
                self.hit();
                self.st.known_case += 1;
                self.copies += known_copies(&alts, &alts2);
                // Measured by the guard just now.
                self.case_spent += self.charge.get();
                self.case_own += self.charge.get();
                let n = alts2.len();
                let outer = Expr::Case(Box::new(Expr::Lit(Lit::Unit)), b, res.clone(), alts);
                let alts2 = alts2
                    .into_iter()
                    .map(|a| {
                        let Expr::Case(_, b, r, alts) = (if n > 1 {
                            freshen(&outer, &mut self.next)
                        } else {
                            outer.clone()
                        }) else {
                            unreachable!()
                        };
                        let rhs = self.case(a.rhs, b, r, alts);
                        Alt { con: a.con, rhs }
                    })
                    .collect();
                Expr::Case(s2, b2, res, alts2)
            }
            // case (case s2 of .. -> I# a | .. -> y) as b of alts  ⇒
            // let! u = (case s2 of .. -> a | .. -> case y of I# v -> v) in
            // case I# u as b of alts  for a box type, when the alternatives
            // are too large to copy into each return: the strict binding of
            // such a case (`let_strict`, FEAT-0079) in the form an inlined
            // function returning a box leaves (`mod`, whose returns are a
            // new box and its argument unchanged, BUG-0063). The returns no
            // longer box their results, and the copy of nothing reduces.
            sc @ Expr::Case(..)
                if b.mult == Mult::Many
                    && crate::ww::box_of(self.p, &b.ty)
                        .is_some_and(|(kc, _)| box_tails(&sc, &kc) == Some(true)) =>
            {
                let (kc, ft) = crate::ww::box_of(self.p, &b.ty).unwrap();
                self.hit();
                self.st.floated += 1;
                let r = self.unbox_tails(sc, &kc, &ft, &b.ty);
                let u = Binder::new(Id::new("u", self.next), Mult::Many, ft);
                self.next += 1;
                self.bind(&u);
                let con = Expr::Con(kc, Vec::new(), vec![Expr::Var(u.id.clone())]);
                let rest = self.known_con(con, b, res, alts);
                Expr::LetStrict(u, Box::new(r), Box::new(rest))
            }
            Expr::Lit(Lit::Int(n)) => {
                let pick = alts
                    .iter()
                    .position(|a| a.con == AltCon::Int(n))
                    .or_else(|| alts.iter().position(|a| a.con == AltCon::Default));
                if let Some(i) = pick {
                    self.hit();
                    self.st.known_case += 1;
                    self.bind(&b);
                    self.sub.insert(b.id.id, Expr::Lit(Lit::Int(n)));
                    let rhs = alts.into_iter().nth(i).unwrap().rhs;
                    return self.expr(rhs);
                }
                self.case_default(Expr::Lit(Lit::Int(n)), b, res, alts)
            }
            Expr::Con(..) => self.known_con(s, b, res, alts),
            // `case (panic m T) of …`: the scrutinee fails before a branch
            // is chosen, so the alternatives are dead. Case-of-case leaves
            // this in every failing branch of an inlined function (the
            // division by zero of `div`), a copy of the whole `case` that
            // would count against the inlining of the function.
            Expr::Panic(m, _) => {
                self.hit();
                self.st.known_case += 1;
                Expr::Panic(m, res)
            }
            // `case (cast x N) of K g -> e` for a newtype `N` (represented
            // as its field): `e[g := cast x F]`.
            Expr::Cast(x, t)
                if self.newtype_field(&t, &alts).is_some()
                    && (x.is_atom() || self.occ(b.id.id).count == 0) =>
            {
                let ft = self.newtype_field(&t, &alts).unwrap();
                self.hit();
                self.st.known_case += 1;
                let alt = alts.into_iter().next().unwrap();
                let AltCon::Con(_, fs) = alt.con else {
                    unreachable!()
                };
                self.bind(&b);
                if x.is_atom() {
                    let xb = Expr::Cast(x.clone(), t);
                    self.transfer_occ(b.id.id, &xb);
                    self.sub.insert(b.id.id, xb);
                }
                let g = fs.into_iter().next().unwrap();
                self.let_lazy(g, cast(*x, ft), K::Expr(alt.rhs))
            }
            // `case (cast x T) of …` with `x` a known constructor of `T` at
            // the same type arguments (a cast that changed nothing).
            Expr::Cast(x, t) if self.cast_known(&x, &t).is_some() => {
                let con = self.cast_known(&x, &t).unwrap();
                let Expr::Var(v) = &*x else { unreachable!() };
                let lin = self.env.get(&v.id).is_none_or(|(m, _)| *m != Mult::Many);
                self.known_scrut(Expr::Cast(x, t), lin, con, b, res, alts)
            }
            // The same with `x` a constructor of `T` not evaluated yet
            // (packed into `Any`, BUG-0340): opened as the variable below.
            Expr::Cast(x, t)
                if self
                    .cast_in(&self.unevaluated, &x, &t)
                    .is_some_and(|con| has_alt(&con.0, &alts)) =>
            {
                let Expr::Var(v) = &*x else { unreachable!() };
                let w = v.id;
                self.open_unevaluated(w, Expr::Cast(x, t), b, res, alts)
            }
            Expr::Var(x) if self.known.contains_key(&x.id) => {
                let con = self.known[&x.id].clone();
                let lin = self.env.get(&x.id).is_none_or(|(m, _)| *m != Mult::Many);
                self.known_scrut(Expr::Var(x), lin, con, b, res, alts)
            }
            // `case x of …` with `x` bound lazily to a constructor that is
            // not evaluated yet (BUG-0340): its computed fields are bound by
            // `let!`, then it is taken apart.
            Expr::Var(x)
                if self
                    .unevaluated
                    .get(&x.id)
                    .is_some_and(|con| has_alt(&con.0, &alts)) =>
            {
                let w = x.id;
                self.open_unevaluated(w, Expr::Var(x), b, res, alts)
            }
            // `case x as b of _ -> e` with `x` already evaluated (e.g. the
            // `seq` of a bang pattern on a `let!` variable): `e[b := x]`.
            Expr::Var(x)
                if self.evaluated.contains(&x.id)
                    && matches!(alts.as_slice(), [a] if a.con == AltCon::Default)
                    && self.env.get(&x.id).is_some_and(|(m, _)| *m == Mult::Many) =>
            {
                self.hit();
                self.st.known_case += 1;
                self.bind(&b);
                let xv = Expr::Var(x);
                self.transfer_occ(b.id.id, &xv);
                self.sub.insert(b.id.id, xv);
                let rhs = alts.into_iter().next().unwrap().rhs;
                self.expr(rhs)
            }
            s @ (Expr::Global(_) | Expr::TyApp(..)) if self.known_global(&s).is_some() => {
                let con = self.known_global(&s).unwrap();
                self.known_scrut(s, false, con, b, res, alts)
            }
            s => self.case_default(s, b, res, alts),
        }
    }

    /// The constructor a global (applied to as many types as it abstracts)
    /// is bound to, with the types substituted.
    fn known_global(&self, e: &Expr) -> Option<(String, Vec<Type>, Vec<Expr>)> {
        let mut tys = Vec::new();
        let mut h = e;
        while let Expr::TyApp(f, t) = h {
            tys.push(t.clone());
            h = f;
        }
        let Expr::Global(g) = h else { return None };
        let (tvs, k, ts, args) = self.known_globals.get(g)?;
        if tvs.len() != tys.len() {
            return None;
        }
        tys.reverse();
        let mut ts = ts.clone();
        let mut args = args.clone();
        for (v, t) in tvs.iter().zip(&tys) {
            ts = ts.iter().map(|x| x.subst(v, t)).collect();
            args = args.iter().map(|a| subst_ty(a, v, t)).collect();
        }
        Some((k.clone(), ts, args))
    }

    /// `case s as b of alts` where `s` is the variable `x`, or a cast of
    /// it, bound lazily to a constructor that is not evaluated yet
    /// (`unevaluated`, BUG-0340). Evaluating `x` only evaluates the
    /// computed fields in order and builds the constructor, so this is
    /// `let! u = a … in` the case taken apart with the `u`s
    /// ([`Self::force_fields`]): the strict bindings stay also when the
    /// chosen alternative uses no field, since they carry the force. `x`
    /// is known as that constructor in the alternative only: outside it,
    /// the `u`s are not in scope. A linear `x` or field: the case stays.
    fn open_unevaluated(&mut self, x: u32, s: Expr, b: Binder, res: Type, alts: Vec<Alt>) -> Expr {
        let Some((binds, con)) = self.force_fields(x) else {
            return self.case_default(s, b, res, alts);
        };
        self.known.insert(x, con.clone());
        let body = self.known_scrut(s, false, con, b, res, alts);
        self.known.remove(&x);
        strict_binds(binds, body)
    }

    /// `case x as b of alts` where `x` (a variable or a global) is bound to
    /// `K ts args` (atoms): the case binder becomes `x` and the fields
    /// become the arguments.
    #[allow(clippy::too_many_arguments)]
    fn known_scrut(
        &mut self,
        x: Expr,
        x_linear: bool,
        (k, _, args): (String, Vec<Type>, Vec<Expr>),
        b: Binder,
        res: Type,
        alts: Vec<Alt>,
    ) -> Expr {
        let pick = alts
            .iter()
            .position(|a| matches!(&a.con, AltCon::Con(c, _) if *c == k))
            .or_else(|| alts.iter().position(|a| a.con == AltCon::Default));
        let (Some(i), false) = (pick, x_linear || args.iter().any(|a| self.uses_linear(a))) else {
            return self.case_default(x, b, res, alts);
        };
        self.hit();
        self.st.known_case += 1;
        let alt = alts.into_iter().nth(i).unwrap();
        self.bind(&b);
        let xv = x;
        self.transfer_occ(b.id.id, &xv);
        self.sub.insert(b.id.id, xv);
        if let AltCon::Con(_, fs) = &alt.con {
            for (f, a) in fs.iter().zip(args) {
                self.bind(f);
                // The constructor keeps its fields: nothing is removed.
                self.transfer_occ_by(f.id.id, &a, 0);
                self.sub.insert(f.id.id, a);
            }
        }
        self.expr(alt.rhs)
    }

    fn case_default(&mut self, s: Expr, b: Binder, res: Type, alts: Vec<Alt>) -> Expr {
        self.bind(&b);
        self.evaluated.insert(b.id.id);
        let scrut_var = match &s {
            Expr::Var(v) => Some(v.id),
            _ => None,
        };
        let targs = match &b.ty {
            Type::Con(_, ts) => ts.clone(),
            _ => Vec::new(),
        };
        let alts = alts
            .into_iter()
            .map(|a| {
                if let AltCon::Con(c, fs) = &a.con {
                    for f in fs {
                        self.bind(f);
                    }
                    // Inside the alternative the scrutinee is known.
                    let con = (
                        c.clone(),
                        targs.clone(),
                        fs.iter().map(|f| Expr::Var(f.id.clone())).collect(),
                    );
                    self.known.insert(b.id.id, con.clone());
                    if let Some(v) = scrut_var {
                        self.known.insert(v, con);
                    }
                }
                let rhs = self.expr(a.rhs);
                self.known.remove(&b.id.id);
                if let Some(v) = scrut_var {
                    self.known.remove(&v);
                }
                Alt { con: a.con, rhs }
            })
            .collect::<Vec<_>>();
        // Alternatives that are all the same expression, using neither the
        // case binder nor fields, on an unboxed atom (evaluated, so the
        // case has no effect of its own): the case only chooses between
        // equal results. `mod` by a positive constant leaves `case (r > 0)
        // of 0 -> r; _ -> r` (its other test folded), which hid that the
        // result is the box `r` of a known constructor: case-of-case then
        // copied the rest only when it was small, and the box was built
        // in every iteration of a loop printing on some of them (BUG-0063).
        if alts.len() > 1
            && b.ty.is_unboxed()
            && matches!(s, Expr::Var(_) | Expr::Lit(_))
            && !self.uses_linear(&s)
            && alts.iter().all(|a| match &a.con {
                AltCon::Con(_, fs) => fs.is_empty(),
                _ => true,
            })
            && alts[1..].iter().all(|a| a.rhs == alts[0].rhs)
            && !free_vars(&alts[0].rhs).contains(&b.id.id)
        {
            self.hit();
            self.st.known_case += 1;
            return alts
                .into_iter()
                .next()
                .map(|a| a.rhs)
                .unwrap_or(Expr::Lit(Lit::Unit));
        }
        Expr::Case(Box::new(s), b, res, alts)
    }

    /// `case K ts args as b of alts`.
    fn known_con(&mut self, s: Expr, b: Binder, res: Type, alts: Vec<Alt>) -> Expr {
        let Expr::Con(k, ts, args) = s else {
            unreachable!()
        };
        let strict = match self.p.ctor(&k) {
            Some((d, i)) => d.ctors[i].strict.clone(),
            None => return self.case_default(Expr::Con(k, ts, args), b, res, alts),
        };
        let pick = alts
            .iter()
            .position(|a| matches!(&a.con, AltCon::Con(c, _) if *c == k))
            .or_else(|| alts.iter().position(|a| a.con == AltCon::Default));
        let Some(i) = pick else {
            return self.case_default(Expr::Con(k, ts, args), b, res, alts);
        };
        // The binder of an unboxed tuple is never used (Core Lint), also
        // in a copy made by case-of-case, which has no occurrence
        // information yet (FEAT-1009).
        let b_used = !crate::cpr::is_utup(&k) && self.occ(b.id.id).count > 0;
        let ok = match &alts[i].con {
            // case K as b of _ -> rhs  ≡  let! b = K in rhs
            AltCon::Default => b.mult != Mult::One,
            AltCon::Con(_, fs) => {
                !(b_used && (b.mult == Mult::One || fs.iter().any(|f| f.mult == Mult::One)))
                    && fs.iter().zip(&args).zip(&strict).all(|((f, a), st)| {
                        if f.mult == Mult::One {
                            *st || a.is_value() || !self.uses_linear(a)
                        } else {
                            !self.uses_linear(a)
                        }
                    })
            }
            AltCon::Int(_) => false,
        };
        if !ok {
            return self.case_default(Expr::Con(k, ts, args), b, res, alts);
        }
        self.hit();
        self.st.known_case += 1;
        let alt = alts.into_iter().nth(i).unwrap();
        match alt.con {
            AltCon::Con(_, fs) => {
                let cb = if b_used {
                    for f in &fs {
                        if let Some(o) = self.occ.get_mut(&f.id.id) {
                            o.count = o.count.saturating_add(1);
                        }
                    }
                    let vars = fs.iter().map(|f| Expr::Var(f.id.clone())).collect();
                    Some((b, Expr::Con(k, ts, vars)))
                } else {
                    None
                };
                let items = fs
                    .into_iter()
                    .zip(args)
                    .zip(strict)
                    .map(|((f, a), st)| (f, a, st))
                    .collect();
                self.run(K::Fields(items, cb, alt.rhs))
            }
            _ => self.let_strict(b, Expr::Con(k, ts, args), K::Expr(alt.rhs)),
        }
    }
}

/// Whether `alts` has an alternative for constructor `k`, or a default.
fn has_alt(k: &str, alts: &[Alt]) -> bool {
    alts.iter()
        .any(|a| a.con == AltCon::Default || matches!(&a.con, AltCon::Con(c, _) if c.as_str() == k))
}

/// `let! u₁ = a₁ in … let! uₙ = aₙ in body`.
fn strict_binds(binds: Vec<(Binder, Expr)>, body: Expr) -> Expr {
    binds.into_iter().rev().fold(body, |e, (u, a)| {
        Expr::LetStrict(u, Box::new(a), Box::new(e))
    })
}

/// The size the copies of the outer alternatives `alts` add beyond one
/// each when case-of-case pushes them into the inner alternatives `alts2`,
/// whose returns are constructors (under lets), literals or panics: each
/// return selects one alternative (a panic none, as does a return that no
/// alternative matches: the copy fails).
fn known_copies(alts: &[Alt], alts2: &[Alt]) -> usize {
    let default = alts.iter().position(|a| a.con == AltCon::Default);
    let mut copies = vec![0usize; alts.len()];
    for a in alts2 {
        if let Some(i) = selected(alts, &a.rhs).unwrap_or(default) {
            copies[i] += 1;
        }
    }
    alts.iter()
        .zip(copies)
        .map(|(a, n)| n.saturating_sub(1) * size(&a.rhs))
        .sum()
}

/// The outer alternative of `alts` that the return `e` of an inner
/// alternative selects when case-of-case copies `alts` into it: `Some(i)`
/// for a constructor (under lets) or a literal, `Some(None)` for a panic
/// or a constructor or literal that no alternative matches (the copy
/// fails), and `None` when the shape of `e` is not known (the copy stays
/// a case with every alternative).
fn selected(alts: &[Alt], e: &Expr) -> Option<Option<usize>> {
    let default = || alts.iter().position(|a| a.con == AltCon::Default);
    match e {
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => selected(alts, b),
        Expr::Con(c, _, _) => Some(
            alts.iter()
                .position(|o| matches!(&o.con, AltCon::Con(k, _) if k == c))
                .or_else(default),
        ),
        Expr::Lit(Lit::Int(n)) => Some(
            alts.iter()
                .position(|o| o.con == AltCon::Int(*n))
                .or_else(default),
        ),
        Expr::Lit(_) => Some(default()),
        Expr::Panic(..) => Some(None),
        _ => None,
    }
}

/// Whether `e` ends in one constructor application (after lets), so a
/// strict binding of it becomes a known constructor once floated in.
fn single_con_tail(e: &Expr) -> bool {
    match e {
        Expr::Con(..) => true,
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => single_con_tail(b),
        _ => false,
    }
}

/// Collects the constructor each return of `e` builds into `out` (see
/// `few_copies`): constructors under lets, and the returns of cases whose
/// alternatives bind no linear fields; a panic returns nothing. `false`
/// when a return is anything else (a variable, a call, a literal).
fn known_tails(e: &Expr, out: &mut Vec<String>) -> bool {
    match e {
        Expr::Con(c, _, _) => {
            out.push(c.clone());
            true
        }
        Expr::Panic(..) => true,
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => known_tails(b, out),
        Expr::Case(_, b, _, alts) => {
            b.mult == Mult::Many
                && alts.iter().all(|a| match &a.con {
                    AltCon::Con(_, fs) => fs.iter().all(|f| f.mult == Mult::Many),
                    _ => true,
                })
                && alts.iter().all(|a| known_tails(&a.rhs, out))
        }
        _ => false,
    }
}

/// The returns of `e` are box constructors `kc`, variables or divergence:
/// `Some(true)` when at least one builds the box, `None` when another
/// expression is returned.
fn box_tails(e: &Expr, kc: &str) -> Option<bool> {
    match e {
        Expr::Con(c, _, a) => (c == kc && a.len() == 1).then_some(true),
        Expr::Var(_) | Expr::Panic(..) => Some(false),
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => box_tails(b, kc),
        Expr::Case(_, _, _, alts) => {
            let mut any = false;
            for a in alts {
                any |= box_tails(&a.rhs, kc)?;
            }
            Some(any)
        }
        _ => None,
    }
}

/// Constant folding of primitive operations on literals.
pub(crate) fn fold(op: PrimOp, a: &[Expr]) -> Option<Lit> {
    use PrimOp::*;
    let int = |i: usize| match a.get(i) {
        Some(Expr::Lit(Lit::Int(n))) => Some(*n),
        _ => None,
    };
    let dbl = |i: usize| match a.get(i) {
        Some(Expr::Lit(Lit::Double(n))) => Some(*n),
        _ => None,
    };
    let b = |x: bool| Some(Lit::Int(x as i64));
    let f = |x: f64| x.is_finite().then_some(Lit::Double(x));
    match op {
        Add => Some(Lit::Int(int(0)?.wrapping_add(int(1)?))),
        Sub => Some(Lit::Int(int(0)?.wrapping_sub(int(1)?))),
        Mul => Some(Lit::Int(int(0)?.wrapping_mul(int(1)?))),
        Neg => Some(Lit::Int(int(0)?.wrapping_neg())),
        And => Some(Lit::Int(int(0)? & int(1)?)),
        Or => Some(Lit::Int(int(0)? | int(1)?)),
        Xor => Some(Lit::Int(int(0)? ^ int(1)?)),
        Eq => b(int(0)? == int(1)?),
        Ne => b(int(0)? != int(1)?),
        Lt => b(int(0)? < int(1)?),
        Le => b(int(0)? <= int(1)?),
        Gt => b(int(0)? > int(1)?),
        Ge => b(int(0)? >= int(1)?),
        FAdd => f(dbl(0)? + dbl(1)?),
        FSub => f(dbl(0)? - dbl(1)?),
        FMul => f(dbl(0)? * dbl(1)?),
        FDiv => f(dbl(0)? / dbl(1)?),
        FNeg => f(-dbl(0)?),
        FEq => b(dbl(0)? == dbl(1)?),
        FLt => b(dbl(0)? < dbl(1)?),
        FLe => b(dbl(0)? <= dbl(1)?),
        IntToDouble => f(int(0)? as f64),
        // Of a string literal (FEAT-0097): its length, and its byte at a
        // constant index within it.
        BytesLen => match a.first()? {
            Expr::Lit(Lit::Str(s)) => Some(Lit::Int(s.len() as i64)),
            _ => None,
        },
        BytesGet | BytesGetUnchecked => match (a.first()?, int(1)?) {
            (Expr::Lit(Lit::Str(s)), k) if k >= 0 && (k as usize) < s.len() => {
                Some(Lit::Int(i64::from(s[k as usize])))
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod room_tests {
    use super::*;

    /// The room of a simplifier with these counts (`Simp::room`).
    fn room(spent: usize, allow: usize, own: usize) -> usize {
        let p = Program::default();
        let inl: HashMap<String, Expr> = HashMap::new();
        let kg: HashMap<String, KnownGlobal> = HashMap::new();
        let values = crate::value::Values::default();
        let copied: HashMap<String, usize> = HashMap::new();
        let s = Simp {
            p: &p,
            inl: &inl,
            occ: HashMap::new(),
            sub: HashMap::new(),
            env: HashMap::new(),
            tys: HashMap::new(),
            known: HashMap::new(),
            unevaluated: HashMap::new(),
            evaluated: HashSet::new(),
            known_globals: &kg,
            values: &values,
            next: 0,
            changed: false,
            st: Stats::default(),
            copies: 0,
            copied: &copied,
            case_spent: spent,
            case_allow: allow,
            case_own: own,
            charge: std::cell::Cell::new(0),
        };
        s.room()
    }

    #[test]
    fn room_keeps_the_budget_for_own_copies() {
        // A lifted loop of 300 nodes that inherited 500 copies from its
        // owner holds 300 (capped by its size) and has no base: the
        // allowance is the budget alone, all of it spent. Before ADR-360
        // the room was what is left of the allowance, 0 here; the copies
        // it made itself (none) leave it the whole budget (BUG-0281).
        // The 500 inherited copies, capped by the loop's size.
        let (size, held) = (300, 300);
        let allow = CASE_COPY_BUDGET + (size - held);
        assert_eq!(allow.saturating_sub(held), 0);
        assert_eq!(room(held, allow, 0), CASE_COPY_BUDGET);
        // Its own copies use the floor up.
        assert_eq!(room(held, allow, 200), CASE_COPY_BUDGET - 200);
        assert_eq!(room(held, allow, CASE_COPY_BUDGET + 1), 0);
        // A binding with allowance left gets that, when it is larger.
        assert_eq!(room(100, 1_000, 500), 900);
    }
}
