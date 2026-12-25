//! Declarations: the module, functions with their contracts, data types,
//! traits, instances, effects, extern blocks and tests.

use super::expr::name;
use super::{Lvl, Printer, Semis, def_name, mult_word, qname};
use crate::doc::{Doc, Seq, concat, group, nest, nil, text};
use cirka_diagnostics::Span;
use cirkalang_syntax::ast::*;
use cirkalang_syntax::lexer::{Kw, Tok};

/// A declaration as it is printed: a function is its signature and its
/// clause.
enum Item<'d> {
    /// The signature, the clause, and the `export "C"` before it.
    Fn(&'d Decl, Option<&'d Decl>, Option<&'d Decl>),
    Method(&'d Decl),
    Other(&'d Decl),
}

impl<'d> Item<'d> {
    fn span(&self) -> Span {
        match self {
            Item::Fn(_, _, Some(x)) => x.span,
            Item::Fn(d, _, None) | Item::Method(d) | Item::Other(d) => d.span,
        }
    }
}

fn items(decls: &[Decl]) -> Vec<Item<'_>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < decls.len() {
        let d = &decls[i];
        match &d.kind {
            DeclKind::Sig { names, .. } => {
                let clause = decls.get(i + 1).filter(|c| {
                    matches!(&c.kind, DeclKind::Clause { name, .. }
                        if names.len() == 1 && *name == names[0].0)
                });
                out.push(Item::Fn(d, clause, None));
                i += if clause.is_some() { 2 } else { 1 };
            }
            // `export "C"` and the function after it (spec-v0.1.1.md §1).
            DeclKind::Export(_)
                if matches!(
                    decls.get(i + 1).map(|s| &s.kind),
                    Some(DeclKind::Sig { .. })
                ) =>
            {
                let sig = &decls[i + 1];
                let clause = decls.get(i + 2).filter(|c| {
                    matches!((&sig.kind, &c.kind), (DeclKind::Sig { names, .. }, DeclKind::Clause { name, .. })
                        if names.len() == 1 && *name == names[0].0)
                });
                out.push(Item::Fn(sig, clause, Some(d)));
                i += if clause.is_some() { 3 } else { 2 };
            }
            DeclKind::Clause { .. } => {
                out.push(Item::Method(d));
                i += 1;
            }
            _ => {
                out.push(Item::Other(d));
                i += 1;
            }
        }
    }
    out
}

/// The erased implicit parameter of a v2 precondition: its predicate.
fn precondition(e: &Expr) -> Option<&Expr> {
    let ExprKind::Pi {
        implicit: true,
        mult: Some(Mult::Zero),
        names,
        dom,
        ..
    } = &e.kind
    else {
        return None;
    };
    let [(n, _)] = names.as_slice() else {
        return None;
    };
    let ExprKind::Subset(u, _, unit, p) = &dom.kind else {
        return None;
    };
    (n == REQUIRES_VAR && u == UNIT_VAR && matches!(unit.kind, ExprKind::Unit)).then_some(p)
}

/// The postconditions of the function type `ty` (`{result$ : R | q
/// result$}` at its last result), removed from it, in the order of the
/// source.
fn peel_ensures(ty: &mut Expr) -> Vec<Expr> {
    if let ExprKind::Pi { cod, .. } = &mut ty.kind {
        return peel_ensures(cod);
    }
    let is_result = |e: &Expr| matches!(&e.kind, ExprKind::Var(x) if x.module.is_empty() && x.name == RESULT_VAR);
    let mut out = Vec::new();
    while let ExprKind::Subset(r, _, base, app) = &ty.kind
        && let ExprKind::App(q, v) = &app.kind
        && r == RESULT_VAR
        && is_result(v)
    {
        out.push((**q).clone());
        *ty = (**base).clone();
    }
    out.reverse();
    out
}

/// The invariants of a constructor type (the refinements of its last
/// explicit parameter, as `invariant (p)` makes them), removed from it, in
/// the order of the source.
fn peel_invariants(ty: &mut Expr) -> Vec<Expr> {
    // The depth of the last explicit parameter of the chain.
    let mut depth = None;
    let mut k = 0;
    let mut cur = &*ty;
    while let ExprKind::Pi { implicit, cod, .. } = &cur.kind {
        if !implicit {
            depth = Some(k);
        }
        k += 1;
        cur = cod;
    }
    let Some(depth) = depth else {
        return Vec::new();
    };
    let mut pi = ty;
    for _ in 0..depth {
        let ExprKind::Pi { cod, .. } = &mut pi.kind else {
            return Vec::new();
        };
        pi = cod;
    }
    let ExprKind::Pi { names, dom, .. } = &mut pi.kind else {
        return Vec::new();
    };
    let own = match names.as_slice() {
        [] => REQUIRES_VAR.to_string(),
        [(x, _)] => x.clone(),
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    while let ExprKind::Subset(x, _, base, p) = &dom.kind {
        if *x != own {
            break;
        }
        out.push((**p).clone());
        **dom = (**base).clone();
    }
    out.reverse();
    out
}

impl Printer<'_> {
    pub fn module(&mut self, m: &Module) -> Doc {
        let mut s = Seq::new();
        let mut first = true;
        let mut sep = |p: &mut Self, s: &mut Seq, sp: Span| {
            if !first {
                s.push(Doc::Hard);
            }
            let l = p.lead(sp);
            s.push(l);
            // (Not at the start of the file.)
            if p.blank(sp) {
                s.push(Doc::Blank);
            }
            first = false;
        };
        if let Some((path, sp)) = &m.name {
            sep(self, &mut s, *sp);
            s.text(format!("module {};", path.join(".")));
        }
        for imp in &m.imports {
            sep(self, &mut s, imp.span);
            let d = self.import(imp);
            s.push(d);
        }
        for it in items(&m.decls) {
            sep(self, &mut s, it.span());
            let d = self.decl_item(&it, false);
            s.push(d);
        }
        let rest = self.rest();
        s.push(rest);
        s.doc()
    }

    fn import(&mut self, imp: &Import) -> Doc {
        let mut t = format!("import {}", imp.path.join("."));
        if let Some((a, _)) = &imp.alias {
            t.push_str(&format!(" as {}", a.join(".")));
        }
        let Some(names) = &imp.names else {
            t.push(';');
            return text(t);
        };
        let items = names
            .iter()
            .map(|(n, sp)| {
                let l = self.lead(*sp);
                let d = concat(vec![l, text(def_name(n))]);
                self.listed(d, *sp)
            })
            .collect();
        let list = self.delimited("(", items, ")");
        concat(vec![text(t), text(" "), list, text(";")])
    }

    /// The declarations of a block (`data`, `trait`, `impl`, `effect`,
    /// `tests`), in braces.
    fn decl_block(&mut self, node: Span, decls: &[Decl], effect: bool) -> Doc {
        let its = items(decls);
        let first = its.first().map(Item::span);
        let one_line = self.one_line(node, first);
        let close = self.end_brace(node);
        self.braces(
            &its,
            |_, it| it.span(),
            one_line,
            close,
            Semis::Own,
            |p, it| p.decl_item(it, effect),
        )
    }

    fn decl_item(&mut self, it: &Item, effect: bool) -> Doc {
        match it {
            Item::Fn(sig, clause, None) => self.fn_decl(sig, *clause, effect),
            Item::Fn(sig, clause, Some(x)) => {
                let head = match &x.kind {
                    // The symbol as written, with its escapes.
                    DeclKind::Export(e) => match &e.symbol {
                        Some((_, sp)) => format!("export \"C\" = {} ", self.literal(*sp, false)),
                        None => "export \"C\" ".to_string(),
                    },
                    _ => String::new(),
                };
                let f = self.fn_decl(sig, *clause, effect);
                concat(vec![text(head), f])
            }
            Item::Method(d) => self.method(d),
            Item::Other(d) => self.decl(d),
        }
    }

    fn mods(&self, d: &Decl, trusted: bool, totality: Option<Totality>) -> String {
        let mut s = String::new();
        if d.private {
            s.push_str("private ");
        }
        if trusted {
            s.push_str("trusted ");
        }
        match totality {
            Some(Totality::Total) => s.push_str("total "),
            Some(Totality::Partial) => s.push_str("partial "),
            Some(Totality::Covering) => s.push_str("covering "),
            None => {}
        }
        s
    }

    fn decl(&mut self, d: &Decl) -> Doc {
        let mods = self.mods(d, false, None);
        match &d.kind {
            DeclKind::Fixity { assoc, prec, ops } => {
                let w = match assoc {
                    Assoc::Left => "infixl",
                    Assoc::Right => "infixr",
                    Assoc::None => "infix",
                };
                let ops: Vec<String> = ops
                    .iter()
                    .map(|(o, _)| {
                        if super::is_op_name(o) {
                            o.clone()
                        } else {
                            format!("`{o}`")
                        }
                    })
                    .collect();
                text(format!("{mods}{w} {prec} {};", ops.join(", ")))
            }
            DeclKind::Prim { name: n, ty, .. } => {
                let t = self.expr(ty, Lvl::E);
                group(concat(vec![
                    text(format!("{mods}prim {} :", def_name(n))),
                    nest(concat(vec![Doc::Line, t])),
                    text(";"),
                ]))
            }
            DeclKind::Data(dd) => self.data(d, &mods, dd),
            DeclKind::Trait(t) => {
                let mut s = Seq::new();
                s.text(format!("{mods}trait {}", t.name));
                if !t.context.is_empty() {
                    let cs = t
                        .context
                        .iter()
                        .map(|c| {
                            let d = self.expr(c, Lvl::O);
                            self.listed(d, c.span)
                        })
                        .collect();
                    let b = self.delimited("[", cs, "]");
                    s.push(b);
                }
                let ps = self.type_params(&t.params);
                s.push(ps);
                s.text(" ");
                let b = self.decl_block(d.span, &t.items, false);
                s.push(b);
                s.doc()
            }
            DeclKind::Impl(i) => {
                let mut s = Seq::new();
                s.text(format!("{mods}impl"));
                let mut br = Vec::new();
                for v in &i.binders {
                    let w = match v.mult {
                        None => "implicit",
                        Some(Mult::Zero) => "erased",
                        Some(Mult::One) => "lin",
                        Some(Mult::Many) => "many",
                    };
                    match &v.kind {
                        Some(k) => {
                            let d = self.expr(k, Lvl::E);
                            let d = concat(vec![text(format!("{w} {} : ", v.name)), d]);
                            br.push(self.listed(d, k.span));
                        }
                        None => {
                            self.fail(v.span, "an `impl` variable without its sort");
                        }
                    }
                }
                for c in &i.context {
                    let d = self.expr(c, Lvl::O);
                    br.push(self.listed(d, c.span));
                }
                if !br.is_empty() {
                    let b = self.delimited("[", br, "]");
                    s.push(b);
                }
                s.text(" ");
                let h = self.expr(&i.head, Lvl::O);
                s.push(h);
                s.text(" ");
                let b = self.decl_block(d.span, &i.items, false);
                s.push(b);
                s.doc()
            }
            DeclKind::Effect(e) => {
                let mut s = Seq::new();
                s.text(format!("{mods}effect {}", e.name));
                let ps = self.type_params(&e.params);
                s.push(ps);
                s.text(" ");
                let b = self.decl_block(d.span, &e.ops, true);
                s.push(b);
                s.doc()
            }
            DeclKind::Extern(x) => self.extern_block(d, &mods, x),
            // Printed with its function (`items`).
            DeclKind::Export(_) => {
                self.fail(d.span, "an export without its function");
                nil()
            }
            DeclKind::Tests(ds) => {
                let b = self.decl_block(d.span, ds, false);
                concat(vec![text(format!("{mods}tests ")), b])
            }
            DeclKind::Test {
                name_span,
                params,
                body,
                ..
            } => {
                let n = self.literal(*name_span, false);
                let mut s = Seq::new();
                s.text(format!("{mods}test {n} "));
                if !params.is_empty() {
                    let ps = params.iter().map(|b| self.test_param(b)).collect();
                    let ps = self.delimited("(", ps, ")");
                    s.push(ps);
                    s.text(" ");
                }
                let b = self.body(body);
                s.push(b);
                s.doc()
            }
            DeclKind::Sig { .. } | DeclKind::Clause { .. } => {
                self.fail(d.span, "a lone function part");
                nil()
            }
        }
    }

    fn test_param(&mut self, b: &LamBinder) -> (Doc, Doc) {
        let n = b.name.as_deref().unwrap_or("_");
        match &b.ty {
            Some(t) => {
                let d = self.expr(t, Lvl::E);
                let d = concat(vec![text(format!("{}{n} : ", mult_word(b.mult))), d]);
                self.listed(d, t.span)
            }
            None => {
                let d = text(format!("{}{n}", mult_word(b.mult)));
                self.listed(d, b.span)
            }
        }
    }

    /// `(a, b : K, erased n : Nat)`; nothing without parameters.
    fn type_params(&mut self, ps: &[Param]) -> Doc {
        if ps.is_empty() {
            return nil();
        }
        let mut items = Vec::new();
        for p in ps {
            let [(n, sp)] = p.names.as_slice() else {
                let sp = p.names.first().map_or(Span::DUMMY, |x| x.1);
                self.fail(sp, "a parameter of several names");
                continue;
            };
            match &p.ty {
                Some(t) => {
                    let d = self.expr(t, Lvl::E);
                    let d = concat(vec![text(format!("{}{n} : ", mult_word(p.mult))), d]);
                    items.push(self.listed(d, t.span));
                }
                None => {
                    if p.mult.is_some() {
                        self.fail(*sp, "a parameter with a multiplicity and no type");
                    }
                    let d = text(n.clone());
                    items.push(self.listed(d, *sp));
                }
            }
        }
        self.delimited("(", items, ")")
    }

    fn data(&mut self, d: &Decl, mods: &str, dd: &DataDecl) -> Doc {
        let mut s = Seq::new();
        s.text(format!("{mods}data {}", dd.name));
        let ps = self.type_params(&dd.params);
        s.push(ps);
        if let Some(sig) = &dd.sig {
            s.text(" -> ");
            let t = self.expr(sig, Lvl::E);
            s.push(t);
        }
        if !dd.deriving.is_empty() {
            let ds: Vec<String> = dd.deriving.iter().map(|(q, _)| qname(q)).collect();
            s.text(format!(" deriving ({})", ds.join(", ")));
        }
        s.text(" ");
        let first = dd
            .cons
            .first()
            .map(|c| self.back_over(c.span, &[Tok::Kw(Kw::Private)]));
        let one_line = self.one_line(d.span, first);
        let close = self.end_brace(d.span);
        let b = self.braces(
            &dd.cons,
            |p, c| p.back_over(c.span, &[Tok::Kw(Kw::Private)]),
            one_line,
            close,
            Semis::Own,
            |p, c| p.con(c),
        );
        s.push(b);
        group(s.doc())
    }

    fn con(&mut self, c: &ConDecl) -> Doc {
        let mut s = Seq::new();
        if c.private {
            s.text("private ");
        }
        s.text(def_name(&c.name));
        match &c.body {
            ConBody::Fields(fs) => {
                let fs: Vec<Doc> = fs.iter().map(|f| self.expr(f, Lvl::T)).collect();
                s.push(fields(fs));
            }
            ConBody::Sig(ty) if c.from_fields => {
                let mut fs = Vec::new();
                let mut cur = ty;
                while let ExprKind::Pi {
                    mult: None,
                    implicit: false,
                    names,
                    dom,
                    cod,
                } = &cur.kind
                {
                    if !names.is_empty() {
                        self.fail(cur.span, "a named field");
                    }
                    let f = self.expr(dom, Lvl::T);
                    fs.push(f);
                    cur = cod;
                }
                s.push(fields(fs));
            }
            ConBody::Sig(ty) => {
                let mut ty = ty.clone();
                let invs = peel_invariants(&mut ty);
                let t = self.expr(&ty, Lvl::E);
                let mut rest = Seq::new();
                rest.push(Doc::Line);
                rest.push(t);
                for p in invs {
                    let p = self.expr(&p, Lvl::E);
                    rest.push(Doc::Line);
                    rest.push(concat(vec![text("invariant ("), p, text(")")]));
                }
                s.text(" :");
                s.push(nest(rest.doc()));
            }
        }
        s.text(";");
        group(s.doc())
    }

    fn extern_block(&mut self, d: &Decl, mods: &str, x: &ExternBlock) -> Doc {
        let abi = match x.abi {
            Abi::C => "C",
            Abi::Cirka => "cirka",
        };
        let mut head = format!("{mods}extern \"{abi}\"");
        for (l, _) in &x.links {
            head.push_str(&format!(" link \"{l}\""));
        }
        enum X<'e> {
            Fn(&'e ExternSig),
            Item(&'e ExternItem),
        }
        let mut all: Vec<(u32, X)> = x
            .sigs
            .iter()
            .map(|s| (s.name_span.start, X::Fn(s)))
            .chain(x.items.iter().map(|i| (i.span.start, X::Item(i))))
            .collect();
        all.sort_by_key(|(k, _)| *k);
        let all: Vec<X> = all.into_iter().map(|(_, x)| x).collect();
        let start = |p: &Self, it: &X| match it {
            X::Fn(s) => p.back_over(s.name_span, &[Tok::Kw(Kw::Fn)]),
            X::Item(i) => i.span,
        };
        let first = all.first().map(|it| start(self, it));
        let one_line = self.one_line(d.span, first);
        let close = self.end_brace(d.span);
        let b = self.braces(&all, start, one_line, close, Semis::Own, |p, it| match it {
            X::Fn(s) => p.extern_fn(s),
            X::Item(i) => p.extern_item(i),
        });
        concat(vec![text(head), text(" "), b])
    }

    fn extern_fn(&mut self, s: &ExternSig) -> Doc {
        let (brackets, params, result, _) = self.split_header(s.name_span, &s.ty, None, false);
        let mut params = params;
        if let Some((k, sp)) = s.variadic {
            let k = k.min(params.len());
            let dots = self.listed(text("..."), sp);
            params.insert(k, dots);
        }
        let mut d = Seq::new();
        d.text(format!("fn {}", s.name));
        d.push(brackets);
        let mut tail = Seq::new();
        tail.text(" -> ");
        tail.push(result);
        if let Some((_, sp)) = &s.symbol {
            let sym = self.literal(*sp, false);
            tail.text(format!(" = {sym}"));
        }
        tail.text(";");
        let ps = self.delimited_then("(", params, ")", tail.doc());
        d.push(ps);
        group(d.doc())
    }

    fn extern_item(&mut self, i: &ExternItem) -> Doc {
        match &i.kind {
            ExternItemKind::Opaque => text(format!("type {};", i.name)),
            ExternItemKind::Alias(t) => {
                let t = self.expr(t, Lvl::E);
                concat(vec![text(format!("type {} = ", i.name)), t, text(";")])
            }
            ExternItemKind::Const { ty, value } => {
                let t = self.expr(ty, Lvl::E);
                let v = self.expr(value, Lvl::E);
                concat(vec![
                    text(format!("const {} : ", i.name)),
                    t,
                    text(" = "),
                    v,
                    text(";"),
                ])
            }
            ExternItemKind::Enum { repr, consts } => {
                let r = self.expr(repr, Lvl::O);
                let one_line = self.one_line(i.span, consts.first().map(|c| c.span));
                let close = self.end_brace(i.span);
                let b = self.braces(
                    consts,
                    |_, c| c.span,
                    one_line,
                    close,
                    Semis::Own,
                    |p, c| {
                        let v = p.expr(&c.value, Lvl::E);
                        concat(vec![text(format!("{} = ", c.name)), v, text(";")])
                    },
                );
                concat(vec![text(format!("enum {} : ", i.name)), r, text(" "), b])
            }
            ExternItemKind::Record {
                union,
                packed,
                fields,
            } => {
                let w = match (union, packed) {
                    (true, _) => "union",
                    (false, true) => "packed struct",
                    (false, false) => "struct",
                };
                let one_line = self.one_line(i.span, fields.first().map(|f| f.span));
                let close = self.end_brace(i.span);
                let b = self.braces(
                    fields,
                    |_, f| f.span,
                    one_line,
                    close,
                    Semis::Own,
                    |p, f| {
                        let t = p.expr(&f.ty, Lvl::E);
                        concat(vec![text(format!("{} : ", f.name)), t, text(";")])
                    },
                );
                concat(vec![text(format!("{w} {} ", i.name)), b])
            }
        }
    }

    /// A method of an `impl` (a clause without a signature):
    /// `fn m(x, y) { … }`.
    fn method(&mut self, d: &Decl) -> Doc {
        let DeclKind::Clause {
            name: n,
            pats,
            rhs,
            measure,
            ..
        } = &d.kind
        else {
            return nil();
        };
        let mods = self.mods(d, false, None);
        let mut ps = Vec::new();
        for p in pats {
            let d = match &p.kind {
                PatKind::Var(x) => text(x.clone()),
                PatKind::Wild => text("_"),
                _ => {
                    self.fail(p.span, "a method parameter that is not a variable");
                    continue;
                }
            };
            let l = self.lead(p.span);
            ps.push(self.listed(concat(vec![l, d]), p.span));
        }
        let mut s = Seq::new();
        s.text(format!("{mods}fn {}", name(n)));
        let ps = self.delimited("(", ps, ")");
        s.push(ps);
        if let Some(m) = measure {
            let m = self.expr(m, Lvl::E);
            s.push(concat(vec![text(" decreasing ("), m, text(")")]));
        }
        s.text(" ");
        let b = self.body(rhs);
        s.push(b);
        s.doc()
    }

    /// The header of the function of type `ty` named at `name_span`, with
    /// `arity` parameters when known (the patterns of its clause): its
    /// brackets, its parameters, its result and its preconditions (printed
    /// by the caller after the result, where the source has them).
    fn split_header<'e>(
        &mut self,
        name_span: Span,
        ty: &'e Expr,
        pats: Option<&[Pat]>,
        labels: bool,
    ) -> (Doc, Vec<(Doc, Doc)>, Doc, Vec<&'e Expr>) {
        let surface = self.fn_params.get(&name_span).cloned();
        let mut brackets = Vec::new();
        let mut requires = Vec::new();
        let mut cur = ty;
        while let ExprKind::Pi {
            implicit: true,
            mult,
            names,
            dom,
            cod,
        } = &cur.kind
        {
            match precondition(cur) {
                Some(p) => requires.push(p),
                None => {
                    let l = self.lead(cur.span);
                    let d = self.bracket_item(cur.span, *mult, names, dom);
                    brackets.push(self.listed(concat(vec![l, d]), dom.span));
                }
            }
            cur = cod;
        }
        let arity = match (pats, &surface) {
            (Some(ps), _) => ps.len(),
            (None, Some(s)) => s.count,
            (None, None) => {
                let mut n = 0;
                let mut c = cur;
                while let ExprKind::Pi { implicit, cod, .. } = &c.kind {
                    if !implicit {
                        n += 1;
                    } else if precondition(c).is_none() {
                        break;
                    }
                    c = cod;
                }
                n
            }
        };
        let mut params = Vec::new();
        let mut k = 0;
        while k < arity {
            if let Some(p) = precondition(cur) {
                requires.push(p);
                if let ExprKind::Pi { cod, .. } = &cur.kind {
                    cur = cod;
                }
                continue;
            }
            let ExprKind::Pi {
                implicit: false,
                mult,
                names,
                dom,
                cod,
            } = &cur.kind
            else {
                self.fail(cur.span, "fewer parameters than the function has");
                break;
            };
            let l = self.lead(cur.span);
            let label = surface
                .as_ref()
                .and_then(|s| s.labels.get(k).cloned().flatten())
                .filter(|_| labels && names.is_empty());
            let d = match (pats.map(|ps| &ps[k]), label) {
                (_, Some((lab, _))) => {
                    let t = self.expr(dom, Lvl::E);
                    concat(vec![text(format!("{lab} : ")), t])
                }
                (pat, None) => self.param(cur.span, *mult, names, dom, pat),
            };
            params.push(self.listed(concat(vec![l, d]), dom.span));
            cur = cod;
            k += 1;
        }
        while let Some(p) = precondition(cur) {
            requires.push(p);
            if let ExprKind::Pi { cod, .. } = &cur.kind {
                cur = cod;
            }
        }
        let result = self.expr(cur, Lvl::E);
        let brackets = if brackets.is_empty() {
            nil()
        } else {
            self.delimited("[", brackets, "]")
        };
        (brackets, params, result, requires)
    }

    /// A parameter: `x : A`, `lin x : A`, `refined(x : A | p)`, `_ : A`,
    /// or (without a body) a type alone.
    fn param(
        &mut self,
        sp: Span,
        mult: Option<Mult>,
        names: &[(String, Span)],
        dom: &Expr,
        pat: Option<&Pat>,
    ) -> Doc {
        let m = mult_word(mult);
        match names {
            [(x, _)] if x != "_" => {
                if let Some(p) = pat
                    && !matches!(&p.kind, PatKind::Var(v) if v == x)
                {
                    self.fail(p.span, "a parameter whose pattern is not its name");
                }
                if let ExprKind::Subset(y, _, a, pr) = &dom.kind
                    && y == x
                {
                    let lead = self.lead(dom.span);
                    let a = self.expr(a, Lvl::E);
                    let pr = self.expr(pr, Lvl::E);
                    return concat(vec![
                        lead,
                        group(concat(vec![
                            text(format!("{m}refined({x} : ")),
                            a,
                            nest(concat(vec![Doc::Line, text("| "), pr])),
                            text(")"),
                        ])),
                    ]);
                }
                let t = self.expr(dom, Lvl::E);
                concat(vec![text(format!("{m}{x} : ")), t])
            }
            [(x, _)] => {
                debug_assert_eq!(x, "_");
                if let Some(p) = pat
                    && !matches!(p.kind, PatKind::Wild)
                {
                    self.fail(p.span, "a parameter `_` whose pattern is not `_`");
                }
                let t = self.expr(dom, Lvl::E);
                concat(vec![text(format!("{m}_ : ")), t])
            }
            [] => {
                if pat.is_some() || mult.is_some() {
                    self.fail(sp, "a parameter without a name");
                }
                if matches!(dom.kind, ExprKind::Subset(..)) {
                    let lead = self.lead(dom.span);
                    let d = self.expr(dom, Lvl::E);
                    concat(vec![lead, text("("), d, text(")")])
                } else {
                    self.expr(dom, Lvl::E)
                }
            }
            _ => {
                self.fail(sp, "a parameter of several names");
                nil()
            }
        }
    }

    /// A function: its signature and its clause, if any.
    fn fn_decl(&mut self, sig: &Decl, clause: Option<&Decl>, labels: bool) -> Doc {
        let DeclKind::Sig {
            names,
            ty,
            totality,
            trusted,
        } = &sig.kind
        else {
            return nil();
        };
        let [(n, name_span)] = names.as_slice() else {
            self.fail(sig.span, "a signature of several names");
            return nil();
        };
        let (pats, rhs, measure) = match clause.map(|c| &c.kind) {
            Some(DeclKind::Clause {
                pats, rhs, measure, ..
            }) => (Some(pats.as_slice()), Some(rhs), measure.as_ref()),
            _ => (None, None, None),
        };
        let mods = self.mods(sig, trusted.is_some(), totality.map(|t| t.0));
        let mut ty = ty.clone();
        let ensures = peel_ensures(&mut ty);
        let (brackets, params, result, requires) = self.split_header(*name_span, &ty, pats, labels);
        // The comments before a contract go before its keyword.
        let mut contracts = Vec::new();
        for p in requires {
            let lead = self.lead(p.span);
            let p = self.expr(p, Lvl::E);
            contracts.push(concat(vec![lead, text("requires ("), p, text(")")]));
        }
        for q in &ensures {
            let lead = self.lead(q.span);
            let d = match &q.kind {
                ExprKind::Lam(bs, body)
                    if bs.len() == 1 && bs[0].ty.is_none() && bs[0].mult.is_none() =>
                {
                    let x = bs[0].name.clone().unwrap_or_else(|| "_".into());
                    let b = self.expr(body, Lvl::E);
                    concat(vec![lead, text(format!("ensures ({x} => ")), b, text(")")])
                }
                _ => {
                    let q = self.expr(q, Lvl::E);
                    concat(vec![lead, text("ensures ("), q, text(")")])
                }
            };
            contracts.push(d);
        }
        if let Some(m) = measure {
            let lead = self.lead(m.span);
            let m = self.expr(m, Lvl::E);
            contracts.push(concat(vec![lead, text("decreasing ("), m, text(")")]));
        }
        let mut head = Seq::new();
        head.text(format!("{mods}fn {}", name(n)));
        head.push(brackets);
        let ps = self.delimited_then("(", params, ")", concat(vec![text(" -> "), result]));
        head.push(ps);
        let has_contracts = !contracts.is_empty();
        let mut cs = Seq::new();
        for c in contracts {
            cs.push(Doc::Line);
            cs.push(c);
        }
        let Some(rhs) = rhs else {
            head.push(nest(cs.doc()));
            head.text(";");
            return group(head.doc());
        };
        if has_contracts {
            // The comments after the contracts stay before the `{` (or
            // `do`) of the body, on its own line.
            let open = self.back_over(rhs.span, &[Tok::LBrace, Tok::Kw(Kw::Do)]);
            cs.push(self.lead(open));
        }
        head.push(nest(cs.doc()));
        head.push(if has_contracts { Doc::Line } else { text(" ") });
        let header = group(head.doc());
        let body = self.body(rhs);
        concat(vec![header, body])
    }
}

/// `C a (List a)`: the fields after the name of a constructor.
fn fields(fs: Vec<Doc>) -> Doc {
    let mut s = Seq::new();
    for f in fs {
        s.push(Doc::Line);
        s.push(f);
    }
    nest(s.doc())
}
