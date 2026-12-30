//! Passes that remove thunks (FEAT-0112, 04-memory-model.md §4):
//!
//! - [`float_dict_fields`]: fields of top-level constructor values
//!   (type class dictionaries) become globals of their own, so that every
//!   field is atomic and method selection is resolved by
//!   case-of-known-constructor.
//! - [`lambda_lift`]: local functions that are only called saturated
//!   become top-level functions taking their free variables as extra
//!   parameters, so that the strictness analysis and worker/wrapper reach
//!   them (the typical `go` loop of a `where`).
//! - [`strictify`]: uses the strictness analysis of [`crate::ww`] to
//!   evaluate eagerly what is certainly evaluated later: a lazy `let` whose
//!   body is strict in the variable becomes `let!`, and a non-atomic
//!   argument in a strict parameter position of a known function is bound
//!   with `let!` instead of being passed as a thunk.
//!
//! Like GHC with optimization, divergence is treated as strict in every
//! variable (imprecise exceptions): when two errors race, which one is
//! reported may change.

use crate::expr::*;
use crate::opt::{free_vars, freshen, map_children, replace_var, walk};
use crate::ty::*;
use crate::value::{Values, any_var};
use crate::ww::{Analysis, analysis, split_fun};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The type of every binder in `e` (binders are unique).
pub(crate) fn binder_types(e: &Expr) -> HashMap<u32, Binder> {
    let mut m = HashMap::new();
    walk(e, &mut |s| match s {
        Expr::Lam(b, _) | Expr::LetStrict(b, _, _) | Expr::Let(Bind::NonRec(b, _), _) => {
            m.insert(b.id.id, b.clone());
        }
        Expr::Let(Bind::Rec(bs), _) => {
            for (b, _) in bs {
                m.insert(b.id.id, b.clone());
            }
        }
        Expr::Case(_, b, _, alts) => {
            m.insert(b.id.id, b.clone());
            for a in alts {
                if let AltCon::Con(_, fs) = &a.con {
                    for f in fs {
                        m.insert(f.id.id, f.clone());
                    }
                }
            }
        }
        _ => {}
    });
    m
}

/// The type of `e`, given the types of its free variables.
pub(crate) fn type_of(p: &Program, tys: &HashMap<u32, Binder>, e: &Expr) -> Option<Type> {
    Some(match e {
        Expr::Var(x) => tys.get(&x.id)?.ty.clone(),
        Expr::Global(g) => p.bind(g)?.ty.clone(),
        Expr::Lit(l) => l.ty(),
        Expr::Con(k, ts, _) => Type::Con(p.ctor(k)?.0.name.clone(), ts.clone()),
        Expr::App(f, _) => match type_of(p, tys, f)? {
            Type::Fun(_, _, r) => *r,
            _ => return None,
        },
        Expr::TyApp(f, t) => match type_of(p, tys, f)? {
            Type::Forall(v, _, b) => b.subst(&v, t),
            _ => return None,
        },
        Expr::Lam(b, body) => Type::fun(b.mult, b.ty.clone(), type_of(p, tys, body)?),
        Expr::TyLam(v, k, body) => {
            Type::Forall(v.clone(), k.clone(), Box::new(type_of(p, tys, body)?))
        }
        Expr::Let(_, body) | Expr::LetStrict(_, _, body) => type_of(p, tys, body)?,
        Expr::Case(_, _, t, _) | Expr::Cast(_, t) | Expr::Panic(_, t) => t.clone(),
        Expr::Prim(op, ts, _) => op.signature(ts).1,
        Expr::Extern(n, _) => p.extern_decl(n)?.ret.clone(),
    })
}

/// Free type variables of all type annotations in `e` (minus those bound
/// by `Λ`s inside `e`).
fn free_tyvars(e: &Expr, out: &mut Vec<TyVar>) {
    let mut all = Vec::new();
    let mut bound = Vec::new();
    let ty = |t: &Type, all: &mut Vec<TyVar>| t.free_vars(all);
    walk(e, &mut |s| match s {
        Expr::Lam(b, _) | Expr::LetStrict(b, _, _) | Expr::Let(Bind::NonRec(b, _), _) => {
            ty(&b.ty, &mut all)
        }
        Expr::Let(Bind::Rec(bs), _) => bs.iter().for_each(|(b, _)| ty(&b.ty, &mut all)),
        Expr::Case(_, b, t, alts) => {
            ty(&b.ty, &mut all);
            ty(t, &mut all);
            for a in alts {
                if let AltCon::Con(_, fs) = &a.con {
                    fs.iter().for_each(|f| ty(&f.ty, &mut all));
                }
            }
        }
        Expr::TyApp(_, t) | Expr::Cast(_, t) | Expr::Panic(_, t) => ty(t, &mut all),
        Expr::Con(_, ts, _) | Expr::Prim(_, ts, _) => ts.iter().for_each(|t| ty(t, &mut all)),
        Expr::TyLam(v, _, _) => bound.push(v.clone()),
        _ => {}
    });
    for v in all {
        if !bound.contains(&v) && !out.contains(&v) {
            out.push(v);
        }
    }
}

// ---- dictionary fields ----

/// Makes every field of a top-level constructor value atomic by moving
/// non-atomic fields to globals `name$fN`. A constructor under type
/// abstractions (`Λr. Monad$Dict …`, an instance for a type constructor)
/// moves each field to `name$fN = Λr. field`, referenced as `name$fN @r`
/// (BUG-0011). A dictionary reached through `let`s first has those moved to
/// globals `name$lN`, which is the form of a specialized instance with a
/// context (FEAT-0210). Returns the number moved.
pub fn float_dict_fields(p: &mut Program) -> usize {
    let mut new = Vec::new();
    let values = Values::new(p);
    for i in 0..p.binds.len() {
        float_dict_lets(p, i, &mut new, &values);
        let mut tvs: Vec<(TyVar, Kind)> = Vec::new();
        let mut e = &p.binds[i].expr;
        while let Expr::TyLam(v, k, x) = e {
            tvs.push((v.clone(), k.clone()));
            e = x;
        }
        let Expr::Con(k, ts, args) = e else {
            continue;
        };
        if args.iter().all(|a| a.is_atom()) {
            continue;
        }
        let Some((d, ci)) = p.ctor(k) else { continue };
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|(v, _)| v.clone())
            .zip(ts.iter().cloned())
            .collect();
        let fields: Vec<Type> = d.ctors[ci].fields.iter().map(|f| f.subst_all(&s)).collect();
        let name = p.binds[i].name.clone();
        let span = p.binds[i].span;
        let mut atoms = Vec::new();
        for (j, (a, ft)) in args.iter().zip(fields).enumerate() {
            if a.is_atom() {
                atoms.push(a.clone());
                continue;
            }
            let g = format!("{name}$f{j}");
            let mut r = Expr::Global(g.clone());
            let mut expr = a.clone();
            let mut ty = ft;
            for (v, k) in tvs.iter().rev() {
                expr = Expr::TyLam(v.clone(), k.clone(), Box::new(expr));
                ty = Type::Forall(v.clone(), k.clone(), Box::new(ty));
            }
            for (v, _) in &tvs {
                r = Expr::TyApp(Box::new(r), Type::Var(v.clone()));
            }
            atoms.push(r);
            new.push(TopBind {
                name: g,
                ty,
                expr,
                span,
            });
        }
        let mut con = Expr::Con(k.clone(), ts.clone(), atoms);
        for (v, k) in tvs.into_iter().rev() {
            con = Expr::TyLam(v, k, Box::new(con));
        }
        p.binds[i].expr = con;
    }
    let n = new.len();
    p.binds.extend(new);
    n
}

/// Moves the `let`s around the dictionary constructor of bind `i` to globals.
/// A strict `let` must bind a value, so that nothing runs earlier or later
/// (one that building evaluates nothing, [`Values::value`], BUG-0339: a
/// global evaluates when first used, not where the binding was). The only
/// variables there are the chain's own bindings: a strict one, and a lazy
/// one of a value, are evaluated; a lazy one of anything else may be a
/// thunk, which a strict field would evaluate (BUG-0340).
fn float_dict_lets(p: &mut Program, i: usize, new: &mut Vec<TopBind>, values: &Values) {
    let mut tvs: Vec<(TyVar, Kind)> = Vec::new();
    let mut lets: Vec<(Binder, Expr)> = Vec::new();
    let mut ev: HashSet<u32> = HashSet::new();
    let mut e = &p.binds[i].expr;
    while let Expr::TyLam(v, k, x) = e {
        tvs.push((v.clone(), k.clone()));
        e = x;
    }
    loop {
        match e {
            Expr::Let(Bind::NonRec(b, rhs), body) => {
                if values.value(rhs, &|x: &Id| ev.contains(&x.id)) {
                    ev.insert(b.id.id);
                }
                lets.push((b.clone(), (**rhs).clone()));
                e = body;
            }
            Expr::LetStrict(b, rhs, body)
                if rhs.is_value() && values.value(rhs, &|x: &Id| ev.contains(&x.id)) =>
            {
                ev.insert(b.id.id);
                lets.push((b.clone(), (**rhs).clone()));
                e = body;
            }
            _ => break,
        }
    }
    let Expr::Con(k, _, _) = e else { return };
    if lets.is_empty() || !k.ends_with("$Dict") {
        return;
    }
    let mut con = e.clone();
    let name = p.binds[i].name.clone();
    let span = p.binds[i].span;
    let mut moved: Vec<(u32, Expr)> = Vec::new();
    for (j, (b, mut rhs)) in lets.into_iter().enumerate() {
        for (x, r) in &moved {
            rhs = replace_var(rhs, *x, r);
        }
        let g = format!("{name}$l{j}");
        let mut r = Expr::Global(g.clone());
        for (v, _) in &tvs {
            r = Expr::TyApp(Box::new(r), Type::Var(v.clone()));
        }
        let mut expr = rhs;
        let mut ty = b.ty;
        for (v, k) in tvs.iter().rev() {
            expr = Expr::TyLam(v.clone(), k.clone(), Box::new(expr));
            ty = Type::Forall(v.clone(), k.clone(), Box::new(ty));
        }
        new.push(TopBind {
            name: g,
            ty,
            expr,
            span,
        });
        moved.push((b.id.id, r));
    }
    for (x, r) in &moved {
        con = replace_var(con, *x, r);
    }
    for (v, k) in tvs.into_iter().rev() {
        con = Expr::TyLam(v, k, Box::new(con));
    }
    p.binds[i].expr = con;
}

// ---- lambda lifting ----

/// Free variables a lifted function may take as extra parameters.
const MAX_LIFT_PARAMS: usize = 5;

/// Lifts local functions that are only called saturated to top level.
/// Returns the number of lifted functions.
pub fn lambda_lift(p: &mut Program, next: &mut u32) -> usize {
    let mut names: HashSet<String> = p.binds.iter().map(|b| b.name.clone()).collect();
    // Type class dictionaries (data types built by a `…$Dict` constructor).
    let dict_types: HashSet<String> = p
        .datas
        .iter()
        .filter(|d| d.ctors.len() == 1 && d.ctors[0].name.ends_with("$Dict"))
        .map(|d| d.name.clone())
        .collect();
    let mut lifted = 0;
    let mut i = 0;
    while i < p.binds.len() {
        let e = p.binds[i].expr.clone();
        let mut l = Lifter {
            dict_types: &dict_types,
            tys: binder_types(&e),
            scope: Vec::new(),
            owner: p.binds[i].name.clone(),
            names: &mut names,
            out: Vec::new(),
        };
        let e = l.expr(e);
        let span = p.binds[i].span;
        let out = std::mem::take(&mut l.out);
        if !out.is_empty() {
            lifted += out.len();
            p.binds[i].expr = e;
            for (name, ty, expr) in out {
                let expr = freshen(&expr, next);
                p.binds.push(TopBind {
                    name,
                    ty,
                    expr,
                    span,
                });
            }
        }
        i += 1;
    }
    lifted
}

/// The top-level name of local function `local` of `owner`, the `k`th
/// candidate (`k` from 1): `owner$local`, then `owner$local2`, …. A name
/// in a form the splits give their workers ([`crate::ww::is_split_form`])
/// gets a `_` at its end, so that no lifted function passes for a worker
/// and its owner for a wrapper (BUG-0284, ADR-362).
pub fn lifted_name(owner: &str, local: &str, k: usize) -> String {
    let mut name = if k == 1 {
        format!("{owner}${local}")
    } else {
        format!("{owner}${local}{k}")
    };
    if crate::ww::is_split_form(&name) {
        name.push('_');
    }
    name
}

/// A `let(rec)` group and its body.
type Group = (Vec<(Binder, Expr)>, Expr);

struct Lifter<'a> {
    dict_types: &'a HashSet<String>,
    tys: HashMap<u32, Binder>,
    /// Type variables bound by enclosing `Λ`s.
    scope: Vec<(TyVar, Kind)>,
    owner: String,
    names: &'a mut HashSet<String>,
    out: Vec<(String, Type, Expr)>,
}

impl Lifter<'_> {
    fn expr(&mut self, e: Expr) -> Expr {
        match e {
            Expr::TyLam(v, k, b) => {
                self.scope.push((v.clone(), k.clone()));
                let b = self.expr(*b);
                self.scope.pop();
                Expr::TyLam(v, k, Box::new(b))
            }
            // The group is lifted before its body, so that local functions
            // of the body calling it see a top-level function, not a free
            // variable they would have to take as a parameter.
            Expr::Let(Bind::NonRec(b, r), body) => {
                let r = self.expr(*r);
                self.lift(vec![(b, r)], *body, false)
            }
            Expr::Let(Bind::Rec(bs), body) => {
                let bs = bs.into_iter().map(|(b, r)| (b, self.expr(r))).collect();
                self.lift(bs, *body, true)
            }
            e => map_children(e, &mut |c| self.expr(c)),
        }
    }

    /// `let(rec) bs in body`, with the group lifted when possible; the body
    /// is processed afterwards.
    fn lift(&mut self, bs: Vec<(Binder, Expr)>, body: Expr, rec: bool) -> Expr {
        match self.try_lift(bs, body) {
            Ok(body) => self.expr(body),
            Err((bs, body)) => {
                let body = self.expr(body);
                if rec {
                    Expr::Let(Bind::Rec(bs), Box::new(body))
                } else {
                    let (b, r) = bs.into_iter().next().unwrap();
                    Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(body))
                }
            }
        }
    }

    /// The body with the group lifted, or the group and body unchanged.
    fn try_lift(&mut self, bs: Vec<(Binder, Expr)>, body: Expr) -> Result<Expr, Group> {
        let keep = |bs: Vec<(Binder, Expr)>, body: Expr| Err((bs, body));
        let mut arity = HashMap::new();
        for (b, r) in &bs {
            let (_, xs, _) = split_fun(r);
            if xs.is_empty() || b.mult != Mult::Many {
                return keep(bs, body);
            }
            arity.insert(b.id.id, xs.len());
        }
        let mut fvs = BTreeSet::new();
        for (_, r) in &bs {
            fvs.extend(free_vars(r));
        }
        for b in arity.keys() {
            fvs.remove(b);
        }
        if fvs.len() > MAX_LIFT_PARAMS {
            return keep(bs, body);
        }
        let mut params = Vec::new();
        for v in &fvs {
            match self.tys.get(v) {
                Some(b) if b.mult == Mult::Many => params.push(b.clone()),
                _ => return keep(bs, body),
            }
        }
        if !bs.iter().all(|(_, r)| saturated(r, &arity)) || !saturated(&body, &arity) {
            return keep(bs, body);
        }
        let mut ftv = Vec::new();
        for (b, r) in &bs {
            b.ty.free_vars(&mut ftv);
            free_tyvars(r, &mut ftv);
        }
        for b in &params {
            b.ty.free_vars(&mut ftv);
        }
        if !ftv.iter().all(|v| self.scope.iter().any(|(s, _)| s == v)) {
            return keep(bs, body);
        }
        let tvs: Vec<(TyVar, Kind)> = self
            .scope
            .iter()
            .filter(|(v, _)| ftv.contains(v))
            .cloned()
            .collect();
        // Each function's own type parameters and dictionary parameters
        // come first in the lifted function
        // (`Λouter. Λown. λdicts. λcaptured. λrest. body`), so that its
        // calls keep the shape `f @τ̄ d… e…` the specializer looks for.
        let mut owns = Vec::new();
        for (b, r) in &bs {
            let mut own = Vec::new();
            let mut inner = r;
            while let Expr::TyLam(v, k, x) = inner {
                own.push((v.clone(), k.clone()));
                inner = x;
            }
            let mut ity = b.ty.clone();
            for (w, _) in &own {
                match ity {
                    Type::Forall(v, _, t) => ity = t.subst(&v, &Type::Var(w.clone())),
                    _ => return keep(bs, body),
                }
            }
            let mut dicts = Vec::new();
            while let Expr::Lam(x, rest) = inner
                && matches!(&x.ty, Type::Con(d, _) if self.dict_types.contains(d))
            {
                let Type::Fun(_, _, t) = ity else {
                    return keep(bs, body);
                };
                dicts.push(x.clone());
                ity = *t;
                inner = rest;
            }
            owns.push((own, dicts, inner.clone(), ity));
        }
        // The head replacing each function of the group, and the number of
        // its dictionary arguments.
        let mut heads = Vec::new();
        for ((b, _), (_, dicts, _, _)) in bs.iter().zip(&owns) {
            let mut name = lifted_name(&self.owner, &b.id.name, 1);
            let mut k = 1;
            while self.names.contains(&name) {
                k += 1;
                name = lifted_name(&self.owner, &b.id.name, k);
            }
            self.names.insert(name.clone());
            heads.push((b.id.id, name, dicts.len()));
        }
        let outer: Vec<Type> = tvs.iter().map(|(v, _)| Type::Var(v.clone())).collect();
        let subst = |e: Expr| replace_heads(e, &heads, &outer, &params);
        for ((own, dicts, inner, ity), (_, name, _)) in owns.into_iter().zip(&heads) {
            let mut e = subst(inner);
            let mut ty = ity;
            for x in dicts.iter().chain(&params).rev() {
                e = Expr::Lam(x.clone(), Box::new(e));
                ty = Type::fun(Mult::Many, x.ty.clone(), ty);
            }
            for (v, k) in tvs.iter().chain(&own).rev() {
                e = Expr::TyLam(v.clone(), k.clone(), Box::new(e));
                ty = Type::Forall(v.clone(), k.clone(), Box::new(ty));
            }
            self.out.push((name.clone(), ty, e));
        }
        Ok(subst(body))
    }
}

/// Replaces each call `x @τ̄ d… e…` of a lifted function `x` (heads: its
/// id, global name and number of dictionary arguments) by
/// `g @outer @τ̄ d… captured… e…`. The calls are saturated ([`saturated`]).
fn replace_heads(
    e: Expr,
    heads: &[(u32, String, usize)],
    outer: &[Type],
    params: &[Binder],
) -> Expr {
    // The whole chain `x @τ̄ a…` is matched before recursing, so that `x`
    // is never replaced apart from its type arguments.
    let rec = |c: Expr| replace_heads(c, heads, outer, params);
    let mut n = 0;
    let mut g = &e;
    while let Expr::App(f, _) = g {
        n += 1;
        g = f;
    }
    let mut ntys = 0;
    while let Expr::TyApp(f, _) = g {
        ntys += 1;
        g = f;
    }
    let target = match g {
        Expr::Var(x) => heads.iter().find(|(id, _, nd)| *id == x.id && n >= *nd),
        _ => None,
    };
    let Some((_, name, nd)) = target else {
        return map_children(e, &mut |c| rec(c));
    };
    let mut args = Vec::new();
    let mut h = e;
    while let Expr::App(f, a) = h {
        args.push(rec(*a));
        h = *f;
    }
    args.reverse();
    let mut tys = Vec::new();
    while let Expr::TyApp(f, t) = h {
        tys.push(t);
        h = *f;
    }
    tys.reverse();
    debug_assert_eq!(tys.len(), ntys);
    let mut call = Expr::Global(name.clone());
    for t in outer.iter().cloned().chain(tys) {
        call = Expr::TyApp(Box::new(call), t);
    }
    let rest = args.split_off(*nd);
    let captured = params.iter().map(|x| Expr::Var(x.id.clone()));
    Expr::app(call, args.into_iter().chain(captured).chain(rest))
}

/// Every occurrence in `e` of a function of `arity` is the head of a call
/// with at least that many arguments.
fn saturated(e: &Expr, arity: &HashMap<u32, usize>) -> bool {
    let mut args = Vec::new();
    let mut h = e;
    loop {
        match h {
            Expr::App(f, a) => {
                args.push(&**a);
                h = f;
            }
            Expr::TyApp(f, _) => h = f,
            _ => break,
        }
    }
    if let Expr::Var(x) = h
        && let Some(n) = arity.get(&x.id)
    {
        return args.len() >= *n && args.iter().all(|a| saturated(a, arity));
    }
    if !std::ptr::eq(h, e) {
        // A chain of applications whose head is not a lifted function.
        return saturated(h, arity) && args.iter().all(|a| saturated(a, arity));
    }
    match e {
        Expr::Var(x) => !arity.contains_key(&x.id),
        Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => true,
        Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
            a.iter().all(|x| saturated(x, arity))
        }
        Expr::App(..) | Expr::TyApp(..) => unreachable!("handled above"),
        Expr::TyLam(_, _, x) | Expr::Cast(x, _) | Expr::Lam(_, x) => saturated(x, arity),
        Expr::Let(Bind::NonRec(_, r), b) | Expr::LetStrict(_, r, b) => {
            saturated(r, arity) && saturated(b, arity)
        }
        Expr::Let(Bind::Rec(bs), b) => {
            bs.iter().all(|(_, r)| saturated(r, arity)) && saturated(b, arity)
        }
        Expr::Case(s, _, _, alts) => {
            saturated(s, arity) && alts.iter().all(|a| saturated(&a.rhs, arity))
        }
    }
}

// ---- let-to-let! and strict arguments ----

/// Evaluates eagerly what is certainly evaluated: lazy `let`s whose body
/// is strict in the variable, and non-atomic arguments in strict
/// parameter positions of top-level functions. Returns the number of
/// thunks avoided.
pub fn strictify(p: &mut Program, next: &mut u32) -> usize {
    let a = analysis(p);
    let values = Values::new(p);
    let mut out = Vec::new();
    let mut n = 0;
    for b in &p.binds {
        let mut s = Strictifier {
            a: &a,
            values: &values,
            tys: binder_types(&b.expr),
            next: *next,
            count: 0,
        };
        out.push(s.expr(b.expr.clone()));
        *next = s.next;
        n += s.count;
    }
    for (b, e) in p.binds.iter_mut().zip(out) {
        b.expr = e;
    }
    n
}

struct Strictifier<'a, 'p> {
    a: &'a Analysis<'p>,
    /// The one judgment of values (BUG-0339).
    values: &'a Values,
    tys: HashMap<u32, Binder>,
    next: u32,
    count: usize,
}

impl Strictifier<'_, '_> {
    /// A value that needs no evaluation ([`Expr::is_value`] in form, and
    /// building it evaluates nothing, [`Values::value`], BUG-0339): a
    /// constructor holding a CAF in a strict field is evaluated as early
    /// as any other expression its context forces.
    fn value(&self, e: &Expr) -> bool {
        e.is_value() && self.values.value(e, &any_var)
    }

    fn expr(&mut self, e: Expr) -> Expr {
        match e {
            Expr::Let(Bind::NonRec(b, r), body) => {
                let r = self.expr(*r);
                let body = self.expr(*body);
                let forced = self.a.expr(&body).is_none_or(|s| s.contains(&b.id.id));
                if forced && b.mult == Mult::Many && !self.value(&r) && !b.ty.is_unboxed() {
                    self.count += 1;
                    Expr::LetStrict(b, Box::new(r), Box::new(body))
                } else {
                    Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(body))
                }
            }
            Expr::App(..) => self.app(e),
            e => map_children(e, &mut |c| self.expr(c)),
        }
    }

    /// A call: non-atomic arguments in strict positions of a known
    /// top-level function are evaluated before the call.
    fn app(&mut self, e: Expr) -> Expr {
        let (h, args) = e.into_args();
        let mut g = &h;
        while let Expr::TyApp(x, _) = g {
            g = x;
        }
        // The callee's demands follow the effect of any argument (06-ir.md
        // §1.8): an unboxed one is evaluated at the call; a boxed one is
        // counted too, to stay safe.
        let strict = match g {
            Expr::Global(name) if !args.iter().any(|a| self.a.barrier(a)) => {
                match self.a.strict.get(name) {
                    Some((n, st)) if args.len() >= *n => st.clone(),
                    _ => Vec::new(),
                }
            }
            _ => Vec::new(),
        };
        let params = if strict.iter().any(|s| *s) {
            type_of(self.a.p, &self.tys, &h)
                .map(|t| t.split_fun().0)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let h = self.expr(h);
        let mut binds = Vec::new();
        let mut call = h;
        for (i, a) in args.into_iter().enumerate() {
            let a = self.expr(a);
            let eager = strict.get(i).copied().unwrap_or(false) && !a.is_atom() && !self.value(&a);
            let a = match params.get(i) {
                Some((Mult::Many, t)) if eager && !t.is_unboxed() && no_forall(t) => {
                    let x = Binder::new(Id::new("s", self.next), Mult::Many, t.clone());
                    self.next += 1;
                    self.tys.insert(x.id.id, x.clone());
                    self.count += 1;
                    binds.push((x.clone(), a));
                    Expr::Var(x.id)
                }
                _ => a,
            };
            call = Expr::App(Box::new(call), Box::new(a));
        }
        for (x, a) in binds.into_iter().rev() {
            call = Expr::LetStrict(x, Box::new(a), Box::new(call));
        }
        call
    }
}

/// Parameter types after the leading `Λ`s were applied (a polymorphic
/// argument is passed as is).
fn no_forall(t: &Type) -> bool {
    !matches!(t, Type::Forall(..))
}

// ---- speculation ----

/// Evaluates now what is cheap and cannot fail (FEAT-0083, GHC's
/// `exprOkForSpeculation`): a lazy `let` becomes `let!`, and a non-atomic
/// argument in a lazy position of a call or a constructor is bound by
/// `let!` before it ([`crate::ww::Spec::ok`]). The value is the same and
/// nothing can fail, so only the cost changes: a little work that may go
/// unused instead of a thunk to build, force and free. Runs after
/// float-in, so that a binding that only some paths use is evaluated on
/// those paths only. Returns the number of thunks avoided.
pub fn speculate(p: &mut Program, next: &mut u32) -> usize {
    let spec = crate::ww::Spec::new(p);
    let whnf = crate::ww::whnf_params(p);
    let mut out = Vec::new();
    let mut n = 0;
    for b in &p.binds {
        // A top-level constructor stays one (a static value).
        let mut top = &b.expr;
        while let Expr::TyLam(_, _, x) = top {
            top = x;
        }
        if matches!(top, Expr::Con(..)) {
            out.push(None);
            continue;
        }
        let mut s = Speculator {
            spec: &spec,
            tys: binder_types(&b.expr),
            ev: HashSet::new(),
            done: HashSet::new(),
            next: *next,
            count: 0,
        };
        // Parameters that every call passes evaluated (FEAT-0066), counted
        // as the analysis counts them (`value_params`, BUG-0339).
        let (xs, _) = crate::ww::value_params(&b.expr);
        if let Some(w) = whnf.get(&b.name) {
            for (x, ok) in xs.iter().zip(w) {
                if *ok {
                    s.evaluated(x);
                }
            }
        }
        let e = s.expr(b.expr.clone());
        *next = s.next;
        n += s.count;
        out.push((s.count > 0).then_some(e));
    }
    for (b, e) in p.binds.iter_mut().zip(out) {
        if let Some(e) = e {
            b.expr = e;
        }
    }
    n
}

struct Speculator<'a, 'p> {
    spec: &'a crate::ww::Spec<'p>,
    tys: HashMap<u32, Binder>,
    /// Unrestricted variables known to be evaluated (binders are unique).
    ev: HashSet<u32>,
    /// Strict bindings made by this pass (their right-hand side was
    /// checked).
    done: HashSet<u32>,
    next: u32,
    count: usize,
}

impl Speculator<'_, '_> {
    /// A value in form whose building evaluates nothing (BUG-0339), as
    /// [`Strictifier::value`].
    fn value(&self, e: &Expr) -> bool {
        e.is_value() && self.spec.values.value(e, &any_var)
    }

    /// Records that `b` is bound to an evaluated value. A linear variable
    /// is left out: a speculated expression never uses one, so that it
    /// can be bound to an unrestricted variable.
    fn evaluated(&mut self, b: &Binder) {
        if b.mult == Mult::Many {
            self.ev.insert(b.id.id);
        }
    }

    /// Whether evaluating `e` now is cheap and cannot fail.
    fn cheap(&self, e: &Expr) -> bool {
        self.spec
            .ok(e, &self.ev, &self.done, crate::ww::SPEC_THUNK_SIZE)
    }

    /// A constructor whose strict fields are atoms: the code generator
    /// builds it right away in a lazy position anyway (its lazy fields
    /// become thunks either way), so binding it strictly gains nothing.
    fn built_anyway(&self, e: &Expr) -> bool {
        let Expr::Con(c, ts, args) = e else {
            return false;
        };
        self.spec
            .evaluated_fields(c, ts)
            .is_some_and(|ev| args.iter().zip(ev).all(|(a, ev)| !ev || a.is_atom()))
    }

    fn expr(&mut self, e: Expr) -> Expr {
        match e {
            Expr::Lam(b, body) => {
                if b.ty.is_unboxed() {
                    self.evaluated(&b);
                }
                Expr::Lam(b, Box::new(self.expr(*body)))
            }
            Expr::Let(Bind::NonRec(b, r), body) => {
                let r = self.expr(*r);
                let cheap = b.mult == Mult::Many && self.cheap(&r);
                // A value bound lazily is built now, and an unboxed value
                // is computed now.
                if cheap || b.ty.is_unboxed() {
                    self.evaluated(&b);
                }
                let strict =
                    cheap && !self.value(&r) && !self.built_anyway(&r) && !b.ty.is_unboxed();
                if strict {
                    self.count += 1;
                    self.done.insert(b.id.id);
                }
                let body = self.expr(*body);
                if strict {
                    Expr::LetStrict(b, Box::new(r), Box::new(body))
                } else {
                    Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(body))
                }
            }
            Expr::LetStrict(b, r, body) => {
                let r = self.expr(*r);
                self.evaluated(&b);
                Expr::LetStrict(b, Box::new(r), Box::new(self.expr(*body)))
            }
            Expr::Case(s, b, t, alts) => {
                let s = self.expr(*s);
                self.evaluated(&b);
                let alts = alts
                    .into_iter()
                    .map(|a| {
                        if let AltCon::Con(c, fs) = &a.con {
                            for f in self.spec.evaluated_binders(c, fs) {
                                self.evaluated(f);
                            }
                        }
                        Alt {
                            con: a.con,
                            rhs: self.expr(a.rhs),
                        }
                    })
                    .collect();
                Expr::Case(Box::new(s), b, t, alts)
            }
            Expr::App(..) => self.app(e),
            Expr::Con(c, ts, args) => self.con(c, ts, args),
            e => map_children(e, &mut |c| self.expr(c)),
        }
    }

    /// A call: cheap arguments are evaluated before it, in the parameter
    /// positions that take an unrestricted value.
    fn app(&mut self, e: Expr) -> Expr {
        let (h, args) = e.into_args();
        let h = self.expr(h);
        let params = type_of(self.spec.p, &self.tys, &h)
            .map(|t| t.split_fun().0)
            .unwrap_or_default();
        let mut binds = Vec::new();
        let mut call = h;
        for (i, a) in args.into_iter().enumerate() {
            let mut a = self.expr(a);
            if matches!(params.get(i), Some((Mult::Many, _))) {
                a = self.bind_cheap(a, &mut binds);
            }
            call = Expr::App(Box::new(call), Box::new(a));
        }
        wrap_strict(binds, call)
    }

    /// A constructor: cheap arguments of its lazy fields are evaluated
    /// before it (its strict fields are evaluated anyway).
    fn con(&mut self, c: String, ts: Vec<Type>, args: Vec<Expr>) -> Expr {
        let args: Vec<Expr> = args.into_iter().map(|a| self.expr(a)).collect();
        let Some(evaluated) = self.spec.evaluated_fields(&c, &ts) else {
            return Expr::Con(c, ts, args);
        };
        let mut binds = Vec::new();
        let args = args
            .into_iter()
            .zip(evaluated)
            .map(|(a, ev)| {
                if ev {
                    a
                } else {
                    self.bind_cheap(a, &mut binds)
                }
            })
            .collect();
        wrap_strict(binds, Expr::Con(c, ts, args))
    }

    /// `a` in a lazy position: a fresh variable bound to it in `binds`
    /// when it would be a thunk and is cheap.
    fn bind_cheap(&mut self, a: Expr, binds: &mut Vec<(Binder, Expr)>) -> Expr {
        if a.is_atom() || self.value(&a) || self.built_anyway(&a) || !self.cheap(&a) {
            return a;
        }
        let Some(t) = type_of(self.spec.p, &self.tys, &a) else {
            return a;
        };
        if t.is_unboxed() || !no_forall(&t) {
            return a;
        }
        let x = Binder::new(Id::new("sp", self.next), Mult::Many, t);
        self.next += 1;
        self.tys.insert(x.id.id, x.clone());
        self.ev.insert(x.id.id);
        self.done.insert(x.id.id);
        self.count += 1;
        let v = Expr::Var(x.id.clone());
        binds.push((x, a));
        v
    }
}

/// `let! x₁ = e₁ in … let! xₙ = eₙ in body`.
fn wrap_strict(binds: Vec<(Binder, Expr)>, body: Expr) -> Expr {
    binds.into_iter().rev().fold(body, |body, (x, a)| {
        Expr::LetStrict(x, Box::new(a), Box::new(body))
    })
}

// ---- float-in ----

/// Moves lazy `let`s down past `let!`s and into the only `case`
/// alternative that uses them, so that a loop does not allocate (box or
/// thunk) on every iteration what only its exit uses. A binding used by
/// several alternatives is copied into each when that pays
/// ([`worth_copying`]): an alternative that scrutinizes it then evaluates
/// it in place, without a thunk (FEAT-0064), and the paths that do not use
/// it allocate nothing (BUG-0035). A binding used only by the value of the
/// next `let!` moves into it when it reaches an alternative there. Returns
/// the number of changes: bindings moved into an alternative, and strict
/// bindings of constructor values made lazy. The simplifier must run after
/// either (BUG-0032): it removes a dead lazy binding, but not a dead strict
/// one, which would keep the values of its fields shared.
pub fn float_in(p: &mut Program, next: &mut u32) -> usize {
    float_in_counted(p, next, &mut crate::ww::JointCost::default())
}

/// [`float_in`], adding the rounds and work of its analysis of evaluated
/// parameters and results to `cost`
/// ([`crate::ww::whnf_params_and_results_counted`], BUG-0339).
///
/// Only the bindings that `main` and the callback handlers reach
/// (`opt::live_globals`, one set per call) are analysed and rewritten:
/// the calls in the others never run, so they do not count, and the facts
/// the analysis gives for the others are vacuous. Rewritten with them, a
/// dead body would stay in the program with its meaning changed (a later
/// pass using it would be BUG-0340's hole again); it stays as it is, as
/// the simplifier leaves it, until `opt::dce_globals` removes it.
pub fn float_in_counted(p: &mut Program, next: &mut u32, cost: &mut crate::ww::JointCost) -> usize {
    let mut n = 0;
    let values = Values::new(p);
    // The bindings that can run; the same set for the analysis and the
    // rewrite below.
    let live = crate::opt::live_globals(p);
    // With the results: a loop passes on what a worker returned it
    // (BUG-0339's a56).
    let (whnf, results) = crate::ww::whnf_params_and_results_counted(p, live.as_ref(), cost);
    // The parameters as the analysis counts them, through every `Λ`
    // (`value_params`, BUG-0339), for the calls `taken_results` finds.
    let arity: HashMap<String, usize> = p
        .binds
        .iter()
        .map(|b| (b.name.clone(), crate::ww::value_params(&b.expr).0.len()))
        .filter(|(_, k)| *k > 0)
        .collect();
    let k = Known {
        values: &values,
        arity: &arity,
        results: &results,
    };
    for b in &mut p.binds {
        // Dead: its facts mean nothing, and it keeps its body.
        if live.as_ref().is_some_and(|l| !l.contains(&b.name)) {
            continue;
        }
        // The variables known to be evaluated (binders are unique, so the
        // set needs no scopes): the parameters every call passes
        // evaluated (FEAT-0066), and what the walk binds evaluated.
        let mut ev: HashSet<u32> = HashSet::new();
        if let Some(w) = whnf.get(&b.name) {
            let (xs, _) = crate::ww::value_params(&b.expr);
            for (x, ok) in xs.iter().zip(w) {
                if *ok {
                    ev.insert(x.id.id);
                }
            }
        }
        let e = std::mem::replace(&mut b.expr, Expr::Lit(Lit::Unit));
        b.expr = float_expr(e, &mut n, next, &k, &mut ev);
    }
    n
}

/// What float-in knows of the program: the one judgment of values, and
/// the evaluated results of the functions returning unboxed tuples
/// ([`crate::ww::whnf_params_and_results`]) with the number of parameters
/// of each top-level function, to find the calls a `case` takes apart.
struct Known<'a> {
    values: &'a Values,
    arity: &'a HashMap<String, usize>,
    results: &'a HashMap<String, Vec<bool>>,
}

/// Bindings at most this large (Core nodes) are copied into alternatives
/// that scrutinize them.
const COPY_SIZE: usize = 40;

/// At most this much code (Core nodes) is added by the copies of a binding
/// that some path does not use (BUG-0035).
const COPY_BUDGET: usize = 240;

/// `ev` holds the variables known to be evaluated where `e` is (binders
/// are unique); the walk adds those it binds evaluated.
fn float_expr(
    e: Expr,
    n: &mut usize,
    next: &mut u32,
    k: &Known<'_>,
    ev: &mut HashSet<u32>,
) -> Expr {
    let values = k.values;
    match e {
        Expr::Let(Bind::NonRec(b, r), body) if b.mult == Mult::Many => {
            let r = float_expr(*r, n, next, k, ev);
            // A value bound lazily is built as one; an unboxed value is
            // computed.
            if b.ty.is_unboxed() || values.value(&r, &|x: &Id| ev.contains(&x.id)) {
                ev.insert(b.id.id);
            }
            let body = float_expr(*body, n, next, k, ev);
            sink(b, r, body, n, next)
        }
        // A constructor of atoms that is a value: binding it strictly or
        // lazily is the same (FEAT-0065: the boxes rebuilt by a product
        // wrapper). Made lazy, it is a change even when it stays in place
        // (BUG-0032). Not when building it evaluates something (BUG-0339):
        // a CAF in a strict field may fail, and so may a variable that may
        // be a thunk (a parameter, a lazy field), and a lazy binding nothing
        // uses would never evaluate it.
        Expr::LetStrict(b, r, body) => {
            let lazy = b.mult == Mult::Many
                && matches!(&*r, Expr::Con(_, _, a) if a.iter().all(Expr::is_atom))
                && values.value(&r, &|x: &Id| ev.contains(&x.id));
            let r = if lazy {
                *r
            } else {
                float_expr(*r, n, next, k, ev)
            };
            ev.insert(b.id.id);
            let body = float_expr(*body, n, next, k, ev);
            if lazy {
                *n += 1;
                sink(b, r, body, n, next)
            } else {
                Expr::LetStrict(b, Box::new(r), Box::new(body))
            }
        }
        Expr::Lam(b, body) => {
            if b.ty.is_unboxed() {
                ev.insert(b.id.id);
            }
            Expr::Lam(b, Box::new(float_expr(*body, n, next, k, ev)))
        }
        Expr::Case(s, cb, t, alts) => {
            let s = float_expr(*s, n, next, k, ev);
            ev.insert(cb.id.id);
            // The results of the call an unboxed tuple's `case` takes
            // apart, which it returns evaluated.
            let taken = crate::ww::taken_results(&s, |g| k.arity.get(g).copied(), k.results);
            let alts = alts
                .into_iter()
                .map(|a| {
                    if let AltCon::Con(c, fs) = &a.con {
                        // The fields its building computed, the field of a
                        // newtype (the evaluated scrutinee), and the fields
                        // of an unboxed tuple that the call returns
                        // evaluated.
                        let computed = values.computed_fields(c);
                        let newtype = values.is_newtype_ctor(c);
                        let tuple = crate::cpr::is_utup(c);
                        for (j, f) in fs.iter().enumerate() {
                            let comp =
                                computed.is_some_and(|cs| cs.get(j).copied().unwrap_or(false));
                            let returned =
                                tuple && taken.is_some_and(|t| t.get(j).copied().unwrap_or(false));
                            if newtype || comp || returned || f.ty.is_unboxed() {
                                ev.insert(f.id.id);
                            }
                        }
                    }
                    Alt {
                        con: a.con,
                        rhs: float_expr(a.rhs, n, next, k, ev),
                    }
                })
                .collect();
            Expr::Case(Box::new(s), cb, t, alts)
        }
        e => map_children(e, &mut |c| float_expr(c, n, next, k, ev)),
    }
}

/// Whether `r` may be copied: without closures (copying a closure or a
/// local function would duplicate code that may be large once lifted).
fn copyable(r: &Expr) -> bool {
    let mut ok = true;
    walk(r, &mut |s| {
        if matches!(s, Expr::Lam(..) | Expr::Let(Bind::Rec(_), _)) {
            ok = false;
        }
    });
    ok
}

/// Whether copying `let x = r` into the several alternatives `users` that
/// use `x` pays: one of them scrutinizes `x`, so that its copy is
/// evaluated in place (FEAT-0064; small bindings only), or some path
/// through the alternatives does not use `x`, and then allocates nothing
/// (BUG-0035; within a budget of copied code).
fn worth_copying(r: &Expr, alts: &[Alt], users: &[usize], x: u32) -> bool {
    if !copyable(r) {
        return false;
    }
    let size = crate::opt::size(r);
    let forced = || users.iter().any(|&i| forces(&alts[i].rhs, x));
    let spared =
        || users.len() < alts.len() || users.iter().any(|&i| !used_on_every_path(&alts[i].rhs, x));
    let uses: usize = users.iter().map(|&i| occurrences(&alts[i].rhs, x)).sum();
    (size <= COPY_SIZE && forced()) || (size * (uses - 1) <= COPY_BUDGET && spared())
}

/// The alternatives that `let x = r` moves into, if any: the only one that
/// uses `x`, or each one using it when copying pays.
fn targets(r: &Expr, alts: &[Alt], x: u32) -> Option<Vec<usize>> {
    let users: Vec<usize> = (0..alts.len())
        .filter(|&i| mentions(&alts[i].rhs, x))
        .collect();
    match users.len() {
        0 => None,
        1 => Some(users),
        _ => worth_copying(r, alts, &users, x).then_some(users),
    }
}

/// Whether [`sink`] moves `let x = r`, placed above `e`, into an
/// alternative of a `case` in `e`.
fn reaches_alternative(r: &Expr, e: &Expr, x: u32) -> bool {
    match e {
        Expr::LetStrict(_, r2, rest) | Expr::Let(Bind::NonRec(_, r2), rest) if !mentions(r2, x) => {
            reaches_alternative(r, rest, x)
        }
        Expr::LetStrict(_, r2, rest) if !mentions(rest, x) => reaches_alternative(r, r2, x),
        Expr::Case(s, _, _, alts) if !mentions(s, x) => targets(r, alts, x).is_some(),
        _ => false,
    }
}

/// Whether every path through `e` uses `x` (an approximation from above:
/// only the `let`s and `case`s of the spine are followed).
fn used_on_every_path(e: &Expr, x: u32) -> bool {
    match e {
        Expr::Case(s, _, _, alts) => {
            mentions(s, x) || alts.iter().all(|a| used_on_every_path(&a.rhs, x))
        }
        Expr::LetStrict(_, r, k) | Expr::Let(Bind::NonRec(_, r), k) => {
            mentions(r, x) || used_on_every_path(k, x)
        }
        e => mentions(e, x),
    }
}

fn occurrences(e: &Expr, x: u32) -> usize {
    let mut n = 0;
    walk(e, &mut |s| {
        if let Expr::Var(v) = s
            && v.id == x
        {
            n += 1;
        }
    });
    n
}

fn mentions(e: &Expr, x: u32) -> bool {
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

/// Whether evaluating `e` certainly evaluates the variable `x` (a simple
/// syntactic approximation: `x` scrutinized on the evaluation spine).
fn forces(e: &Expr, x: u32) -> bool {
    let is_x = |a: &Expr| matches!(a, Expr::Var(v) if v.id == x);
    match e {
        Expr::Case(s, _, _, alts) => {
            is_x(s) || forces(s, x) || (!alts.is_empty() && alts.iter().all(|a| forces(&a.rhs, x)))
        }
        Expr::LetStrict(_, r, k) => is_x(r) || forces(r, x) || forces(k, x),
        Expr::Let(_, k) | Expr::Cast(k, _) | Expr::TyApp(k, _) => forces(k, x),
        Expr::Prim(op, ..) if !op.evaluates_args() => false,
        Expr::Prim(_, _, a) | Expr::Extern(_, a) => a.iter().any(|a| is_x(a) || forces(a, x)),
        _ => false,
    }
}

/// `let b = r in body` with the binding moved as far down as possible.
fn sink(b: Binder, r: Expr, body: Expr, n: &mut usize, next: &mut u32) -> Expr {
    let x = b.id.id;
    let keep = |b, r, body| Expr::Let(Bind::NonRec(b, Box::new(r)), Box::new(body));
    match body {
        Expr::LetStrict(b2, r2, rest) if !mentions(&r2, x) => {
            Expr::LetStrict(b2, r2, Box::new(sink(b, r, *rest, n, next)))
        }
        // Past other lazy bindings too (FEAT-0064: a box needed on one
        // path only, behind the newtype wrappers of a unique array).
        Expr::Let(Bind::NonRec(b2, r2), rest) if !mentions(&r2, x) => {
            Expr::Let(Bind::NonRec(b2, r2), Box::new(sink(b, r, *rest, n, next)))
        }
        // Into the value of a strict binding when only that uses it, if
        // the binding reaches an alternative there (BUG-0035: the action
        // of `when c act` as a step of a `do` block, used in the
        // alternatives of the `case` on `c`). Merely moved into the value,
        // it would be floated out again by the simplifier.
        Expr::LetStrict(b2, r2, rest) if !mentions(&rest, x) && reaches_alternative(&r, &r2, x) => {
            Expr::LetStrict(b2, Box::new(sink(b, r, *r2, n, next)), rest)
        }
        Expr::Case(s, cb, t, alts) if !mentions(&s, x) => {
            let Some(users) = targets(&r, &alts, x) else {
                return keep(b, r, Expr::Case(s, cb, t, alts));
            };
            *n += 1;
            let first = users[0];
            let alts = alts
                .into_iter()
                .enumerate()
                .map(|(j, a)| {
                    if j == first {
                        let rhs = sink(b.clone(), r.clone(), a.rhs, n, next);
                        Alt { con: a.con, rhs }
                    } else if users.contains(&j) {
                        // A copy with its own binders (they stay unique).
                        let copy = freshen(
                            &Expr::Let(
                                Bind::NonRec(b.clone(), Box::new(r.clone())),
                                Box::new(a.rhs),
                            ),
                            next,
                        );
                        let Expr::Let(Bind::NonRec(b2, r2), rhs) = copy else {
                            unreachable!()
                        };
                        let rhs = sink(b2, *r2, *rhs, n, next);
                        Alt { con: a.con, rhs }
                    } else {
                        a
                    }
                })
                .collect();
            Expr::Case(s, cb, t, alts)
        }
        body => keep(b, r, body),
    }
}
