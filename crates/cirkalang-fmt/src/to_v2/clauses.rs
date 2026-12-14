//! A function of the legacy syntax, its signature and its clauses, as one
//! v2 `fn` (ADR-167, ADR-153): a header whose parameters have names, and
//! one body. The patterns of the clauses that are not those names become
//! a `match` on the parameters (on a tuple of them for several), which
//! compiles as the clauses do.
//!
//! A parameter keeps the name of its binder in the signature, else takes
//! that of the variable of its clauses (the elaborator's choice: the same
//! in all of them, else the first), else `x{j}` (`_` when every clause
//! ignores it). A name is not taken when it would capture another one: a
//! keyword, a name of the types after it, another parameter, or a name
//! that a clause uses without binding it (a global). A binder of the
//! signature whose name would capture one is renamed in the type. A clause
//! whose variable has another name is renamed when that captures nothing,
//! else matched.

use super::Convert;
use super::names::{is_var, names_in, pat_vars, rename};
use cirka_diagnostics::Span;
use cirkalang_syntax::ast::*;
use std::collections::{BTreeSet, HashSet};

/// A clause of a function, converted.
pub(super) struct Clause {
    pub name: String,
    pub name_span: Span,
    pub pats: Vec<Pat>,
    pub rhs: Expr,
    pub measure: Option<Expr>,
    pub span: Span,
}

impl Clause {
    /// The names that the clause uses or binds in its right-hand side and
    /// its measure.
    fn uses(&self) -> HashSet<String> {
        let mut s = HashSet::new();
        names_in(&self.rhs, &mut s);
        if let Some(m) = &self.measure {
            names_in(m, &mut s);
        }
        s
    }

    /// The variables of its patterns.
    fn bound(&self) -> HashSet<String> {
        let mut s = HashSet::new();
        for p in &self.pats {
            pat_vars(p, &mut s);
        }
        s
    }
}

impl Convert<'_> {
    /// The function of the signature `sig` (converted, of one name; `None`
    /// for a method of an `impl`) and of its clauses (converted, in the
    /// order of the source) as the v2 parser makes `fn f(…) -> R { … }`:
    /// the signature, then one clause. Nothing when it cannot be written
    /// (reported).
    pub(super) fn function(&mut self, sig: Option<Decl>, clauses: Vec<Clause>) -> Vec<Decl> {
        let Some(first) = clauses.first() else {
            return sig.into_iter().collect();
        };
        let fname = first.name.clone();
        let k = first.pats.len();
        if let Some(c) = clauses.iter().find(|c| c.pats.len() != k) {
            self.unconvertible(
                c.name_span,
                format!("the clauses of `{fname}` have different numbers of arguments"),
                format!("{} here, {k} in the first clause", arguments(c.pats.len())),
                "give every clause the same number of arguments",
            );
            return Vec::new();
        }
        let mut sig = sig;
        let mut ty = match sig.as_mut().map(|d| &mut d.kind) {
            Some(DeclKind::Sig { ty, .. }) => Some(ty),
            _ => None,
        };
        if let Some(t) = &ty
            && !self.header_fits(&fname, first.name_span, t, k)
        {
            return Vec::new();
        }
        let mut clauses = clauses;
        let names = header_names(ty.as_deref_mut(), k, &clauses);
        // The columns that are matched.
        let mut matched = BTreeSet::new();
        for c in clauses.iter_mut() {
            for (j, h) in names.iter().enumerate() {
                let v = match &c.pats[j].kind {
                    PatKind::Wild => continue,
                    PatKind::Var(v) if is_var(v) => v.clone(),
                    _ => {
                        matched.insert(j);
                        continue;
                    }
                };
                if v == *h {
                    continue;
                }
                if renamable(c, j, h) {
                    rename(&mut c.rhs, &v, h);
                    if let Some(m) = &mut c.measure {
                        rename(m, &v, h);
                    }
                    c.pats[j].kind = PatKind::Var(h.clone());
                } else {
                    matched.insert(j);
                }
            }
        }
        let last = clauses.last().map_or(clauses[0].span, |c| c.span);
        let span = clauses[0].span.to(last);
        let measure = self.measure(&fname, &clauses, &names);
        let body = if matched.is_empty() {
            if clauses.len() > 1 {
                for dead in &clauses[1..] {
                    self.unconvertible(
                        dead.name_span,
                        format!("the clauses of `{fname}` after the first are never used"),
                        "never used",
                        "remove them",
                    );
                }
                return Vec::new();
            }
            clauses.swap_remove(0).rhs
        } else {
            self.matching(&names, &matched, clauses, span)
        };
        if let Some(t) = ty {
            name_params(t, &names);
            super::sugar::name_requires_vars(t);
        }
        let name_span = match sig.as_ref().map(|d| &d.kind) {
            Some(DeclKind::Sig { names, .. }) => names.first().map_or(span, |(_, s)| *s),
            _ => span,
        };
        let pats = names
            .iter()
            .map(|h| Pat {
                kind: if h == "_" {
                    PatKind::Wild
                } else {
                    PatKind::Var(h.clone())
                },
                span: Span::DUMMY,
            })
            .collect();
        let mut out: Vec<Decl> = sig.into_iter().collect();
        out.push(Decl {
            private: false,
            origin: Origin::Source,
            kind: DeclKind::Clause {
                name: fname,
                name_span,
                pats,
                rhs: body,
                measure,
            },
            span,
        });
        out
    }

    /// `match x { p => e; … }` on the matched columns of the clauses, or
    /// `match (x, y) { (p, q) => e; … }` on several.
    fn matching(
        &mut self,
        names: &[String],
        matched: &BTreeSet<usize>,
        clauses: Vec<Clause>,
        span: Span,
    ) -> Expr {
        let var = |j: usize| Expr {
            kind: ExprKind::Var(QName::simple(names[j].clone())),
            span: Span::DUMMY,
        };
        let cols: Vec<usize> = matched.iter().copied().collect();
        let scrut = match cols.as_slice() {
            [j] => var(*j),
            _ => Expr {
                kind: ExprKind::Tuple(cols.iter().map(|&j| var(j)).collect()),
                span: Span::DUMMY,
            },
        };
        let alts = clauses
            .into_iter()
            .map(|c| {
                let mut ps: Vec<Pat> = cols.iter().map(|&j| c.pats[j].clone()).collect();
                let pat = if ps.len() == 1 {
                    ps.remove(0)
                } else {
                    let sp = ps[0].span.to(ps[ps.len() - 1].span);
                    Pat {
                        kind: PatKind::Tuple(ps),
                        span: sp,
                    }
                };
                Alt { pat, rhs: c.rhs }
            })
            .collect();
        self.multiline.insert(span);
        Expr {
            kind: ExprKind::Case(Box::new(scrut), alts),
            span,
        }
    }

    /// Whether the type `ty` has the header of `k` arguments: `k` explicit
    /// parameters after its brackets, without implicit ones between them.
    fn header_fits(&mut self, fname: &str, at: Span, ty: &Expr, k: usize) -> bool {
        let mut cur = ty;
        while let ExprKind::Pi {
            implicit: true,
            cod,
            ..
        } = &cur.kind
        {
            cur = cod;
        }
        let mut last: Option<String> = None;
        for n in 0..k {
            match &cur.kind {
                ExprKind::Pi {
                    implicit: false,
                    names,
                    cod,
                    ..
                } => {
                    last = names.first().map(|(x, _)| x.clone()).filter(|x| x != "_");
                    cur = cod;
                }
                ExprKind::Pi { implicit: true, .. } => {
                    let label = match &last {
                        Some(x) => format!("implicit parameter after `{x}`"),
                        None => "implicit parameter after an explicit one".into(),
                    };
                    self.unconvertible(
                        cur.span,
                        "an implicit parameter after an explicit one cannot be written in a v2 `fn` header".into(),
                        label,
                        "move it before the explicit parameters in the legacy signature",
                    );
                    return false;
                }
                _ => {
                    self.unconvertible(
                        at,
                        format!(
                            "`{fname}` is defined with {}, but its type has only {n}",
                            arguments(k)
                        ),
                        "defined here",
                        "give it as many arguments as its type has parameters",
                    );
                    return false;
                }
            }
        }
        true
    }

    /// The measure of the function: that of its clauses (one at most),
    /// in the header. The legacy measure is in the scope of its clause:
    /// a variable that is the pattern of an argument is renamed to the
    /// name of that parameter (all at once: the clause `f k a` of the
    /// header `(a : Int) -> (k : Int)` measures `k` as `a`). A variable
    /// that a constructor pattern binds is reported.
    fn measure(&mut self, fname: &str, clauses: &[Clause], names: &[String]) -> Option<Expr> {
        let c = clauses.iter().find(|c| c.measure.is_some())?;
        let mut m = c.measure.clone()?;
        let mut used = HashSet::new();
        names_in(&m, &mut used);
        let mut renames = Vec::new();
        let mut deep = HashSet::new();
        for (j, p) in c.pats.iter().enumerate() {
            match &p.kind {
                PatKind::Var(v) if is_var(v) => {
                    if used.contains(v) && *v != names[j] {
                        renames.push((v.clone(), names[j].clone()));
                    }
                }
                _ => pat_vars(p, &mut deep),
            }
        }
        let mut free: Vec<&String> = deep.iter().filter(|x| used.contains(*x)).collect();
        free.sort();
        if let Some(x) = free.first() {
            self.unconvertible(
                m.span,
                format!("the measure of `{fname}` uses `{x}`, which a pattern of its clause binds"),
                "this measure",
                "measure the parameters of the function",
            );
            return Some(m);
        }
        // Through names that no expression has (`$`), so that a variable
        // renamed to the name of another one is not renamed again.
        for (k, (v, _)) in renames.iter().enumerate() {
            rename(&mut m, v, &format!("${k}"));
        }
        let mut after = HashSet::new();
        names_in(&m, &mut after);
        for (k, (_, h)) in renames.iter().enumerate() {
            if after.contains(h) {
                // A binder of the measure has the name of the parameter.
                self.unconvertible(
                    m.span,
                    format!(
                        "the measure of `{fname}` cannot name the parameter `{h}`: it binds `{h}` itself"
                    ),
                    "this measure",
                    "rename the variable that the measure binds",
                );
                return Some(m);
            }
            rename(&mut m, &format!("${k}"), h);
        }
        Some(m)
    }
}

/// The explicit parameter `j` of the function type `ty` (after its
/// brackets).
fn param_mut(ty: &mut Expr, j: usize) -> Option<&mut Expr> {
    let mut cur = ty;
    let mut n = 0;
    loop {
        let ExprKind::Pi { implicit, .. } = &cur.kind else {
            return None;
        };
        if !*implicit {
            if n == j {
                return Some(cur);
            }
            n += 1;
        }
        let ExprKind::Pi { cod, .. } = &mut cur.kind else {
            return None;
        };
        cur = cod;
    }
}

/// The names of the parameters (module docs). A binder of `ty` that is
/// renamed is renamed in the type.
fn header_names(mut ty: Option<&mut Expr>, k: usize, clauses: &[Clause]) -> Vec<String> {
    let uses: Vec<HashSet<String>> = clauses.iter().map(Clause::uses).collect();
    let bound: Vec<HashSet<String>> = clauses.iter().map(Clause::bound).collect();
    // A name that a clause uses without binding it: its global.
    let captured = |c: &str| {
        uses.iter()
            .zip(&bound)
            .any(|(u, b)| u.contains(c) && !b.contains(c))
    };
    // The names of the brackets and of the parameters in the signature.
    let mut taken: HashSet<String> = HashSet::new();
    if let Some(t) = ty.as_deref() {
        let mut cur = t;
        let mut n = 0;
        while n < k
            && let ExprKind::Pi {
                implicit,
                names,
                cod,
                ..
            } = &cur.kind
        {
            taken.extend(names.iter().map(|(x, _)| x.clone()).filter(|x| x != "_"));
            if !*implicit {
                n += 1;
            }
            cur = cod;
        }
    }
    let mut out = Vec::new();
    for j in 0..k {
        let pi = ty.as_deref_mut().and_then(|t| param_mut(t, j));
        let (named, requires, later) = match pi.as_deref() {
            Some(Expr {
                kind: ExprKind::Pi {
                    names, dom, cod, ..
                },
                ..
            }) => {
                let named = names.first().map(|(x, _)| x.clone()).filter(|x| x != "_");
                let requires = matches!(&dom.kind, ExprKind::Subset(x, ..) if x == REQUIRES_VAR);
                let mut later = HashSet::new();
                names_in(dom, &mut later);
                names_in(cod, &mut later);
                (named, requires, later)
            }
            _ => (None, false, HashSet::new()),
        };
        if let Some(y) = &named
            && !captured(y)
        {
            out.push(y.clone());
            continue;
        }
        let column: Vec<&Pat> = clauses.iter().map(|c| &c.pats[j]).collect();
        if named.is_none() && !requires && column.iter().all(|p| matches!(p.kind, PatKind::Wild)) {
            out.push("_".into());
            continue;
        }
        let var = |p: &Pat| match &p.kind {
            PatKind::Var(v) if is_var(v) => Some(v.clone()),
            _ => None,
        };
        let first = column.iter().find_map(|p| var(p));
        let uniform = first.clone().filter(|v| {
            column
                .iter()
                .all(|p| matches!(p.kind, PatKind::Wild) || var(p).as_ref() == Some(v))
        });
        let ok = |c: &str| {
            c != "_"
                && !cirkalang_syntax::is_v2_keyword(c)
                && !later.contains(c)
                && !taken.contains(c)
                && !captured(c)
        };
        let base = format!("x{j}");
        let name = uniform
            .into_iter()
            .chain(first)
            .chain(std::iter::once(base.clone()))
            .chain((1..).map(|m| format!("{base}_{m}")))
            .find(|c| ok(c))
            .unwrap_or_default();
        if let (Some(y), Some(pi)) = (&named, pi) {
            rename_binder(pi, y, &name);
            taken.remove(y);
        }
        taken.insert(name.clone());
        out.push(name);
    }
    out
}

/// Renames the binder `y` of the parameter `pi` to `z`: in the rest of the
/// type, and in the refinement of its domain (`refined(y : A | p)`).
fn rename_binder(pi: &mut Expr, y: &str, z: &str) {
    let ExprKind::Pi {
        names, dom, cod, ..
    } = &mut pi.kind
    else {
        return;
    };
    for (n, _) in names.iter_mut() {
        if n == y {
            *n = z.to_string();
        }
    }
    if let ExprKind::Subset(x, _, _, p) = &mut dom.kind
        && x == y
    {
        *x = z.to_string();
        rename(p, y, z);
    }
    rename(cod, y, z);
}

/// Whether the variable of column `j` of the clause `c` can be renamed to
/// the name `h` of its parameter: the clause does not use `h` otherwise,
/// and no other pattern of it binds `h`.
fn renamable(c: &Clause, j: usize, h: &str) -> bool {
    if h == "_" || c.uses().contains(h) {
        return false;
    }
    let mut others = HashSet::new();
    for (i, p) in c.pats.iter().enumerate() {
        if i != j {
            pat_vars(p, &mut others);
        }
    }
    !others.contains(h)
}

/// Names the explicit parameters of the function type `ty` after its
/// brackets `names`: their binders, and the variables of the refinements
/// of a legacy `requires` on them.
fn name_params(ty: &mut Expr, names: &[String]) {
    for (j, h) in names.iter().enumerate() {
        let Some(Expr {
            kind: ExprKind::Pi { names: ns, dom, .. },
            ..
        }) = param_mut(ty, j)
        else {
            return;
        };
        let sp = ns.first().map_or(Span::DUMMY, |(_, s)| *s);
        *ns = vec![(h.clone(), sp)];
        if let ExprKind::Subset(x, ..) = &mut dom.kind
            && x == REQUIRES_VAR
        {
            *x = h.clone();
        }
    }
}

/// `1 argument`, `2 arguments`, ….
fn arguments(n: usize) -> String {
    if n == 1 {
        "1 argument".to_string()
    } else {
        format!("{n} arguments")
    }
}
