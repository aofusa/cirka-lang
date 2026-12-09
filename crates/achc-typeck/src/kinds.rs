//! Kinds (DataKinds, PolyKinds, ConstraintKinds; FEAT-0142,
//! 14-achc-advanced.md §2.8).
//!
//! The kinds of the type-level declarations (data types, synonyms,
//! classes, families) are inferred in the order of their dependencies, one
//! strongly connected component at a time (as GHC does). The kinds of the
//! types written in signatures, annotations and instance heads are then
//! checked against them (E0630). Kinds are a small language of their own
//! ([`Ki`]); the representation kinds of Core ([`Kind`]) erase them to
//! `Type` and arrows.

use crate::infer::{Tc, err};
use crate::typelits;
use crate::types::*;
use achc_syntax::ast::{self, Decl, KindSig, TypeKind};
use cirka_diagnostics::Span;
use std::collections::{HashMap, HashSet};

/// A kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Ki {
    Type,
    Constraint,
    Arrow(Box<Ki>, Box<Ki>),
    /// A data type used as a kind (DataKinds), applied: `Nat`, `[k]` (the
    /// list type), `(k1, k2)`, `Maybe k`.
    Con(String, Vec<Ki>),
    /// A kind variable (PolyKinds): quantified in a kind scheme, or rigid
    /// in the declaration or the type that binds it.
    Var(String),
    Meta(u32),
}

impl Ki {
    pub fn arrow(a: Ki, b: Ki) -> Ki {
        Ki::Arrow(Box::new(a), Box::new(b))
    }

    pub fn arrows(args: Vec<Ki>, res: Ki) -> Ki {
        args.into_iter().rev().fold(res, |r, a| Ki::arrow(a, r))
    }

    fn subst(&self, s: &[(String, Ki)]) -> Ki {
        match self {
            Ki::Var(v) => s
                .iter()
                .find(|(n, _)| n == v)
                .map(|x| x.1.clone())
                .unwrap_or_else(|| self.clone()),
            Ki::Arrow(a, b) => Ki::arrow(a.subst(s), b.subst(s)),
            Ki::Con(c, args) => Ki::Con(c.clone(), args.iter().map(|a| a.subst(s)).collect()),
            Ki::Type | Ki::Constraint | Ki::Meta(_) => self.clone(),
        }
    }

    fn vars(&self, out: &mut Vec<String>) {
        match self {
            Ki::Var(v) => {
                if !out.contains(v) {
                    out.push(v.clone());
                }
            }
            Ki::Arrow(a, b) => {
                a.vars(out);
                b.vars(out);
            }
            Ki::Con(_, args) => args.iter().for_each(|a| a.vars(out)),
            Ki::Type | Ki::Constraint | Ki::Meta(_) => {}
        }
    }

    /// The representation kind (Core): every kind of a type that is not
    /// applied (`Type`, a promoted kind, a kind variable, `Constraint`)
    /// is `Type`; arrows stay.
    pub fn erase(&self) -> Kind {
        match self {
            Ki::Arrow(a, b) => Kind::Arrow(Box::new(a.erase()), Box::new(b.erase())),
            _ => Kind::Star,
        }
    }

    /// The parameter kinds and the result of an arrow kind.
    pub fn split(&self) -> (Vec<Ki>, Ki) {
        let mut args = Vec::new();
        let mut k = self;
        while let Ki::Arrow(a, b) = k {
            args.push((**a).clone());
            k = b;
        }
        (args, k.clone())
    }

    fn from_rep(k: &Kind) -> Ki {
        match k {
            Kind::Arrow(a, b) => Ki::arrow(Ki::from_rep(a), Ki::from_rep(b)),
            Kind::Star | Kind::Meta(_) => Ki::Type,
        }
    }
}

/// A kind scheme `forall vars. kind`.
#[derive(Clone, Debug)]
pub struct KScheme {
    pub vars: Vec<String>,
    pub kind: Ki,
}

impl KScheme {
    fn mono(kind: Ki) -> KScheme {
        KScheme {
            vars: Vec::new(),
            kind,
        }
    }
}

/// The kinds of the program.
#[derive(Default)]
pub struct Kinds {
    /// Kind schemes of the type constructors, classes, families, synonyms
    /// and promoted constructors (`'M.C`).
    pub of: HashMap<String, KScheme>,
    /// The kinds of the parameters of the declarations (generalized), for
    /// their representation kinds.
    pub params: HashMap<String, Vec<Ki>>,
    /// Modules with PolyKinds: kinds left open are generalized there, and
    /// are `Type` elsewhere (Haskell 2010).
    pub poly: HashSet<String>,
    metas: Vec<Option<Ki>>,
    /// Kind errors reported (a type may be checked more than once).
    reported: HashSet<(u32, u32, String)>,
}

/// The type variables in scope while kinds are checked, with their kinds.
/// Variables not in scope get a meta when `bind_new` (the implicit
/// quantification of a signature).
struct Env {
    vars: Vec<(String, Ki)>,
    bind_new: bool,
}

impl Env {
    fn new(bind_new: bool) -> Env {
        Env {
            vars: Vec::new(),
            bind_new,
        }
    }

    fn get(&self, v: &str) -> Option<&Ki> {
        self.vars.iter().rev().find(|(n, _)| n == v).map(|x| &x.1)
    }
}

/// A type-level declaration, for the inference.
#[derive(Clone, Copy)]
enum Node<'a> {
    Data(&'a str, &'a ast::DataDecl),
    Syn(&'a str, &'a ast::Ident, &'a [ast::Ident], &'a ast::Type),
    Class(&'a str, &'a ast::ClassDecl),
    Family(&'a str, &'a ast::FamilyDecl),
}

impl Node<'_> {
    fn name(&self) -> String {
        match self {
            Node::Data(m, d) => format!("{m}.{}", d.name.name),
            Node::Syn(m, n, _, _) => format!("{m}.{}", n.name),
            Node::Class(m, c) => format!("{m}.{}", c.name.name),
            Node::Family(m, f) => format!("{m}.{}", f.name.name),
        }
    }

    fn module(&self) -> &str {
        match self {
            Node::Data(m, _) | Node::Syn(m, ..) | Node::Class(m, _) | Node::Family(m, _) => m,
        }
    }
}

/// The name of the kind `[k]` and of a type-level list's constructors.
fn promoted(c: &str) -> String {
    format!("'{c}")
}

impl Tc {
    // ---- metas ----

    fn kmeta(&mut self) -> Ki {
        self.kinds.metas.push(None);
        Ki::Meta(self.kinds.metas.len() as u32 - 1)
    }

    /// The kind with the solved metas replaced.
    pub(crate) fn kzonk(&self, k: &Ki) -> Ki {
        match k {
            Ki::Meta(m) => match &self.kinds.metas[*m as usize] {
                Some(t) => self.kzonk(t),
                None => k.clone(),
            },
            Ki::Arrow(a, b) => Ki::arrow(self.kzonk(a), self.kzonk(b)),
            Ki::Con(c, args) => Ki::Con(c.clone(), args.iter().map(|a| self.kzonk(a)).collect()),
            Ki::Type | Ki::Constraint | Ki::Var(_) => k.clone(),
        }
    }

    fn kshallow(&self, k: &Ki) -> Ki {
        let mut k = k.clone();
        while let Ki::Meta(m) = k {
            match &self.kinds.metas[m as usize] {
                Some(t) => k = t.clone(),
                None => break,
            }
        }
        k
    }

    fn kmetas_of(&self, k: &Ki, out: &mut Vec<u32>) {
        match self.kshallow(k) {
            Ki::Meta(m) => {
                if !out.contains(&m) {
                    out.push(m);
                }
            }
            Ki::Arrow(a, b) => {
                self.kmetas_of(&a, out);
                self.kmetas_of(&b, out);
            }
            Ki::Con(_, args) => args.iter().for_each(|a| self.kmetas_of(a, out)),
            Ki::Type | Ki::Constraint | Ki::Var(_) => {}
        }
    }

    /// Unifies two kinds; false when they differ.
    fn kunify(&mut self, a: &Ki, b: &Ki) -> bool {
        let a = self.kshallow(a);
        let b = self.kshallow(b);
        match (&a, &b) {
            (Ki::Meta(x), Ki::Meta(y)) if x == y => true,
            (Ki::Meta(m), t) | (t, Ki::Meta(m)) => {
                let mut ms = Vec::new();
                self.kmetas_of(t, &mut ms);
                if ms.contains(m) {
                    return false;
                }
                self.kinds.metas[*m as usize] = Some(t.clone());
                true
            }
            (Ki::Type, Ki::Type) | (Ki::Constraint, Ki::Constraint) => true,
            (Ki::Var(x), Ki::Var(y)) => x == y,
            (Ki::Arrow(a1, b1), Ki::Arrow(a2, b2)) => self.kunify(a1, a2) && self.kunify(b1, b2),
            (Ki::Con(c, xs), Ki::Con(d, ys)) => {
                c == d && xs.len() == ys.len() && {
                    let (xs, ys) = (xs.clone(), ys.clone());
                    xs.iter().zip(&ys).all(|(x, y)| self.kunify(x, y))
                }
            }
            _ => false,
        }
    }

    fn instantiate_k(&mut self, s: &KScheme) -> Ki {
        if s.vars.is_empty() {
            return s.kind.clone();
        }
        let sub: Vec<(String, Ki)> = s.vars.iter().map(|v| (v.clone(), self.kmeta())).collect();
        s.kind.subst(&sub)
    }

    // ---- display ----

    pub(crate) fn show_ki(&self, k: &Ki) -> String {
        self.show_kis(&[k]).pop().unwrap()
    }

    /// Kinds for one message: the unsolved metas are named `k0`, `k1`, …
    /// (the names not taken by kind variables) in order of appearance.
    fn show_kis(&self, ks: &[&Ki]) -> Vec<String> {
        let ks: Vec<Ki> = ks.iter().map(|k| self.kzonk(k)).collect();
        let mut used = Vec::new();
        let mut ms = Vec::new();
        for k in &ks {
            k.vars(&mut used);
            self.kmetas_of(k, &mut ms);
        }
        let mut sub = Vec::new();
        let mut next = 0;
        for m in ms {
            let v = loop {
                let v = format!("k{next}");
                next += 1;
                if !used.contains(&v) {
                    break v;
                }
            };
            sub.push((m, Ki::Var(v)));
        }
        ks.iter()
            .map(|k| fmt_ki(&subst_metas(k, &sub), 0))
            .collect()
    }

    fn kind_error(&mut self, span: Span, msg: String, note: Option<String>) {
        if !self
            .kinds
            .reported
            .insert((span.file.0, span.start, msg.clone()))
        {
            return;
        }
        let mut d = err("E0630", span, msg);
        if let Some(n) = note {
            d = d.with_note(n);
        }
        self.error(d);
    }

    // ---- kinds of names ----

    /// The kind scheme of a type constructor, class, family, synonym or
    /// promoted constructor.
    fn kind_scheme(&self, name: &str) -> Option<KScheme> {
        if let Some(s) = self.kinds.of.get(name) {
            return Some(s.clone());
        }
        let k = |n: usize| Ki::arrows(vec![Ki::Type; n], Ki::Type);
        if name == prim("->") {
            return Some(KScheme::mono(k(2)));
        }
        // A type-level literal (FEAT-0144).
        if let Some(lk) = typelits::lit_kind(name) {
            return Some(KScheme::mono(Ki::Con(lk.into(), vec![])));
        }
        if let Some(n) = tuple_arity(name) {
            return Some(KScheme::mono(k(n)));
        }
        // The promoted constructors of lists, tuples and `()`.
        if let Some(c) = name.strip_prefix('\'') {
            let kv = |i: usize| Ki::Var(format!("k{i}"));
            if c == prim("[]") {
                return Some(KScheme {
                    vars: vec!["k0".into()],
                    kind: Ki::Con(list_tc(), vec![kv(0)]),
                });
            }
            if c == prim(":") {
                let l = Ki::Con(list_tc(), vec![kv(0)]);
                return Some(KScheme {
                    vars: vec!["k0".into()],
                    kind: Ki::arrows(vec![kv(0), l.clone()], l),
                });
            }
            if c == unit_tc() {
                return Some(KScheme::mono(Ki::Con(unit_tc(), Vec::new())));
            }
            if let Some(n) = tuple_arity(c) {
                let vs: Vec<Ki> = (0..n).map(kv).collect();
                return Some(KScheme {
                    vars: (0..n).map(|i| format!("k{i}")).collect(),
                    kind: Ki::arrows(vs.clone(), Ki::Con(c.to_string(), vs)),
                });
            }
            return None;
        }
        // A type of the primitives (no declaration): its representation
        // kind.
        let d = self.datas.get(name)?;
        Some(KScheme::mono(Ki::arrows(
            d.kinds.iter().map(Ki::from_rep).collect(),
            Ki::Type,
        )))
    }

    // ---- kinds written in the source ----

    /// A kind annotation as a kind; kind variables are `Ki::Var`.
    pub(crate) fn sig_ki(&mut self, k: &KindSig, span: Span) -> Ki {
        match k {
            KindSig::Star | KindSig::LType => Ki::Type,
            KindSig::Constraint => Ki::Constraint,
            KindSig::Var(v) => Ki::Var(v.clone()),
            KindSig::Arrow(a, b) => {
                let a = self.sig_ki(a, span);
                let b = self.sig_ki(b, span);
                Ki::arrow(a, b)
            }
            KindSig::List(a) => {
                let a = self.sig_ki(a, span);
                Ki::Con(list_tc(), vec![a])
            }
            KindSig::Tuple(ks) => {
                let ks: Vec<Ki> = ks.iter().map(|k| self.sig_ki(k, span)).collect();
                Ki::Con(tuple_tc(ks.len()), ks)
            }
            KindSig::Con(_) | KindSig::App(..) => {
                let mut args = Vec::new();
                let mut h = k;
                while let KindSig::App(f, a) = h {
                    args.push(&**a);
                    h = f;
                }
                args.reverse();
                let KindSig::Con(q) = h else {
                    self.kind_error(
                        span,
                        "a kind variable cannot be applied".into(),
                        Some("kinds of higher kinds are not supported yet".into()),
                    );
                    return Ki::Type;
                };
                let args: Vec<Ki> = args.iter().map(|a| self.sig_ki(a, span)).collect();
                self.named_ki(&q.text(), args, q.span)
            }
        }
    }

    /// The kind named `name` (a data type, a synonym of a kind) applied to
    /// `args`.
    fn named_ki(&mut self, name: &str, args: Vec<Ki>, span: Span) -> Ki {
        match name {
            "Data.Kind.Type" | "Data.Kind.LType" => return Ki::Type,
            "Data.Kind.Constraint" => return Ki::Constraint,
            _ => {}
        }
        if let Some((ps, body)) = self.synonyms.get(name).cloned() {
            if args.len() < ps.len() {
                self.kind_error(
                    span,
                    format!(
                        "the type synonym `{}` should have {} argument{} in a kind",
                        short(name),
                        ps.len(),
                        if ps.len() == 1 { "" } else { "s" }
                    ),
                    None,
                );
                return Ki::Type;
            }
            let sub: Vec<(String, Ki)> = ps.iter().cloned().zip(args.iter().cloned()).collect();
            let Some(k) = self.ty_ki(&body, &sub) else {
                self.kind_error(
                    span,
                    format!("the type synonym `{}` is not a kind", short(name)),
                    None,
                );
                return Ki::Type;
            };
            return match (k, &args[ps.len()..]) {
                (k, []) => k,
                (Ki::Con(c, mut xs), more) => {
                    xs.extend(more.iter().cloned());
                    Ki::Con(c, xs)
                }
                _ => {
                    self.kind_error(
                        span,
                        format!("the kind `{}` cannot be applied", short(name)),
                        None,
                    );
                    Ki::Type
                }
            };
        }
        let is_data =
            self.datas.contains_key(name) && !self.classes.contains_key(name) || name == list_tc();
        if !is_data || self.fams.map.contains_key(name) {
            self.kind_error(
                span,
                format!("`{}` cannot be used as a kind", short(name)),
                Some("a kind is `Type`, `Constraint`, a data type or a kind variable".into()),
            );
            return Ki::Type;
        }
        if self.ltype_datas.contains_key(name) {
            self.kind_error(
                span,
                format!(
                    "the linear-only type `{}` cannot be used as a kind",
                    short(name)
                ),
                Some("values of an `LType` cannot be copied, so the type is not promoted".into()),
            );
            return Ki::Type;
        }
        Ki::Con(name.to_string(), args)
    }

    /// A type as a kind: the body of a synonym used as a kind, or the type
    /// of a field of a promoted constructor. `None` when it is not one.
    fn ty_ki(&mut self, t: &ast::Type, sub: &[(String, Ki)]) -> Option<Ki> {
        Some(match &t.kind {
            TypeKind::Var(v) => sub
                .iter()
                .find(|(n, _)| n == v)
                .map(|x| x.1.clone())
                .unwrap_or_else(|| Ki::Var(v.clone())),
            TypeKind::Fun(a, b) => Ki::arrow(self.ty_ki(a, sub)?, self.ty_ki(b, sub)?),
            TypeKind::List(a) => Ki::Con(list_tc(), vec![self.ty_ki(a, sub)?]),
            TypeKind::Tuple(ts) => {
                let ks: Option<Vec<Ki>> = ts.iter().map(|t| self.ty_ki(t, sub)).collect();
                let ks = ks?;
                Ki::Con(tuple_tc(ks.len()), ks)
            }
            TypeKind::Kinded(b, _) => self.ty_ki(b, sub)?,
            TypeKind::Con(_) | TypeKind::App(..) => {
                let (h, args) = achc_syntax::parser::flatten_tyapp(t);
                let TypeKind::Con(q) = &h.kind else {
                    return None;
                };
                let name = q.text();
                let args: Option<Vec<Ki>> = args.iter().map(|a| self.ty_ki(a, sub)).collect();
                let args = args?;
                match name.as_str() {
                    "Data.Kind.Type" | "Data.Kind.LType" => return Some(Ki::Type),
                    "Data.Kind.Constraint" => return Some(Ki::Constraint),
                    _ => {}
                }
                if name == prim("->") && args.len() == 2 {
                    return Some(Ki::arrow(args[0].clone(), args[1].clone()));
                }
                if self.synonyms.contains_key(&name) {
                    return Some(self.named_ki(&name, args, q.span));
                }
                let data = (self.datas.contains_key(&name) && !self.classes.contains_key(&name))
                    || name == list_tc()
                    || tuple_arity(&name).is_some();
                if !data
                    || self.fams.map.contains_key(&name)
                    || self.ltype_datas.contains_key(&name)
                {
                    return None;
                }
                Ki::Con(name, args)
            }
            _ => return None,
        })
    }

    // ---- checking the kinds of types ----

    /// The kind of a type written in the program, reporting what is wrong.
    fn infer_ki(&mut self, t: &ast::Type, env: &mut Env) -> Ki {
        match &t.kind {
            TypeKind::Var(v) => match env.get(v) {
                Some(k) => k.clone(),
                None => {
                    let k = self.kmeta();
                    if env.bind_new {
                        env.vars.push((v.clone(), k.clone()));
                    }
                    k
                }
            },
            TypeKind::Con(q) => {
                let name = q.text();
                match self.kind_scheme(&name) {
                    Some(s) => self.instantiate_k(&s),
                    // Not a type: reported where the type is converted.
                    None => self.kmeta(),
                }
            }
            TypeKind::Lit(ast::TyLit::Nat(_)) => Ki::Con(typelits::NATURAL.into(), vec![]),
            TypeKind::Lit(ast::TyLit::Symbol(_)) => Ki::Con(typelits::SYMBOL.into(), vec![]),
            TypeKind::Promoted(q) => {
                let name = promoted(&q.text());
                match self.kind_scheme(&name) {
                    Some(s) => self.instantiate_k(&s),
                    None => {
                        let why = self
                            .kinds_unpromotable(&q.text())
                            .unwrap_or_else(|| "it is not a data constructor".into());
                        self.kind_error(
                            q.span,
                            format!(
                                "the constructor `{}` cannot be used as a type",
                                short(&q.text())
                            ),
                            Some(why),
                        );
                        self.kmeta()
                    }
                }
            }
            TypeKind::PromotedList(ts) => {
                let k = self.kmeta();
                for t in ts {
                    self.check_ki(t, &k, env);
                }
                Ki::Con(list_tc(), vec![k])
            }
            TypeKind::PromotedTuple(ts) => {
                let ks: Vec<Ki> = ts.iter().map(|t| self.infer_ki(t, env)).collect();
                Ki::Con(tuple_tc(ks.len()), ks)
            }
            TypeKind::App(f, a) => {
                let kf = self.infer_ki(f, env);
                match self.kshallow(&kf) {
                    Ki::Arrow(p, r) => {
                        self.check_ki(a, &p, env);
                        *r
                    }
                    Ki::Meta(_) => {
                        let ka = self.infer_ki(a, env);
                        let r = self.kmeta();
                        self.kunify(&kf, &Ki::arrow(ka, r.clone()));
                        r
                    }
                    other => {
                        let (h, _) = achc_syntax::parser::flatten_tyapp(t);
                        self.kind_error(
                            a.span,
                            format!("`{}` is applied to too many type arguments", show_ast(h)),
                            Some(format!(
                                "`{}` has kind `{}`",
                                show_ast(f),
                                self.show_ki(&other)
                            )),
                        );
                        self.kmeta()
                    }
                }
            }
            TypeKind::Fun(a, b) | TypeKind::MulFun(_, a, b) => {
                self.check_ki(a, &Ki::Type, env);
                self.check_ki(b, &Ki::Type, env);
                Ki::Type
            }
            TypeKind::List(a) => {
                self.check_ki(a, &Ki::Type, env);
                Ki::Type
            }
            // A tuple of types, or of constraints (ConstraintKinds) when
            // an element is known to be one.
            TypeKind::Tuple(ts) => {
                let ks: Vec<Ki> = ts.iter().map(|t| self.infer_ki(t, env)).collect();
                let want = if ks.iter().any(|k| self.kshallow(k) == Ki::Constraint) {
                    Ki::Constraint
                } else {
                    Ki::Type
                };
                for (t, k) in ts.iter().zip(&ks) {
                    self.expect_ki(t, k, &want);
                }
                want
            }
            TypeKind::Qual(ctx, b) => {
                for c in ctx {
                    self.check_constraint_ki(c, env);
                }
                self.check_ki(b, &Ki::Type, env);
                Ki::Type
            }
            TypeKind::Forall(vs, b) => {
                let n = env.vars.len();
                let kvs = ast_kind_vars(t);
                for (v, k) in vs {
                    if kvs.contains(&v.name) {
                        continue;
                    }
                    let k = match k {
                        Some(k) => self.sig_ki(k, v.span),
                        None => self.kmeta(),
                    };
                    env.vars.push((v.name.clone(), k));
                }
                self.check_ki(b, &Ki::Type, env);
                env.vars.truncate(n);
                Ki::Type
            }
            TypeKind::Kinded(b, k) => {
                let k = self.sig_ki(k, t.span);
                self.check_ki(b, &k, env);
                k
            }
            // Resolved by the renamer.
            TypeKind::OpSeq(_) => self.kmeta(),
        }
    }

    fn check_ki(&mut self, t: &ast::Type, want: &Ki, env: &mut Env) {
        // The expected kind goes into a promoted list or tuple, so that
        // an element is blamed (`'[Int]` where `[Nat]` is expected).
        match (&t.kind, self.kshallow(want)) {
            (TypeKind::PromotedList(ts), Ki::Con(c, args)) if c == list_tc() && args.len() == 1 => {
                for x in ts {
                    self.check_ki(x, &args[0], env);
                }
                return;
            }
            (TypeKind::PromotedTuple(ts), Ki::Con(c, args))
                if tuple_arity(&c) == Some(ts.len()) && args.len() == ts.len() =>
            {
                for (x, k) in ts.iter().zip(&args) {
                    self.check_ki(x, k, env);
                }
                return;
            }
            _ => {}
        }
        let k = self.infer_ki(t, env);
        self.expect_ki(t, &k, want);
    }

    /// Reports that `t` (of kind `k`) is not of kind `want`.
    fn expect_ki(&mut self, t: &ast::Type, k: &Ki, want: &Ki) {
        // `()` is also the empty constraint.
        if matches!(&t.kind, TypeKind::Con(q) if q.text() == unit_tc())
            && self.kshallow(want) == Ki::Constraint
        {
            return;
        }
        if !self.kunify(k, want) {
            // An unsaturated family is E0628.
            if let (h, args) = achc_syntax::parser::flatten_tyapp(t)
                && let TypeKind::Con(q) = &h.kind
                && self
                    .fams
                    .map
                    .get(&q.text())
                    .is_some_and(|f| f.arity > args.len())
            {
                return;
            }
            let want = self.kzonk(want);
            let k = self.kzonk(k);
            let shown = self.show_kis(&[&want, &k]);
            let msg = match (&want, &k) {
                (Ki::Type, Ki::Arrow(..)) => format!(
                    "expected a type, but `{}` has kind `{}`",
                    show_ast(t),
                    shown[1]
                ),
                _ => format!(
                    "expected kind `{}`, but `{}` has kind `{}`",
                    shown[0],
                    show_ast(t),
                    shown[1]
                ),
            };
            let note = match (&want, &k) {
                (Ki::Type, Ki::Arrow(..)) => Some(format!(
                    "`{}` needs {} more type argument{}",
                    show_ast(t),
                    k.split().0.len(),
                    if k.split().0.len() == 1 { "" } else { "s" }
                )),
                _ => None,
            };
            self.kind_error(t.span, msg, note);
        }
    }

    /// A constraint `C t1 .. tn` (or `t1 ~ t2`) of a context.
    fn check_constraint_ki(&mut self, c: &ast::Constraint, env: &mut Env) {
        if c.class.name == "~" && c.types.len() == 2 {
            let a = self.infer_ki(&c.types[0], env);
            self.check_ki(&c.types[1], &a, env);
            return;
        }
        let name = c.class.text();
        // A data type in a context is E0201 (not a class).
        if self.datas.contains_key(&name) && !self.classes.contains_key(&name) {
            return;
        }
        let Some(s) = self.kind_scheme(&name) else {
            for t in &c.types {
                self.infer_ki(t, env);
            }
            return;
        };
        let mut k = self.instantiate_k(&s);
        for t in &c.types {
            match self.kshallow(&k) {
                Ki::Arrow(p, r) => {
                    self.check_ki(t, &p, env);
                    k = *r;
                }
                Ki::Meta(_) => {
                    let p = self.infer_ki(t, env);
                    let r = self.kmeta();
                    self.kunify(&k, &Ki::arrow(p, r.clone()));
                    k = r;
                }
                _ => {
                    self.kind_error(
                        t.span,
                        format!("`{}` is applied to too many type arguments", short(&name)),
                        None,
                    );
                    return;
                }
            }
        }
        if !self.kunify(&k, &Ki::Constraint) {
            let k = self.kzonk(&k);
            self.kind_error(
                c.class.span,
                format!(
                    "expected a constraint, but `{}` has kind `{}`",
                    show_constraint(c),
                    self.show_ki(&k)
                ),
                None,
            );
        }
    }

    /// Checks the kinds of a type signature (or annotation): a type.
    pub(crate) fn check_sig_kinds(&mut self, t: &ast::Type, scoped: &[(String, Ty)]) {
        let mut env = Env::new(true);
        for (v, _) in scoped {
            let k = self.kmeta();
            env.vars.push((v.clone(), k));
        }
        self.check_ki(t, &Ki::Type, &mut env);
    }

    /// Checks the kinds of an instance head `C t1 .. tn` and its context.
    pub(crate) fn check_instance_kinds(
        &mut self,
        class: &ast::QName,
        types: &[ast::Type],
        context: &[ast::Constraint],
    ) {
        let mut env = Env::new(true);
        self.check_constraint_ki(
            &ast::Constraint {
                class: class.clone(),
                types: types.to_vec(),
            },
            &mut env,
        );
        for c in context {
            self.check_constraint_ki(c, &mut env);
        }
    }

    /// Checks an equation of a type family (a `type instance`, or one in an
    /// instance body): the arguments against the parameters' kinds, the
    /// right side against the result's.
    pub(crate) fn check_eqn_kinds(
        &mut self,
        family: &ast::QName,
        args: &[ast::Type],
        rhs: &ast::Type,
    ) {
        // A wrong number of arguments is E0628.
        if self
            .fams
            .map
            .get(&family.text())
            .is_none_or(|f| f.arity != args.len())
        {
            return;
        }
        let Some(s) = self.kind_scheme(&family.text()) else {
            return;
        };
        let k = self.instantiate_k(&s);
        let (ps, res) = k.split();
        let mut env = Env::new(true);
        for (a, p) in args.iter().zip(&ps) {
            self.check_ki(a, p, &mut env);
        }
        let res = if args.len() <= ps.len() {
            Ki::arrows(ps[args.len()..].to_vec(), res)
        } else {
            res
        };
        self.check_ki(rhs, &res, &mut env);
    }

    // ---- constraint synonyms (ConstraintKinds) ----

    /// The constraints of a context with its constraint synonyms
    /// (`type Stringy a = (Show a, Read a)`, `type Showish = Show`)
    /// expanded.
    pub(crate) fn expand_constraints(&mut self, cs: &[ast::Constraint]) -> Vec<ast::Constraint> {
        let mut out = Vec::new();
        for c in cs {
            self.expand_constraint(c, &mut out, 0);
        }
        out
    }

    fn expand_constraint(
        &mut self,
        c: &ast::Constraint,
        out: &mut Vec<ast::Constraint>,
        depth: u32,
    ) {
        let name = c.class.text();
        let Some((ps, body)) = self.synonyms.get(&name).cloned() else {
            out.push(c.clone());
            return;
        };
        if depth > 100 {
            // A cycle of synonyms is reported where they are declared.
            return;
        }
        if c.types.len() < ps.len() {
            self.error(err(
                "E0603",
                c.class.span,
                format!(
                    "type synonym `{}` should have {} arguments, but has been given {}",
                    short(&name),
                    ps.len(),
                    c.types.len()
                ),
            ));
            return;
        }
        let sub: Vec<(String, ast::Type)> =
            ps.iter().cloned().zip(c.types.iter().cloned()).collect();
        let body = subst_ast(&body, &sub);
        let extra = &c.types[ps.len()..];
        let span = c.class.span;
        self.constraints_of_type(&body, extra, span, out, depth);
    }

    /// The constraints a type of kind `Constraint` stands for, applied to
    /// `extra`.
    fn constraints_of_type(
        &mut self,
        t: &ast::Type,
        extra: &[ast::Type],
        span: Span,
        out: &mut Vec<ast::Constraint>,
        depth: u32,
    ) {
        match &t.kind {
            TypeKind::Tuple(ts) if extra.is_empty() => {
                for x in ts {
                    self.constraints_of_type(x, &[], span, out, depth);
                }
            }
            TypeKind::Con(q) if extra.is_empty() && q.text() == unit_tc() => {}
            TypeKind::Kinded(b, _) => self.constraints_of_type(b, extra, span, out, depth),
            TypeKind::Con(_) | TypeKind::App(..) => {
                let (h, args) = achc_syntax::parser::flatten_tyapp(t);
                let TypeKind::Con(q) = &h.kind else {
                    self.constraint_var_error(span);
                    return;
                };
                // A type that is not a constraint: E0630 at the synonym.
                let name = q.text();
                if !self.classes.contains_key(&name)
                    && !self.synonyms.contains_key(&name)
                    && name != prim("~")
                {
                    return;
                }
                let mut types: Vec<ast::Type> = args.into_iter().cloned().collect();
                types.extend(extra.iter().cloned());
                let c = ast::Constraint {
                    class: ast::QName { span, ..q.clone() },
                    types,
                };
                self.expand_constraint(&c, out, depth + 1);
            }
            TypeKind::Var(_) => self.constraint_var_error(span),
            // Not a constraint: E0630 from the kind check.
            _ => {}
        }
    }

    fn constraint_var_error(&mut self, span: Span) {
        self.error(
            err("E0624", span, "a constraint variable is not supported yet")
                .with_note("a constraint synonym can stand for classes and tuples of constraints"),
        );
    }

    // ---- inference for the declarations ----

    /// Infers the kinds of the type-level declarations of all modules, in
    /// the order of their dependencies.
    pub(crate) fn infer_kinds(&mut self, modules: &[(String, Vec<Decl>)]) {
        let mut nodes: Vec<Node> = Vec::new();
        let mut sigs: HashMap<String, (&KindSig, Span)> = HashMap::new();
        for (m, decls) in modules {
            for d in decls {
                match d {
                    Decl::Data(dd) => nodes.push(Node::Data(m, dd)),
                    Decl::TypeSyn(n, ps, t, _) => nodes.push(Node::Syn(m, n, ps, t)),
                    Decl::Class(c) => nodes.push(Node::Class(m, c)),
                    Decl::Family(f) => nodes.push(Node::Family(m, f)),
                    Decl::KindSig(n, k, sp) => {
                        sigs.insert(format!("{m}.{}", n.name), (k, *sp));
                    }
                    _ => {}
                }
            }
        }
        // The data type of each constructor, for the dependencies on
        // promoted constructors.
        let mut con_data: HashMap<String, String> = HashMap::new();
        for n in &nodes {
            if let Node::Data(m, dd) = n {
                for c in &dd.cons {
                    con_data.insert(format!("{m}.{}", c.name.name), n.name());
                }
            }
        }
        let index: HashMap<String, usize> = nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.name(), i))
            .collect();
        // Associated families belong to their class's node.
        let mut assoc: HashMap<String, usize> = HashMap::new();
        for (i, n) in nodes.iter().enumerate() {
            if let Node::Class(m, c) = n {
                for d in &c.decls {
                    if let Decl::Family(f) = d {
                        assoc.insert(format!("{m}.{}", f.name.name), i);
                    }
                }
            }
        }
        let edges: Vec<Vec<usize>> = nodes
            .iter()
            .map(|n| {
                let mut names = Vec::new();
                node_refs(n, &mut names);
                let mut out: Vec<usize> = Vec::new();
                for r in names {
                    let r = match r.strip_prefix('\'') {
                        Some(c) => match con_data.get(c) {
                            Some(d) => d.clone(),
                            None => continue,
                        },
                        None => r,
                    };
                    if let Some(&j) = index.get(&r).or_else(|| assoc.get(&r))
                        && !out.contains(&j)
                    {
                        out.push(j);
                    }
                }
                out
            })
            .collect();
        for scc in sccs(&edges) {
            let group: Vec<Node> = scc.iter().map(|&i| nodes[i]).collect();
            self.infer_group(&group, &sigs);
        }
        // Equations of open families, now that all kinds are known.
        for (_, decls) in modules {
            for d in decls {
                match d {
                    Decl::TyInst(e) => self.check_eqn_kinds(&e.family, &e.args, &e.rhs),
                    Decl::Instance(i) => {
                        for x in &i.decls {
                            if let Decl::TyInst(e) = x {
                                self.check_eqn_kinds(&e.family, &e.args, &e.rhs);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Infers the kinds of one strongly connected group of declarations.
    fn infer_group(&mut self, group: &[Node], sigs: &HashMap<String, (&KindSig, Span)>) {
        // The parameters' kinds and the result kind of each declaration
        // (and of a class's associated families).
        let mut heads: Vec<(String, Vec<(String, Ki)>, Ki)> = Vec::new();
        let mut fixed: HashSet<String> = HashSet::new();
        for n in group {
            let name = n.name();
            let sig = sigs
                .get(&name)
                .map(|(k, sp)| self.sig_ki(k, *sp))
                .map(|k| k.split());
            let (params, res): (Vec<(String, Option<&KindSig>)>, Ki) = match n {
                Node::Data(_, dd) => (
                    dd.all_params()
                        .into_iter()
                        .map(|(p, _)| (p, None))
                        .collect(),
                    Ki::Type,
                ),
                Node::Syn(_, _, ps, _) => (
                    ps.iter().map(|p| (p.name.clone(), None)).collect(),
                    self.kmeta(),
                ),
                Node::Class(_, c) => (
                    c.params
                        .iter()
                        .zip(&c.param_kinds)
                        .map(|(p, k)| (p.name.clone(), k.as_ref()))
                        .collect(),
                    Ki::Constraint,
                ),
                Node::Family(_, f) => (
                    f.params
                        .iter()
                        .zip(&f.param_kinds)
                        .map(|(p, k)| (p.name.clone(), k.as_ref()))
                        .collect(),
                    self.family_result_ki(f),
                ),
            };
            // The written kinds of a data type's parameters.
            let data_kinds: Vec<Option<KindSig>> = match n {
                Node::Data(_, dd) => dd.all_params().into_iter().map(|(_, k)| k).collect(),
                _ => Vec::new(),
            };
            let span = node_span(n);
            let mut ps = Vec::new();
            for (i, (p, k)) in params.iter().enumerate() {
                let written = k.cloned().or_else(|| data_kinds.get(i).cloned().flatten());
                let k = match (&sig, written) {
                    (Some((sk, _)), _) if i < sk.len() => sk[i].clone(),
                    (_, Some(k)) => self.sig_ki(&k, span),
                    _ => self.kmeta(),
                };
                ps.push((p.clone(), k));
            }
            let res = match &sig {
                Some((sk, r)) if sk.len() >= ps.len() => {
                    Ki::arrows(sk[ps.len()..].to_vec(), r.clone())
                }
                _ => res,
            };
            if sig.is_some() {
                fixed.insert(name.clone());
            }
            let kind = Ki::arrows(ps.iter().map(|p| p.1.clone()).collect(), res.clone());
            self.kinds.of.insert(name.clone(), KScheme::mono(kind));
            heads.push((name, ps.clone(), res));
            // The associated families of a class: their class parameters
            // have the class's kinds.
            if let Node::Class(m, c) = n {
                for d in &c.decls {
                    let Decl::Family(f) = d else { continue };
                    let fname = format!("{m}.{}", f.name.name);
                    let mut fps = Vec::new();
                    for (p, k) in f.params.iter().zip(&f.param_kinds) {
                        let k = match (ps.iter().find(|x| x.0 == p.name), k) {
                            (Some((_, ck)), Some(k)) => {
                                let k = self.sig_ki(k, f.span);
                                if !self.kunify(ck, &k) {
                                    self.kind_error(
                                        p.span,
                                        format!(
                                            "the class parameter `{}` has kind `{}`, not `{}`",
                                            p.name,
                                            self.show_ki(ck),
                                            self.show_ki(&k)
                                        ),
                                        None,
                                    );
                                }
                                ck.clone()
                            }
                            (Some((_, ck)), None) => ck.clone(),
                            (None, Some(k)) => self.sig_ki(k, f.span),
                            (None, None) => self.kmeta(),
                        };
                        fps.push((p.name.clone(), k));
                    }
                    let fres = self.family_result_ki(f);
                    let kind = Ki::arrows(fps.iter().map(|p| p.1.clone()).collect(), fres.clone());
                    self.kinds.of.insert(fname.clone(), KScheme::mono(kind));
                    heads.push((fname, fps, fres));
                }
            }
        }
        // The bodies.
        for n in group {
            let name = n.name();
            let (_, ps, res) = heads.iter().find(|h| h.0 == name).cloned().unwrap();
            match n {
                Node::Data(_, dd) => self.data_kinds(&name, dd, &ps),
                Node::Syn(_, _, _, rhs) => {
                    let mut env = Env::new(false);
                    env.vars = ps.clone();
                    let k = self.infer_ki(rhs, &mut env);
                    if !self.kunify(&k, &res) {
                        let shown = self.show_kis(&[&res, &k]);
                        self.kind_error(
                            rhs.span,
                            format!(
                                "expected kind `{}`, but `{}` has kind `{}`",
                                shown[0],
                                show_ast(rhs),
                                shown[1]
                            ),
                            None,
                        );
                    }
                }
                Node::Class(m, c) => self.class_kinds(m, c, &ps, &heads),
                Node::Family(_, f) => self.family_kinds(f, &ps, &res),
            }
        }
        // Generalize: the metas left become kind variables (PolyKinds) or
        // `Type`.
        let mut all = Vec::new();
        for (name, ps, res) in &heads {
            let k = Ki::arrows(ps.iter().map(|p| p.1.clone()).collect(), res.clone());
            all.push((name.clone(), self.kzonk(&k)));
        }
        let poly = group.iter().any(|n| self.kinds.poly.contains(n.module()));
        let mut names_used = Vec::new();
        for (_, k) in &all {
            k.vars(&mut names_used);
        }
        let mut ms = Vec::new();
        for (_, k) in &all {
            self.kmetas_of(k, &mut ms);
        }
        let mut next = 0;
        for m in ms {
            let v = if poly {
                let v = loop {
                    let v = format!("k{next}");
                    next += 1;
                    if !names_used.contains(&v) {
                        break v;
                    }
                };
                Ki::Var(v)
            } else {
                Ki::Type
            };
            self.kinds.metas[m as usize] = Some(v);
        }
        for (name, _) in &all {
            let k = self.kzonk(&self.kinds.of[name].kind.clone());
            let mut vars = Vec::new();
            k.vars(&mut vars);
            let ps = k.split().0;
            let n = heads.iter().find(|h| &h.0 == name).map_or(0, |h| h.1.len());
            self.kinds
                .params
                .insert(name.clone(), ps.into_iter().take(n).collect());
            self.kinds
                .of
                .insert(name.clone(), KScheme { vars, kind: k });
        }
        let _ = fixed;
        // The constructors of the data types, promoted.
        for n in group {
            if let Node::Data(m, dd) = n {
                self.promote_cons(m, dd);
            }
        }
    }

    fn family_result_ki(&mut self, f: &ast::FamilyDecl) -> Ki {
        match &f.kind_sig {
            Some(k) => self.sig_ki(k, f.span),
            // An open family is of `Type` (GHC); a closed one's result is
            // inferred from its equations.
            None if f.closed.is_some() => self.kmeta(),
            None => Ki::Type,
        }
    }

    /// The constructors of a data type: fields are types, contexts are
    /// constraints, a GADT result is the data type at its kind.
    fn data_kinds(&mut self, name: &str, dd: &ast::DataDecl, ps: &[(String, Ki)]) {
        for c in &dd.cons {
            let mut env = Env::new(true);
            if c.result.is_none() {
                env.vars = ps.to_vec();
            }
            if let Some(vs) = &c.forall {
                for (v, k) in vs {
                    let k = match k {
                        Some(k) => self.sig_ki(k, v.span),
                        None => self.kmeta(),
                    };
                    env.vars.push((v.name.clone(), k));
                }
            }
            for x in &c.context {
                self.check_constraint_ki(x, &mut env);
            }
            let fields: Vec<&ast::Type> = match &c.fields {
                ast::ConFields::Plain(fs) => fs.iter().map(|f| &f.0).collect(),
                ast::ConFields::Record(fs) => fs.iter().map(|f| &f.1).collect(),
            };
            for f in fields {
                self.check_ki(f, &Ki::Type, &mut env);
            }
            // A GADT result is the declared type applied to its
            // parameters: the arguments have the parameters' kinds (a
            // result of another shape is E0624).
            if let Some(r) = &c.result {
                let (h, args) = achc_syntax::parser::flatten_tyapp(r);
                if let TypeKind::Con(q) = &h.kind
                    && q.text() == name
                    && args.len() == ps.len()
                {
                    for (a, (_, k)) in args.iter().zip(ps) {
                        self.check_ki(a, k, &mut env);
                    }
                }
            }
        }
        for x in &dd.context {
            let mut env = Env::new(true);
            env.vars = ps.to_vec();
            self.check_constraint_ki(x, &mut env);
        }
    }

    /// A class: its superclasses are constraints, its methods' types are
    /// types (over the class parameters), and the equations in its body
    /// (associated defaults) are checked against the families.
    fn class_kinds(
        &mut self,
        _m: &str,
        c: &ast::ClassDecl,
        ps: &[(String, Ki)],
        heads: &[(String, Vec<(String, Ki)>, Ki)],
    ) {
        for x in &c.context {
            let mut env = Env::new(true);
            env.vars = ps.to_vec();
            self.check_constraint_ki(x, &mut env);
        }
        for d in &c.decls {
            match d {
                Decl::TypeSig(_, t, _) => {
                    let mut env = Env::new(true);
                    env.vars = ps.to_vec();
                    self.check_ki(t, &Ki::Type, &mut env);
                }
                Decl::TyInst(e) => {
                    let name = e.family.text();
                    let Some((_, fps, fres)) = heads.iter().find(|h| h.0 == name).cloned() else {
                        continue;
                    };
                    if fps.len() != e.args.len() {
                        continue;
                    }
                    let mut env = Env::new(true);
                    env.vars = ps.to_vec();
                    for (a, (_, k)) in e.args.iter().zip(&fps) {
                        self.check_ki(a, k, &mut env);
                    }
                    self.check_ki(&e.rhs, &fres, &mut env);
                }
                _ => {}
            }
        }
    }

    /// A closed family's equations.
    fn family_kinds(&mut self, f: &ast::FamilyDecl, ps: &[(String, Ki)], res: &Ki) {
        let Some(eqs) = &f.closed else { return };
        for e in eqs {
            let mut env = Env::new(true);
            for (a, (_, k)) in e.args.iter().zip(ps) {
                self.check_ki(a, k, &mut env);
            }
            self.check_ki(&e.rhs, res, &mut env);
        }
    }

    /// The kinds of the promoted constructors of a data type (DataKinds):
    /// the constructor's type as a kind, its type's parameters as kind
    /// variables. Only constructors without a context, equalities or
    /// existential variables, of a type whose parameters are all of kind
    /// `Type` and that is not linear-only, are promoted.
    fn promote_cons(&mut self, m: &str, dd: &ast::DataDecl) {
        let name = format!("{m}.{}", dd.name.name);
        let params = self.kinds.params.get(&name).cloned().unwrap_or_default();
        let all_type = params.iter().all(|k| *k == Ki::Type);
        let ltype = self.ltype_datas.contains_key(&name);
        let ps: Vec<String> = dd.all_params().into_iter().map(|p| p.0).collect();
        for c in &dd.cons {
            let cname = format!("{m}.{}", c.name.name);
            if ltype {
                self.kinds
                    .unpromotable_note(&cname, "its type is linear-only (`LType`)");
                continue;
            }
            if !all_type {
                self.kinds
                    .unpromotable_note(&cname, "a parameter of its type is not of kind `Type`");
                continue;
            }
            if !c.context.is_empty()
                || c.forall.as_ref().is_some_and(|v| !v.is_empty()) && c.result.is_none()
            {
                self.kinds
                    .unpromotable_note(&cname, "it has a context or existential variables");
                continue;
            }
            let fields: Vec<&ast::Type> = match &c.fields {
                ast::ConFields::Plain(fs) => fs.iter().map(|f| &f.0).collect(),
                ast::ConFields::Record(fs) => fs.iter().map(|f| &f.1).collect(),
            };
            // The parameters of the result (GADT syntax: its variables).
            let vars: Vec<String> = match &c.result {
                None => ps.clone(),
                Some(r) => {
                    let (_, args) = achc_syntax::parser::flatten_tyapp(r);
                    let mut vs = Vec::new();
                    for a in args {
                        match &a.kind {
                            TypeKind::Var(v) if !vs.contains(v) => vs.push(v.clone()),
                            _ => break,
                        }
                    }
                    if vs.len() != ps.len() {
                        self.kinds
                            .unpromotable_note(&cname, "its result type refines the parameters");
                        continue;
                    }
                    vs
                }
            };
            let sub: Vec<(String, Ki)> = vars
                .iter()
                .map(|v| (v.clone(), Ki::Var(v.clone())))
                .collect();
            let mut fks = Vec::new();
            let mut ok = true;
            for f in fields {
                match self.ty_ki(f, &sub) {
                    Some(k) => fks.push(k),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                self.kinds
                    .unpromotable_note(&cname, "the type of a field cannot be a kind");
                continue;
            }
            let res = Ki::Con(
                name.clone(),
                vars.iter().map(|v| Ki::Var(v.clone())).collect(),
            );
            self.kinds.of.insert(
                promoted(&cname),
                KScheme {
                    vars: vars.clone(),
                    kind: Ki::arrows(fks, res),
                },
            );
        }
    }

    fn kinds_unpromotable(&self, c: &str) -> Option<String> {
        self.kinds
            .of
            .get(&format!("#unpromotable {c}"))
            .and_then(|s| match &s.kind {
                Ki::Con(why, _) => Some(format!("it is not promoted: {why}")),
                _ => None,
            })
    }

    /// Gives the families and classes the representation kinds of their
    /// inferred parameter kinds.
    pub(crate) fn apply_inferred_kinds(&mut self) {
        let fams: Vec<String> = self.fams.map.keys().cloned().collect();
        for f in fams {
            if let Some(ks) = self.rep_param_kinds(&f) {
                let fam = self.fams.map.get_mut(&f).unwrap();
                if ks.len() == fam.param_kinds.len() {
                    fam.param_kinds = ks;
                }
            }
        }
        let classes: Vec<String> = self.classes.keys().cloned().collect();
        for c in classes {
            if let Some(ks) = self.rep_param_kinds(&c)
                && ks.len() == self.classes[&c].vars.len()
            {
                self.classes.get_mut(&c).unwrap().kinds = ks.clone();
                if let Some(d) = self.datas.get_mut(&c) {
                    d.kinds = ks;
                }
            }
        }
    }

    /// The representation kinds of a declaration's parameters, when kind
    /// inference gave them.
    /// Whether the `i`th parameter of the data type `name` has the kind
    /// `Type` (not `Nat`, a promoted kind or a kind variable), when its
    /// kind is known.
    pub(crate) fn param_is_type(&self, name: &str, i: usize) -> Option<bool> {
        let k = self.kinds.params.get(name)?.get(i)?;
        Some(matches!(self.kzonk(k), Ki::Type | Ki::Meta(_)))
    }

    pub(crate) fn rep_param_kinds(&self, name: &str) -> Option<Vec<Kind>> {
        self.kinds
            .params
            .get(name)
            .map(|ks| ks.iter().map(|k| self.kzonk(k).erase()).collect())
    }
}

impl Kinds {
    fn unpromotable_note(&mut self, c: &str, why: &str) {
        self.of.insert(
            format!("#unpromotable {c}"),
            KScheme::mono(Ki::Con(why.to_string(), Vec::new())),
        );
    }
}

fn subst_metas(k: &Ki, sub: &[(u32, Ki)]) -> Ki {
    match k {
        Ki::Meta(m) => sub
            .iter()
            .find(|(n, _)| n == m)
            .map(|x| x.1.clone())
            .unwrap_or_else(|| k.clone()),
        Ki::Arrow(a, b) => Ki::arrow(subst_metas(a, sub), subst_metas(b, sub)),
        Ki::Con(c, args) => Ki::Con(
            c.clone(),
            args.iter().map(|a| subst_metas(a, sub)).collect(),
        ),
        Ki::Type | Ki::Constraint | Ki::Var(_) => k.clone(),
    }
}

/// `t` with the type variables of `sub` replaced.
pub(crate) fn subst_ast(t: &ast::Type, sub: &[(String, ast::Type)]) -> ast::Type {
    let go = |x: &ast::Type| Box::new(subst_ast(x, sub));
    let kind = match &t.kind {
        TypeKind::Var(v) => match sub.iter().find(|(n, _)| n == v) {
            Some((_, r)) => return r.clone(),
            None => t.kind.clone(),
        },
        TypeKind::App(a, b) => TypeKind::App(go(a), go(b)),
        TypeKind::Fun(a, b) => TypeKind::Fun(go(a), go(b)),
        TypeKind::MulFun(m, a, b) => TypeKind::MulFun(m.clone(), go(a), go(b)),
        TypeKind::List(a) => TypeKind::List(go(a)),
        TypeKind::Kinded(a, k) => TypeKind::Kinded(go(a), k.clone()),
        TypeKind::Tuple(ts) => TypeKind::Tuple(ts.iter().map(|x| subst_ast(x, sub)).collect()),
        TypeKind::PromotedList(ts) => {
            TypeKind::PromotedList(ts.iter().map(|x| subst_ast(x, sub)).collect())
        }
        TypeKind::PromotedTuple(ts) => {
            TypeKind::PromotedTuple(ts.iter().map(|x| subst_ast(x, sub)).collect())
        }
        TypeKind::Qual(cs, b) => TypeKind::Qual(
            cs.iter()
                .map(|c| ast::Constraint {
                    class: c.class.clone(),
                    types: c.types.iter().map(|x| subst_ast(x, sub)).collect(),
                })
                .collect(),
            go(b),
        ),
        TypeKind::Forall(vs, b) => {
            let inner: Vec<(String, ast::Type)> = sub
                .iter()
                .filter(|(n, _)| !vs.iter().any(|(v, _)| &v.name == n))
                .cloned()
                .collect();
            TypeKind::Forall(vs.clone(), Box::new(subst_ast(b, &inner)))
        }
        TypeKind::Con(_) | TypeKind::Promoted(_) | TypeKind::Lit(_) | TypeKind::OpSeq(_) => {
            t.kind.clone()
        }
    };
    ast::Type { kind, span: t.span }
}

fn node_span(n: &Node) -> Span {
    match n {
        Node::Data(_, d) => d.span,
        Node::Syn(_, i, _, t) => i.span.to(t.span),
        Node::Class(_, c) => c.span,
        Node::Family(_, f) => f.span,
    }
}

/// The type-level names a declaration refers to (promoted constructors
/// with their tick).
fn node_refs(n: &Node, out: &mut Vec<String>) {
    match n {
        Node::Data(_, dd) => {
            for (_, k) in dd.all_params() {
                if let Some(k) = k {
                    kind_refs(&k, out);
                }
            }
            for c in &dd.context {
                constraint_refs(c, out);
            }
            for c in &dd.cons {
                for x in &c.context {
                    constraint_refs(x, out);
                }
                match &c.fields {
                    ast::ConFields::Plain(fs) => fs.iter().for_each(|f| type_refs(&f.0, out)),
                    ast::ConFields::Record(fs) => fs.iter().for_each(|f| type_refs(&f.1, out)),
                }
                if let Some(r) = &c.result {
                    type_refs(r, out);
                }
                if let Some(vs) = &c.forall {
                    for (_, k) in vs {
                        if let Some(k) = k {
                            kind_refs(k, out);
                        }
                    }
                }
            }
        }
        Node::Syn(_, _, _, t) => type_refs(t, out),
        Node::Class(_, c) => {
            for k in c.param_kinds.iter().flatten() {
                kind_refs(k, out);
            }
            for x in &c.context {
                constraint_refs(x, out);
            }
            for d in &c.decls {
                match d {
                    Decl::TypeSig(_, t, _) => type_refs(t, out),
                    Decl::Family(f) => family_refs(f, out),
                    Decl::TyInst(e) => {
                        e.args.iter().for_each(|a| type_refs(a, out));
                        type_refs(&e.rhs, out);
                    }
                    _ => {}
                }
            }
        }
        Node::Family(_, f) => family_refs(f, out),
    }
}

fn family_refs(f: &ast::FamilyDecl, out: &mut Vec<String>) {
    for k in f.param_kinds.iter().flatten() {
        kind_refs(k, out);
    }
    if let Some(k) = &f.kind_sig {
        kind_refs(k, out);
    }
    for e in f.closed.iter().flatten() {
        e.args.iter().for_each(|a| type_refs(a, out));
        type_refs(&e.rhs, out);
    }
}

fn constraint_refs(c: &ast::Constraint, out: &mut Vec<String>) {
    out.push(c.class.text());
    c.types.iter().for_each(|t| type_refs(t, out));
}

fn kind_refs(k: &KindSig, out: &mut Vec<String>) {
    match k {
        KindSig::Con(q) => out.push(q.text()),
        KindSig::Arrow(a, b) | KindSig::App(a, b) => {
            kind_refs(a, out);
            kind_refs(b, out);
        }
        KindSig::List(a) => kind_refs(a, out),
        KindSig::Tuple(ks) => ks.iter().for_each(|k| kind_refs(k, out)),
        KindSig::Star | KindSig::LType | KindSig::Constraint | KindSig::Var(_) => {}
    }
}

fn type_refs(t: &ast::Type, out: &mut Vec<String>) {
    match &t.kind {
        TypeKind::Var(_) | TypeKind::Lit(_) => {}
        TypeKind::Con(q) => out.push(q.text()),
        TypeKind::Promoted(q) => out.push(promoted(&q.text())),
        TypeKind::App(a, b) | TypeKind::Fun(a, b) | TypeKind::MulFun(_, a, b) => {
            type_refs(a, out);
            type_refs(b, out);
        }
        TypeKind::List(a) => type_refs(a, out),
        TypeKind::Tuple(ts) | TypeKind::PromotedList(ts) | TypeKind::PromotedTuple(ts) => {
            ts.iter().for_each(|t| type_refs(t, out))
        }
        TypeKind::Qual(cs, b) => {
            cs.iter().for_each(|c| constraint_refs(c, out));
            type_refs(b, out);
        }
        TypeKind::Forall(vs, b) => {
            for (_, k) in vs {
                if let Some(k) = k {
                    kind_refs(k, out);
                }
            }
            type_refs(b, out);
        }
        TypeKind::Kinded(b, k) => {
            type_refs(b, out);
            kind_refs(k, out);
        }
        TypeKind::OpSeq(items) => {
            for i in items {
                if let ast::OpItem::Operand(t) = i {
                    type_refs(t, out);
                }
            }
        }
    }
}

/// The kind variables of a type: the variables of its kind annotations
/// (`forall k (a :: k).` has `k`), which are not type variables.
pub(crate) fn ast_kind_vars(t: &ast::Type) -> Vec<String> {
    fn go(t: &ast::Type, out: &mut Vec<String>) {
        match &t.kind {
            TypeKind::Forall(vs, b) => {
                for (_, k) in vs {
                    if let Some(k) = k {
                        k.vars(out);
                    }
                }
                go(b, out);
            }
            TypeKind::Kinded(b, k) => {
                k.vars(out);
                go(b, out);
            }
            TypeKind::App(a, b) | TypeKind::Fun(a, b) | TypeKind::MulFun(_, a, b) => {
                go(a, out);
                go(b, out);
            }
            TypeKind::List(a) => go(a, out),
            TypeKind::Tuple(ts) | TypeKind::PromotedList(ts) | TypeKind::PromotedTuple(ts) => {
                ts.iter().for_each(|t| go(t, out))
            }
            TypeKind::Qual(cs, b) => {
                for c in cs {
                    c.types.iter().for_each(|t| go(t, out));
                }
                go(b, out);
            }
            TypeKind::Var(_)
            | TypeKind::Con(_)
            | TypeKind::Promoted(_)
            | TypeKind::Lit(_)
            | TypeKind::OpSeq(_) => {}
        }
    }
    let mut out = Vec::new();
    go(t, &mut out);
    out
}

/// The strongly connected components of a graph, each after the ones it
/// depends on (Tarjan).
fn sccs(edges: &[Vec<usize>]) -> Vec<Vec<usize>> {
    struct St<'a> {
        edges: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    fn visit(s: &mut St, v: usize) {
        s.index[v] = Some(s.next);
        s.low[v] = s.next;
        s.next += 1;
        s.stack.push(v);
        s.on[v] = true;
        for i in 0..s.edges[v].len() {
            let w = s.edges[v][i];
            match s.index[w] {
                None => {
                    visit(s, w);
                    s.low[v] = s.low[v].min(s.low[w]);
                }
                Some(iw) if s.on[w] => s.low[v] = s.low[v].min(iw),
                _ => {}
            }
        }
        if Some(s.low[v]) == s.index[v] {
            let mut c = Vec::new();
            loop {
                let w = s.stack.pop().unwrap();
                s.on[w] = false;
                c.push(w);
                if w == v {
                    break;
                }
            }
            c.reverse();
            s.out.push(c);
        }
    }
    let n = edges.len();
    let mut s = St {
        edges,
        index: vec![None; n],
        low: vec![0; n],
        on: vec![false; n],
        stack: Vec::new(),
        next: 0,
        out: Vec::new(),
    };
    for v in 0..n {
        if s.index[v].is_none() {
            visit(&mut s, v);
        }
    }
    s.out
}

/// A kind for messages: `Type`, `k -> Type`, `[Type]`, `(k1, k2)`,
/// `Maybe k`.
pub(crate) fn fmt_ki(k: &Ki, prec: u8) -> String {
    let paren = |b: bool, s: String| if b { format!("({s})") } else { s };
    match k {
        Ki::Type => "Type".into(),
        Ki::Constraint => "Constraint".into(),
        Ki::Var(v) => v.clone(),
        Ki::Meta(m) => format!("k{m}"),
        Ki::Arrow(a, b) => paren(prec > 0, format!("{} -> {}", fmt_ki(a, 1), fmt_ki(b, 0))),
        Ki::Con(c, args) if *c == list_tc() && args.len() == 1 => {
            format!("[{}]", fmt_ki(&args[0], 0))
        }
        Ki::Con(c, args) if tuple_arity(c) == Some(args.len()) => {
            let v: Vec<String> = args.iter().map(|a| fmt_ki(a, 0)).collect();
            format!("({})", v.join(", "))
        }
        Ki::Con(c, args) if args.is_empty() => short(c).to_string(),
        Ki::Con(c, args) => {
            let v: Vec<String> = args.iter().map(|a| fmt_ki(a, 2)).collect();
            paren(prec > 1, format!("{} {}", short(c), v.join(" ")))
        }
    }
}

/// A source type for messages, in Haskell syntax.
pub(crate) fn show_ast(t: &ast::Type) -> String {
    fn go(t: &ast::Type, prec: u8) -> String {
        let paren = |b: bool, s: String| if b { format!("({s})") } else { s };
        match &t.kind {
            TypeKind::Var(v) => v.clone(),
            TypeKind::Con(q) => {
                let n = short(&q.text()).to_string();
                if is_op(&n) { format!("({n})") } else { n }
            }
            TypeKind::Promoted(q) => format!("'{}", short(&q.text())),
            TypeKind::Lit(ast::TyLit::Nat(n)) => n.to_string(),
            TypeKind::Lit(ast::TyLit::Symbol(s)) => typelits::show_string(s),
            TypeKind::App(..) => {
                let (h, args) = achc_syntax::parser::flatten_tyapp(t);
                if let TypeKind::Con(q) = &h.kind
                    && q.name == "[]"
                    && args.len() == 1
                {
                    return format!("[{}]", go(args[0], 0));
                }
                let mut s = go(h, 2);
                for a in args {
                    s.push(' ');
                    s.push_str(&go(a, 2));
                }
                paren(prec > 1, s)
            }
            TypeKind::Fun(a, b) | TypeKind::MulFun(_, a, b) => {
                paren(prec > 0, format!("{} -> {}", go(a, 1), go(b, 0)))
            }
            TypeKind::List(a) => format!("[{}]", go(a, 0)),
            TypeKind::Tuple(ts) => {
                let v: Vec<String> = ts.iter().map(|t| go(t, 0)).collect();
                format!("({})", v.join(", "))
            }
            TypeKind::PromotedList(ts) => {
                let v: Vec<String> = ts.iter().map(|t| go(t, 0)).collect();
                format!("'[{}]", v.join(", "))
            }
            TypeKind::PromotedTuple(ts) => {
                let v: Vec<String> = ts.iter().map(|t| go(t, 0)).collect();
                format!("'({})", v.join(", "))
            }
            TypeKind::Qual(_, b) | TypeKind::Forall(_, b) | TypeKind::Kinded(b, _) => go(b, prec),
            TypeKind::OpSeq(_) => "_".into(),
        }
    }
    go(t, 0)
}

fn is_op(n: &str) -> bool {
    n.starts_with(|c: char| !c.is_alphanumeric() && c != '_' && c != '(' && c != '[' && c != '\'')
}

fn show_constraint(c: &ast::Constraint) -> String {
    let mut s = short(&c.class.text()).to_string();
    for t in &c.types {
        s.push(' ');
        let x = show_ast(t);
        if x.contains(' ') && !x.starts_with('(') && !x.starts_with('[') {
            s.push_str(&format!("({x})"));
        } else {
            s.push_str(&x);
        }
    }
    s
}
