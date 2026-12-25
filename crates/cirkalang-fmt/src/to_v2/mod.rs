//! `cirka fmt --to-v2` (ADR-167, 12-cirkalang.md §9.1): a module of the
//! legacy syntax in the v2 syntax, with the same meaning.
//!
//! The converter makes from the legacy AST the AST that the v2 parser
//! makes from the converted text ([`Convert`]), prints it with the v2
//! printer, and checks that the text parses back to it. The forms differ
//! where the v2 syntax writes something otherwise: a function is a header
//! and one body (its clauses a `match`, [`clauses`]), and a few
//! expressions have one form ([`sugar`]). The names that legacy types
//! bind implicitly are written in brackets, with the sorts that the
//! elaborator found when they are `Type` or `LType` ([`analyze_legacy`]).
//! A variable that a legacy `impl` declares with the type of a value
//! (`impl {n : Int} ->`), which it passes at run time, is `many`: the
//! `implicit` of the v2 syntax is erased (open item 19 of 12-cirkalang.md
//! §9.1). What the v2 syntax cannot write is reported (E1012), all of it.

mod clauses;
mod names;
mod sugar;

use crate::{FmtError, cannot_print, check, print};
use cirka_diagnostics::{Diagnostic, FileId, Severity, SourceMap, Span};
use cirkalang_elab::tt;
use cirkalang_resolve::rast::{self, AutoBoundSite, GName};
use cirkalang_resolve::{Loader, Options, TestMode, resolve_program};
use cirkalang_syntax::ast::*;
use cirkalang_syntax::{Syntax, is_v2_keyword, parse_with_surface};
use std::collections::{HashMap, HashSet};

/// What the converter knows of a legacy module from its resolution and
/// elaboration ([`analyze_legacy`]).
#[derive(Clone, Debug, Default)]
pub struct LegacyInfo {
    /// The names that a type binds implicitly, by the position of the type
    /// (of the head of an `impl`), in order, with their sorts.
    auto_bound: HashMap<Span, Vec<(String, Sort)>>,
    /// The names of the globals of the program (unqualified).
    globals: HashSet<String>,
    /// The variables that an `impl` declares with a sort (`impl {n : Int}
    /// ->`), by their places: whether the elaborator passes each at run
    /// time. Empty when the module was not elaborated: the sorts as they
    /// are written decide then ([`erased_by_sort`]).
    impl_runtime: HashMap<Span, bool>,
}

/// The sort of a name that a legacy type binds implicitly, as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    /// `_`: inferred.
    Inferred,
    Type,
    LType,
}

/// Resolves the legacy module `text` (the file `root`), with its imports
/// from `loader`, and records what [`to_v2`] needs: the names that its
/// types bind implicitly. With `sorts`, the program is also elaborated
/// for their sorts (`Type` or `LType`; `_` when elaboration fails) and
/// for the multiplicities of the variables that its `impl`s declare with
/// a sort. `Err`: the module does not resolve (its errors).
pub fn analyze_legacy(
    sm: &mut SourceMap,
    root: FileId,
    text: &str,
    loader: &mut dyn Loader,
    sorts: bool,
) -> Result<LegacyInfo, Vec<Diagnostic>> {
    let opts = Options {
        tests: TestMode::Check,
        syntax: Syntax::Legacy,
        record_auto_bound: true,
        ..Options::default()
    };
    let rp = resolve_program(sm, root, text, loader, &opts)?;
    // The variables that the `impl`s of the module declare with a sort:
    // their dictionaries, positions and places.
    let declared: Vec<(GName, usize, Span)> = rp
        .modules
        .iter()
        .filter(|m| m.file == root)
        .flat_map(|m| &m.items)
        .filter_map(|it| match it {
            rast::Item::Impl(i) => Some(i),
            _ => None,
        })
        .flat_map(|i| {
            i.vars
                .iter()
                .enumerate()
                .filter(|(_, v)| v.kind.is_some() && v.mult.is_none())
                .map(move |(k, v)| (i.name, k, v.span))
        })
        .collect();
    let elab =
        if sorts && (rp.auto_bound.iter().any(|a| a.site.file == root) || !declared.is_empty()) {
            let e = cirkalang_elab::elaborate(&rp);
            if e.diags.iter().any(Diagnostic::is_error) {
                None
            } else {
                e.program
            }
        } else {
            None
        };
    let mut info = LegacyInfo {
        globals: rp.globals.iter().map(|g| g.name.clone()).collect(),
        ..LegacyInfo::default()
    };
    for a in rp.auto_bound.iter().filter(|a| a.site.file == root) {
        let found = match (&elab, a.global, a.kind) {
            (Some(p), Some(g), AutoBoundSite::Signature) => sorts_of(p, g, &a.names),
            _ => None,
        };
        let names = a
            .names
            .iter()
            .enumerate()
            .map(|(k, (n, _))| {
                let s = found.as_ref().map_or(Sort::Inferred, |f| f[k]);
                (n.clone(), s)
            })
            .collect();
        info.auto_bound.insert(a.site, names);
    }
    if let Some(p) = &elab {
        for (dict, k, span) in declared {
            if let Some(m) = impl_var_mult(p, dict, k) {
                info.impl_runtime.insert(span, m != tt::Mult::Zero);
            }
        }
    }
    Ok(info)
}

/// The multiplicity of the `k`th variable of the `impl` whose dictionary
/// is `dict` (its `k`th implicit binder).
fn impl_var_mult(p: &tt::Program, dict: GName, k: usize) -> Option<tt::Mult> {
    let tt::Global::Def { ty, .. } = p.get(dict) else {
        return None;
    };
    let mut cur = ty;
    for _ in 0..k {
        let tt::Term::Pi(_, _, _, _, cod) = cur else {
            return None;
        };
        cur = cod;
    }
    match cur {
        tt::Term::Pi(_, m, tt::Icit::Impl, _, _) => Some(*m),
        _ => None,
    }
}

/// The sort `k` of a variable of a legacy `impl`, as it is written, makes
/// the variable erased: `Type`, `LType` or a function sort ending in one
/// of them (spec-v0.0.6.md §1.2). Used when the module is not elaborated
/// (`--no-sorts`, or errors), which also takes `_` to be erased (only the
/// head of the `impl` decides it, BUG-0072): a type alias of a sort, or a
/// `_` that is the type of a value, is then converted wrongly, and the v2
/// compiler reports it (E1240 at a `many` type, E0304 where a method uses
/// an erased value).
fn erased_by_sort(k: &Expr) -> bool {
    match &k.kind {
        ExprKind::Type | ExprKind::LType | ExprKind::Wildcard => true,
        ExprKind::Pi { cod, .. } => erased_by_sort(cod),
        _ => false,
    }
}

/// The sorts of the names `names` that the type of `g` binds implicitly
/// first (after the parameters of its data type), when the elaborator
/// found them all.
fn sorts_of(p: &tt::Program, g: GName, names: &[(String, Span)]) -> Option<Vec<Sort>> {
    let (ty, skip) = match p.get(g) {
        tt::Global::Data { ty, nparams, .. } | tt::Global::Con { ty, nparams, .. } => {
            (ty, *nparams)
        }
        tt::Global::Def { ty, .. }
        | tt::Global::Prim { ty, .. }
        | tt::Global::Extern { ty, .. } => (ty, 0),
        tt::Global::Missing => return None,
    };
    let mut cur = ty;
    for _ in 0..skip {
        let tt::Term::Pi(_, _, _, _, cod) = cur else {
            return None;
        };
        cur = cod;
    }
    let mut out = Vec::new();
    for (n, _) in names {
        let tt::Term::Pi(x, _, tt::Icit::Impl, dom, cod) = cur else {
            return None;
        };
        if x.as_ref() != n {
            return None;
        }
        out.push(match dom.as_ref() {
            tt::Term::Type => Sort::Type,
            tt::Term::LType => Sort::LType,
            _ => Sort::Inferred,
        });
        cur = cod;
    }
    Some(out)
}

/// Converts the legacy module `src` (the file `file`) to the v2 syntax,
/// with what [`analyze_legacy`] found of it.
pub fn to_v2(file: FileId, src: &str, info: &LegacyInfo) -> Result<String, FmtError> {
    let (m, surface, errs) = parse_with_surface(Syntax::Legacy, file, src);
    if errs.iter().any(Diagnostic::is_error) {
        return Err(FmtError::Syntax(errs));
    }
    let notes = print::notes(src, &surface);
    let mut c = Convert {
        info,
        diags: Vec::new(),
        multiline: HashSet::new(),
        reported: HashSet::new(),
        deep: false,
    };
    let m = c.module(m);
    if !c.diags.is_empty() {
        c.diags
            .sort_by_key(|d| d.primary_span().map(|s| (s.start, s.end)));
        return Err(FmtError::Unconvertible(c.diags));
    }
    let multiline = std::mem::take(&mut c.multiline);
    let mut p = print::Printer::new(src, file, &surface, notes.clone(), &multiline);
    p.escape_tabs = true;
    let out = print::print_module(&mut p, &m)
        .map_err(|(sp, what)| FmtError::Internal(cannot_print(sp, &what)))?;
    if let Err(e) = check::same_module(file, &m, &notes, None, &out) {
        return Err(match too_deep(file, &m, &out) {
            Some(d) => FmtError::Unconvertible(vec![d]),
            None => FmtError::Internal(e),
        });
    }
    Ok(out)
}

/// The declaration of `m` whose text `out` nests too deeply for the v2
/// parser (E1010): the v2 syntax cannot write it.
fn too_deep(file: FileId, m: &Module, out: &str) -> Option<Diagnostic> {
    let (back, errs) = cirkalang_syntax::parse_v2(file, out);
    let e = errs.iter().find(|e| e.code.as_deref() == Some("E1010"))?;
    let at = e.primary_span().map_or(0, |s| s.start);
    // The declarations before it are printed before it.
    let k = back.decls.iter().filter(|d| d.span.end <= at).count();
    let sp = m
        .decls
        .get(k)
        .map(|d| d.span)
        .filter(|s| !s.is_dummy())
        .unwrap_or(Span::new(file, 0, 0));
    Some(
        Diagnostic::error("this declaration is nested too deeply for the v2 syntax")
            .with_code("E1012")
            .with_label(sp, "more than the v2 parser reads")
            .with_help("split it with `let` or helper functions"),
    )
}

/// Checks that the converted module `out` resolves as a module of the v2
/// syntax, with its imports read from `loader` (in the legacy syntax, as
/// they are until they are converted too). A failure is an error of the
/// converter (nothing is written): the first error, in the converted
/// text `name`.
pub fn check_v2_resolves(
    sm: &mut SourceMap,
    name: &str,
    out: &str,
    loader: &mut dyn Loader,
) -> Result<(), FmtError> {
    let file = sm.add(format!("{name} (converted)"), out.to_string());
    let opts = Options {
        tests: TestMode::Check,
        syntax: Syntax::V2,
        ..Options::default()
    };
    match resolve_program(sm, file, out, loader, &opts) {
        Ok(_) => Ok(()),
        Err(ds) => {
            let first = ds.iter().find(|d| d.is_error());
            let mut d = Diagnostic::new(
                Severity::Bug,
                "`cirka fmt --to-v2` cannot convert this file faithfully",
            );
            if let Some(e) = first {
                let what = format!("the converted text does not resolve: {}", e.message);
                d = match e.primary_span() {
                    Some(sp) => d.with_label(sp, what),
                    None => d.with_note(what),
                };
            }
            Err(FmtError::Internal(
                d.with_note("the file was not changed")
                    .with_help("please report it with the file"),
            ))
        }
    }
}

/// The conversion of a module ([`to_v2`]).
pub(crate) struct Convert<'a> {
    info: &'a LegacyInfo,
    /// What cannot be converted (E1012).
    diags: Vec<Diagnostic>,
    /// The `match`es made from clauses: one arm per line.
    multiline: HashSet<Span>,
    /// The places reported (once each).
    reported: HashSet<(Span, String)>,
    /// The nesting was reported as too deep.
    deep: bool,
}

/// Where a list of declarations is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Top,
    Tests,
    Trait,
    Impl,
    Effect,
}

impl Convert<'_> {
    fn unconvertible(&mut self, at: Span, msg: String, label: impl Into<String>, help: &str) {
        if !self.reported.insert((at, msg.clone())) {
            return;
        }
        self.diags.push(
            Diagnostic::error(msg)
                .with_code("E1012")
                .with_label(at, label)
                .with_help(help.to_string()),
        );
    }

    fn too_deep(&mut self, at: Span) {
        if !self.deep {
            self.deep = true;
            self.unconvertible(
                at,
                "this declaration is nested too deeply for the v2 syntax".into(),
                "nested too deeply",
                "split it with `let` or helper functions",
            );
        }
    }

    /// A name that the module binds: one that the v2 syntax can write
    /// ([`unwritable`]).
    fn bind_name(&mut self, n: &str, sp: Span) {
        if let Some(why) = unwritable(n, true) {
            self.reserved(n, why, sp);
        }
    }

    /// The name of a function, which may be `borrow` or `borrowIO`
    /// (ADR-168).
    fn fn_name(&mut self, n: &str, sp: Span) {
        if !matches!(n, "borrow" | "borrowIO") {
            self.bind_name(n, sp);
        }
    }

    /// A name that the module uses.
    fn use_name(&mut self, q: &QName, sp: Span) {
        if !q.module.is_empty() {
            // (A qualified keyword or `M.===` is a name in the v2 syntax.)
            if let Some(why) = unwritable(&q.name, false) {
                self.reserved(&q.name, why, sp);
            }
            return;
        }
        match q.name.as_str() {
            "borrow" | "borrowIO" => self.unconvertible(
                sp,
                format!(
                    "`{}` is used as a function here, which the v2 syntax writes only as `{} x as a [in r] {{ … }}`",
                    q.name, q.name
                ),
                "used as a function",
                "pass a lambda `\\r, a => …`, or call `Data.Borrow.borrow` by its qualified name",
            ),
            n => {
                if let Some(why) = unwritable(n, true) {
                    self.reserved(n, why, sp);
                }
            }
        }
    }

    /// E1012 for the name `n`, which the v2 syntax cannot write (`why`).
    fn reserved(&mut self, n: &str, why: String, sp: Span) {
        let help = if crate::print::is_op_name(n) {
            "rename the operator in the legacy source (and its uses), then convert again"
        } else {
            "rename it in the legacy source (and its uses), then convert again"
        };
        self.unconvertible(sp, why, "cannot be a name in the v2 syntax", help);
    }

    fn module(&mut self, m: Module) -> Module {
        for i in &m.imports {
            for (n, sp) in i.names.iter().flatten() {
                self.fn_name(n, *sp);
            }
        }
        let decls = self.decls(m.decls, Level::Top);
        Module { decls, ..m }
    }

    /// A list of declarations: each function at its signature (or, in an
    /// `impl`, at its first clause), in the order of the source.
    fn decls(&mut self, ds: Vec<Decl>, level: Level) -> Vec<Decl> {
        enum Slot {
            Decl(Decl),
            Unsigned(String, Span),
        }
        let signed: HashSet<String> = ds
            .iter()
            .filter_map(|d| match &d.kind {
                DeclKind::Sig { names, .. } => Some(names.iter().map(|(n, _)| n.clone())),
                _ => None,
            })
            .flatten()
            .collect();
        let mut slots = Vec::new();
        let mut groups: HashMap<String, Vec<clauses::Clause>> = HashMap::new();
        for d in ds {
            let Decl {
                private,
                origin,
                kind,
                span,
            } = d;
            match kind {
                DeclKind::Clause {
                    name,
                    name_span,
                    pats,
                    rhs,
                    measure,
                } => {
                    let c = clauses::Clause {
                        pats: pats.into_iter().map(|p| self.pat(p)).collect(),
                        rhs: self.expr(rhs),
                        measure: measure.map(|m| self.expr(m)),
                        name: name.clone(),
                        name_span,
                        span,
                    };
                    if !signed.contains(&name) && !groups.contains_key(&name) {
                        slots.push(Slot::Unsigned(name.clone(), name_span));
                    }
                    groups.entry(name).or_default().push(c);
                }
                kind => slots.push(Slot::Decl(Decl {
                    private,
                    origin,
                    kind,
                    span,
                })),
            }
        }
        let mut out = Vec::new();
        for s in slots {
            match s {
                Slot::Unsigned(name, sp) => {
                    let cs = groups.remove(&name).unwrap_or_default();
                    if level == Level::Impl {
                        self.fn_name(&name, sp);
                        out.extend(self.function(None, cs));
                    } else {
                        self.unconvertible(
                            sp,
                            format!("`{name}` has no type signature"),
                            "defined here",
                            "give it a signature",
                        );
                    }
                }
                Slot::Decl(d) => self.decl(d, level, &mut groups, &mut out),
            }
        }
        out
    }

    fn decl(
        &mut self,
        d: Decl,
        level: Level,
        groups: &mut HashMap<String, Vec<clauses::Clause>>,
        out: &mut Vec<Decl>,
    ) {
        let Decl {
            private,
            origin,
            kind,
            span,
        } = d;
        let kind = match kind {
            DeclKind::Sig {
                names,
                ty,
                totality,
                trusted,
            } => {
                let ty = self.typ(ty);
                for (n, sp) in names {
                    self.fn_name(&n, sp);
                    let cs = if level == Level::Effect {
                        None
                    } else {
                        groups.remove(&n)
                    };
                    let mut sig = Decl {
                        private,
                        origin,
                        kind: DeclKind::Sig {
                            names: vec![(n, sp)],
                            ty: ty.clone(),
                            totality,
                            trusted,
                        },
                        span,
                    };
                    match cs {
                        Some(cs) => out.extend(self.function(Some(sig), cs)),
                        None => {
                            if let DeclKind::Sig { ty, .. } = &mut sig.kind {
                                sugar::name_requires_vars(ty);
                            }
                            out.push(sig);
                        }
                    }
                }
                return;
            }
            DeclKind::Clause { .. } => return,
            DeclKind::Fixity { assoc, prec, ops } => {
                for (o, sp) in &ops {
                    self.bind_name(o, *sp);
                }
                DeclKind::Fixity { assoc, prec, ops }
            }
            DeclKind::Prim {
                name,
                name_span,
                ty,
            } => {
                self.bind_name(&name, name_span);
                let ty = self.bodiless(ty);
                DeclKind::Prim {
                    name,
                    name_span,
                    ty,
                }
            }
            DeclKind::Data(dd) => DeclKind::Data(self.data(dd)),
            DeclKind::Test {
                name,
                name_span,
                params,
                body,
            } => {
                let params = params
                    .into_iter()
                    .map(|b| {
                        if let Some(n) = &b.name {
                            self.bind_name(n, b.span);
                        }
                        LamBinder {
                            ty: b.ty.map(|t| self.expr(t)),
                            ..b
                        }
                    })
                    .collect();
                DeclKind::Test {
                    name,
                    name_span,
                    params,
                    body: self.expr(body),
                }
            }
            DeclKind::Tests(ds) => DeclKind::Tests(self.decls(ds, Level::Tests)),
            DeclKind::Extern(x) => DeclKind::Extern(self.extern_block(x)),
            DeclKind::Trait(t) => {
                self.bind_name(&t.name, t.name_span);
                DeclKind::Trait(TraitDecl {
                    context: t.context.into_iter().map(|c| self.expr(c)).collect(),
                    params: self.params(t.params),
                    items: self.decls(t.items, Level::Trait),
                    ..t
                })
            }
            DeclKind::Effect(e) => DeclKind::Effect(EffectDecl {
                params: self.params(e.params),
                ops: self.decls(e.ops, Level::Effect),
                ..e
            }),
            DeclKind::Impl(i) => DeclKind::Impl(self.impl_decl(i)),
            // Only in the v2 syntax.
            k @ DeclKind::Export(_) => k,
        };
        out.push(Decl {
            private,
            origin,
            kind,
            span,
        });
    }

    /// A type written in the source: the names that it binds implicitly
    /// in brackets before it.
    fn typ(&mut self, ty: Expr) -> Expr {
        let site = ty.span;
        let ty = self.expr(ty);
        let Some(names) = self.info.auto_bound.get(&site).cloned() else {
            return ty;
        };
        let mut acc = ty;
        for (n, sort) in names.into_iter().rev() {
            self.bind_name(&n, site);
            let dom = match sort {
                Sort::Inferred => ExprKind::Wildcard,
                Sort::Type => ExprKind::Type,
                Sort::LType => ExprKind::LType,
            };
            acc = Expr {
                kind: ExprKind::Pi {
                    mult: None,
                    implicit: true,
                    names: vec![(n, Span::DUMMY)],
                    dom: Box::new(Expr {
                        kind: dom,
                        span: Span::DUMMY,
                    }),
                    cod: Box::new(acc),
                },
                span: Span::DUMMY,
            };
        }
        acc
    }

    /// The type of a declaration without a body.
    fn bodiless(&mut self, ty: Expr) -> Expr {
        let mut ty = self.typ(ty);
        sugar::name_requires_vars(&mut ty);
        ty
    }

    /// The parameters of a data type, trait or effect, one name each.
    fn params(&mut self, ps: Vec<Param>) -> Vec<Param> {
        let mut out = Vec::new();
        for p in ps {
            let ty = p.ty.map(|t| self.expr(t));
            for (n, sp) in p.names {
                self.bind_name(&n, sp);
                out.push(Param {
                    mult: p.mult,
                    names: vec![(n, sp)],
                    ty: ty.clone(),
                });
            }
        }
        out
    }

    fn data(&mut self, dd: DataDecl) -> DataDecl {
        let params = self.params(dd.params);
        let sig = dd.sig.map(|s| self.typ(s));
        let cons = dd
            .cons
            .into_iter()
            .map(|c| {
                self.bind_name(&c.name, c.span);
                let body = match c.body {
                    // (An `invariant` on an unnamed field is printed as it
                    // is written: its variable is not named.)
                    ConBody::Sig(ty) => ConBody::Sig(self.typ(ty)),
                    ConBody::Fields(fs) => {
                        ConBody::Fields(fs.into_iter().map(|f| self.expr(f)).collect())
                    }
                };
                ConDecl { body, ..c }
            })
            .collect();
        DataDecl {
            params,
            sig,
            cons,
            ..dd
        }
    }

    fn impl_decl(&mut self, i: ImplDecl) -> ImplDecl {
        let site = i.head.span;
        let mut used = HashSet::new();
        names::names_in(&i.head, &mut used);
        for c in &i.context {
            names::names_in(c, &mut used);
        }
        let mut binders: Vec<ImplVar> = i
            .binders
            .into_iter()
            .map(|v| {
                self.bind_name(&v.name, v.span);
                // A variable that the legacy syntax passes at run time by
                // its sort is `many`: `implicit` is erased in the v2
                // syntax (open item 19).
                let many = v.mult.is_none()
                    && match self.info.impl_runtime.get(&v.span) {
                        Some(&runtime) => runtime,
                        None => v.kind.as_ref().is_some_and(|k| !erased_by_sort(k)),
                    };
                // A declared variable that is also a global is the global
                // in a legacy head (spec-v0.0.3.md §2.4), the variable in
                // a v2 one.
                if self.info.globals.contains(&v.name) && used.contains(&v.name) {
                    self.unconvertible(
                        v.span,
                        format!(
                            "the variable `{}` of this `impl` is also a global name used in its head",
                            v.name
                        ),
                        "the legacy syntax reads the global there",
                        "rename the variable",
                    );
                }
                ImplVar {
                    kind: v.kind.map(|k| self.expr(k)),
                    mult: if many { Some(Mult::Many) } else { v.mult },
                    ..v
                }
            })
            .collect();
        // The names that the head binds implicitly: erased, as the legacy
        // syntax binds them (ADR-167; `implicit` is also 0 in an `impl` of
        // the v2 syntax, open item 19).
        for (n, _) in self.info.auto_bound.get(&site).cloned().unwrap_or_default() {
            self.bind_name(&n, site);
            binders.push(ImplVar {
                name: n,
                span: Span::DUMMY,
                mult: Some(Mult::Zero),
                kind: Some(Expr {
                    kind: ExprKind::Wildcard,
                    span: Span::DUMMY,
                }),
            });
        }
        ImplDecl {
            binders,
            context: i.context.into_iter().map(|c| self.expr(c)).collect(),
            head: self.expr(i.head),
            items: self.decls(i.items, Level::Impl),
        }
    }

    fn extern_block(&mut self, x: ExternBlock) -> ExternBlock {
        let sigs = x
            .sigs
            .into_iter()
            .map(|s| {
                self.bind_name(&s.name, s.name_span);
                ExternSig {
                    ty: self.bodiless(s.ty),
                    ..s
                }
            })
            .collect();
        let items = x
            .items
            .into_iter()
            .map(|i| {
                self.bind_name(&i.name, i.name_span);
                let kind = match i.kind {
                    ExternItemKind::Opaque => ExternItemKind::Opaque,
                    ExternItemKind::Alias(t) => ExternItemKind::Alias(self.expr(t)),
                    ExternItemKind::Const { ty, value } => ExternItemKind::Const {
                        ty: self.expr(ty),
                        value: self.expr(value),
                    },
                    ExternItemKind::Enum { repr, consts } => ExternItemKind::Enum {
                        repr: self.expr(repr),
                        consts: consts
                            .into_iter()
                            .map(|c| {
                                self.bind_name(&c.name, c.span);
                                ExternConst {
                                    value: self.expr(c.value),
                                    ..c
                                }
                            })
                            .collect(),
                    },
                    ExternItemKind::Record {
                        union,
                        packed,
                        fields,
                    } => ExternItemKind::Record {
                        union,
                        packed,
                        fields: fields
                            .into_iter()
                            .map(|f| {
                                self.bind_name(&f.name, f.span);
                                ExternField {
                                    ty: self.expr(f.ty),
                                    ..f
                                }
                            })
                            .collect(),
                    },
                };
                ExternItem { kind, ..i }
            })
            .collect();
        ExternBlock { sigs, items, ..x }
    }
}

/// Why the v2 syntax cannot write the name `n` (unqualified when `bare`),
/// if it cannot: a keyword, `===` (its propositional equality) or an
/// operator that holds `/*` or `*/` (which it reserves: ADR-164).
fn unwritable(n: &str, bare: bool) -> Option<String> {
    if bare && is_v2_keyword(n) {
        return Some(format!("`{n}` is a keyword of the v2 syntax"));
    }
    if bare && n == "===" {
        return Some("`===` is the propositional equality of the v2 syntax".into());
    }
    let part = ["/*", "*/"].into_iter().find(|p| n.contains(p))?;
    Some(if n == part {
        format!("`{part}` is reserved in the v2 syntax")
    } else {
        format!("the operator `{n}` contains `{part}`, which the v2 syntax reserves")
    })
}

#[cfg(test)]
mod tests;
