//! The rules that read the syntax of the module (docs/design/cirkalang/lint.md
//! §3): redundant branches (`unreachable-branch`), contracts that ask for
//! nothing (`trivial-contract`), unneeded parentheses (`unneeded-parens`)
//! and a `do` around one expression (`redundant-do`).
//!
//! They read the AST as parsed, with the tokens of the file: the AST has no
//! node for parentheses (a parenthesized expression keeps the span of its
//! parentheses), and the keywords `do`, `if` and `requires` are found by
//! their tokens, so that only what the source wrote is reported. A rule says
//! nothing when it is not certain; a fix is given only where it cannot
//! change the program.
//!
//! The walk follows each declaration written in the source. It knows the
//! places where an expression is *checked* against a type that is already
//! known (the body of a function or a test, and the branches of an `if` or
//! a `match` that is itself there): a `do` around one expression is
//! reported only there, where the elaborator checks the expression against
//! the same type with and without the `do`.

use crate::rules::Cx;
use crate::{
    REDUNDANT_DO, Rule, TRIVIAL_CONTRACT, UNNEEDED_PARENS, UNREACHABLE_BRANCH, with_rule_note,
};
use cirka_diagnostics::stack;
use cirka_diagnostics::{Diagnostic, FileId, Span};
use cirkalang_syntax::ast::{
    ConBody, Decl, DeclKind, Expr, ExprKind, ExternItemKind, LetBind, Origin, Stmt, UNIT_VAR,
};
use cirkalang_syntax::lexer::{Kw, Tok, Token};
use cirkalang_syntax::print::structure_compact;
use cirkalang_syntax::{Comment, Syntax};
use std::collections::HashSet;

/// Adds the warnings of the four rules.
pub(crate) fn run(cx: &Cx<'_>, out: &mut Vec<Diagnostic>) {
    let input = cx.input;
    let program = input.program;
    // `True` and `False` mean the Prelude's constructors only when the
    // program has no other global of the name.
    let only = |name: &str| {
        program.find("Prelude", name).is_some()
            && program.globals.iter().filter(|g| g.name == name).count() == 1
    };
    let mut scan = Scan {
        file: input.file,
        src: cx.src,
        syntax: input.syntax,
        t: Toks::new(&input.surface.tokens),
        comments: &input.surface.comments,
        bools: only("True") && only("False"),
        out: Vec::new(),
    };
    scan.decls(&input.ast.decls, false);
    out.append(&mut scan.out);
}

/// The tokens of the file, with the matching of its parentheses.
struct Toks<'a> {
    toks: &'a [Token],
    /// For each `(`, the index of its `)`; `usize::MAX` for the others.
    close: Vec<usize>,
}

impl<'a> Toks<'a> {
    fn new(toks: &'a [Token]) -> Toks<'a> {
        let mut close = vec![usize::MAX; toks.len()];
        let mut open: Vec<usize> = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            match &t.tok {
                Tok::LParen => open.push(i),
                Tok::RParen => {
                    if let Some(o) = open.pop() {
                        close[o] = i;
                    }
                }
                _ => {}
            }
        }
        Toks { toks, close }
    }

    /// The token that starts at the byte `start`.
    fn index_at(&self, start: u32) -> Option<usize> {
        let i = self.toks.partition_point(|t| t.span.start < start);
        (self.toks.get(i)?.span.start == start).then_some(i)
    }
}

/// A `requires` clause of a signature: the index of its keyword, where it
/// ends (after its closing parenthesis, in the v2 syntax) and its predicate.
struct Req<'a> {
    kw: usize,
    end: u32,
    pred: &'a Expr,
}

/// A parameter written `refined(x : A | p)`.
struct ParamRefinement<'a> {
    name: &'a str,
    key: String,
    pred: &'a Expr,
    /// Its place among the binders of the signature.
    at: usize,
}

struct Scan<'a> {
    file: FileId,
    src: &'a str,
    syntax: Syntax,
    t: Toks<'a>,
    comments: &'a [Comment],
    /// `True` and `False` are the Prelude's.
    bools: bool,
    out: Vec<Diagnostic>,
}

/// Calls `f` on each expression directly inside `e`.
fn children<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    match &e.kind {
        ExprKind::Var(_)
        | ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => {}
        ExprKind::App(a, b)
        | ExprKind::Ann(a, b)
        | ExprKind::Equal(a, b)
        | ExprKind::Rewrite(a, b)
        | ExprKind::Subset(_, _, a, b) => {
            f(a);
            f(b);
        }
        ExprKind::Pi { dom, cod, .. } => {
            f(dom);
            f(cod);
        }
        ExprKind::If(c, t, u) => {
            f(c);
            f(t);
            f(u);
        }
        ExprKind::Lam(bs, body) => {
            for b in bs {
                if let Some(t) = &b.ty {
                    f(t);
                }
            }
            f(body);
        }
        ExprKind::Let(bs, body) => {
            each_let(bs, f);
            f(body);
        }
        ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
            f(s);
            for a in alts {
                f(&a.rhs);
            }
        }
        ExprKind::Do(ss) => {
            for s in ss {
                match s {
                    Stmt::Bind(_, _, x) | Stmt::Expr(x) | Stmt::Try(_, x, _) => f(x),
                    Stmt::Let(bs) => each_let(bs, f),
                    Stmt::BindPat(_, x, alts) => {
                        f(x);
                        for a in alts {
                            f(&a.rhs);
                        }
                    }
                }
            }
        }
        ExprKind::Tuple(xs) | ExprKind::List(xs) => {
            for x in xs {
                f(x);
            }
        }
        ExprKind::OpSeq { operands, .. } => {
            for x in operands {
                f(x);
            }
        }
        ExprKind::LeftSection(x, _) | ExprKind::RightSection(_, x) => f(x),
    }
}

fn each_let<'a>(bs: &'a [LetBind], f: &mut dyn FnMut(&'a Expr)) {
    for b in bs {
        if let Some(t) = &b.ty {
            f(t);
        }
        f(&b.rhs);
    }
}

/// The unqualified names that `e` mentions (also those that a binder of
/// `e` hides: an over-approximation).
fn names_in<'a>(e: &'a Expr, out: &mut HashSet<&'a str>) {
    if stack::exhausted() {
        return;
    }
    match &e.kind {
        ExprKind::Var(q) if q.module.is_empty() => {
            out.insert(q.name.as_str());
        }
        ExprKind::OpSeq { ops, .. } => {
            for o in ops.iter().filter(|o| o.name.module.is_empty()) {
                out.insert(o.name.name.as_str());
            }
        }
        ExprKind::LeftSection(_, o) | ExprKind::RightSection(o, _) if o.name.module.is_empty() => {
            out.insert(o.name.name.as_str());
        }
        _ => {}
    }
    children(e, &mut |c| names_in(c, out));
}

/// Whether `e` has a hole or a wildcard, which each stand for something of
/// its own (two of them are not the same expression). True when the stack
/// budget runs out.
fn has_hole(e: &Expr) -> bool {
    if stack::exhausted() {
        return true;
    }
    if matches!(e.kind, ExprKind::Hole(_) | ExprKind::Wildcard) {
        return true;
    }
    let mut found = false;
    children(e, &mut |c| found = found || has_hole(c));
    found
}

/// The bytes to take out of `src` to delete `[a, b)` cleanly: the whole
/// line when only blanks are around the text, else the blanks before it (or
/// the blanks after it, when the text starts the line).
fn clean_delete(src: &str, a: usize, b: usize) -> (usize, usize) {
    let bytes = src.as_bytes();
    let mut s = a;
    while s > 0 && matches!(bytes[s - 1], b' ' | b'\t') {
        s -= 1;
    }
    let mut e = b;
    while e < bytes.len() && matches!(bytes[e], b' ' | b'\t') {
        e += 1;
    }
    let at_start = s == 0 || bytes[s - 1] == b'\n';
    let at_end = e >= bytes.len()
        || bytes[e] == b'\n'
        || (bytes[e] == b'\r' && bytes.get(e + 1) == Some(&b'\n'));
    match (at_start, at_end) {
        (true, true) => {
            let end = if e >= bytes.len() {
                e
            } else if bytes[e] == b'\n' {
                e + 1
            } else {
                e + 2
            };
            (s, end)
        }
        (true, false) => (a, e),
        // Taking the blanks before the text would glue what comes right
        // after it to what comes before: keep one.
        _ if b < bytes.len() && !matches!(bytes[b], b' ' | b'\t' | b'\n' | b'\r') => (a, b),
        _ => (s, b),
    }
}

impl<'a> Scan<'a> {
    fn push(&mut self, rule: &Rule, d: Diagnostic) {
        self.out.push(with_rule_note(d.with_code(rule.code), rule));
    }

    /// Whether `sp` is in this file (not generated).
    fn is_source(&self, sp: Span) -> bool {
        sp.file == self.file && !sp.is_dummy()
    }

    /// `Some(true)` for the Prelude's `True`, `Some(false)` for its `False`.
    fn bool_lit(&self, e: &Expr) -> Option<bool> {
        let ExprKind::Var(q) = &e.kind else {
            return None;
        };
        let own = q.module.is_empty() || (q.module.len() == 1 && q.module[0] == "Prelude");
        if !own || !self.bools {
            return None;
        }
        match q.name.as_str() {
            "True" => Some(true),
            "False" => Some(false),
            _ => None,
        }
    }

    fn is_true(&self, e: &Expr) -> bool {
        self.bool_lit(e) == Some(true)
    }

    // ---- declarations ----

    /// `in_items`: the declarations are the items of a trait, an impl or an
    /// effect, whose equations are checked against the type of the method.
    fn decls(&mut self, ds: &'a [Decl], in_items: bool) {
        let mut sigs: HashSet<&'a str> = HashSet::new();
        for d in ds {
            if let DeclKind::Sig { names, .. } = &d.kind {
                sigs.extend(names.iter().map(|(n, _)| n.as_str()));
            }
        }
        for d in ds {
            if d.origin != Origin::Source || !self.is_source(d.span) {
                continue;
            }
            match &d.kind {
                DeclKind::Fixity { .. } => {}
                DeclKind::Sig { ty, .. } => {
                    self.contracts(ty);
                    self.expr(ty, false);
                }
                DeclKind::Clause {
                    name, rhs, measure, ..
                } => {
                    // The equations of a definition with a signature are
                    // checked against it.
                    self.expr(rhs, in_items || sigs.contains(name.as_str()));
                    if let Some(m) = measure {
                        self.expr(m, false);
                    }
                }
                DeclKind::Data(dd) => {
                    for p in &dd.params {
                        if let Some(t) = &p.ty {
                            self.expr(t, false);
                        }
                    }
                    if let Some(s) = &dd.sig {
                        self.expr(s, false);
                    }
                    for c in &dd.cons {
                        match &c.body {
                            ConBody::Sig(t) => self.expr(t, false),
                            ConBody::Fields(ts) => {
                                for t in ts {
                                    self.expr(t, false);
                                }
                            }
                        }
                    }
                }
                DeclKind::Prim { ty, .. } => self.expr(ty, false),
                DeclKind::Test { params, body, .. } => {
                    for p in params {
                        if let Some(t) = &p.ty {
                            self.expr(t, false);
                        }
                    }
                    // The body of a test is checked against `IO ()`.
                    self.expr(body, true);
                }
                DeclKind::Tests(inner) => self.decls(inner, false),
                DeclKind::Export(_) => {}
                DeclKind::Extern(b) => {
                    for s in &b.sigs {
                        self.expr(&s.ty, false);
                    }
                    for it in &b.items {
                        match &it.kind {
                            ExternItemKind::Opaque => {}
                            ExternItemKind::Alias(t) => self.expr(t, false),
                            ExternItemKind::Const { ty, value } => {
                                self.expr(ty, false);
                                self.expr(value, false);
                            }
                            ExternItemKind::Enum { repr, consts } => {
                                self.expr(repr, false);
                                for c in consts {
                                    self.expr(&c.value, false);
                                }
                            }
                            ExternItemKind::Record { fields, .. } => {
                                for f in fields {
                                    self.expr(&f.ty, false);
                                }
                            }
                        }
                    }
                }
                DeclKind::Trait(t) => {
                    for c in &t.context {
                        self.expr(c, false);
                    }
                    for p in &t.params {
                        if let Some(ty) = &p.ty {
                            self.expr(ty, false);
                        }
                    }
                    self.decls(&t.items, true);
                }
                DeclKind::Effect(e) => {
                    for p in &e.params {
                        if let Some(ty) = &p.ty {
                            self.expr(ty, false);
                        }
                    }
                    self.decls(&e.ops, true);
                }
                DeclKind::Impl(i) => {
                    for v in &i.binders {
                        if let Some(k) = &v.kind {
                            self.expr(k, false);
                        }
                    }
                    for c in &i.context {
                        self.expr(c, false);
                    }
                    self.expr(&i.head, false);
                    self.decls(&i.items, true);
                }
            }
        }
    }

    // ---- expressions ----

    /// Visits `e` and what is inside it. `checked`: `e` is checked against
    /// a type that is known where `e` is (see the module docs).
    fn expr(&mut self, e: &'a Expr, checked: bool) {
        if stack::exhausted() {
            return;
        }
        if self.is_source(e.span) {
            self.parens(e);
            match &e.kind {
                ExprKind::If(c, t, u) => self.if_rules(e, c, t, u),
                ExprKind::Do(ss) => self.redundant_do(e, ss, checked),
                ExprKind::Subset(_, _, _, p) => self.trivial_refinement(p),
                _ => {}
            }
        }
        match &e.kind {
            ExprKind::If(c, t, u) => {
                self.expr(c, false);
                self.expr(t, checked);
                self.expr(u, checked);
            }
            ExprKind::Case(s, alts) => {
                self.expr(s, false);
                for a in alts {
                    self.expr(&a.rhs, checked);
                }
            }
            ExprKind::Let(bs, body) => {
                self.lets(bs);
                self.expr(body, checked);
            }
            ExprKind::Do(ss) => self.stmts(ss, checked),
            _ => children(e, &mut |c| self.expr(c, false)),
        }
    }

    fn lets(&mut self, bs: &'a [LetBind]) {
        for b in bs {
            if let Some(t) = &b.ty {
                self.expr(t, false);
            }
            self.expr(&b.rhs, false);
        }
    }

    /// The statements of a `do` block. A block of one expression is that
    /// expression, which is checked where the block is.
    fn stmts(&mut self, ss: &'a [Stmt], checked: bool) {
        if let [Stmt::Expr(x)] = ss {
            self.expr(x, checked);
            return;
        }
        for s in ss {
            match s {
                Stmt::Bind(_, _, x) | Stmt::Expr(x) | Stmt::Try(_, x, _) => self.expr(x, false),
                Stmt::Let(bs) => self.lets(bs),
                Stmt::BindPat(_, x, alts) => {
                    self.expr(x, false);
                    for a in alts {
                        self.expr(&a.rhs, false);
                    }
                }
            }
        }
    }

    // ---- unreachable-branch (W1405) ----

    /// An `if` whose condition is the literal `True` or `False`, or whose
    /// two branches are the same expression. No fix: the branch that does
    /// not run may be what fixes a type that the other leaves open, and
    /// dropping the condition drops a use (of a linear value).
    fn if_rules(&mut self, e: &Expr, c: &Expr, t: &Expr, u: &Expr) {
        let Some(i) = self.t.index_at(e.span.start) else {
            return;
        };
        let kw = self.t.toks[i].span;
        if !matches!(self.t.toks[i].tok, Tok::Kw(Kw::If)) || !self.is_source(c.span) {
            return;
        }
        if let Some(v) = self.bool_lit(c) {
            let (dead, name, which) = if v {
                (u, "True", "the other branch (`else`)")
            } else {
                (t, "False", "the first branch")
            };
            let mut d = Diagnostic::warning(format!(
                "the condition is always `{name}`, so {which} never runs"
            ))
            .with_label(c.span, format!("always `{name}`"));
            if self.is_source(dead.span) {
                d = d.with_secondary(dead.span, "never runs");
            }
            d = d.with_help("keep the branch that runs, or compute the condition");
            self.push(&UNREACHABLE_BRANCH, d);
            return;
        }
        // The condition is a variable that the branches may be refined
        // by (a proof on each side): leave it.
        if matches!(
            c.kind,
            ExprKind::Var(_) | ExprKind::Hole(_) | ExprKind::Wildcard
        ) || std::mem::discriminant(&t.kind) != std::mem::discriminant(&u.kind)
        {
            return;
        }
        if structure_compact::<Expr>(t) != structure_compact::<Expr>(u) || has_hole(t) {
            return;
        }
        let d = Diagnostic::warning("both branches of this `if` are the same expression")
            .with_label(kw, "the condition decides nothing")
            .with_secondary(t.span, "this branch")
            .with_secondary(u.span, "and this one")
            .with_help("replace the `if` by one of its branches");
        self.push(&UNREACHABLE_BRANCH, d);
    }

    // ---- trivial-contract (W1406) ----

    /// `refined(x : A | True)`, `{x : A | True}`: no fix (the binder `x`
    /// may be named elsewhere).
    fn trivial_refinement(&mut self, pred: &Expr) {
        let Some(i) = self.t.index_at(pred.span.start) else {
            return;
        };
        // The predicate of a refinement type follows a `|`; those of
        // `requires` and `invariant` do not.
        if i == 0 || !matches!(self.t.toks[i - 1].tok, Tok::Bar) || !self.is_true(pred) {
            return;
        }
        let d = Diagnostic::warning("the refinement `| True` restricts nothing")
            .with_label(pred.span, "always satisfied")
            .with_help("write the type without the refinement");
        self.push(&TRIVIAL_CONTRACT, d);
    }

    /// The `requires` clause whose predicate is `pred`: `requires p` in
    /// the legacy syntax, `requires (p)` in the v2 syntax.
    fn requires_of(&self, pred: &'a Expr) -> Option<Req<'a>> {
        if !self.is_source(pred.span) {
            return None;
        }
        let toks = self.t.toks;
        let i = self.t.index_at(pred.span.start)?;
        if i == 0 {
            return None;
        }
        match &toks[i - 1].tok {
            Tok::Kw(Kw::Requires) => Some(Req {
                kw: i - 1,
                end: pred.span.end,
                pred,
            }),
            Tok::LParen if i >= 2 && matches!(toks[i - 2].tok, Tok::Kw(Kw::Requires)) => {
                let c = self.t.close[i - 1];
                if c == usize::MAX || c == 0 || toks[c - 1].span.end != pred.span.end {
                    return None;
                }
                Some(Req {
                    kw: i - 2,
                    end: toks[c].span.end,
                    pred,
                })
            }
            _ => None,
        }
    }

    fn find_requires(&self, e: &'a Expr, out: &mut Vec<Req<'a>>) {
        if stack::exhausted() {
            return;
        }
        if let ExprKind::Subset(_, _, _, pred) = &e.kind
            && let Some(r) = self.requires_of(pred)
        {
            out.push(r);
        }
        children(e, &mut |c| self.find_requires(c, out));
    }

    /// The parameters of the signature `ty` that are written
    /// `refined(x : A | p)` (v2), and the names that its binders bind, in
    /// order.
    fn param_refinements(&self, ty: &'a Expr) -> (Vec<ParamRefinement<'a>>, Vec<&'a str>) {
        let mut spine: Vec<&'a str> = Vec::new();
        let mut refs = Vec::new();
        let mut e = ty;
        while let ExprKind::Pi {
            names, dom, cod, ..
        } = &e.kind
        {
            for (n, _) in names {
                spine.push(n.as_str());
            }
            if let [(n, _)] = names.as_slice()
                && let ExprKind::Subset(x, _, _, pred) = &dom.kind
                && x == n
                && x.as_str() != UNIT_VAR
                && self
                    .t
                    .index_at(dom.span.start)
                    .is_some_and(|k| matches!(self.t.toks[k].tok, Tok::Kw(Kw::Refined)))
            {
                refs.push(ParamRefinement {
                    name: n.as_str(),
                    key: structure_compact::<Expr>(pred),
                    pred,
                    at: spine.len() - 1,
                });
            }
            e = cod.as_ref();
        }
        (refs, spine)
    }

    /// Whether the predicate of `p` means the same where a `requires`
    /// is: each name of it that the signature binds is bound once, no later
    /// than `p`'s own parameter.
    fn names_ok(&self, p: &ParamRefinement, spine: &[&str]) -> bool {
        let mut names: HashSet<&str> = HashSet::new();
        names_in(p.pred, &mut names);
        names.iter().all(|n| {
            let hits: Vec<usize> = spine
                .iter()
                .enumerate()
                .filter_map(|(i, s)| (*s == *n).then_some(i))
                .collect();
            hits.len() <= 1 && hits.iter().all(|&i| i <= p.at)
        })
    }

    /// The fix that deletes the clause at `span`.
    fn drop_clause(&self, d: Diagnostic, span: Span) -> Diagnostic {
        let (s, e) = clean_delete(self.src, span.start as usize, span.end as usize);
        d.with_suggestion(Span::new(self.file, s as u32, e as u32), "")
    }

    /// The `requires` clauses of the signature `ty`: `requires (True)`
    /// and a clause that repeats an earlier one are deleted (the clause
    /// adds nothing the callers must prove, nor anything the body may
    /// assume); one that repeats the refinement of a parameter is only
    /// reported.
    fn contracts(&mut self, ty: &'a Expr) {
        let mut reqs: Vec<Req<'a>> = Vec::new();
        self.find_requires(ty, &mut reqs);
        if reqs.is_empty() {
            return;
        }
        reqs.sort_by_key(|r| r.kw);
        reqs.dedup_by_key(|r| r.kw);
        let (prefs, spine) = if self.syntax == Syntax::V2 {
            self.param_refinements(ty)
        } else {
            (Vec::new(), Vec::new())
        };
        let toks = self.t.toks;
        let mut seen: Vec<String> = Vec::new();
        for r in &reqs {
            let span = Span::new(self.file, toks[r.kw].span.start, r.end);
            let key = structure_compact::<Expr>(r.pred);
            let found = if self.is_true(r.pred) {
                let d = Diagnostic::warning("a `requires` of `True` asks for nothing")
                    .with_label(span, "always satisfied")
                    .with_help("remove it");
                Some(self.drop_clause(d, span))
            } else if seen.contains(&key) {
                let d = Diagnostic::warning("this `requires` repeats an earlier one")
                    .with_label(span, "the same condition again")
                    .with_help("remove it");
                Some(self.drop_clause(d, span))
            } else {
                prefs
                    .iter()
                    .find(|p| p.key == key && self.names_ok(p, &spine))
                    .map(|p| {
                        Diagnostic::warning(format!(
                            "this `requires` repeats the refinement of `{}`",
                            p.name
                        ))
                        .with_label(span, "already required by the parameter")
                        .with_secondary(p.pred.span, "the refinement")
                        .with_help("remove the `requires`, or the refinement")
                    })
            };
            if let Some(d) = found {
                self.push(&TRIVIAL_CONTRACT, d);
            }
            seen.push(key);
        }
    }

    // ---- unneeded-parens (W1407) ----

    /// Whether the tokens strictly between `a` and `b` (the parentheses of
    /// an expression of kind `kind`) are exactly that atom.
    fn atom_inside(&self, kind: &ExprKind, a: usize, b: usize) -> bool {
        let toks = self.t.toks;
        let one = b == a + 2;
        let first = &toks[a + 1].tok;
        match kind {
            ExprKind::Var(q) => {
                one && matches!(
                    first,
                    Tok::LIdent(m, n) | Tok::UIdent(m, n) if *m == q.module && *n == q.name
                )
            }
            ExprKind::Lit(_) => {
                one && matches!(
                    first,
                    Tok::Int(_) | Tok::Float(_) | Tok::Char(_) | Tok::Str(_)
                )
            }
            ExprKind::Hole(_) => one && matches!(first, Tok::Hole(_)),
            ExprKind::Wildcard => one && matches!(first, Tok::Underscore),
            ExprKind::Type | ExprKind::LType => {
                one && matches!(
                    first,
                    Tok::UIdent(m, n) if m.is_empty() && (n.as_str() == "Type" || n.as_str() == "LType")
                )
            }
            ExprKind::List(_) => {
                b > a + 2 && matches!(first, Tok::LBracket) && self.one_bracket_group(a + 1, b - 1)
            }
            _ => false,
        }
    }

    /// Whether the `[` at `l` closes at `r`.
    fn one_bracket_group(&self, l: usize, r: usize) -> bool {
        let mut depth = 0usize;
        for k in l..=r {
            match &self.t.toks[k].tok {
                Tok::LBracket => depth += 1,
                Tok::RBracket => {
                    let Some(d) = depth.checked_sub(1) else {
                        return false;
                    };
                    depth = d;
                    if depth == 0 {
                        return k == r;
                    }
                }
                _ => {}
            }
        }
        false
    }

    /// `e` is written with parentheses (it has the span of the pair): they
    /// are reported when they are around an atom (a variable, a literal, a
    /// constructor without arguments, a list …) or around another pair of
    /// parentheses. The pair of an operator `(+)`, a section, the unit, a
    /// tuple, an annotation and a negative literal is its own syntax; the
    /// parentheses that a form asks for (`requires (p)`, `if (c)`, the
    /// parameters of a `fn`) are not in an expression, so they are never
    /// reached.
    fn parens(&mut self, e: &Expr) {
        let toks = self.t.toks;
        let Some(i) = self.t.index_at(e.span.start) else {
            return;
        };
        if !matches!(toks[i].tok, Tok::LParen) {
            return;
        }
        let j = self.t.close[i];
        if j == usize::MAX || toks[j].span.end != e.span.end {
            return;
        }
        // The pairs, from the outer one in: each is the only thing inside
        // the one before it.
        let mut pairs = vec![(i, j)];
        while let Some(&(a, b)) = pairs.last() {
            let n = a + 1;
            if n < b && matches!(toks[n].tok, Tok::LParen) && self.t.close[n] == b - 1 {
                pairs.push((n, b - 1));
            } else {
                break;
            }
        }
        let Some(&(a, b)) = pairs.last() else {
            return;
        };
        let atom = self.atom_inside(&e.kind, a, b);
        let remove: &[(usize, usize)] = if atom {
            &pairs
        } else if pairs.len() >= 2 {
            &pairs[..pairs.len() - 1]
        } else {
            return;
        };
        // Where the text is glued to a neighbor, taking the parentheses
        // out would join two tokens (`f(x)`, `(x).y`); and `((x : A)) ->`
        // would become a binder.
        if i > 0 {
            let p = &toks[i - 1];
            let opener = matches!(
                p.tok,
                Tok::LParen | Tok::LBracket | Tok::LBrace | Tok::Comma | Tok::Semi
            );
            if p.span.end == toks[i].span.start && !opener {
                return;
            }
        }
        if let Some(n) = toks.get(j + 1) {
            let closer = matches!(
                n.tok,
                Tok::RParen | Tok::RBracket | Tok::RBrace | Tok::Comma | Tok::Semi | Tok::Eof
            );
            let glued = n.span.start == toks[j].span.end;
            if (glued && !closer) || matches!(n.tok, Tok::Arrow | Tok::FatArrow | Tok::Colon) {
                return;
            }
        }
        // One line only: the layout of the legacy syntax reads the lines.
        let one_line = self
            .src
            .get(e.span.start as usize..e.span.end as usize)
            .is_some_and(|t| !t.contains('\n'));
        if !one_line {
            return;
        }
        let message = if atom {
            "these parentheses are unneeded"
        } else {
            "double parentheses"
        };
        let mut d = Diagnostic::warning(message)
            .with_label(e.span, "the parentheses can be removed")
            .with_help("remove the parentheses");
        // A comment between the tokens would go with the edit.
        let has_comment = self
            .comments
            .iter()
            .any(|c| c.span.start < e.span.end && e.span.start < c.span.end);
        if !has_comment {
            for &(a, b) in remove {
                let open = Span::new(self.file, toks[a].span.start, toks[a + 1].span.start);
                let close = Span::new(self.file, toks[b - 1].span.end, toks[b].span.end);
                d = d.with_suggestion(open, "").with_suggestion(close, "");
            }
        }
        self.push(&UNNEEDED_PARENS, d);
    }

    // ---- redundant-do (W1408) ----

    /// `do { e }` (or `do e`) where the block is checked against a known
    /// type: `e` is checked against the same type without the `do`. The fix
    /// deletes the keyword, so that `do { e }` is the block `{ e }` of the
    /// v2 syntax; the legacy syntax is fixed for a layout block only.
    fn redundant_do(&mut self, e: &Expr, ss: &[Stmt], checked: bool) {
        if !checked || !matches!(ss, [Stmt::Expr(_)]) {
            return;
        }
        let Some(d) = self.t.index_at(e.span.start) else {
            return;
        };
        if !matches!(self.t.toks[d].tok, Tok::Kw(Kw::Do)) {
            return;
        }
        let kw = self.t.toks[d].span;
        let mut diag = Diagnostic::warning("this `do` block has a single expression")
            .with_label(kw, "the `do` changes nothing")
            .with_help("remove `do`: the expression alone has the same type");
        if let Some(edit) = self.do_edit(d) {
            diag = diag.with_suggestion(edit, "");
        }
        self.push(&REDUNDANT_DO, diag);
    }

    /// The bytes that the fix of the `do` token `d` deletes.
    fn do_edit(&self, d: usize) -> Option<Span> {
        let toks = self.t.toks;
        let kw = toks[d].span;
        let next = toks.get(d + 1)?;
        let (s, e) = (kw.start as usize, kw.end as usize);
        match self.syntax {
            Syntax::V2 => {
                if !matches!(next.tok, Tok::LBrace) {
                    return None;
                }
                let gap = self.src.get(e..next.span.start as usize)?;
                gap.chars()
                    .all(char::is_whitespace)
                    .then(|| Span::new(self.file, kw.start, next.span.start))
            }
            Syntax::Legacy => {
                // `do { … }` is not the expression alone.
                if matches!(next.tok, Tok::LBrace) {
                    return None;
                }
                let bytes = self.src.as_bytes();
                let mut k = e;
                while k < bytes.len() && matches!(bytes[k], b' ' | b'\t') {
                    k += 1;
                }
                let at_end = k >= bytes.len()
                    || matches!(bytes[k], b'\n' | b'\r')
                    || self.src[k..].starts_with("--");
                if at_end {
                    // `f = do` and the expression on the next line.
                    let mut b = s;
                    while b > 0 && matches!(bytes[b - 1], b' ' | b'\t') {
                        b -= 1;
                    }
                    Some(Span::new(self.file, b as u32, kw.end))
                } else {
                    Some(Span::new(self.file, kw.start, k as u32))
                }
            }
        }
    }
}
