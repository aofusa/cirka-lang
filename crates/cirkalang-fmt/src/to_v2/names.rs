//! The names of the AST of a legacy module, for `--to-v2` to choose
//! names that capture nothing and to rename a variable.
//!
//! [`names_in`] is an over-approximation of the free names of an
//! expression: every name it uses or binds (unqualified). A name outside
//! it is free nowhere in the expression and bound nowhere in it, so it can
//! replace a variable without capturing anything ([`rename`]).

use cirkalang_syntax::ast::*;
use std::collections::HashSet;

/// Adds every unqualified name that `e` uses or binds to `out`.
pub(super) fn names_in(e: &Expr, out: &mut HashSet<String>) {
    walk(e, &mut |n| {
        out.insert(n.to_string());
    });
}

/// Adds the variables that the pattern `p` binds to `out`.
pub(super) fn pat_vars(p: &Pat, out: &mut HashSet<String>) {
    match &p.kind {
        PatKind::Var(v) if is_var(v) => {
            out.insert(v.clone());
        }
        PatKind::Con(_, ps) | PatKind::Tuple(ps) | PatKind::List(ps) | PatKind::OpSeq(ps, _) => {
            for p in ps {
                pat_vars(p, out);
            }
        }
        _ => {}
    }
}

/// Whether a name of a pattern is a variable (not a constructor without
/// arguments).
pub(super) fn is_var(v: &str) -> bool {
    v.starts_with(|c: char| c.is_lowercase() || c == '_')
}

/// Renames the free variable `from` to `to` in `e` (not where a binder
/// of `from` hides it). `to` must not be a name of `e` ([`names_in`]), so
/// that nothing is captured.
pub(super) fn rename(e: &mut Expr, from: &str, to: &str) {
    rename_in(e, from, to);
}

fn is_name(q: &QName, n: &str) -> bool {
    q.module.is_empty() && q.name == n
}

fn walk(e: &Expr, f: &mut dyn FnMut(&str)) {
    let sub = |e: &Expr, f: &mut dyn FnMut(&str)| walk(e, f);
    match &e.kind {
        ExprKind::Var(q) => {
            if q.module.is_empty() {
                f(&q.name);
            }
        }
        ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => {}
        ExprKind::App(a, b) | ExprKind::Ann(a, b) | ExprKind::Equal(a, b) => {
            sub(a, f);
            sub(b, f);
        }
        ExprKind::Rewrite(a, b) => {
            sub(a, f);
            sub(b, f);
        }
        ExprKind::Lam(bs, body) => {
            for b in bs {
                if let Some(n) = &b.name {
                    f(n);
                }
                if let Some(t) = &b.ty {
                    sub(t, f);
                }
            }
            sub(body, f);
        }
        ExprKind::Let(bs, body) => {
            for b in bs {
                let_walk(b, f);
            }
            sub(body, f);
        }
        ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
            sub(s, f);
            for a in alts {
                pat_walk(&a.pat, f);
                sub(&a.rhs, f);
            }
        }
        ExprKind::If(c, a, b) => {
            sub(c, f);
            sub(a, f);
            sub(b, f);
        }
        ExprKind::Do(stmts) => {
            for s in stmts {
                match s {
                    Stmt::Bind(x, _, e) => {
                        f(x);
                        sub(e, f);
                    }
                    Stmt::Let(bs) => {
                        for b in bs {
                            let_walk(b, f);
                        }
                    }
                    Stmt::Expr(e) => sub(e, f),
                    Stmt::Try(x, e, _) => {
                        if let Some((x, _)) = x {
                            f(x);
                        }
                        sub(e, f);
                    }
                    Stmt::BindPat(p, e, alts) => {
                        pat_walk(p, f);
                        sub(e, f);
                        for a in alts {
                            pat_walk(&a.pat, f);
                            sub(&a.rhs, f);
                        }
                    }
                }
            }
        }
        ExprKind::Pi {
            names, dom, cod, ..
        } => {
            for (n, _) in names {
                f(n);
            }
            sub(dom, f);
            sub(cod, f);
        }
        ExprKind::Tuple(es) | ExprKind::List(es) => {
            for e in es {
                sub(e, f);
            }
        }
        ExprKind::OpSeq { operands, ops, .. } => {
            for e in operands {
                sub(e, f);
            }
            for o in ops {
                if o.name.module.is_empty() {
                    f(&o.name.name);
                }
            }
        }
        ExprKind::LeftSection(e, o) | ExprKind::RightSection(o, e) => {
            if o.name.module.is_empty() {
                f(&o.name.name);
            }
            sub(e, f);
        }
        ExprKind::Subset(x, _, a, p) => {
            f(x);
            sub(a, f);
            sub(p, f);
        }
    }
}

fn let_walk(b: &LetBind, f: &mut dyn FnMut(&str)) {
    f(&b.name);
    for p in &b.args {
        pat_walk(p, f);
    }
    if let Some(t) = &b.ty {
        walk(t, f);
    }
    walk(&b.rhs, f);
}

fn pat_walk(p: &Pat, f: &mut dyn FnMut(&str)) {
    match &p.kind {
        PatKind::Var(v) => f(v),
        PatKind::Con(_, ps) | PatKind::Tuple(ps) | PatKind::List(ps) => {
            for p in ps {
                pat_walk(p, f);
            }
        }
        PatKind::OpSeq(ps, _) => {
            for p in ps {
                pat_walk(p, f);
            }
        }
        PatKind::Wild | PatKind::Lit(..) | PatKind::Unit => {}
    }
}

fn rename_in(e: &mut Expr, from: &str, to: &str) {
    let mut sub = |e: &mut Expr| rename_in(e, from, to);
    match &mut e.kind {
        ExprKind::Var(q) => {
            if is_name(q, from) {
                q.name = to.to_string();
            }
        }
        ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => {}
        ExprKind::App(a, b)
        | ExprKind::Ann(a, b)
        | ExprKind::Equal(a, b)
        | ExprKind::Rewrite(a, b) => {
            sub(a);
            sub(b);
        }
        ExprKind::Lam(bs, body) => {
            // A binder of `from` hides it from the binders after it and
            // from the body.
            for b in bs.iter_mut() {
                if let Some(t) = &mut b.ty {
                    sub(t);
                }
                if b.name.as_deref() == Some(from) {
                    return;
                }
            }
            sub(body);
        }
        ExprKind::Let(bs, body) => {
            if lets_rename(bs, from, to) {
                sub(body);
            }
        }
        ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
            sub(s);
            alts_rename(alts, from, to);
        }
        ExprKind::If(c, a, b) => {
            sub(c);
            sub(a);
            sub(b);
        }
        ExprKind::Do(stmts) => {
            for s in stmts.iter_mut() {
                match s {
                    Stmt::Expr(e) => sub(e),
                    Stmt::Bind(x, _, e) => {
                        sub(e);
                        if x == from {
                            return;
                        }
                    }
                    Stmt::Try(x, e, _) => {
                        sub(e);
                        if x.as_ref().is_some_and(|(x, _)| x == from) {
                            return;
                        }
                    }
                    Stmt::Let(bs) => {
                        if !lets_rename(bs, from, to) {
                            return;
                        }
                    }
                    Stmt::BindPat(p, e, alts) => {
                        sub(e);
                        alts_rename(alts, from, to);
                        if binds(p, from) {
                            return;
                        }
                    }
                }
            }
        }
        ExprKind::Pi {
            names, dom, cod, ..
        } => {
            sub(dom);
            if !names.iter().any(|(n, _)| n == from) {
                sub(cod);
            }
        }
        ExprKind::Tuple(es) | ExprKind::List(es) => es.iter_mut().for_each(sub),
        ExprKind::OpSeq { operands, ops, .. } => {
            operands.iter_mut().for_each(&mut sub);
            for o in ops.iter_mut() {
                if is_name(&o.name, from) {
                    o.name.name = to.to_string();
                }
            }
        }
        ExprKind::LeftSection(e, o) | ExprKind::RightSection(o, e) => {
            if is_name(&o.name, from) {
                o.name.name = to.to_string();
            }
            sub(e);
        }
        ExprKind::Subset(x, _, a, p) => {
            sub(a);
            if x != from {
                sub(p);
            }
        }
    }
}

/// Renames in the bindings of one `let` (sequential); `false` when one of
/// them binds `from`, which hides it from what follows.
fn lets_rename(bs: &mut [LetBind], from: &str, to: &str) -> bool {
    for b in bs.iter_mut() {
        if let Some(t) = &mut b.ty {
            rename_in(t, from, to);
        }
        if !b.args.iter().any(|p| binds(p, from)) {
            rename_in(&mut b.rhs, from, to);
        }
        if b.name == from {
            return false;
        }
    }
    true
}

fn alts_rename(alts: &mut [Alt], from: &str, to: &str) {
    for a in alts.iter_mut() {
        if !binds(&a.pat, from) {
            rename_in(&mut a.rhs, from, to);
        }
    }
}

fn binds(p: &Pat, x: &str) -> bool {
    let mut vs = HashSet::new();
    pat_vars(p, &mut vs);
    vs.contains(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cirka_diagnostics::FileId;

    fn expr(src: &str) -> Expr {
        let (e, errs) = cirkalang_syntax::parse_expr(FileId(0), src);
        assert!(errs.is_empty(), "{errs:?}");
        e.unwrap()
    }

    fn sorted(s: HashSet<String>) -> Vec<String> {
        let mut v: Vec<String> = s.into_iter().collect();
        v.sort();
        v
    }

    #[test]
    fn collects_names() {
        let e = expr("\\x => case f x y of { Just z => z `plus` w; _ => let g a = a in g k }");
        let mut all = HashSet::new();
        names_in(&e, &mut all);
        assert_eq!(
            sorted(all),
            ["a", "f", "g", "k", "plus", "w", "x", "y", "z"]
        );
    }

    #[test]
    fn renames_every_free_use() {
        let mut e = expr("f x (\\y => x + y) `x` [x]");
        rename(&mut e, "x", "n");
        let mut all = HashSet::new();
        names_in(&e, &mut all);
        assert_eq!(sorted(all), ["+", "f", "n", "y"]);
        // Not where a binder hides it.
        let mut e =
            expr("(x, \\x => x, let y = x in let x = y in x, case x of { Just x => x; _ => x })");
        rename(&mut e, "x", "n");
        let want =
            expr("(n, \\x => x, let y = n in let x = y in x, case n of { Just x => x; _ => n })");
        assert_eq!(
            cirkalang_syntax::print::structure_compact(&e),
            cirkalang_syntax::print::structure_compact(&want)
        );
    }
}
