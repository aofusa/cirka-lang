//! The facts about one definition that totality needs (spec-v0.0.4.md
//! §1): the globals it uses, its calls with the size relation of each
//! argument to its parameters (for the size-change principle), and its
//! self-calls with their path conditions (for measures).
//!
//! The body is walked with an environment of values (NbE), so that calls
//! through trait methods of known instances are followed to the method
//! (`x == y` at `List a` calls the `==` of the instance for lists), and
//! functions that receive a known instance (default methods) are walked
//! inline with it.

use cirkalang_elab::eval::Ev;
use cirkalang_elab::tt::*;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// How an argument relates to a parameter of the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rel {
    /// Equal (the parameter itself).
    Eq,
    /// Strictly smaller (a part of the parameter's value).
    Lt,
}

/// The sort of a variable for the SMT translation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Int,
    Nat,
    Bool,
}

/// What a path through the body has learnt about a value.
#[derive(Clone, Debug)]
pub enum Cond {
    /// The value matched a constructor; its fields are these variables.
    Con(Val, GName, Vec<u32>),
    Lit(Val, Lit),
    /// The value matched none of these constructors / literals.
    NotCons(Val, Vec<GName>),
    NotLits(Val, Vec<Lit>),
}

/// A call: for each argument, its relations to the caller's parameters.
#[derive(Clone, Debug)]
pub struct Call {
    pub callee: GName,
    pub rels: Vec<Vec<(usize, Rel)>>,
}

/// A call of the definition to itself, for measures.
#[derive(Clone, Debug)]
pub struct SelfCall {
    pub args: Vec<Val>,
    pub conds: Vec<Cond>,
}

/// A value checked against a refinement type (spec-v0.0.4.md §3): `pred
/// val` must hold under `conds` and the refinements of the binders in
/// scope.
#[derive(Clone, Debug)]
pub struct Obligation {
    pub site: usize,
    /// The sites of the marks whose predicates this mark is in, outermost
    /// first (a precondition or a refinement that the predicate of another
    /// uses): it is checked at run time only where the predicate is
    /// (`refine::check`).
    pub path: Vec<usize>,
    pub pred: Val,
    pub val: Val,
    pub conds: Vec<Cond>,
    /// What the binders in scope tell.
    pub assumed: Vec<Assume>,
    /// A variable of multiplicity 0 that the predicate uses at run time
    /// (or the value, when its check runs before the application whose
    /// erased argument it is, [`RefineSite::hoist`]): the obligation
    /// cannot become a run-time check ([`Walker::erased_at_runtime`]).
    pub erased_use: Option<ErasedUse>,
}

/// A variable of multiplicity 0 that a predicate uses at run time
/// ([`Walker::erased_at_runtime`]).
#[derive(Clone, Debug)]
pub struct ErasedUse {
    pub name: String,
    /// How to declare it to pass it at run time (declare it `many n : Int`
    /// in the `impl`), when it is a variable of an `impl` that holds a
    /// value: [`Program::impl_var_decls`].
    pub decl: Option<String>,
}

/// A variable in scope of the walk, for the run-time uses of a predicate
/// ([`Walker::erased_at_runtime`]).
#[derive(Clone, Debug)]
struct Local {
    mult: Mult,
    name: String,
    ty: Val,
}

/// The variables in scope while a predicate is looked at: those of the
/// walk, then the binders of the predicate.
struct Scope {
    env: Vec<Val>,
    locals: Vec<Local>,
    next: u32,
}

impl Scope {
    fn local(&self, ix: u32) -> Option<&Local> {
        let l = self.locals.len().checked_sub(ix as usize + 1)?;
        self.locals.get(l)
    }

    fn push(&mut self, name: &str, mult: Mult, ty: Val, val: Option<Val>) {
        let v = val.unwrap_or_else(|| {
            self.next += 1;
            Val::var(self.next - 1)
        });
        self.env.push(v);
        self.locals.push(Local {
            mult,
            name: name.to_string(),
            ty,
        });
    }

    fn truncate(&mut self, n: usize) {
        self.env.truncate(n);
        self.locals.truncate(n);
    }
}

/// What a binder in scope tells about the values.
#[derive(Clone, Debug)]
pub enum Assume {
    /// A variable (or `let`) of a refinement type: this boolean (the
    /// predicate applied to the value) holds.
    Holds(Val),
    /// A proof of `So e` or `x = y` (its type): a manual proof
    /// (spec-v0.0.4.md §3.4).
    Fact(Val),
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Number of leading lambdas (the parameters).
    pub nparams: usize,
    /// The types of the parameters, each in the scope of those before it:
    /// a measure may assume their refinements where every recursive call
    /// meets them (open item 25, [`crate::measure::check`]).
    pub param_types: Vec<Term>,
    pub deps: BTreeSet<GName>,
    pub calls: Vec<Call>,
    pub self_calls: Vec<SelfCall>,
    /// Sorts of the variables (by level) that the SMT translation knows.
    pub sorts: HashMap<u32, Sort>,
    /// Source names of the variables (by level).
    pub names: HashMap<u32, String>,
    /// The types of the variables (by level): a call of one that is a
    /// function has the refinements of its result type (open item 29,
    /// [`crate::measure::Tr::stand_in`]).
    pub var_types: HashMap<u32, Val>,
    pub obligations: Vec<Obligation>,
}

/// The refinements of the result of `g args` (several when nested).
pub fn result_refinements(prog: &Program, ev: &Ev, g: GName, sp: &[Elim]) -> Vec<Val> {
    let ty = match prog.get(g) {
        Global::Def { ty, .. } | Global::Con { ty, .. } | Global::Extern { ty, .. } => ty,
        _ => return Vec::new(),
    };
    applied_refinements(ev, ev.eval(&Vec::new(), ty), sp)
}

/// The refinements of the result of a function of type `ty` applied to
/// the arguments `sp` (several when nested).
pub fn applied_refinements(ev: &Ev, ty: Val, sp: &[Elim]) -> Vec<Val> {
    let mut t = ty;
    for e in sp {
        let Elim::App(a, _) = e else {
            return Vec::new();
        };
        ev.fuel.set(10_000);
        match ev.whnf(t) {
            Val::Pi(_, _, _, _, c) => t = ev.inst(&c, a.clone()),
            _ => return Vec::new(),
        }
    }
    subset_layers(ev, &t).into_iter().map(|(_, q)| q).collect()
}

/// The refinements of `ty` (`subsetOf a p`, not reduced), outermost first:
/// `(a, p)` of each layer, also written through a type alias (`nz`,
/// BUG-0082). What they tell is assumed: a layer cut by the limit of
/// [`Ev::refinements`] is only a fact fewer.
pub fn subset_layers(ev: &Ev, ty: &Val) -> Vec<(Val, Val)> {
    // Unfolding an alias costs fuel: what another computation left must
    // not hide a refinement (an assumption lost).
    if ev.fuel.get() < 10_000 {
        ev.fuel.set(10_000);
    }
    ev.refinements(ty).0
}

/// A trait method or supertrait selector: `\{params} => case d of
/// Dict fs => f_k`.
#[derive(Clone, Copy, Debug)]
pub struct Selector {
    pub nparams: usize,
    /// Position of the dictionary among the parameters.
    pub dict: usize,
    /// Index of the selected field.
    pub field: usize,
}

/// Finds the selectors of the program.
pub fn selectors(prog: &Program) -> HashMap<GName, Selector> {
    let mut out = HashMap::new();
    for (i, g) in prog.globals.iter().enumerate() {
        let Global::Def { body: Some(b), .. } = g else {
            continue;
        };
        let mut t = b;
        let mut n = 0usize;
        while let Term::Lam(_, _, _, _, body) = t {
            t = body;
            n += 1;
        }
        let Term::Case(c) = t else { continue };
        let (Term::Var(s), [Alt::Con { fields, body, .. }], None) =
            (&c.scrut, c.alts.as_slice(), &c.default)
        else {
            continue;
        };
        let Term::Var(j) = body else { continue };
        let (s, j) = (*s as usize, *j as usize);
        if s < n && j < fields.len() {
            out.insert(
                GName(i as u32),
                Selector {
                    nparams: n,
                    dict: n - 1 - s,
                    field: fields.len() - 1 - j,
                },
            );
        }
    }
    out
}

pub struct Walker<'a> {
    pub ev: &'a Ev<'a>,
    prog: &'a Program,
    sels: &'a HashMap<GName, Selector>,
    dict_cons: &'a BTreeSet<GName>,
    me: GName,
    env: Vec<Val>,
    /// The variable of each entry of `env`.
    locals: Vec<Local>,
    next: u32,
    /// Relations of variables (by level) to the parameters.
    sizes: HashMap<u32, Vec<(usize, Rel)>>,
    conds: Vec<Cond>,
    inlining: Vec<GName>,
    /// What the binders in scope tell.
    assumed: Vec<Assume>,
    /// The sites of the marks whose predicates are walked, outermost
    /// first ([`Obligation::path`]).
    pred_of: Vec<usize>,
    pub facts: Facts,
}

const MAX_INLINE: usize = 3;

impl<'a> Walker<'a> {
    pub fn new(
        ev: &'a Ev<'a>,
        sels: &'a HashMap<GName, Selector>,
        dict_cons: &'a BTreeSet<GName>,
        me: GName,
    ) -> Walker<'a> {
        Walker {
            ev,
            prog: ev.prog,
            sels,
            dict_cons,
            me,
            env: Vec::new(),
            locals: Vec::new(),
            next: 0,
            sizes: HashMap::new(),
            conds: Vec::new(),
            inlining: Vec::new(),
            assumed: Vec::new(),
            pred_of: Vec::new(),
            facts: Facts::default(),
        }
    }

    /// Walks the body of the definition: its leading lambdas are the
    /// parameters (levels `0..nparams`).
    pub fn run(&mut self, body: &Term) {
        let mut t = body;
        while let Term::Lam(x, m, _, ty, b) = t {
            self.facts.param_types.push(ty.as_ref().clone());
            let l = self.bind(x, *m, ty);
            let i = self.facts.nparams;
            self.sizes.insert(l, vec![(i, Rel::Eq)]);
            self.facts.nparams += 1;
            t = b;
        }
        self.walk(t);
    }

    /// A new variable of type `ty`: what its type tells is assumed. Returns
    /// its level and its type.
    fn fresh(&mut self, name: &str, ty: &Term) -> (u32, Val) {
        let l = self.next;
        self.next += 1;
        self.facts.names.insert(l, name.to_string());
        let tv = self.ev.eval(&self.env, ty);
        self.facts.var_types.insert(l, tv.clone());
        // `{x : {x : A | p} | q}` (several contracts): both hold.
        for (_, p) in subset_layers(self.ev, &tv) {
            let holds = self.ev.apply(p, Val::var(l), Icit::Expl);
            self.assumed.push(Assume::Holds(holds));
        }
        let wt = self.whnf(tv.clone());
        self.fact(&wt);
        if let Some(s) = self.sort_of(&wt) {
            self.facts.sorts.insert(l, s);
        }
        (l, tv)
    }

    /// Brings a new variable into scope ([`Walker::fresh`]).
    fn bind(&mut self, name: &str, mult: Mult, ty: &Term) -> u32 {
        let (l, tv) = self.fresh(name, ty);
        self.env.push(Val::var(l));
        self.locals.push(Local {
            mult,
            name: name.to_string(),
            ty: tv,
        });
        l
    }

    /// Takes the variables from `n` on out of scope.
    fn unbind_to(&mut self, n: usize) {
        self.env.truncate(n);
        self.locals.truncate(n);
    }

    /// A binder whose type is a proof of `So e` or `x = y`.
    fn fact(&mut self, ty: &Val) {
        if let Val::Data(g, _) = ty
            && (Some(*g) == self.prog.builtins.equal || self.prog.name(*g) == "Prelude.So")
        {
            self.assumed.push(Assume::Fact(ty.clone()));
        }
    }

    fn sort_of(&self, ty: &Val) -> Option<Sort> {
        let b = &self.prog.builtins;
        match ty {
            Val::Neutral(Head::Global(g), sp) if sp.is_empty() && Some(*g) == b.int => {
                Some(Sort::Int)
            }
            Val::Data(g, ps) if ps.is_empty() && Some(*g) == b.nat => Some(Sort::Nat),
            Val::Data(g, ps) if ps.is_empty() && Some(*g) == b.bool_ => Some(Sort::Bool),
            _ => None,
        }
    }

    fn eval(&self, t: &Term) -> Val {
        self.ev.eval(&self.env, t)
    }

    fn walk(&mut self, t: &Term) {
        match t {
            Term::Var(_) => {
                let v = self.eval(t);
                self.val_deps(&v);
            }
            Term::Global(g) => self.call(*g, Vec::new()),
            Term::App(..) => {
                let mut args = Vec::new();
                let mut h = t;
                while let Term::App(f, a, _) = h {
                    args.push(a.as_ref());
                    h = f;
                }
                args.reverse();
                match h {
                    Term::Global(g) => self.app_global(*g, &args),
                    Term::Var(_) => {
                        // A variable bound by inlining to a global.
                        let hv = self.eval(h);
                        for a in &args {
                            self.walk(a);
                        }
                        match hv {
                            Val::Neutral(Head::Global(g), sp)
                                if sp.iter().all(|e| matches!(e, Elim::App(..))) =>
                            {
                                let mut vals: Vec<Val> = sp
                                    .into_iter()
                                    .filter_map(|e| match e {
                                        Elim::App(v, _) => Some(v),
                                        Elim::Case(..) => None,
                                    })
                                    .collect();
                                vals.extend(args.iter().map(|a| self.eval(a)));
                                self.call(g, vals);
                            }
                            other => self.val_deps(&other),
                        }
                    }
                    _ => {
                        self.walk(h);
                        for a in &args {
                            self.walk(a);
                        }
                    }
                }
            }
            Term::Lam(x, m, _, ty, b) => {
                let n = self.assumed.len();
                let k = self.env.len();
                self.bind(x, *m, ty);
                self.walk(b);
                self.unbind_to(k);
                self.assumed.truncate(n);
            }
            Term::Let(x, m, ty, v, b) => {
                self.walk(v);
                let vv = self.eval(v);
                let n = self.assumed.len();
                let tv = self.eval(ty);
                // A refined value: by its type, or as the result of a
                // function with a refined result.
                let mut refined: Vec<Val> = subset_layers(self.ev, &tv)
                    .into_iter()
                    .map(|(_, p)| p)
                    .collect();
                // Only from a total function: an unused `let` may be removed,
                // and the fact must not come from a call that never returns.
                if refined.is_empty()
                    && let Val::Neutral(Head::Global(g), sp) = &vv
                    && matches!(self.prog.totality.get(g), Some((Totality::Total, _)))
                {
                    refined = result_refinements(self.prog, self.ev, *g, sp);
                }
                for p in refined {
                    let holds = self.ev.apply(p, vv.clone(), Icit::Expl);
                    self.assumed.push(Assume::Holds(holds));
                }
                let wt = self.whnf(tv.clone());
                self.fact(&wt);
                let k = self.env.len();
                self.env.push(vv);
                self.locals.push(Local {
                    mult: *m,
                    name: x.to_string(),
                    ty: tv,
                });
                self.walk(b);
                self.unbind_to(k);
                self.assumed.truncate(n);
            }
            Term::Case(c) => self.case(c),
            Term::Pi(..)
            | Term::Type
            | Term::LType
            | Term::Lit(_)
            | Term::Meta(_)
            | Term::InsertedMeta(..)
            | Term::Error => {}
        }
    }

    fn case(&mut self, c: &Case) {
        self.walk(&c.scrut);
        let sv = self.eval(&c.scrut);
        let smaller: Vec<(usize, Rel)> = match &sv {
            Val::Neutral(Head::Var(l), sp) if sp.is_empty() => self
                .sizes
                .get(l)
                .map(|r| r.iter().map(|(i, _)| (*i, Rel::Lt)).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        // The fields of an erased value are erased (lowering's
        // `erased_case`).
        let erased = matches!(&c.scrut, Term::Var(i)
            if self.local(*i).is_some_and(|x| x.mult == Mult::Zero));
        let mut cons = Vec::new();
        let mut lits = Vec::new();
        for a in &c.alts {
            match a {
                Alt::Con {
                    con, fields, body, ..
                } => {
                    cons.push(*con);
                    self.call(*con, Vec::new());
                    let n = self.env.len();
                    let na = self.assumed.len();
                    let mut ls = Vec::new();
                    for (x, m, ty) in fields {
                        let m = if erased { Mult::Zero } else { *m };
                        let l = self.bind(x, m, ty);
                        if !smaller.is_empty() {
                            self.sizes.insert(l, smaller.clone());
                        }
                        ls.push(l);
                    }
                    self.conds.push(Cond::Con(sv.clone(), *con, ls));
                    self.walk(body);
                    self.conds.pop();
                    self.unbind_to(n);
                    self.assumed.truncate(na);
                }
                Alt::Lit { lit, body } => {
                    lits.push(lit.clone());
                    self.conds.push(Cond::Lit(sv.clone(), lit.clone()));
                    self.walk(body);
                    self.conds.pop();
                }
            }
        }
        if let Some(d) = &c.default {
            let cond = if lits.is_empty() {
                Cond::NotCons(sv.clone(), cons)
            } else {
                Cond::NotLits(sv.clone(), lits)
            };
            self.conds.push(cond);
            self.walk(d);
            self.conds.pop();
        }
    }

    /// `g args`.
    fn app_global(&mut self, g: GName, args: &[&Term]) {
        // A coerced function value `primCoerce {a} {b} w f …` (12-cirkalang.md
        // §9.1): the marks of the wrapper `w` are checked with its parameter
        // bound to `f`, as in `let coerced$ = f in <body of w>`.
        if Some(g) == self.prog.builtins.coerce
            && args.len() >= 4
            && let Term::Lam(x, m, _, ty, body) = args[2]
        {
            self.walk(&Term::Let(
                x.clone(),
                *m,
                ty.clone(),
                Rc::new(args[3].clone()),
                body.clone(),
            ));
            for a in &args[4..] {
                self.walk(a);
            }
            return;
        }
        // A value checked against a refinement type: `primRefine {a} p
        // site v`. Its predicate `p` is walked under its site: the marks in
        // it are checked at run time only with it.
        if Some(g) == self.prog.builtins.refine
            && args.len() >= 4
            && let Term::Lit(Lit::Int(site)) = args[2]
        {
            let site = *site as usize;
            if args.len() == 4 && self.inlining.is_empty() {
                // The check of an erased argument runs before the
                // application, on the value too (BUG-0075).
                let hoisted = self.prog.refine_sites.get(site).is_some_and(|s| s.hoist);
                let erased_use = self
                    .erased_at_runtime(args[1])
                    .or_else(|| hoisted.then(|| self.erased_at_runtime(args[3])).flatten());
                let ob = Obligation {
                    site,
                    path: self.pred_of.clone(),
                    pred: self.eval(args[1]),
                    val: self.eval(args[3]),
                    conds: self.conds.clone(),
                    assumed: self.assumed.clone(),
                    erased_use,
                };
                self.facts.obligations.push(ob);
            }
            for (k, a) in args.iter().enumerate() {
                if k == 1 {
                    self.pred_of.push(site);
                    self.walk(a);
                    self.pred_of.pop();
                } else {
                    self.walk(a);
                }
            }
            let vals = args.iter().map(|a| self.eval(a)).collect();
            self.call(g, vals);
            return;
        }
        // A trait method of a known instance: call the method.
        if let Some(sel) = self.sels.get(&g).copied()
            && args.len() > sel.dict
            && let Some(field) = self.field(sel, args[sel.dict])
        {
            let rest = &args[sel.nparams.min(args.len())..];
            let mut f = field;
            for a in rest {
                let v = self.eval(a);
                f = self.ev.apply(f, v, Icit::Expl);
            }
            if let Val::Neutral(Head::Global(m), sp) = f
                && sp.iter().all(|e| matches!(e, Elim::App(..)))
                && matches!(self.prog.get(m), Global::Def { .. })
            {
                self.walk_dict_args(args[sel.dict]);
                for a in rest {
                    self.walk(a);
                }
                let vals = sp
                    .into_iter()
                    .filter_map(|e| match e {
                        Elim::App(v, _) => Some(v),
                        Elim::Case(..) => None,
                    })
                    .collect();
                self.call(m, vals);
                return;
            }
        }
        // A function given a known instance: walk it with the instance.
        if let Global::Def {
            body: Some(body), ..
        } = self.prog.get(g)
            && g != self.me
            && !self.sels.contains_key(&g)
            && self.inlining.len() < MAX_INLINE
            && !self.inlining.contains(&g)
        {
            let vals: Vec<Val> = args.iter().map(|a| self.eval(a)).collect();
            let dicts: Vec<bool> = vals.iter().map(|v| self.is_dict(v)).collect();
            if dicts.iter().any(|d| *d) {
                for (a, d) in args.iter().zip(&dicts) {
                    if *d {
                        self.walk_dict_args(a);
                    } else {
                        self.walk(a);
                    }
                }
                self.inline(g, body, vals);
                return;
            }
        }
        for a in args {
            self.walk(a);
        }
        let vals = args.iter().map(|a| self.eval(a)).collect();
        self.call(g, vals);
    }

    /// The field selected from the dictionary `d` (a known instance).
    fn field(&self, sel: Selector, d: &Term) -> Option<Val> {
        let dv = self.whnf(self.eval(d));
        let Val::Con(c, vals) = dv else {
            return None;
        };
        let np = match self.prog.get(c) {
            Global::Con { nparams, .. } => *nparams,
            _ => return None,
        };
        vals.get(np + sel.field).cloned()
    }

    fn whnf(&self, v: Val) -> Val {
        self.ev.fuel.set(10_000);
        self.ev.whnf(v)
    }

    fn is_dict(&self, v: &Val) -> bool {
        let head_global = match v {
            Val::Neutral(Head::Global(g), _) => Some(*g),
            _ => None,
        };
        let Some(g) = head_global else {
            return false;
        };
        if !self.may_be_dict(g) {
            return false;
        }
        matches!(self.whnf(v.clone()), Val::Con(c, _) if self.dict_cons.contains(&c))
    }

    /// Whether a call of the definition `g` can be a dictionary: its result
    /// type (after all its arguments) is a trait (instances, superclass
    /// selectors), or a definition that may stand for one. Finding out by
    /// evaluating the call runs it, which can take long (a loop over a
    /// unique array, FEAT-0254), so calls of other types are not evaluated.
    /// A type variable never stands for a trait: the elaborator passes
    /// dictionaries only where a trait is expected.
    fn may_be_dict(&self, g: GName) -> bool {
        let Global::Def { ty, .. } = self.prog.get(g) else {
            return false;
        };
        let mut t = ty;
        while let Term::Pi(_, _, _, _, cod) = t {
            t = cod;
        }
        while let Term::App(f, _, _) = t {
            t = f;
        }
        match t {
            Term::Global(d) => {
                self.prog.traits.contains_key(d) || matches!(self.prog.get(*d), Global::Def { .. })
            }
            Term::Var(..) => false,
            _ => true,
        }
    }

    /// The arguments of an instance (its context dictionaries), without the
    /// instance itself.
    fn walk_dict_args(&mut self, d: &Term) {
        let mut h = d;
        while let Term::App(f, a, _) = h {
            self.walk(a);
            h = f;
        }
        if !matches!(h, Term::Global(_)) {
            self.walk(h);
        }
    }

    fn inline(&mut self, g: GName, body: &Term, vals: Vec<Val>) {
        let env = std::mem::take(&mut self.env);
        let locals = std::mem::take(&mut self.locals);
        self.inlining.push(g);
        let mut t = body;
        let mut vals = vals.into_iter();
        while let Term::Lam(x, m, _, _, b) = t
            && let Some(v) = vals.next()
        {
            self.env.push(v);
            // No obligation is taken from an inlined body: its types are
            // not needed.
            self.locals.push(Local {
                mult: *m,
                name: x.to_string(),
                ty: Val::Error,
            });
            t = b;
        }
        self.walk(t);
        self.inlining.pop();
        self.env = env;
        self.locals = locals;
    }

    /// The variable of index `ix` in scope.
    fn local(&self, ix: u32) -> Option<&Local> {
        let l = self.locals.len().checked_sub(ix as usize + 1)?;
        self.locals.get(l)
    }

    /// The first variable of multiplicity 0 that `t`, a term in the scope
    /// of the walk, uses at run time (`--contracts=check` turns a
    /// predicate into code: it cannot use one). Decided as lowering and the
    /// TT Lint decide it: types, the arguments that the type of the
    /// applied function erases, the values of erased `let`s and the fields
    /// of erased values are not run, nor is an erased value that a match
    /// with one branch takes apart. With the variable, how to declare it to
    /// pass it at run time when it is a variable of an `impl` (a leading
    /// lambda of its method) that holds a value
    /// ([`Program::impl_var_decls`], open item 19 of 12-cirkalang.md §9.1).
    pub(crate) fn erased_at_runtime(&self, t: &Term) -> Option<ErasedUse> {
        // Most predicates use no erased variable at all.
        if !self.mentions_erased(t, 0) {
            return None;
        }
        let mut sc = Scope {
            env: self.env.clone(),
            locals: self.locals.clone(),
            next: self.next,
        };
        let (name, l) = self.runtime_erased(&mut sc, t)?;
        let decl = match self.prog.impl_var_decls.get(&self.me) {
            Some(decls) if l < self.locals.len() => decls.get(l).cloned().flatten(),
            _ => None,
        };
        Some(ErasedUse { name, decl })
    }

    /// Whether `t`, under `depth` binders of its own, mentions a variable
    /// of the walk of multiplicity 0 (anywhere, also in types).
    fn mentions_erased(&self, t: &Term, depth: u32) -> bool {
        let go = |t: &Term, d: u32| self.mentions_erased(t, d);
        match t {
            Term::Var(i) => {
                *i >= depth && self.local(i - depth).is_some_and(|x| x.mult == Mult::Zero)
            }
            Term::App(f, a, _) => go(f, depth) || go(a, depth),
            Term::Pi(_, _, _, a, b) | Term::Lam(_, _, _, a, b) => go(a, depth) || go(b, depth + 1),
            Term::Let(_, _, a, v, b) => go(a, depth) || go(v, depth) || go(b, depth + 1),
            Term::Case(c) => {
                go(&c.scrut, depth)
                    || c.alts.iter().any(|a| match a {
                        Alt::Con { fields, body, .. } => go(body, depth + fields.len() as u32),
                        Alt::Lit { body, .. } => go(body, depth),
                    })
                    || c.default.as_ref().is_some_and(|d| go(d, depth))
            }
            _ => false,
        }
    }

    /// [`Walker::erased_at_runtime`]: the name of the variable and its
    /// position in `sc`.
    fn runtime_erased(&self, sc: &mut Scope, t: &Term) -> Option<(String, usize)> {
        match t {
            Term::Var(i) => {
                let l = sc.locals.len().checked_sub(*i as usize + 1)?;
                let x = &sc.locals[l];
                (x.mult == Mult::Zero).then(|| (x.name.clone(), l))
            }
            Term::App(..) => {
                let mut args = Vec::new();
                let mut h = t;
                while let Term::App(f, a, _) = h {
                    args.push(a.as_ref());
                    h = f;
                }
                args.reverse();
                // The type of the function decides which arguments are
                // erased; when it is not known, all are run.
                let mut fty = match h {
                    Term::Global(g) => self
                        .prog
                        .type_of(*g)
                        .map(|ty| self.ev.eval(&Vec::new(), ty)),
                    _ => {
                        if let Some(x) = self.runtime_erased(sc, h) {
                            return Some(x);
                        }
                        match h {
                            Term::Var(i) => sc.local(*i).map(|x| x.ty.clone()),
                            _ => None,
                        }
                    }
                };
                for a in args {
                    let erased = match fty.take().map(|ty| self.whnf(ty)) {
                        Some(Val::Pi(_, m, _, _, c)) => {
                            fty = Some(self.ev.inst(&c, self.ev.eval(&sc.env, a)));
                            m == Mult::Zero
                        }
                        _ => false,
                    };
                    if !erased && let Some(x) = self.runtime_erased(sc, a) {
                        return Some(x);
                    }
                }
                None
            }
            Term::Lam(x, m, _, ty, b) => {
                let n = sc.locals.len();
                let tv = self.ev.eval(&sc.env, ty);
                sc.push(x, *m, tv, None);
                let r = self.runtime_erased(sc, b);
                sc.truncate(n);
                r
            }
            Term::Let(x, m, ty, v, b) => {
                if *m != Mult::Zero
                    && let Some(r) = self.runtime_erased(sc, v)
                {
                    return Some(r);
                }
                let n = sc.locals.len();
                let tv = self.ev.eval(&sc.env, ty);
                let vv = self.ev.eval(&sc.env, v);
                sc.push(x, *m, tv, Some(vv));
                let r = self.runtime_erased(sc, b);
                sc.truncate(n);
                r
            }
            Term::Case(c) => {
                // A match on an erased value runs its first branch, whose
                // fields are erased (lowering's `erased_case`): only a match
                // with one branch does not need the value. With more (or a
                // branch and a default), the value chooses the branch.
                let erased = matches!(&c.scrut, Term::Var(i)
                    if sc.local(*i).is_some_and(|x| x.mult == Mult::Zero));
                let branches = c.alts.len() + usize::from(c.default.is_some());
                if (!erased || branches > 1)
                    && let Some(x) = self.runtime_erased(sc, &c.scrut)
                {
                    return Some(x);
                }
                for a in &c.alts {
                    let r = match a {
                        Alt::Con { fields, body, .. } => {
                            let n = sc.locals.len();
                            for (x, m, fty) in fields {
                                let tv = self.ev.eval(&sc.env, fty);
                                let m = if erased { Mult::Zero } else { *m };
                                sc.push(x, m, tv, None);
                            }
                            let r = self.runtime_erased(sc, body);
                            sc.truncate(n);
                            r
                        }
                        Alt::Lit { body, .. } => self.runtime_erased(sc, body),
                    };
                    if r.is_some() {
                        return r;
                    }
                }
                c.default.as_ref().and_then(|d| self.runtime_erased(sc, d))
            }
            _ => None,
        }
    }

    /// The globals a value refers to (a variable bound by inlining).
    fn val_deps(&mut self, v: &Val) {
        match v {
            Val::Neutral(h, sp) => {
                if let Head::Global(g) = h {
                    self.facts.deps.insert(*g);
                }
                for e in sp {
                    if let Elim::App(a, _) = e {
                        self.val_deps(a);
                    }
                }
            }
            Val::Con(c, args) => {
                self.facts.deps.insert(*c);
                for a in args {
                    self.val_deps(a);
                }
            }
            _ => {}
        }
    }

    /// The relations of a value to the parameters: a variable, or a
    /// constructor applied to the fields of a value it was matched with
    /// (`S m` where `x` matched `S m` is `x`).
    fn rel_of(&self, v: &Val) -> Vec<(usize, Rel)> {
        match v {
            Val::Neutral(Head::Var(l), sp) if sp.is_empty() => {
                self.sizes.get(l).cloned().unwrap_or_default()
            }
            Val::Con(c, args) => {
                let np = match self.prog.get(*c) {
                    Global::Con { nparams, .. } => *nparams,
                    _ => return Vec::new(),
                };
                let fields: Vec<Option<u32>> = args
                    .iter()
                    .skip(np)
                    .map(|a| match a {
                        Val::Neutral(Head::Var(l), sp) if sp.is_empty() => Some(*l),
                        _ => None,
                    })
                    .collect();
                for cond in self.conds.iter().rev() {
                    if let Cond::Con(sv, c2, ls) = cond
                        && c2 == c
                        && ls.len() == fields.len()
                        && ls.iter().zip(&fields).all(|(l, f)| Some(*l) == *f)
                    {
                        return self.rel_of(sv);
                    }
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn call(&mut self, g: GName, args: Vec<Val>) {
        self.facts.deps.insert(g);
        if !matches!(self.prog.get(g), Global::Def { .. }) {
            return;
        }
        let rels = args.iter().map(|a| self.rel_of(a)).collect();
        self.facts.calls.push(Call { callee: g, rels });
        if g == self.me {
            self.facts.self_calls.push(SelfCall {
                args,
                conds: self.conds.clone(),
            });
        }
    }
}
