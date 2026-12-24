//! One walk over the resolved items of the module being linted: its local
//! variables with their uses and the variables they hide, and the globals
//! it uses.
//!
//! The scopes are those of name resolution (`cirkalang-resolve`): the
//! variables of a pattern are seen by its alternative or clause, a `let`
//! by the bindings after it and its body, a statement of a `do` block by
//! the statements after it, a lambda's parameter by the parameters after
//! it and its body, the variable of a function type by its codomain. A use
//! marks every variable of its name in scope, not only the innermost one:
//! when the scopes here were narrower or wider than those of resolution,
//! the linter would miss a warning, never report a used variable.

use cirka_diagnostics::stack;
use cirka_diagnostics::{FileId, Span};
use cirkalang_resolve::rast::Mult;
use cirkalang_resolve::rast::{
    Alt, Clause, ConBody, Expr, ExprKind, GName, Item, LetBind, Module, Origin, Pat, PatKind,
    Program, Stmt,
};
use std::collections::{HashMap, HashSet};

/// What binds a local variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinderKind {
    /// `let x = e`.
    Let,
    /// `x <- e` and `x <- e?` in a `do` block.
    Bind,
    /// A variable of a pattern: of a clause (a parameter) or an
    /// alternative.
    Pattern,
    /// A parameter of a lambda written with `\`.
    Lambda,
    /// What the linter never reports: the variable of a function type or
    /// a refinement, the parameters of `let f x = e` and of `ensures`, and
    /// the variables that name resolution makes.
    Other,
}

#[derive(Clone, Debug)]
pub(crate) struct Binder {
    pub name: String,
    pub span: Span,
    pub kind: BinderKind,
    /// Written in the source under this name at `span` (not generated),
    /// in a declaration of the source, and not starting with `_`.
    pub reportable: bool,
    pub used: bool,
    /// Declared with multiplicity 0 (`erased`, `0`): it has no use at run
    /// time by design (a capability, a proof), so it is never reported as
    /// unused.
    pub erased: bool,
}

/// A reportable variable that hides an earlier reportable one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shadow {
    pub binder: usize,
    pub earlier: usize,
}

/// What the walk found.
#[derive(Debug, Default)]
pub(crate) struct Walk {
    pub binders: Vec<Binder>,
    pub shadows: Vec<Shadow>,
    /// Every global that the module uses.
    pub globals: HashSet<GName>,
    /// The globals that the module uses outside their own definitions.
    pub used_elsewhere: HashSet<GName>,
    /// The names of every local and global that the module uses: a
    /// variable is renamed only to a name that no use can mean.
    pub names: HashSet<String>,
    /// The walk stopped at the stack budget: it may have missed uses.
    pub truncated: bool,
}

/// Walks the items of `module` (of `program`), whose source is `src` in
/// `file`.
pub(crate) fn walk(program: &Program, module: &Module, src: &str, file: FileId) -> Walk {
    let global_spans = program
        .globals
        .iter()
        .filter(|g| g.span.file == file)
        .map(|g| g.span)
        .collect();
    let mut w = Walker {
        src,
        file,
        program,
        global_spans,
        out: Walk::default(),
        scope: Vec::new(),
        current: None,
        reporting: false,
        sig_locals: HashSet::new(),
        origins: HashMap::new(),
        lam_context: None,
        erased_cols: Vec::new(),
        con_fields: HashMap::new(),
    };
    for it in &module.items {
        w.item(it);
    }
    w.out
}

/// Calls `f` with the name of every local that `e` uses (also under a
/// binder of the same name). False when the stack budget stopped it
/// before the end.
pub(crate) fn each_local(e: &Expr, f: &mut dyn FnMut(&str)) -> bool {
    if stack::exhausted() {
        return false;
    }
    match &e.kind {
        ExprKind::Local(x) => {
            f(x);
            true
        }
        ExprKind::Global(_)
        | ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => true,
        ExprKind::App(a, b) | ExprKind::Ann(a, b) | ExprKind::Rewrite(a, b) => {
            each_local(a, f) && each_local(b, f)
        }
        ExprKind::Lam(bs, body) => {
            bs.iter()
                .filter_map(|b| b.ty.as_ref())
                .all(|t| each_local(t, f))
                && each_local(body, f)
        }
        ExprKind::Let(bs, body) => lets_each_local(bs, f) && each_local(body, f),
        ExprKind::Case(s, alts) | ExprKind::With(s, alts) => {
            each_local(s, f) && alts.iter().all(|a| each_local(&a.rhs, f))
        }
        ExprKind::If(c, t, e) => each_local(c, f) && each_local(t, f) && each_local(e, f),
        ExprKind::Do(ss) => ss.iter().all(|s| match s {
            Stmt::Bind(_, _, x) | Stmt::Expr(x) | Stmt::Try(_, x, _) => each_local(x, f),
            Stmt::Let(bs) => lets_each_local(bs, f),
        }),
        ExprKind::Pi { dom, cod, .. } => each_local(dom, f) && each_local(cod, f),
        ExprKind::Tuple(xs) | ExprKind::List(xs) => xs.iter().all(|x| each_local(x, f)),
    }
}

fn lets_each_local(bs: &[LetBind], f: &mut dyn FnMut(&str)) -> bool {
    bs.iter()
        .all(|b| b.ty.as_ref().is_none_or(|t| each_local(t, f)) && each_local(&b.rhs, f))
}

struct Walker<'a> {
    src: &'a str,
    file: FileId,
    program: &'a Program,
    /// The places of the names of the globals of the file: the variables
    /// that the expansions of declarations make (derived instances,
    /// effects) are placed there.
    global_spans: HashSet<Span>,
    out: Walk,
    /// The variables in scope, innermost last (indices in `out.binders`).
    scope: Vec<usize>,
    /// The global whose definition is walked.
    current: Option<GName>,
    /// Whether the variables of the item being walked may be reported:
    /// it was written in the source.
    reporting: bool,
    /// The locals that the signature of the definition being walked uses:
    /// a parameter of the same name is used by its type or contract.
    sig_locals: HashSet<String>,
    /// The expression of each variable bound by `x <- e` (and the variable
    /// that resolution makes for `p <- e`) or `let x = e`: what a `case`
    /// on the variable takes apart. Keyed by the binder (not its name), so
    /// that another variable of the name never gets it.
    origins: HashMap<usize, &'a Expr>,
    /// What the lambda that is walked next is an argument of: the function
    /// and the other arguments of its application. A parameter of the
    /// lambda that hides a variable they use replaces it.
    lam_context: Option<Vec<&'a Expr>>,
    /// Which of the explicit parameters of the signature have multiplicity
    /// 0 (the patterns of a clause are the explicit parameters, in order).
    erased_cols: Vec<bool>,
    /// The field types of each constructor of the module: those of the
    /// dictionary of a trait are the signatures of its methods.
    con_fields: HashMap<GName, Vec<&'a Expr>>,
}

impl<'a> Walker<'a> {
    fn item(&mut self, it: &'a Item) {
        match it {
            Item::Def(d) => {
                self.current = Some(d.name);
                self.reporting = d.origin == Origin::Source;
                let mut sig = HashSet::new();
                if !each_local(&d.sig, &mut |x| {
                    sig.insert(x.to_string());
                }) {
                    self.out.truncated = true;
                }
                self.sig_locals = sig;
                self.expr(&d.sig);
                self.erased_cols = erased_columns(&d.sig);
                for c in &d.clauses {
                    self.clause(c);
                }
                self.erased_cols.clear();
                self.sig_locals.clear();
            }
            Item::Data(d) => {
                self.current = Some(d.name);
                self.reporting = false;
                for p in &d.params {
                    if let Some(t) = &p.ty {
                        self.expr(t);
                    }
                }
                if let Some(s) = &d.sig {
                    self.expr(s);
                }
                for c in &d.cons {
                    let mut fields = Vec::new();
                    match &c.body {
                        ConBody::Sig(t) => {
                            let mut e = t;
                            while let ExprKind::Pi { dom, cod, .. } = &e.kind {
                                fields.push(&**dom);
                                e = &**cod;
                            }
                            self.expr(t);
                        }
                        ConBody::Fields(ts) => {
                            for t in ts {
                                fields.push(t);
                                self.expr(t);
                            }
                        }
                    }
                    self.con_fields.insert(c.name, fields);
                }
            }
            Item::Prim(g, t) => {
                self.current = Some(*g);
                self.reporting = false;
                self.expr(t);
            }
            Item::Extern(f) => {
                self.current = Some(f.name);
                self.reporting = false;
                self.expr(&f.ty);
            }
            Item::CRecord(_) => {}
            Item::Trait(t) => {
                self.current = None;
                // The fields of the dictionary are the supertraits, then
                // the methods: the field of a method is its signature,
                // whose uses of a parameter make it used. Without its
                // field, nothing of the method is reported.
                let fields = self.con_fields.get(&t.dict_con).cloned();
                for (k, m) in t.methods.iter().enumerate() {
                    let Some((_, cs)) = &m.default else {
                        continue;
                    };
                    let sig = fields.as_ref().and_then(|f| f.get(t.supers.len() + k));
                    let mut locals = HashSet::new();
                    self.reporting = match sig {
                        Some(sig) => each_local(sig, &mut |x| {
                            locals.insert(x.to_string());
                        }),
                        None => false,
                    };
                    self.sig_locals = locals;
                    self.erased_cols = sig.map(|s| erased_columns(s)).unwrap_or_default();
                    for c in cs {
                        self.clause(c);
                    }
                    self.erased_cols.clear();
                    self.sig_locals.clear();
                }
            }
            Item::Impl(i) => {
                self.current = None;
                self.reporting = i.origin == Origin::Source;
                for v in &i.vars {
                    if let Some(k) = &v.kind {
                        self.expr(k);
                    }
                }
                for c in &i.context {
                    self.expr(c);
                }
                self.expr(&i.head);
                for m in &i.methods {
                    // The patterns of a method are the explicit parameters
                    // of the trait's signature of it.
                    self.erased_cols = self
                        .trait_method_sig(i.trait_, m.method)
                        .map(erased_columns)
                        .unwrap_or_default();
                    for c in &m.clauses {
                        self.clause(c);
                    }
                    self.erased_cols.clear();
                }
            }
        }
        self.current = None;
        self.reporting = false;
        self.scope.clear();
        self.origins.clear();
        self.lam_context = None;
    }

    fn clause(&mut self, c: &'a Clause) {
        let base = self.scope.len();
        for (k, p) in c.pats.iter().enumerate() {
            let erased = self.erased_cols.get(k).copied().unwrap_or(false);
            self.pat(p, BinderKind::Pattern, &[], erased);
        }
        self.expr(&c.rhs);
        if let Some(m) = &c.measure {
            self.expr(m);
        }
        self.scope.truncate(base);
    }

    fn alt(&mut self, a: &'a Alt, sources: &[&'a Expr]) {
        let base = self.scope.len();
        self.pat(&a.pat, BinderKind::Pattern, sources, false);
        self.expr(&a.rhs);
        self.scope.truncate(base);
    }

    fn pat(&mut self, p: &'a Pat, kind: BinderKind, sources: &[&'a Expr], erased: bool) {
        if stack::exhausted() {
            self.out.truncated = true;
            return;
        }
        match &p.kind {
            PatKind::Var(x) => {
                self.bind(x, p.span, kind, sources, erased);
            }
            PatKind::Con(g, ps) => {
                self.use_global(*g);
                for q in ps {
                    self.pat(q, kind, sources, erased);
                }
            }
            PatKind::Tuple(ps) | PatKind::List(ps) => {
                for q in ps {
                    self.pat(q, kind, sources, erased);
                }
            }
            PatKind::Wild | PatKind::Lit(..) | PatKind::Unit => {}
        }
    }

    fn let_binds(&mut self, bs: &'a [LetBind]) {
        for b in bs {
            if let Some(t) = &b.ty {
                self.expr(t);
            }
            self.expr(&b.rhs);
            let mut sources: Vec<&'a Expr> = vec![&b.rhs];
            if let Some(t) = &b.ty {
                sources.push(t);
            }
            let erased = b.mult == Some(Mult::Zero);
            let id = self.bind(&b.name, b.span, BinderKind::Let, &sources, erased);
            self.origins.insert(id, &b.rhs);
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        if stack::exhausted() {
            self.out.truncated = true;
            return;
        }
        match &e.kind {
            ExprKind::Local(x) => self.use_local(x),
            ExprKind::Global(g) => self.use_global(*g),
            ExprKind::Lit(_)
            | ExprKind::Hole(_)
            | ExprKind::Wildcard
            | ExprKind::Type
            | ExprKind::LType
            | ExprKind::Unit => {}
            ExprKind::App(..) => self.app(e),
            ExprKind::Ann(a, b) | ExprKind::Rewrite(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Lam(bs, body) => {
                let context = self.lam_context.take().unwrap_or_default();
                let base = self.scope.len();
                let kind = if self.written_lambda(e.span) {
                    BinderKind::Lambda
                } else {
                    BinderKind::Other
                };
                for b in bs {
                    if let Some(t) = &b.ty {
                        self.expr(t);
                    }
                    if let Some(x) = &b.name {
                        let erased = b.mult == Some(Mult::Zero);
                        self.bind(x, b.span, kind, &context, erased);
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
                let sources = self.sources_of(s);
                for a in alts {
                    self.alt(a, &sources);
                }
            }
            ExprKind::If(c, t, f) => {
                self.expr(c);
                self.expr(t);
                self.expr(f);
            }
            ExprKind::Do(ss) => {
                let base = self.scope.len();
                for s in ss {
                    match s {
                        Stmt::Bind(x, sp, rhs) => {
                            self.expr(rhs);
                            let id = self.bind(x, *sp, BinderKind::Bind, &[rhs], false);
                            self.origins.insert(id, rhs);
                        }
                        Stmt::Let(bs) => self.let_binds(bs),
                        Stmt::Expr(x) => self.expr(x),
                        Stmt::Try(x, rhs, _) => {
                            self.expr(rhs);
                            if let Some((n, sp)) = x {
                                let id = self.bind(n, *sp, BinderKind::Bind, &[rhs], false);
                                self.origins.insert(id, rhs);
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
                if let Some(x) = name {
                    self.bind(x, *name_span, BinderKind::Other, &[], false);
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

    /// What a `case` on `s` takes apart: `s`, and, when it is a variable
    /// bound by `x <- e` or `let x = e`, `e` (and so on: `b <- offer c;
    /// match b { Left c => … }` makes the `c` of the pattern from the `c`
    /// of `offer c`).
    fn sources_of(&self, s: &'a Expr) -> Vec<&'a Expr> {
        let mut out = vec![s];
        let mut cur = s;
        for _ in 0..8 {
            let ExprKind::Local(x) = &cur.kind else { break };
            // The variable that `x` means here: the innermost in scope.
            let Some(&id) = self
                .scope
                .iter()
                .rev()
                .find(|&&i| self.out.binders[i].name == *x)
            else {
                break;
            };
            let Some(e) = self.origins.get(&id).copied() else {
                break;
            };
            out.push(e);
            cur = e;
        }
        out
    }

    /// An application `f a b …`: a lambda among the arguments is made
    /// with the function and the other arguments (`accept l (\l, r => …)`).
    fn app(&mut self, e: &'a Expr) {
        let mut args: Vec<&'a Expr> = Vec::new();
        let mut head = e;
        while let ExprKind::App(f, x) = &head.kind {
            args.push(&**x);
            head = &**f;
        }
        args.reverse();
        self.expr(head);
        for (i, &a) in args.iter().enumerate() {
            if matches!(a.kind, ExprKind::Lam(..)) {
                let mut others = vec![head];
                for (j, &x) in args.iter().enumerate() {
                    if j != i {
                        others.push(x);
                    }
                }
                self.lam_context = Some(others);
            }
            self.expr(a);
            self.lam_context = None;
        }
    }

    /// The signature of the method `method` of the trait `trait_`, from
    /// the field of the trait's dictionary (the supertraits come first,
    /// then the methods): the trait may be in another module.
    fn trait_method_sig(&self, trait_: GName, method: GName) -> Option<&'a Expr> {
        let program: &'a Program = self.program;
        let t = program.modules.iter().find_map(|m| {
            m.items.iter().find_map(|it| match it {
                Item::Trait(t) if t.name == trait_ => Some(t),
                _ => None,
            })
        })?;
        let k = t.methods.iter().position(|m| m.name == method)?;
        let con = program.modules.iter().find_map(|m| {
            m.items.iter().find_map(|it| match it {
                Item::Data(d) => d.cons.iter().find(|c| c.name == t.dict_con),
                _ => None,
            })
        })?;
        let n = t.supers.len() + k;
        match &con.body {
            ConBody::Fields(ts) => ts.get(n),
            ConBody::Sig(sig) => {
                let mut e = sig;
                for _ in 0..n {
                    let ExprKind::Pi { cod, .. } = &e.kind else {
                        return None;
                    };
                    e = cod;
                }
                match &e.kind {
                    ExprKind::Pi { dom, .. } => Some(&**dom),
                    _ => None,
                }
            }
        }
    }

    /// Whether the lambda at `span` is written with `\` (not made by
    /// `let f x = e`, `ensures (r => p)` or a borrow). Its span may start
    /// at the parentheses around it.
    fn written_lambda(&self, span: Span) -> bool {
        span.file == self.file
            && self.src.get(span.start as usize..).is_some_and(|s| {
                s.trim_start_matches(|c: char| c == '(' || c.is_whitespace())
                    .starts_with('\\')
            })
    }

    /// Whether the variable `name` at `span` is written in the source
    /// under that name, and may be reported.
    fn written(&self, name: &str, span: Span) -> bool {
        !name.starts_with('_')
            && !name.contains('$')
            && span.file == self.file
            && !span.is_dummy()
            && self.src.get(span.start as usize..span.end as usize) == Some(name)
            && !self.global_spans.contains(&span)
    }

    /// Brings the variable `name` at `span` into scope. `sources` are what
    /// its value is made from: a variable that hides one that they use
    /// (`let x = f x`) replaces it, and is not reported as shadowing.
    fn bind(
        &mut self,
        name: &str,
        span: Span,
        kind: BinderKind,
        sources: &[&'a Expr],
        erased: bool,
    ) -> usize {
        let reportable = kind != BinderKind::Other && self.reporting && self.written(name, span);
        // A parameter that the signature uses (a dependent type, a
        // contract) is used.
        let used = kind == BinderKind::Pattern && self.sig_locals.contains(name);
        let id = self.out.binders.len();
        if reportable {
            let earlier = self.scope.iter().rev().copied().find(|&i| {
                let b = &self.out.binders[i];
                b.reportable && b.name == name
            });
            if let Some(earlier) = earlier {
                let mut replaces = false;
                for s in sources {
                    let complete = each_local(s, &mut |x| replaces |= x == name);
                    if !complete {
                        replaces = true;
                    }
                }
                if !replaces {
                    self.out.shadows.push(Shadow {
                        binder: id,
                        earlier,
                    });
                }
            }
        }
        self.out.binders.push(Binder {
            name: name.to_string(),
            span,
            kind,
            reportable,
            used,
            erased,
        });
        self.scope.push(id);
        id
    }

    fn use_local(&mut self, x: &str) {
        for &i in &self.scope {
            let b = &mut self.out.binders[i];
            if b.name == x {
                b.used = true;
            }
        }
        if !self.out.names.contains(x) {
            self.out.names.insert(x.to_string());
        }
    }

    fn use_global(&mut self, g: GName) {
        self.out.globals.insert(g);
        if self.current != Some(g) {
            self.out.used_elsewhere.insert(g);
        }
        let program = self.program;
        let name = &program.info(g).name;
        if !self.out.names.contains(name) {
            self.out.names.insert(name.clone());
        }
    }
}

/// Which of the explicit parameters in the Pi chain of `sig` have
/// multiplicity 0: the patterns of a clause are those parameters, in
/// order.
fn erased_columns(sig: &Expr) -> Vec<bool> {
    let mut out = Vec::new();
    let mut e = sig;
    while let ExprKind::Pi {
        mult,
        implicit,
        cod,
        ..
    } = &e.kind
    {
        if !*implicit {
            out.push(*mult == Some(Mult::Zero));
        }
        e = cod;
    }
    out
}
