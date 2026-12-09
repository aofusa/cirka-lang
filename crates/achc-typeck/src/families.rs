//! Type families and data families (TypeFamilies, FEAT-0141,
//! 14-achc-advanced.md §2.7): their declarations and equations, the
//! reduction of their applications, and the equalities on applications
//! that do not reduce yet, which unification defers.
//!
//! A data instance is lowered to an ordinary data type, its representation
//! type (GHC's `R:DInt`); the family application reduces to it. Nothing
//! here runs for programs without families (`Fams::on`).

use crate::infer::{Tc, err};
use crate::types::*;
use achc_syntax::ast::{self, Decl, TypeKind};
use cirka_diagnostics::Span;
use std::collections::{HashMap, HashSet};

/// The reductions of one type before E0629 (GHC's `-freduction-depth`).
pub(crate) const MAX_REDUCTIONS: u32 = 200;

/// A type or data family.
#[derive(Clone, Debug)]
pub(crate) struct Family {
    pub data: bool,
    pub arity: usize,
    /// The kinds of the parameters (written, or `Type`).
    pub param_kinds: Vec<Kind>,
    /// The class of an associated family, and for each parameter the index
    /// of the class parameter it is.
    pub class: Option<String>,
    pub class_pos: Vec<Option<usize>>,
    /// The equations of a closed type family, in order; `None` when open.
    pub closed: Option<Vec<Eqn>>,
    /// `compat[j][i]`: the closed equations `j` and `i` are compatible.
    pub compat: Vec<Vec<bool>>,
    /// The instances of an open family (type or data).
    pub insts: Vec<Eqn>,
    /// The default of an associated type family.
    pub default: Option<Eqn>,
    /// A family of `GHC.TypeNats` / `GHC.TypeLits`, reduced by the type
    /// checker (FEAT-0144).
    pub builtin: Option<crate::typelits::Builtin>,
}

/// An equation `F lhs = rhs` (a data instance's right-hand side is its
/// representation type applied to the instance's variables).
#[derive(Clone, Debug)]
pub(crate) struct Eqn {
    /// The type variables of the equation (unique names).
    pub vars: Vec<String>,
    pub lhs: Vec<Ty>,
    pub rhs: Ty,
    pub span: Span,
}

/// An equality with an application that does not reduce yet: retried as
/// metas get solved (14-achc-advanced.md §2.7).
#[derive(Clone, Debug)]
pub(crate) struct FamEq {
    pub a: Ty,
    pub b: Ty,
    pub span: Span,
}

/// A data instance lowered to the declaration of its representation type,
/// waiting for its equation.
#[derive(Clone, Debug)]
pub(crate) struct DataInstRec {
    pub family: ast::QName,
    pub args: Vec<ast::Type>,
    /// The representation type (qualified) and its parameters (the
    /// instance's type variables as written).
    pub rep: String,
    pub params: Vec<String>,
    /// The instance whose body declares it (an associated data instance):
    /// its class and head.
    pub assoc: Option<(ast::QName, Vec<ast::Type>, Span)>,
    pub span: Span,
}

/// The families of the program and the state of their equalities.
#[derive(Default)]
pub(crate) struct Fams {
    pub map: HashMap<String, Family>,
    /// Whether the program has a family: only then does unification
    /// reduce applications and defer equalities.
    pub on: bool,
    /// Representation types of data instances: the family, and the
    /// instance's arguments over the parameters (`vars`, in the order of
    /// the representation type's parameters), for messages.
    pub reps: HashMap<String, (String, Vec<Ty>, Vec<String>)>,
    /// Data instances waiting for their equations.
    pub data_insts: Vec<DataInstRec>,
    /// Associated instances written in an instance body: (family, span of
    /// the instance).
    pub assoc_written: HashSet<(String, Span)>,
    /// The deferred equalities.
    pub eqs: Vec<FamEq>,
    /// Where the unification in progress was asked for.
    pub span: Option<Span>,
    /// Unifications that only propagate a type (after an error, for a
    /// GADT scope) do not defer: a stuck application is a mismatch there.
    pub no_defer: bool,
    /// The number of metas bound so far (progress of the retries).
    pub binds: u64,
    /// E0629 has been reported (once per program).
    pub overflow_reported: bool,
    /// The number of data instances lowered so far (names of their
    /// representation types).
    pub nreps: usize,
}

/// One-way matching of an equation's left-hand side `pat` (variables
/// `vars`) against `t`. A saturated family application in `t` matches
/// only a variable (it may reduce to anything).
fn match_one(
    fams: &HashMap<String, Family>,
    pat: &Ty,
    t: &Ty,
    vars: &[String],
    sub: &mut Vec<(String, Ty)>,
) -> bool {
    match (pat, t) {
        (Ty::Var(v), _) if vars.contains(v) => match sub.iter().find(|(n, _)| n == v) {
            Some((_, b)) => b == t,
            None => {
                sub.push((v.clone(), t.clone()));
                true
            }
        },
        _ if is_fam_app(fams, t) => false,
        (Ty::Var(a), Ty::Var(b)) => a == b,
        (Ty::Con(a), Ty::Con(b)) => a == b,
        (Ty::App(f, a), Ty::App(g, b)) => {
            match_one(fams, f, g, vars, sub) && match_one(fams, a, b, vars, sub)
        }
        (Ty::Fun(a, b), Ty::Fun(c, d)) => {
            match_one(fams, a, c, vars, sub) && match_one(fams, b, d, vars, sub)
        }
        (Ty::App(f, a), Ty::Fun(c, d)) => {
            let arrow = Ty::App(Box::new(Ty::Con(prim("->"))), c.clone());
            match_one(fams, f, &arrow, vars, sub) && match_one(fams, a, d, vars, sub)
        }
        _ => false,
    }
}

/// Whether `t` is a saturated application of a family.
fn is_fam_app(fams: &HashMap<String, Family>, t: &Ty) -> bool {
    let (h, args) = t.spine();
    matches!(h, Ty::Con(c) if fams.get(c).is_some_and(|f| f.arity == args.len()))
}

/// Unification for apartness and compatibility: every variable and meta
/// is flexible, a family application unifies with anything (it may reduce
/// to anything), and there is no occurs check (GHC's infinitary
/// unification: `a` and `[a]` are not apart). `false` when the types are
/// apart.
fn flex_unify(
    fams: &HashMap<String, Family>,
    a: &Ty,
    b: &Ty,
    sub: &mut HashMap<String, Ty>,
    depth: u32,
) -> bool {
    if depth > 64 {
        return true;
    }
    let a = flex_walk(a, sub);
    let b = flex_walk(b, sub);
    if is_fam_app(fams, &a) || is_fam_app(fams, &b) {
        return true;
    }
    match (&a, &b) {
        (Ty::Var(x), Ty::Var(y)) if x == y => true,
        (Ty::Meta(x), Ty::Meta(y)) if x == y => true,
        (Ty::Var(_) | Ty::Meta(_), t) | (t, Ty::Var(_) | Ty::Meta(_)) => {
            let v = if matches!(a, Ty::Var(_) | Ty::Meta(_)) {
                &a
            } else {
                &b
            };
            sub.insert(flex_key(v), t.clone());
            true
        }
        (Ty::Con(x), Ty::Con(y)) => x == y,
        (Ty::App(f, x), Ty::App(g, y)) => {
            flex_unify(fams, f, g, sub, depth + 1) && flex_unify(fams, x, y, sub, depth + 1)
        }
        (Ty::Fun(a1, b1), Ty::Fun(a2, b2)) => {
            flex_unify(fams, a1, a2, sub, depth + 1) && flex_unify(fams, b1, b2, sub, depth + 1)
        }
        (Ty::App(f, x), Ty::Fun(a2, b2)) | (Ty::Fun(a2, b2), Ty::App(f, x)) => {
            let arrow = Ty::App(Box::new(Ty::Con(prim("->"))), a2.clone());
            flex_unify(fams, f, &arrow, sub, depth + 1) && flex_unify(fams, x, b2, sub, depth + 1)
        }
        // Polymorphic types are not matched by equations.
        _ => false,
    }
}

fn flex_key(t: &Ty) -> String {
    match t {
        Ty::Var(v) => format!("v:{v}"),
        Ty::Meta(m) => format!("m:{m}"),
        _ => String::new(),
    }
}

/// `t` with the bindings of its flexible head followed (a bounded number
/// of times: there is no occurs check).
fn flex_walk(t: &Ty, sub: &HashMap<String, Ty>) -> Ty {
    let mut t = t.clone();
    for _ in 0..64 {
        match &t {
            Ty::Var(_) | Ty::Meta(_) => match sub.get(&flex_key(&t)) {
                Some(u) if *u != t => t = u.clone(),
                _ => break,
            },
            _ => break,
        }
    }
    t
}

/// `t` with every binding of `sub` applied (bounded).
fn flex_apply(t: &Ty, sub: &HashMap<String, Ty>, depth: u32) -> Ty {
    if depth > 64 {
        return t.clone();
    }
    let t = flex_walk(t, sub);
    match &t {
        Ty::App(f, a) => Ty::App(
            Box::new(flex_apply(f, sub, depth + 1)),
            Box::new(flex_apply(a, sub, depth + 1)),
        ),
        Ty::Fun(a, b) => Ty::Fun(
            Box::new(flex_apply(a, sub, depth + 1)),
            Box::new(flex_apply(b, sub, depth + 1)),
        ),
        _ => t,
    }
}

/// The type variables of an AST type in the order `Tc::ast_ty` binds them
/// (arguments before a variable head).
fn ast_vars(t: &ast::Type, out: &mut Vec<String>) {
    match &t.kind {
        TypeKind::Var(v) => {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
        TypeKind::Con(_) | TypeKind::App(..) => {
            let (h, args) = achc_syntax::parser::flatten_tyapp(t);
            for a in &args {
                ast_vars(a, out);
            }
            if !matches!(h.kind, TypeKind::Con(_)) {
                ast_vars(h, out);
            }
        }
        TypeKind::Fun(a, b) | TypeKind::MulFun(_, a, b) => {
            ast_vars(a, out);
            ast_vars(b, out);
        }
        TypeKind::List(a) | TypeKind::Kinded(a, _) => ast_vars(a, out),
        TypeKind::Tuple(ts) | TypeKind::PromotedList(ts) | TypeKind::PromotedTuple(ts) => {
            ts.iter().for_each(|a| ast_vars(a, out))
        }
        TypeKind::Qual(_, b) | TypeKind::Forall(_, b) => ast_vars(b, out),
        TypeKind::Promoted(_) | TypeKind::Lit(_) | TypeKind::OpSeq(_) => {}
    }
}

impl Tc {
    // ---- declarations ----

    /// Replaces every data instance (at the top level or in an instance
    /// body) by the declaration of its representation type, recorded for
    /// its equation. Runs before the data types are declared, so that the
    /// representation types take the ordinary paths (constructors,
    /// `deriving`, Drop, Core).
    pub(crate) fn lower_data_instances(&mut self, modules: &mut [(String, Vec<Decl>)]) {
        for (m, decls) in modules.iter_mut() {
            if !decls.iter().any(|d| match d {
                Decl::DataInst(_) => true,
                Decl::Instance(i) => i.decls.iter().any(|x| matches!(x, Decl::DataInst(_))),
                _ => false,
            }) {
                continue;
            }
            let mut out = Vec::with_capacity(decls.len());
            for d in std::mem::take(decls) {
                match d {
                    Decl::DataInst(di) => {
                        if let Some(dd) = self.lower_data_inst(m, &di, None) {
                            out.push(Decl::Data(dd));
                        }
                    }
                    Decl::Instance(mut i) => {
                        let mut reps = Vec::new();
                        let mut kept = Vec::new();
                        for x in std::mem::take(&mut i.decls) {
                            match x {
                                Decl::DataInst(di) => {
                                    let assoc = (i.class.clone(), i.types.clone(), i.span);
                                    if let Some(dd) = self.lower_data_inst(m, &di, Some(assoc)) {
                                        reps.push(Decl::Data(dd));
                                    }
                                }
                                x => kept.push(x),
                            }
                        }
                        i.decls = kept;
                        out.push(Decl::Instance(i));
                        out.extend(reps);
                    }
                    d => out.push(d),
                }
            }
            *decls = out;
        }
    }

    fn lower_data_inst(
        &mut self,
        m: &str,
        di: &ast::DataInstDecl,
        assoc: Option<(ast::QName, Vec<ast::Type>, Span)>,
    ) -> Option<ast::DataDecl> {
        if di.data.gadt_syntax {
            self.error(
                err(
                    "E0628",
                    di.data.span,
                    "a data instance in GADT syntax is not supported yet",
                )
                .with_note("declare the constructors of the instance with `=`"),
            );
            return None;
        }
        self.fams.nreps += 1;
        let short_name = format!("R:{}{}", di.family.name, self.fams.nreps);
        let mut params = Vec::new();
        for a in &di.args {
            ast_vars(a, &mut params);
        }
        self.fams.data_insts.push(DataInstRec {
            family: di.family.clone(),
            args: di.args.clone(),
            rep: format!("{m}.{short_name}"),
            params: params.clone(),
            assoc,
            span: di.data.span,
        });
        Some(ast::DataDecl {
            newtype: di.data.newtype,
            context: di.data.context.clone(),
            name: ast::Ident {
                name: short_name,
                span: di.family.span,
            },
            param_kinds: vec![None; params.len()],
            params: params
                .into_iter()
                .map(|p| ast::Ident {
                    name: p,
                    span: di.family.span,
                })
                .collect(),
            cons: di.data.cons.clone(),
            deriving: di.data.deriving.clone(),
            span: di.data.span,
            kind_sig: None,
            gadt_syntax: false,
        })
    }

    /// Declares the families of all modules (top-level and associated),
    /// before any type mentions them.
    pub(crate) fn declare_families(&mut self, modules: &[(String, Vec<Decl>)]) {
        for (m, decls) in modules {
            for d in decls {
                match d {
                    Decl::Family(f) => self.declare_family(m, f, None),
                    Decl::Class(c) => {
                        for x in &c.decls {
                            if let Decl::Family(f) = x {
                                self.declare_family(m, f, Some(c));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        self.fams.on = !self.fams.map.is_empty();
    }

    fn declare_family(&mut self, m: &str, f: &ast::FamilyDecl, class: Option<&ast::ClassDecl>) {
        let name = format!("{m}.{}", f.name.name);
        let class_pos: Vec<Option<usize>> = f
            .params
            .iter()
            .map(|p| class.and_then(|c| c.params.iter().position(|q| q.name == p.name)))
            .collect();
        if let Some(c) = class {
            if f.closed.is_some() {
                self.error(err(
                    "E0628",
                    f.span,
                    format!(
                        "the associated type family `{}` cannot be closed",
                        f.name.name
                    ),
                ));
            }
            if class_pos.iter().all(Option::is_none) {
                self.error(
                    err(
                        "E0628",
                        f.span,
                        format!(
                            "the associated family `{}` does not mention a parameter of its class `{}`",
                            f.name.name, c.name.name
                        ),
                    )
                    .with_note("an associated family takes the class's parameters among its own"),
                );
            }
        }
        let param_kinds = f
            .param_kinds
            .iter()
            .map(|k| k.as_ref().map_or(Kind::Star, Kind::from_sig))
            .collect();
        let builtin = crate::typelits::builtin_family(&name);
        self.fams.map.insert(
            name,
            Family {
                builtin,
                data: f.data,
                arity: f.params.len(),
                param_kinds,
                class: class.map(|c| format!("{m}.{}", c.name.name)),
                class_pos,
                closed: f.closed.as_ref().map(|_| Vec::new()),
                compat: Vec::new(),
                insts: Vec::new(),
                default: None,
            },
        );
    }

    /// The equations of the families (after the types are declared):
    /// closed equations, type and data instances, associated instances and
    /// the defaults of the instances that do not write one.
    pub(crate) fn declare_family_eqns(&mut self, modules: &[(String, Vec<Decl>)]) {
        if !self.fams.on {
            return;
        }
        for (m, decls) in modules {
            for d in decls {
                match d {
                    Decl::Family(f) => {
                        if let Some(eqs) = &f.closed {
                            self.closed_eqns(&format!("{m}.{}", f.name.name), eqs);
                        }
                    }
                    Decl::TyInst(e) => self.type_instance(e, None),
                    Decl::Class(c) => {
                        let class = format!("{m}.{}", c.name.name);
                        for x in &c.decls {
                            if let Decl::TyInst(e) = x {
                                self.assoc_default(&class, e);
                            }
                        }
                    }
                    Decl::Instance(i) => {
                        for x in &i.decls {
                            if let Decl::TyInst(e) = x {
                                self.type_instance(e, Some((&i.class, &i.types, i.span)));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for r in std::mem::take(&mut self.fams.data_insts) {
            self.data_instance(&r);
        }
        for (_, decls) in modules {
            for d in decls {
                if let Decl::Instance(i) = d {
                    self.instance_defaults(i);
                }
            }
        }
    }

    /// The family of an equation, checked: `None` (reported) when it is
    /// not a family of the expected sort or the arity is wrong.
    fn eqn_family(&mut self, q: &ast::QName, n: usize, data: bool, span: Span) -> Option<String> {
        let name = q.text();
        let Some(f) = self.fams.map.get(&name) else {
            self.error(err(
                "E0628",
                q.span,
                format!(
                    "`{}` is not a {} family",
                    q.name,
                    if data { "data" } else { "type" }
                ),
            ));
            return None;
        };
        if f.data != data {
            let msg = if data {
                format!(
                    "`{}` is a type family: its instances are `type instance`",
                    q.name
                )
            } else {
                format!(
                    "`{}` is a data family: its instances are `data instance`",
                    q.name
                )
            };
            self.error(err("E0628", q.span, msg));
            return None;
        }
        if f.arity != n {
            self.error(err(
                "E0628",
                span,
                format!(
                    "the family `{}` takes {} argument{}, but the instance has {n}",
                    q.name,
                    f.arity,
                    if f.arity == 1 { "" } else { "s" }
                ),
            ));
            return None;
        }
        Some(name)
    }

    /// The left-hand side of an equation (binding its variables in
    /// `tvs`); a family application there is E0628.
    fn eqn_lhs(&mut self, args: &[ast::Type], tvs: &mut Vec<(String, Ty)>) -> Option<Vec<Ty>> {
        let lhs: Vec<Ty> = args.iter().map(|a| self.ast_ty(a, tvs, true)).collect();
        for (t, a) in lhs.iter().zip(args) {
            if let Some(app) = self.find_fam_app(t) {
                self.error(err(
                    "E0628",
                    a.span,
                    format!(
                        "the type family application `{}` cannot be an argument of an equation's left-hand side",
                        show(&app)
                    ),
                ));
                return None;
            }
        }
        Some(lhs)
    }

    fn closed_eqns(&mut self, fam: &str, eqs: &[ast::TyFamEqn]) {
        let mut out = Vec::new();
        for e in eqs {
            if e.family.text() != fam {
                self.error(err(
                    "E0628",
                    e.family.span,
                    format!(
                        "an equation of the closed type family `{}` is for `{}`",
                        short(fam),
                        e.family.name
                    ),
                ));
                continue;
            }
            let Some(_) = self.eqn_family(&e.family, e.args.len(), false, e.span) else {
                continue;
            };
            if let Some(eq) = self.tyfam_eqn(e) {
                out.push(eq);
            }
        }
        let n = out.len();
        let mut compat = vec![vec![true; n]; n];
        for j in 0..n {
            for i in j + 1..n {
                let c = self.eqns_compatible(&out[j], &out[i]);
                compat[j][i] = c;
                compat[i][j] = c;
            }
        }
        if let Some(f) = self.fams.map.get_mut(fam) {
            f.closed = Some(out);
            f.compat = compat;
        }
    }

    /// An equation `F args = rhs` over fresh variables.
    fn tyfam_eqn(&mut self, e: &ast::TyFamEqn) -> Option<Eqn> {
        let mut tvs = Vec::new();
        let lhs = self.eqn_lhs(&e.args, &mut tvs)?;
        // The variables of the right-hand side are those of the left
        // (E0201 otherwise).
        let mut rtvs = tvs.clone();
        let rhs = self.ast_ty(&e.rhs, &mut rtvs, false);
        Some(Eqn {
            vars: tvs.into_iter().filter_map(|(_, t)| var_name(&t)).collect(),
            lhs,
            rhs,
            span: e.span,
        })
    }

    /// A `type instance` (or, with `inst`, an associated type instance of
    /// that instance: its class, head and span).
    fn type_instance(
        &mut self,
        e: &ast::TyFamEqn,
        inst: Option<(&ast::QName, &[ast::Type], Span)>,
    ) {
        let Some(fam) = self.eqn_family(&e.family, e.args.len(), false, e.span) else {
            return;
        };
        if self.fams.map[&fam].builtin.is_some() {
            self.error(
                err(
                    "E0631",
                    e.span,
                    format!(
                        "the type family `{}` has no instances written by hand",
                        e.family.name
                    ),
                )
                .with_note("the type checker reduces it (14-achc-advanced.md §2.9)"),
            );
            return;
        }
        if self.fams.map[&fam].closed.is_some() {
            self.error(err(
                "E0628",
                e.span,
                format!(
                    "`{}` is a closed type family: it has no instances",
                    e.family.name
                ),
            ));
            return;
        }
        let mut tvs = Vec::new();
        let mut fixed = Vec::new();
        if let Some((class, head, isp)) = inst {
            let Some(f) = self.assoc_head(&fam, class, head, &e.args, e.span, &mut tvs) else {
                return;
            };
            fixed = f;
            self.fams.assoc_written.insert((fam.clone(), isp));
        } else if let Some(c) = self.fams.map[&fam].class.clone() {
            self.error(
                err(
                    "E0628",
                    e.span,
                    format!(
                        "the associated type `{}` has its instances in the instances of class `{}`",
                        e.family.name,
                        short(&c)
                    ),
                )
                .with_help(format!(
                    "write `type {} ... = ...` in an instance of `{}`",
                    e.family.name,
                    short(&c)
                )),
            );
            return;
        }
        let Some(mut lhs) = self.eqn_lhs(&e.args, &mut tvs) else {
            return;
        };
        for (p, t) in fixed {
            lhs[p] = t;
        }
        let mut rtvs = tvs.clone();
        let rhs = self.ast_ty(&e.rhs, &mut rtvs, false);
        let eq = Eqn {
            vars: tvs.into_iter().filter_map(|(_, t)| var_name(&t)).collect(),
            lhs,
            rhs,
            span: e.span,
        };
        self.add_fam_instance(&fam, eq);
    }

    /// Checks an associated instance against its instance (class and
    /// head): the family must be associated with the class (`None`
    /// otherwise), and the arguments at the class's parameters must be the
    /// head's types: those positions and the head's types, which replace
    /// arguments written wrong (reported). The head's variables are bound
    /// in `tvs`.
    fn assoc_head(
        &mut self,
        fam: &str,
        class: &ast::QName,
        head: &[ast::Type],
        args: &[ast::Type],
        span: Span,
        tvs: &mut Vec<(String, Ty)>,
    ) -> Option<Vec<(usize, Ty)>> {
        let f = self.fams.map[fam].clone();
        let cname = class.text();
        if f.class.as_deref() != Some(cname.as_str()) {
            self.error(err(
                "E0628",
                span,
                format!(
                    "`{}` is not an associated family of class `{}`",
                    short(fam),
                    class.name
                ),
            ));
            return None;
        }
        let head: Vec<Ty> = head.iter().map(|t| self.ast_ty(t, tvs, true)).collect();
        let mut probe = tvs.clone();
        let lhs: Vec<Ty> = args
            .iter()
            .map(|a| self.ast_ty(a, &mut probe, true))
            .collect();
        let mut fixed = Vec::new();
        let mut reported = false;
        for (p, ci) in f.class_pos.iter().enumerate() {
            let Some(ci) = ci else { continue };
            let (Some(l), Some(h)) = (lhs.get(p), head.get(*ci)) else {
                continue;
            };
            fixed.push((p, h.clone()));
            if l != h && !reported {
                reported = true;
                self.error(
                    err(
                        "E0628",
                        args[p].span,
                        format!(
                            "the argument `{}` of the associated instance must be the instance's type `{}`",
                            show(l),
                            show(h)
                        ),
                    )
                    .with_note(
                        "the arguments of an associated instance at the class's parameters are \
                         the types of the instance head",
                    ),
                );
            }
        }
        Some(fixed)
    }

    /// The default `type F a = s` of an associated type family in its
    /// class.
    fn assoc_default(&mut self, class: &str, e: &ast::TyFamEqn) {
        let Some(fam) = self.eqn_family(&e.family, e.args.len(), false, e.span) else {
            return;
        };
        if self.fams.map[&fam].class.as_deref() != Some(class) {
            self.error(err(
                "E0628",
                e.span,
                format!(
                    "`{}` is not an associated type of class `{}`",
                    e.family.name,
                    short(class)
                ),
            ));
            return;
        }
        if let Some(eq) = self.tyfam_eqn(e)
            && let Some(f) = self.fams.map.get_mut(&fam)
        {
            f.default = Some(eq);
        }
    }

    /// The defaults of the associated type families that the instance `i`
    /// does not write, instantiated at its head.
    fn instance_defaults(&mut self, i: &ast::InstDecl) {
        let class = i.class.text();
        let fams: Vec<(String, Family)> = self
            .fams
            .map
            .iter()
            .filter(|(_, f)| f.class.as_deref() == Some(class.as_str()) && f.default.is_some())
            .map(|(n, f)| (n.clone(), f.clone()))
            .collect();
        let mut fams = fams;
        fams.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, f) in fams {
            if self.fams.assoc_written.contains(&(name.clone(), i.span)) {
                continue;
            }
            let Some(def) = &f.default else { continue };
            let mut tvs = Vec::new();
            let head: Vec<Ty> = i
                .types
                .iter()
                .map(|t| self.ast_ty(t, &mut tvs, true))
                .collect();
            let mut sub = Vec::new();
            for (p, ci) in f.class_pos.iter().enumerate() {
                if let (Some(ci), Some(Ty::Var(v))) = (ci, def.lhs.get(p))
                    && let Some(h) = head.get(*ci)
                {
                    sub.push((v.clone(), h.clone()));
                }
            }
            let lhs: Vec<Ty> = def.lhs.iter().map(|t| t.subst(&sub)).collect();
            let rhs = def.rhs.subst(&sub);
            let mut vars = Vec::new();
            for t in &lhs {
                t.vars(&mut vars);
            }
            let eq = Eqn {
                vars,
                lhs,
                rhs,
                span: i.span,
            };
            self.add_fam_instance(&name, eq);
        }
    }

    /// A lowered data instance's equation: the family's arguments reduce
    /// to the representation type.
    fn data_instance(&mut self, r: &DataInstRec) {
        let Some(fam) = self.eqn_family(&r.family, r.args.len(), true, r.span) else {
            return;
        };
        let mut tvs = Vec::new();
        let mut fixed = Vec::new();
        if let Some((class, head, _)) = &r.assoc {
            let Some(f) = self.assoc_head(&fam, class, head, &r.args, r.span, &mut tvs) else {
                return;
            };
            fixed = f;
        } else if let Some(c) = self.fams.map[&fam].class.clone() {
            self.error(err(
                "E0628",
                r.span,
                format!(
                    "the associated data family `{}` has its instances in the instances of class `{}`",
                    r.family.name,
                    short(&c)
                ),
            ));
            return;
        }
        let Some(mut lhs) = self.eqn_lhs(&r.args, &mut tvs) else {
            return;
        };
        for (p, t) in fixed {
            lhs[p] = t;
        }
        let vars: Vec<String> = r
            .params
            .iter()
            .filter_map(|p| tvs.iter().rev().find(|(n, _)| n == p))
            .filter_map(|(_, t)| var_name(t))
            .collect();
        let rhs = Ty::con(&r.rep, vars.iter().map(|v| Ty::Var(v.clone())).collect());
        self.fams
            .reps
            .insert(r.rep.clone(), (fam.clone(), lhs.clone(), vars.clone()));
        let eq = Eqn {
            vars,
            lhs,
            rhs,
            span: r.span,
        };
        self.add_fam_instance(&fam, eq);
    }

    /// Adds an instance of an open family after checking it against the
    /// others: instances whose left-hand sides unify must have the same
    /// right-hand side there (type families; data instances never
    /// overlap).
    fn add_fam_instance(&mut self, fam: &str, eq: Eqn) {
        let f = self.fams.map[fam].clone();
        for other in &f.insts {
            let mut sub = HashMap::new();
            let unify = eq
                .lhs
                .iter()
                .zip(&other.lhs)
                .all(|(a, b)| flex_unify(&self.fams.map, a, b, &mut sub, 0));
            if !unify {
                continue;
            }
            let same = !f.data && flex_apply(&eq.rhs, &sub, 0) == flex_apply(&other.rhs, &sub, 0);
            if !same {
                let lhs = |e: &Eqn| {
                    let t = Ty::con(fam, e.lhs.clone());
                    show(&t)
                };
                self.error(
                    err(
                        "E0628",
                        eq.span,
                        format!("conflicting family instances for `{}`", lhs(&eq)),
                    )
                    .with_secondary(other.span, format!("`{}` is declared here", lhs(other)))
                    .with_note(if f.data {
                        "two data instances of a family cannot overlap".to_string()
                    } else {
                        "overlapping type family instances must have the same right-hand side"
                            .to_string()
                    }),
                );
                return;
            }
        }
        if let Some(f) = self.fams.map.get_mut(fam) {
            f.insts.push(eq);
        }
    }

    /// Whether two closed equations are compatible: their left-hand sides
    /// are apart, or they have the same right-hand side under the
    /// unifier.
    fn eqns_compatible(&self, a: &Eqn, b: &Eqn) -> bool {
        let mut sub = HashMap::new();
        let unify = a
            .lhs
            .iter()
            .zip(&b.lhs)
            .all(|(x, y)| flex_unify(&self.fams.map, x, y, &mut sub, 0));
        !unify || flex_apply(&a.rhs, &sub, 0) == flex_apply(&b.rhs, &sub, 0)
    }

    // ---- reduction ----

    /// The family and arguments when `t` is a saturated application of a
    /// family.
    pub(crate) fn fam_app(&self, t: &Ty) -> Option<(String, Vec<Ty>)> {
        if !self.fams.on {
            return None;
        }
        let (h, args) = t.spine();
        let Ty::Con(c) = h else { return None };
        let f = self.fams.map.get(c)?;
        (args.len() == f.arity).then(|| (c.clone(), args.into_iter().cloned().collect()))
    }

    /// Whether `t` is an application of a data family (injective).
    pub(crate) fn is_data_fam(&self, f: &str) -> bool {
        self.fams.map.get(f).is_some_and(|x| x.data)
    }

    /// The first saturated family application in `t`.
    pub(crate) fn find_fam_app(&self, t: &Ty) -> Option<Ty> {
        if !self.fams.on {
            return None;
        }
        if self.fam_app(t).is_some() {
            return Some(t.clone());
        }
        match t {
            Ty::App(f, a) | Ty::Fun(f, a) => self.find_fam_app(f).or_else(|| self.find_fam_app(a)),
            Ty::Forall(_, b) => self.find_fam_app(b),
            _ => None,
        }
    }

    /// The first saturated application of a type (not data) family in
    /// `t`.
    pub(crate) fn find_type_fam_app(&self, t: &Ty) -> Option<Ty> {
        if !self.fams.on {
            return None;
        }
        if let Some((f, _)) = self.fam_app(t)
            && !self.is_data_fam(&f)
        {
            return Some(t.clone());
        }
        match t {
            Ty::App(f, a) | Ty::Fun(f, a) => self
                .find_type_fam_app(f)
                .or_else(|| self.find_type_fam_app(a)),
            Ty::Forall(_, b) => self.find_type_fam_app(b),
            _ => None,
        }
    }

    /// A note for a mismatch on `t`: what its family applications reduce
    /// to, or the first one that does not reduce.
    pub(crate) fn fam_note(&self, t: &Ty) -> Option<String> {
        self.find_fam_app(t)?;
        let n = self.norm_fams_or_keep(t);
        if n != *t && self.find_fam_app(&n).is_none() {
            return Some(format!(
                "`{}` is `{}`",
                show(&self.fam_display(t)),
                show(&self.fam_display(&n))
            ));
        }
        self.stuck_note(&n)
    }

    /// Whether `t` mentions a family application.
    pub(crate) fn mentions_fam(&self, t: &Ty) -> bool {
        self.find_fam_app(t).is_some()
    }

    /// One reduction step of the application of `f` to `args` (normal):
    /// `None` when it does not reduce (yet).
    fn reduce_step(&self, f: &Family, args: &[Ty]) -> Option<Ty> {
        if let Some(b) = f.builtin {
            return crate::typelits::reduce(b, args);
        }
        let fams = &self.fams.map;
        if let Some(eqs) = &f.closed {
            for (i, e) in eqs.iter().enumerate() {
                let mut sub = Vec::new();
                if e.lhs
                    .iter()
                    .zip(args)
                    .all(|(p, a)| match_one(fams, p, a, &e.vars, &mut sub))
                {
                    // Every equation above must be apart from the target
                    // or compatible with this one.
                    let ok = (0..i).all(|j| {
                        f.compat[j][i] || {
                            let mut s = HashMap::new();
                            !eqs[j]
                                .lhs
                                .iter()
                                .zip(args)
                                .all(|(p, a)| flex_unify(fams, p, a, &mut s, 0))
                        }
                    });
                    return ok.then(|| e.rhs.subst(&sub));
                }
            }
            return None;
        }
        f.insts.iter().find_map(|e| {
            let mut sub = Vec::new();
            e.lhs
                .iter()
                .zip(args)
                .all(|(p, a)| match_one(fams, p, a, &e.vars, &mut sub))
                .then(|| e.rhs.subst(&sub))
        })
    }

    /// `t` zonked (and normalized under the GADT refinement) with its
    /// family applications reduced; `Err` with the application whose
    /// reductions exceeded [`MAX_REDUCTIONS`].
    pub(crate) fn norm_fams(&self, t: &Ty) -> Result<Ty, Ty> {
        let t = self.solve_norm_plain(t);
        if !self.fams.on {
            return Ok(t);
        }
        let mut fuel = MAX_REDUCTIONS;
        self.norm_go(&t, &mut fuel)
    }

    /// [`Tc::norm_fams`] where an overflow keeps the type as it is.
    pub(crate) fn norm_fams_or_keep(&self, t: &Ty) -> Ty {
        match self.norm_fams(t) {
            Ok(t) => t,
            Err(_) => self.solve_norm_plain(t),
        }
    }

    fn norm_go(&self, t: &Ty, fuel: &mut u32) -> Result<Ty, Ty> {
        match t {
            Ty::App(..) | Ty::Con(_) => {
                let (h, args) = t.spine();
                if let Ty::Con(c) = h
                    && let Some(f) = self.fams.map.get(c)
                    && args.len() >= f.arity
                {
                    let mut xs = Vec::with_capacity(args.len());
                    for a in &args {
                        xs.push(self.norm_go(a, fuel)?);
                    }
                    let extra = xs.split_off(f.arity);
                    let app = match self.reduce_step(f, &xs) {
                        Some(r) => {
                            if *fuel == 0 {
                                return Err(Ty::con(c, xs));
                            }
                            *fuel -= 1;
                            self.norm_go(&r, fuel)?
                        }
                        None => Ty::con(c, xs),
                    };
                    return Ok(extra
                        .into_iter()
                        .fold(app, |f, a| Ty::App(Box::new(f), Box::new(a))));
                }
                match t {
                    Ty::App(f, a) => Ok(Ty::App(
                        Box::new(self.norm_go(f, fuel)?),
                        Box::new(self.norm_go(a, fuel)?),
                    )),
                    _ => Ok(t.clone()),
                }
            }
            Ty::Fun(a, b) => Ok(Ty::Fun(
                Box::new(self.norm_go(a, fuel)?),
                Box::new(self.norm_go(b, fuel)?),
            )),
            Ty::Forall(vs, b) => Ok(Ty::Forall(vs.clone(), Box::new(self.norm_go(b, fuel)?))),
            Ty::Meta(_) | Ty::Var(_) => Ok(t.clone()),
        }
    }

    /// E0629 for an application whose reductions do not end (once per
    /// program).
    pub(crate) fn report_overflow(&mut self, app: &Ty, span: Span) {
        if self.fams.overflow_reported {
            return;
        }
        self.fams.overflow_reported = true;
        self.error(
            err(
                "E0629",
                span,
                format!(
                    "reducing the type family application `{}` does not end",
                    show(&self.fam_display(app))
                ),
            )
            .with_note(format!(
                "the reductions exceeded {MAX_REDUCTIONS} steps (GHC's `-freduction-depth`)"
            )),
        );
    }

    // ---- unification ----

    /// Unification where a side is a saturated family application
    /// (14-achc-advanced.md §2.7); `None` when neither side is one. The
    /// applications are reduced first; one that does not reduce matches
    /// only itself, another application of the same data family
    /// (injective) and a meta. Other equalities are deferred.
    pub(crate) fn unify_fam(&mut self, a: &Ty, b: &Ty) -> Option<Result<(), crate::infer::UErr>> {
        if self.fam_app(a).is_none() && self.fam_app(b).is_none() {
            return None;
        }
        // Where the unification was asked for: a unification of the
        // program, or the constraint being solved (an instance's equality).
        let span = self.fams.span.or(self.solving_span).unwrap_or(Span::DUMMY);
        let na = match self.norm_fams(a) {
            Ok(t) => t,
            Err(_) => {
                let app = self.find_fam_app(a).unwrap_or_else(|| a.clone());
                self.report_overflow(&app, span);
                return Some(Ok(()));
            }
        };
        let nb = match self.norm_fams(b) {
            Ok(t) => t,
            Err(_) => {
                let app = self.find_fam_app(b).unwrap_or_else(|| b.clone());
                self.report_overflow(&app, span);
                return Some(Ok(()));
            }
        };
        let sa = self.fam_app(&na);
        let sb = self.fam_app(&nb);
        if sa.is_none() && sb.is_none() {
            return Some(self.unify_raw(&na, &nb));
        }
        if na == nb {
            return Some(Ok(()));
        }
        if let (Some((f, xs)), Some((g, ys))) = (&sa, &sb)
            && f == g
            && self.is_data_fam(f)
        {
            for (x, y) in xs.iter().zip(ys) {
                if let Err(e) = self.unify_raw(x, y) {
                    return Some(Err(e));
                }
            }
            return Some(Ok(()));
        }
        // A data family is injective, and its applications reduce only to
        // its representation types: `D xs` is `R:Dn ys` when `xs` are the
        // arguments of that instance at `ys`.
        for (app, other) in [(&sa, &nb), (&sb, &na)] {
            let Some((f, xs)) = app else { continue };
            if !self.is_data_fam(f) {
                continue;
            }
            let (h, ys) = other.spine();
            if let Ty::Con(c) = h
                && let Some((fam, lhs, vars)) = self.fams.reps.get(c).cloned()
                && fam == *f
                && ys.len() == vars.len()
            {
                let sub: Vec<(String, Ty)> =
                    vars.iter().cloned().zip(ys.into_iter().cloned()).collect();
                for (x, l) in xs.iter().zip(&lhs) {
                    if let Err(e) = self.unify_raw(x, &l.subst(&sub)) {
                        return Some(Err(e));
                    }
                }
                return Some(Ok(()));
            }
            if !matches!(other, Ty::Meta(_)) && self.fam_app(other).is_none() {
                return Some(Err(crate::infer::UErr::Mismatch));
            }
        }
        // The built-in families (FEAT-0144): normalization as polynomials
        // and improvement.
        if let Some(r) = self.unify_builtin(&na, &nb) {
            return Some(r);
        }
        let meta = match (&na, &nb) {
            (Ty::Meta(m), t) | (t, Ty::Meta(m)) => Some((*m, t.clone())),
            _ => None,
        };
        if let Some((m, t)) = meta {
            match self.bind_meta(m, &t) {
                Err(crate::infer::UErr::Occurs) => {}
                r => return Some(r),
            }
        }
        if self.fams.no_defer {
            return Some(Err(crate::infer::UErr::Mismatch));
        }
        self.fams.eqs.push(FamEq { a: na, b: nb, span });
        Some(Ok(()))
    }

    /// [`Tc::unify_fam`] for the built-in families (14-achc-advanced.md
    /// §2.9): `None` when nothing is known (the equality waits, or a meta
    /// alone on a side is bound to the other).
    fn unify_builtin(&mut self, a: &Ty, b: &Ty) -> Option<Result<(), crate::infer::UErr>> {
        use crate::typelits::NatEq;
        match crate::typelits::nat_eq(a, b)? {
            NatEq::Holds => Some(Ok(())),
            NatEq::Apart => Some(Err(crate::infer::UErr::Mismatch)),
            NatEq::Implies(eqs) => {
                for (x, y) in eqs {
                    if let Err(e) = self.unify_raw(&x, &y) {
                        return Some(Err(e));
                    }
                }
                // The equality again, with what the parts have become: it
                // holds, it cannot, or it waits.
                let (na, nb) = (self.norm_fams_or_keep(a), self.norm_fams_or_keep(b));
                if na == nb {
                    return Some(Ok(()));
                }
                match crate::typelits::nat_eq(&na, &nb) {
                    Some(NatEq::Holds) => Some(Ok(())),
                    Some(NatEq::Apart) => Some(Err(crate::infer::UErr::Mismatch)),
                    _ => None,
                }
            }
            NatEq::Bind(binds) => {
                let mut bound = false;
                for (m, t) in binds {
                    let r = match self.shallow(&Ty::Meta(m)) {
                        Ty::Meta(x) if x == m => {
                            bound = true;
                            self.bind_meta(m, &t)
                        }
                        sol => self.unify_raw(&sol, &t),
                    };
                    if let Err(e) = r {
                        return Some(Err(e));
                    }
                }
                // Again with the metas bound (each round binds one).
                if bound {
                    Some(self.unify_raw(a, b))
                } else {
                    None
                }
            }
            NatEq::Stuck => None,
        }
    }

    /// Retries the deferred equalities until a round makes no progress
    /// (no meta bound, none solved).
    pub(crate) fn retry_fam_eqs(&mut self) {
        loop {
            if self.fams.eqs.is_empty() {
                return;
            }
            let binds = self.fams.binds;
            let eqs = std::mem::take(&mut self.fams.eqs);
            let n = eqs.len();
            for e in eqs {
                let saved = self.fams.span.replace(e.span);
                if self.unify_raw(&e.a, &e.b).is_err() {
                    self.fam_eq_error(&e);
                }
                self.fams.span = saved;
            }
            if self.fams.binds == binds && self.fams.eqs.len() >= n {
                return;
            }
        }
    }

    /// Reports the deferred equalities that mention one of the rigid
    /// variables `vars` (nothing refines them any more), or all of them.
    pub(crate) fn report_fam_eqs(&mut self, vars: Option<&[String]>) {
        if self.fams.eqs.is_empty() {
            return;
        }
        self.retry_fam_eqs();
        let eqs = std::mem::take(&mut self.fams.eqs);
        for e in eqs {
            let keep = match vars {
                Some(vs) => {
                    let mut x = Vec::new();
                    self.zonk(&e.a).vars(&mut x);
                    self.zonk(&e.b).vars(&mut x);
                    !x.iter().any(|v| vs.contains(v))
                }
                None => false,
            };
            if keep {
                self.fams.eqs.push(e);
            } else {
                self.fam_eq_error(&e);
            }
        }
    }

    /// The metas of the deferred equalities: not generalized.
    pub(crate) fn fam_eq_metas(&self) -> Vec<u32> {
        let mut ms = Vec::new();
        for e in &self.fams.eqs {
            self.metas_of(&e.a, &mut ms);
            self.metas_of(&e.b, &mut ms);
        }
        ms
    }

    fn fam_eq_error(&mut self, e: &FamEq) {
        let a = self.norm_fams_or_keep(&e.a);
        let b = self.norm_fams_or_keep(&e.b);
        let mut d = err(
            "E0601",
            e.span,
            format!(
                "couldn't match type `{}` with `{}`",
                show(&self.fam_display(&a)),
                show(&self.fam_display(&b))
            ),
        );
        if let Some(n) = self.stuck_note(&a).or_else(|| self.stuck_note(&b)) {
            d = d.with_note(n);
        }
        self.error(d);
    }

    /// A note on the first type family application in `t` that does not
    /// reduce.
    pub(crate) fn stuck_note(&self, t: &Ty) -> Option<String> {
        let app = self.find_fam_app(t)?;
        let (f, _) = self.fam_app(&app)?;
        // Arithmetic (FEAT-0144): its normal form, when it is another.
        if self.fams.map.get(&f).is_some_and(|x| x.builtin.is_some()) {
            if !crate::typelits::is_nat_arith(&app) {
                return None;
            }
            let n = crate::typelits::from_poly(&crate::typelits::to_poly(&app));
            return (n != app)
                .then(|| format!("`{}` is `{}` in normal form", show(&app), show(&n)));
        }
        if self.is_data_fam(&f) {
            return Some(format!(
                "no data instance of `{}` matches `{}`",
                short(&f),
                show(&app)
            ));
        }
        Some(format!(
            "the type family application `{}` does not reduce",
            show(&app)
        ))
    }

    // ---- messages ----

    /// `t` for messages: representation types of data instances shown as
    /// the family applications they stand for.
    pub(crate) fn fam_display(&self, t: &Ty) -> Ty {
        if self.fams.reps.is_empty() {
            return t.clone();
        }
        match t {
            Ty::App(..) | Ty::Con(_) => {
                let (h, args) = t.spine();
                if let Ty::Con(c) = h
                    && let Some((fam, lhs, vars)) = self.fams.reps.get(c)
                    && args.len() >= vars.len()
                {
                    let sub: Vec<(String, Ty)> = vars
                        .iter()
                        .cloned()
                        .zip(args.iter().map(|a| self.fam_display(a)))
                        .collect();
                    let app = Ty::con(fam, lhs.iter().map(|x| x.subst(&sub)).collect());
                    return args[vars.len()..].iter().fold(app, |f, a| {
                        Ty::App(Box::new(f), Box::new(self.fam_display(a)))
                    });
                }
                match t {
                    Ty::App(f, a) => {
                        Ty::App(Box::new(self.fam_display(f)), Box::new(self.fam_display(a)))
                    }
                    _ => t.clone(),
                }
            }
            Ty::Fun(a, b) => Ty::fun(self.fam_display(a), self.fam_display(b)),
            Ty::Forall(vs, b) => Ty::Forall(vs.clone(), Box::new(self.fam_display(b))),
            _ => t.clone(),
        }
    }

    /// Why the instances of `class` cannot be derived for a newtype
    /// (GeneralizedNewtypeDeriving): it has an associated family, or a
    /// method passes the class variable to a family.
    pub(crate) fn gnd_family_block(
        &self,
        class: &str,
        ci: &crate::infer::ClassInfo,
    ) -> Option<String> {
        let mut assoc: Vec<&String> = self
            .fams
            .map
            .iter()
            .filter(|(_, f)| f.class.as_deref() == Some(class))
            .map(|(n, _)| n)
            .collect();
        assoc.sort();
        if let Some(f) = assoc.first() {
            return Some(format!(
                "the class has the associated family `{}`",
                short(f)
            ));
        }
        let v = ci.vars.first()?;
        for (m, s) in &ci.methods {
            if self.passes_to_family(&s.ty, v) {
                return Some(format!(
                    "the method `{}` passes the class variable to a type family",
                    short(m)
                ));
            }
        }
        None
    }

    /// Whether a family application in `t` has an argument that mentions
    /// the type variable `v`.
    fn passes_to_family(&self, t: &Ty, v: &str) -> bool {
        if let Some((_, args)) = self.fam_app(t) {
            return args.iter().any(|a| {
                let mut vs = Vec::new();
                a.vars(&mut vs);
                vs.iter().any(|x| x == v)
            });
        }
        match t {
            Ty::App(a, b) | Ty::Fun(a, b) => {
                self.passes_to_family(a, v) || self.passes_to_family(b, v)
            }
            Ty::Forall(_, b) => self.passes_to_family(b, v),
            _ => false,
        }
    }

    /// Records the families in the output for the desugarer.
    pub(crate) fn export_families(&mut self) {
        self.out.families = self
            .fams
            .map
            .iter()
            .map(|(n, f)| (n.clone(), f.arity))
            .collect();
        self.out.con_kinds = self
            .datas
            .iter()
            .map(|(n, d)| (n.clone(), d.kinds.clone()))
            .collect();
    }

    /// The kind of the `i`-th parameter of family `f`, if it is one.
    pub(crate) fn fam_param_kind(&self, f: &str, i: usize) -> Option<Kind> {
        self.fams.map.get(f)?.param_kinds.get(i).cloned()
    }
}

impl Tc {
    // ---- equality constraints ----

    /// The types of an instance head with their family applications
    /// reduced: a data family application becomes its representation
    /// type; a type family application left is E0628 (GHC: not in an
    /// instance head). `None` when reported.
    pub(crate) fn inst_head_fams(&mut self, tys: Vec<Ty>, srcs: &[ast::Type]) -> Option<Vec<Ty>> {
        let mut out = Vec::with_capacity(tys.len());
        for (i, t) in tys.into_iter().enumerate() {
            if !self.mentions_fam(&t) {
                out.push(t);
                continue;
            }
            // A type family application is not allowed even where it
            // reduces (GHC); a data family application is its instance.
            let n = match self.find_type_fam_app(&t) {
                Some(_) => t.clone(),
                None => self.norm_fams_or_keep(&t),
            };
            if let Some(app) = self.find_type_fam_app(&n).or_else(|| self.find_fam_app(&n)) {
                let span = srcs.get(i).map_or(Span::DUMMY, |s| s.span);
                let (f, _) = self.fam_app(&app)?;
                let d = err(
                    "E0628",
                    span,
                    format!(
                        "the family application `{}` cannot be in an instance head",
                        show(&self.fam_display(&app))
                    ),
                );
                let d = if self.is_data_fam(&f) {
                    d.with_note(format!("no data instance of `{}` matches it", short(&f)))
                } else {
                    d.with_note(
                        "an instance is for a type, and a type family application is not one",
                    )
                };
                self.error(d);
                return None;
            }
            out.push(n);
        }
        Some(out)
    }

    /// The equality `t1 ~ t2` of a context, if `c` is one: its sides
    /// (`bind_new` as for the context's other constraints).
    pub(crate) fn equality(
        &mut self,
        c: &ast::Constraint,
        tvs: &mut Vec<(String, Ty)>,
        bind_new: bool,
    ) -> Option<(Ty, Ty, Span)> {
        if c.class.text() != prim("~") || c.types.len() != 2 {
            return None;
        }
        let l = self.ast_ty(&c.types[0], tvs, bind_new);
        let r = self.ast_ty(&c.types[1], tvs, bind_new);
        Some((l, r, c.types[0].span.to(c.types[1].span)))
    }

    /// Solves the given equalities `eqs` of a context for the variables
    /// `vars` it quantifies: a side that is one of them (and does not
    /// occur in the other) is replaced by the other; applications of the
    /// same constructor are decomposed. Returns the (idempotent)
    /// substitution. An equality with no such side whose sides differ is
    /// reported: E0624 when it involves a family application that does not
    /// reduce (not supported yet), E0601 otherwise.
    pub(crate) fn given_eqs_sub(
        &mut self,
        eqs: &[(Ty, Ty, Span)],
        vars: &[String],
    ) -> Vec<(String, Ty)> {
        let mut sub: Vec<(String, Ty)> = Vec::new();
        let mut work: Vec<(Ty, Ty, Span)> = eqs.iter().rev().cloned().collect();
        let mut steps = 0;
        while let Some((l, r, sp)) = work.pop() {
            steps += 1;
            if steps > 1000 {
                break;
            }
            let l = self.norm_fams_or_keep(&l.subst(&sub));
            let r = self.norm_fams_or_keep(&r.subst(&sub));
            if l == r {
                continue;
            }
            let solvable = |a: &Ty, b: &Ty| match a {
                Ty::Var(v) if vars.contains(v) => {
                    let mut fv = Vec::new();
                    b.vars(&mut fv);
                    (!fv.contains(v)).then(|| v.clone())
                }
                _ => None,
            };
            let solved = solvable(&l, &r)
                .map(|v| (v, r.clone()))
                .or_else(|| solvable(&r, &l).map(|v| (v, l.clone())));
            if let Some((v, t)) = solved {
                let one = [(v.clone(), t.clone())];
                for (_, img) in sub.iter_mut() {
                    *img = img.subst(&one);
                }
                sub.push((v, t));
                continue;
            }
            let stuck = self.fam_app(&l).is_some() || self.fam_app(&r).is_some();
            if !stuck {
                match (&l, &r) {
                    (Ty::Fun(a1, b1), Ty::Fun(a2, b2)) => {
                        work.push(((**b1).clone(), (**b2).clone(), sp));
                        work.push(((**a1).clone(), (**a2).clone(), sp));
                        continue;
                    }
                    (Ty::App(f1, a1), Ty::App(f2, a2))
                        if self.fam_app(f1).is_none() && self.fam_app(f2).is_none() =>
                    {
                        work.push(((**a1).clone(), (**a2).clone(), sp));
                        work.push(((**f1).clone(), (**f2).clone(), sp));
                        continue;
                    }
                    _ => {}
                }
            }
            let (ls, rs) = (show(&self.fam_display(&l)), show(&self.fam_display(&r)));
            if stuck || self.mentions_fam(&l) || self.mentions_fam(&r) {
                self.error(
                    err(
                        "E0624",
                        sp,
                        format!("the given equality `{ls} ~ {rs}` is not supported yet"),
                    )
                    .with_note(
                        "a given equality must have a type variable of the signature (or of the \
                         instance) on one side",
                    )
                    .with_help("write the type of the other side in place of the variable"),
                );
            } else {
                self.error(err(
                    "E0601",
                    sp,
                    format!("couldn't match type `{ls}` with `{rs}` in the given equality"),
                ));
            }
        }
        sub
    }
}

fn var_name(t: &Ty) -> Option<String> {
    match t {
        Ty::Var(v) => Some(v.clone()),
        _ => None,
    }
}
