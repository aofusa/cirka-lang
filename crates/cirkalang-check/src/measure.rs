//! Termination by a measure (spec-v0.0.4.md §1.3): at every call of a
//! function to itself, the measure of the arguments is smaller than the
//! measure of the parameters (and, for `Int`, the latter is not negative),
//! under what the path to the call has learnt. The obligations are decided
//! by Z3. `Int` is treated as the mathematical integers.

use crate::walk::{Assume, Cond, Facts, SelfCall, Sort};
use cirka_smt::{Expr, Outcome, Query, Solver};
use cirkalang_elab::eval::Ev;
use cirkalang_elab::tt::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// The measure of a definition.
pub enum Measure<'a> {
    /// Written with `decreasing`.
    Given(&'a cirkalang_elab::tt::Measure),
    /// The parameter at this position (tried automatically).
    Param(usize),
}

/// Why a measure does not show termination.
pub enum Failure {
    /// A counterexample to an obligation (variable = value).
    Counterexample(Vec<(String, String)>),
    Unknown(String),
    /// A self-call that is not applied to all the parameters.
    Partial,
}

/// Translation of values to SMT terms. Unknown values become opaque
/// variables (`~tn`, [`INTERNAL`]); calls of functions with a refined result
/// add the refinement of the result as a hypothesis.
pub(crate) struct Tr<'a> {
    pub ev: &'a Ev<'a>,
    pub prog: &'a Program,
    pub sorts: &'a HashMap<u32, Sort>,
    pub names: &'a HashMap<u32, String>,
    /// The types of the variables (by level, [`Facts::var_types`]).
    var_types: &'a HashMap<u32, Val>,
    /// The calls of variables that are made where the value of the
    /// obligation is computed ([`Tr::run_time_calls`]): only those stand
    /// for their results ([`Tr::stand_in`]).
    run_time: HashSet<String>,
    pub nat_vars: BTreeSet<String>,
    pub opaque: HashMap<String, String>,
    /// Hypotheses learnt from refined results.
    pub extra: Vec<Expr>,
    /// The value each opaque variable stands for.
    pub opaque_vals: HashMap<String, Val>,
    /// Calls of functions with a refined result whose fields are used:
    /// the variable that stands for the result (a level no binder has).
    stand_ins: HashMap<String, Val>,
    /// The call each stand-in level stands for (to show counterexamples).
    stand_in_calls: HashMap<u32, Val>,
    /// The values of one-constructor types whose field refinements are
    /// hypotheses.
    records: HashSet<String>,
    /// The translation of each call of a definition (`None` while it is
    /// made), reused wherever the call is (BUG-0031).
    calls: HashMap<String, Option<Expr>>,
}

/// Unique SMT names for the variables of a definition. The first variable
/// of a name (the lowest level: a parameter, before the binders of the
/// predicates walked in the body, such as the `n` of `requires n >= 0` at
/// a recursive call) keeps it; the others get their level.
pub(crate) fn smt_names(facts: &Facts) -> HashMap<u32, String> {
    let mut first: HashMap<&str, u32> = HashMap::new();
    for (l, n) in &facts.names {
        let f = first.entry(n.as_str()).or_insert(*l);
        *f = (*f).min(*l);
    }
    facts
        .names
        .iter()
        .map(|(l, n)| {
            let ok = first.get(n.as_str()) == Some(l)
                && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !n.starts_with(|c: char| c.is_ascii_digit());
            (*l, if ok { n.clone() } else { format!("{n}${l}") })
        })
        .collect()
}

impl<'a> Tr<'a> {
    pub fn new(ev: &'a Ev<'a>, facts: &'a Facts, names: &'a HashMap<u32, String>) -> Tr<'a> {
        Tr {
            ev,
            prog: ev.prog,
            sorts: &facts.sorts,
            names,
            var_types: &facts.var_types,
            run_time: HashSet::new(),
            nat_vars: BTreeSet::new(),
            opaque: HashMap::new(),
            extra: Vec::new(),
            opaque_vals: HashMap::new(),
            stand_ins: HashMap::new(),
            stand_in_calls: HashMap::new(),
            records: HashSet::new(),
            calls: HashMap::new(),
        }
    }

    /// The hypotheses about the variables used: `Nat`s are not negative.
    pub fn var_hyps(&self) -> Vec<Expr> {
        let mut out: Vec<Expr> = self
            .nat_vars
            .iter()
            .map(|n| Expr::le(Expr::Int(0), Expr::int_var(n.clone())))
            .collect();
        out.extend(self.extra.iter().cloned());
        out
    }

    /// `Int` variables (and the opaque values of sort `Int`) are 64-bit;
    /// `Nat` variables are not bounded.
    pub fn bound_ints(&self, q: &mut Query) {
        q.bound_int_vars(i64::MIN.into(), i64::MAX.into(), &self.nat_vars);
    }

    fn var_name(&self, l: u32) -> String {
        match self.names.get(&l) {
            Some(n) => n.clone(),
            // A stand-in ([`Tr::stand_in`]).
            None => format!("{INTERNAL}v{l}"),
        }
    }

    pub fn opaque(&mut self, v: &Val, s: cirka_smt::Sort) -> Expr {
        self.opaque_shown(v, s, None)
    }

    /// The key of the value `v` in the maps of the translation (opaque
    /// values, calls, records, stand-ins): `v` read back as it is
    /// ([`Ev::quote_structural`], which uses no fuel), without its marks.
    /// `None` when the read back holds `Error` where a value is
    /// ([`error_in_value`], BUG-0250, rounds 5 and 6): two different values
    /// would share the key, and so one SMT term (`f a - f b == 0` proved).
    /// Such a value is never shared. The read back is deterministic: it
    /// uses no fuel, so the key of a value is the same wherever it is.
    fn key(&self, v: &Val) -> Option<String> {
        let t = strip_refine(&self.ev.quote_structural(100_000, v), &self.prog.builtins);
        (!error_in_value(&t)).then(|| format!("{t:?}"))
    }

    /// An opaque value, shown in counterexamples as `shown` when given. A
    /// value without a key ([`Tr::key`]) is a new unknown each time: sound,
    /// and it proves less.
    fn opaque_shown(&mut self, v: &Val, s: cirka_smt::Sort, shown: Option<&Val>) -> Expr {
        let n = self.opaque.len();
        let key = match self.key(v) {
            Some(k) => format!("{s:?}{k}"),
            None => format!("{INTERNAL}unshared{n}"),
        };
        let name = self
            .opaque
            .entry(key)
            .or_insert_with(|| format!("{INTERNAL}t{n}"))
            .clone();
        match shown {
            Some(shown) => {
                self.opaque_vals.insert(name.clone(), shown.clone());
            }
            None => {
                let shown = self.with_calls(v);
                self.opaque_vals.entry(name.clone()).or_insert(shown);
            }
        }
        Expr::Var(name, s)
    }

    pub fn int(&mut self, v: &Val, depth: u32) -> Expr {
        self.tr(v, cirka_smt::Sort::Int, depth)
    }

    pub fn boolean(&mut self, v: &Val, depth: u32) -> Expr {
        self.tr(v, cirka_smt::Sort::Bool, depth)
    }

    /// A call of a definition translates to the same term wherever it is
    /// (BUG-0031): unfolding stops at the depth limit, so the same call in
    /// the goal and in a hypothesis translated deeper (`parseInt arg` in the
    /// size of `generate (parseInt arg) f`) would give two terms that Z3
    /// does not know equal. The first translation is reused, and the call
    /// inside its own unfolding is opaque. Nothing is assumed: equating two
    /// translations instead would contradict for a call that never returns
    /// (`f x = f x + 1`).
    fn tr(&mut self, v: &Val, want: cirka_smt::Sort, depth: u32) -> Expr {
        let v = self.ev.force(v.clone());
        let key = match &v {
            Val::Neutral(Head::Global(g), sp)
                if !sp.is_empty()
                    && sp.iter().all(|e| matches!(e, Elim::App(..)))
                    && matches!(self.prog.get(*g), Global::Def { body: Some(_), .. }) =>
            {
                // A call without a key is translated where it is, and not
                // reused.
                match self.key(&v) {
                    Some(k) => {
                        let k = format!("{want:?}{k}");
                        match self.calls.get(&k) {
                            Some(Some(e)) => return e.clone(),
                            Some(None) => return self.opaque(&v, want),
                            None => {}
                        }
                        self.calls.insert(k.clone(), None);
                        Some(k)
                    }
                    None => None,
                }
            }
            _ => None,
        };
        let e = self.tr_value(&v, want, depth);
        if let Some(k) = key {
            self.calls.insert(k, Some(e.clone()));
        }
        e
    }

    fn tr_value(&mut self, v: &Val, want: cirka_smt::Sort, depth: u32) -> Expr {
        use cirka_smt::Sort as S;
        let b = &self.prog.builtins;
        let v = v.clone();
        match (&v, want) {
            (Val::Lit(Lit::Int(n)), S::Int) => return Expr::Int(*n as i128),
            (Val::Con(c, args), S::Int) if Some(*c) == b.zero && args.is_empty() => {
                return Expr::Int(0);
            }
            (Val::Con(c, args), S::Int) if Some(*c) == b.succ && args.len() == 1 => {
                return Expr::plus(self.int(&args[0], depth), Expr::Int(1));
            }
            (Val::Con(c, _), S::Bool) if Some(*c) == b.true_ => return Expr::Bool(true),
            (Val::Con(c, _), S::Bool) if Some(*c) == b.false_ => return Expr::Bool(false),
            (Val::Neutral(Head::Var(l), sp), _) if sp.is_empty() => {
                match (self.sorts.get(l), want) {
                    (Some(Sort::Int), S::Int) => return Expr::int_var(self.var_name(*l)),
                    (Some(Sort::Nat), S::Int) => {
                        let n = self.var_name(*l);
                        self.nat_vars.insert(n.clone());
                        return Expr::int_var(n);
                    }
                    (Some(Sort::Bool), S::Bool) => return Expr::bool_var(self.var_name(*l)),
                    _ => {}
                }
            }
            // A call of a variable (a function given as an argument) that
            // is made where the value is computed: opaque, with the
            // refinements of its result type (open item 29).
            (Val::Neutral(Head::Var(_), sp), _)
                if !sp.is_empty() && sp.iter().all(|e| matches!(e, Elim::App(..))) =>
            {
                if let Some(x) = self.stand_in(&v, depth) {
                    return self.tr(&x, want, depth + 1);
                }
            }
            (Val::Neutral(Head::Global(g), sp), _)
                if sp.iter().all(|e| matches!(e, Elim::App(..))) =>
            {
                // A call that evaluation reduces to an integer (`length [4,
                // -1, 3]`): that integer (unfolding it step by step would stop
                // at the depth limit).
                if want == S::Int
                    && !sp.is_empty()
                    && matches!(self.prog.get(*g), Global::Def { body: Some(_), .. })
                    && let Some(n) = self.evaluated_int(&v)
                {
                    return Expr::Int(n as i128);
                }
                if let Global::Prim { prim, .. } = self.prog.get(*g) {
                    if *prim == Prim::Refine
                        && let Some(Elim::App(x, _)) = sp.last()
                    {
                        return self.tr(x, want, depth);
                    }
                    // A coerced function value is the value.
                    if *prim == Prim::Coerce
                        && sp.len() >= 4
                        && let Elim::App(f, _) = &sp[3]
                    {
                        let mut v = f.clone();
                        for e in &sp[4..] {
                            if let Elim::App(x, i) = e {
                                v = self.ev.apply(v, x.clone(), *i);
                            }
                        }
                        return self.tr(&v, want, depth);
                    }
                    if let Some(e) = self.prim(*prim, sp, want, depth) {
                        return e;
                    }
                    // Sizes are not negative.
                    if want == S::Int
                        && matches!(prim, Prim::ArraySize | Prim::StrLength | Prim::UArraySize)
                    {
                        let sized = self.size_of_stand_in(*g, sp, depth);
                        let before = self.opaque.len();
                        let e = match &sized {
                            // Shown as the size of the call.
                            Some(x) => self.opaque_shown(x, want, Some(&v)),
                            None => self.opaque(&v, want),
                        };
                        if self.opaque.len() > before {
                            self.extra.push(Expr::le(Expr::Int(0), e.clone()));
                        }
                        return e;
                    }
                }
                // A call of a function with a refined result: opaque, with
                // the refinement as a hypothesis (spec-v0.0.4.md §3).
                if let Some(x) = self.stand_in(&v, depth) {
                    return self.tr(&x, want, depth + 1);
                }
                // So are such calls of total functions given to a definition
                // that is unfolded: unfolding `length (drop n v)` would
                // unfold `drop` too, and lose its refinement (FEAT-0254).
                // (Total only, as for sizes: the call may be in an erased
                // position, where a call that never returns would give a
                // false fact.)
                if depth < 24 && matches!(self.prog.get(*g), Global::Def { body: Some(_), .. }) {
                    let mut changed = false;
                    let mut sp2 = Vec::with_capacity(sp.len());
                    for e in sp {
                        let Elim::App(a, i) = e else {
                            sp2.push(e.clone());
                            continue;
                        };
                        let a = self.ev.force(a.clone());
                        let total = matches!(&a, Val::Neutral(Head::Global(f), _)
                            if matches!(self.prog.totality.get(f), Some((Totality::Total, _))));
                        match total.then(|| self.stand_in(&a, depth)).flatten() {
                            Some(x) => {
                                changed = true;
                                sp2.push(Elim::App(x, *i));
                            }
                            None => sp2.push(e.clone()),
                        }
                    }
                    if changed {
                        return self.tr(&Val::Neutral(Head::Global(*g), sp2), want, depth + 1);
                    }
                }
            }
            (Val::Neutral(h, sp), _) if matches!(sp.last(), Some(Elim::Case(..))) => {
                if let Some(e) = self.case(h, sp, want, depth) {
                    return e;
                }
            }
            _ => {}
        }
        if depth < 24
            && let Some(u) = self.unfold(&v)
        {
            return self.tr(&u, want, depth + 1);
        }
        self.opaque(&v, want)
    }

    /// The value of `v` when evaluation reaches an integer.
    fn evaluated_int(&self, v: &Val) -> Option<i64> {
        self.ev.fuel.set(100_000);
        match self.ev.whnf(v.clone()) {
            Val::Lit(Lit::Int(n)) => Some(n),
            _ => None,
        }
    }

    fn unfold(&self, v: &Val) -> Option<Val> {
        self.ev.fuel.set(10_000);
        match v {
            Val::Neutral(Head::Global(g), _)
                if matches!(self.prog.get(*g), Global::Def { body: Some(_), .. }) =>
            {
                self.ev.unfold(v)
            }
            // A stuck case whose scrutinee unfolds.
            Val::Neutral(Head::Global(_), sp) if !sp.is_empty() => {
                let n = sp.iter().position(|e| matches!(e, Elim::Case(..)))?;
                let Val::Neutral(h, _) = v else { return None };
                let head = Val::Neutral(h.clone(), sp[..n].to_vec());
                let u = self.ev.unfold(&head)?;
                let mut r = self.ev.force(u);
                for e in &sp[n..] {
                    r = match e {
                        Elim::App(a, i) => self.ev.apply(r, a.clone(), *i),
                        Elim::Case(env, c) => self.ev.case(r, env, c),
                    };
                }
                Some(r)
            }
            _ => None,
        }
    }

    fn prim(&mut self, p: Prim, sp: &[Elim], want: cirka_smt::Sort, d: u32) -> Option<Expr> {
        use cirka_smt::Sort as S;
        let args: Vec<Val> = sp
            .iter()
            .filter_map(|e| match e {
                Elim::App(v, Icit::Expl) => Some(v.clone()),
                _ => None,
            })
            .collect();
        let bin = |t: &mut Self, f: fn(Expr, Expr) -> Expr| -> Option<Expr> {
            if args.len() != 2 {
                return None;
            }
            let a = t.int(&args[0], d);
            let b = t.int(&args[1], d);
            Some(f(a, b))
        };
        // `Int` is 64-bit and wraps on overflow (BUG-0018): the results of
        // `+ - * /` and negation are wrapped; `%` cannot overflow.
        match (p, want) {
            (Prim::AddInt, S::Int) => bin(self, |a, b| Expr::wrap(Expr::plus(a, b), 64)),
            (Prim::SubInt, S::Int) => bin(self, |a, b| Expr::wrap(Expr::minus(a, b), 64)),
            (Prim::MulInt, S::Int) => bin(self, |a, b| Expr::wrap(Expr::app("*", vec![a, b]), 64)),
            (Prim::DivInt, S::Int) => bin(self, |a, b| Expr::wrap(Expr::tdiv(a, b), 64)),
            (Prim::ModInt, S::Int) => bin(self, Expr::trem),
            (Prim::NegInt, S::Int) if args.len() == 1 => {
                Some(Expr::wrap(Expr::app("-", vec![self.int(&args[0], d)]), 64))
            }
            (Prim::EqInt, S::Bool) => bin(self, Expr::eq),
            (Prim::LtInt, S::Bool) => bin(self, Expr::lt),
            (Prim::LeInt, S::Bool) => bin(self, Expr::le),
            _ => None,
        }
    }

    /// A case stuck on a boolean or an integer: `ite`.
    fn case(&mut self, h: &Head, sp: &[Elim], want: cirka_smt::Sort, d: u32) -> Option<Expr> {
        let (Elim::Case(env, c), rest) = sp.split_last()? else {
            return None;
        };
        let scrut = Val::Neutral(h.clone(), rest.to_vec());
        let b = &self.prog.builtins;
        let (t, f) = (b.true_?, b.false_?);
        let is_bool = c
            .alts
            .iter()
            .all(|a| matches!(a, Alt::Con { con, .. } if *con == t || *con == f));
        if is_bool && !c.alts.is_empty() {
            let cond = self.boolean(&scrut, d + 1);
            let tv = self.ev.case(Val::Con(t, Vec::new()), env, c);
            let fv = self.ev.case(Val::Con(f, Vec::new()), env, c);
            let te = self.tr(&tv, want, d + 1);
            let fe = self.tr(&fv, want, d + 1);
            return Some(Expr::ite(cond, te, fe));
        }
        let lits: Vec<(i64, &Term)> = c
            .alts
            .iter()
            .filter_map(|a| match a {
                Alt::Lit {
                    lit: Lit::Int(n),
                    body,
                } => Some((*n, body)),
                _ => None,
            })
            .collect();
        if lits.len() == c.alts.len() && !lits.is_empty() {
            let def = c.default.as_ref()?;
            let s = self.int(&scrut, d + 1);
            let dv = self.ev.eval(env, def);
            let mut e = self.tr(&dv, want, d + 1);
            for (n, body) in lits.into_iter().rev() {
                let bv = self.ev.eval(env, body);
                let be = self.tr(&bv, want, d + 1);
                e = Expr::ite(Expr::eq(s.clone(), Expr::Int(n as i128)), be, e);
            }
            return Some(e);
        }
        // A match on a value of a type with one constructor (a record):
        // the fields are opaque projections of the value, the same in
        // every formula that mentions them.
        if let [
            Alt::Con {
                con, fields, body, ..
            },
        ] = c.alts.as_slice()
            && let Global::Con { data, .. } = self.prog.get(*con)
            && matches!(self.prog.get(*data), Global::Data { cons, .. } if cons.len() == 1)
        {
            let n = fields.len();
            let scrut = Val::Neutral(h.clone(), rest.to_vec());
            let scrut = self.stand_in(&scrut, d).unwrap_or(scrut);
            let projs: Vec<Val> = (0..n).map(|i| projection(&scrut, *con, n, i)).collect();
            self.field_refinements(&scrut, env, fields, &projs, d);
            // A field itself (a projection): opaque.
            if let Term::Var(k) = body
                && (*k as usize) < n
            {
                return Some(self.opaque(&projs[n - 1 - *k as usize], want));
            }
            // The environment of a stuck match is shared (ADR-322): extend a copy.
            let mut e: Env = env.to_vec();
            e.extend(projs);
            let bv = self.ev.eval(&e, body);
            return Some(self.tr(&bv, want, d + 1));
        }
        None
    }

    /// The refinements of the fields of a value of a one-constructor type
    /// (a constructor's `invariant`, spec-v0.0.4.md §4.2) hold of its
    /// projections `projs`: they were shown (or checked at run time) where
    /// the value was built. Hypotheses, once per value.
    fn field_refinements(
        &mut self,
        scrut: &Val,
        env: &Env,
        fields: &[(Name, Mult, Term)],
        projs: &[Val],
        d: u32,
    ) {
        if d >= 16 {
            return;
        }
        // Without a key, the hypotheses are added again.
        if let Some(key) = self.key(scrut)
            && !self.records.insert(key)
        {
            return;
        }
        let mut e = env.clone();
        for ((_, _, ty), p) in fields.iter().zip(projs) {
            let t = self.ev.eval(&e, ty);
            for (_, pred) in crate::walk::subset_layers(self.ev, &t) {
                let holds = self.ev.apply(pred, p.clone(), Icit::Expl);
                let h = self.boolean(&holds, d + 1);
                self.extra.push(h);
            }
            e.push(p.clone());
        }
    }

    /// A call `v` of a function with a refined result, seen through the
    /// fields of the result: a variable stands for the result, with the
    /// refinements as hypotheses. (Matching on the call itself would
    /// unfold the function.) The function is a global, or a variable (a
    /// function given as an argument, whose type is known) when the call is
    /// made where the value of the obligation is computed (open item 29,
    /// [`Tr::run_time_calls`]).
    pub fn stand_in(&mut self, v: &Val, depth: u32) -> Option<Val> {
        let Val::Neutral(h, sp) = v else {
            return None;
        };
        // A variable that is not applied is not a call.
        if matches!(h, Head::Var(_)) && sp.is_empty() {
            return None;
        }
        let key = self.call_key(v)?;
        self.stand_in_keyed(v, key, depth)
    }

    /// [`Tr::stand_in`] for a call whose key is known.
    fn stand_in_keyed(&mut self, v: &Val, key: String, depth: u32) -> Option<Val> {
        let Val::Neutral(h, sp) = v else {
            return None;
        };
        if depth >= 24 || !sp.iter().all(|e| matches!(e, Elim::App(..))) {
            return None;
        }
        if let Some(x) = self.stand_ins.get(&key) {
            return Some(x.clone());
        }
        let ps = match h {
            Head::Global(g) => crate::walk::result_refinements(self.prog, self.ev, *g, sp),
            Head::Var(l) if !sp.is_empty() && self.run_time.contains(&key) => {
                let ty = self.var_types.get(l)?;
                crate::walk::applied_refinements(self.ev, ty.clone(), sp)
            }
            _ => return None,
        };
        if ps.is_empty() {
            return None;
        }
        // Below the level the values are quoted at, above any binder.
        let l = STAND_IN_LEVEL + self.stand_ins.len() as u32;
        let x = Val::var(l);
        self.stand_ins.insert(key, x.clone());
        self.stand_in_calls.insert(l, v.clone());
        for p in ps {
            let holds = self.ev.apply(p, x.clone(), Icit::Expl);
            let h = self.boolean(&holds, depth + 1);
            self.extra.push(h);
        }
        Some(x)
    }

    /// The key of the call `v` among the stand-ins: the call without its
    /// marks, so that the same call checked at different places is one.
    /// `None` without a key ([`Tr::key`]): the call has no stand-in.
    fn call_key(&self, v: &Val) -> Option<String> {
        self.key(v)
    }

    /// The calls of variables (functions given as arguments) in `v`, a
    /// value computed where its obligation is checked, that are made when
    /// it is computed (not those in its erased arguments): their results
    /// have the refinements of the result types of the variables (open item
    /// 29), as those of globals do. Not a call that is not made (in an
    /// erased argument, a type or a predicate): the function may not
    /// return, and its type would then give a false fact. (A global in an
    /// erased value must be total, BUG-0033; a variable cannot be known to
    /// be.)
    pub fn run_time_calls(&mut self, v: &Val, depth: u32) {
        if depth > 8 {
            return;
        }
        let v = self.ev.force(v.clone());
        let (ty, args): (Option<Val>, Vec<Val>) = match &v {
            Val::Neutral(h, sp) if sp.iter().all(|e| matches!(e, Elim::App(..))) => {
                let ty = match h {
                    Head::Var(l) => {
                        if !sp.is_empty()
                            && let Some(key) = self.call_key(&v)
                        {
                            self.run_time.insert(key.clone());
                            self.stand_in_keyed(&v, key, depth);
                        }
                        self.var_types.get(l).cloned()
                    }
                    Head::Global(g) => self.prog.type_of(*g).map(|t| self.ev.eval(&Vec::new(), t)),
                    _ => None,
                };
                let args = sp
                    .iter()
                    .filter_map(|e| match e {
                        Elim::App(a, _) => Some(a.clone()),
                        Elim::Case(..) => None,
                    })
                    .collect();
                (ty, args)
            }
            Val::Con(c, args) => (
                self.prog.type_of(*c).map(|t| self.ev.eval(&Vec::new(), t)),
                args.clone(),
            ),
            _ => return,
        };
        // The arguments that the type of the function does not erase.
        let mut ty = ty;
        for a in args {
            let Some(t) = ty.take() else {
                return;
            };
            self.ev.fuel.set(10_000);
            match self.ev.whnf(t) {
                Val::Pi(_, m, _, _, c) => {
                    if m != Mult::Zero {
                        self.run_time_calls(&a, depth + 1);
                    }
                    ty = Some(self.ev.inst(&c, a));
                }
                _ => return,
            }
        }
    }

    /// What the binders in scope tell ([`Assume`]), as hypotheses.
    pub fn assumptions(&mut self, assumed: &[Assume]) -> Vec<Expr> {
        let mut hyps = Vec::new();
        for a in assumed {
            match a {
                Assume::Holds(h) => hyps.push(self.boolean(h, 0)),
                Assume::Fact(Val::Data(g, args))
                    if Some(*g) == self.prog.builtins.equal && args.len() == 3 =>
                {
                    let a = self.ev.whnf(args[0].0.clone());
                    let bool_ty =
                        matches!(a, Val::Data(d, _) if Some(d) == self.prog.builtins.bool_);
                    if bool_ty {
                        let (x, y) = (self.boolean(&args[1].0, 0), self.boolean(&args[2].0, 0));
                        hyps.push(Expr::eq(x, y));
                    } else {
                        let (x, y) = (self.int(&args[1].0, 0), self.int(&args[2].0, 0));
                        hyps.push(Expr::eq(x, y));
                    }
                }
                Assume::Fact(Val::Data(_, args)) if args.len() == 1 => {
                    hyps.push(self.boolean(&args[0].0, 0));
                }
                Assume::Fact(_) => {}
            }
        }
        hyps
    }

    /// `size (f a)` where `f` is total and its result is refined
    /// (`A.size (A.generate n g)`, spec-v0.0.5.md §4.1): the size of the
    /// `v` with the stand-ins of calls (itself, or its arguments) replaced
    /// by the calls, to show it.
    fn with_calls(&self, v: &Val) -> Val {
        let call = |a: &Val| match a {
            Val::Neutral(Head::Var(l), sp) if sp.is_empty() => self.stand_in_calls.get(l).cloned(),
            _ => None,
        };
        if let Some(c) = call(v) {
            return c;
        }
        match v {
            Val::Neutral(h, sp) => {
                let sp2 = sp
                    .iter()
                    .map(|e| match e {
                        Elim::App(a, i) => Elim::App(call(a).unwrap_or_else(|| a.clone()), *i),
                        e => e.clone(),
                    })
                    .collect();
                Val::Neutral(h.clone(), sp2)
            }
            v => v.clone(),
        }
    }

    /// stand-in of the call, whose refinements are hypotheses. Only for
    /// total functions: the call may be in an erased position (a
    /// predicate), where a call that never returns would give a false fact
    /// (as a `let`, spec-v0.0.4.md §5).
    fn size_of_stand_in(&mut self, size: GName, sp: &[Elim], depth: u32) -> Option<Val> {
        let (Elim::App(a, i), rest) = sp.split_last()? else {
            return None;
        };
        let a = self.ev.force(a.clone());
        let Val::Neutral(Head::Global(f), _) = &a else {
            return None;
        };
        if !matches!(self.prog.totality.get(f), Some((Totality::Total, _))) {
            return None;
        }
        let x = self.stand_in(&a, depth)?;
        let mut sp2 = rest.to_vec();
        sp2.push(Elim::App(x, *i));
        Some(Val::Neutral(Head::Global(size), sp2))
    }

    /// `v` matched the only constructor of its type: each field of a
    /// translated sort is the projection of `v`.
    fn record_cond(&mut self, v: &Val, con: GName, fields: &[u32]) -> Option<Expr> {
        let Global::Con { data, .. } = self.prog.get(con) else {
            return None;
        };
        if !matches!(self.prog.get(*data), Global::Data { cons, .. } if cons.len() == 1) {
            return None;
        }
        let scrut = self.ev.force(v.clone());
        let scrut = self.stand_in(&scrut, 0).unwrap_or(scrut);
        let n = fields.len();
        let mut eqs = Vec::new();
        for (i, l) in fields.iter().enumerate() {
            let want = match self.sorts.get(l) {
                Some(Sort::Int | Sort::Nat) => cirka_smt::Sort::Int,
                Some(Sort::Bool) => cirka_smt::Sort::Bool,
                None => continue,
            };
            let f = self.tr(&Val::var(*l), want, 0);
            let p = self.tr(&projection(&scrut, con, n, i), want, 0);
            eqs.push(Expr::eq(f, p));
        }
        if eqs.is_empty() {
            return None;
        }
        Some(Expr::and(eqs))
    }

    pub fn cond(&mut self, c: &Cond) -> Option<Expr> {
        let b = &self.prog.builtins;
        Some(match c {
            Cond::Con(v, con, fields) => {
                if Some(*con) == b.true_ {
                    self.boolean(v, 0)
                } else if Some(*con) == b.false_ {
                    Expr::negation(self.boolean(v, 0))
                } else if Some(*con) == b.zero {
                    Expr::eq(self.int(v, 0), Expr::Int(0))
                } else if Some(*con) == b.succ && fields.len() == 1 {
                    let f = self.int(&Val::var(fields[0]), 0);
                    Expr::eq(self.int(v, 0), Expr::plus(f, Expr::Int(1)))
                } else {
                    return self.record_cond(v, *con, fields);
                }
            }
            Cond::Lit(v, Lit::Int(n)) => Expr::eq(self.int(v, 0), Expr::Int(*n as i128)),
            Cond::NotLits(v, ls) => {
                let s = self.int(v, 0);
                Expr::and(
                    ls.iter()
                        .filter_map(|l| match l {
                            Lit::Int(n) => {
                                Some(Expr::negation(Expr::eq(s.clone(), Expr::Int(*n as i128))))
                            }
                            _ => None,
                        })
                        .collect(),
                )
            }
            Cond::NotCons(v, cs) => {
                let only = |g: Option<GName>| cs.len() == 1 && Some(cs[0]) == g;
                if only(b.true_) {
                    Expr::negation(self.boolean(v, 0))
                } else if only(b.false_) {
                    self.boolean(v, 0)
                } else if only(b.zero) {
                    Expr::le(Expr::Int(1), self.int(v, 0))
                } else if only(b.succ) {
                    Expr::eq(self.int(v, 0), Expr::Int(0))
                } else {
                    return None;
                }
            }
            Cond::Lit(..) => return None,
        })
    }
}

/// Checks the obligations of `m` at every self-call: first under what the
/// path to each call has learnt, as for any function. Where that fails, the
/// refinements of the parameters (its preconditions among them) may be
/// assumed too (open item 25), but only when every recursive call meets
/// them under the same assumptions: then every call, by induction from the
/// first, which proves them or checks them at run time before the function
/// runs, has parameters that have them. A recursive call whose arguments
/// were only checked at run time (`--contracts=check`, W0507, or W0503)
/// would not do: the function may be a proof that is never run (E0506).
pub fn check(ev: &Ev, solver: &Solver, facts: &Facts, m: &Measure) -> Result<(), Failure> {
    let names = &smt_names(facts);
    let np = match m {
        Measure::Given(g) => g.nparams,
        Measure::Param(i) => i + 1,
    };
    if facts.nparams < np || facts.self_calls.iter().any(|c| c.args.len() < np) {
        return Err(Failure::Partial);
    }
    let at =
        |call: &SelfCall, assumed: usize| decreases(ev, solver, facts, names, m, call, assumed);
    let Some(failure) = facts.self_calls.iter().find_map(|c| at(c, 0).err()) else {
        return Ok(());
    };
    // The parameters every recursive call is applied to.
    let k = facts
        .self_calls
        .iter()
        .map(|c| c.args.len())
        .min()
        .unwrap_or(0)
        .min(facts.param_types.len());
    let params: Vec<Val> = (0..k as u32).map(Val::var).collect();
    if param_refinements(ev, facts, &params).is_empty() {
        return Err(failure);
    }
    for call in &facts.self_calls {
        at(call, k)?;
        if !meets(ev, solver, facts, names, call, k) {
            return Err(failure);
        }
    }
    Ok(())
}

/// Whether `m` decreases at `call`, the refinements of the first `assumed`
/// parameters assumed.
fn decreases(
    ev: &Ev,
    solver: &Solver,
    facts: &Facts,
    names: &HashMap<u32, String>,
    m: &Measure,
    call: &SelfCall,
    assumed: usize,
) -> Result<(), Failure> {
    let np = match m {
        Measure::Given(g) => g.nparams,
        Measure::Param(i) => i + 1,
    };
    let nat = match m {
        Measure::Given(g) => g.nat,
        Measure::Param(i) => facts.sorts.get(&(*i as u32)) == Some(&Sort::Nat),
    };
    let params: Vec<Val> = (0..np.max(assumed) as u32).map(Val::var).collect();
    let mut tr = Tr::new(ev, facts, names);
    let (old, new) = match m {
        Measure::Given(g) => {
            let o = ev.eval(&params[..np], &g.term);
            let n = ev.eval(&call.args[..np], &g.term);
            (tr.int(&o, 0), tr.int(&n, 0))
        }
        Measure::Param(i) => (tr.int(&params[*i], 0), tr.int(&call.args[*i], 0)),
    };
    let mut hyps: Vec<Expr> = call.conds.iter().filter_map(|c| tr.cond(c)).collect();
    for h in param_refinements(ev, facts, &params[..assumed]) {
        hyps.push(tr.boolean(&h, 0));
    }
    let mut goal = vec![Expr::lt(new, old.clone())];
    if !nat {
        goal.push(Expr::le(Expr::Int(0), old));
    }
    hyps.extend(tr.var_hyps());
    let mut q = Query {
        hyps,
        goal: Some(Expr::and(goal)),
    };
    tr.bound_ints(&mut q);
    match solver.prove(&q) {
        Ok(Outcome::Valid) => Ok(()),
        Ok(Outcome::Invalid(model)) => {
            let model = model
                .into_iter()
                .filter(|(k, _)| !k.starts_with(INTERNAL))
                .collect();
            Err(Failure::Counterexample(model))
        }
        Ok(Outcome::Unknown(why)) => Err(Failure::Unknown(why)),
        Err(e) => Err(Failure::Unknown(e)),
    }
}

/// Whether the arguments of `call` have the refinements of the first `k`
/// parameters, where the parameters have them.
fn meets(
    ev: &Ev,
    solver: &Solver,
    facts: &Facts,
    names: &HashMap<u32, String>,
    call: &SelfCall,
    k: usize,
) -> bool {
    let params: Vec<Val> = (0..k as u32).map(Val::var).collect();
    let mut tr = Tr::new(ev, facts, names);
    let mut hyps: Vec<Expr> = call.conds.iter().filter_map(|c| tr.cond(c)).collect();
    for h in param_refinements(ev, facts, &params) {
        hyps.push(tr.boolean(&h, 0));
    }
    let goal: Vec<Expr> = param_refinements(ev, facts, &call.args[..k])
        .iter()
        .map(|h| tr.boolean(h, 0))
        .collect();
    hyps.extend(tr.var_hyps());
    let mut q = Query {
        hyps,
        goal: Some(Expr::and(goal)),
    };
    tr.bound_ints(&mut q);
    matches!(solver.prove(&q), Ok(Outcome::Valid))
}

/// What the refinements of the first `args.len()` parameters say of
/// `args` (each layer, as [`crate::walk::Walker`] assumes them of the
/// parameters).
fn param_refinements(ev: &Ev, facts: &Facts, args: &[Val]) -> Vec<Val> {
    let mut out = Vec::new();
    for (i, ty) in facts.param_types.iter().take(args.len()).enumerate() {
        ev.fuel.set(10_000);
        let tv = ev.eval(&args[..i], ty);
        for (_, p) in crate::walk::subset_layers(ev, &tv) {
            out.push(ev.apply(p, args[i].clone(), Icit::Expl));
        }
    }
    out
}

/// The term without its refinement marks (`primRefine {a} p site e` is
/// `e`) and coercions (`primCoerce {a} {b} w e` is `e`), so that the same
/// value checked at different places is the same SMT term.
pub(crate) fn strip_refine(t: &Term, b: &Builtins) -> Term {
    let refine = b.refine;
    let go = |t: &Term| std::rc::Rc::new(strip_refine(t, b));
    match t {
        Term::App(f, a, i) => {
            if let Term::App(f2, _, _) = f.as_ref()
                && let Term::App(f3, _, _) = f2.as_ref()
                && let Term::App(h, _, _) = f3.as_ref()
                && matches!(h.as_ref(), Term::Global(g) if Some(*g) == refine || Some(*g) == b.coerce)
            {
                return strip_refine(a, b);
            }
            Term::App(go(f), go(a), *i)
        }
        Term::Lam(x, m, i, ty, b) => Term::Lam(x.clone(), *m, *i, ty.clone(), go(b)),
        Term::Let(x, m, ty, v, b) => Term::Let(x.clone(), *m, ty.clone(), go(v), go(b)),
        Term::Case(c) => {
            let mut c2 = c.as_ref().clone();
            c2.scrut = strip_refine(&c.scrut, b);
            for a in &mut c2.alts {
                match a {
                    Alt::Con { body, .. } | Alt::Lit { body, .. } => *body = strip_refine(body, b),
                }
            }
            c2.default = c.default.as_ref().map(|d| strip_refine(d, b));
            Term::Case(std::rc::Rc::new(c2))
        }
        _ => t.clone(),
    }
}

/// The levels of the variables that stand for refined results.
const STAND_IN_LEVEL: u32 = 90_000;

/// The start of the SMT names of opaque values and stand-ins, which no
/// variable's name ([`smt_names`]) has: a variable `t` bound again at
/// level 3 is `t$3`, which was the name of the fourth opaque value too.
const INTERNAL: &str = "~";

/// Whether the term `t` holds `Error` where a value is ([`Tr::key`]): not in
/// the annotations, which do not change what the term computes (the return
/// type and the field types of a match, the binder type of a lambda, the
/// type of a `let`). The projections of the translation ([`projection`])
/// have `Error` there, and every value with a field read back so had no key
/// (BUG-0250, round 6): each occurrence of `width w` or of `length v` was a
/// new unknown, and the invariants of the fields did not reach them. Two
/// keys that are equal are equal in their annotations too, so leaving them
/// out of the check conflates no two values.
fn error_in_value(t: &Term) -> bool {
    match t {
        Term::Error => true,
        Term::Pi(_, _, _, a, b) | Term::App(a, b, _) => error_in_value(a) || error_in_value(b),
        Term::Lam(_, _, _, _, b) => error_in_value(b),
        Term::Let(_, _, _, v, b) => error_in_value(v) || error_in_value(b),
        Term::Case(c) => {
            error_in_value(&c.scrut)
                || c.default.as_ref().is_some_and(error_in_value)
                || c.alts.iter().any(|a| match a {
                    Alt::Con { refine, body, .. } => {
                        refine.iter().any(|(_, t)| error_in_value(t)) || error_in_value(body)
                    }
                    Alt::Lit { body, .. } => error_in_value(body),
                })
        }
        Term::Var(_)
        | Term::Global(_)
        | Term::Type
        | Term::LType
        | Term::Lit(_)
        | Term::Meta(_)
        | Term::InsertedMeta(..) => false,
    }
}

/// Field `i` of `n` of a value of a one-constructor type, as a stuck match
/// on it (the same value wherever it is built, so the same SMT variable).
fn projection(scrut: &Val, con: GName, n: usize, i: usize) -> Val {
    let proj = Rc::new(Case {
        scrut: Term::Var(0),
        ret: Term::Error,
        alts: vec![Alt::Con {
            con,
            fields: (0..n)
                .map(|_| (Name::from("_"), Mult::Many, Term::Error))
                .collect(),
            refine: Vec::new(),
            body: Term::Var((n - 1 - i) as u32),
        }],
        default: None,
    });
    match scrut {
        Val::Neutral(h, sp) => {
            let mut sp2 = sp.clone();
            sp2.push(Elim::Case(Rc::new(Vec::new()), proj));
            Val::Neutral(h.clone(), sp2)
        }
        v => v.clone(),
    }
}
