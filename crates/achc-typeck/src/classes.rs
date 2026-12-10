//! Type classes (FEAT-0110): class and instance declarations, dictionary
//! types, constraint solving and defaulting.
//!
//! A class `C a` is a data type `C a` with one constructor `C$Dict` whose
//! fields are the superclass dictionaries and then the methods (a method
//! with its own type variables has a `forall` field). A method is a
//! selector `forall a. C a -> τ`; an instance is a dictionary function
//! `$fC.. : forall vs. ctx => C (T vs)` built from the instance methods
//! `$cC..`, which are type checked like bindings with a signature.
//!
//! Overloaded expressions get dictionary holes (`tast::Expr::Hole`). At
//! generalization the constraints of a group are reduced to head normal
//! form (`C a` for a type variable `a`): those on generalized variables
//! become dictionary parameters, the others go to the enclosing scope.
//! The top level defaults ambiguous numeric variables (Haskell 2010
//! §4.3.4: `Integer`, then `Double`).

use crate::infer::{ClassInfo, InstInfo, Tc, Wanted, err};
use crate::linear::{DROP, RELEASE};
use crate::tast::{self, BindGroup, Clause, Rhs};
use crate::types::*;
use achc_syntax::ast::{self, Decl};
use cirka_diagnostics::Span;
use std::collections::{HashMap, HashSet};

/// Classes whose ambiguous variables may be defaulted.
const NUMERIC: &[&str] = &[
    "Num",
    "Real",
    "Integral",
    "Fractional",
    "Floating",
    "RealFrac",
    "RealFloat",
];

/// Whether `class` is one of the standard numeric classes.
fn is_numeric(class: &str) -> bool {
    let (m, s) = class.rsplit_once('.').unwrap_or(("", class));
    (m == "Prelude" || m == achc_rename::BASE_MODULE) && NUMERIC.contains(&s)
}

/// `e` wrapped in a lambda per dictionary; the type gains the arrows.
pub(crate) fn wrap_dicts(dicts: &[(String, Ty)], e: tast::Expr, t: Ty) -> (tast::Expr, Ty) {
    let mut e = e;
    let mut t = t;
    for (d, dt) in dicts.iter().rev() {
        e = tast::Expr::Lam(d.clone(), dt.clone(), Box::new(e));
        t = Ty::fun(dt.clone(), t);
    }
    (e, t)
}

pub(crate) fn app_all(f: tast::Expr, args: impl IntoIterator<Item = tast::Expr>) -> tast::Expr {
    args.into_iter()
        .fold(f, |f, a| tast::Expr::App(Box::new(f), Box::new(a)))
}

/// An instance derived for a newtype (GeneralizedNewtypeDeriving) whose
/// dictionary is still to be built.
pub struct NewtypeInstance {
    idx: usize,
    /// The representation type (eta-reduced for a class of a higher kind).
    rep: Ty,
    /// The superclasses (indices) already reported without instance
    /// (E0608).
    failed: Vec<usize>,
}

/// The deepest chain of instances applied to solve one constraint (GHC's
/// default reduction depth): beyond it, E0627.
pub(crate) const MAX_INSTANCE_DEPTH: usize = 200;

/// A constraint being solved through an instance (FEAT-0157). Solving it
/// again above this frame refers to the dictionary being built: the
/// frames from there up form a recursive group, bound when its lowest
/// frame is done (14-achc-advanced.md §2.6).
#[derive(Clone, Debug)]
pub(crate) struct LoopFrame {
    /// The constraint (zonked, at its normal form).
    pred: Pred,
    /// The name of its dictionary, once a constraint above refers to it.
    name: Option<String>,
    /// The lowest frame that this frame or one above it refers to.
    low: usize,
    /// The dictionaries of the frames above that belong to the same
    /// group: name, constraint and expression.
    members: Vec<(String, Pred, tast::Expr)>,
    /// The module of the instance (that of the group's bindings) and the
    /// instance's span.
    module: String,
    span: Span,
}

/// Rounds of functional dependency improvement of a group of constraints
/// (each round that does not end binds a meta).
const IMPROVE_ROUNDS: usize = 100;

/// Bound of a superclass closure (superclass cycles are refused).
const MAX_SUPERS: usize = 1000;

/// The superclass selectors from a dictionary to one of its superclasses'
/// (see [`Tc::super_closure`]): the class, the field and the class
/// arguments of each step.
type SuperPath = Vec<(String, usize, Vec<Ty>)>;

/// Whether `t` has type variables: the constraints that the inferred
/// context of a derived instance keeps.
pub(crate) fn has_vars(_: &Tc, t: &Ty) -> bool {
    let mut vs = Vec::new();
    t.vars(&mut vs);
    !vs.is_empty()
}

/// One-way matching of an instance head (variables `vars`) against `t`.
fn match_ty(pat: &Ty, t: &Ty, vars: &[String], sub: &mut Vec<(String, Ty)>) -> bool {
    match (pat, t) {
        (Ty::Var(v), _) if vars.contains(v) => match sub.iter().find(|(n, _)| n == v) {
            Some((_, b)) => b == t,
            None => {
                sub.push((v.clone(), t.clone()));
                true
            }
        },
        (Ty::Var(a), Ty::Var(b)) => a == b,
        (Ty::Con(a), Ty::Con(b)) => a == b,
        // The same unknown (a given or a wanted against a wanted, FEAT-0143).
        (Ty::Meta(a), Ty::Meta(b)) => a == b,
        (Ty::App(f, a), Ty::App(g, b)) => match_ty(f, g, vars, sub) && match_ty(a, b, vars, sub),
        (Ty::Fun(a, b), Ty::Fun(c, d)) => match_ty(a, c, vars, sub) && match_ty(b, d, vars, sub),
        // `(->) r` against a function type.
        (Ty::App(f, a), Ty::Fun(c, d)) => {
            let arrow = Ty::App(Box::new(Ty::Con(prim("->"))), c.clone());
            match_ty(f, &arrow, vars, sub) && match_ty(a, d, vars, sub)
        }
        _ => false,
    }
}

impl Tc {
    // ---- declarations ----

    /// First pass: the class name and its variable.
    pub(crate) fn declare_class_name(&mut self, m: &str, c: &ast::ClassDecl) {
        let name = format!("{m}.{}", c.name.name);
        // A class without parameters (NullaryTypeClasses) has a packed
        // constraint type with no arguments.
        let vars: Vec<String> = c
            .params
            .iter()
            .map(|p| self.fresh_name(&format!("{}#", p.name)))
            .collect();
        let kinds = vec![Kind::Star; vars.len()];
        self.add_data(&name, vars.clone(), kinds.clone(), false);
        // The renamer reported a variable that is not a parameter.
        let pos = |vs: &[ast::Ident]| -> Vec<usize> {
            vs.iter()
                .filter_map(|v| c.params.iter().position(|p| p.name == v.name))
                .collect()
        };
        let fundeps: Vec<(Vec<usize>, Vec<usize>)> = c
            .fundeps
            .iter()
            .map(|fd| (pos(&fd.from), pos(&fd.to)))
            .collect();
        self.has_fundeps |= !fundeps.is_empty();
        self.classes.insert(
            name,
            ClassInfo {
                module: m.to_string(),
                vars,
                kinds,
                supers: Vec::new(),
                fundeps,
                methods: Vec::new(),
                defaults: HashSet::new(),
            },
        );
    }

    /// Superclasses, methods, the dictionary type and the selectors.
    /// Returns the default methods as value declarations.
    pub fn declare_classes(
        &mut self,
        modules: &[(String, Vec<Decl>)],
    ) -> (Vec<(String, Decl)>, Vec<BindGroup>) {
        let mut values = Vec::new();
        let mut order = Vec::new();
        let mut spans = HashMap::new();
        // The class variables whose kinds neither a signature nor a method
        // gives (class, index): from the superclasses below.
        let mut unkinded: Vec<(String, usize)> = Vec::new();
        for (m, decls) in modules {
            for d in decls {
                let Decl::Class(c) = d else { continue };
                let name = format!("{m}.{}", c.name.name);
                let Some(info) = self.classes.get(&name).cloned() else {
                    continue;
                };
                let src_vars: Vec<String> = c.params.iter().map(|p| p.name.clone()).collect();
                let nv = info.vars.len();
                // A superclass is a constraint on types of the class
                // variables (FEAT-0143: of every class, e.g. `Monad m` of
                // `MonadState s m`), not only on the variables themselves
                // (FlexibleContexts, FEAT-0156: `MonadState Int m` of
                // `class MonadState Int m => Counter m`). Other type
                // variables are not in scope (E0201).
                let mut supers = Vec::new();
                let mut cvs: Vec<(String, Ty)> = src_vars
                    .iter()
                    .cloned()
                    .zip(info.vars.iter().map(|v| Ty::Var(v.clone())))
                    .collect();
                for k in &self.expand_constraints(&c.context) {
                    if let Some(p) = self.constraint(k, &mut cvs, false) {
                        supers.push(p);
                    }
                }
                spans.insert(name.clone(), c.name.span);
                let mut methods = Vec::new();
                let mut defaults = HashSet::new();
                for d in &c.decls {
                    match d {
                        Decl::TypeSig(ns, t, _) => {
                            let mut tvs: Vec<(String, Ty)> = src_vars
                                .iter()
                                .cloned()
                                .zip(info.vars.iter().map(|v| Ty::Var(v.clone())))
                                .collect();
                            let saved = std::mem::take(&mut self.qual_preds);
                            let saved_eqs = std::mem::take(&mut self.qual_eqs);
                            let (mut ty, _) = self.ast_sig_ty(t, &mut tvs);
                            let mut extra = std::mem::replace(&mut self.qual_preds, saved);
                            let eqs = std::mem::replace(&mut self.qual_eqs, saved_eqs);
                            let mut own: Vec<String> = tvs[nv..]
                                .iter()
                                .filter_map(|(_, t)| match t {
                                    Ty::Var(v) => Some(v.clone()),
                                    _ => None,
                                })
                                .collect();
                            // The equalities of the method's context are
                            // solved for its own variables (FEAT-0141).
                            if !eqs.is_empty() {
                                let sub = self.given_eqs_sub(&eqs, &own);
                                ty = ty.subst(&sub);
                                extra = extra.iter().map(|p| p.subst(&sub)).collect();
                                own.retain(|v| !sub.iter().any(|(n, _)| n == v));
                            }
                            let mut vars = info.vars.clone();
                            vars.extend(own);
                            let mut preds = vec![Pred::new(&name, info.class_ty())];
                            preds.extend(extra);
                            for n in ns {
                                let mname = format!("{m}.{}", n.name);
                                let s = Scheme {
                                    vars: vars.clone(),
                                    preds: preds.clone(),
                                    ty: ty.clone(),
                                };
                                self.globals.insert(mname.clone(), s.clone());
                                methods.push((mname, s));
                            }
                        }
                        Decl::Fun(f, args, rhs, sp) => {
                            let mname = format!("{m}.{}", f.name);
                            if !defaults.contains(&mname) {
                                defaults.insert(mname.clone());
                            }
                            let dm = format!("$dm{}", f.name);
                            values.push((
                                m.clone(),
                                Decl::Fun(
                                    ast::Ident {
                                        name: dm,
                                        span: f.span,
                                    },
                                    args.clone(),
                                    rhs.clone(),
                                    *sp,
                                ),
                            ));
                        }
                        _ => {}
                    }
                }
                for (mname, s) in &methods {
                    if defaults.contains(mname) {
                        let dm = format!("{m}.$dm{}", short(mname));
                        if self.scoped_modules.contains(m) {
                            let cvs = src_vars
                                .iter()
                                .cloned()
                                .zip(info.vars.iter().map(|v| Ty::Var(v.clone())))
                                .collect();
                            self.extra_scoped.insert(dm.clone(), cvs);
                        }
                        self.extra_sigs.insert(dm, s.clone());
                    }
                }
                for dm in &defaults {
                    if !methods.iter().any(|(n, _)| n == dm) {
                        self.error(err(
                            "E0201",
                            c.span,
                            format!(
                                "`{}` is not a method of class `{}`",
                                short(dm),
                                short(&name)
                            ),
                        ));
                    }
                }
                // The kinds of the class variables: inferred (FEAT-0142),
                // or else from the method types.
                let inferred = self.rep_param_kinds(&name).filter(|ks| ks.len() == nv);
                let mut kinds = vec![Kind::Star; nv];
                for (i, (v, kind)) in info.vars.iter().zip(kinds.iter_mut()).enumerate() {
                    if let Some(ks) = &inferred {
                        *kind = ks[i].clone();
                        if let Some(Some(achc_syntax::ast::KindSig::LType)) = c.param_kinds.get(i) {
                            self.ltype_vars.insert(v.clone());
                            self.has_ltype = true;
                        }
                        continue;
                    }
                    if let Some(Some(k)) = c.param_kinds.get(i) {
                        *kind = Kind::from_sig(k);
                        if *k == achc_syntax::ast::KindSig::LType {
                            self.ltype_vars.insert(v.clone());
                            self.has_ltype = true;
                        }
                        continue;
                    }
                    let mut found = false;
                    for (_, s) in &methods {
                        if let Some(k) = crate::infer::applied_kind(v, &s.ty) {
                            *kind = k;
                            found = true;
                        }
                    }
                    if !found {
                        unkinded.push((name.clone(), i));
                    }
                }
                let ci = self.classes.get_mut(&name).unwrap();
                ci.supers = supers;
                ci.methods = methods;
                ci.defaults = defaults;
                ci.kinds = kinds.clone();
                self.datas.get_mut(&name).unwrap().kinds = kinds;
                order.push(name);
            }
        }
        self.superclass_cycles(&order, &spans);
        self.kinds_from_supers(unkinded);
        // Dictionary types and selectors.
        let mut binds = Vec::new();
        for name in order {
            let ci = self.classes[&name].clone();
            let cv = ci.class_ty();
            let cvs: Vec<Ty> = ci.vars.iter().map(|v| Ty::Var(v.clone())).collect();
            let ctvs: Vec<(String, Kind)> = ci
                .vars
                .iter()
                .cloned()
                .zip(ci.kinds.iter().cloned())
                .collect();
            let mut fields: Vec<Ty> = ci.supers.iter().map(Pred::dict_ty).collect();
            for (_, s) in &ci.methods {
                fields.push(method_field(s, ci.vars.len()));
            }
            let con = format!("{name}$Dict");
            let n = fields.len();
            self.add_con(&con, &name, fields.clone(), vec![false; n]);
            self.out.datas.push(tast::DataDecl {
                name: name.clone(),
                params: ctvs.clone(),
                cons: vec![tast::ConDecl {
                    name: con.clone(),
                    fields: fields.clone(),
                    strict: vec![false; n],
                    ndicts: 0,
                    exists: Vec::new(),
                    eqs: Vec::new(),
                }],
                newtype: false,
            });
            let dty = Pred::new(&name, cv.clone()).dict_ty();
            let nsup = ci.supers.len();
            for (i, ft) in fields.iter().enumerate() {
                let (sel, mut tvs, res, sel_ty) = if i < nsup {
                    let sel = format!("{name}$super{i}");
                    (sel, ctvs.clone(), ft.clone(), None)
                } else {
                    let (mname, s) = &ci.methods[i - nsup];
                    (mname.clone(), ctvs.clone(), ft.clone(), Some(s))
                };
                let f = self.fresh_name("$m");
                let d = self.fresh_name("$dict");
                // The field instantiated at the selector's own variables.
                let (body, res) = match (&res, sel_ty) {
                    (Ty::Forall(vs, inner), Some(_)) => {
                        for v in vs {
                            tvs.push((v.clone(), self.kind_in(v, inner)));
                        }
                        let inst = vs.iter().map(|v| Ty::Var(v.clone())).collect();
                        (tast::Expr::Global(f.clone(), inst), (**inner).clone())
                    }
                    _ => (tast::Expr::Local(f.clone(), res.clone()), res.clone()),
                };
                let pats = fields
                    .iter()
                    .enumerate()
                    .map(|(k, t)| {
                        if k == i {
                            tast::Pat::Var(f.clone(), t.clone())
                        } else {
                            tast::Pat::Wild(t.clone())
                        }
                    })
                    .collect();
                let m = tast::Expr::Match(
                    vec![(d.clone(), dty.clone())],
                    vec![Clause {
                        pats: vec![tast::Pat::Con(con.clone(), cvs.clone(), pats)],
                        rhs: Rhs {
                            wheres: Vec::new(),
                            body: vec![(Vec::new(), body)],
                        },
                        span: Span::DUMMY,
                    }],
                    res.clone(),
                    tast::Fail::default(),
                );
                if i < nsup {
                    self.globals.insert(
                        sel.clone(),
                        Scheme::poly(ci.vars.clone(), Ty::fun(dty.clone(), res.clone())),
                    );
                }
                binds.push(BindGroup::NonRec(tast::Bind {
                    name: sel,
                    tvs,
                    ty: Ty::fun(dty.clone(), res),
                    rhs: tast::Expr::Lam(d, dty.clone(), Box::new(m)),
                    span: Span::DUMMY,
                    strict: false,
                }));
            }
        }
        (values, binds)
    }

    /// Instance declarations (including derived ones), first half: the
    /// instances are registered, so that the contexts of the instances
    /// derived for newtypes and every dictionary can use them. The result
    /// is for [`Tc::instance_dicts`].
    pub fn register_instances(
        &mut self,
        modules: &[(String, Vec<Decl>)],
    ) -> Vec<(String, usize, Vec<Decl>)> {
        let mut pending = Vec::new();
        for (m, decls) in modules {
            for d in decls {
                let Decl::Instance(i) = d else { continue };
                if let Some(idx) = self.register_instance(m, i) {
                    pending.push((m.clone(), idx, i.decls.clone()));
                }
            }
        }
        pending
    }

    /// Second half, once every instance is registered (BUG-0049: the
    /// superclass of an instance may be derived for a newtype): the
    /// instance methods as value declarations with schemes, and the
    /// dictionary functions.
    pub fn instance_dicts(
        &mut self,
        pending: Vec<(String, usize, Vec<Decl>)>,
    ) -> (Vec<(String, Decl)>, Vec<BindGroup>) {
        let mut values = Vec::new();
        let mut binds = Vec::new();
        for (m, idx, decls) in pending {
            let inst = self.instances[idx].clone();
            let ci = self.classes[&inst.class].clone();
            let csub = ci.csub(&inst.dict_head());
            let nv = ci.vars.len();
            let mut impls: HashMap<String, String> = HashMap::new();
            let key = self.exception_key(&inst.class);
            let mut key_defined = false;
            for d in decls {
                let Decl::Fun(f, args, rhs, sp) = d else {
                    continue;
                };
                // The type key of an `Exception` instance is the
                // compiler's (ADR-133); `Control.Exception` hides it.
                if key.as_deref() == Some(f.name.as_str()) {
                    // Once for all the clauses.
                    if std::mem::replace(&mut key_defined, true) {
                        continue;
                    }
                    self.error(
                        err(
                            "E0201",
                            f.span,
                            format!(
                                "`{}` is not a (visible) method of class `{}`",
                                short(&f.name),
                                short(&inst.class)
                            ),
                        )
                        .with_note(
                            "the compiler defines it in every instance: it tells the exception \
                             types apart",
                        ),
                    );
                    continue;
                }
                let Some((_, s)) = ci.methods.iter().find(|(n, _)| *n == f.name) else {
                    self.error(err(
                        "E0201",
                        f.span,
                        format!(
                            "`{}` is not a method of class `{}`",
                            short(&f.name),
                            short(&inst.class)
                        ),
                    ));
                    continue;
                };
                let local = match impls.get(&f.name) {
                    Some(l) => l.clone(),
                    None => {
                        let l = format!("$c{}{idx}${}", short(&inst.class), short(&f.name));
                        impls.insert(f.name.clone(), l.clone());
                        let mut vars = inst.vars.clone();
                        vars.extend(s.vars[nv..].iter().cloned());
                        let mut preds = inst.ctx.clone();
                        preds.extend(s.preds[1..].iter().map(|p| p.subst(&csub)));
                        self.extra_sigs.insert(
                            format!("{m}.{l}"),
                            Scheme {
                                vars,
                                preds,
                                ty: s.ty.subst(&csub),
                            },
                        );
                        if let Some(sc) = self.inst_scoped.get(&idx) {
                            self.extra_scoped.insert(format!("{m}.{l}"), sc.clone());
                        }
                        l
                    }
                };
                values.push((
                    m.clone(),
                    Decl::Fun(
                        ast::Ident {
                            name: local,
                            span: f.span,
                        },
                        args,
                        rhs,
                        sp,
                    ),
                ));
            }
            let impls: HashMap<String, String> = impls
                .into_iter()
                .map(|(k, v)| (k, format!("{m}.{v}")))
                .collect();
            binds.push(BindGroup::NonRec(self.dfun_bind(&inst, &ci, &impls)));
        }
        (values, binds)
    }

    fn register_instance(&mut self, m: &str, i: &ast::InstDecl) -> Option<usize> {
        let class = i.class.text();
        if !self.classes.contains_key(&class) {
            self.error(err(
                "E0201",
                i.class.span,
                format!("class `{}` is not defined", short(&class)),
            ));
            return None;
        }
        if class == crate::typelits::KNOWN_NAT || class == crate::typelits::KNOWN_SYMBOL {
            self.error(
                err(
                    "E0631",
                    i.class.span,
                    format!(
                        "the class `{}` has no instances written by hand",
                        short(&class)
                    ),
                )
                .with_note("the type checker solves it (14-achc-advanced.md §2.9)"),
            );
            return None;
        }
        let nv = self.classes[&class].vars.len();
        if i.types.len() != nv {
            self.error(err(
                "E0001",
                i.span,
                format!(
                    "the class `{}` takes {nv} type argument{}, but the instance has {}",
                    short(&class),
                    if nv == 1 { "" } else { "s" },
                    i.types.len()
                ),
            ));
            return None;
        }
        self.check_instance_kinds(&i.class, &i.types, &i.context);
        let context = self.expand_constraints(&i.context);
        let mut tvs = Vec::new();
        let saved = std::mem::take(&mut self.qual_preds);
        let head_tys: Vec<Ty> = i
            .types
            .iter()
            .map(|t| self.ast_ty(t, &mut tvs, true))
            .collect();
        // A data family application is its representation type; a type
        // family application cannot be in a head (FEAT-0141).
        let head_tys = if self.fams.on {
            self.inst_head_fams(head_tys, &i.types)?
        } else {
            head_tys
        };
        let head = crate::infer::pack_class_tys(head_tys);
        // With functional dependencies, the context may have variables
        // that are not in the head when they determine them (FEAT-0143).
        let nhead = tvs.len();
        let mut ctx = Vec::new();
        // The equalities first: they may name variables that are not in
        // the head, which they determine (FEAT-0141).
        let mut eqs = Vec::new();
        for c in &context {
            if let Some(eq) = self.equality(c, &mut tvs, true) {
                eqs.push(eq);
            }
        }
        for c in &context {
            if c.class.text() == crate::types::prim("~") && c.types.len() == 2 {
                continue;
            }
            if let Some(p) = self.constraint(c, &mut tvs, self.has_fundeps) {
                ctx.push(p);
            }
        }
        if tvs.len() > nhead {
            let head_vars: Vec<String> = tvs[..nhead]
                .iter()
                .filter_map(|(_, t)| match t {
                    Ty::Var(v) => Some(v.clone()),
                    _ => None,
                })
                .collect();
            let mut known = self.determined_vars(head_vars, &ctx);
            loop {
                let before = known.len();
                for (l, r, _) in &eqs {
                    let (mut lv, mut rv) = (Vec::new(), Vec::new());
                    l.vars(&mut lv);
                    r.vars(&mut rv);
                    for (from, to) in [(&lv, &rv), (&rv, &lv)] {
                        if from.iter().all(|v| known.contains(v)) {
                            for v in to {
                                if !known.contains(v) {
                                    known.push(v.clone());
                                }
                            }
                        }
                    }
                }
                if known.len() == before {
                    break;
                }
                known = self.determined_vars(known, &ctx);
            }
            for (src, t) in &tvs[nhead..] {
                if let Ty::Var(v) = t
                    && !known.contains(v)
                {
                    let span = i
                        .context
                        .iter()
                        .flat_map(|c| &c.types)
                        .find_map(|t| tyvar_span(t, src))
                        .unwrap_or(i.span);
                    self.error(
                        err(
                            "E0201",
                            span,
                            format!("type variable `{src}` is not in scope"),
                        )
                        .with_note(
                            "a type variable of an instance context that is not in the instance \
                             head must be determined by functional dependencies",
                        ),
                    );
                }
            }
        }
        self.qual_preds = saved;
        if nv == 1 && head.head_con().is_none() {
            self.error(
                err(
                    "E0001",
                    i.types[0].span,
                    format!(
                        "the instance head `{}` must be a type constructor application",
                        show(&head)
                    ),
                )
                .with_help("write the instance for a data type, e.g. `instance C (Maybe a)`"),
            );
            return None;
        }
        // Exception types are told apart by their names (ADR-133), which
        // cannot tell `E Int` from `E Bool`: `fromException` would cast
        // one to the other.
        if self.exception_key(&class).is_some() && !matches!(head, Ty::Con(_)) {
            self.error(
                err(
                    "E0625",
                    i.types[0].span,
                    format!(
                        "an `Exception` instance for `{}`, a type with arguments, is not supported",
                        show(&head)
                    ),
                )
                .with_note(
                    "exception types are told apart by the name of their type constructor \
                     (there is no `Typeable`), which does not tell its instances apart",
                )
                .with_help(
                    "wrap the type in a newtype without parameters and declare the instance for it",
                ),
            );
        }
        let scoped: Vec<(String, Ty)> = if self.scoped_modules.contains(m) {
            tvs.iter()
                .filter(|(_, t)| matches!(t, Ty::Var(_)))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let vars: Vec<String> = tvs
            .into_iter()
            .filter_map(|(_, t)| match t {
                Ty::Var(v) => Some(v),
                _ => None,
            })
            .collect();
        // The given equalities are solved for the instance's variables:
        // the methods and the dictionary are those of the head with the
        // solution applied (FEAT-0141, 14-achc-advanced.md §2.7).
        let given = if eqs.is_empty() {
            Vec::new()
        } else {
            self.given_eqs_sub(&eqs, &vars)
        };
        let ctx: Vec<Pred> = if given.is_empty() {
            ctx
        } else {
            ctx.iter().map(|p| p.subst(&given)).collect()
        };
        let scoped: Vec<(String, Ty)> = scoped
            .into_iter()
            .map(|(n, t)| (n, t.subst(&given)))
            .collect();
        let eqs: Vec<(Ty, Ty)> = eqs.into_iter().map(|(l, r, _)| (l, r)).collect();
        for other in &self.instances {
            if other.class != class {
                continue;
            }
            let mut s1 = Vec::new();
            let mut s2 = Vec::new();
            if match_ty(&other.head, &head, &other.vars, &mut s1)
                || match_ty(&head, &other.head, &vars, &mut s2)
            {
                self.error(
                    err(
                        "E0612",
                        i.span,
                        format!(
                            "duplicate or overlapping instance `{}`",
                            show_pred(&Pred::new(&class, head.clone()))
                        ),
                    )
                    .with_secondary(other.span, "the other instance is here"),
                );
                return None;
            }
        }
        self.check_fundeps(&class, &head, &ctx, i.span);
        let idx = self.instances.len();
        let dfun = format!("{m}.$f{}{idx}", short(&class));
        self.globals.insert(
            dfun.clone(),
            Scheme {
                vars: vars.clone(),
                preds: ctx.clone(),
                ty: Pred::new(&class, head.subst(&given)).dict_ty(),
            },
        );
        self.instances.push(InstInfo {
            class,
            vars,
            head,
            ctx,
            eqs,
            given,
            dfun,
            span: i.span,
        });
        if !scoped.is_empty() {
            self.inst_scoped.insert(idx, scoped);
        }
        Some(idx)
    }

    /// The hidden method `cirkaExceptionType` when `class` is the class
    /// `Exception` wired into the compiler (`Cirka.Base`'s, or a small
    /// test library's). Its type key (14-achc-advanced.md §2.2, ADR-133):
    /// the compiler defines it in every instance as the qualified name of
    /// the instance's type, and `fromException` casts when two keys are
    /// equal.
    fn exception_key(&self, class: &str) -> Option<String> {
        if class != self.wired("Prelude.Exception") {
            return None;
        }
        let ci = self.classes.get(class)?;
        let key = format!("{}.cirkaExceptionType", ci.module);
        ci.methods.iter().any(|(n, _)| *n == key).then_some(key)
    }

    /// `\_ -> "M.T"`, the type key of the `Exception` instance for `M.T`
    /// (`ty` is the method's type there, `CirkaProxy M.T -> [Char]`). The
    /// name is unique in the whole program, so equal keys are equal types;
    /// heads with arguments are E0625.
    fn exception_type_key(&mut self, head: &Ty, ty: &Ty) -> tast::Expr {
        let (Some(name), Ty::Fun(proxy, _)) = (head.head_con(), ty) else {
            self.error(cirka_diagnostics::Diagnostic::ice(format!(
                "the type key of `Exception` has type `{}`",
                show(ty)
            )));
            return tast::Expr::Error("exception type key".into(), ty.clone());
        };
        let p = self.fresh_name("$proxy");
        tast::Expr::Lam(
            p,
            (**proxy).clone(),
            Box::new(tast::Expr::Lit(tast::Lit::Str(name.into()))),
        )
    }

    /// `$fC.. = Λvs. λctx. C$Dict supers.. methods..`
    fn dfun_bind(
        &mut self,
        inst: &InstInfo,
        ci: &ClassInfo,
        impls: &HashMap<String, String>,
    ) -> tast::Bind {
        // The head with the given equalities applied (FEAT-0141).
        let dhead = inst.dict_head();
        let csub = ci.csub(&dhead);
        let nv = ci.vars.len();
        let head_args = ci.head_args(&dhead);
        let dicts = self.dict_params(&inst.ctx);
        let gstart = self.givens.len();
        for (p, (d, t)) in inst.ctx.iter().zip(&dicts) {
            self.givens
                .push((p.clone(), tast::Expr::Local(d.clone(), t.clone())));
        }
        let vars_ty: Vec<Ty> = inst.vars.iter().map(|v| Ty::Var(v.clone())).collect();
        let ctx_args: Vec<tast::Expr> = dicts
            .iter()
            .map(|(d, t)| tast::Expr::Local(d.clone(), t.clone()))
            .collect();
        let self_dict = app_all(
            tast::Expr::Global(inst.dfun.clone(), vars_ty.clone()),
            ctx_args.clone(),
        );
        let mut fields = Vec::new();
        let head_size = tys_size(&head_args);
        for s in &ci.supers {
            let p = s.subst(&csub);
            self.sc_limit = Some(head_size);
            self.sc_blocked = None;
            let r = self.solve(&p, &|_, _| true);
            self.sc_limit = None;
            match r {
                Ok(e) => fields.push(e),
                Err(_) => {
                    let mut d = err(
                        "E0608",
                        inst.span,
                        format!(
                            "no instance for `{}` arising from the superclasses of an instance declaration",
                            show_pred(&p)
                        ),
                    )
                    .with_help("declare the superclass instance as well");
                    if let Some(g) = self.sc_blocked.take() {
                        d = d.with_note(format!(
                            "it is a superclass of `{}` in the instance context, which is not smaller \
                             than the instance head: a superclass is taken from the context only \
                             through smaller constraints (a recursive dictionary could loop)",
                            show_pred(&g)
                        ));
                    }
                    self.error(d);
                    fields.push(tast::Expr::Error("superclass".into(), p.dict_ty()));
                }
            }
        }
        let mut missing = Vec::new();
        let key = self.exception_key(&inst.class);
        for (mname, s) in &ci.methods {
            let extra_vars = &s.vars[nv..];
            let extra_preds: Vec<Pred> = s.preds[1..].iter().map(|p| p.subst(&csub)).collect();
            let ty = s.ty.subst(&csub);
            let impl_expr = if key.as_ref() == Some(mname) {
                Some(self.exception_type_key(&dhead, &ty))
            } else if let Some(g) = impls.get(mname) {
                let mut inst_tys = vars_ty.clone();
                inst_tys.extend(extra_vars.iter().map(|v| Ty::Var(v.clone())));
                Some(app_all(
                    tast::Expr::Global(g.clone(), inst_tys),
                    ctx_args.clone(),
                ))
            } else if ci.defaults.contains(mname) {
                let dm = format!("{}.$dm{}", ci.module, short(mname));
                let mut inst_tys = head_args.clone();
                inst_tys.extend(extra_vars.iter().map(|v| Ty::Var(v.clone())));
                Some(app_all(
                    tast::Expr::Global(dm, inst_tys),
                    [self_dict.clone()],
                ))
            } else {
                missing.push(short(mname).to_string());
                None
            };
            let eds = self.dict_params(&extra_preds);
            let body = match impl_expr {
                Some(e) => app_all(
                    e,
                    eds.iter()
                        .map(|(d, t)| tast::Expr::Local(d.clone(), t.clone())),
                ),
                None => tast::Expr::Error(
                    format!(
                        "No instance nor default method for class operation {}",
                        short(mname)
                    ),
                    ty.clone(),
                ),
            };
            let (lam, lty) = wrap_dicts(&eds, body, ty);
            if extra_vars.is_empty() {
                fields.push(lam);
            } else {
                let m = self.fresh_name("$meth");
                let tvs = extra_vars
                    .iter()
                    .map(|v| (v.clone(), self.kind_in(v, &lty)))
                    .collect();
                let fty = Ty::Forall(extra_vars.to_vec(), Box::new(lty.clone()));
                fields.push(tast::Expr::Let(
                    vec![BindGroup::NonRec(tast::Bind {
                        name: m.clone(),
                        tvs,
                        ty: lty,
                        rhs: lam,
                        span: Span::DUMMY,
                        strict: false,
                    })],
                    Box::new(tast::Expr::Local(m, fty)),
                ));
            }
        }
        self.givens.truncate(gstart);
        if !missing.is_empty() {
            self.out.warnings.push(
                cirka_diagnostics::Diagnostic::warning(format!(
                    "no explicit implementation for {} in the instance `{}`",
                    missing
                        .iter()
                        .map(|m| format!("`{m}`"))
                        .collect::<Vec<_>>()
                        .join(", "),
                    show_pred(&Pred::new(&inst.class, inst.head.clone()))
                ))
                .with_code("W0613")
                .with_label(inst.span, "")
                .with_note("calling a missing method is a runtime error"),
            );
        }
        let con = format!("{}$Dict", inst.class);
        let body = app_all(tast::Expr::Con(con, head_args), fields);
        let dty = Pred::new(&inst.class, dhead).dict_ty();
        let (rhs, ty) = wrap_dicts(&dicts, body, dty);
        let tvs = inst
            .vars
            .iter()
            .map(|v| (v.clone(), self.kind_in(v, &ty)))
            .collect();
        tast::Bind {
            name: inst.dfun.clone(),
            tvs,
            ty,
            rhs,
            span: inst.span,
            strict: false,
        }
    }

    /// Instances derived for newtypes (GeneralizedNewtypeDeriving), first
    /// half: the instances are registered with their contexts. The class's
    /// last parameter may have a higher kind: the newtype's last
    /// parameters are then dropped from both sides (`newtype P a = P
    /// (Maybe a) deriving Functor` uses `Functor Maybe`). The result is
    /// for [`Tc::newtype_dicts`].
    pub fn register_newtype_instances(&mut self) -> Vec<NewtypeInstance> {
        let pending = std::mem::take(&mut self.gnd_pending);
        let mut todo = Vec::new();
        for (m, data, class, span) in pending {
            let ci = self.classes[&class].clone();
            let cannot = |why: String| {
                err(
                    "E0615",
                    span,
                    format!(
                        "cannot derive `{}` for the newtype `{}`: {why}",
                        short(&class),
                        short(&data)
                    ),
                )
            };
            if ci.vars.len() != 1 {
                self.error(cannot("the class has several parameters".into()));
                continue;
            }
            // A method that passes the class variable to a family (whose
            // role is nominal in GHC) cannot be the representation type's
            // cast; nor can the instance of an associated family be
            // derived (FEAT-0141, 14-achc-advanced.md §2.7).
            if self.fams.on
                && let Some(why) = self.gnd_family_block(&class, &ci)
            {
                self.error(
                    err(
                        "E0628",
                        span,
                        format!(
                            "cannot derive `{}` for the newtype `{}`: {why}",
                            short(&class),
                            short(&data)
                        ),
                    )
                    .with_note(
                        "the newtype and its representation type may be different types to a family",
                    )
                    .with_help("write the instance by hand"),
                );
                continue;
            }
            let k = ci.kinds[0].args();
            let di = self.datas[&data].clone();
            let field = self.cons[&di.cons[0]].fields[0].clone();
            let n = di.params.len();
            let Some(keep) = n.checked_sub(k) else {
                self.error(cannot("the newtype has too few parameters".into()));
                continue;
            };
            let Some(rep) = eta_reduce(&field, &di.params[keep..]) else {
                self.error(cannot(format!(
                    "its last parameter{} must be the last argument{} of the representation type",
                    if k == 1 { "" } else { "s" },
                    if k == 1 { "" } else { "s" },
                )));
                continue;
            };
            let vars: Vec<String> = di.params[..keep]
                .iter()
                .map(|v| self.fresh_name(&format!("{}#", short(v).trim_end_matches('#'))))
                .collect();
            let sub: Vec<(String, Ty)> = di.params[..keep]
                .iter()
                .cloned()
                .zip(vars.iter().map(|v| Ty::Var(v.clone())))
                .collect();
            let rep = rep.subst(&sub);
            let head = Ty::con(&data, vars.iter().map(|v| Ty::Var(v.clone())).collect());
            let mut ctx = Vec::new();
            if let Err(p) = self.hnf(&Pred::new(&class, rep.clone()), &has_vars, &mut ctx) {
                self.error(
                    err(
                        "E0608",
                        span,
                        format!(
                            "no instance for `{}` arising from deriving `{}` for a newtype",
                            show_pred(&p),
                            short(&class)
                        ),
                    )
                    .with_help("the representation type must have the instance"),
                );
                continue;
            }
            if self.instance_for(&class, &head).is_some() {
                self.error(err(
                    "E0612",
                    span,
                    format!(
                        "duplicate or overlapping instance `{}`",
                        show_pred(&Pred::new(&class, head.clone()))
                    ),
                ));
                continue;
            }
            let idx = self.instances.len();
            let dfun = format!("{m}.$f{}{idx}", short(&class));
            let p = Pred::new(&class, head.clone());
            self.globals.insert(
                dfun.clone(),
                Scheme {
                    vars: vars.clone(),
                    preds: ctx.clone(),
                    ty: p.dict_ty(),
                },
            );
            self.instances.push(InstInfo {
                class: class.clone(),
                vars,
                head,
                ctx,
                eqs: Vec::new(),
                given: Vec::new(),
                dfun,
                span,
            });
            todo.push(NewtypeInstance {
                idx,
                rep,
                failed: Vec::new(),
            });
        }
        self.newtype_contexts(&mut todo);
        todo
    }

    /// The contexts of the instances derived for newtypes, as GHC infers
    /// them: what the representation's instance needs and what the
    /// superclasses need at the newtype (its own instances, which may
    /// need more than the representation's: `newtype W a = W Int
    /// deriving Pretty` with `class Show a => Pretty a` and a written
    /// `instance Show a => Show (W a)` needs `Show a`), in head normal form, less
    /// what the context entails through superclasses. Repeated until
    /// nothing changes: a superclass or the representation may have
    /// another derived instance, whose context grows. A superclass
    /// without instance is E0608 at the `deriving` clause.
    fn newtype_contexts(&mut self, todo: &mut [NewtypeInstance]) {
        // Every round that does not end adds a constraint; the bound only
        // guards against instances whose head normal forms keep growing
        // (a superclass left unsolved is reported when the dictionary is
        // built).
        for _ in 0..=todo.len() * 16 {
            let mut changed = false;
            for d in todo.iter_mut() {
                let inst = self.instances[d.idx].clone();
                let mut needs = Vec::new();
                // It had an instance when the instance was registered,
                // and instances are not removed.
                let _ = self.hnf(
                    &Pred::new(&inst.class, d.rep.clone()),
                    &has_vars,
                    &mut needs,
                );
                let ci = self.classes[&inst.class].clone();
                let csub = ci.csub(&inst.head);
                for (k, s) in ci.supers.iter().enumerate() {
                    let p = s.subst(&csub);
                    if let Err(q) = self.hnf(&p, &has_vars, &mut needs)
                        && !d.failed.contains(&k)
                    {
                        d.failed.push(k);
                        self.derived_super_missing(&q, &inst);
                    }
                }
                let mut ctx = inst.ctx.clone();
                for q in needs {
                    if !self.entailed(&ctx, &q) {
                        ctx.push(q);
                    }
                }
                if ctx.len() > inst.ctx.len() {
                    changed = true;
                    if let Some(s) = self.globals.get_mut(&inst.dfun) {
                        s.preds = ctx.clone();
                    }
                    self.instances[d.idx].ctx = ctx;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Whether `q` follows from `ctx` through superclasses.
    fn entailed(&self, ctx: &[Pred], q: &Pred) -> bool {
        ctx.iter()
            .any(|g| self.super_closure(g).iter().any(|(r, _)| r == q))
    }

    /// E0608 for the superclass `p` of an instance derived for a newtype.
    fn derived_super_missing(&mut self, p: &Pred, inst: &InstInfo) {
        self.error(
            err(
                "E0608",
                inst.span,
                format!(
                    "no instance for `{}` arising from the superclasses of the derived instance `{}`",
                    show_pred(p),
                    show_pred(&Pred::new(&inst.class, inst.head.clone()))
                ),
            )
            .with_help(
                "the superclasses are the newtype's own instances: declare or derive them as well",
            ),
        );
    }

    /// Second half, once every instance is registered: the dictionaries,
    /// as GHC builds them (BUG-0049). Each method is the representation's,
    /// cast without changing the representation (the newtype is erased in
    /// Core), and each superclass is the newtype's own instance (the
    /// representation's would show an `Exception` newtype with the
    /// representation's `Show`). The `Exception` type key is a method: the
    /// derived instance shares the representation's (ADR-133, 136).
    pub fn newtype_dicts(&mut self, todo: Vec<NewtypeInstance>) -> Vec<BindGroup> {
        let mut binds = Vec::new();
        for d in todo {
            let inst = self.instances[d.idx].clone();
            let ci = self.classes[&inst.class].clone();
            let dicts = self.dict_params(&inst.ctx);
            let gstart = self.givens.len();
            for (p, (x, t)) in inst.ctx.iter().zip(&dicts) {
                self.givens
                    .push((p.clone(), tast::Expr::Local(x.clone(), t.clone())));
            }
            let rp = Pred::new(&inst.class, d.rep.clone());
            let rep_dict = match self.solve(&rp, &|_, _| true) {
                Ok(e) => e,
                Err(p) => {
                    self.no_instance(&p, inst.span);
                    tast::Expr::Error("newtype instance".into(), p.dict_ty())
                }
            };
            // The representation's dictionary, bound once unless it is a
            // variable.
            let (rep_ref, rep_bind) = match rep_dict {
                e @ (tast::Expr::Global(..) | tast::Expr::Local(..)) => (e, None),
                e => {
                    let x = self.fresh_name("$rep");
                    let t = rp.dict_ty();
                    let bind = tast::Bind {
                        name: x.clone(),
                        tvs: Vec::new(),
                        ty: t.clone(),
                        rhs: e,
                        span: Span::DUMMY,
                        strict: false,
                    };
                    (tast::Expr::Local(x, t), Some(bind))
                }
            };
            let csub = ci.csub(&inst.head);
            let mut fields = Vec::new();
            for (k, s) in ci.supers.iter().enumerate() {
                let p = s.subst(&csub);
                match self.solve(&p, &|_, _| true) {
                    Ok(e) => fields.push(e),
                    Err(q) => {
                        if !d.failed.contains(&k) {
                            self.derived_super_missing(&q, &inst);
                        }
                        fields.push(tast::Expr::Error("superclass".into(), p.dict_ty()));
                    }
                }
            }
            let nv = ci.vars.len();
            for (mname, s) in &ci.methods {
                let extra_vars = &s.vars[nv..];
                // The field's type at the newtype, its own variables free.
                let ty = s.preds[1..].iter().rev().fold(s.ty.subst(&csub), |t, p| {
                    Ty::fun(p.subst(&csub).dict_ty(), t)
                });
                let mut tys = vec![d.rep.clone()];
                tys.extend(extra_vars.iter().map(|v| Ty::Var(v.clone())));
                let method = tast::Expr::Coerce(
                    Box::new(tast::Expr::App(
                        Box::new(tast::Expr::Global(mname.clone(), tys)),
                        Box::new(rep_ref.clone()),
                    )),
                    ty.clone(),
                );
                if extra_vars.is_empty() {
                    fields.push(method);
                } else {
                    let m = self.fresh_name("$meth");
                    let tvs = extra_vars
                        .iter()
                        .map(|v| (v.clone(), self.kind_in(v, &ty)))
                        .collect();
                    let fty = Ty::Forall(extra_vars.to_vec(), Box::new(ty.clone()));
                    fields.push(tast::Expr::Let(
                        vec![BindGroup::NonRec(tast::Bind {
                            name: m.clone(),
                            tvs,
                            ty,
                            rhs: method,
                            span: Span::DUMMY,
                            strict: false,
                        })],
                        Box::new(tast::Expr::Local(m, fty)),
                    ));
                }
            }
            self.givens.truncate(gstart);
            let con = format!("{}$Dict", inst.class);
            let mut body = app_all(tast::Expr::Con(con, ci.head_args(&inst.head)), fields);
            if let Some(b) = rep_bind {
                body = tast::Expr::Let(vec![BindGroup::NonRec(b)], Box::new(body));
            }
            let dty = Pred::new(&inst.class, inst.head.clone()).dict_ty();
            let (rhs, ty) = wrap_dicts(&dicts, body, dty);
            let tvs = inst
                .vars
                .iter()
                .map(|v| (v.clone(), self.kind_in(v, &ty)))
                .collect();
            binds.push(BindGroup::NonRec(tast::Bind {
                name: inst.dfun.clone(),
                tvs,
                ty,
                rhs,
                span: inst.span,
                strict: false,
            }));
        }
        binds
    }

    // ---- kinds ----

    /// The kind of type variable `v` in `t`: from an application of `v`,
    /// or from its position as the argument of a data type or class.
    pub(crate) fn kind_in(&self, v: &str, t: &Ty) -> Kind {
        if let Some(k) = crate::infer::applied_kind(v, t) {
            return k;
        }
        self.positional_kind(v, t).unwrap_or(Kind::Star)
    }

    fn positional_kind(&self, v: &str, t: &Ty) -> Option<Kind> {
        match t {
            Ty::App(..) => {
                let (h, args) = t.spine();
                if let Ty::Con(c) = h {
                    for (i, a) in args.iter().enumerate() {
                        if !matches!(a, Ty::Var(x) if x == v) {
                            continue;
                        }
                        // A family's parameter has its declared kind
                        // (FEAT-0141).
                        let k = match self.datas.get(c) {
                            Some(d) => d.kinds.get(i).cloned(),
                            None => self.fam_param_kind(c, i),
                        };
                        if k.is_some() {
                            return k;
                        }
                    }
                }
                args.iter().find_map(|a| self.positional_kind(v, a))
            }
            Ty::Fun(a, b) => self
                .positional_kind(v, a)
                .or_else(|| self.positional_kind(v, b)),
            Ty::Forall(_, b) => self.positional_kind(v, b),
            _ => None,
        }
    }

    // ---- solving ----

    /// Dictionary parameter names and types for a context.
    pub(crate) fn dict_params(&mut self, ctx: &[Pred]) -> Vec<(String, Ty)> {
        ctx.iter()
            .map(|p| (self.fresh_name("$dict"), p.dict_ty()))
            .collect()
    }

    /// The superclass closure of the constraint `g`, `g` first: each
    /// constraint with the selectors that take `g`'s dictionary to its
    /// own (the class, the field and the class arguments). Depth first in
    /// the order of the superclasses, so that the first one of a class is
    /// reached by the same selectors as always (diamonds: `Integral` to
    /// `Eq` through `Real`).
    pub(crate) fn super_closure(&self, g: &Pred) -> Vec<(Pred, SuperPath)> {
        let mut out = Vec::new();
        self.super_walk(g, Vec::new(), &mut out);
        out
    }

    fn super_walk(&self, p: &Pred, path: SuperPath, out: &mut Vec<(Pred, SuperPath)>) {
        if out.len() >= MAX_SUPERS {
            return;
        }
        out.push((p.clone(), path.clone()));
        let Some(ci) = self.classes.get(&p.class) else {
            return;
        };
        let csub = ci.csub(&p.ty);
        let args = ci.head_args(&p.ty);
        for (k, s) in ci.supers.iter().enumerate() {
            let mut path = path.clone();
            path.push((p.class.clone(), k, args.clone()));
            self.super_walk(&s.subst(&csub), path, out);
        }
    }

    /// The kinds of the class variables `unkinded` (class, index) that no
    /// signature or method gives, from their places in the superclasses:
    /// `m` of `class Monad m => C1 m x` is `* -> *` (FEAT-0143). Until no
    /// more is found, since a superclass may take its kind from its own
    /// superclasses; the rest stay `*`.
    fn kinds_from_supers(&mut self, mut unkinded: Vec<(String, usize)>) {
        loop {
            let mut found = Vec::new();
            for (k, (class, i)) in unkinded.iter().enumerate() {
                let ci = &self.classes[class];
                let v = &ci.vars[*i];
                let kind = ci.supers.iter().find_map(|s| {
                    let si = self.classes.get(&s.class)?;
                    si.head_args(&s.ty).iter().enumerate().find_map(|(j, a)| {
                        let open = unkinded.iter().any(|(c, x)| *c == s.class && *x == j);
                        match a {
                            Ty::Var(x) if x == v && !open => si.kinds.get(j).cloned(),
                            _ => None,
                        }
                    })
                });
                if let Some(kind) = kind {
                    found.push((k, kind));
                }
            }
            if found.is_empty() {
                return;
            }
            for (k, kind) in found.iter().rev() {
                let (class, i) = unkinded.remove(*k);
                self.classes.get_mut(&class).unwrap().kinds[i] = kind.clone();
                if let Some(d) = self.datas.get_mut(&class) {
                    d.kinds[i] = kind.clone();
                }
            }
        }
    }

    /// E0001 for the classes that are their own superclasses
    /// (UndecidableSuperClasses is not supported). The superclass that
    /// closes each cycle is dropped, so that the superclass closures are
    /// finite and the rest of the chain still serves the uses of the
    /// classes (no further errors there).
    fn superclass_cycles(&mut self, order: &[String], spans: &HashMap<String, Span>) {
        for name in order {
            let mut seen: Vec<String> = Vec::new();
            let mut todo: Vec<(String, Vec<String>)> = self.classes[name]
                .supers
                .iter()
                .map(|s| (s.class.clone(), vec![s.class.clone()]))
                .collect();
            let mut cycle = None;
            while let Some((c, path)) = todo.pop() {
                if c == *name {
                    cycle = Some(path);
                    break;
                }
                if seen.contains(&c) {
                    continue;
                }
                seen.push(c.clone());
                if let Some(ci) = self.classes.get(&c) {
                    for s in &ci.supers {
                        let mut p = path.clone();
                        p.push(s.class.clone());
                        todo.push((s.class.clone(), p));
                    }
                }
            }
            let Some(path) = cycle else { continue };
            let chain: Vec<String> = std::iter::once(name.as_str())
                .chain(path.iter().map(String::as_str))
                .map(|c| format!("`{}`", short(c)))
                .collect();
            let span = spans.get(name).copied().unwrap_or(Span::DUMMY);
            self.error(
                err(
                    "E0001",
                    span,
                    format!("superclass cycle: {}", chain.join(" -> ")),
                )
                .with_note("a class cannot be its own superclass (UndecidableSuperClasses is not supported)"),
            );
            let closing = match path.len() {
                0 | 1 => name.clone(),
                n => path[n - 2].clone(),
            };
            if let Some(ci) = self.classes.get_mut(&closing) {
                ci.supers.retain(|s| s.class != *name);
            }
        }
    }

    fn instance_for(&self, class: &str, t: &Ty) -> Option<(usize, Vec<(String, Ty)>)> {
        self.instances.iter().enumerate().find_map(|(i, inst)| {
            if inst.class != class {
                return None;
            }
            let mut sub = Vec::new();
            match_ty(&inst.head, t, &inst.vars, &mut sub).then_some((i, sub))
        })
    }

    /// The dictionary of a constraint on a closed type from the instances
    /// alone (no constraint is deferred), if there is one.
    pub(crate) fn closed_instance(&mut self, class: &str, t: &Ty) -> Option<tast::Expr> {
        if !self.classes.contains_key(class) {
            return None;
        }
        let n = self.wanted.len();
        let r = self
            .solve(&Pred::new(class, self.zonk(t)), &|_, _| true)
            .ok();
        let deferred = self.wanted.len() > n;
        self.wanted.truncate(n);
        if deferred { None } else { r }
    }

    /// A dictionary for `p` from the givens and the instances. A
    /// constraint on a type variable that is not `local` goes to the
    /// enclosing scope as a new hole. `Err` is the unsolvable constraint.
    pub(crate) fn solve(
        &mut self,
        p: &Pred,
        local: &dyn Fn(&Tc, &Ty) -> bool,
    ) -> Result<tast::Expr, Pred> {
        // Functional dependencies may fix types first (FEAT-0143); a
        // mismatch leaves the constraint unsolved.
        if self.has_fundeps {
            let _ = self.improve_pred(p, &[]);
        }
        // Under a GADT refinement, the constraint is solved at its normal
        // form (FEAT-0140).
        let t = self.solve_norm(&p.ty);
        // The superclass rule holds for this constraint only, not for the
        // context of an instance applied to it (FEAT-0157).
        let sc_limit = self.sc_limit.take();
        if let Some(e) = self.given_dict_in(p, 0, sc_limit) {
            return Ok(e);
        }
        let found = if t.head_con().is_some() {
            self.instance_for(&p.class, &t)
        } else {
            None
        };
        if found.is_none() && t.head_con().is_some() && !open_mp(&t) {
            if let Some(e) = self.finalizer_rule(&p.class, &t, local) {
                return Ok(e);
            }
            if let Some(e) = self.typelit_dict(&p.class, &t, local) {
                return Ok(e);
            }
            return Err(Pred::new(&p.class, t));
        }
        if let Some((i, mut sub)) = found {
            let inst = self.instances[i].clone();
            self.open_instance_vars(&inst, &mut sub);
            // The equalities of its context are required (FEAT-0141): `C
            // [m]` by `instance (a ~ Char) => C [a]` decides `m := Char`.
            for (l, r) in &inst.eqs {
                if self.unify_raw(&l.subst(&sub), &r.subst(&sub)).is_err() {
                    return Err(Pred::new(&p.class, t));
                }
            }
            // Met again while it is being solved: the dictionary being
            // built (a recursive dictionary, FEAT-0157). The frames are
            // zonked again: solving their contexts may have bound metas.
            let key = Pred::new(&p.class, self.zonk(&t));
            if let Some(k) = self
                .loop_frames
                .iter()
                .position(|f| f.pred.class == key.class && self.zonk(&f.pred.ty) == key.ty)
            {
                return Ok(self.loop_ref(k));
            }
            // A closed recursive dictionary is a constant: shared.
            if let Some((_, e)) = self.loop_closed.iter().find(|(q, _)| *q == key) {
                return Ok(e.clone());
            }
            let tys: Vec<Ty> = inst
                .vars
                .iter()
                .map(|v| {
                    sub.iter()
                        .find(|(n, _)| n == v)
                        .map(|x| x.1.clone())
                        .unwrap_or_else(|| Ty::Con(unit_tc()))
                })
                .collect();
            if self.instance_depth == 0 {
                self.depth_root = Some(Pred::new(&p.class, t.clone()));
            }
            if self.instance_depth >= MAX_INSTANCE_DEPTH {
                self.too_deep(&inst);
                return Ok(tast::Expr::Error("instance depth".into(), p.dict_ty()));
            }
            self.instance_depth += 1;
            let at = self.loop_frames.len();
            self.loop_frames.push(LoopFrame {
                pred: key,
                name: None,
                low: at,
                members: Vec::new(),
                module: inst
                    .dfun
                    .rsplit_once(".$")
                    .map_or("Main", |(m, _)| m)
                    .to_string(),
                span: inst.span,
            });
            let mut args = Vec::new();
            let mut r = Ok(());
            for c in &inst.ctx {
                match self.solve(&c.subst(&sub), local) {
                    Ok(e) => args.push(e),
                    Err(q) => {
                        r = Err(q);
                        break;
                    }
                }
            }
            self.instance_depth -= 1;
            let frame = self.loop_frames.pop().expect("loop frame");
            r?;
            let e = app_all(tast::Expr::Global(inst.dfun.clone(), tys), args);
            return Ok(self.close_loop_frame(frame, e));
        }
        // A constraint that is local only before its normalization under a
        // GADT refinement (`Pretty b` as `Pretty a` with `b ~ a`) is not
        // deferred: no given outside the branch can solve it.
        let refined_local = !self.refine_is_empty() && local(self, &self.zonk(&p.ty));
        if !local(self, &t) && !refined_local {
            let h = self.want(Pred::new(&p.class, t), Span::DUMMY);
            return Ok(tast::Expr::Hole(h));
        }
        Err(Pred::new(&p.class, t))
    }

    /// The dictionary of `p` from the givens from index `from` on (newest
    /// first), through superclasses.
    pub(crate) fn given_dict(&mut self, p: &Pred, from: usize) -> Option<tast::Expr> {
        self.given_dict_in(p, from, None)
    }

    /// [`Tc::given_dict`]. With `limit`, the size of the head of an
    /// instance whose superclass `p` is, a superclass of a given serves
    /// only when every constraint it is taken from is smaller (GHC's rule:
    /// the superclass of a recursive dictionary could otherwise be taken
    /// from itself and loop, FEAT-0157). The given kept out is noted.
    fn given_dict_in(&mut self, p: &Pred, from: usize, limit: Option<usize>) -> Option<tast::Expr> {
        let t = self.solve_norm(&p.ty);
        for k in (from..self.givens.len()).rev() {
            let (g, e) = self.givens[k].clone();
            // A packed dictionary of an existential pattern is not usable
            // by a constraint that arose before the pattern was matched.
            if let tast::Expr::Local(n, _) = &e
                && let Some(&at) = self.packed_given_at.get(n)
                && self.solving_age.is_some_and(|a| a <= at)
            {
                continue;
            }
            let g = Pred::new(&g.class, self.solve_norm(&g.ty));
            for (q, path) in self.super_closure(&g) {
                if q.class != p.class || self.solve_norm(&q.ty) != t {
                    continue;
                }
                if let Some(n) = limit
                    && path.iter().any(|(_, _, args)| tys_size(args) >= n)
                {
                    self.sc_blocked.get_or_insert_with(|| g.clone());
                    continue;
                }
                let mut e = e;
                for (c, i, args) in path {
                    e = tast::Expr::App(
                        Box::new(tast::Expr::Global(format!("{c}$super{i}"), args)),
                        Box::new(e),
                    );
                }
                return Some(e);
            }
        }
        None
    }

    /// The dictionary of the constraint of loop frame `k`, solved again
    /// above it: a reference to the dictionary being built. The frames
    /// above join `k`'s recursive group.
    fn loop_ref(&mut self, k: usize) -> tast::Expr {
        let name = match self.loop_frames[k].name.clone() {
            Some(n) => n,
            None => {
                let n = self.fresh_name("$rdict");
                self.loop_frames[k].name = Some(n.clone());
                n
            }
        };
        for f in &mut self.loop_frames[k + 1..] {
            f.low = f.low.min(k);
        }
        tast::Expr::Local(name, self.loop_frames[k].pred.dict_ty())
    }

    /// The dictionary `e` of the loop `frame` just popped: a member of the
    /// recursive group of a frame below (bound with it later), the
    /// dictionary of a group it heads (bound now), or `e` itself.
    fn close_loop_frame(&mut self, mut frame: LoopFrame, e: tast::Expr) -> tast::Expr {
        let at = self.loop_frames.len();
        if frame.low < at {
            let parent = self.loop_frames.last_mut().expect("loop frame below");
            parent.low = parent.low.min(frame.low);
            parent.members.append(&mut frame.members);
            return match frame.name {
                Some(n) => {
                    let ty = frame.pred.dict_ty();
                    parent.members.push((n.clone(), frame.pred, e));
                    tast::Expr::Local(n, ty)
                }
                None => e,
            };
        }
        if frame.name.is_none() && frame.members.is_empty() {
            return e;
        }
        let name = match frame.name.take() {
            Some(n) => n,
            None => self.fresh_name("$rdict"),
        };
        let mut members = std::mem::take(&mut frame.members);
        members.push((name.clone(), frame.pred.clone(), e));
        self.bind_loop_group(members, &name, &frame)
    }

    /// Binds the recursive group of dictionaries `members` at the top level
    /// and returns the dictionary of `head` (FEAT-0157). The bindings take
    /// what the group uses from its scope as parameters: type variables and
    /// unsolved metas, given dictionaries and holes. A closed group is a
    /// group of constants, each built once (immortal, like the other
    /// constant dictionaries) and shared by the later uses of its
    /// constraints; otherwise its functions build the dictionary one level
    /// at a time, as far as it is used, without a reference cycle.
    fn bind_loop_group(
        &mut self,
        members: Vec<(String, Pred, tast::Expr)>,
        head: &str,
        frame: &LoopFrame,
    ) -> tast::Expr {
        let names: Vec<String> = members.iter().map(|m| m.0.clone()).collect();
        let preds: Vec<Pred> = members
            .iter()
            .map(|m| Pred::new(&m.1.class, self.zonk(&m.1.ty)))
            .collect();
        let members: Vec<(String, Ty, tast::Expr)> = members
            .into_iter()
            .map(|(n, p, e)| {
                let t = self.zonk(&p.dict_ty());
                (n, t, map_dict_tys(&e, &|t| self.zonk(t)))
            })
            .collect();
        let mut fv = LoopFree::default();
        for (_, t, e) in &members {
            fv.ty(t);
            fv.expr(e, &names);
        }
        let hole_tys: Option<Vec<Ty>> = fv
            .holes
            .iter()
            .map(|h| {
                let w = self.wanted.iter().find(|w| w.hole == *h)?;
                Some(self.zonk(&w.pred.dict_ty()))
            })
            .collect();
        let Some(hole_tys) = hole_tys.filter(|_| !fv.other) else {
            self.error(err(
                "E0627",
                frame.span,
                format!(
                    "solving `{}` needs a recursive dictionary that cannot be built here",
                    show_pred(&frame.pred)
                ),
            ));
            return tast::Expr::Error("recursive dictionary".into(), frame.pred.dict_ty());
        };
        for t in &hole_tys {
            fv.ty(t);
        }
        // The type parameters: fresh names for the variables (an
        // existential skolem stays out of the binding) and the metas.
        let mut vsub: Vec<(String, Ty)> = Vec::new();
        let mut msub: Vec<(u32, Ty)> = Vec::new();
        let mut use_tys = Vec::new();
        let mut tparams = Vec::new();
        for v in &fv.vars {
            let x = self.fresh_name("$rt");
            vsub.push((v.clone(), Ty::Var(x.clone())));
            use_tys.push(Ty::Var(v.clone()));
            tparams.push(x);
        }
        for m in &fv.metas {
            let x = self.fresh_name("$rt");
            msub.push((*m, Ty::Var(x.clone())));
            use_tys.push(Ty::Meta(*m));
            tparams.push(x);
        }
        let sub = |t: &Ty| subst_metas(&t.subst(&vsub), &msub);
        // The value parameters: the given dictionaries, then the holes.
        let mut params: Vec<(String, Ty)> = Vec::new();
        let mut use_args = Vec::new();
        for (x, t) in &fv.locals {
            params.push((x.clone(), sub(t)));
            use_args.push(tast::Expr::Local(x.clone(), t.clone()));
        }
        let mut holes = Vec::new();
        for (h, t) in fv.holes.iter().zip(&hole_tys) {
            let x = self.fresh_name("$rhole");
            params.push((x.clone(), sub(t)));
            holes.push((*h, tast::Expr::Local(x, sub(t))));
            use_args.push(tast::Expr::Hole(*h));
        }
        let module = &frame.module;
        let cx = LoopSubst {
            members: names
                .iter()
                .map(|n| {
                    let g = tast::Expr::Global(
                        format!("{module}.{n}"),
                        tparams.iter().map(|x| Ty::Var(x.clone())).collect(),
                    );
                    let args = params
                        .iter()
                        .map(|(x, t)| tast::Expr::Local(x.clone(), t.clone()));
                    (n.clone(), app_all(g, args))
                })
                .collect(),
            holes,
        };
        if tparams.is_empty() && params.is_empty() {
            for (n, p) in names.iter().zip(preds) {
                let g = tast::Expr::Global(format!("{module}.{n}"), Vec::new());
                self.loop_closed.push((p, g));
            }
        }
        for (n, t, e) in &members {
            let body = loop_subst(e, &sub, &cx);
            let (rhs, ty) = wrap_dicts(&params, body, sub(t));
            let tvs = tparams
                .iter()
                .map(|x| (x.clone(), self.kind_in(x, &ty)))
                .collect();
            self.loop_dicts.push(tast::Bind {
                name: format!("{module}.{n}"),
                tvs,
                ty,
                rhs,
                span: Span::DUMMY,
                strict: false,
            });
        }
        app_all(
            tast::Expr::Global(format!("{module}.{head}"), use_tys),
            use_args,
        )
    }

    /// Head normal form of `p`: the constraints on `local` type variables
    /// it needs (instances applied). `Err` is a constraint without
    /// instance.
    pub(crate) fn hnf(
        &mut self,
        p: &Pred,
        local: &dyn Fn(&Tc, &Ty) -> bool,
        out: &mut Vec<Pred>,
    ) -> Result<(), Pred> {
        if self.has_fundeps {
            let _ = self.improve_pred(p, &[]);
        }
        let t = self.solve_norm(&p.ty);
        // Already given (e.g. the context of an enclosing signature),
        // through superclasses.
        for (g, _) in self.givens.clone() {
            let g = Pred::new(&g.class, self.solve_norm(&g.ty));
            if self
                .super_closure(&g)
                .iter()
                .any(|(q, _)| q.class == p.class && self.solve_norm(&q.ty) == t)
            {
                return Ok(());
            }
        }
        let found = if t.head_con().is_some() {
            self.instance_for(&p.class, &t)
        } else {
            None
        };
        if found.is_none() && t.head_con().is_some() && !open_mp(&t) {
            if self.finalizer_hnf(&p.class, &t, local, out) {
                return Ok(());
            }
            if self.typelit_hnf(&p.class, &t, local, out) {
                return Ok(());
            }
            return Err(Pred::new(&p.class, t));
        }
        if let Some((i, mut sub)) = found {
            let inst = self.instances[i].clone();
            self.open_instance_vars(&inst, &mut sub);
            // The equalities of its context are required (FEAT-0141): `C
            // [m]` by `instance (a ~ Char) => C [a]` decides `m := Char`.
            for (l, r) in &inst.eqs {
                if self.unify_raw(&l.subst(&sub), &r.subst(&sub)).is_err() {
                    return Err(Pred::new(&p.class, t));
                }
            }
            // Met again: a recursive dictionary, which needs nothing more
            // (FEAT-0157).
            let key = Pred::new(&p.class, self.zonk(&t));
            if self
                .hnf_stack
                .iter()
                .any(|q| q.class == key.class && self.zonk(&q.ty) == key.ty)
            {
                return Ok(());
            }
            if self.instance_depth == 0 {
                self.depth_root = Some(Pred::new(&p.class, t.clone()));
            }
            if self.instance_depth >= MAX_INSTANCE_DEPTH {
                self.too_deep(&inst);
                return Ok(());
            }
            self.instance_depth += 1;
            self.hnf_stack.push(key);
            let mut r = Ok(());
            for c in &inst.ctx {
                r = self.hnf(&c.subst(&sub), local, out);
                if r.is_err() {
                    break;
                }
            }
            self.hnf_stack.pop();
            self.instance_depth -= 1;
            return r;
        }
        if local(self, &t) {
            let q = Pred::new(&p.class, t);
            if !out.contains(&q) {
                out.push(q);
            }
        }
        Ok(())
    }

    /// The dictionary that the structural rules of finalization give
    /// `class` at `t` when no instance matches (FEAT-0129, 03-type-system.md
    /// §3.1): a type with `Drop` releases by dropping it (`releaseByDrop`),
    /// and a closed shared type drops trivially (`dropShared`) as a
    /// component of a linear-only container (`Int` of `(OwnedPtr T, Int)`),
    /// i.e. in the context of an instance for a linear-only type: a linear
    /// argument of a shared type (`Int`, `Maybe Int`) is still consumed
    /// explicitly (Linear Haskell).
    fn finalizer_rule(
        &mut self,
        class: &str,
        t: &Ty,
        local: &dyn Fn(&Tc, &Ty) -> bool,
    ) -> Option<tast::Expr> {
        if class == RELEASE && self.globals.contains_key(RELEASE_BY_DROP) {
            let n = self.wanted.len();
            return match self.solve(&Pred::new(DROP, t.clone()), local) {
                Ok(d) => {
                    let m = tast::Expr::App(
                        Box::new(tast::Expr::Global(RELEASE_BY_DROP.into(), vec![t.clone()])),
                        Box::new(d),
                    );
                    Some(finalizer_dict(RELEASE, t, m))
                }
                Err(_) => {
                    self.wanted.truncate(n);
                    None
                }
            };
        }
        if class == DROP && self.drops_shared(t) {
            let m = tast::Expr::Global(DROP_SHARED.into(), vec![t.clone()]);
            return Some(finalizer_dict(DROP, t, m));
        }
        None
    }

    /// The dictionary of the built-in class `KnownNat` / `KnownSymbol` at a
    /// type-level literal (FEAT-0144, 14-achc-advanced.md §2.9): the
    /// class's single method is the value (`SNat n` is a newtype of
    /// `Natural`, `SSymbol s` of `String`). `KnownNat p` of a polynomial
    /// `p` whose atoms are known naturals computes its value from theirs
    /// at run time (`KnownNat (n + 1)` from `KnownNat n`).
    fn typelit_dict(
        &mut self,
        class: &str,
        t: &Ty,
        local: &dyn Fn(&Tc, &Ty) -> bool,
    ) -> Option<tast::Expr> {
        use crate::typelits::{KNOWN_NAT, KNOWN_SYMBOL, nat_of, symbol_of};
        let app = |f: tast::Expr, a: tast::Expr| tast::Expr::App(Box::new(f), Box::new(a));
        let value = if class == KNOWN_NAT {
            let v = match nat_of(t) {
                Some(n) => nat_value(&n),
                None => self.poly_value(t, local)?,
            };
            app(
                tast::Expr::Con("GHC.TypeNats.UnsafeSNat".into(), vec![t.clone()]),
                v,
            )
        } else if class == KNOWN_SYMBOL {
            let s = symbol_of(t)?;
            app(
                tast::Expr::Con("GHC.TypeLits.UnsafeSSymbol".into(), vec![t.clone()]),
                tast::Expr::Lit(tast::Lit::Str(s.into())),
            )
        } else {
            return None;
        };
        Some(app(
            tast::Expr::Con(format!("{class}$Dict"), vec![t.clone()]),
            value,
        ))
    }

    /// The value of the natural `t`, a sum of products of atoms that are
    /// known naturals (their `KnownNat` solved), as an expression of type
    /// `Natural`.
    fn poly_value(&mut self, t: &Ty, local: &dyn Fn(&Tc, &Ty) -> bool) -> Option<tast::Expr> {
        use crate::typelits::{KNOWN_NAT, is_nat_arith, to_poly};
        if !is_nat_arith(t) {
            return None;
        }
        let terms = to_poly(t).term_list();
        // A stuck application (`n - 1`) is not a polynomial.
        if let [(m, c)] = terms.as_slice()
            && c.is_one()
            && matches!(m.as_slice(), [(a, 1)] if is_nat_arith(a))
        {
            return None;
        }
        let g = |f: &str| tast::Expr::Global(format!("GHC.TypeNats.{f}"), vec![]);
        let app = |f: tast::Expr, a: tast::Expr| tast::Expr::App(Box::new(f), Box::new(a));
        let app2 = |f: &str, a, b| app(app(g(f), a), b);
        let mut sum: Option<tast::Expr> = None;
        for (m, c) in terms {
            let mut term = (!c.is_one() || m.is_empty()).then(|| nat_value(&c));
            for (a, e) in m {
                if matches!(a, Ty::Meta(_)) {
                    return None;
                }
                let d = self.solve(&Pred::new(KNOWN_NAT, a.clone()), local).ok()?;
                let sing = app(
                    tast::Expr::Global("GHC.TypeNats.natSing".into(), vec![a.clone()]),
                    d,
                );
                let mut f = app(
                    tast::Expr::Global("GHC.TypeNats.fromSNat".into(), vec![a]),
                    sing,
                );
                if e != 1 {
                    let k = tast::Expr::Lit(tast::Lit::Int(i64::from(e)));
                    f = app2("natPower", f, k);
                }
                term = Some(match term {
                    Some(x) => app2("natTimes", x, f),
                    None => f,
                });
            }
            let term = term?;
            sum = Some(match sum {
                Some(s) => app2("natPlus", s, term),
                None => term,
            });
        }
        sum
    }

    /// [`Tc::typelit_dict`] for the head normal form: a literal needs
    /// nothing; a polynomial needs `KnownNat` of its atoms.
    fn typelit_hnf(
        &mut self,
        class: &str,
        t: &Ty,
        local: &dyn Fn(&Tc, &Ty) -> bool,
        out: &mut Vec<Pred>,
    ) -> bool {
        use crate::typelits::{KNOWN_NAT, KNOWN_SYMBOL, is_nat_arith, nat_of, symbol_of, to_poly};
        if (class == KNOWN_NAT && nat_of(t).is_some())
            || (class == KNOWN_SYMBOL && symbol_of(t).is_some())
        {
            return true;
        }
        if class != KNOWN_NAT || !is_nat_arith(t) {
            return false;
        }
        let terms = to_poly(t).term_list();
        if let [(m, c)] = terms.as_slice()
            && c.is_one()
            && matches!(m.as_slice(), [(a, 1)] if is_nat_arith(a))
        {
            return false;
        }
        for (m, _) in terms {
            for (a, _) in m {
                if self.hnf(&Pred::new(KNOWN_NAT, a), local, out).is_err() {
                    return false;
                }
            }
        }
        true
    }

    /// [`Tc::finalizer_rule`] for the head normal form: the constraints
    /// that `Release t` needs through `Drop t` go to `out`.
    fn finalizer_hnf(
        &mut self,
        class: &str,
        t: &Ty,
        local: &dyn Fn(&Tc, &Ty) -> bool,
        out: &mut Vec<Pred>,
    ) -> bool {
        if class == RELEASE && self.globals.contains_key(RELEASE_BY_DROP) {
            let n = out.len();
            if self.hnf(&Pred::new(DROP, t.clone()), local, out).is_ok() {
                return true;
            }
            out.truncate(n);
            return false;
        }
        class == DROP && self.drops_shared(t)
    }

    /// Whether `t` drops trivially (`dropShared`): a closed type that is
    /// not linear-only, as a component in the context of an instance for a
    /// linear-only type.
    fn drops_shared(&self, t: &Ty) -> bool {
        if self.instance_depth == 0 || !self.globals.contains_key(DROP_SHARED) {
            return false;
        }
        if !self
            .depth_root
            .as_ref()
            .is_some_and(|r| self.is_ltype(&r.ty))
        {
            return false;
        }
        let t = self.zonk(t);
        let mut vs = Vec::new();
        t.vars(&mut vs);
        vs.is_empty() && !has_meta(&t) && !self.is_ltype(&t)
    }

    /// Whether dropping a value of the closed type `t` only gives memory
    /// back: a shared type, or a type whose `Drop` comes from the
    /// instances of Cirka.Ownership alone (`Unique a`, `Maybe (Unique
    /// a)`, `(Unique a, Int)`). The unwinding gives that memory back as
    /// well, so such values are not guarded on the exception path
    /// (03-type-system.md §3.1, FEAT-0129).
    pub(crate) fn drop_is_memory_only(&self, t: &Ty) -> bool {
        self.memory_only_in(&self.zonk(t), 0)
    }

    fn memory_only_in(&self, t: &Ty, depth: usize) -> bool {
        if !self.is_ltype(t) {
            return true;
        }
        if depth > MAX_INSTANCE_DEPTH {
            return false;
        }
        let Some((i, sub)) = self.instance_for(DROP, t) else {
            return false;
        };
        let inst = &self.instances[i];
        inst.dfun.starts_with("Cirka.Ownership.")
            && inst
                .ctx
                .iter()
                .all(|c| self.memory_only_in(&c.ty.subst(&sub), depth + 1))
    }

    /// The component of the closed type `t` (or `t` itself) whose lack of
    /// both `Drop` and `Release` keeps `t` from having them, through the
    /// instances of the containers (`Conn` of `Maybe Conn`, FEAT-0129).
    pub(crate) fn unfinalizable_part(&mut self, t: &Ty) -> Ty {
        let mut t = self.zonk(t);
        for _ in 0..MAX_INSTANCE_DEPTH {
            let Some((i, sub)) = self
                .instance_for(RELEASE, &t)
                .or_else(|| self.instance_for(DROP, &t))
            else {
                break;
            };
            let parts: Vec<Ty> = self.instances[i]
                .ctx
                .iter()
                .map(|c| c.ty.subst(&sub))
                .collect();
            let next = parts.into_iter().find(|c| {
                self.is_ltype(c)
                    && self.closed_instance(DROP, c).is_none()
                    && self.closed_instance(RELEASE, c).is_none()
            });
            match next {
                Some(c) => t = c,
                None => break,
            }
        }
        t
    }

    fn no_instance(&mut self, p: &Pred, span: Span) {
        let mut d = err("E0608", span, format!("no instance for `{}`", show_pred(p)));
        d = match &p.ty {
            // A type of an existential field (FEAT-0140).
            Ty::Var(v) if self.skolem_origin.contains_key(v) => d.with_help(format!(
                "add `{} {}` to the context of the constructor `{}`",
                short(&p.class),
                achc_rename::display_name(v),
                short(&self.skolem_origin[v].0)
            )),
            // A rigid variable of a polymorphic type (FEAT-0155): only its
            // own context is given.
            Ty::Var(v) if self.poly_origin.contains_key(v) => d.with_note(format!(
                "`{}` is bound by {}, whose context does not include `{}`",
                achc_rename::display_name(v),
                self.rigid_origin(v),
                show_pred(p)
            )),
            Ty::Var(v) => d.with_help(format!(
                "add `{} {}` to the context of the type signature",
                short(&p.class),
                achc_rename::display_name(v)
            )),
            Ty::Fun(..) => d.with_note("functions have no instances of this class"),
            // The built-in classes (FEAT-0144).
            _ if p.class == crate::typelits::KNOWN_NAT => d.with_note(
                "`KnownNat` is solved for a literal, and for a sum or product (or power by a \
                 literal) of naturals whose `KnownNat` is known; not for `-`, `Div`, `Mod` or `Log2`",
            ),
            _ if p.class == crate::typelits::KNOWN_SYMBOL => {
                d.with_note("`KnownSymbol` is solved for a literal string")
            }
            _ => d.with_help("declare an instance, or derive it with a `deriving` clause"),
        };
        self.error(d);
    }

    fn ambiguous(&mut self, p: &Pred, span: Span) {
        // A follow-up of a refused GADT or existential pattern (FEAT-0140).
        if self.mentions_err_meta(&p.ty) {
            return;
        }
        self.error(
            err(
                "E0609",
                span,
                format!(
                    "ambiguous type variable in the constraint `{}`",
                    show_pred(p)
                ),
            )
            .with_help("add a type annotation that fixes the type (e.g. `:: Int`)"),
        );
    }

    /// Defaults the metas of `cands` that only appear as `C m` with a
    /// numeric class `C` (Haskell 2010 §4.3.4).
    fn default_metas(&mut self, cands: &[u32], preds: &[Pred]) {
        // Reduce through instances first: `Show [Maybe t]` constrains `t`
        // as `Show t`.
        let mut reduced = Vec::new();
        let quiet = std::mem::replace(&mut self.depth_quiet, true);
        for p in preds {
            let mut out = Vec::new();
            match self.hnf(p, &|_, _| true, &mut out) {
                Ok(()) => reduced.extend(out),
                Err(q) => reduced.push(q),
            }
        }
        self.depth_quiet = quiet;
        let preds = &reduced[..];
        for &m in cands {
            if self.shallow(&Ty::Meta(m)) != Ty::Meta(m) {
                continue;
            }
            let mut on = Vec::new();
            let mut simple = true;
            for p in preds {
                let t = self.zonk(&p.ty);
                let mut ms = Vec::new();
                self.metas_of(&t, &mut ms);
                if !ms.contains(&m) {
                    continue;
                }
                if t == Ty::Meta(m) {
                    on.push(p.class.clone());
                } else {
                    simple = false;
                }
            }
            if !simple || !on.iter().any(|c| is_numeric(c)) {
                continue;
            }
            for cand in [self.integer_ty(), Ty::Con(prim("Double"))] {
                let ok = on.iter().all(|c| {
                    let mut out = Vec::new();
                    self.hnf(&Pred::new(c, cand.clone()), &|_, _| true, &mut out)
                        .is_ok()
                        && out.is_empty()
                });
                if ok {
                    self.solve_meta(m, cand);
                    break;
                }
            }
        }
    }

    /// Splits the constraints of an inferred group: the context of the
    /// generalized bindings (on metas of `ms`) and the constraints whose
    /// holes the group solves. Others are deferred to the enclosing scope.
    pub(crate) fn generalize_preds(
        &mut self,
        new: Vec<Wanted>,
        ms: &mut Vec<u32>,
        tys: &[Ty],
        restricted: bool,
    ) -> (Vec<Pred>, Vec<Wanted>) {
        // The inner metas that functional dependencies determine from
        // generalized ones are generalized too (FEAT-0143): `f x = do
        // { _ <- get; return x }` has the type `MonadState s m => a -> m a`.
        if self.has_fundeps && !ms.is_empty() {
            let level = self.level();
            let preds: Vec<Pred> = new.iter().map(|w| w.pred.clone()).collect();
            let mut known = ms.clone();
            self.close_by_fundeps(&preds, &mut known);
            for m in known {
                if !ms.contains(&m) && self.meta_level(m) > level {
                    ms.push(m);
                }
            }
        }
        let mut mine = Vec::new();
        for mut w in new {
            w.pred.ty = self.zonk(&w.pred.ty);
            let mut mm = Vec::new();
            self.metas_of(&w.pred.ty, &mut mm);
            if mm.iter().any(|m| ms.contains(m)) {
                mine.push(w);
            } else {
                self.wanted.push(w);
            }
        }
        if restricted {
            // Constrained variables stay monomorphic (and may be
            // defaulted at the top level).
            let level = self.level();
            for w in &mine {
                let mut mm = Vec::new();
                self.metas_of(&w.pred.ty, &mut mm);
                for m in mm {
                    self.set_meta_level(m, level);
                    ms.retain(|x| *x != m);
                }
            }
            self.wanted.extend(mine);
            return (Vec::new(), Vec::new());
        }
        // Ambiguous variables: constrained but not in the types, nor
        // determined by functional dependencies from those in the types.
        let mut in_tys = Vec::new();
        for t in tys {
            self.metas_of(t, &mut in_tys);
        }
        if self.has_fundeps {
            let preds: Vec<Pred> = mine.iter().map(|w| w.pred.clone()).collect();
            self.close_by_fundeps(&preds, &mut in_tys);
        }
        let mut amb = Vec::new();
        for w in &mine {
            let mut mm = Vec::new();
            self.metas_of(&w.pred.ty, &mut mm);
            for m in mm {
                if ms.contains(&m) && !in_tys.contains(&m) && !amb.contains(&m) {
                    amb.push(m);
                }
            }
        }
        if !amb.is_empty() {
            let preds: Vec<Pred> = mine.iter().map(|w| w.pred.clone()).collect();
            self.default_metas(&amb, &preds);
            ms.retain(|m| self.shallow(&Ty::Meta(*m)) == Ty::Meta(*m));
        }
        let gms: Vec<u32> = ms.clone();
        let local = move |tc: &Tc, t: &Ty| {
            let mut mm = Vec::new();
            tc.metas_of(t, &mut mm);
            mm.iter().any(|m| gms.contains(m))
        };
        let mut ctx = Vec::new();
        let mut ok = Vec::new();
        for w in mine {
            match self.solving(&w, |tc| tc.hnf(&w.pred, &local, &mut ctx)) {
                Ok(()) => ok.push(w),
                Err(p) => {
                    let ground = {
                        let mut mm = Vec::new();
                        self.metas_of(&p.ty, &mut mm);
                        mm.is_empty()
                    };
                    if ground || (p.ty.head_con().is_some() && !open_mp(&p.ty)) {
                        self.no_instance(&p, w.span);
                    } else {
                        self.ambiguous(&p, w.span);
                    }
                }
            }
        }
        // Constraints implied by a superclass of another are dropped. A
        // variable that is still ambiguous is not generalized: its
        // constraints go to the enclosing scope (and are reported at the
        // top level).
        let level = self.level();
        let mut kept: Vec<Pred> = Vec::new();
        for p in &ctx {
            let implied = ctx
                .iter()
                .any(|q| q != p && self.super_closure(q)[1..].iter().any(|(r, _)| r == p));
            if implied {
                continue;
            }
            let mut mm = Vec::new();
            self.metas_of(&p.ty, &mut mm);
            if mm.iter().any(|m| !in_tys.contains(m)) {
                for m in mm {
                    if !in_tys.contains(&m) {
                        self.set_meta_level(m, level);
                        ms.retain(|x| *x != m);
                    }
                }
                continue;
            }
            kept.push(p.clone());
        }
        (kept, ok)
    }

    /// Solves the holes of `ws` with the dictionary parameters `dicts`
    /// (for the context `ctx` given by their types).
    pub(crate) fn solve_with(&mut self, ws: Vec<Wanted>, dicts: &[(String, Ty)]) {
        let gstart = self.givens.len();
        for (d, t) in dicts {
            let (h, args) = t.spine();
            if let Ty::Con(class) = h
                && !args.is_empty()
            {
                let tys = args.into_iter().cloned().collect();
                self.givens.push((
                    Pred::new(class, crate::infer::pack_class_tys(tys)),
                    tast::Expr::Local(d.clone(), t.clone()),
                ));
            }
        }
        let mut reported = Vec::new();
        for w in ws {
            let r = self.solving(&w, |tc| {
                tc.solve(&w.pred, &|tc, t| {
                    // Only generalized variables (now rigid) are local here.
                    let mut vs = Vec::new();
                    tc.zonk(t).vars(&mut vs);
                    !vs.is_empty()
                })
            });
            match r {
                Ok(e) => {
                    self.dict_sol.insert(w.hole, e);
                }
                Err(p) => self.report_unsolved_once(&p, w.span, &mut reported),
            }
        }
        self.givens.truncate(gstart);
    }

    /// The constraints of a binding with a signature: those on its own
    /// type variables (`skolems`) or on metas created inside it are solved
    /// from the givens; others are deferred.
    pub(crate) fn solve_sig(&mut self, new: Vec<Wanted>, skolems: &[String]) {
        let level = self.level();
        // The new metas of improvement are the binding's own.
        self.improve_at(&new, level + 1);
        let mut must = Vec::new();
        // A meta of an equality deferred on an untouchable meta
        // (FEAT-0146) may be decided when the equality is checked: its
        // constraints wait (unless they mention this scope's variables).
        let pending = if self.untouched_is_empty() {
            Vec::new()
        } else {
            self.untouched_metas(false)
        };
        for mut w in new {
            w.pred.ty = self.zonk(&w.pred.ty);
            if self.is_local_sig(&w.pred.ty, skolems, level)
                && (pending.is_empty() || !self.waits_for_untouched(&w.pred.ty, skolems, &pending))
            {
                must.push(w);
            } else {
                self.wanted.push(w);
            }
        }
        // Inner metas that remain are ambiguous: default them.
        let mut cands = Vec::new();
        for w in &must {
            let mut mm = Vec::new();
            self.metas_of(&w.pred.ty, &mut mm);
            for m in mm {
                if self.meta_level(m) > level && !cands.contains(&m) {
                    cands.push(m);
                }
            }
        }
        let preds: Vec<Pred> = must.iter().map(|w| w.pred.clone()).collect();
        self.default_metas(&cands, &preds);
        let sk = skolems.to_vec();
        let mut reported = Vec::new();
        for w in must {
            let local = |tc: &Tc, t: &Ty| tc.is_local_sig(t, &sk, level);
            let r = self.solving(&w, |tc| tc.solve(&w.pred, &local));
            match r {
                Ok(e) => {
                    self.dict_sol.insert(w.hole, e);
                }
                Err(p) => self.report_unsolved_once(&p, w.span, &mut reported),
            }
        }
    }

    /// [`Tc::solve_sig`] for a binding or expression checked with the
    /// givens from `gstart`: a new constraint that one of them is (or has
    /// as a superclass) is solved by it first, even when it does not
    /// mention the rigid variables `skolems`, as GHC tries the innermost
    /// givens first (`withKnownNat s (SomeNat p)` with `(KnownNat n => r)`
    /// for `withKnownNat`'s argument, FEAT-0144; a local signature's
    /// context on a scoped type variable).
    pub(crate) fn solve_implication(
        &mut self,
        new: Vec<Wanted>,
        skolems: &[String],
        gstart: usize,
    ) {
        let mut rest = Vec::new();
        for w in new {
            match self.solving(&w, |tc| tc.given_dict(&w.pred, gstart)) {
                Some(e) => {
                    self.dict_sol.insert(w.hole, e);
                }
                None => rest.push(w),
            }
        }
        self.solve_sig(rest, skolems);
    }

    /// Whether the constraint on `t` mentions a meta of `pending` and none
    /// of `skolems` (FEAT-0146).
    fn waits_for_untouched(&self, t: &Ty, skolems: &[String], pending: &[u32]) -> bool {
        let mut vs = Vec::new();
        t.vars(&mut vs);
        if vs.iter().any(|v| skolems.contains(v)) {
            return false;
        }
        let mut mm = Vec::new();
        self.metas_of(t, &mut mm);
        mm.iter().any(|m| pending.contains(m))
    }

    fn is_local_sig(&self, t: &Ty, skolems: &[String], level: u32) -> bool {
        let t = self.zonk(t);
        let mut vs = Vec::new();
        t.vars(&mut vs);
        if vs.iter().any(|v| skolems.contains(v)) {
            return true;
        }
        let mut mm = Vec::new();
        self.metas_of(&t, &mut mm);
        mm.iter().any(|m| self.meta_level(*m) > level)
    }

    /// [`Tc::report_unsolved`] unless the same constraint (zonked) is in
    /// `reported`: as GHC, which solves a wanted constraint from an equal
    /// one, an unsolvable constraint is reported once, at its first
    /// occurrence (BUG-0056).
    fn report_unsolved_once(&mut self, p: &Pred, span: Span, reported: &mut Vec<Pred>) {
        let z = Pred::new(&p.class, self.zonk(&p.ty));
        if reported.contains(&z) {
            return;
        }
        reported.push(z);
        self.report_unsolved(p, span);
    }

    fn report_unsolved(&mut self, p: &Pred, span: Span) {
        // A data instance is shown as its family's application (FEAT-0141).
        let shown;
        let p = if self.fams.reps.is_empty() {
            p
        } else {
            shown = Pred::new(&p.class, self.fam_display(&p.ty));
            &shown
        };
        let mut mm = Vec::new();
        self.metas_of(&p.ty, &mut mm);
        if !mm.is_empty() && (p.ty.head_con().is_none() || open_mp(&p.ty)) {
            self.ambiguous(p, span);
        } else {
            self.no_instance(p, span);
        }
    }

    /// The constraints left at the top level: defaulting, then instances.
    pub fn solve_top(&mut self) {
        // The equalities on untouchable metas that nothing decided
        // (FEAT-0146).
        self.settle_untouched(None);
        if self.fams.on {
            self.retry_fam_eqs();
        }
        let ws = std::mem::take(&mut self.wanted);
        self.improve_at(&ws, self.level());
        let mut cands = Vec::new();
        let mut preds = Vec::new();
        for w in &ws {
            let t = self.zonk(&w.pred.ty);
            self.metas_of(&t, &mut cands);
            preds.push(Pred::new(&w.pred.class, t));
        }
        self.default_metas(&cands, &preds);
        // The family equalities still deferred cannot be decided any more
        // (FEAT-0141).
        if self.fams.on {
            self.report_fam_eqs(None);
        }
        let mut reported = Vec::new();
        for w in ws {
            match self.solving(&w, |tc| tc.solve(&w.pred, &|_, _| true)) {
                Ok(e) => {
                    self.dict_sol.insert(w.hole, e);
                }
                Err(p) => self.report_unsolved_once(&p, w.span, &mut reported),
            }
        }
        // Holes created while solving (none are deferred at the top).
        let rest = std::mem::take(&mut self.wanted);
        for w in rest {
            self.report_unsolved_once(&w.pred, w.span, &mut reported);
        }
    }
}

/// `t` without its last arguments `vs` (which must not occur elsewhere).
fn eta_reduce(t: &Ty, vs: &[String]) -> Option<Ty> {
    let mut t = t.clone();
    for v in vs.iter().rev() {
        let Ty::App(f, a) = &t else { return None };
        if !matches!(&**a, Ty::Var(x) if x == v) {
            return None;
        }
        t = (**f).clone();
    }
    let mut free = Vec::new();
    t.vars(&mut free);
    if free.iter().any(|x| vs.contains(x)) {
        return None;
    }
    Some(t)
}

/// A multi-parameter constraint with a type variable or meta in an
/// argument and no matching instance yet: like a constraint on a variable,
/// it is deferred or taken from the context instead of being an error.
fn open_mp(t: &Ty) -> bool {
    match crate::types::mp_args(t) {
        Some(args) => args.iter().any(|a| {
            let mut vs = Vec::new();
            a.vars(&mut vs);
            !vs.is_empty() || has_meta(a)
        }),
        None => false,
    }
}

/// The library functions of the structural rules of finalization
/// (FEAT-0129).
const RELEASE_BY_DROP: &str = "Cirka.Ownership.releaseByDrop";
const DROP_SHARED: &str = "Cirka.Ownership.dropShared";

/// The dictionary of the single-method class `class` (`Drop`, `Release`)
/// at `t`, with the method `m`.
fn finalizer_dict(class: &str, t: &Ty, m: tast::Expr) -> tast::Expr {
    tast::Expr::App(
        Box::new(tast::Expr::Con(format!("{class}$Dict"), vec![t.clone()])),
        Box::new(m),
    )
}

/// GHC's size of a type: the number of its constructors and variables
/// (the superclass rule, FEAT-0157).
fn ty_size(t: &Ty) -> usize {
    match t {
        Ty::Var(_) | Ty::Meta(_) | Ty::Con(_) => 1,
        Ty::App(a, b) => ty_size(a) + ty_size(b),
        Ty::Fun(a, b) => 1 + ty_size(a) + ty_size(b),
        Ty::Forall(_, b) => ty_size(b),
    }
}

/// The size of the arguments of a class constraint.
fn tys_size(ts: &[Ty]) -> usize {
    ts.iter().map(ty_size).sum()
}

/// `t` with the metas of `sub` replaced.
fn subst_metas(t: &Ty, sub: &[(u32, Ty)]) -> Ty {
    match t {
        Ty::Meta(m) => sub
            .iter()
            .find(|(k, _)| k == m)
            .map_or_else(|| t.clone(), |x| x.1.clone()),
        Ty::Var(_) | Ty::Con(_) => t.clone(),
        Ty::App(a, b) => Ty::App(Box::new(subst_metas(a, sub)), Box::new(subst_metas(b, sub))),
        Ty::Fun(a, b) => Ty::fun(subst_metas(a, sub), subst_metas(b, sub)),
        Ty::Forall(vs, b) => Ty::Forall(vs.clone(), Box::new(subst_metas(b, sub))),
    }
}

/// A dictionary expression (made of locals, globals, constructors,
/// applications, holes and errors) with its types mapped by `f`.
fn map_dict_tys(e: &tast::Expr, f: &dyn Fn(&Ty) -> Ty) -> tast::Expr {
    match e {
        tast::Expr::Local(n, t) => tast::Expr::Local(n.clone(), f(t)),
        tast::Expr::Global(n, ts) => tast::Expr::Global(n.clone(), ts.iter().map(f).collect()),
        tast::Expr::Con(n, ts) => tast::Expr::Con(n.clone(), ts.iter().map(f).collect()),
        tast::Expr::App(g, a) => {
            tast::Expr::App(Box::new(map_dict_tys(g, f)), Box::new(map_dict_tys(a, f)))
        }
        tast::Expr::Error(m, t) => tast::Expr::Error(m.clone(), f(t)),
        tast::Expr::Coerce(x, t) => tast::Expr::Coerce(Box::new(map_dict_tys(x, f)), f(t)),
        _ => e.clone(),
    }
}

/// What a recursive group of dictionaries uses from its scope, in the
/// order of first use (FEAT-0157).
#[derive(Default)]
struct LoopFree {
    vars: Vec<String>,
    metas: Vec<u32>,
    /// Given dictionaries.
    locals: Vec<(String, Ty)>,
    holes: Vec<u32>,
    /// An expression that a dictionary is not made of.
    other: bool,
}

impl LoopFree {
    fn ty(&mut self, t: &Ty) {
        self.ty_in(t, &[]);
    }

    fn ty_in(&mut self, t: &Ty, bound: &[String]) {
        match t {
            Ty::Var(v) => {
                if !bound.contains(v) && !self.vars.contains(v) {
                    self.vars.push(v.clone());
                }
            }
            Ty::Meta(m) => {
                if !self.metas.contains(m) {
                    self.metas.push(*m);
                }
            }
            Ty::Con(_) => {}
            Ty::App(a, b) | Ty::Fun(a, b) => {
                self.ty_in(a, bound);
                self.ty_in(b, bound);
            }
            Ty::Forall(vs, b) => {
                let mut bound = bound.to_vec();
                bound.extend(vs.iter().cloned());
                self.ty_in(b, &bound);
            }
        }
    }

    /// The uses of `e`, whose locals named in `members` are the group's
    /// own dictionaries.
    fn expr(&mut self, e: &tast::Expr, members: &[String]) {
        match e {
            tast::Expr::Local(n, t) => {
                if !members.contains(n) && !self.locals.iter().any(|(x, _)| x == n) {
                    self.locals.push((n.clone(), t.clone()));
                }
                self.ty(t);
            }
            tast::Expr::Global(_, ts) | tast::Expr::Con(_, ts) => {
                for t in ts {
                    self.ty(t);
                }
            }
            tast::Expr::App(f, a) => {
                self.expr(f, members);
                self.expr(a, members);
            }
            tast::Expr::Hole(h) => {
                if !self.holes.contains(h) {
                    self.holes.push(*h);
                }
            }
            tast::Expr::Error(_, t) => self.ty(t),
            tast::Expr::Coerce(x, t) => {
                self.expr(x, members);
                self.ty(t);
            }
            tast::Expr::Lit(_) => {}
            _ => self.other = true,
        }
    }
}

/// The replacements in the dictionaries of a recursive group: its own
/// dictionaries (references to the bindings with the parameters passed
/// on) and the holes (parameters).
struct LoopSubst {
    members: Vec<(String, tast::Expr)>,
    holes: Vec<(u32, tast::Expr)>,
}

/// A dictionary of a recursive group as the body of its binding, its types
/// mapped by `sub`.
fn loop_subst(e: &tast::Expr, sub: &dyn Fn(&Ty) -> Ty, cx: &LoopSubst) -> tast::Expr {
    match e {
        tast::Expr::Local(n, t) => match cx.members.iter().find(|(m, _)| m == n) {
            Some((_, r)) => r.clone(),
            None => tast::Expr::Local(n.clone(), sub(t)),
        },
        tast::Expr::Hole(h) => match cx.holes.iter().find(|(k, _)| k == h) {
            Some((_, r)) => r.clone(),
            None => e.clone(),
        },
        tast::Expr::App(f, a) => tast::Expr::App(
            Box::new(loop_subst(f, sub, cx)),
            Box::new(loop_subst(a, sub, cx)),
        ),
        tast::Expr::Coerce(x, t) => tast::Expr::Coerce(Box::new(loop_subst(x, sub, cx)), sub(t)),
        _ => map_dict_tys(e, sub),
    }
}

pub(crate) fn has_meta(t: &Ty) -> bool {
    match t {
        Ty::Meta(_) => true,
        Ty::Var(_) | Ty::Con(_) => false,
        Ty::App(a, b) | Ty::Fun(a, b) => has_meta(a) || has_meta(b),
        Ty::Forall(_, b) => has_meta(b),
    }
}

/// The dictionary field of a method: `forall extra. ctx -> τ`.
fn method_field(s: &Scheme, nv: usize) -> Ty {
    let extra_preds = &s.preds[1..];
    let body = extra_preds
        .iter()
        .rev()
        .fold(s.ty.clone(), |t, p| Ty::fun(p.dict_ty(), t));
    if s.vars.len() > nv {
        Ty::Forall(s.vars[nv..].to_vec(), Box::new(body))
    } else {
        body
    }
}

// ---- functional dependencies (FEAT-0143, 14-achc-advanced.md §2.3) ----

impl Tc {
    /// Improvement of the constraints `ws` by the functional dependencies,
    /// with new metas at `level`: the determined arguments of each one
    /// (and of its superclasses) are unified with those of the instances,
    /// the givens (through superclasses) and the other constraints whose
    /// determining arguments match, until nothing changes. A mismatch is
    /// E0601 at the constraint (once).
    pub(crate) fn improve_at(&mut self, ws: &[Wanted], level: u32) {
        if !self.has_fundeps || ws.is_empty() {
            return;
        }
        let saved = self.set_level(level);
        for _ in 0..IMPROVE_ROUNDS {
            let mut changed = false;
            let (all, origins) = self.with_wanted_supers(ws);
            for (i, w) in all.iter().enumerate() {
                if self.fd_failed.contains(&w.hole) {
                    continue;
                }
                let others = &all[i + 1..];
                match self.solving(w, |tc| tc.improve_pred(&w.pred, others)) {
                    Ok(c) => changed |= c,
                    Err(clash) => {
                        self.fd_failed.insert(w.hole);
                        self.fd_clash(&w.pred, origins[i].as_ref(), w.span, clash);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.set_level(saved);
    }

    /// The constraints `ws` followed by those of their superclasses that
    /// have functional dependencies, for improvement only (GHC's derived
    /// superclass constraints, FEAT-0156): with `class MonadState Int m =>
    /// Counter m`, a wanted `Counter m` determines the state of a wanted
    /// `MonadState s m` as `Int`. A superclass keeps its constraint's
    /// hole, age, depth and span (a mismatch is reported there); the
    /// second list has the constraint of each superclass.
    fn with_wanted_supers(&self, ws: &[Wanted]) -> (Vec<Wanted>, Vec<Option<Pred>>) {
        let mut all = ws.to_vec();
        let mut origins = vec![None; ws.len()];
        for w in ws {
            let p = Pred::new(&w.pred.class, self.zonk(&w.pred.ty));
            for (q, _) in self.super_closure(&p).into_iter().skip(1) {
                if self
                    .classes
                    .get(&q.class)
                    .is_some_and(|ci| !ci.fundeps.is_empty())
                {
                    all.push(Wanted {
                        pred: q,
                        ..w.clone()
                    });
                    origins.push(Some(p.clone()));
                }
            }
        }
        (all, origins)
    }

    /// E0601 for a type that a functional dependency determines
    /// otherwise; `origin` is the constraint of which `p` is a
    /// superclass.
    fn fd_clash(&mut self, p: &Pred, origin: Option<&Pred>, span: Span, c: FdClash) {
        let p = Pred::new(&p.class, self.zonk(&p.ty));
        let of = match origin {
            Some(o) => format!(
                " (a superclass of `{}`)",
                show_pred(&Pred::new(&o.class, self.zonk(&o.ty)))
            ),
            None => String::new(),
        };
        let mut d = err(
            "E0601",
            span,
            format!(
                "couldn't match type `{}` with `{}`",
                show(&c.det),
                show(&c.actual)
            ),
        )
        .with_note(format!(
            "arising from the functional dependency `{}` of `{}` between the constraint `{}`{of} and {}",
            c.fd,
            short(&p.class),
            show_pred(&p),
            c.with
        ));
        if let Some(at) = c.at {
            d = d.with_secondary(at, "the instance is here");
        }
        self.error(d);
    }

    /// One round of improvement of `p` (see [`Tc::improve_at`]) by the
    /// instances, the givens and the constraints `others`: whether a type
    /// changed.
    pub(crate) fn improve_pred(&mut self, p: &Pred, others: &[Wanted]) -> Result<bool, FdClash> {
        let Some(ci) = self.classes.get(&p.class) else {
            return Ok(false);
        };
        if ci.fundeps.is_empty() {
            return Ok(false);
        }
        let ci = ClassInfo {
            methods: Vec::new(),
            defaults: HashSet::new(),
            ..ci.clone()
        };
        let mut changed = false;
        let insts: Vec<InstInfo> = self
            .instances
            .iter()
            .filter(|i| i.class == p.class)
            .cloned()
            .collect();
        for inst in &insts {
            let other = ci.head_args(&inst.head);
            changed |=
                self.improve_by(&ci, p, &other, &inst.vars)
                    .map_err(|(det, actual, fd)| FdClash {
                        det,
                        actual,
                        fd,
                        with: format!(
                            "the instance `{}`",
                            show_pred(&Pred::new(&p.class, inst.head.clone()))
                        ),
                        at: Some(inst.span),
                    })?;
        }
        for (g, e) in self.givens.clone() {
            // As in `given_dict`: a packed dictionary only for the
            // constraints that arose after its pattern.
            if let tast::Expr::Local(n, _) = &e
                && let Some(&at) = self.packed_given_at.get(n)
                && self.solving_age.is_some_and(|a| a <= at)
            {
                continue;
            }
            let g = Pred::new(&g.class, self.solve_norm(&g.ty));
            for (q, _) in self.super_closure(&g) {
                if q.class == p.class {
                    let other = ci.head_args(&self.solve_norm(&q.ty));
                    changed |=
                        self.improve_by(&ci, p, &other, &[])
                            .map_err(|(det, actual, fd)| FdClash {
                                det,
                                actual,
                                fd,
                                with: format!("the constraint `{}` of the context", show_pred(&q)),
                                at: None,
                            })?;
                }
            }
        }
        for w in others {
            if w.pred.class == p.class {
                let q = Pred::new(&w.pred.class, self.solve_norm(&w.pred.ty));
                let other = ci.head_args(&q.ty);
                changed |= self
                    .improve_by(&ci, p, &other, &[])
                    .map_err(|(det, actual, fd)| FdClash {
                        det,
                        actual,
                        fd,
                        with: format!("the constraint `{}`", show_pred(&q)),
                        at: None,
                    })?;
            }
        }
        Ok(changed)
    }

    /// Improvement of `p` by a constraint with the arguments `other` (an
    /// instance head with the variables `vars`, or a given or wanted
    /// constraint) for each functional dependency whose determining
    /// arguments match: the determined arguments are unified, the
    /// instance's variables that the match leaves open as new metas.
    /// `Err` is a mismatch: the determined type, `p`'s, and the
    /// functional dependency.
    fn improve_by(
        &mut self,
        ci: &ClassInfo,
        p: &Pred,
        other: &[Ty],
        vars: &[String],
    ) -> Result<bool, (Ty, Ty, String)> {
        let mut changed = false;
        for (from, to) in &ci.fundeps {
            let args = ci.head_args(&self.solve_norm(&p.ty));
            if args.len() != ci.vars.len() || other.len() != ci.vars.len() {
                return Ok(changed);
            }
            let mut sub = Vec::new();
            if !from
                .iter()
                .all(|&k| match_ty(&other[k], &args[k], vars, &mut sub))
            {
                continue;
            }
            // Already as determined (up to the variables left open, which
            // would only make new metas: improvement ends).
            let mut same = sub.clone();
            if to
                .iter()
                .all(|&k| match_ty(&other[k], &args[k], vars, &mut same))
            {
                continue;
            }
            for v in vars {
                if !sub.iter().any(|(n, _)| n == v) {
                    let m = self.fresh();
                    sub.push((v.clone(), m));
                }
            }
            for &k in to {
                let det = other[k].subst(&sub);
                if self.unify_raw(&det, &args[k]).is_err() {
                    let fd = format!("{} -> {}", fd_names(ci, from), fd_names(ci, to));
                    return Err((self.zonk(&det), self.zonk(&args[k]), fd));
                }
            }
            changed = true;
        }
        Ok(changed)
    }

    /// Adds to `known` the metas that the functional dependencies of
    /// `preds` determine from those in `known` (and from fixed types).
    pub(crate) fn close_by_fundeps(&self, preds: &[Pred], known: &mut Vec<u32>) {
        loop {
            let mut grew = false;
            for p in preds {
                let Some(ci) = self.classes.get(&p.class) else {
                    continue;
                };
                let args = ci.head_args(&self.zonk(&p.ty));
                if args.len() != ci.vars.len() {
                    continue;
                }
                for (from, to) in &ci.fundeps {
                    let mut fm = Vec::new();
                    for &k in from {
                        self.metas_of(&args[k], &mut fm);
                    }
                    if !fm.iter().all(|m| known.contains(m)) {
                        continue;
                    }
                    for &k in to {
                        let mut tm = Vec::new();
                        self.metas_of(&args[k], &mut tm);
                        for m in tm {
                            if !known.contains(&m) {
                                known.push(m);
                                grew = true;
                            }
                        }
                    }
                }
            }
            if !grew {
                break;
            }
        }
    }

    /// E0626 for a new instance of a class with functional dependencies:
    /// it must agree with the earlier instances (two heads whose
    /// determining arguments unify have equal determined arguments under
    /// the unifier), and its determined arguments' variables must follow
    /// from the determining ones' through the functional dependencies of
    /// its context (the liberal coverage condition).
    fn check_fundeps(&mut self, class: &str, head: &Ty, ctx: &[Pred], span: Span) {
        let ci = self.classes[class].clone();
        if ci.fundeps.is_empty() {
            return;
        }
        let args = ci.head_args(head);
        if args.len() != ci.vars.len() {
            return;
        }
        let names = |ks: &[usize]| fd_names(&ci, ks);
        let mut errors = Vec::new();
        for other in self.instances.iter().filter(|i| i.class == class) {
            let oargs = ci.head_args(&other.head);
            if oargs.len() != args.len() {
                continue;
            }
            let mut unknowns: Vec<String> = Vec::new();
            head.vars(&mut unknowns);
            other.head.vars(&mut unknowns);
            for (from, to) in &ci.fundeps {
                let mut sub = Vec::new();
                if !from
                    .iter()
                    .all(|&k| unify_heads(&args[k], &oargs[k], &unknowns, &mut sub))
                {
                    continue;
                }
                if to
                    .iter()
                    .all(|&k| resolve_head(&args[k], &sub) == resolve_head(&oargs[k], &sub))
                {
                    continue;
                }
                errors.push(
                    err(
                        "E0626",
                        span,
                        format!(
                            "the instance `{} {}` is not consistent with another instance for the functional dependency `{} -> {}`",
                            short(class),
                            show_args(&args),
                            names(from),
                            names(to)
                        ),
                    )
                    .with_secondary(other.span, "the other instance is here")
                    .with_note(format!(
                        "the instances agree on `{}` but not on `{}`",
                        names(from),
                        names(to)
                    )),
                );
            }
        }
        for (from, to) in &ci.fundeps {
            let mut from_vars = Vec::new();
            for &k in from {
                args[k].vars(&mut from_vars);
            }
            let known = self.determined_vars(from_vars, ctx);
            let mut need = Vec::new();
            for &k in to {
                args[k].vars(&mut need);
            }
            let missing: Vec<String> = need
                .iter()
                .filter(|v| !known.contains(v))
                .map(|v| format!("`{}`", achc_rename::display_name(v)))
                .collect();
            if !missing.is_empty() {
                let from_args: Vec<Ty> = from.iter().map(|&k| args[k].clone()).collect();
                errors.push(
                    err(
                        "E0626",
                        span,
                        format!(
                            "the instance `{} {}` does not satisfy the coverage condition of the functional dependency `{} -> {}`",
                            short(class),
                            show_args(&args),
                            names(from),
                            names(to)
                        ),
                    )
                    .with_note(format!(
                        "{} {} not determined by `{}` (nor through the functional dependencies of the instance context)",
                        missing.join(", "),
                        if missing.len() == 1 { "is" } else { "are" },
                        show_args(&from_args)
                    )),
                );
            }
        }
        for e in errors {
            self.error(e);
        }
    }

    /// The variables of an instance's context that its head does not bind
    /// (functional dependencies determine them) as new metas.
    fn open_instance_vars(&mut self, inst: &InstInfo, sub: &mut Vec<(String, Ty)>) {
        for v in &inst.vars {
            if !sub.iter().any(|(n, _)| n == v) {
                let m = self.fresh();
                sub.push((v.clone(), m));
            }
        }
    }

    /// The type variables `known` and those that the functional
    /// dependencies of `ctx` (and its superclasses) determine from them.
    fn determined_vars(&self, mut known: Vec<String>, ctx: &[Pred]) -> Vec<String> {
        let preds: Vec<Pred> = ctx
            .iter()
            .flat_map(|c| self.super_closure(c).into_iter().map(|(p, _)| p))
            .collect();
        loop {
            let mut grew = false;
            for p in &preds {
                let Some(pci) = self.classes.get(&p.class) else {
                    continue;
                };
                let pargs = pci.head_args(&p.ty);
                if pargs.len() != pci.vars.len() {
                    continue;
                }
                for (from, to) in &pci.fundeps {
                    let mut fv = Vec::new();
                    for &k in from {
                        pargs[k].vars(&mut fv);
                    }
                    if !fv.iter().all(|v| known.contains(v)) {
                        continue;
                    }
                    for &k in to {
                        let mut tv = Vec::new();
                        pargs[k].vars(&mut tv);
                        for v in tv {
                            if !known.contains(&v) {
                                known.push(v);
                                grew = true;
                            }
                        }
                    }
                }
            }
            if !grew {
                return known;
            }
        }
    }

    /// E0627 (once in a program): the instances applied to solve a
    /// constraint do not end; `inst` is the last one.
    fn too_deep(&mut self, inst: &InstInfo) {
        if self.depth_quiet || std::mem::replace(&mut self.depth_reported, true) {
            return;
        }
        let root = self
            .depth_root
            .clone()
            .unwrap_or_else(|| Pred::new(&inst.class, inst.head.clone()));
        let span = self.solving_span.unwrap_or(inst.span);
        let mut d = err(
            "E0627",
            span,
            format!(
                "solving `{}` applies instances more than {MAX_INSTANCE_DEPTH} levels deep",
                show_pred(&root)
            ),
        )
        .with_note(
            "an instance whose context is not smaller than its head may be applied without end",
        );
        if span != inst.span {
            d = d.with_secondary(inst.span, "this instance is applied again and again");
        }
        self.error(d);
    }
}

/// A mismatch of a type that a functional dependency determines: the
/// determined type and the constraint's, the dependency (`a -> b`), what
/// determined it (an instance, a given or another constraint) and where
/// the instance is.
pub(crate) struct FdClash {
    det: Ty,
    actual: Ty,
    fd: String,
    with: String,
    at: Option<Span>,
}

/// The span of the first occurrence of type variable `v` in `t`.
fn tyvar_span(t: &ast::Type, v: &str) -> Option<Span> {
    match &t.kind {
        ast::TypeKind::Var(x) if x == v => Some(t.span),
        ast::TypeKind::App(f, a) => tyvar_span(f, v).or_else(|| tyvar_span(a, v)),
        ast::TypeKind::Fun(a, b) => tyvar_span(a, v).or_else(|| tyvar_span(b, v)),
        ast::TypeKind::List(a) | ast::TypeKind::Kinded(a, _) => tyvar_span(a, v),
        ast::TypeKind::Tuple(ts) => ts.iter().find_map(|t| tyvar_span(t, v)),
        _ => None,
    }
}

/// The class variables at `ks`, as written (`a b`).
fn fd_names(ci: &ClassInfo, ks: &[usize]) -> String {
    ks.iter()
        .map(|&k| achc_rename::display_name(&ci.vars[k]).to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The class arguments of an instance head, as written.
fn show_args(args: &[Ty]) -> String {
    args.iter()
        .map(|t| {
            let s = show(t);
            if s.contains(' ') && !s.starts_with('(') && !s.starts_with('[') {
                format!("({s})")
            } else {
                s
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// First-order unification of instance head types; `vars` are the
/// unknowns (the variables of two instances are distinct).
fn unify_heads(a: &Ty, b: &Ty, vars: &[String], sub: &mut Vec<(String, Ty)>) -> bool {
    let a = resolve_head(a, sub);
    let b = resolve_head(b, sub);
    match (&a, &b) {
        (Ty::Var(x), Ty::Var(y)) if x == y => true,
        (Ty::Var(x), t) | (t, Ty::Var(x)) if vars.contains(x) => {
            let mut fv = Vec::new();
            t.vars(&mut fv);
            if fv.contains(x) {
                return false;
            }
            sub.push((x.clone(), t.clone()));
            true
        }
        (Ty::Con(x), Ty::Con(y)) => x == y,
        (Ty::App(f, x), Ty::App(g, y)) => {
            unify_heads(f, g, vars, sub) && unify_heads(x, y, vars, sub)
        }
        (Ty::Fun(a1, b1), Ty::Fun(a2, b2)) => {
            unify_heads(a1, a2, vars, sub) && unify_heads(b1, b2, vars, sub)
        }
        (Ty::App(..), Ty::Fun(c, d)) | (Ty::Fun(c, d), Ty::App(..)) => {
            let arrow = Ty::con(&prim("->"), vec![(**c).clone(), (**d).clone()]);
            let app = if matches!(a, Ty::App(..)) { &a } else { &b };
            unify_heads(app, &arrow, vars, sub)
        }
        _ => false,
    }
}

/// `t` under the substitution of [`unify_heads`] (its images may mention
/// variables it binds later).
fn resolve_head(t: &Ty, sub: &[(String, Ty)]) -> Ty {
    let mut t = t.clone();
    for _ in 0..=sub.len() {
        let n = t.subst(sub);
        if n == t {
            break;
        }
        t = n;
    }
    t
}

/// A natural's value as an expression of type `Natural` (FEAT-0144).
fn nat_value(n: &crate::typelits::Nat) -> tast::Expr {
    let (f, lit) = match n.to_i64() {
        Some(v) => ("GHC.TypeNats.natFromInt", tast::Lit::Int(v)),
        None => (
            "GHC.TypeNats.natFromDigits",
            tast::Lit::Str(n.to_decimal().into()),
        ),
    };
    tast::Expr::App(
        Box::new(tast::Expr::Global(f.into(), vec![])),
        Box::new(tast::Expr::Lit(lit)),
    )
}
