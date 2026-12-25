//! Core Lint (06-ir.md §1): types, kinds, multiplicities, U-Bind and scopes.
//!
//! Multiplicities follow Linear Haskell's λ^q: every expression has a
//! *usage* (how often it uses each variable); `f a` with `f : A →π B` uses
//! `usage(f) + π·usage(a)`, `let x :π = e₁ in e₂` uses `π·usage(e₁) +
//! usage(e₂)`, and the branches of a `case` must agree. A binder with
//! multiplicity 1 must be used exactly once, one with multiplicity 0 never.
//!
//! Additional aCHC / CirkaLang rules:
//! - **U-Bind**: a binder of multiplicity ω must have a type of kind `Type`
//!   (03-type-system.md §2.2).
//! - **Strict-Linear**: a lazy `let` whose right-hand side (not a value)
//!   uses a linear variable, or whose type is `LType`, is rejected (§6).
//! - `cast` only between boxed types of compatible kinds; function types
//!   must agree on unboxed argument/result positions.

use crate::ctype::CType;
use crate::expr::*;
use crate::ty::*;
use cirka_diagnostics::Diagnostic;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Lints a whole program; returns all errors (at most one per definition).
pub fn lint_program(p: &Program) -> Vec<Diagnostic> {
    let ix = LintIndex::new(p);
    let mut l = Linter::new(p, &ix);
    l.program();
    l.errs
}

/// Lints one top-level binding of `p` (by index) against the rest of the
/// program; used by the optimizer to check each binding after a pass.
pub fn lint_bind(p: &Program, i: usize) -> Vec<Diagnostic> {
    lint_bind_in(p, &LintIndex::new(p), i)
}

/// [`lint_bind`] with the names of `p` looked up in `ix`, made once for a
/// pass that only changes the expressions of bindings (FEAT-0255).
pub fn lint_bind_in(p: &Program, ix: &LintIndex, i: usize) -> Vec<Diagnostic> {
    let mut l = Linter::new(p, ix);
    l.top(&p.binds[i]);
    l.errs
}

/// The globals, data types and constructors of a program by name, as
/// positions in its lists (the first declaration of a name; a second one
/// is an error). It stays valid while the lists are not changed: the
/// expressions of bindings may be.
pub struct LintIndex {
    globals: HashMap<String, usize>,
    datas: HashMap<String, usize>,
    ctors: HashMap<String, (usize, usize)>,
    /// The functions returning unboxed tuples, when the program declares
    /// any (the placement rule, 06-ir.md §1.7).
    utup_fns: Option<HashSet<String>>,
    /// The kinds of the data types without parameters (by position).
    kinds: std::cell::RefCell<HashMap<usize, Kind>>,
}

impl LintIndex {
    pub fn new(p: &Program) -> LintIndex {
        let mut globals = HashMap::new();
        for (k, b) in p.binds.iter().enumerate() {
            globals.entry(b.name.clone()).or_insert(k);
        }
        let mut datas = HashMap::new();
        let mut ctors = HashMap::new();
        for (k, d) in p.datas.iter().enumerate() {
            datas.entry(d.name.clone()).or_insert(k);
            for (i, c) in d.ctors.iter().enumerate() {
                ctors.entry(c.name.clone()).or_insert((k, i));
            }
        }
        let utup_fns = p
            .datas
            .iter()
            .any(|d| crate::cpr::is_utup(&d.name))
            .then(|| crate::cpr::utup_functions(p));
        LintIndex {
            globals,
            datas,
            ctors,
            utup_fns,
            kinds: Default::default(),
        }
    }
}

/// Renders lint errors as plain text (tests and ICE reports).
pub fn render_errors(errs: &[Diagnostic]) -> String {
    let sm = cirka_diagnostics::SourceMap::new();
    errs.iter()
        .map(|d| cirka_diagnostics::render(d, &sm, cirka_diagnostics::Style::Plain))
        .collect()
}

/// How often an expression uses each variable.
#[derive(Clone, Debug, Default, PartialEq)]
struct Usage {
    map: BTreeMap<u32, Mult>,
    /// The expression diverges (`panic`): it may use anything.
    bottom: bool,
}

impl Usage {
    fn one(v: &Id) -> Usage {
        let mut u = Usage::default();
        u.map.insert(v.id, Mult::One);
        u
    }

    fn bottom() -> Usage {
        Usage {
            map: BTreeMap::new(),
            bottom: true,
        }
    }

    fn add(mut self, o: Usage) -> Usage {
        for (k, m) in o.map {
            let e = self.map.entry(k).or_insert(Mult::Zero);
            *e = e.plus(m);
        }
        self.bottom |= o.bottom;
        self
    }

    fn scale(mut self, m: Mult) -> Usage {
        if m == Mult::Zero {
            return Usage {
                map: BTreeMap::new(),
                bottom: self.bottom,
            };
        }
        for v in self.map.values_mut() {
            *v = v.times(m);
        }
        self
    }

    fn remove(&mut self, v: &Id) -> Mult {
        self.map.remove(&v.id).unwrap_or(Mult::Zero)
    }

    /// Join of case branches: equal usages are kept; a mismatch becomes
    /// `None` for that variable (reported when its binder is checked).
    fn join(branches: Vec<Usage>) -> (Usage, Vec<u32>) {
        let live: Vec<&Usage> = branches.iter().filter(|u| !u.bottom).collect();
        if live.is_empty() {
            return (Usage::bottom(), vec![]);
        }
        let mut keys: HashSet<u32> = HashSet::new();
        for u in &live {
            keys.extend(u.map.keys().copied());
        }
        let mut out = Usage::default();
        let mut mismatched = Vec::new();
        for k in keys {
            let ms: Vec<Mult> = live
                .iter()
                .map(|u| u.map.get(&k).copied().unwrap_or(Mult::Zero))
                .collect();
            if ms.iter().all(|m| *m == ms[0]) {
                if ms[0] != Mult::Zero {
                    out.map.insert(k, ms[0]);
                }
            } else {
                mismatched.push(k);
                out.map.insert(k, Mult::Many);
            }
        }
        (out, mismatched)
    }
}

type R<T> = Result<T, String>;

struct Linter<'p> {
    p: &'p Program,
    errs: Vec<Diagnostic>,
    /// The names of `p`.
    ix: &'p LintIndex,
    vars: HashMap<u32, (Id, Mult, Type)>,
    tyvars: Vec<(TyVar, Kind)>,
    /// Variables whose usage differed between case branches.
    inconsistent: HashSet<u32>,
    /// Data types whose kind is being computed (recursive types through
    /// functions or newtypes).
    visiting: std::cell::RefCell<Vec<String>>,
}

impl<'p> Linter<'p> {
    fn new(p: &'p Program, ix: &'p LintIndex) -> Linter<'p> {
        Linter {
            p,
            errs: Vec::new(),
            ix,
            vars: HashMap::new(),
            tyvars: Vec::new(),
            inconsistent: HashSet::new(),
            visiting: Default::default(),
        }
    }

    fn data_decl(&self, c: &str) -> Option<&'p DataDecl> {
        self.ix.datas.get(c).map(|&k| &self.p.datas[k])
    }

    fn ctor_decl(&self, c: &str) -> Option<(&'p DataDecl, usize)> {
        self.ix.ctors.get(c).map(|&(k, i)| (&self.p.datas[k], i))
    }

    fn error(&mut self, ctx: &str, msg: String) {
        self.errs
            .push(Diagnostic::error(format!("Core Lint: in {ctx}: {msg}")).with_code("C0100"));
    }

    fn program(&mut self) {
        let p = self.p;
        let mut seen = HashSet::new();
        let mut ctors = HashSet::new();
        for d in &p.datas {
            if !seen.insert(d.name.as_str()) {
                self.error(&format!("data `{}`", d.name), "defined twice".into());
            }
            for c in &d.ctors {
                if !ctors.insert(c.name.as_str()) {
                    self.error(
                        &format!("data `{}`", d.name),
                        format!("constructor `{}` defined twice", c.name),
                    );
                }
            }
            if let Err(e) = self.data(d) {
                self.error(&format!("data `{}`", d.name), e);
            }
        }
        for e in &p.externs {
            let r = (|| {
                for t in e.params.iter().chain(std::iter::once(&e.ret)) {
                    let k = self.kind(t)?;
                    if matches!(k, Kind::Arrow(..)) {
                        return Err(format!("`{t}` is not a type of values"));
                    }
                }
                self.extern_shape(e)
            })();
            if let Err(m) = r {
                self.error(&format!("extern `{}`", e.name), m);
            }
        }
        for (what, m) in p.ctypes().check_decls() {
            self.error(&what, m);
        }
        let uses: Vec<crate::ctype::LinkUse<'_>> = p
            .externs
            .iter()
            .map(|e| crate::ctype::LinkUse {
                name: &e.name,
                symbol: e.symbol(),
                kind: &e.kind,
                sig: e.c_sig.as_ref(),
            })
            .collect();
        for (what, m) in crate::ctype::check_links(&uses) {
            self.error(&what, m);
        }
        let mut names = HashSet::new();
        for b in &p.binds {
            if !names.insert(b.name.as_str()) {
                self.error(&format!("`{}`", b.name), "defined twice".into());
                continue;
            }
            self.top(b);
        }
        match p.bind("main") {
            Some(m) if m.ty.alpha_eq(&Type::int()) => {}
            Some(m) => {
                let t = m.ty.to_string();
                self.error("`main`", format!("must have type Int#, not {t}"));
            }
            None => {}
        }
        // The C entry of an export calls its handler with the C arguments
        // as Core representations (08-ffi.md §10).
        let rep = |c: &CType| match c {
            CType::Scalar(s) if s.is_float() => Type::double(),
            CType::Scalar(CTy::Void) => Type::unit(),
            _ => Type::int(),
        };
        for x in &p.exports {
            let ct = p.ctypes();
            let msg = match (
                p.bind(&x.handler),
                ct.check_sig(&x.c_sig, &ExternKind::Call),
            ) {
                (_, Err(e)) => Some(e),
                _ if x.c_sig.variadic.is_some() => Some("an export cannot be variadic".into()),
                (None, _) => Some(format!("`{}` is not a top-level binding", x.handler)),
                (Some(b), _) => {
                    let agg_ret = x.c_sig.ret.is_agg();
                    let mut want: Vec<Type> = Vec::new();
                    if agg_ret {
                        want.push(Type::int());
                    }
                    want.extend(x.c_sig.params.iter().map(rep));
                    let ret = if agg_ret {
                        Type::unit()
                    } else {
                        rep(&x.c_sig.ret)
                    };
                    let t = want
                        .iter()
                        .rev()
                        .fold(ret, |t, a| Type::fun(Mult::Many, a.clone(), t));
                    (!b.ty.alpha_eq(&t))
                        .then(|| format!("`{}` must have type {t}, not {}", x.handler, b.ty))
                }
            };
            if let Some(m) = msg {
                self.error(&format!("export `{}`", x.symbol), m);
            }
        }
        // The runtime calls the uncaught-exception hook with an exception
        // and ends the program with its result (06-ir.md §1.8).
        if let Some(h) = &p.uncaught_hook {
            let want = Type::fun(Mult::Many, Type::Any, Type::int());
            let msg = match p.bind(h) {
                Some(b) if !b.ty.alpha_eq(&want) => {
                    Some(format!("`{h}` must have type {want}, not {}", b.ty))
                }
                Some(b) if !matches!(b.expr, Expr::Lam(..)) => Some(format!(
                    "`{h}` must be a lambda (a function of the program)"
                )),
                Some(_) => None,
                None => Some(format!("`{h}` is not a top-level binding")),
            };
            if let Some(m) = msg {
                self.error("the uncaught-exception hook", m);
            }
        }
    }

    fn top(&mut self, b: &TopBind) {
        self.vars.clear();
        self.tyvars.clear();
        self.inconsistent.clear();
        let r = (|| {
            let k = self.type_kind(&b.ty)?;
            if k == Kind::LType {
                return Err(format!(
                    "top-level bindings are unrestricted (ω), but `{}` has a linear type",
                    b.ty
                ));
            }
            let (t, _) = self.expr(&b.expr)?;
            if !t.alpha_eq(&b.ty) {
                return Err(format!("declared type {} but the body has type {t}", b.ty));
            }
            if let Some(fs) = &self.ix.utup_fns {
                crate::cpr::check_placement(fs, b)?;
            }
            Ok(())
        })();
        if let Err(m) = r {
            self.error(&format!("`{}`", b.name), m);
        }
    }

    /// The Core types of an extern agree with its C signature and kind
    /// (08-ffi.md §7.2): integers, pointers and the addresses of aggregates
    /// are `Int#`, floating point `Double#`, `void` `Unit#`; an aggregate
    /// result is written to an address before the arguments, and a
    /// dynamic call takes the function's address first.
    fn extern_shape(&self, e: &ExternDecl) -> R<()> {
        let rep = |c: &CType| match c {
            CType::Scalar(s) if s.is_float() => Type::double(),
            CType::Scalar(CTy::Void) => Type::unit(),
            _ => Type::int(),
        };
        let ct = self.p.ctypes();
        if e.link.is_some() && e.c_sig.is_none() && e.kind != ExternKind::Addr {
            return Err("a link name needs a C signature".into());
        }
        let sig = match (&e.kind, &e.c_sig) {
            (ExternKind::Call, None) => return Ok(()),
            (ExternKind::Addr, sig) => {
                if let Some(s) = sig {
                    ct.check_sig(s, &e.kind)?;
                }
                if !e.params.is_empty() || !e.ret.alpha_eq(&Type::int()) {
                    return Err("an address takes no parameters and is `Int#`".into());
                }
                return Ok(());
            }
            (_, None) => return Err("needs a C signature".into()),
            (_, Some(s)) => s,
        };
        ct.check_sig(sig, &e.kind)?;
        let agg_ret = sig.ret.is_agg();
        let ret = if agg_ret { Type::unit() } else { rep(&sig.ret) };
        if let ExternKind::Callback(h) = &e.kind {
            if e.params.len() != 1 || !e.ret.alpha_eq(&Type::int()) {
                return Err("a callback takes its environment and is `Int#`".into());
            }
            let env = &e.params[0];
            if self.kind(env)? != Kind::Type {
                return Err(format!(
                    "the environment `{env}` of a callback is not a shareable boxed value"
                ));
            }
            let mut want = vec![env.clone()];
            if agg_ret {
                want.push(Type::int());
            }
            want.extend(sig.params.iter().map(rep));
            let shown = want
                .iter()
                .rev()
                .fold(ret.clone(), |t, a| Type::fun(Mult::Many, a.clone(), t));
            let Some(b) = self.p.bind(h) else {
                return Err(format!("unknown handler `{h}`"));
            };
            let (args, res) = b.ty.split_fun();
            let lams = crate::ww::split_fun(&b.expr);
            if args.len() != want.len()
                || !args
                    .iter()
                    .zip(&want)
                    .all(|((m, a), w)| *m == Mult::Many && a.alpha_eq(w))
                || !res.alpha_eq(&ret)
                || !lams.0.is_empty()
                || lams.1.len() != want.len()
            {
                return Err(format!(
                    "handler `{h}` must be a function of {} parameters of type `{shown}`",
                    want.len()
                ));
            }
            return Ok(());
        }
        let mut want: Vec<(Type, String)> = Vec::new();
        if e.kind == ExternKind::Dynamic {
            want.push((Type::int(), "the function's address".into()));
        }
        if agg_ret {
            want.push((Type::int(), "the address of the result".into()));
        }
        for c in &sig.params {
            want.push((rep(c), format!("C `{c}`")));
        }
        if e.params.len() != want.len() {
            return Err("the C signature has a different number of parameters".into());
        }
        for (t, (w, what)) in e.params.iter().zip(&want) {
            if !t.alpha_eq(w) {
                return Err(format!("parameter `{t}` cannot be passed as {what}"));
            }
        }
        if !e.ret.alpha_eq(&ret) {
            return Err(format!(
                "result `{}` cannot be returned as C `{}`",
                e.ret, sig.ret
            ));
        }
        Ok(())
    }

    fn data(&mut self, d: &DataDecl) -> R<()> {
        self.tyvars.clear();
        for (v, k) in &d.params {
            if *k == Kind::Unboxed {
                return Err(format!("type parameter `{}` cannot have kind #", v.name));
            }
            self.tyvars.push((v.clone(), k.clone()));
        }
        for c in &d.ctors {
            if c.strict.len() != c.fields.len() {
                return Err(format!(
                    "constructor `{}`: strictness flags do not match fields",
                    c.name
                ));
            }
            for f in &c.fields {
                let k = self.kind(f)?;
                if matches!(k, Kind::Arrow(..)) {
                    return Err(format!(
                        "field type `{f}` of `{}` is not a type of values",
                        c.name
                    ));
                }
            }
        }
        if d.newtype && (d.ctors.len() != 1 || d.ctors[0].fields.len() != 1) {
            return Err("a newtype must have exactly one constructor with one field".into());
        }
        self.tyvars.clear();
        Ok(())
    }

    // ---- kinds ----

    fn tyvar_kind(&self, v: &TyVar) -> R<Kind> {
        self.tyvars
            .iter()
            .rev()
            .find(|(x, _)| x == v)
            .map(|(_, k)| k.clone())
            .ok_or_else(|| format!("type variable `{}` is not in scope", v.name))
    }

    /// Kind of a type of values (Type, LType or #).
    fn type_kind(&self, t: &Type) -> R<Kind> {
        let k = self.kind(t)?;
        if matches!(k, Kind::Arrow(..)) {
            return Err(format!("`{t}` is not a type of values (kind {k})"));
        }
        Ok(k)
    }

    fn kind(&self, t: &Type) -> R<Kind> {
        match t {
            Type::Var(v) => self.tyvar_kind(v),
            Type::Any => Ok(Kind::Type),
            Type::Fun(_, a, b) => {
                self.type_kind(a)?;
                self.type_kind(b)?;
                Ok(Kind::Type)
            }
            Type::Forall(v, k, b) => {
                let mut inner = Linter {
                    p: self.p,
                    errs: vec![],
                    ix: self.ix,
                    vars: HashMap::new(),
                    tyvars: self.tyvars.clone(),
                    inconsistent: HashSet::new(),
                    visiting: self.visiting.clone(),
                };
                inner.tyvars.push((v.clone(), k.clone()));
                inner.type_kind(b)
            }
            Type::App(h, args) => {
                let hk = self.kind(h)?;
                self.apply_kind(hk, args, t)
            }
            Type::Con(c, args) => {
                let builtin = match c.as_str() {
                    INT | DOUBLE | UNIT => Some((0, Kind::Unboxed)),
                    BYTES => Some((0, Kind::Type)),
                    ARRAY => Some((1, Kind::Type)),
                    _ => None,
                };
                if let Some((n, k)) = builtin {
                    if args.len() != n {
                        return Err(format!("`{c}` takes {n} type arguments"));
                    }
                    if c == ARRAY {
                        let ek = self.type_kind(&args[0])?;
                        if ek == Kind::Unboxed {
                            return Err("array elements must be boxed".into());
                        }
                        return Ok(ek);
                    }
                    return Ok(k);
                }
                if c == ARROW {
                    // The function type constructor partially applied
                    // (`(->) r`): its arguments are boxed types.
                    if args.len() > 2 {
                        return Err(format!("`{c}` takes 2 type arguments"));
                    }
                    for a in args {
                        let ak = self.kind(a)?;
                        if !ak.sub(&Kind::Type) {
                            return Err(format!(
                                "type argument `{a}` of `{c}` has kind {ak}, expected Type"
                            ));
                        }
                    }
                    let mut k = Kind::Type;
                    for _ in args.len()..2 {
                        k = Kind::Arrow(Box::new(Kind::Type), Box::new(k));
                    }
                    return Ok(k);
                }
                if crate::cpr::is_utup(c) {
                    // Unboxed tuples (06-ir.md §1.7) hold values of any kind
                    // and are never bound: kind #.
                    for a in args {
                        self.type_kind(a)?;
                    }
                    return Ok(Kind::Unboxed);
                }
                let Some(d) = self.data_decl(c) else {
                    return Err(format!("unknown type constructor `{c}`"));
                };
                if args.len() > d.params.len() {
                    return Err(format!(
                        "`{c}` takes {} type arguments, got {}",
                        d.params.len(),
                        args.len()
                    ));
                }
                for (a, (_, pk)) in args.iter().zip(&d.params) {
                    let ak = self.arg_kind(a, pk)?;
                    if !ak.sub(pk) {
                        return Err(format!(
                            "type argument `{a}` of `{c}` has kind {ak}, expected {pk}"
                        ));
                    }
                }
                if args.len() < d.params.len() {
                    // Partial application: an arrow kind.
                    let mut k = Kind::Type;
                    for (_, pk) in d.params[args.len()..].iter().rev() {
                        k = Kind::Arrow(Box::new(pk.clone()), Box::new(k));
                    }
                    return Ok(k);
                }
                Ok(self.data_kind(d, args))
            }
        }
    }

    /// The kind of the type argument `a` where kind `want` is expected:
    /// `Any` stands for a type of any kind (an erased existential type
    /// constructor, FEAT-0146), as GHC's `Any :: k`.
    fn arg_kind(&self, a: &Type, want: &Kind) -> R<Kind> {
        match a {
            Type::Any => Ok(want.clone()),
            _ => self.kind(a),
        }
    }

    fn apply_kind(&self, mut k: Kind, args: &[Type], t: &Type) -> R<Kind> {
        for a in args {
            match k {
                Kind::Arrow(pk, rk) => {
                    let ak = self.arg_kind(a, &pk)?;
                    if !ak.sub(&pk) {
                        return Err(format!(
                            "in `{t}`: argument `{a}` has kind {ak}, expected {pk}"
                        ));
                    }
                    k = *rk;
                }
                _ => {
                    return Err(format!(
                        "`{t}` applies a type that is not a type constructor"
                    ));
                }
            }
        }
        Ok(k)
    }

    /// Kind of a fully applied data type: LType when declared linear or when
    /// a field is linear (03-type-system.md §1.1).
    fn data_kind(&self, d: &DataDecl, args: &[Type]) -> Kind {
        if d.linear {
            return Kind::LType;
        }
        // The kind of a data type without parameters is remembered. Only
        // the outermost computation is: one inside assumes that the types
        // being computed are not linear (a cycle), which may be wrong for
        // the types in the cycle until the outermost one is done.
        let pos = d
            .params
            .is_empty()
            .then(|| self.ix.datas.get(&d.name).copied())
            .flatten()
            .filter(|&k| std::ptr::eq(&self.p.datas[k], d));
        if let Some(k) = pos
            && let Some(kind) = self.ix.kinds.borrow().get(&k)
        {
            return kind.clone();
        }
        if self.visiting.borrow().contains(&d.name) {
            return Kind::Type;
        }
        let outermost = self.visiting.borrow().is_empty();
        self.visiting.borrow_mut().push(d.name.clone());
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|p| p.0.clone())
            .zip(args.iter().cloned())
            .collect();
        let mut k = Kind::Type;
        'fields: for c in &d.ctors {
            for f in &c.fields {
                let linear = if s.is_empty() {
                    self.field_linear(f)
                } else {
                    self.field_linear(&f.subst_all(&s))
                };
                if linear {
                    k = Kind::LType;
                    break 'fields;
                }
            }
        }
        self.visiting.borrow_mut().pop();
        if outermost && let Some(p) = pos {
            self.ix.kinds.borrow_mut().insert(p, k.clone());
        }
        k
    }

    fn field_linear(&self, t: &Type) -> bool {
        match t {
            Type::Con(c, args) => match self.data_decl(c) {
                Some(d) if args.len() == d.params.len() => self.data_kind(d, args) == Kind::LType,
                _ => c == ARRAY && args.first().is_some_and(|a| self.field_linear(a)),
            },
            _ => matches!(self.kind(t), Ok(Kind::LType)),
        }
    }

    // ---- expressions ----

    fn bind_var(&mut self, b: &Binder) -> R<()> {
        let k = self.type_kind(&b.ty)?;
        if b.mult == Mult::Many && k == Kind::LType {
            return Err(format!(
                "U-Bind: `{}` has linear type {} but is bound with multiplicity ω",
                b.id.name, b.ty
            ));
        }
        if self.vars.contains_key(&b.id.id) {
            return Err(format!(
                "variable `{}` (#{}) is bound twice",
                b.id.name, b.id.id
            ));
        }
        self.vars
            .insert(b.id.id, (b.id.clone(), b.mult, b.ty.clone()));
        Ok(())
    }

    /// Checks the usage of a binder that goes out of scope.
    fn check_usage(&mut self, b: &Binder, used: Mult) -> R<()> {
        self.vars.remove(&b.id.id);
        if self.inconsistent.remove(&b.id.id) && b.mult != Mult::Many {
            return Err(format!(
                "linear variable `{}` is used differently in the branches of a case",
                b.id.name
            ));
        }
        match (b.mult, used) {
            (Mult::One, Mult::One) | (Mult::Zero, Mult::Zero) | (Mult::Many, _) => Ok(()),
            (Mult::One, Mult::Zero) => {
                Err(format!("linear variable `{}` is never used", b.id.name))
            }
            (Mult::One, _) => Err(format!(
                "linear variable `{}` is used more than once",
                b.id.name
            )),
            (Mult::Zero, _) => Err(format!(
                "erased variable `{}` (multiplicity 0) is used",
                b.id.name
            )),
        }
    }

    fn expect(&self, what: &str, got: &Type, want: &Type) -> R<()> {
        if got.alpha_eq(want) {
            Ok(())
        } else {
            Err(format!("{what} has type {got}, expected {want}"))
        }
    }

    fn expr(&mut self, e: &Expr) -> R<(Type, Usage)> {
        match e {
            Expr::Var(v) => match self.vars.get(&v.id) {
                Some((id, _, t)) if id.name == v.name => Ok((t.clone(), Usage::one(v))),
                _ => Err(format!("variable `{}` (#{}) is not in scope", v.name, v.id)),
            },
            Expr::Global(g) => match self
                .ix
                .globals
                .get(g.as_str())
                .map(|&k| &self.p.binds[k].ty)
            {
                Some(t) => Ok(((*t).clone(), Usage::default())),
                None => Err(format!("unknown global `{g}`")),
            },
            Expr::Lit(l) => Ok((l.ty(), Usage::default())),
            Expr::Con(c, targs, args) => {
                let Some((d, i)) = self.ctor_decl(c) else {
                    return Err(format!("unknown constructor `{c}`"));
                };
                if targs.len() != d.params.len() {
                    return Err(format!(
                        "constructor `{c}` needs {} type arguments, got {}",
                        d.params.len(),
                        targs.len()
                    ));
                }
                for (a, (_, pk)) in targs.iter().zip(&d.params) {
                    let ak = self.arg_kind(a, pk)?;
                    // Unboxed tuples take arguments of any kind.
                    if !ak.sub(pk) && !crate::cpr::is_utup(c) {
                        return Err(format!(
                            "type argument `{a}` of `{c}` has kind {ak}, expected {pk}"
                        ));
                    }
                }
                let k = &d.ctors[i];
                if args.len() != k.fields.len() {
                    return Err(format!(
                        "constructor `{c}` has {} fields, got {} arguments",
                        k.fields.len(),
                        args.len()
                    ));
                }
                let s: Vec<(TyVar, Type)> = d
                    .params
                    .iter()
                    .map(|p| p.0.clone())
                    .zip(targs.iter().cloned())
                    .collect();
                let mut u = Usage::default();
                for (j, (a, f)) in args.iter().zip(&k.fields).enumerate() {
                    let (t, ua) = self.expr(a)?;
                    self.expect(&format!("field {j} of `{c}`"), &t, &f.subst_all(&s))?;
                    u = u.add(ua);
                }
                Ok((Type::Con(d.name.clone(), targs.clone()), u))
            }
            Expr::App(f, a) => {
                let (tf, uf) = self.expr(f)?;
                let Type::Fun(m, pa, rb) = tf else {
                    return Err(format!("applying a value of non-function type {tf}"));
                };
                let (ta, ua) = self.expr(a)?;
                self.expect("argument", &ta, &pa)?;
                Ok((*rb, uf.add(ua.scale(m))))
            }
            Expr::TyApp(f, t) => {
                let (tf, uf) = self.expr(f)?;
                let Type::Forall(v, k, b) = tf else {
                    return Err(format!("type application of a value of type {tf}"));
                };
                let tk = self.arg_kind(t, &k)?;
                if !tk.sub(&k) {
                    return Err(format!("type argument `{t}` has kind {tk}, expected {k}"));
                }
                Ok((b.subst(&v, t), uf))
            }
            Expr::Lam(b, body) => {
                self.bind_var(b)?;
                let (tb, mut ub) = self.expr(body)?;
                let used = ub.remove(&b.id);
                self.check_usage(b, used)?;
                // Making the closure does not run the body: a body that
                // diverges does not make the lambda diverge (BUG-0047).
                ub.bottom = false;
                Ok((Type::fun(b.mult, b.ty.clone(), tb), ub))
            }
            Expr::TyLam(v, k, body) => {
                if *k == Kind::Unboxed {
                    return Err(format!("type variable `{}` cannot have kind #", v.name));
                }
                self.tyvars.push((v.clone(), k.clone()));
                let r = self.expr(body);
                self.tyvars.pop();
                let (t, u) = r?;
                Ok((Type::Forall(v.clone(), k.clone(), Box::new(t)), u))
            }
            Expr::Let(Bind::NonRec(b, rhs), body) => {
                let (tr, ur) = self.expr(rhs)?;
                self.expect(&format!("right-hand side of `{}`", b.id.name), &tr, &b.ty)?;
                if !rhs.is_value() {
                    let k = self.type_kind(&b.ty)?;
                    if k == Kind::LType || ur.map.iter().any(|(v, _)| self.is_linear(*v)) {
                        return Err(format!(
                            "Strict-Linear: lazy `let {}` would capture a linear value (use `let!`)",
                            b.id.name
                        ));
                    }
                    if k == Kind::Unboxed {
                        return Err(format!(
                            "lazy `let {}` of unboxed type {} (use `let!`)",
                            b.id.name, b.ty
                        ));
                    }
                }
                self.bind_var(b)?;
                let (tb, mut ub) = self.expr(body)?;
                let used = ub.remove(&b.id);
                self.check_usage(b, used)?;
                Ok((tb, ub.add(ur.scale(b.mult))))
            }
            Expr::Let(Bind::Rec(bs), body) => {
                for (b, _) in bs {
                    if b.mult != Mult::Many {
                        return Err(format!(
                            "recursive binding `{}` must have multiplicity ω",
                            b.id.name
                        ));
                    }
                    self.bind_var(b)?;
                }
                let mut u = Usage::default();
                for (b, rhs) in bs {
                    let (tr, ur) = self.expr(rhs)?;
                    self.expect(&format!("right-hand side of `{}`", b.id.name), &tr, &b.ty)?;
                    if !rhs.is_value() && self.type_kind(&b.ty)? == Kind::Unboxed {
                        return Err(format!("recursive binding `{}` of unboxed type", b.id.name));
                    }
                    u = u.add(ur.scale(Mult::Many));
                }
                let (tb, ub) = self.expr(body)?;
                let mut u = u.add(ub);
                for (b, _) in bs {
                    u.remove(&b.id);
                    self.vars.remove(&b.id.id);
                }
                // Linear variables captured by recursive bindings are used ω.
                for (v, m) in &u.map {
                    if *m == Mult::Many && self.is_linear(*v) {
                        let name = self.vars[v].0.name.clone();
                        return Err(format!(
                            "linear variable `{name}` is captured by a recursive binding"
                        ));
                    }
                }
                Ok((tb, u))
            }
            Expr::LetStrict(b, rhs, body) => {
                let (tr, ur) = self.expr(rhs)?;
                self.expect(&format!("right-hand side of `{}`", b.id.name), &tr, &b.ty)?;
                self.bind_var(b)?;
                let (tb, mut ub) = self.expr(body)?;
                let used = ub.remove(&b.id);
                self.check_usage(b, used)?;
                // Like `case`: evaluated once; the result may only be
                // duplicated when it cannot carry linear resources.
                let m = self.consumption(b);
                Ok((tb, ub.add(ur.scale(m))))
            }
            Expr::Case(scrut, b, res, alts) => self.case(scrut, b, res, alts),
            Expr::Cast(e, t) => {
                let (te, u) = self.expr(e)?;
                self.cast_ok(&te, t)?;
                Ok((t.clone(), u))
            }
            Expr::Prim(op, targs, args) => {
                if targs.len() != op.ty_arity() {
                    return Err(format!(
                        "`{}` takes {} type arguments",
                        op.name(),
                        op.ty_arity()
                    ));
                }
                for t in targs {
                    if self.type_kind(t)? == Kind::Unboxed {
                        return Err(format!("`{}` needs a boxed type argument", op.name()));
                    }
                }
                let (ps, r) = op.signature(targs);
                if ps.len() != args.len() {
                    return Err(format!(
                        "`{}` takes {} arguments, got {}",
                        op.name(),
                        ps.len(),
                        args.len()
                    ));
                }
                let mut u = Usage::default();
                for (i, (a, p)) in args.iter().zip(&ps).enumerate() {
                    let (t, ua) = self.expr(a)?;
                    self.expect(&format!("argument {i} of `{}`", op.name()), &t, p)?;
                    // The action and the handler of `catch` may run any
                    // number of times (the handler maybe never): they
                    // cannot capture linear values (06-ir.md §1.8), nor
                    // can those of `cleanup`, which become the closures of
                    // a `catch` or are dropped (`opt::resolve_cleanups`).
                    // That they diverge (a handler that raises again) does
                    // not make the `catch` diverge: it returns when the
                    // action does.
                    let ua = if matches!(op, PrimOp::Catch | PrimOp::Cleanup) && i < 2 {
                        let mut ua = ua.scale(Mult::Many);
                        ua.bottom = false;
                        ua
                    } else {
                        ua
                    };
                    u = u.add(ua);
                }
                // `raise` and `raise_io` diverge, as `panic` does.
                if matches!(op, PrimOp::Raise | PrimOp::RaiseIO) {
                    u = u.add(Usage::bottom());
                }
                Ok((r, u))
            }
            Expr::Extern(name, args) => {
                let Some(d) = self.p.extern_decl(name) else {
                    return Err(format!("undeclared extern `{name}`"));
                };
                if d.params.len() != args.len() {
                    return Err(format!(
                        "extern `{name}` takes {} arguments, got {}",
                        d.params.len(),
                        args.len()
                    ));
                }
                let mut u = Usage::default();
                for (i, (a, p)) in args.iter().zip(&d.params).enumerate() {
                    let (t, ua) = self.expr(a)?;
                    self.expect(&format!("argument {i} of `{name}`"), &t, p)?;
                    u = u.add(ua);
                }
                Ok((d.ret.clone(), u))
            }
            Expr::Panic(_, t) => {
                self.type_kind(t)?;
                Ok((t.clone(), Usage::bottom()))
            }
        }
    }

    /// How often the evaluated expression bound to `b` (by `let!` or
    /// `case`) is used: `b`'s multiplicity, except that values that cannot
    /// hold linear resources (no closures inside) count as used once.
    fn consumption(&self, b: &Binder) -> Mult {
        if b.mult == Mult::Many && !self.resource_free(&b.ty, &mut Vec::new()) {
            Mult::Many
        } else {
            Mult::One
        }
    }

    /// True if values of type `t` never contain closures (or values of
    /// unknown type), so they cannot capture linear variables.
    fn resource_free(&self, t: &Type, visiting: &mut Vec<String>) -> bool {
        match t {
            Type::Con(c, args) => {
                if t.is_unboxed() || c == BYTES {
                    return true;
                }
                if c == ARRAY {
                    return args.iter().all(|a| self.resource_free(a, visiting));
                }
                let Some(d) = self.data_decl(c) else {
                    return false;
                };
                if args.len() != d.params.len() {
                    return false;
                }
                if visiting.contains(c) {
                    return true;
                }
                visiting.push(c.clone());
                let s: Vec<(TyVar, Type)> = d
                    .params
                    .iter()
                    .map(|p| p.0.clone())
                    .zip(args.iter().cloned())
                    .collect();
                let ok = d.ctors.iter().all(|k| {
                    k.fields
                        .iter()
                        .all(|f| self.resource_free(&f.subst_all(&s), visiting))
                });
                visiting.pop();
                ok
            }
            _ => false,
        }
    }

    fn is_linear(&self, v: u32) -> bool {
        self.vars.get(&v).is_some_and(|(_, m, _)| *m == Mult::One)
    }

    fn case(&mut self, scrut: &Expr, b: &Binder, res: &Type, alts: &[Alt]) -> R<(Type, Usage)> {
        let (ts, us) = self.expr(scrut)?;
        self.expect("scrutinee", &ts, &b.ty)?;
        self.type_kind(res)?;
        self.bind_var(b)?;
        let data = match &b.ty {
            Type::Con(c, args) => self.data_decl(c).map(|d| (d, args.clone())),
            _ => None,
        };
        let mut seen: Vec<&AltCon> = Vec::new();
        let mut usages = Vec::new();
        for a in alts {
            if seen.iter().any(|x| match (*x, &a.con) {
                (AltCon::Con(c, _), AltCon::Con(d, _)) => c == d,
                (x, y) => x == y,
            }) {
                return Err("duplicate case alternative".into());
            }
            seen.push(&a.con);
            let mut fields: &[Binder] = &[];
            match &a.con {
                AltCon::Default => {}
                AltCon::Int(_) => {
                    if !b.ty.alpha_eq(&Type::int()) {
                        return Err(format!("integer pattern on a scrutinee of type {}", b.ty));
                    }
                }
                AltCon::Con(c, bs) => {
                    let Some((d, args)) = &data else {
                        return Err(format!(
                            "constructor pattern `{c}` on a scrutinee of type {}",
                            b.ty
                        ));
                    };
                    let Some(k) = d.ctors.iter().find(|k| &k.name == c) else {
                        return Err(format!(
                            "constructor `{c}` does not belong to type {}",
                            b.ty
                        ));
                    };
                    if args.len() != d.params.len() {
                        return Err(format!("scrutinee type {} is not fully applied", b.ty));
                    }
                    if bs.len() != k.fields.len() {
                        return Err(format!(
                            "pattern `{c}` binds {} fields, constructor has {}",
                            bs.len(),
                            k.fields.len()
                        ));
                    }
                    let s: Vec<(TyVar, Type)> = d
                        .params
                        .iter()
                        .map(|p| p.0.clone())
                        .zip(args.iter().cloned())
                        .collect();
                    for (fb, ft) in bs.iter().zip(&k.fields) {
                        self.expect(
                            &format!("pattern variable `{}`", fb.id.name),
                            &fb.ty,
                            &ft.subst_all(&s),
                        )?;
                        self.bind_var(fb)?;
                    }
                    fields = bs;
                }
            }
            let (t, mut u) = self.expr(&a.rhs)?;
            self.expect("case alternative", &t, res)?;
            for fb in fields {
                let used = u.remove(&fb.id);
                if !u.bottom {
                    self.check_usage(fb, used)?;
                } else {
                    self.vars.remove(&fb.id.id);
                }
            }
            // The case binder: when the fields carry the value, a linear
            // binder must not be used as well.
            let ub = u.remove(&b.id);
            if !u.bottom && b.mult == Mult::One {
                let ok = if fields.iter().any(|f| f.mult == Mult::One) {
                    ub == Mult::Zero
                } else if matches!(a.con, AltCon::Default) {
                    ub == Mult::One
                } else {
                    ub != Mult::Many
                };
                if !ok {
                    return Err(format!(
                        "linear case binder `{}` is used incorrectly",
                        b.id.name
                    ));
                }
            } else if !u.bottom && b.mult == Mult::Zero && ub != Mult::Zero {
                return Err(format!("erased case binder `{}` is used", b.id.name));
            }
            usages.push(u);
        }
        self.vars.remove(&b.id.id);
        let (u, mismatched) = Usage::join(usages);
        for v in mismatched {
            if self.is_linear(v) {
                self.inconsistent.insert(v);
            }
        }
        let m = self.consumption(b);
        Ok((res.clone(), us.scale(m).add(u)))
    }

    fn cast_ok(&self, from: &Type, to: &Type) -> R<()> {
        if from.alpha_eq(to) {
            return Ok(());
        }
        let kf = self.type_kind(from)?;
        let kt = self.type_kind(to)?;
        if kf == Kind::Unboxed || kt == Kind::Unboxed {
            return Err(format!(
                "cast between {from} and {to}: unboxed types cannot be cast"
            ));
        }
        if kf != kt {
            return Err(format!(
                "cast from {from} ({kf}) to {to} ({kt}) changes linearity"
            ));
        }
        if let (Type::Fun(_, a1, r1), Type::Fun(_, a2, r2)) = (strip_forall(from), strip_forall(to))
        {
            if a1.is_unboxed() != a2.is_unboxed() || a1.rep() != a2.rep() || r1.rep() != r2.rep() {
                return Err(format!(
                    "cast from {from} to {to} changes the calling convention"
                ));
            }
            if matches!(**r1, Type::Fun(..)) && matches!(**r2, Type::Fun(..)) {
                return self.cast_ok(r1, r2);
            }
        }
        Ok(())
    }
}

fn strip_forall(t: &Type) -> &Type {
    match t {
        Type::Forall(_, _, b) => strip_forall(b),
        t => t,
    }
}
