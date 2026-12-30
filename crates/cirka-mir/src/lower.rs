//! Core → MIR (06-ir.md §3). The result contains no dup/drop; run
//! [`crate::perceus::run`] on it afterwards.
//!
//! Evaluation (lazy Core semantics, strict `let!` / `case`):
//! - Function results, thunk results, `case` binders, `let!` variables and
//!   constructor fields marked strict are in WHNF. Function arguments,
//!   lazy fields and lazily `let`-bound variables may be thunks and are
//!   `force`d where their value is needed.
//! - A non-atomic argument or lazy field becomes a thunk (`mkthunk` of a
//!   lifted function over its free variables). Unboxed values are always
//!   evaluated eagerly.
//! - Lambdas used as values are lifted to closure-convention functions
//!   (all parameters and the result are pointers; unboxed values are boxed
//!   in `$BoxI` / `$BoxF`). `letrec`-bound lambdas are lambda-lifted and
//!   called directly when saturated. Top-level functions keep native
//!   representations and get a `$clo` wrapper when used as values.
//! - Top-level non-functions become CAFs (`global`), except unboxed ones,
//!   which are recomputed by a parameterless function. A constant that
//!   Core counts as static (`cirka_core::value::static_globals`) becomes a
//!   static constructor object and is used without `force` (BUG-0339);
//!   `Module::unforced` names them, and the verifier checks that every
//!   one is a static object.

use crate::ir::{
    self, Block, BlockId, Const, CtorRef, Function, Instr, Module, Operand, Own, Rhs, Terminator,
    Ty, Var,
};
use cirka_core::{self as core, AltCon, Bind, Expr, Id, Lit, PrimOp, Program, Type};
use cirka_diagnostics::Diagnostic;
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// Lowers a (linted) Core program to MIR without reference counting.
pub fn lower_program(p: &Program) -> Result<Module, Vec<Diagnostic>> {
    lower_program_counted(p).0
}

/// [`lower_program`] and the work it did (`Lowerer::work`), which the
/// tests compare between programs of different sizes (BUG-0129).
pub(crate) fn lower_program_counted(p: &Program) -> (Result<Module, Vec<Diagnostic>>, u64) {
    let mut l = Lowerer::new(p);
    l.run(None);
    l.finish()
}

/// [`lower_program`] with the facts given instead of computed from `p`
/// (BUG-0339): for the tests of the guard that checks them at every call
/// and return, which hand it wrong ones.
#[cfg(test)]
pub(crate) fn lower_program_with_facts(
    p: &Program,
    params: HashMap<String, Vec<bool>>,
    results: HashMap<String, Vec<bool>>,
) -> Result<Module, Vec<Diagnostic>> {
    let mut l = Lowerer::new(p);
    l.run(Some((params, results)));
    l.finish().0
}

/// [`lower_program_counted`] with the guard off (BUG-0339): for the test
/// that the guard adds one unit of work per argument or field it checks.
#[cfg(test)]
pub(crate) fn lower_program_counted_unguarded(
    p: &Program,
) -> (Result<Module, Vec<Diagnostic>>, u64) {
    let mut l = Lowerer::new(p);
    l.guard = false;
    l.run(None);
    l.finish()
}

/// The facts Core → MIR takes from the joint analysis of `ww`
/// (`whnf_params_and_results_counted`, BUG-0339): per top-level function,
/// the parameters that every call passes evaluated, and per function
/// returning an unboxed tuple, the results that every return gives
/// evaluated.
type Facts = (HashMap<String, Vec<bool>>, HashMap<String, Vec<bool>>);

impl Lowerer<'_> {
    /// The module (or the errors) and the work done, after [`Lowerer::run`].
    fn finish(mut self) -> (Result<Module, Vec<Diagnostic>>, u64) {
        let p = self.p;
        self.m.collect_cycles = p.collect_cycles;
        self.m.libs = p.libs.clone();
        self.m.uncaught_hook = p.uncaught_hook.clone();
        self.m.exports = p.exports.clone();
        self.m.c_long_uses = p.c_long_uses.clone();
        let work = self.work.get();
        let r = if self.errors.is_empty() {
            Ok(self.m)
        } else {
            Err(self.errors)
        };
        (r, work)
    }
}

#[derive(Clone, Debug)]
enum Bound {
    /// A value (maybe a thunk when `whnf` is false).
    Val { op: Operand, ty: Type, whnf: bool },
    /// A lambda-lifted local function: call `func(fvs..., args...)`.
    Known {
        func: String,
        fvs: Vec<Id>,
        arity: usize,
        ty: Type,
    },
}

impl Bound {
    fn ty(&self) -> &Type {
        match self {
            Bound::Val { ty, .. } | Bound::Known { ty, .. } => ty,
        }
    }
}

/// The variables in scope. An alternative of a `case` (also the handler
/// of a `catch` and the branches of a `join_case`) sees what was bound
/// before it, but its own bindings, and the variables it forces (`whnf`),
/// must reach neither the next alternative nor the code after the join.
/// A copy of the map per alternative made a chain of `n` nested `case`s
/// cost about `n²` (BUG-0193). Instead, [`Env::scope`] opens an undo log
/// of every insert and rewrite, and [`Env::restore`] replays it backwards:
/// each entry is restored once, by the innermost scope around it.
/// `known` indexes the `Known` entries, which `lifted_env` copies.
#[derive(Clone, Debug, Default)]
struct Env {
    map: HashMap<u32, Bound>,
    /// The keys whose entry is `Known`, kept by every change of `map`.
    known: BTreeSet<u32>,
    /// Per insert or rewrite inside a scope: the key and its old value.
    log: Vec<(u32, Option<Bound>)>,
    /// Scopes open: outside every scope nothing is logged.
    depth: usize,
}

impl Env {
    fn new() -> Env {
        Env::default()
    }

    fn get(&self, k: &u32) -> Option<&Bound> {
        self.map.get(k)
    }

    /// Sets the entry of `k` (`None` removes it) and returns the old one.
    fn put(&mut self, k: u32, b: Option<Bound>) -> Option<Bound> {
        let known = matches!(b, Some(Bound::Known { .. }));
        let old = match b {
            Some(b) => self.map.insert(k, b),
            None => self.map.remove(&k),
        };
        self.set_known(k, known);
        old
    }

    fn set_known(&mut self, k: u32, known: bool) {
        if known {
            self.known.insert(k);
        } else {
            self.known.remove(&k);
        }
    }

    /// The `Known` entries, without walking the others (BUG-0193).
    fn known_entries(&self) -> impl Iterator<Item = (u32, &Bound)> {
        self.known.iter().map(|k| (*k, &self.map[k]))
    }

    fn insert(&mut self, k: u32, b: Bound) {
        let old = self.put(k, Some(b));
        if self.depth > 0 {
            self.log.push((k, old));
        }
    }

    /// Rewrites the entry of `k` in place, if there is one.
    fn update(&mut self, k: u32, f: impl FnOnce(&mut Bound)) {
        let Some(b) = self.map.get_mut(&k) else {
            return;
        };
        if self.depth > 0 {
            self.log.push((k, Some(b.clone())));
        }
        f(b);
        let known = matches!(b, Bound::Known { .. });
        self.set_known(k, known);
    }

    /// Opens a scope; [`Env::restore`] with the mark returned closes it.
    fn scope(&mut self) -> usize {
        self.depth += 1;
        self.log.len()
    }

    /// Closes the scope opened at `mark`: undoes, last first, every
    /// insert and rewrite made since. Returns the number of entries undone.
    fn restore(&mut self, mark: usize) -> usize {
        let undo = self.log.split_off(mark);
        let n = undo.len();
        for (k, old) in undo.into_iter().rev() {
            self.put(k, old);
        }
        self.depth -= 1;
        n
    }
}

#[derive(Clone, Debug)]
enum Top {
    Fun { mir: String, arity: usize },
    Caf { global: String },
    Const { mir: String },
}

/// Signature of a generated MIR function.
#[derive(Clone, Debug)]
struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

struct DataInfo {
    newtype: bool,
}

struct Lowerer<'p> {
    p: &'p Program,
    m: Module,
    tops: HashMap<String, Top>,
    sigs: HashMap<String, Sig>,
    ctors: HashMap<String, (CtorRef, Vec<bool>)>,
    datas: HashMap<String, DataInfo>,
    box_i: CtorRef,
    box_f: CtorRef,
    wrappers: HashMap<String, String>,
    /// Functions returning several values (an unboxed tuple in Core,
    /// 06-ir.md §1.7) and their result types.
    multi: HashMap<String, Vec<Ty>>,
    /// Per function of `multi`, which results every return gives
    /// evaluated (FEAT-1012; the joint analysis since BUG-0339,
    /// `ww::whnf_params_and_results_counted`): not forced where a case
    /// takes the call apart. Read only through [`Lowerer::result_facts`],
    /// which the guard at the returns reads too (BUG-0339).
    multi_whnf: HashMap<String, Vec<bool>>,
    /// Per top-level function (by its MIR name) whose body trusts
    /// parameter facts (FEAT-0066; the joint analysis since BUG-0339):
    /// those facts, as its body takes them (`Pending::whnf`), and its
    /// parameters' names. The guard checks them at every call (BUG-0339).
    param_facts: HashMap<String, (Vec<bool>, Vec<String>)>,
    /// Whether the guard runs (always but in the test of its cost). Each
    /// check adds one unit of work per argument or field it checks, in
    /// constant time: it reads the judgment `lazy_judged` made of the
    /// operand it produced, and the facts by the function's name.
    guard: bool,
    /// The join blocks being lowered (FEAT-1009): per parameter, whether
    /// every jump so far passes a value in WHNF.
    joins: HashMap<u32, Vec<bool>>,
    counter: u32,
    errors: Vec<Diagnostic>,
    /// Functions still to be lowered: (name, env, binders, body, closure convention).
    pending: Vec<Pending<'p>>,
    /// Free variables of large subexpressions of the program, by address
    /// (`raw_fv`). The program outlives the lowering and is not changed.
    fv_memo: HashMap<*const Expr, Rc<[&'p Id]>>,
    /// Lifted functions: the function they are lifted out of at the top
    /// and their depth of nesting in its name (`fresh_name`).
    lifted: HashMap<String, (Rc<str>, u32)>,
    /// Work of the walks whose cost could grow with the depth of the
    /// program, not with its size (BUG-0129): nodes visited by the
    /// predicates and the free-variable walk, environment entries copied,
    /// and the work of the analyses of `ww` run first. Read by the tests.
    work: Cell<u64>,
    /// The one judgment of values of Core (BUG-0339): which expressions
    /// are built as values in a lazy position, and which globals are
    /// static constructor objects (taken without `force`).
    values: core::value::Values,
}

struct Pending<'p> {
    name: String,
    env: Env,
    /// Leading captured variables (Core ids) with their MIR types and
    /// whether they were evaluated where they were captured.
    fvs: Vec<(Id, Type, bool)>,
    params: Vec<core::Binder>,
    /// A subexpression of the program: never copied, so nested thunks
    /// and closures cost time in proportion to their own size (BUG-0070).
    body: &'p Expr,
    /// Closure convention: pointer parameters and result.
    closure: bool,
    /// Parameters every call passes evaluated (FEAT-0066): not forced.
    whnf: Vec<bool>,
}

/// Builder for one MIR function.
struct Fb {
    f: Function,
    cur: usize,
    nlabels: u32,
    /// Per block, the edges into it from the terminators set so far
    /// (`term`): whether a join block is reached, without walking every
    /// block of the function as `Function::predecessors` does (BUG-0193).
    preds: Vec<u32>,
}

impl Fb {
    fn new(name: &str, ret: Ty) -> Fb {
        let mut f = Function::new(name, ret);
        f.blocks.push(Block {
            label: "entry".into(),
            params: vec![],
            instrs: vec![],
            term: Terminator::Unreachable,
        });
        Fb {
            f,
            cur: 0,
            nlabels: 0,
            preds: vec![0],
        }
    }

    fn block(&mut self, hint: &str) -> BlockId {
        self.nlabels += 1;
        self.f.blocks.push(Block {
            label: format!("{hint}{}", self.nlabels),
            params: vec![],
            instrs: vec![],
            term: Terminator::Unreachable,
        });
        self.preds.push(0);
        BlockId(self.f.blocks.len() as u32 - 1)
    }

    /// Whether a terminator set so far jumps or switches to `b`.
    fn reached(&self, b: BlockId) -> bool {
        self.preds.get(b.0 as usize).is_some_and(|&n| n > 0)
    }

    fn switch_to(&mut self, b: BlockId) {
        self.cur = b.0 as usize;
    }

    fn emit(&mut self, i: Instr) {
        self.f.blocks[self.cur].instrs.push(i);
    }

    fn let_(&mut self, hint: &str, ty: Ty, rhs: Rhs) -> Var {
        let v = self.f.fresh_var(hint, ty);
        self.emit(Instr::Let { var: Some(v), rhs });
        v
    }

    fn term(&mut self, t: Terminator) {
        // A terminator replaced takes its edges with it.
        for s in self.f.blocks[self.cur].term.successors() {
            if let Some(n) = self.preds.get_mut(s.0 as usize) {
                *n -= 1;
            }
        }
        for s in t.successors() {
            if let Some(n) = self.preds.get_mut(s.0 as usize) {
                *n += 1;
            }
        }
        self.f.blocks[self.cur].term = t;
    }
}

/// The runtime functions that take a reference to an object argument
/// instead of borrowing it, with the positions of those arguments
/// (19-dense-simd.md §8.1). `cirka_dense_unique(o)` returns `o` when it
/// may be written in place, else a copy (dropping `o`): the test and the
/// hand-over of the reference are one call, so Perceus puts the `dup` for
/// any later use of `o` before the call, which then sees that use in the
/// count (as the primitives `bytes_unique` and `array_unique`).
pub const CONSUMING_EXTERNS: &[(&str, &[usize])] = &[("cirka_dense_unique", &[0])];

/// Whether argument `i` of the extern `e` is consumed: a runtime function
/// of [`CONSUMING_EXTERNS`] called as such (without a C signature; a user's
/// C function of the same name borrows as any other).
fn consuming_extern(e: &core::ExternDecl, i: usize) -> bool {
    e.kind == core::ExternKind::Call
        && e.c_sig.is_none()
        && CONSUMING_EXTERNS
            .iter()
            .any(|(n, args)| *n == e.symbol() && args.contains(&i))
}

fn strip_tylams(mut e: &Expr) -> &Expr {
    while let Expr::TyLam(_, _, b) = e {
        e = b;
    }
    e
}

/// Lambda binders of a lambda chain (type abstractions are skipped):
/// `ww::value_params`, the count of the analyses whose facts the lowering
/// trusts, so that their facts have the length of the parameters here
/// (BUG-0339).
fn lam_chain(e: &Expr) -> (Vec<core::Binder>, &Expr) {
    let (bs, body) = core::ww::value_params(e);
    (bs.into_iter().cloned().collect(), body)
}

/// What is left of a lambda chain after its first `n` value parameters
/// (type abstractions are skipped): the lambda of the others, or the body.
fn after_lams(e: &Expr, n: usize) -> &Expr {
    let mut e = strip_tylams(e);
    for _ in 0..n {
        match e {
            Expr::Lam(_, body) => e = strip_tylams(body),
            _ => break,
        }
    }
    e
}

/// Free variables of a node gathered from those of its children, in
/// first-occurrence order (`Lowerer::raw_fv`).
#[derive(Default)]
struct FvAcc<'p> {
    out: Vec<&'p Id>,
    /// The ids of `out` once it is long (linear search before).
    seen: Option<HashSet<u32>>,
    size: usize,
}

impl<'p> FvAcc<'p> {
    /// Adds the free variables of a child that `bound` does not bind.
    fn add(&mut self, (fvs, size): (Rc<[&'p Id]>, usize), bound: &[u32]) {
        self.size += size;
        for &i in fvs.iter() {
            if bound.contains(&i.id) {
                continue;
            }
            let new = match &mut self.seen {
                Some(seen) => seen.insert(i.id),
                None => !self.out.iter().any(|x| x.id == i.id),
            };
            if new {
                self.out.push(i);
                if self.seen.is_none() && self.out.len() > 16 {
                    self.seen = Some(self.out.iter().map(|x| x.id).collect());
                }
            }
        }
    }
}

/// Head and value arguments of an application (type applications are
/// skipped, also between the arguments): `ww::value_spine`, as the
/// analyses whose facts the lowering trusts take calls apart (BUG-0339).
fn spine(e: &Expr) -> (&Expr, Vec<&Expr>) {
    core::ww::value_spine(e)
}

/// Whether variable `x` is known to be evaluated in `env`: not a pointer
/// that may still be a thunk (a local function is a closure).
fn var_whnf(env: &Env, x: &Id) -> bool {
    match env.get(&x.id) {
        Some(Bound::Val {
            op: Operand::Var(_),
            whnf: false,
            ..
        }) => false,
        Some(_) => true,
        None => false,
    }
}

/// The shape of `e`, for the guard's internal errors (BUG-0339).
fn shape(e: &Expr) -> String {
    match e {
        Expr::Var(x) => format!("the variable `{}`", x.name),
        Expr::Global(g) => format!("the global `{g}`"),
        Expr::Con(c, _, args) => format!("a constructor `{c}` of {} fields", args.len()),
        Expr::Cast(x, _) | Expr::TyApp(x, _) | Expr::TyLam(_, _, x) => shape(x),
        Expr::App(..) => match spine(e).0 {
            Expr::Global(g) => format!("a call of `{g}`"),
            Expr::Var(x) => format!("a call of `{}`", x.name),
            _ => "an application".into(),
        },
        _ => "an expression to evaluate".into(),
    }
}

fn strip_fun(t: &Type) -> &Type {
    match t {
        Type::Forall(_, _, b) => strip_fun(b),
        t => t,
    }
}

impl<'p> Lowerer<'p> {
    fn new(p: &'p Program) -> Lowerer<'p> {
        let mut m = Module::default();
        let mut ctors = HashMap::new();
        let mut datas = HashMap::new();
        let mut l = Lowerer {
            p,
            m: Module::default(),
            tops: HashMap::new(),
            sigs: HashMap::new(),
            ctors: HashMap::new(),
            datas: HashMap::new(),
            box_i: CtorRef { ty: 0, ctor: 0 },
            box_f: CtorRef { ty: 0, ctor: 0 },
            wrappers: HashMap::new(),
            multi: HashMap::new(),
            multi_whnf: HashMap::new(),
            param_facts: HashMap::new(),
            guard: true,
            joins: HashMap::new(),
            counter: 0,
            errors: Vec::new(),
            pending: Vec::new(),
            fv_memo: HashMap::new(),
            lifted: HashMap::new(),
            work: Cell::new(0),
            values: core::value::Values::new(p),
        };
        for d in &p.datas {
            datas.insert(d.name.clone(), DataInfo { newtype: d.newtype });
        }
        l.datas = datas;
        for d in &p.datas {
            if d.newtype {
                continue;
            }
            let ti = m.types.len() as u32;
            let mut cs = Vec::new();
            for (ci, c) in d.ctors.iter().enumerate() {
                let fields = c
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| ir::Field {
                        name: format!("f{i}"),
                        ty: l.rep(f),
                    })
                    .collect();
                cs.push(ir::CtorDef {
                    name: c.name.clone(),
                    tag: ci as u32,
                    fields,
                });
                ctors.insert(
                    c.name.clone(),
                    (
                        CtorRef {
                            ty: ti,
                            ctor: ci as u32,
                        },
                        // A field the constructor computes (strict or
                        // unboxed, BUG-0046).
                        (0..c.fields.len()).map(|i| c.computes(i)).collect(),
                    ),
                );
            }
            m.types.push(ir::TypeDef {
                name: d.name.clone(),
                ctors: cs,
            });
        }
        for (name, ty) in [("$BoxI", Ty::I64), ("$BoxF", Ty::F64)] {
            let ti = m.types.len() as u32;
            m.types.push(ir::TypeDef {
                name: name.into(),
                ctors: vec![ir::CtorDef {
                    name: "B".into(),
                    tag: 0,
                    fields: vec![ir::Field {
                        name: "v".into(),
                        ty,
                    }],
                }],
            });
            let r = CtorRef { ty: ti, ctor: 0 };
            if ty == Ty::I64 {
                l.box_i = r;
            } else {
                l.box_f = r;
            }
        }
        m.caggs = p.caggs.clone();
        for e in &p.externs {
            // A callback keeps its environment (08-ffi.md §7.2), and the
            // runtime functions of `CONSUMING_EXTERNS` take a reference to
            // the arguments they name; other externs borrow their objects.
            let keeps = matches!(e.kind, core::ExternKind::Callback(_));
            m.externs.push(ir::ExternDecl {
                name: e.name.clone(),
                params: e
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let r = l.rep(t);
                        (
                            r,
                            if r.is_ptr() && !keeps && !consuming_extern(e, i) {
                                Own::Borrowed
                            } else {
                                Own::Owned
                            },
                        )
                    })
                    .collect(),
                ret: if e.ret.alpha_eq(&Type::unit()) {
                    None
                } else {
                    Some(l.rep(&e.ret))
                },
                c_sig: e.c_sig.clone(),
                link: e.link.clone(),
                kind: e.kind.clone(),
            });
        }
        l.m = m;
        l.ctors = ctors;
        l
    }

    /// MIR representation of a Core type (newtypes are transparent).
    fn rep(&self, t: &Type) -> Ty {
        self.rep_depth(t, 0)
    }

    fn rep_depth(&self, t: &Type, depth: u32) -> Ty {
        if let Some(r) = t.rep() {
            return match r {
                core::Rep::I64 => Ty::I64,
                core::Rep::F64 => Ty::F64,
            };
        }
        if let Type::Con(c, args) = t
            && depth < 32
            && let Some(d) = self.p.data(c)
            && d.newtype
            && args.len() == d.params.len()
        {
            let s: Vec<_> = d
                .params
                .iter()
                .map(|p| p.0.clone())
                .zip(args.iter().cloned())
                .collect();
            return self.rep_depth(&d.ctors[0].fields[0].subst_all(&s), depth + 1);
        }
        Ty::Ptr
    }

    /// Name of a function lifted out of `base` (a thunk, a lambda or a
    /// local function `kind`): `base$kind<n>`, unique by the counter. For
    /// a few levels of nesting the name shows where the function comes
    /// from; deeper ones are named after the outermost function, so that
    /// names do not grow with the nesting (BUG-0070: n nested thunks had
    /// names of length O(n), and every later pass handles the names).
    fn fresh_name(&mut self, base: &str, kind: &str) -> String {
        const SHOWN: u32 = 3;
        self.counter += 1;
        let (root, depth) = match self.lifted.get(base) {
            Some((root, depth)) => (root.clone(), *depth),
            None => (Rc::<str>::from(base), 0),
        };
        let (base, depth) = if depth < SHOWN {
            (base, depth + 1)
        } else {
            (&*root, depth)
        };
        // `go1` and `go` must not both give `go12`.
        let sep = if kind.ends_with(|c: char| c.is_ascii_digit()) {
            "_"
        } else {
            ""
        };
        let name = format!("{base}${kind}{sep}{}", self.counter);
        self.lifted.insert(name.clone(), (root, depth));
        name
    }

    /// Adds `n` to the work counter (BUG-0129).
    fn count(&self, n: usize) {
        self.work.set(self.work.get() + n as u64);
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.errors
            .push(Diagnostic::error(msg.into()).with_code("C0200"));
    }

    /// Lowers every top-level binding. `given`: the facts to use instead
    /// of computing them (tests of the guard only).
    fn run(&mut self, given: Option<Facts>) {
        let p = self.p;
        // Classify top-level bindings.
        for b in &p.binds {
            let (params, _) = lam_chain(&b.expr);
            let top = if !params.is_empty() {
                let params_ty: Vec<Ty> = params.iter().map(|x| self.rep(&x.ty)).collect();
                let rt = self.result_type(&b.ty, params.len());
                if let Type::Con(c, ts) = &rt
                    && core::cpr::is_utup(c)
                {
                    let rs: Vec<Ty> = ts.iter().map(|t| self.rep(t)).collect();
                    self.multi.insert(b.name.clone(), rs);
                }
                // A function with several results: its first one (as in
                // `Function::ret`).
                let ret = match self.multi.get(&b.name) {
                    Some(rs) => rs[0],
                    None => self.rep(&rt),
                };
                self.sigs.insert(
                    b.name.clone(),
                    Sig {
                        params: params_ty,
                        ret,
                    },
                );
                Top::Fun {
                    mir: b.name.clone(),
                    arity: params.len(),
                }
            } else if self.rep(&b.ty) != Ty::Ptr || b.name == "main" {
                self.sigs.insert(
                    b.name.clone(),
                    Sig {
                        params: vec![],
                        ret: self.rep(&b.ty),
                    },
                );
                Top::Const {
                    mir: b.name.clone(),
                }
            } else {
                let init = format!("{}$init", b.name);
                self.sigs.insert(
                    init.clone(),
                    Sig {
                        params: vec![],
                        ret: Ty::Ptr,
                    },
                );
                self.m.globals.push(ir::GlobalDecl {
                    name: b.name.clone(),
                    init,
                });
                Top::Caf {
                    global: b.name.clone(),
                }
            };
            self.tops.insert(b.name.clone(), top);
        }
        // The facts, computed once, here, from `p`: the Core program that
        // is lowered. Nothing changes the Core after this point (the
        // lowering only reads `p`), so the facts describe exactly the
        // calls and returns lowered below. The callee trusts a parameter
        // fact (it does not `force` the parameter) and a caller trusts a
        // result fact (it does not `force` the field), while each caller
        // and each return decides by itself whether the value it passes is
        // evaluated (`lazy_judged`): the guard (`check_param_fact`,
        // `check_result_fact`, `check_tail_results`, `check_no_closure`)
        // stops with an internal error wherever the two disagree, in every
        // build (BUG-0339). The functions that C or the runtime calls are
        // checked once, here (`check_entry_facts`).
        //
        // The facts are those of the joint analysis
        // (`ww::whnf_params_and_results_counted`, BUG-0339): the
        // parameters and the results as one greatest fixed point, as
        // float-in takes them. A loop that conses onto the array a worker
        // returned it in the boxed field of an unboxed tuple keeps its
        // parameter evaluated only with both (`Prelude.foldl`'s copies,
        // `Vulkan.parseOne$w`); with the two analyses apart, the MIR made
        // a thunk of each cons that float-in had made lazy, one per
        // element, a chain that forcing walks as deep as the list is long.
        //
        // `live = None`: every binding of `p` counts. The MIR lowers every
        // binding it is given, so no fact may be vacuous here, and it does
        // not matter whether a binding is left that the roots do not
        // reach. Float-in gives the analysis the bindings the roots reach
        // (`opt::live_globals`); after the last `opt::dce_globals`, which
        // ends the optimizations, no binding of `p` is unreachable, and
        // the two compute the same facts. Where they could differ (dead
        // bindings left in `p`), the MIR counts more calls and returns, so
        // its greatest fixed point is at most float-in's: its facts are
        // only weaker, which costs a thunk of what float-in made lazy,
        // never soundness.
        //
        // Why the facts the lowering trusts hold:
        // - A parameter fact of `f` is trusted only in `f`'s body
        //   (`Pending::whnf`). Every saturated direct call of `f` lowers
        //   its arguments in `call_args`, which checks each one against
        //   the lowering's own judgment (`lazy_judged`) in
        //   `check_param_fact`; a closure of `f` requires no fact
        //   (`check_no_closure`), nor does a function that C or the
        //   runtime calls (`check_entry_facts`). That judgment counts a
        //   variable evaluated from how it was bound: a parameter with a
        //   fact, a `let!`, a case binder, a strict or unboxed field, a
        //   value bound lazily, a field of a call taken apart by
        //   `case_multi` (`LetMulti`) whose result fact is true, or a
        //   parameter of a join block that every jump passes evaluated
        //   (`join_case`: each jump judged by `lazy_judged` itself, no fact
        //   of the analyses; BUG-0344). The analysis adds a field of an
        //   unboxed tuple to its evaluated variables where `case_multi`
        //   binds one from the same result facts: a `case` of a saturated
        //   call of a top-level function returning an unboxed tuple,
        //   behind the `let`s Core Lint allows (`ww::taken_results`,
        //   counting parameters and arguments with `value_params` and
        //   `value_spine`, as `lam_chain` and `spine` do). The joint
        //   analysis adds a field of the branches `join_case` joins too
        //   (`ww::join_fields`, BUG-0344 and FEAT-1055), when every tail
        //   passes it as a variable the analysis counts evaluated or as a
        //   value (`Values::value`), the judgment of a call argument,
        //   which implies `lazy_judged`'s at that jump; a tail that is a
        //   call gives it only the unboxed fields, as `join_into` does.
        //   Its other rules add only variables that the lowering forces
        //   or builds as values before the uses they cover: the variable
        //   a `case` scrutinizes (`whnf` of the scrutinee, before the
        //   alternatives), the variable or the strict fields' variables a
        //   `let!` evaluates (`whnf` of its right side) and a lambda bound
        //   by a `let` (its closure); never a letrec binder, which is a
        //   known function here (`Bound::Known`), so that `let y = go`
        //   binds no variable the analysis counts and this lowering does
        //   not. So a parameter fact that is true is one the analysis
        //   proved from the facts the lowering's judgment uses too, and
        //   the lowering judges the argument evaluated at every call it
        //   lowers.
        // - A result fact of `f` is trusted only where a caller takes a
        //   call of `f` apart (`case_multi`: the field is bound without
        //   `force`). Every return of `f` is a `retmulti` in `tail`, whose
        //   fields `check_result_fact` checks against the same judgment,
        //   or a tail call of a function with the same results, whose
        //   facts must cover `f`'s (`check_tail_results`). The analysis
        //   (`results_from`) judges each returned field with the parameter
        //   facts of `f` and the result facts of the calls `f` takes
        //   apart: those `f`'s body is lowered with, and with the same
        //   rules as at calls (the fields of joins, the variables forced).
        // By induction over the steps of a run, every fact holds where it
        // is trusted: each one is used only after a call or a return that
        // was checked, with facts that held before it. Wherever the
        // analysis and the lowering disagree, the guard stops with an
        // internal error instead of letting a thunk be read as a value.
        let (evaluated, multi_whnf) = match given {
            Some(f) => f,
            None => {
                let mut cost = core::ww::JointCost::default();
                let facts = core::ww::whnf_params_and_results_counted(p, None, &mut cost);
                self.work.set(self.work.get() + cost.work);
                facts
            }
        };
        self.multi_whnf = multi_whnf;
        self.check_entry_facts(&evaluated);
        for b in &p.binds {
            let (params, body) = lam_chain(&b.expr);
            let name = match &self.tops[&b.name] {
                Top::Fun { mir, .. } | Top::Const { mir } => mir.clone(),
                Top::Caf { global } => format!("{global}$init"),
            };
            let whnf = evaluated
                .get(&b.name)
                .filter(|e| e.len() == params.len())
                .cloned()
                .unwrap_or_default();
            if matches!(self.tops[&b.name], Top::Fun { .. }) && whnf.contains(&true) {
                let names = params.iter().map(|x| x.id.name.clone()).collect();
                self.param_facts.insert(name.clone(), (whnf.clone(), names));
            }
            self.pending.push(Pending {
                name,
                env: Env::new(),
                fvs: vec![],
                params,
                body,
                closure: false,
                whnf,
            });
        }
        while let Some(job) = self.pending.pop() {
            let f = self.function(job);
            self.m.funcs.push(f);
        }
        self.m.funcs.sort_by(|a, b| a.name.cmp(&b.name));
    }

    /// Result type of a function type after `n` arguments.
    fn result_type(&self, t: &Type, n: usize) -> Type {
        let mut t = strip_fun(t).clone();
        for _ in 0..n {
            match t {
                Type::Fun(_, _, r) => t = strip_fun(&r).clone(),
                _ => return Type::Any,
            }
        }
        t
    }

    fn function(&mut self, job: Pending<'p>) -> Function {
        let sig = self.sigs.get(&job.name).cloned();
        let ret = match &sig {
            Some(s) => s.ret,
            None => Ty::Ptr,
        };
        let mut fb = Fb::new(&job.name, ret);
        if let Some(rs) = self.multi.get(&job.name) {
            fb.f.ret = rs[0];
            fb.f.rets = rs.clone();
        }
        let mut env = job.env;
        for (id, ty, whnf) in &job.fvs {
            let r = self.rep(ty);
            let v = fb.f.new_var(id.name.clone(), r);
            fb.f.params.push(ir::Param {
                var: v,
                own: Own::Owned,
            });
            env.insert(
                id.id,
                Bound::Val {
                    op: Operand::Var(v),
                    ty: ty.clone(),
                    // A captured value stays evaluated (BUG-0020).
                    whnf: !r.is_ptr() || *whnf,
                },
            );
        }
        let mut unbox = Vec::new();
        for (i, b) in job.params.iter().enumerate() {
            let native = self.rep(&b.ty);
            let r = if job.closure { Ty::Ptr } else { native };
            let v = fb.f.new_var(b.id.name.clone(), r);
            fb.f.params.push(ir::Param {
                var: v,
                own: Own::Owned,
            });
            if job.closure && native != Ty::Ptr {
                unbox.push((b.clone(), v, native));
            } else {
                env.insert(
                    b.id.id,
                    Bound::Val {
                        op: Operand::Var(v),
                        ty: b.ty.clone(),
                        whnf: !r.is_ptr() || job.whnf.get(i) == Some(&true),
                    },
                );
            }
        }
        for (b, v, native) in unbox {
            let raw = self.unbox(&mut fb, Operand::Var(v), native);
            env.insert(
                b.id.id,
                Bound::Val {
                    op: raw,
                    ty: b.ty.clone(),
                    whnf: true,
                },
            );
        }
        self.tail(&mut fb, &mut env, job.body, job.closure);
        fb.f
    }

    // ---- boxing ----

    fn box_val(&mut self, fb: &mut Fb, op: Operand, r: Ty) -> Operand {
        let c = match r {
            Ty::F64 => self.box_f,
            _ => self.box_i,
        };
        Operand::Var(fb.let_(
            "box",
            Ty::Ptr,
            Rhs::Alloc {
                ctor: c,
                args: vec![op],
                reuse: None,
            },
        ))
    }

    fn unbox(&mut self, fb: &mut Fb, op: Operand, r: Ty) -> Operand {
        let c = match r {
            Ty::F64 => self.box_f,
            _ => self.box_i,
        };
        let v = self.force(fb, op);
        let Operand::Var(v) = v else { return v };
        Operand::Var(fb.let_(
            "unbox",
            r,
            Rhs::Proj {
                obj: v,
                ctor: c,
                field: 0,
            },
        ))
    }

    fn force(&mut self, fb: &mut Fb, op: Operand) -> Operand {
        match op {
            Operand::Var(v) if fb.f.ty(v) == Ty::Ptr => {
                Operand::Var(fb.let_("ev", Ty::Ptr, Rhs::Force(v)))
            }
            o => o,
        }
    }

    /// Ensures an operand is a variable (for `switch` / `proj`).
    fn as_var(&mut self, fb: &mut Fb, op: Operand) -> Var {
        match op {
            Operand::Var(v) => v,
            Operand::Const(c) => {
                let t = c.ty();
                fb.let_("k", t, Rhs::Lit(c))
            }
        }
    }

    // ---- types of expressions ----

    fn type_of(&self, env: &Env, extra: &mut HashMap<u32, Type>, e: &Expr) -> Type {
        self.count(1);
        match e {
            Expr::Var(i) => extra
                .get(&i.id)
                .cloned()
                .or_else(|| env.get(&i.id).map(|b| b.ty().clone()))
                .unwrap_or(Type::Any),
            Expr::Global(g) => self.p.bind(g).map(|b| b.ty.clone()).unwrap_or(Type::Any),
            Expr::Lit(l) => l.ty(),
            Expr::Con(c, targs, _) => match self.p.ctor(c) {
                Some((d, _)) => Type::Con(d.name.clone(), targs.clone()),
                None => Type::Any,
            },
            Expr::App(f, _) => match self.type_of(env, extra, f) {
                Type::Fun(_, _, r) => *r,
                _ => Type::Any,
            },
            Expr::TyApp(f, t) => match self.type_of(env, extra, f) {
                Type::Forall(v, _, b) => b.subst(&v, t),
                other => other,
            },
            Expr::Lam(b, body) => {
                extra.insert(b.id.id, b.ty.clone());
                Type::fun(b.mult, b.ty.clone(), self.type_of(env, extra, body))
            }
            Expr::TyLam(v, k, body) => Type::Forall(
                v.clone(),
                k.clone(),
                Box::new(self.type_of(env, extra, body)),
            ),
            Expr::Let(Bind::NonRec(b, _), body) | Expr::LetStrict(b, _, body) => {
                extra.insert(b.id.id, b.ty.clone());
                self.type_of(env, extra, body)
            }
            Expr::Let(Bind::Rec(bs), body) => {
                for (b, _) in bs {
                    extra.insert(b.id.id, b.ty.clone());
                }
                self.type_of(env, extra, body)
            }
            Expr::Case(_, _, t, _) | Expr::Cast(_, t) | Expr::Panic(_, t) => t.clone(),
            Expr::Prim(op, targs, _) => op.signature(targs).1,
            Expr::Extern(f, _) => self
                .p
                .extern_decl(f)
                .map(|d| d.ret.clone())
                .unwrap_or(Type::Any),
        }
    }

    // ---- free variables ----

    /// Free local variables of `e` (Known functions expand to their own
    /// free variables), in first-occurrence order.
    fn free_vars(&mut self, env: &Env, e: &'p Expr) -> Vec<Id> {
        let raw = self.raw_fv(e).0;
        self.count(raw.len());
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for i in raw.iter() {
            match env.get(&i.id) {
                Some(Bound::Known { fvs, .. }) => {
                    for f in fvs {
                        if seen.insert(f.id) {
                            out.push(f.clone());
                        }
                    }
                }
                _ => {
                    if seen.insert(i.id) {
                        out.push((*i).clone());
                    }
                }
            }
        }
        out
    }

    /// Free variables of `e` in first-occurrence order, before Known
    /// functions are expanded, and the size of `e` (nodes not counting
    /// those of remembered subexpressions). Computed bottom-up and
    /// remembered for large subexpressions: the bodies of nested thunks
    /// and closures are subexpressions of the bodies around them, which
    /// were asked first, so asking again costs no new walk (BUG-0070).
    fn raw_fv(&mut self, e: &'p Expr) -> (Rc<[&'p Id]>, usize) {
        const REMEMBER: usize = 32;
        if let Some(r) = self.fv_memo.get(&(e as *const Expr)) {
            return (r.clone(), 1);
        }
        self.count(1);
        let mut acc = FvAcc::default();
        match e {
            Expr::Var(i) => acc.out.push(i),
            Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => {}
            Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
                for x in a {
                    acc.add(self.raw_fv(x), &[]);
                }
            }
            Expr::App(f, a) => {
                acc.add(self.raw_fv(f), &[]);
                acc.add(self.raw_fv(a), &[]);
            }
            Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) => {
                acc.add(self.raw_fv(x), &[])
            }
            Expr::Lam(b, body) => acc.add(self.raw_fv(body), &[b.id.id]),
            Expr::Let(Bind::NonRec(b, r), body) | Expr::LetStrict(b, r, body) => {
                acc.add(self.raw_fv(r), &[]);
                acc.add(self.raw_fv(body), &[b.id.id]);
            }
            Expr::Let(Bind::Rec(bs), body) => {
                let group: Vec<u32> = bs.iter().map(|(b, _)| b.id.id).collect();
                for (_, r) in bs {
                    acc.add(self.raw_fv(r), &group);
                }
                acc.add(self.raw_fv(body), &group);
            }
            Expr::Case(s, b, _, alts) => {
                acc.add(self.raw_fv(s), &[]);
                for a in alts {
                    let mut bound = vec![b.id.id];
                    if let AltCon::Con(_, bs) = &a.con {
                        bound.extend(bs.iter().map(|x| x.id.id));
                    }
                    acc.add(self.raw_fv(&a.rhs), &bound);
                }
            }
        }
        let size = acc.size + 1;
        let fvs: Rc<[&'p Id]> = acc.out.into();
        if size >= REMEMBER {
            self.fv_memo.insert(e as *const Expr, fvs.clone());
            return (fvs, 1);
        }
        (fvs, size)
    }

    /// Environment and captured variables for a function lifted out of
    /// `env` with free variables `fvs`.
    #[allow(clippy::type_complexity)]
    fn lifted_env(&self, env: &Env, fvs: &[Id]) -> (Env, Vec<(Id, Type, bool)>, Vec<Operand>) {
        let mut new_env = Env::new();
        self.count(env.known.len() + fvs.len());
        // Known functions stay known (their own free variables are among
        // `fvs`). Only the index of them is walked, not every variable in
        // scope (BUG-0193): a strict `let!` chain that builds a closure at
        // every level walked them all at every level. The order does not
        // matter: they go into a map.
        for (k, b) in env.known_entries() {
            new_env.insert(k, b.clone());
        }
        let mut caps = Vec::new();
        let mut ops = Vec::new();
        for f in fvs {
            match env.get(&f.id) {
                Some(Bound::Val {
                    op: Operand::Const(c),
                    ty,
                    whnf,
                }) => {
                    new_env.insert(
                        f.id,
                        Bound::Val {
                            op: Operand::Const(c.clone()),
                            ty: ty.clone(),
                            whnf: *whnf,
                        },
                    );
                }
                Some(Bound::Val { op, ty, whnf }) => {
                    caps.push((f.clone(), ty.clone(), *whnf));
                    ops.push(op.clone());
                }
                _ => {}
            }
        }
        (new_env, caps, ops)
    }

    // ---- expressions ----

    /// Lowers `e` in tail position: emits `ret` / `tailcall`.
    fn tail(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr, boxed: bool) {
        match e {
            Expr::Let(..) | Expr::LetStrict(..) => {
                if let Some(body) = self.let_(fb, env, e) {
                    self.tail(fb, env, body, boxed);
                }
            }
            Expr::Case(s, b, res, alts) => {
                self.case(fb, env, s, b, res, alts, Mode::Tail(boxed));
            }
            Expr::Cast(x, _) | Expr::TyLam(_, _, x) => self.tail(fb, env, x, boxed),
            Expr::Panic(m, _) if m == core::expr::UNREACHABLE => fb.term(Terminator::Unreachable),
            Expr::Panic(m, _) => fb.term(Terminator::Panic(m.clone())),
            // The fields of an unboxed tuple are the function's results
            // (lazy like constructor fields).
            Expr::Con(c, _, args) if core::cpr::is_utup(c) => {
                let mut ops = Vec::new();
                for (i, (a, r)) in args.iter().zip(fb.f.rets.clone()).enumerate() {
                    let o = if r == Ty::Ptr {
                        let Some((o, evaluated)) = self.lazy_judged(fb, env, a) else {
                            return;
                        };
                        self.check_result_fact(fb, i, evaluated, a);
                        o
                    } else {
                        let Some(o) = self.whnf(fb, env, a) else {
                            return;
                        };
                        o
                    };
                    ops.push(o);
                }
                fb.term(Terminator::RetMulti(ops));
            }
            Expr::App(..) | Expr::TyApp(..) if !boxed => {
                if self.try_tail_call(fb, env, e) {
                    return;
                }
                if let Some(v) = self.whnf(fb, env, e) {
                    fb.term(Terminator::Ret(v));
                }
            }
            _ => {
                let Some(v) = self.whnf(fb, env, e) else {
                    return;
                };
                let r = self.op_ty(fb, &v);
                let v = if boxed && r != Ty::Ptr {
                    self.box_val(fb, v, r)
                } else {
                    v
                };
                fb.term(Terminator::Ret(v));
            }
        }
    }

    fn op_ty(&self, fb: &Fb, o: &Operand) -> Ty {
        match o {
            Operand::Var(v) => fb.f.ty(*v),
            Operand::Const(c) => c.ty(),
        }
    }

    /// Saturated call of a known function in tail position.
    fn try_tail_call(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> bool {
        let (head, args) = spine(e);
        let Some((func, fvs, arity)) = self.known(env, head) else {
            return false;
        };
        if args.len() != arity
            || self.sigs.get(&func).map(|s| s.ret) != Some(fb.f.ret)
            || self.multi.get(&func) != self.multi.get(&fb.f.name)
        {
            return false;
        }
        let Some(ops) = self.call_args(fb, env, &func, &fvs, &args) else {
            return true;
        };
        if self.multi.contains_key(&fb.f.name) {
            self.check_tail_results(fb, &func);
        }
        fb.term(Terminator::TailCall { func, args: ops });
        true
    }

    /// A known function at the head of an application.
    fn known(&self, env: &Env, head: &Expr) -> Option<(String, Vec<Operand>, usize)> {
        match head {
            Expr::Global(g) => match self.tops.get(g) {
                Some(Top::Fun { mir, arity }) => Some((mir.clone(), vec![], *arity)),
                _ => None,
            },
            Expr::Var(i) => match env.get(&i.id) {
                Some(Bound::Known {
                    func, fvs, arity, ..
                }) => {
                    let ops = fvs
                        .iter()
                        .filter_map(|f| match env.get(&f.id) {
                            Some(Bound::Val { op, .. }) => Some(op.clone()),
                            _ => None,
                        })
                        .collect();
                    Some((func.clone(), ops, *arity))
                }
                _ => None,
            },
            Expr::Cast(x, _) => self.known(env, x),
            _ => None,
        }
    }

    /// Lowers the arguments of a direct call (native representations).
    fn call_args(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        func: &str,
        fvs: &[Operand],
        args: &[&'p Expr],
    ) -> Option<Vec<Operand>> {
        let sig = self.sigs.get(func).cloned()?;
        let mut ops: Vec<Operand> = fvs.to_vec();
        for (i, a) in args.iter().enumerate() {
            let r = sig.params.get(fvs.len() + i).copied().unwrap_or(Ty::Ptr);
            let o = if r == Ty::Ptr {
                let (o, evaluated) = self.lazy_judged(fb, env, a)?;
                if fvs.is_empty() {
                    self.check_param_fact(func, i, evaluated, a);
                }
                o
            } else {
                self.whnf(fb, env, a)?
            };
            ops.push(o);
        }
        Some(ops)
    }

    // ---- the guard on the facts of `ww` (BUG-0339) ----
    //
    // Where the lowering skips a `force` because of a fact, and the check:
    // - The parameters of a top-level function (`Pending::whnf`): every
    //   saturated direct call lowers its arguments in `call_args`
    //   (`app_spine`, the tail calls of `try_tail_call`, the calls taken
    //   apart by `case_multi` and `join_into`; more arguments than
    //   parameters are applied to the result afterwards, without facts),
    //   which checks each one (`check_param_fact`). A self tail call that
    //   a later pass turns into a loop passes the same operands, checked
    //   at its `tailcall`. A call with fewer arguments, or the function
    //   used as a value, makes a closure (`pap`), whose caller passes
    //   anything: `check_no_closure` requires no fact then. The analyses
    //   count the parameters (`lam_chain`) and take the calls apart
    //   (`spine`) with the same functions as the lowering,
    //   `ww::value_params` and `ww::value_spine`, through every `Λ` and
    //   type application: their facts have the length of the parameters
    //   here (the lowering drops facts of another length, unchecked, while
    //   the analysis would have used them in the body), and a call is
    //   saturated, partial or over-saturated for both alike (`f a @T b`
    //   of `λx. Λb. λy.` is saturated, `f a` a closure).
    // - The results of a function returning an unboxed tuple (`LetMulti`
    //   in `case_multi`, through `result_facts`): each return is a
    //   `retmulti` in `tail`, checked field by field
    //   (`check_result_fact`), or a tail call of a function with the same
    //   results, whose facts must cover the caller's
    //   (`check_tail_results`).
    // - The parameters of the functions that C or the runtime calls: the
    //   callback handlers and the exported functions
    //   (`Program::callback_handlers`) and the uncaught-exception hook.
    //   No Core call or `pap` of theirs passes their arguments, so no
    //   check above sees them: `check_entry_facts` checks their facts once
    //   in `run`, where they are computed, and requires none.
    // Paths that use no fact, so need no check: the parameters of lifted
    // local functions, lambdas, thunks and wrappers (`whnf: vec![]`; their
    // captured variables carry the judgment of where they were captured);
    // the fields of a call taken apart in `join_into` (only the unboxed
    // ones count evaluated) and the parameters of the join blocks of
    // `join_case` (`joins`: the lowering's own judgment of every jump,
    // `Lowerer::evaluated`); the join block of a `case` in a value
    // position (every alternative jumps with a value lowered by `whnf`).

    /// The guard on the functions that C or the runtime calls (BUG-0339):
    /// the callback handlers and the exported functions
    /// (`Program::callback_handlers`) and the uncaught-exception hook get
    /// their arguments as they are, maybe thunks (08-ffi.md §7.2,
    /// 05-runtime.md §6.5), and never from a Core call or a `pap`, where
    /// the other checks are: so they are checked once here, right after
    /// the facts are computed, and any parameter fact of theirs is an
    /// internal error in every build. One unit of work per function
    /// checked, in constant time (the analyses give them all false).
    fn check_entry_facts(&mut self, evaluated: &HashMap<String, Vec<bool>>) {
        if !self.guard {
            return;
        }
        let p = self.p;
        for h in p.callback_handlers().chain(p.uncaught_hook.as_deref()) {
            self.count(1);
            let Some(i) = evaluated.get(h).and_then(|v| v.iter().position(|f| *f)) else {
                continue;
            };
            let name = p
                .bind(h)
                .and_then(|b| {
                    core::ww::value_params(&b.expr)
                        .0
                        .get(i)
                        .map(|x| x.id.name.clone())
                })
                .unwrap_or_default();
            self.error(format!(
                "ICE: the analysis says every call passes parameter {i} (`{name}`) of `{h}` \
                 evaluated, but C or the runtime calls `{h}` with its arguments as they are, \
                 maybe thunks"
            ));
        }
    }

    /// The guard at a saturated call of top-level function `func`: when
    /// the facts say that every call passes parameter `i` evaluated (so
    /// that `func` uses it without `force`), the argument `a` must be
    /// evaluated by the lowering's own judgment at this call (`evaluated`,
    /// from [`Lowerer::lazy_judged`]); otherwise `func` would read a thunk
    /// as a value. An internal error in every build.
    fn check_param_fact(&mut self, func: &str, i: usize, evaluated: bool, a: &Expr) {
        if !self.guard {
            return;
        }
        self.count(1);
        if evaluated {
            return;
        }
        let Some((facts, names)) = self.param_facts.get(func) else {
            return;
        };
        if facts.get(i) != Some(&true) {
            return;
        }
        let name = names.get(i).cloned().unwrap_or_default();
        self.error(format!(
            "ICE: Core → MIR passes parameter {i} (`{name}`) of `{func}` a value that may \
             be a thunk ({}), but the analysis says every call passes it evaluated",
            shape(a)
        ));
    }

    /// The guard where a top-level function becomes a closure (used as a
    /// value or partially applied): whoever applies the closure passes
    /// its arguments as they are, maybe thunks, so no parameter of it may
    /// be trusted evaluated. The analyses give such a function no
    /// parameter facts (`whnf_params` clears them at any use other than a
    /// saturated call). An internal error in every build.
    fn check_no_closure(&mut self, func: &str) {
        if !self.guard {
            return;
        }
        self.count(1);
        let Some((facts, names)) = self.param_facts.get(func) else {
            return;
        };
        let Some(i) = facts.iter().position(|f| *f) else {
            return;
        };
        let name = names.get(i).cloned().unwrap_or_default();
        self.error(format!(
            "ICE: Core → MIR makes a closure of `{func}`, but the analysis says every \
             call passes its parameter {i} (`{name}`) evaluated"
        ));
    }

    /// The facts of the results of `func` (all unknown when it has none):
    /// the only source of the fields a caller binds evaluated where it
    /// takes the call apart (`LetMulti` in `case_multi`; `join_into`'s
    /// calls and `join_case`'s branches use only the lowering's own
    /// judgment), and what the guard checks at `func`'s returns.
    fn result_facts(&self, func: &str) -> &[bool] {
        self.multi_whnf.get(func).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The guard at a return of an unboxed tuple from the function being
    /// lowered (`fb`): when the facts say that every return gives field
    /// `i` evaluated, field `i` (`a`) must be evaluated by the lowering's
    /// own judgment (`evaluated`); otherwise a caller would read a thunk
    /// as a value. An internal error in every build.
    fn check_result_fact(&mut self, fb: &Fb, i: usize, evaluated: bool, a: &Expr) {
        if !self.guard {
            return;
        }
        self.count(1);
        if evaluated || self.result_facts(&fb.f.name).get(i) != Some(&true) {
            return;
        }
        self.error(format!(
            "ICE: Core → MIR returns field {i} of the unboxed tuple of `{}` as a value that \
             may be a thunk ({}), but the analysis says every return gives it evaluated",
            fb.f.name,
            shape(a)
        ));
    }

    /// The guard at a tail call of `func` from the function being lowered
    /// (`fb`), both returning unboxed tuples: the callee's results are the
    /// caller's, so every result the caller's facts call evaluated must
    /// be evaluated in the callee's facts too. An internal error in every
    /// build.
    fn check_tail_results(&mut self, fb: &Fb, func: &str) {
        if !self.guard {
            return;
        }
        let mine = self.result_facts(&fb.f.name);
        let theirs = self.result_facts(func);
        self.count(mine.len());
        let Some(i) = (0..mine.len()).find(|&i| mine[i] && theirs.get(i) != Some(&true)) else {
            return;
        };
        self.error(format!(
            "ICE: `{}` returns the results of its tail call of `{func}`, whose field {i} the \
             analysis does not call evaluated, but says every return of `{}` gives it evaluated",
            fb.f.name, fb.f.name
        ));
    }

    /// Lowers `e` for a lazy position: atoms and values directly, other
    /// boxed expressions as thunks, unboxed expressions eagerly.
    fn lazy(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<Operand> {
        self.lazy_judged(fb, env, e).map(|(o, _)| o)
    }

    /// [`Lowerer::lazy`], and whether the operand is evaluated by the
    /// lowering's own judgment (BUG-0339): a value it built or took in
    /// WHNF, not a thunk, an unevaluated CAF or a variable that may be
    /// either. The guard compares it with the facts of the analyses.
    fn lazy_judged(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<(Operand, bool)> {
        match e {
            Expr::Var(i) => match env.get(&i.id).cloned() {
                Some(Bound::Val { op, whnf, .. }) => {
                    let evaluated =
                        whnf || matches!(op, Operand::Const(_)) || self.op_ty(fb, &op) != Ty::Ptr;
                    Some((op, evaluated))
                }
                Some(Bound::Known { .. }) => self.closure_of(fb, env, e).map(|o| (o, true)),
                None => {
                    self.error(format!("ICE: unbound variable `{}` in Core → MIR", i.name));
                    Some((Operand::Const(Const::Int(0, Ty::Ptr)), true))
                }
            },
            Expr::Global(g) if matches!(self.tops.get(g), Some(Top::Caf { .. })) => {
                // The CAF itself (evaluated on first use). A static
                // constant is a static constructor object, which its users
                // count as evaluated (`builds_value`, and the parameters of
                // `whnf_params`): it is used without `force` as in `whnf`,
                // and the verifier checks that it is one (BUG-0339).
                let Some(Top::Caf { global }) = self.tops.get(g).cloned() else {
                    unreachable!()
                };
                let st = self.values.is_static(&global);
                if st {
                    self.m.unforced.insert(global.clone());
                }
                Some((
                    Operand::Var(fb.let_("caf", Ty::Ptr, Rhs::Global(global))),
                    st,
                ))
            }
            Expr::Lit(_) | Expr::Lam(..) | Expr::Global(_) => {
                self.whnf(fb, env, e).map(|o| (o, true))
            }
            Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) => {
                self.lazy_judged(fb, env, x)
            }
            Expr::Con(c, _, args) if self.is_newtype_ctor(c) => self.lazy_judged(fb, env, &args[0]),
            Expr::Con(..) if self.builds_value(env, e) => self.whnf(fb, env, e).map(|o| (o, true)),
            _ => {
                let mut extra = HashMap::new();
                let t = self.type_of(env, &mut extra, e);
                if self.rep(&t) != Ty::Ptr {
                    return self.whnf(fb, env, e).map(|o| (o, true));
                }
                Some((self.thunk(fb, env, e), false))
            }
        }
    }

    /// Whether `lazy` lowers `e` to an evaluated value (not a thunk or an
    /// unevaluated CAF): the one judgment of values of Core
    /// ([`core::value::Values::value`], BUG-0339). A constructor in a lazy
    /// position is built right away only then: building it evaluates its
    /// strict fields, which nothing has demanded yet, so they must be
    /// values or total operations on values (BUG-0014). A variable counts
    /// when it is known to be evaluated (BUG-0020): a parameter or a
    /// captured variable may be a thunk that nothing has demanded yet; a
    /// global when it is a function or a static constant.
    fn builds_value(&self, env: &Env, e: &Expr) -> bool {
        self.count(1);
        self.values.value(e, &|x: &Id| var_whnf(env, x))
    }

    fn is_newtype_ctor(&self, c: &str) -> bool {
        self.p.ctor(c).is_some_and(|(d, _)| d.newtype)
    }

    fn thunk(&mut self, fb: &mut Fb, env: &Env, e: &'p Expr) -> Operand {
        let fvs = self.free_vars(env, e);
        let (new_env, caps, ops) = self.lifted_env(env, &fvs);
        let name = self.fresh_name(&fb.f.name.clone(), "thk");
        let params: Vec<Ty> = caps.iter().map(|(_, t, _)| self.rep(t)).collect();
        self.sigs.insert(
            name.clone(),
            Sig {
                params,
                ret: Ty::Ptr,
            },
        );
        self.pending.push(Pending {
            name: name.clone(),
            env: new_env,
            fvs: caps,
            params: vec![],
            body: e,
            closure: false,
            whnf: vec![],
        });
        Operand::Var(fb.let_(
            "thk",
            Ty::Ptr,
            Rhs::MkThunk {
                func: name,
                args: ops,
            },
        ))
    }

    /// Lowers `e` to a value in WHNF; `None` if it diverges.
    fn whnf(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<Operand> {
        match e {
            Expr::Var(i) => match env.get(&i.id).cloned() {
                Some(Bound::Val { op, whnf, .. }) => {
                    if whnf {
                        Some(op)
                    } else {
                        let v = self.force(fb, op);
                        // Later uses see the evaluated value.
                        env.update(i.id, |b| {
                            if let Bound::Val { op, whnf, .. } = b {
                                *op = v.clone();
                                *whnf = true;
                            }
                        });
                        Some(v)
                    }
                }
                Some(Bound::Known { .. }) => self.closure_of(fb, env, e),
                None => {
                    self.error(format!("ICE: unbound variable `{}` in Core → MIR", i.name));
                    Some(Operand::Const(Const::Int(0, Ty::I64)))
                }
            },
            Expr::Global(g) => match self.tops.get(g).cloned() {
                Some(Top::Fun { .. }) => self.closure_of(fb, env, e),
                Some(Top::Caf { global }) => {
                    // A static constructor object is evaluated (BUG-0339):
                    // the init of a static constant whose strict fields are
                    // such globals stays one too.
                    let st = self.values.is_static(&global);
                    if st {
                        self.m.unforced.insert(global.clone());
                    }
                    let t = fb.let_("caf", Ty::Ptr, Rhs::Global(global));
                    if st {
                        return Some(Operand::Var(t));
                    }
                    Some(Operand::Var(fb.let_("ev", Ty::Ptr, Rhs::Force(t))))
                }
                Some(Top::Const { mir }) => {
                    let r = self.sigs[&mir].ret;
                    Some(Operand::Var(fb.let_(
                        "k",
                        r,
                        Rhs::Call {
                            func: mir,
                            args: vec![],
                        },
                    )))
                }
                None => {
                    self.error(format!("ICE: unknown global `{g}`"));
                    None
                }
            },
            Expr::Lit(l) => Some(match l {
                Lit::Int(n) => Operand::Const(Const::Int(*n, Ty::I64)),
                Lit::Double(x) => Operand::Const(Const::Float(*x)),
                Lit::Str(s) => Operand::Const(Const::Str(s.clone())),
                Lit::Unit => Operand::Const(Const::Int(0, Ty::I64)),
            }),
            Expr::Con(c, _, args) => {
                if self.is_newtype_ctor(c) {
                    return self.whnf(fb, env, &args[0]);
                }
                let Some((cr, strict)) = self.ctors.get(c).cloned() else {
                    self.error(format!("ICE: unknown constructor `{c}`"));
                    return None;
                };
                let mut ops = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let o = if strict.get(i) == Some(&true) {
                        self.whnf(fb, env, a)?
                    } else {
                        self.lazy(fb, env, a)?
                    };
                    ops.push(o);
                }
                Some(Operand::Var(fb.let_(
                    "con",
                    Ty::Ptr,
                    Rhs::Alloc {
                        ctor: cr,
                        args: ops,
                        reuse: None,
                    },
                )))
            }
            Expr::Lam(..) => Some(self.lambda_closure(fb, env, e)),
            Expr::TyLam(_, _, x) | Expr::Cast(x, _) => self.whnf(fb, env, x),
            Expr::App(..) | Expr::TyApp(..) => self.app(fb, env, e),
            Expr::Let(..) | Expr::LetStrict(..) => {
                let body = self.let_(fb, env, e)?;
                self.whnf(fb, env, body)
            }
            Expr::Case(s, b, res, alts) => self.case(fb, env, s, b, res, alts, Mode::Value),
            Expr::Prim(op @ (PrimOp::Raise | PrimOp::RaiseIO), _, args) => {
                self.raise(fb, env, *op, args)
            }
            Expr::Prim(PrimOp::Catch, ts, args) => self.catch(fb, env, ts, args),
            Expr::Prim(op, _, args) => self.prim(fb, env, *op, args),
            Expr::Extern(f, args) => {
                let decl = self.m.extern_decl(f).cloned()?;
                let mut ops = Vec::new();
                for a in args {
                    ops.push(self.whnf(fb, env, a)?);
                }
                match decl.ret {
                    None => {
                        fb.emit(Instr::Let {
                            var: None,
                            rhs: Rhs::Extern {
                                func: f.clone(),
                                args: ops,
                            },
                        });
                        Some(Operand::Const(Const::Int(0, Ty::I64)))
                    }
                    Some(r) => Some(Operand::Var(fb.let_(
                        "ext",
                        r,
                        Rhs::Extern {
                            func: f.clone(),
                            args: ops,
                        },
                    ))),
                }
            }
            Expr::Panic(m, _) => {
                fb.term(if m == core::expr::UNREACHABLE {
                    Terminator::Unreachable
                } else {
                    Terminator::Panic(m.clone())
                });
                None
            }
        }
    }

    /// `raise (T) e` and `raise_io (T) e w` (06-ir.md §1.8): throws `e`
    /// unevaluated (MIR `raise`). The token of `raise_io` is evaluated, as
    /// every unboxed value, and then not used: both are the same in MIR.
    fn raise(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        op: PrimOp,
        args: &'p [Expr],
    ) -> Option<Operand> {
        let e = match (op, args) {
            (PrimOp::Raise, [e]) => e,
            (PrimOp::RaiseIO, [e, w]) => {
                self.whnf(fb, env, w)?;
                e
            }
            _ => {
                self.error(format!("ICE: wrong arguments of `{}`", op.name()));
                return None;
            }
        };
        let x = self.lazy(fb, env, e)?;
        let x = self.as_var(fb, x);
        fb.term(Terminator::Raise(x));
        None
    }

    /// `catch (T) act h w` (06-ir.md §1.8): `let (st, v) = catch apply
    /// act(w)`, then `v` (status 0) or `apply h(v, w)` (status 1). The
    /// action is applied unevaluated: the application evaluates it inside
    /// the `catch`. The handler is built only when an exception came.
    fn catch(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        ts: &[Type],
        args: &'p [Expr],
    ) -> Option<Operand> {
        let ([t], [act, h, w]) = (ts, args) else {
            self.error("ICE: `catch` takes one type and three arguments");
            return None;
        };
        let act = self.lazy(fb, env, act)?;
        let act = self.as_var(fb, act);
        let w0 = self.whnf(fb, env, w)?;
        let wr = self.op_ty(fb, &w0);
        let tok = self.box_val(fb, w0.clone(), wr);
        let st = fb.f.fresh_var("st", Ty::I64);
        let v = fb.f.fresh_var("caught", Ty::Ptr);
        fb.emit(Instr::Catch {
            vars: [st, v],
            clo: act,
            args: vec![tok],
        });
        let r = self.rep(t);
        let join = fb.block("join");
        let res = fb.f.fresh_var("res", r);
        fb.f.blocks[join.0 as usize].params.push(res);
        let ok = fb.block("returned");
        let raised = fb.block("raised");
        fb.term(Terminator::Switch {
            scrut: st,
            arms: vec![(ir::Case::Int(0), ok)],
            default: Some(raised),
        });
        let unboxed = |this: &mut Self, fb: &mut Fb, x: Var| {
            if r == Ty::Ptr {
                Operand::Var(x)
            } else {
                this.unbox(fb, Operand::Var(x), r)
            }
        };
        fb.switch_to(ok);
        let x = unboxed(self, fb, v);
        fb.term(Terminator::Jump(join, vec![x]));
        fb.switch_to(raised);
        // The handler's bindings stay in it (BUG-0193: undone, not copied).
        let mark = env.scope();
        let hv = self.lazy(fb, env, h);
        let undone = env.restore(mark);
        self.count(undone);
        // (A handler that diverges while being built has ended its block.)
        if let Some(hv) = hv {
            let hv = self.as_var(fb, hv);
            let tok1 = self.box_val(fb, w0, wr);
            let y = fb.let_(
                "handled",
                Ty::Ptr,
                Rhs::Apply {
                    clo: hv,
                    args: vec![Operand::Var(v), tok1],
                },
            );
            let y = unboxed(self, fb, y);
            fb.term(Terminator::Jump(join, vec![y]));
        }
        fb.switch_to(join);
        Some(Operand::Var(res))
    }

    fn prim(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        op: PrimOp,
        args: &'p [Expr],
    ) -> Option<Operand> {
        use ir::Prim as P;
        let mp = match op {
            PrimOp::Raise | PrimOp::RaiseIO => return self.raise(fb, env, op, args),
            PrimOp::Catch => {
                self.error("ICE: `catch` without its type argument");
                return None;
            }
            PrimOp::Cleanup => {
                // `opt::resolve_cleanups` replaces it first (06-ir.md §1.8).
                self.error("ICE: `cleanup` reached Core → MIR (`resolve_cleanups` did not run)");
                return None;
            }
            PrimOp::Add => P::Add,
            PrimOp::Sub => P::Sub,
            PrimOp::Mul => P::Mul,
            PrimOp::Quot => P::Div,
            PrimOp::Rem => P::Rem,
            PrimOp::QuotNz => P::DivNz,
            PrimOp::RemNz => P::RemNz,
            PrimOp::ArrayGetUnchecked => P::ArrayGetUnchecked,
            PrimOp::ArraySetUnchecked => P::ArraySetUnchecked,
            PrimOp::BytesGetUnchecked => P::BytesGetUnchecked,
            PrimOp::BytesGet64Unchecked => P::BytesGetI64Unchecked,
            PrimOp::BytesSet64Unchecked => P::BytesSetI64Unchecked,
            PrimOp::BytesGetFUnchecked => P::BytesGetF64Unchecked,
            PrimOp::BytesSetFUnchecked => P::BytesSetF64Unchecked,
            PrimOp::Neg => P::Neg,
            PrimOp::And => P::And,
            PrimOp::Or => P::Or,
            PrimOp::Xor => P::Xor,
            PrimOp::Shl => P::Shl,
            PrimOp::Shr => P::Shr,
            PrimOp::Eq => P::Eq,
            PrimOp::Ne => P::Ne,
            PrimOp::Lt => P::Lt,
            PrimOp::Le => P::Le,
            PrimOp::Gt => P::Gt,
            PrimOp::Ge => P::Ge,
            PrimOp::FAdd => P::FAdd,
            PrimOp::FSub => P::FSub,
            PrimOp::FMul => P::FMul,
            PrimOp::FDiv => P::FDiv,
            PrimOp::FNeg => P::FNeg,
            PrimOp::FEq => P::FEq,
            PrimOp::FLt => P::FLt,
            PrimOp::FLe => P::FLe,
            PrimOp::IntToDouble => P::I64ToF64,
            PrimOp::DoubleToInt => P::F64ToI64,
            PrimOp::BytesNew => P::BytesNew,
            PrimOp::BytesLen => P::BytesLen,
            PrimOp::BytesGet => P::BytesGet,
            PrimOp::BytesSet => P::BytesSet,
            PrimOp::ArrayNew => P::ArrayNew,
            PrimOp::ArrayLen => P::ArrayLen,
            PrimOp::ArrayGet => P::ArrayGet,
            PrimOp::ArraySet => P::ArraySet,
            PrimOp::ArrayUnique => P::ArrayUnique,
            PrimOp::BytesGet64 => P::BytesGetI64,
            PrimOp::BytesSet64 => P::BytesSetI64,
            PrimOp::BytesGetF => P::BytesGetF64,
            PrimOp::BytesSetF => P::BytesSetF64,
            PrimOp::BytesUnique => P::BytesUnique,
            PrimOp::BytesResize => P::BytesResize,
            PrimOp::ArraySetShared => P::ArraySetShared,
            PrimOp::BytesSet64Shared => P::BytesSetI64Shared,
            PrimOp::BytesSetFShared => P::BytesSetF64Shared,
            PrimOp::PtrEq => P::PtrEq,
        };
        let mut ops = Vec::new();
        for (i, a) in args.iter().enumerate() {
            // Array elements are stored lazily, unless the arrays of the
            // program hold values (ADR-107): then they are evaluated first.
            let lazy_elem = !self.p.strict_arrays
                && matches!(
                    (op, i),
                    (PrimOp::ArrayNew, 1)
                        | (
                            PrimOp::ArraySet | PrimOp::ArraySetShared | PrimOp::ArraySetUnchecked,
                            2
                        )
                );
            ops.push(if lazy_elem {
                self.lazy(fb, env, a)?
            } else {
                self.whnf(fb, env, a)?
            });
        }
        let r = mp.signature().1;
        let v = fb.let_("p", r, Rhs::Prim(mp, ops));
        if matches!(op, PrimOp::ArrayGet | PrimOp::ArrayGetUnchecked) && !self.p.strict_arrays {
            // Elements may be thunks.
            return Some(self.force(fb, Operand::Var(v)));
        }
        Some(Operand::Var(v))
    }

    /// Processes the bindings of a `let` / `let!` / `letrec` and returns
    /// the body (`None` if a strict right-hand side diverges).
    fn let_(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<&'p Expr> {
        match e {
            Expr::LetStrict(b, rhs, body) => {
                let v = self.whnf(fb, env, rhs)?;
                env.insert(
                    b.id.id,
                    Bound::Val {
                        op: v,
                        ty: b.ty.clone(),
                        whnf: true,
                    },
                );
                Some(body)
            }
            Expr::Let(Bind::NonRec(b, rhs), body) => {
                // A variable, maybe under newtype constructors (FEAT-0066).
                let mut atom = &**rhs;
                while let Expr::Con(c, _, args) = atom
                    && self.is_newtype_ctor(c)
                {
                    atom = &args[0];
                }
                let atomic = matches!(atom, Expr::Var(_));
                let v = self.lazy(fb, env, rhs)?;
                let whnf = if atomic {
                    match atom {
                        Expr::Var(i) => {
                            matches!(env.get(&i.id), Some(Bound::Val { whnf: true, .. }))
                        }
                        _ => false,
                    }
                } else {
                    // Values are built eagerly; other boxed rhs are thunks.
                    self.op_ty(fb, &v) != Ty::Ptr
                        || matches!(&v, Operand::Const(_))
                        || self.builds_value(env, rhs)
                };
                env.insert(
                    b.id.id,
                    Bound::Val {
                        op: v,
                        ty: b.ty.clone(),
                        whnf,
                    },
                );
                Some(body)
            }
            Expr::Let(Bind::Rec(bs), body) => {
                self.letrec(fb, env, bs);
                Some(body)
            }
            _ => Some(e),
        }
    }

    fn letrec(&mut self, fb: &mut Fb, env: &mut Env, bs: &'p [(core::Binder, Expr)]) {
        if bs.iter().any(|(_, rhs)| lam_chain(rhs).0.is_empty()) {
            self.letrec_values(fb, env, bs);
            return;
        }
        // Free variables of the whole group (excluding the group itself).
        let group: HashSet<u32> = bs.iter().map(|(b, _)| b.id.id).collect();
        let mut fvs: Vec<Id> = Vec::new();
        for (_, rhs) in bs {
            for v in self.free_vars(env, rhs) {
                if !group.contains(&v.id) && !fvs.contains(&v) {
                    fvs.push(v);
                }
            }
        }
        let base = fb.f.name.clone();
        let mut names = Vec::new();
        for (b, rhs) in bs {
            let name = self.fresh_name(&base, &b.id.name);
            let (params, _) = lam_chain(rhs);
            env.insert(
                b.id.id,
                Bound::Known {
                    func: name.clone(),
                    fvs: fvs.clone(),
                    arity: params.len(),
                    ty: b.ty.clone(),
                },
            );
            names.push(name);
        }
        let (new_env, caps, _) = self.lifted_env(env, &fvs);
        let fv_tys: Vec<Ty> = caps.iter().map(|(_, t, _)| self.rep(t)).collect();
        // Known entries must only capture what is passed.
        let cap_ids: Vec<Id> = caps.iter().map(|(i, _, _)| i.clone()).collect();
        for (b, _) in bs {
            env.update(b.id.id, |bd| {
                if let Bound::Known { fvs, .. } = bd {
                    *fvs = cap_ids.clone();
                }
            });
        }
        let mut new_env = new_env;
        for (b, _) in bs {
            // Bound above: a missing binder is an internal error, as the
            // old indexing (`env[&id]`) reported it.
            let bd = env
                .get(&b.id.id)
                .expect("internal compiler error: a letrec binder is not in scope");
            new_env.insert(b.id.id, bd.clone());
        }
        for ((b, rhs), name) in bs.iter().zip(names) {
            let (params, body) = lam_chain(rhs);
            let mut ps = fv_tys.clone();
            ps.extend(params.iter().map(|x| self.rep(&x.ty)));
            let ret = self.rep(&self.result_type(&b.ty, params.len()));
            self.sigs.insert(name.clone(), Sig { params: ps, ret });
            self.pending.push(Pending {
                name,
                env: new_env.clone(),
                fvs: caps.clone(),
                params,
                body,
                closure: false,
                whnf: vec![],
            });
        }
    }

    /// A recursive group with value bindings (knot-tying, e.g.
    /// `let xs = 1 : xs`; 04-memory-model.md §5, FEAT-0126): every member
    /// becomes a thunk. The thunks are allocated with placeholders for the
    /// members they capture, which `thunk_init` then fills in, and are
    /// recorded as roots of the cycle collector.
    fn letrec_values(&mut self, fb: &mut Fb, env: &mut Env, bs: &'p [(core::Binder, Expr)]) {
        for (b, _) in bs {
            if self.rep(&b.ty) != Ty::Ptr {
                self.error(format!(
                    "recursive binding `{}` of an unboxed type is not supported",
                    b.id.name
                ));
                return;
            }
        }
        let group: HashSet<u32> = bs.iter().map(|(b, _)| b.id.id).collect();
        // Placeholder variables (never defined) stand for the members while
        // the thunks are built.
        let mut holders: HashMap<Var, usize> = HashMap::new();
        for (j, (b, _)) in bs.iter().enumerate() {
            let v = fb.f.fresh_var(&b.id.name, Ty::Ptr);
            holders.insert(v, j);
            env.insert(
                b.id.id,
                Bound::Val {
                    op: Operand::Var(v),
                    ty: b.ty.clone(),
                    whnf: false,
                },
            );
        }
        let base = fb.f.name.clone();
        let mut thunks = Vec::new();
        let mut inits = Vec::new();
        for (i, (b, rhs)) in bs.iter().enumerate() {
            // Members first: their slots are then preceded by pointers only.
            let mut fvs = self.free_vars(env, rhs);
            fvs.sort_by_key(|f| !group.contains(&f.id));
            let (new_env, caps, mut ops) = self.lifted_env(env, &fvs);
            for (k, op) in ops.iter_mut().enumerate() {
                if let Operand::Var(v) = op
                    && let Some(&j) = holders.get(v)
                {
                    // A static immortal object: nothing to count.
                    *op = Operand::Const(Const::Str(Vec::new()));
                    inits.push((i, k, j));
                }
            }
            let name = self.fresh_name(&base, &b.id.name);
            let params: Vec<Ty> = caps.iter().map(|(_, t, _)| self.rep(t)).collect();
            self.sigs.insert(
                name.clone(),
                Sig {
                    params,
                    ret: Ty::Ptr,
                },
            );
            self.pending.push(Pending {
                name: name.clone(),
                env: new_env,
                fvs: caps,
                params: vec![],
                body: rhs,
                closure: false,
                whnf: vec![],
            });
            thunks.push(fb.let_(
                &b.id.name,
                Ty::Ptr,
                Rhs::MkThunk {
                    func: name,
                    args: ops,
                },
            ));
        }
        for (i, k, j) in inits {
            fb.let_(
                "init",
                Ty::I64,
                Rhs::Prim(
                    ir::Prim::ThunkInit,
                    vec![
                        Operand::Var(thunks[i]),
                        Operand::Const(Const::Int(k as i64, Ty::I64)),
                        Operand::Var(thunks[j]),
                    ],
                ),
            );
        }
        for (t, (b, _)) in thunks.iter().zip(bs) {
            fb.let_(
                "cand",
                Ty::I64,
                Rhs::Prim(ir::Prim::CycleCandidate, vec![Operand::Var(*t)]),
            );
            env.insert(
                b.id.id,
                Bound::Val {
                    op: Operand::Var(*t),
                    ty: b.ty.clone(),
                    whnf: false,
                },
            );
        }
    }

    /// A closure for a lambda expression (closure convention).
    fn lambda_closure(&mut self, fb: &mut Fb, env: &Env, e: &'p Expr) -> Operand {
        let (mut params, mut body) = lam_chain(e);
        if params.len() > ir::MAX_CLOSURE_ARITY {
            // Split: the first 8 parameters return a closure for the rest.
            params.truncate(ir::MAX_CLOSURE_ARITY);
            body = after_lams(e, ir::MAX_CLOSURE_ARITY);
        }
        let fvs = self.free_vars(env, e);
        let (new_env, caps, ops) = self.lifted_env(env, &fvs);
        let name = self.fresh_name(&fb.f.name.clone(), "lam");
        let mut ps: Vec<Ty> = caps.iter().map(|(_, t, _)| self.rep(t)).collect();
        ps.extend(params.iter().map(|_| Ty::Ptr));
        self.sigs.insert(
            name.clone(),
            Sig {
                params: ps,
                ret: Ty::Ptr,
            },
        );
        self.pending.push(Pending {
            name: name.clone(),
            env: new_env,
            fvs: caps,
            params,
            body,
            closure: true,
            whnf: vec![],
        });
        Operand::Var(fb.let_(
            "clo",
            Ty::Ptr,
            Rhs::MkClosure {
                func: name,
                args: ops,
            },
        ))
    }

    /// A closure for a known function used as a value.
    fn closure_of(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<Operand> {
        let (func, fvs, arity) = self.known(env, e)?;
        Some(self.pap(fb, &func, fvs, arity, vec![]))
    }

    /// `mkclosure` of `func` capturing `fvs` and already-evaluated pointer
    /// arguments `given` (closure-convention wrapper when needed).
    fn pap(
        &mut self,
        fb: &mut Fb,
        func: &str,
        fvs: Vec<Operand>,
        arity: usize,
        given: Vec<Operand>,
    ) -> Operand {
        self.check_no_closure(func);
        if arity - given.len() > ir::MAX_CLOSURE_ARITY {
            let target = self.curried(func, fvs.len(), given.len(), arity);
            let mut args = fvs;
            args.extend(given);
            return Operand::Var(fb.let_("clo", Ty::Ptr, Rhs::MkClosure { func: target, args }));
        }
        let sig = self.sigs[func].clone();
        let nfv = fvs.len();
        let native_ok = sig.ret == Ty::Ptr && sig.params[nfv..].iter().all(|t| *t == Ty::Ptr);
        let target = if native_ok {
            func.to_string()
        } else {
            self.wrapper(func, nfv)
        };
        let mut args = fvs;
        args.extend(given);
        Operand::Var(fb.let_("clo", Ty::Ptr, Rhs::MkClosure { func: target, args }))
    }

    /// A closure may take at most [`ir::MAX_CLOSURE_ARITY`] arguments, so a
    /// partial application of `func` leaving more parameters is curried
    /// (BUG-0027): `func$cur<k>(fvs..., given_1..given_k, p_1..p_8)`
    /// returns the closure of `func` for the parameters after `p_8`.
    fn curried(&mut self, func: &str, nfv: usize, ngiven: usize, arity: usize) -> String {
        let name = format!("{func}$cur{ngiven}");
        if self.sigs.contains_key(&name) {
            return name;
        }
        let sig = self.sigs[func].clone();
        let mut ps: Vec<Ty> = sig.params[..nfv].to_vec();
        ps.extend(std::iter::repeat_n(Ty::Ptr, ngiven + ir::MAX_CLOSURE_ARITY));
        // Before the body: it may need this function again (recursion
        // through `pap` stops, each level takes 8 more arguments).
        self.sigs.insert(
            name.clone(),
            Sig {
                params: ps.clone(),
                ret: Ty::Ptr,
            },
        );
        let mut fb = Fb::new(&name, Ty::Ptr);
        let mut vars = Vec::new();
        for (i, t) in ps.iter().enumerate() {
            let v = fb.f.new_var(format!("a{i}"), *t);
            fb.f.params.push(ir::Param {
                var: v,
                own: Own::Owned,
            });
            vars.push(Operand::Var(v));
        }
        let given = vars.split_off(nfv);
        let clo = self.pap(&mut fb, func, vars, arity, given);
        fb.term(Terminator::Ret(clo));
        self.m.funcs.push(fb.f);
        name
    }

    /// `func$clo(fvs..., p1: ptr, ...) -> ptr`: unboxes, calls, boxes.
    fn wrapper(&mut self, func: &str, nfv: usize) -> String {
        if let Some(w) = self.wrappers.get(func) {
            return w.clone();
        }
        let name = format!("{func}$clo");
        self.wrappers.insert(func.to_string(), name.clone());
        let sig = self.sigs[func].clone();
        let mut fb = Fb::new(&name, Ty::Ptr);
        let mut args = Vec::new();
        let mut unbox = Vec::new();
        for (i, t) in sig.params.iter().enumerate() {
            let pty = if i < nfv { *t } else { Ty::Ptr };
            let v = fb.f.new_var(format!("a{i}"), pty);
            fb.f.params.push(ir::Param {
                var: v,
                own: Own::Owned,
            });
            if i >= nfv && *t != Ty::Ptr {
                unbox.push((args.len(), v, *t));
            }
            args.push(Operand::Var(v));
        }
        for (k, v, t) in unbox {
            args[k] = self.unbox(&mut fb, Operand::Var(v), t);
        }
        let r = fb.let_(
            "r",
            sig.ret,
            Rhs::Call {
                func: func.to_string(),
                args,
            },
        );
        let out = if sig.ret != Ty::Ptr {
            self.box_val(&mut fb, Operand::Var(r), sig.ret)
        } else {
            Operand::Var(r)
        };
        fb.term(Terminator::Ret(out));
        let mut ps: Vec<Ty> = sig.params[..nfv].to_vec();
        ps.extend(std::iter::repeat_n(Ty::Ptr, sig.params.len() - nfv));
        self.sigs.insert(
            name.clone(),
            Sig {
                params: ps,
                ret: Ty::Ptr,
            },
        );
        self.m.funcs.push(fb.f);
        name
    }

    fn app(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr) -> Option<Operand> {
        let (head, args) = spine(e);
        self.app_spine(fb, env, e, head, args)
    }

    /// `head args`, where `e` is an expression of the same type: the
    /// application itself or one it beta-reduces to. Beta-redexes build
    /// no new expressions, so the bodies of the functions they become are
    /// subexpressions of the program (BUG-0070).
    fn app_spine(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        e: &'p Expr,
        head: &'p Expr,
        args: Vec<&'p Expr>,
    ) -> Option<Operand> {
        if args.is_empty() {
            // Only type applications.
            return self.whnf(fb, env, head);
        }
        // Beta-redex: bind the parameters.
        if let Expr::Lam(..) = strip_tylams(head) {
            let (params, _) = lam_chain(head);
            let n = params.len().min(args.len());
            for (b, a) in params.iter().zip(&args).take(n) {
                let v = if self.rep(&b.ty) == Ty::Ptr {
                    self.lazy(fb, env, a)?
                } else {
                    self.whnf(fb, env, a)?
                };
                let whnf = self.op_ty(fb, &v) != Ty::Ptr;
                env.insert(
                    b.id.id,
                    Bound::Val {
                        op: v,
                        ty: b.ty.clone(),
                        whnf,
                    },
                );
            }
            // The lambda of the other parameters, or the body.
            let inner = after_lams(head, n);
            if n == args.len() {
                return self.whnf(fb, env, inner);
            }
            // More arguments than parameters: the body applied to the rest.
            let (head, mut rest) = spine(inner);
            rest.extend_from_slice(&args[n..]);
            return self.app_spine(fb, env, e, head, rest);
        }
        let mut extra = HashMap::new();
        let result_ty = self.type_of(env, &mut extra, e);
        if let Some((func, fvs, arity)) = self.known(env, head) {
            if args.len() < arity {
                let mut given = Vec::new();
                let sig = self.sigs[&func].clone();
                for (i, a) in args.iter().enumerate() {
                    let r = sig.params[fvs.len() + i];
                    let o = if r == Ty::Ptr {
                        self.lazy(fb, env, a)?
                    } else {
                        let v = self.whnf(fb, env, a)?;
                        self.box_val(fb, v, r)
                    };
                    given.push(o);
                }
                return Some(self.pap(fb, &func, fvs, arity, given));
            }
            let ops = self.call_args(fb, env, &func, &fvs, &args[..arity])?;
            let ret = self.sigs[&func].ret;
            let r = fb.let_("r", ret, Rhs::Call { func, args: ops });
            if args.len() == arity {
                return Some(Operand::Var(r));
            }
            return self.apply_rest(fb, env, Operand::Var(r), &args[arity..], &result_ty);
        }
        let f = self.whnf(fb, env, head)?;
        self.apply_rest(fb, env, f, &args, &result_ty)
    }

    /// Applies closure `f` to `args` (boxed) and unboxes the result if needed.
    fn apply_rest(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        f: Operand,
        args: &[&'p Expr],
        result_ty: &Type,
    ) -> Option<Operand> {
        let mut ops = Vec::new();
        for a in args {
            let mut extra = HashMap::new();
            let t = self.type_of(env, &mut extra, a);
            let r = self.rep(&t);
            let o = if r == Ty::Ptr {
                self.lazy(fb, env, a)?
            } else {
                let v = self.whnf(fb, env, a)?;
                self.box_val(fb, v, r)
            };
            ops.push(o);
        }
        let mut clo = self.as_var(fb, f);
        let mut rest = ops.as_slice();
        loop {
            let n = rest.len().min(ir::MAX_CLOSURE_ARITY);
            let r = fb.let_(
                "ap",
                Ty::Ptr,
                Rhs::Apply {
                    clo,
                    args: rest[..n].to_vec(),
                },
            );
            rest = &rest[n..];
            clo = r;
            if rest.is_empty() {
                break;
            }
        }
        let r = self.rep(result_ty);
        if r != Ty::Ptr {
            return Some(self.unbox(fb, Operand::Var(clo), r));
        }
        Some(Operand::Var(clo))
    }

    #[allow(clippy::too_many_arguments)]
    /// `case f args of UTup<n> x̄ -> rhs`: a call with several results.
    fn case_multi(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        scrut: &'p Expr,
        bs: &[core::Binder],
        rhs: &'p Expr,
        mode: Mode,
    ) -> Option<Operand> {
        // Bindings evaluated before the call (Core Lint allows them).
        let mut scrut = scrut;
        while matches!(scrut, Expr::Let(..) | Expr::LetStrict(..)) {
            scrut = self.let_(fb, env, scrut)?;
        }
        let (head, args) = spine(scrut);
        let known = self
            .known(env, head)
            .filter(|(f, _, a)| *a == args.len() && self.multi.contains_key(f));
        let Some((func, fvs, _)) = known else {
            // Branches returning the tuple (FEAT-1009).
            if !self.join_case(fb, env, scrut, bs) {
                return None;
            }
            return self.after_multi(fb, env, rhs, mode);
        };
        let ops = self.call_args(fb, env, &func, &fvs, &args)?;
        let rs = self.multi[&func].clone();
        let known = self.result_facts(&func).to_vec();
        let vars: Vec<Var> = bs
            .iter()
            .zip(&rs)
            .map(|(b, r)| fb.f.new_var(b.id.name.clone(), *r))
            .collect();
        fb.emit(Instr::LetMulti {
            vars: vars.clone(),
            func,
            args: ops,
        });
        for (i, ((b, v), r)) in bs.iter().zip(vars).zip(rs).enumerate() {
            env.insert(
                b.id.id,
                Bound::Val {
                    op: Operand::Var(v),
                    ty: b.ty.clone(),
                    whnf: r != Ty::Ptr || known.get(i) == Some(&true),
                },
            );
        }
        self.after_multi(fb, env, rhs, mode)
    }

    /// The alternative of a case that took an unboxed tuple apart.
    fn after_multi(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        rhs: &'p Expr,
        mode: Mode,
    ) -> Option<Operand> {
        match mode {
            Mode::Tail(boxed) => {
                self.tail(fb, env, rhs, boxed);
                None
            }
            Mode::Value => self.whnf(fb, env, rhs),
            Mode::Join(j) => {
                self.join_into(fb, env, rhs, j);
                None
            }
        }
    }

    /// Lowers `scrut`, branches that return an unboxed tuple (FEAT-1009),
    /// as jumps to a new join block whose parameters are the fields, bound
    /// to `bs` there; false when no branch reaches it.
    fn join_case(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        scrut: &'p Expr,
        bs: &[core::Binder],
    ) -> bool {
        let j = fb.block("join");
        let params: Vec<Var> = bs
            .iter()
            .map(|b| {
                let r = self.rep(&b.ty);
                fb.f.fresh_var(&b.id.name, r)
            })
            .collect();
        fb.f.blocks[j.0 as usize]
            .params
            .extend(params.iter().copied());
        self.joins.insert(j.0, vec![true; bs.len()]);
        // The branches' bindings stay in them (BUG-0193: undone, not copied).
        let mark = env.scope();
        self.join_into(fb, env, scrut, j);
        let undone = env.restore(mark);
        self.count(undone);
        // The lowering's own judgment of every jump, no fact of the
        // analyses: nothing for the guard to check here (BUG-0339).
        // `join_into` judges each boxed field it jumps with by
        // `lazy_judged`, the judgment `check_param_fact` and
        // `check_result_fact` trust at calls and returns (BUG-0344): a
        // parameter bound whnf here is one that every jump passes
        // evaluated by that judgment (a static object, a closure, a value
        // built at the jump or a variable in WHNF), so a call or a return
        // that passes it on is judged as if it passed what the jumps did.
        let evaluated = self.joins.remove(&j.0).unwrap_or_default();
        if !fb.reached(j) {
            return false;
        }
        fb.switch_to(j);
        for (i, (b, v)) in bs.iter().zip(params).enumerate() {
            let whnf = fb.f.ty(v) != Ty::Ptr || evaluated.get(i).copied().unwrap_or(false);
            env.insert(
                b.id.id,
                Bound::Val {
                    op: Operand::Var(v),
                    ty: b.ty.clone(),
                    whnf,
                },
            );
        }
        true
    }

    /// Lowers `e`, whose value is an unboxed tuple, as jumps to join block
    /// `j` with its fields (FEAT-1009).
    fn join_into(&mut self, fb: &mut Fb, env: &mut Env, e: &'p Expr, j: BlockId) {
        match e {
            Expr::Let(..) | Expr::LetStrict(..) => {
                if let Some(body) = self.let_(fb, env, e) {
                    self.join_into(fb, env, body, j);
                }
            }
            Expr::Case(s, b, res, alts) => {
                self.case(fb, env, s, b, res, alts, Mode::Join(j));
            }
            Expr::Cast(x, _) | Expr::TyLam(_, _, x) => self.join_into(fb, env, x, j),
            Expr::Panic(m, _) if m == core::expr::UNREACHABLE => fb.term(Terminator::Unreachable),
            Expr::Panic(m, _) => fb.term(Terminator::Panic(m.clone())),
            // The fields, lazy like constructor fields.
            Expr::Con(c, _, args) if core::cpr::is_utup(c) => {
                let params = fb.f.blocks[j.0 as usize].params.clone();
                let mut ops = Vec::with_capacity(args.len());
                for (i, (a, p)) in args.iter().zip(params).enumerate() {
                    let o = if fb.f.ty(p) == Ty::Ptr {
                        // The judgment of a call argument (BUG-0344): a
                        // static object, a closure, a value built here or
                        // a variable in WHNF, as `check_param_fact` and
                        // `check_result_fact` trust it.
                        let Some((o, evaluated)) = self.lazy_judged(fb, env, a) else {
                            return;
                        };
                        if let Some(w) = self.joins.get_mut(&j.0) {
                            w[i] &= evaluated;
                        }
                        Some(o)
                    } else {
                        self.whnf(fb, env, a)
                    };
                    let Some(o) = o else { return };
                    ops.push(o);
                }
                fb.term(Terminator::Jump(j, ops));
            }
            // A call of a function returning an unboxed tuple: its results.
            // Only the unboxed ones count evaluated at the join: no result
            // fact is used here, so the guard has nothing to check
            // (BUG-0339); its arguments are checked in `call_args`.
            _ => {
                let (head, args) = spine(e);
                let known = self
                    .known(env, head)
                    .filter(|(f, _, a)| *a == args.len() && self.multi.contains_key(f));
                let Some((func, fvs, _)) = known else {
                    self.error(
                        "ICE: an unboxed tuple from something else than a known call or branches",
                    );
                    return;
                };
                let Some(ops) = self.call_args(fb, env, &func, &fvs, &args) else {
                    return;
                };
                let rs = self.multi[&func].clone();
                let vars: Vec<Var> = rs.iter().map(|r| fb.f.fresh_var("r", *r)).collect();
                fb.emit(Instr::LetMulti {
                    vars: vars.clone(),
                    func,
                    args: ops,
                });
                if let Some(w) = self.joins.get_mut(&j.0) {
                    for (w, r) in w.iter_mut().zip(&rs) {
                        *w &= *r != Ty::Ptr;
                    }
                }
                fb.term(Terminator::Jump(
                    j,
                    vars.into_iter().map(Operand::Var).collect(),
                ));
            }
        }
    }

    fn case(
        &mut self,
        fb: &mut Fb,
        env: &mut Env,
        scrut: &'p Expr,
        b: &core::Binder,
        res: &Type,
        alts: &'p [core::Alt],
        mode: Mode,
    ) -> Option<Operand> {
        if let [
            core::Alt {
                con: AltCon::Con(c, bs),
                rhs,
            },
        ] = alts
            && core::cpr::is_utup(c)
        {
            return self.case_multi(fb, env, scrut, bs, rhs, mode);
        }
        let v = self.whnf(fb, env, scrut)?;
        env.insert(
            b.id.id,
            Bound::Val {
                op: v.clone(),
                ty: b.ty.clone(),
                whnf: true,
            },
        );
        let res_rep = self.rep(res);
        // Join point for value mode.
        let join = match mode {
            Mode::Value => {
                let j = fb.block("join");
                let p = fb.f.fresh_var("res", res_rep);
                fb.f.blocks[j.0 as usize].params.push(p);
                Some((j, p))
            }
            Mode::Tail(_) | Mode::Join(_) => None,
        };
        let newtype = match &b.ty {
            Type::Con(c, _) => self.datas.get(c).is_some_and(|d| d.newtype),
            _ => false,
        };
        let has_ctor_alts = alts.iter().any(|a| matches!(a.con, AltCon::Con(..)));
        let has_int_alts = alts.iter().any(|a| matches!(a.con, AltCon::Int(_)));
        let mut targets: Vec<(Option<ir::Case>, &core::Alt, Vec<(core::Binder, usize)>)> =
            Vec::new();
        for a in alts {
            match &a.con {
                AltCon::Default => targets.push((None, a, vec![])),
                AltCon::Int(n) => targets.push((Some(ir::Case::Int(*n)), a, vec![])),
                AltCon::Con(c, bs) => {
                    if newtype {
                        targets.push((
                            None,
                            a,
                            bs.iter().cloned().map(|b| (b, usize::MAX)).collect(),
                        ));
                    } else {
                        let cr = self.ctors[c].0;
                        targets.push((
                            Some(ir::Case::Ctor(cr)),
                            a,
                            bs.iter()
                                .cloned()
                                .enumerate()
                                .map(|(i, b)| (b, i))
                                .collect(),
                        ));
                    }
                }
            }
        }
        let emit_alt = |this: &mut Self,
                        fb: &mut Fb,
                        env: &mut Env,
                        a: &'p core::Alt,
                        fields: &[(core::Binder, usize)],
                        cr: Option<CtorRef>| {
            for (fbnd, i) in fields {
                if *i == usize::MAX {
                    // Newtype: the field is the value itself.
                    env.insert(
                        fbnd.id.id,
                        Bound::Val {
                            op: v.clone(),
                            ty: fbnd.ty.clone(),
                            whnf: true,
                        },
                    );
                    continue;
                }
                let cr = cr.unwrap();
                let obj = this.as_var(fb, v.clone());
                let fty = this.rep(&fbnd.ty);
                let strict = this
                    .ctors
                    .iter()
                    .find(|(_, (r, _))| *r == cr)
                    .map(|(_, (_, s))| s.get(*i).copied().unwrap_or(false))
                    .unwrap_or(false);
                let x = fb.let_(
                    &fbnd.id.name,
                    fty,
                    Rhs::Proj {
                        obj,
                        ctor: cr,
                        field: *i as u32,
                    },
                );
                env.insert(
                    fbnd.id.id,
                    Bound::Val {
                        op: Operand::Var(x),
                        ty: fbnd.ty.clone(),
                        whnf: strict || fty != Ty::Ptr,
                    },
                );
            }
            match mode {
                Mode::Tail(boxed) => {
                    this.tail(fb, env, &a.rhs, boxed);
                }
                Mode::Value => {
                    if let Some(r) = this.whnf(fb, env, &a.rhs) {
                        let (j, _) = join.unwrap();
                        fb.term(Terminator::Jump(j, vec![r]));
                    }
                }
                Mode::Join(j) => this.join_into(fb, env, &a.rhs, j),
            }
        };
        if (!has_ctor_alts || newtype) && !has_int_alts {
            // Only a default (or newtype) alternative: no switch.
            let (_, a, fields) = &targets[0];
            emit_alt(self, fb, env, a, fields, None);
        } else {
            let scrut_var = self.as_var(fb, v.clone());
            let start = fb.cur;
            let mut arms = Vec::new();
            let mut default = None;
            let mut blocks = Vec::new();
            for (case, a, fields) in &targets {
                let blk = fb.block("alt");
                match case {
                    Some(c) => arms.push((c.clone(), blk)),
                    None => default = Some(blk),
                }
                blocks.push((blk, *a, fields.clone(), case.clone()));
            }
            let complete = match (&b.ty, has_ctor_alts) {
                (Type::Con(c, _), true) => {
                    self.p.data(c).is_some_and(|d| d.ctors.len() == arms.len())
                }
                _ => false,
            };
            if default.is_none() && !complete {
                let blk = fb.block("nomatch");
                fb.switch_to(blk);
                fb.term(Terminator::Panic("incomplete pattern match".into()));
                default = Some(blk);
            }
            fb.cur = start;
            fb.term(Terminator::Switch {
                scrut: scrut_var,
                arms,
                default,
            });
            for (blk, a, fields, case) in blocks {
                fb.switch_to(blk);
                let cr = match case {
                    Some(ir::Case::Ctor(cr)) => Some(cr),
                    _ => None,
                };
                // What the alternative binds or forces stays in it
                // (BUG-0193: undone, not copied). `emit_alt` has no
                // early exit: the scope always closes here.
                let mark = env.scope();
                emit_alt(self, fb, env, a, &fields, cr);
                let undone = env.restore(mark);
                self.count(undone);
            }
        }
        match join {
            Some((j, p)) => {
                if !fb.reached(j) {
                    // Every alternative diverges.
                    return None;
                }
                fb.switch_to(j);
                Some(Operand::Var(p))
            }
            None => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Mode {
    Value,
    /// Tail position; `true` = box an unboxed result (closure convention).
    Tail(bool),
    /// The value is an unboxed tuple whose fields go to this join block
    /// (FEAT-1009).
    Join(BlockId),
}
