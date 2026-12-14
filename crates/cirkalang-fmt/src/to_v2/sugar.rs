//! The expressions, patterns and types of a legacy module as the v2
//! parser makes them (ADR-167): the bindings of one `let` are those of the
//! nested `let`s, `let f x = e` is `let f = \x => e`, the consecutive
//! `let`s of a `do` are one, a binder of several names is one binder per
//! name (renamed when the type would capture it), and the variable of the
//! refinement that `requires` puts on an unnamed parameter is named. Names that the v2 syntax reserves, and the
//! uses of `borrow` other than its sugar, are reported (E1012).

use super::Convert;
use super::names::{names_in, rename};
use cirka_diagnostics::Span;
use cirkalang_syntax::ast::*;
use std::collections::HashSet;

impl Convert<'_> {
    pub(super) fn expr(&mut self, e: Expr) -> Expr {
        if cirka_diagnostics::stack::exhausted() {
            self.too_deep(e.span);
            return e;
        }
        let span = e.span;
        let kind = match e.kind {
            ExprKind::Var(q) => {
                self.use_name(&q, span);
                ExprKind::Var(q)
            }
            k @ (ExprKind::Lit(_)
            | ExprKind::Hole(_)
            | ExprKind::Wildcard
            | ExprKind::Type
            | ExprKind::LType
            | ExprKind::Unit) => k,
            ExprKind::App(f, a) => {
                // In the sugar `borrow x as a in r { e }` (which the printer
                // writes), `borrow` is not a use of the function.
                let f = match f.kind {
                    ExprKind::App(h, x) if borrow_head_var(&h).is_some() && sugar_shape(&a) => {
                        let x = self.expr(*x);
                        Expr {
                            kind: ExprKind::App(h, Box::new(x)),
                            span: f.span,
                        }
                    }
                    k => self.expr(Expr {
                        kind: k,
                        span: f.span,
                    }),
                };
                ExprKind::App(Box::new(f), Box::new(self.expr(*a)))
            }
            ExprKind::Lam(bs, body) => {
                let bs = bs.into_iter().map(|b| self.lam_binder(b)).collect();
                ExprKind::Lam(bs, Box::new(self.expr(*body)))
            }
            ExprKind::Let(bs, body) => {
                let mut bs: Vec<LetBind> = bs.into_iter().map(|b| self.let_bind(b)).collect();
                let body = self.expr(*body);
                // `let a in let b in e` is `{ let a; let b; e }`.
                match body.kind {
                    ExprKind::Let(more, inner) => {
                        bs.extend(more);
                        ExprKind::Let(bs, inner)
                    }
                    k => ExprKind::Let(
                        bs,
                        Box::new(Expr {
                            kind: k,
                            span: body.span,
                        }),
                    ),
                }
            }
            ExprKind::Case(s, alts) => ExprKind::Case(Box::new(self.expr(*s)), self.alts(alts)),
            ExprKind::With(s, alts) => ExprKind::With(Box::new(self.expr(*s)), self.alts(alts)),
            ExprKind::If(c, a, b) => ExprKind::If(
                Box::new(self.expr(*c)),
                Box::new(self.expr(*a)),
                Box::new(self.expr(*b)),
            ),
            ExprKind::Do(stmts) => {
                let mut out: Vec<Stmt> = Vec::new();
                for s in stmts {
                    match (out.last_mut(), self.stmt(s)) {
                        (Some(Stmt::Let(bs)), Stmt::Let(more)) => bs.extend(more),
                        (_, s) => out.push(s),
                    }
                }
                ExprKind::Do(out)
            }
            ExprKind::Pi {
                mult,
                implicit,
                names,
                dom,
                cod,
            } => {
                let dom = self.expr(*dom);
                let mut cod = self.expr(*cod);
                for (n, sp) in &names {
                    self.bind_name(n, *sp);
                }
                // `(x, y : A) -> B` is `(x : A) -> (y : A) -> B`.
                if names.len() > 1 {
                    let names = split_group(names, &dom, &mut cod);
                    let mut acc = cod;
                    for (n, sp) in names.into_iter().rev() {
                        acc = Expr {
                            kind: ExprKind::Pi {
                                mult,
                                implicit,
                                names: vec![(n, sp)],
                                dom: Box::new(dom.clone()),
                                cod: Box::new(acc),
                            },
                            span,
                        };
                    }
                    return acc;
                }
                ExprKind::Pi {
                    mult,
                    implicit,
                    names,
                    dom: Box::new(dom),
                    cod: Box::new(cod),
                }
            }
            ExprKind::Ann(a, t) => ExprKind::Ann(Box::new(self.expr(*a)), Box::new(self.expr(*t))),
            ExprKind::Tuple(es) => ExprKind::Tuple(es.into_iter().map(|e| self.expr(e)).collect()),
            ExprKind::List(es) => ExprKind::List(es.into_iter().map(|e| self.expr(e)).collect()),
            ExprKind::OpSeq { neg, operands, ops } => {
                for o in &ops {
                    self.use_name(&o.name, o.span);
                }
                ExprKind::OpSeq {
                    neg,
                    operands: operands.into_iter().map(|e| self.expr(e)).collect(),
                    ops,
                }
            }
            ExprKind::LeftSection(e, o) => {
                self.use_name(&o.name, o.span);
                ExprKind::LeftSection(Box::new(self.expr(*e)), o)
            }
            ExprKind::RightSection(o, e) => {
                self.use_name(&o.name, o.span);
                ExprKind::RightSection(o, Box::new(self.expr(*e)))
            }
            ExprKind::Equal(a, b) => {
                ExprKind::Equal(Box::new(self.expr(*a)), Box::new(self.expr(*b)))
            }
            ExprKind::Subset(x, xs, a, p) => {
                self.bind_name(&x, xs);
                ExprKind::Subset(x, xs, Box::new(self.expr(*a)), Box::new(self.expr(*p)))
            }
            ExprKind::Rewrite(p, e) => {
                ExprKind::Rewrite(Box::new(self.expr(*p)), Box::new(self.expr(*e)))
            }
        };
        Expr { kind, span }
    }

    fn lam_binder(&mut self, b: LamBinder) -> LamBinder {
        if let Some(n) = &b.name {
            self.bind_name(n, b.span);
        }
        LamBinder {
            ty: b.ty.map(|t| self.expr(t)),
            ..b
        }
    }

    /// `let f x _ = e` is `let f = \x, _ => e` (as the resolver reads it).
    pub(super) fn let_bind(&mut self, b: LetBind) -> LetBind {
        self.bind_name(&b.name, b.name_span);
        let ty = b.ty.map(|t| self.expr(t));
        let rhs = self.expr(b.rhs);
        let rhs = if b.args.is_empty() {
            rhs
        } else {
            let binders = b
                .args
                .iter()
                .map(|p| {
                    let name = match &p.kind {
                        PatKind::Var(v) => {
                            self.bind_name(v, p.span);
                            Some(v.clone())
                        }
                        _ => None,
                    };
                    LamBinder {
                        name,
                        span: p.span,
                        mult: None,
                        ty: None,
                    }
                })
                .collect();
            let span = rhs.span;
            Expr {
                kind: ExprKind::Lam(binders, Box::new(rhs)),
                span,
            }
        };
        LetBind {
            mult: b.mult,
            name: b.name,
            name_span: b.name_span,
            ty,
            args: Vec::new(),
            rhs,
        }
    }

    fn alts(&mut self, alts: Vec<Alt>) -> Vec<Alt> {
        alts.into_iter()
            .map(|a| Alt {
                pat: self.pat(a.pat),
                rhs: self.expr(a.rhs),
            })
            .collect()
    }

    fn stmt(&mut self, s: Stmt) -> Stmt {
        match s {
            Stmt::Bind(x, sp, e) => {
                self.bind_name(&x, sp);
                Stmt::Bind(x, sp, self.expr(e))
            }
            Stmt::Let(bs) => Stmt::Let(bs.into_iter().map(|b| self.let_bind(b)).collect()),
            Stmt::Expr(e) => Stmt::Expr(self.expr(e)),
            Stmt::Try(x, e, sp) => {
                if let Some((x, xs)) = &x {
                    self.bind_name(x, *xs);
                }
                Stmt::Try(x, self.expr(e), sp)
            }
            Stmt::BindPat(p, e, alts) => {
                let p = self.pat(p);
                Stmt::BindPat(p, self.expr(e), self.alts(alts))
            }
        }
    }

    pub(super) fn pat(&mut self, p: Pat) -> Pat {
        let span = p.span;
        let kind = match p.kind {
            PatKind::Var(v) => {
                if super::names::is_var(&v) {
                    self.bind_name(&v, span);
                }
                PatKind::Var(v)
            }
            PatKind::Con(c, ps) => {
                self.use_name(&c, span);
                PatKind::Con(c, ps.into_iter().map(|p| self.pat(p)).collect())
            }
            PatKind::Tuple(ps) => PatKind::Tuple(ps.into_iter().map(|p| self.pat(p)).collect()),
            PatKind::List(ps) => PatKind::List(ps.into_iter().map(|p| self.pat(p)).collect()),
            PatKind::OpSeq(ps, ops) => {
                for o in &ops {
                    self.use_name(&o.name, o.span);
                }
                PatKind::OpSeq(ps.into_iter().map(|p| self.pat(p)).collect(), ops)
            }
            k @ (PatKind::Wild | PatKind::Lit(..) | PatKind::Unit) => k,
        };
        Pat { kind, span }
    }
}

fn borrow_head_var(h: &Expr) -> Option<&'static str> {
    match &h.kind {
        ExprKind::Var(q) if q.module.is_empty() && q.name == "borrow" => Some("borrow"),
        ExprKind::Var(q) if q.module.is_empty() && q.name == "borrowIO" => Some("borrowIO"),
        _ => None,
    }
}

/// The function of the sugar of `borrow`: `\r, a => e` with two binders
/// without types or multiplicities, the second one named.
fn sugar_shape(lam: &Expr) -> bool {
    let ExprKind::Lam(bs, _) = &lam.kind else {
        return false;
    };
    matches!(bs.as_slice(), [r, a]
        if r.mult.is_none() && r.ty.is_none() && a.mult.is_none() && a.ty.is_none() && a.name.is_some())
}

/// Names the variables `requires$` of the refinements in `t` (those that
/// the legacy `requires` puts on an unnamed parameter): a name that `t`
/// does not use.
pub(super) fn name_requires_vars(t: &mut Expr) {
    let mut used = HashSet::new();
    names_in(t, &mut used);
    rename_requires(t, &used);
}

fn rename_requires(t: &mut Expr, used: &HashSet<String>) {
    match &mut t.kind {
        ExprKind::Subset(x, _, a, p) => {
            if x == REQUIRES_VAR {
                *x = fresh("v", used);
            }
            rename_requires(a, used);
            rename_requires(p, used);
        }
        ExprKind::Pi { dom, cod, .. } => {
            rename_requires(dom, used);
            rename_requires(cod, used);
        }
        ExprKind::App(a, b) => {
            rename_requires(a, used);
            rename_requires(b, used);
        }
        ExprKind::Tuple(es) => es.iter_mut().for_each(|e| rename_requires(e, used)),
        _ => {}
    }
}

/// The names of the binder group `(x, y : dom) -> cod`, for one binder
/// per name. The legacy syntax reads `dom` outside the group, but the
/// domain of `y` is in the scope of `x` once they are split: a name of the
/// group (but the last) that `dom` uses is renamed, in `cod` too
/// (`(k, j : k) -> B`, with a global `k`, is `(k1 : k) -> (j : k) -> B`).
fn split_group(mut names: Vec<(String, Span)>, dom: &Expr, cod: &mut Expr) -> Vec<(String, Span)> {
    let mut in_dom = HashSet::new();
    names_in(dom, &mut in_dom);
    let mut used = in_dom.clone();
    names_in(cod, &mut used);
    used.extend(names.iter().map(|(x, _)| x.clone()));
    for i in 0..names.len() - 1 {
        let x = names[i].0.clone();
        if x == "_" || !in_dom.contains(&x) {
            continue;
        }
        let z = fresh(&x, &used);
        used.insert(z.clone());
        // (A later binder of the same name hides it in `cod`.)
        if !names[i + 1..].iter().any(|(y, _)| *y == x) {
            rename(cod, &x, &z);
        }
        names[i].0 = z;
    }
    names
}

/// `base`, else `base1`, `base2`, …: the first that is not in `used`.
pub(super) fn fresh(base: &str, used: &HashSet<String>) -> String {
    if !used.contains(base) && !cirkalang_syntax::is_v2_keyword(base) {
        return base.to_string();
    }
    (1..)
        .map(|k| format!("{base}{k}"))
        .find(|n| !used.contains(n) && !cirkalang_syntax::is_v2_keyword(n))
        .unwrap_or_default()
}
