//! The names of a document: where each is defined and where it is used,
//! found in the resolved program of the analysis (docs/design/cirkalang/
//! lsp.md section 8). Hover and definition read it.
//!
//! The resolved program gives every use of a global (`ExprKind::Global`,
//! a constructor in a pattern) with its place. A local variable is
//! resolved by name only, so the walk here keeps the scopes the resolver
//! keeps (a clause's patterns, a lambda, a `let`, a `do` binding, a
//! `match` arm, a binder of a `Pi`) and links each use to its binder.
//!
//! Only places that read as the name are kept: a place whose text is not
//! the name (code that the resolver made up, such as the methods of a
//! derived instance, which carry the place of the declaration) gives no
//! occurrence. A use that the walk cannot link to a binder gives none
//! either: no answer is better than a wrong one.

use crate::analysis::Report;
use cirka_diagnostics::{FileId, Span};
use cirkalang_resolve::rast::{self, Expr, ExprKind, GName, Item, Pat, PatKind, Stmt};
use std::collections::HashMap;

/// The deepest nesting of expressions the walk follows.
const MAX_DEPTH: usize = 2000;

/// A scope entry whose binder has no place of its own (a name that the
/// resolver binds implicitly): a use of it is not linked.
const NONE: usize = usize::MAX;

/// What a name refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// A top-level name: a function, constructor, type, trait, primitive.
    Global(GName),
    /// A local variable: an index into [`Index::binders`].
    Local(usize),
}

/// A name of the document: where it is (byte offsets), what it refers to,
/// and whether it is the definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occ {
    pub start: usize,
    pub end: usize,
    pub target: Target,
    pub def: bool,
}

/// A local variable written in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binder {
    /// The place of its name (or of its pattern).
    pub span: Span,
    pub name: String,
    /// The type as it is written, when it is: a parameter's, an
    /// annotated `let`'s or lambda's.
    pub ty_src: Option<Span>,
}

/// The names of one document.
#[derive(Debug, Default)]
pub struct Index {
    pub occs: Vec<Occ>,
    pub binders: Vec<Binder>,
}

impl Index {
    /// The names of the document of `report` (empty when it did not
    /// resolve).
    pub fn build(report: &Report) -> Index {
        let Some(program) = report.front.program.as_ref() else {
            return Index::default();
        };
        let Some(file) = report.sm.get(report.file) else {
            return Index::default();
        };
        let mut w = Walker {
            text: &file.text,
            file: report.file,
            program,
            occs: Vec::new(),
            binders: Vec::new(),
            by_span: HashMap::new(),
            scope: Vec::new(),
            depth: 0,
        };
        for m in program.modules.iter().filter(|m| m.file == report.file) {
            for item in &m.items {
                w.item(item);
            }
        }
        w.definitions();
        w.finish()
    }

    /// The name at the byte offset `off`: the one the offset is inside
    /// of, else the one that ends there (the cursor after a name); the
    /// shortest of those.
    pub fn at(&self, off: usize) -> Option<&Occ> {
        self.occs
            .iter()
            .filter(|o| o.start < o.end && o.start <= off && off <= o.end)
            .min_by_key(|o| (off == o.end, o.end - o.start))
    }
}

/// The text of `span` in the document of `report`.
pub fn slice(report: &Report, span: Span) -> Option<&str> {
    if span.file != report.file || span.is_dummy() {
        return None;
    }
    let f = report.sm.get(span.file)?;
    f.text.get(span.start as usize..span.end as usize)
}

/// `span`, narrowed to the name `name` that its text starts with (the
/// place of a constructor is the whole declaration `C a b`): `span`
/// itself when it does not.
pub fn name_span(report: &Report, span: Span, name: &str) -> Span {
    let Some(f) = report.sm.get(span.file) else {
        return span;
    };
    if span.is_dummy() {
        return span;
    }
    let Some(s) = f.text.get(span.start as usize..span.end as usize) else {
        return span;
    };
    match prefix_len(s, name) {
        Some(n) => Span::new(span.file, span.start, span.start + n as u32),
        None => span,
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

fn is_symbol_char(c: char) -> bool {
    "!#$%&*+./<=>?@\\^|-~:".contains(c)
}

/// The length of `name` when `s` starts with it as a whole name (not as
/// the start of a longer one).
pub(crate) fn prefix_len(s: &str, name: &str) -> Option<usize> {
    let rest = s.strip_prefix(name)?;
    if name.is_empty() {
        return None;
    }
    let last = name.chars().next_back()?;
    let next = rest.chars().next();
    let joined = match next {
        None => false,
        Some(c) if is_ident_char(last) => is_ident_char(c),
        Some(c) => is_symbol_char(c),
    };
    (!joined).then_some(name.len())
}

/// Whether `s` is the use of `name`: the name, qualified (`M.name`), in
/// parentheses or in backticks.
fn is_use_of(s: &str, name: &str) -> bool {
    let inner = s.trim_matches(|c| matches!(c, '(' | ')' | '`'));
    if inner == name {
        return true;
    }
    inner
        .strip_suffix(name)
        .is_some_and(|before| before.ends_with('.') && before.len() > 1)
}

struct Walker<'a> {
    text: &'a str,
    file: FileId,
    program: &'a rast::Program,
    occs: Vec<Occ>,
    binders: Vec<Binder>,
    /// The binder written at each place.
    by_span: HashMap<(u32, u32), usize>,
    /// The names in scope, with their binders ([`NONE`] for none).
    scope: Vec<(String, usize)>,
    depth: usize,
}

impl<'a> Walker<'a> {
    fn slice(&self, span: Span) -> Option<&'a str> {
        if span.file != self.file || span.is_dummy() {
            return None;
        }
        let text: &'a str = self.text;
        text.get(span.start as usize..span.end as usize)
    }

    fn finish(mut self) -> Index {
        self.occs.sort_by_key(|o| (o.start, o.end));
        self.occs.dedup_by(|later, earlier| {
            let same = later.start == earlier.start
                && later.end == earlier.end
                && later.target == earlier.target;
            if same {
                earlier.def |= later.def;
            }
            same
        });
        Index {
            occs: self.occs,
            binders: self.binders,
        }
    }

    /// The definitions of the globals of the document.
    fn definitions(&mut self) {
        let program: &'a rast::Program = self.program;
        for (i, info) in program.globals.iter().enumerate() {
            if info.span.file != self.file || info.span.is_dummy() || info.name.contains('$') {
                continue;
            }
            let Some(s) = self.slice(info.span) else {
                continue;
            };
            let Some(len) = prefix_len(s, &info.name) else {
                continue;
            };
            let start = info.span.start as usize;
            self.occs.push(Occ {
                start,
                end: start + len,
                target: Target::Global(GName(i as u32)),
                def: true,
            });
        }
    }

    /// The use of the global `g` at `span`; `prefix`: the place starts
    /// with the name (a constructor pattern `C x y`).
    fn global_use(&mut self, g: GName, span: Span, prefix: bool) {
        let program: &'a rast::Program = self.program;
        let Some(info) = program.globals.get(g.0 as usize) else {
            return;
        };
        if info.name.contains('$') {
            return;
        }
        let Some(s) = self.slice(span) else {
            return;
        };
        let start = span.start as usize;
        let end = if prefix {
            match prefix_len(s, &info.name) {
                Some(n) => start + n,
                None => return,
            }
        } else if is_use_of(s, &info.name) {
            span.end as usize
        } else {
            return;
        };
        self.occs.push(Occ {
            start,
            end,
            target: Target::Global(g),
            def: false,
        });
    }

    fn local_use(&mut self, name: &str, span: Span) {
        let Some(&(_, i)) = self.scope.iter().rev().find(|(n, _)| n == name) else {
            return;
        };
        if i == NONE || self.slice(span) != Some(name) {
            return;
        }
        self.occs.push(Occ {
            start: span.start as usize,
            end: span.end as usize,
            target: Target::Local(i),
            def: false,
        });
    }

    /// A binder of `name` written at `span`; [`NONE`] when the place does
    /// not read as the name.
    fn bind(&mut self, name: &str, span: Span, ty_src: Option<Span>) -> usize {
        if self.slice(span) != Some(name) {
            return NONE;
        }
        let key = (span.start, span.end);
        if let Some(&i) = self.by_span.get(&key) {
            if self.binders[i].ty_src.is_none() {
                self.binders[i].ty_src = ty_src;
            }
            return i;
        }
        let i = self.binders.len();
        self.binders.push(Binder {
            span,
            name: name.to_string(),
            ty_src,
        });
        self.by_span.insert(key, i);
        self.occs.push(Occ {
            start: span.start as usize,
            end: span.end as usize,
            target: Target::Local(i),
            def: true,
        });
        i
    }

    fn bind_in_scope(&mut self, name: &str, span: Span, ty_src: Option<Span>) {
        let i = self.bind(name, span, ty_src);
        self.scope.push((name.to_string(), i));
    }

    fn item(&mut self, it: &Item) {
        match it {
            Item::Def(d) => {
                self.expr(&d.sig);
                let doms = explicit_domains(&d.sig);
                for c in &d.clauses {
                    self.clause_head(d.name, c.span);
                    self.clause(c, &doms);
                }
            }
            Item::Data(d) => self.data(d),
            Item::Prim(_, t) => self.expr(t),
            Item::Extern(f) => self.expr(&f.ty),
            Item::CRecord(_) => {}
            Item::Trait(t) => {
                // The parameters are bound where the dictionary type is.
                let base = self.scope.len();
                for p in &t.params {
                    self.scope.push((p.clone(), NONE));
                }
                for m in &t.methods {
                    if let Some((_, cs)) = &m.default {
                        for c in cs {
                            self.clause(c, &[]);
                        }
                    }
                }
                self.scope.truncate(base);
            }
            Item::Impl(i) => {
                let base = self.scope.len();
                for v in &i.vars {
                    if let Some(k) = &v.kind {
                        self.expr(k);
                    }
                    self.bind_in_scope(&v.name, v.span, v.kind.as_ref().map(|k| k.span));
                }
                for c in &i.context {
                    self.expr(c);
                }
                self.expr(&i.head);
                for m in &i.methods {
                    for c in &m.clauses {
                        self.clause(c, &[]);
                    }
                }
                self.scope.truncate(base);
            }
        }
    }

    /// The name of the function at the start of a clause, in the syntax
    /// that writes each clause with it (`twice n = …`): a place of the
    /// definition as the signature's name is.
    fn clause_head(&mut self, g: GName, span: Span) {
        let program: &'a rast::Program = self.program;
        let Some(info) = program.globals.get(g.0 as usize) else {
            return;
        };
        if info.name.contains('$') {
            return;
        }
        let Some(len) = self.slice(span).and_then(|s| prefix_len(s, &info.name)) else {
            return;
        };
        let start = span.start as usize;
        self.occs.push(Occ {
            start,
            end: start + len,
            target: Target::Global(g),
            def: true,
        });
    }

    fn data(&mut self, d: &rast::Data) {
        let base = self.scope.len();
        for p in &d.params {
            if let Some(t) = &p.ty {
                self.expr(t);
            }
            self.bind_in_scope(&p.name, p.span, p.ty.as_ref().map(|t| t.span));
        }
        if let Some(s) = &d.sig {
            self.expr(s);
        }
        for c in &d.cons {
            match &c.body {
                rast::ConBody::Sig(e) => self.expr(e),
                rast::ConBody::Fields(es) => {
                    for e in es {
                        self.expr(e);
                    }
                }
            }
        }
        self.scope.truncate(base);
    }

    /// A clause: its patterns bind the names of its right-hand side. A
    /// variable pattern at the place of an explicit parameter of the
    /// signature has that parameter's written type (`doms`).
    fn clause(&mut self, c: &rast::Clause, doms: &[Span]) {
        let base = self.scope.len();
        let mut bound = Vec::new();
        for (k, p) in c.pats.iter().enumerate() {
            self.pat(p, &mut bound);
            if let (PatKind::Var(_), Some(&dom), Some(&(_, i))) =
                (&p.kind, doms.get(k), bound.last())
                && i != NONE
                && self.binders[i].ty_src.is_none()
            {
                self.binders[i].ty_src = Some(dom);
            }
        }
        self.scope.extend(bound);
        self.expr(&c.rhs);
        if let Some(m) = &c.measure {
            self.expr(m);
        }
        self.scope.truncate(base);
    }

    fn pat(&mut self, p: &Pat, bound: &mut Vec<(String, usize)>) {
        match &p.kind {
            PatKind::Var(n) => {
                let i = self.bind(n, p.span, None);
                bound.push((n.clone(), i));
            }
            PatKind::Con(g, ps) => {
                self.global_use(*g, p.span, true);
                for q in ps {
                    self.pat(q, bound);
                }
            }
            PatKind::Tuple(ps) | PatKind::List(ps) => {
                for q in ps {
                    self.pat(q, bound);
                }
            }
            PatKind::Wild | PatKind::Lit(..) | PatKind::Unit => {}
        }
    }

    fn alts(&mut self, alts: &[rast::Alt]) {
        for a in alts {
            let base = self.scope.len();
            let mut bound = Vec::new();
            self.pat(&a.pat, &mut bound);
            self.scope.extend(bound);
            self.expr(&a.rhs);
            self.scope.truncate(base);
        }
    }

    /// The bindings of a `let`, in order: each sees the ones before it.
    fn let_binds(&mut self, bs: &[rast::LetBind]) {
        for b in bs {
            if let Some(t) = &b.ty {
                self.expr(t);
            }
            self.expr(&b.rhs);
            self.bind_in_scope(&b.name, b.span, b.ty.as_ref().map(|t| t.span));
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        self.expr_inner(e);
        self.depth -= 1;
    }

    fn expr_inner(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Local(n) => self.local_use(n, e.span),
            ExprKind::Global(g) => self.global_use(*g, e.span, false),
            ExprKind::Lit(_)
            | ExprKind::Hole(_)
            | ExprKind::Wildcard
            | ExprKind::Type
            | ExprKind::LType
            | ExprKind::Unit => {}
            ExprKind::App(a, b) | ExprKind::Ann(a, b) | ExprKind::Rewrite(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Lam(bs, body) => {
                let base = self.scope.len();
                for b in bs {
                    if let Some(t) = &b.ty {
                        self.expr(t);
                    }
                    if let Some(n) = &b.name {
                        self.bind_in_scope(n, b.span, b.ty.as_ref().map(|t| t.span));
                    }
                }
                self.expr(body);
                self.scope.truncate(base);
            }
            ExprKind::Let(bs, body) => {
                let base = self.scope.len();
                self.let_binds(bs);
                self.expr(body);
                self.scope.truncate(base);
            }
            ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
                self.expr(s);
                self.alts(alts);
            }
            ExprKind::If(c, t, f) => {
                self.expr(c);
                self.expr(t);
                self.expr(f);
            }
            ExprKind::Do(stmts) => {
                let base = self.scope.len();
                for s in stmts {
                    match s {
                        Stmt::Bind(x, sp, e) => {
                            self.expr(e);
                            self.bind_in_scope(x, *sp, None);
                        }
                        Stmt::Let(bs) => self.let_binds(bs),
                        Stmt::Expr(e) => self.expr(e),
                        Stmt::Try(x, e, _) => {
                            self.expr(e);
                            if let Some((x, sp)) = x {
                                self.bind_in_scope(x, *sp, None);
                            }
                        }
                    }
                }
                self.scope.truncate(base);
            }
            ExprKind::Pi {
                name,
                name_span,
                dom,
                cod,
                ..
            } => {
                self.expr(dom);
                let base = self.scope.len();
                if let Some(n) = name {
                    self.bind_in_scope(n, *name_span, Some(dom.span));
                }
                self.expr(cod);
                self.scope.truncate(base);
            }
            ExprKind::Tuple(xs) | ExprKind::List(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
        }
    }
}

/// The domains of the explicit parameters of a signature, in order.
fn explicit_domains(sig: &Expr) -> Vec<Span> {
    let mut out = Vec::new();
    let mut e = sig;
    while let ExprKind::Pi {
        implicit, dom, cod, ..
    } = &e.kind
    {
        if !*implicit {
            out.push(dom.span);
        }
        e = cod;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_whole_name() {
        assert_eq!(prefix_len("Cons x xs", "Cons"), Some(4));
        assert_eq!(prefix_len("Cons", "Cons"), Some(4));
        assert_eq!(prefix_len("Consx", "Cons"), None);
        assert_eq!(prefix_len("x :: xs", "::"), None);
        assert_eq!(prefix_len(":: xs", "::"), Some(2));
        assert_eq!(prefix_len("++ b", "+"), None);
        assert_eq!(prefix_len("+ b", "+"), Some(1));
        assert_eq!(prefix_len("A", ""), None);
    }

    #[test]
    fn a_use_reads_as_the_name() {
        assert!(is_use_of("map", "map"));
        assert!(is_use_of("List.map", "map"));
        assert!(is_use_of("(+)", "+"));
        assert!(is_use_of("`div`", "div"));
        assert!(!is_use_of("xmap", "map"));
        assert!(!is_use_of("map x", "map"));
        assert!(!is_use_of(".map", "map"));
    }
}
