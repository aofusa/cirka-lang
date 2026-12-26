//! Expressions, types and patterns.

use super::fixity;
use super::{Lvl, Printer, Semis, def_name, is_op_name, mult_word, qname};
use crate::doc::{self, Doc, Seq, broken, concat, group, nest, nil, text};
use cirka_diagnostics::Span;
use cirkalang_syntax::ast::*;
use cirkalang_syntax::lexer::{Kw, Tok};

/// The level of a pattern position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PLvl {
    /// `p :: q`.
    Op,
    /// `C p q`.
    Con,
    /// An atomic pattern.
    Atom,
}

/// `borrow x as a in r { e }`: the application that the sugar stands for
/// (`borrow x (\r, a => e)`, the binders without types).
pub(crate) struct BorrowSugar<'e> {
    pub word: &'static str,
    pub subject: &'e Expr,
    pub region: Option<&'e str>,
    pub var: &'e str,
    pub body: &'e Expr,
}

pub(crate) fn borrow_sugar(e: &Expr) -> Option<BorrowSugar<'_>> {
    let ExprKind::App(f, lam) = &e.kind else {
        return None;
    };
    let ExprKind::App(head, x) = &f.kind else {
        return None;
    };
    let ExprKind::Var(q) = &head.kind else {
        return None;
    };
    let word = match q.name.as_str() {
        "borrow" if q.module.is_empty() => "borrow",
        "borrowIO" if q.module.is_empty() => "borrowIO",
        _ => return None,
    };
    let ExprKind::Lam(bs, body) = &lam.kind else {
        return None;
    };
    let [r, a] = bs.as_slice() else {
        return None;
    };
    if r.mult.is_some() || r.ty.is_some() || a.mult.is_some() || a.ty.is_some() {
        return None;
    }
    let var = a.name.as_deref()?;
    Some(BorrowSugar {
        word,
        subject: x,
        region: r.name.as_deref(),
        var,
        body,
    })
}

/// The level of `e` without parentheses.
pub(crate) fn level(e: &Expr) -> Lvl {
    match &e.kind {
        ExprKind::Var(_)
        | ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit
        | ExprKind::Tuple(_)
        | ExprKind::List(_)
        | ExprKind::Ann(..)
        | ExprKind::LeftSection(..)
        | ExprKind::RightSection(..)
        | ExprKind::Subset(..) => Lvl::T,
        ExprKind::App(..) if borrow_sugar(e).is_some() => Lvl::P,
        ExprKind::App(..) => Lvl::A,
        ExprKind::Let(..)
        | ExprKind::Case(..)
        | ExprKind::If(..)
        | ExprKind::Do(_)
        | ExprKind::Rewrite(..)
        | ExprKind::With(..) => Lvl::P,
        ExprKind::OpSeq { .. } => Lvl::O,
        ExprKind::Lam(..) | ExprKind::Pi { .. } | ExprKind::Equal(..) => Lvl::E,
    }
}

/// A closed form: it ends with `}`.
pub(crate) fn closed(e: &Expr) -> bool {
    level(e) == Lvl::P && !matches!(e.kind, ExprKind::App(..)) || borrow_sugar(e).is_some()
}

/// Whether `e` can follow `=>`, `=` or `<-` on the same line: a closed
/// form, or a lambda whose body is one.
pub(crate) fn block_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Lam(_, body) => block_like(body),
        _ => closed(e),
    }
}

/// An item of a block or of a `do`: a `let` (the statement `Let` binds
/// several, one per `let`) or another statement.
enum Item<'e> {
    Let(&'e LetBind),
    Stmt(&'e Stmt),
    Value(&'e Expr),
}

impl Printer<'_> {
    /// `e` where an expression of level `need` goes.
    pub fn expr(&mut self, e: &Expr, need: Lvl) -> Doc {
        let lead = self.lead(e.span);
        let d = if level(e) < need {
            concat(vec![text("("), self.expr_at(e), text(")")])
        } else {
            self.expr_at(e)
        };
        concat(vec![lead, d])
    }

    /// `e` as an operand where closed forms are written in parentheses
    /// (they end with `}`; the subject of `match`).
    fn operand(&mut self, e: &Expr, need: Lvl) -> Doc {
        if closed(e) {
            let lead = self.lead(e.span);
            let d = self.expr_at(e);
            concat(vec![lead, text("("), d, text(")")])
        } else {
            self.expr(e, need)
        }
    }

    /// `e` at its own level.
    fn expr_at(&mut self, e: &Expr) -> Doc {
        if cirka_diagnostics::stack::exhausted() {
            self.fail(e.span, "nested too deeply");
            return text("_");
        }
        match &e.kind {
            ExprKind::Var(q) => {
                if q.module.is_empty() && matches!(q.name.as_str(), "borrow" | "borrowIO") {
                    self.fail(e.span, format!("`{}` used as a function", q.name));
                }
                self.var(q)
            }
            ExprKind::Lit(_) => text(self.literal(e.span, false)),
            ExprKind::Hole(h) => text(format!("?{h}")),
            ExprKind::Wildcard => text("_"),
            ExprKind::Type => text("Type"),
            ExprKind::LType => text("LType"),
            ExprKind::Unit => text("()"),
            ExprKind::App(..) => self.app(e),
            ExprKind::Lam(bs, body) => self.lam(bs, body),
            ExprKind::Let(..) => self.block(e),
            ExprKind::Case(s, alts) => self.matching("match", e, s, alts),
            ExprKind::With(s, alts) => self.matching("with", e, s, alts),
            ExprKind::If(..) => self.if_expr(e),
            ExprKind::Do(stmts) => self.do_block(e, stmts),
            ExprKind::Pi { .. } => self.pi(e),
            ExprKind::Ann(x, t) => {
                let x = self.expr(x, Lvl::E);
                let t = self.expr(t, Lvl::E);
                concat(vec![text("("), x, text(" : "), t, text(")")])
            }
            ExprKind::Tuple(xs) => {
                let items = self.items(xs);
                self.delimited("(", items, ")")
            }
            ExprKind::List(xs) => {
                let items = self.items(xs);
                self.delimited("[", items, "]")
            }
            ExprKind::OpSeq { neg, operands, ops } => self.opseq(neg.is_some(), operands, ops),
            ExprKind::LeftSection(x, o) => {
                let x = self.expr(x, Lvl::E);
                concat(vec![text("("), x, text(" "), text(op_ref(o)), text(")")])
            }
            ExprKind::RightSection(o, x) => {
                if o.name.module.is_empty() && o.name.name == "-" && !o.backtick {
                    self.fail(e.span, "a section `(- e)`, which is a negation");
                }
                let x = self.expr(x, Lvl::O);
                concat(vec![text("("), text(op_ref(o)), text(" "), x, text(")")])
            }
            ExprKind::Equal(a, b) => {
                let a = self.expr(a, Lvl::O);
                let b = self.expr(b, Lvl::O);
                group(concat(vec![
                    a,
                    nest(concat(vec![Doc::Line, text("=== "), b])),
                ]))
            }
            ExprKind::Subset(x, _, dom, pred) => self.refined(x, dom, pred),
            ExprKind::Rewrite(p, body) => {
                let p = self.operand(p, Lvl::O);
                let b = self.block(body);
                concat(vec![text("rewrite "), p, text(" "), b])
            }
        }
    }

    /// The items of a tuple or a list, with the comments at the end of
    /// their lines.
    fn items(&mut self, xs: &[Expr]) -> Vec<(Doc, Doc)> {
        xs.iter()
            .map(|x| {
                let d = self.expr(x, Lvl::E);
                self.listed(d, x.span)
            })
            .collect()
    }

    pub fn var(&mut self, q: &QName) -> Doc {
        if is_op_name(&q.name) {
            text(format!("({})", qname(q)))
        } else {
            text(qname(q))
        }
    }

    fn refined(&mut self, x: &str, dom: &Expr, pred: &Expr) -> Doc {
        let dom = self.expr(dom, Lvl::E);
        let pred = self.expr(pred, Lvl::E);
        group(concat(vec![
            text(format!("refined({x} : ")),
            dom,
            nest(concat(vec![Doc::Line, text("| "), pred])),
            text(")"),
        ]))
    }

    fn app(&mut self, e: &Expr) -> Doc {
        if let Some(b) = borrow_sugar(e) {
            let x = self.expr(b.subject, Lvl::T);
            let mut s = Seq::new();
            s.text(format!("{} ", b.word));
            s.push(x);
            s.text(format!(" as {}", b.var));
            if let Some(r) = b.region {
                s.text(format!(" in {r}"));
            }
            s.text(" ");
            s.push(self.body(b.body));
            return s.doc();
        }
        let mut args = Vec::new();
        let mut f = e;
        while let ExprKind::App(g, a) = &f.kind {
            if borrow_sugar(f).is_some() {
                break;
            }
            args.push(a.as_ref());
            f = g;
        }
        args.reverse();
        let head = self.expr(f, Lvl::A);
        let hug = args.last().is_some_and(|a| huggable(a));
        let docs: Vec<Doc> = args.iter().map(|a| self.expr(a, Lvl::T)).collect();
        spread(head, docs, hug)
    }

    fn opseq(&mut self, neg: bool, operands: &[Expr], ops: &[OpRef]) -> Doc {
        let n = operands.len();
        let mut docs = Vec::with_capacity(n);
        for (k, x) in operands.iter().enumerate() {
            let last = k + 1 == n;
            let d = if last && matches!(x.kind, ExprKind::Lam(..)) {
                self.expr(x, Lvl::E)
            } else if !last && closed(x) {
                self.operand(x, Lvl::P)
            } else {
                self.expr(x, Lvl::P)
            };
            docs.push(d);
        }
        if docs.is_empty() {
            return nil();
        }
        if neg {
            let first = std::mem::replace(&mut docs[0], nil());
            docs[0] = concat(vec![text("-"), first]);
        }
        // A last operand that is a closed form follows the others on their
        // line when they fit there (`a >>= \x => do {`).
        let hug_last = !ops.is_empty()
            && operands.last().is_some_and(block_like)
            && docs.last().is_some_and(|d| !d.starts_hard());
        // The strengths of the operators: all of them or, when the table
        // does not know one, none (the sequence is one level).
        let known: Option<Vec<u8>> = ops.iter().map(fixity::precedence).collect();
        let strengths = known.unwrap_or_else(|| vec![0; ops.len()]);
        let ops: Vec<(String, u8)> = ops.iter().map(op_ref).zip(strengths).collect();
        let hi = docs.len() - 1;
        let mut docs: Vec<Option<Doc>> = docs.into_iter().map(Some).collect();
        layout_ops(&mut docs, &ops, 0, hi, hug_last)
    }

    fn lam(&mut self, bs: &[LamBinder], body: &Expr) -> Doc {
        let mut s = Seq::new();
        s.text("\\");
        for (k, b) in bs.iter().enumerate() {
            if k > 0 {
                s.text(", ");
            }
            let d = self.lam_binder(b);
            s.push(d);
        }
        let head = s.doc();
        let body_d = self.expr(body, Lvl::E);
        if block_like(body) && !body_d.starts_hard() {
            concat(vec![head, text(" => "), body_d])
        } else {
            group(concat(vec![
                head,
                text(" =>"),
                nest(concat(vec![Doc::Line, body_d])),
            ]))
        }
    }

    pub fn lam_binder(&mut self, b: &LamBinder) -> Doc {
        let name = b.name.as_deref().unwrap_or("_");
        match &b.ty {
            None => {
                if b.mult.is_some() {
                    self.fail(b.span, "a lambda binder with a multiplicity and no type");
                }
                text(name)
            }
            Some(t) => {
                let t = self.expr(t, Lvl::E);
                concat(vec![
                    text(format!("({}{name} : ", mult_word(b.mult))),
                    t,
                    text(")"),
                ])
            }
        }
    }

    // ---- types ----

    /// A function type: `[implicit a : T, C a] -> (x : A) -> B -> R`.
    fn pi(&mut self, e: &Expr) -> Doc {
        let mut segs: Vec<Doc> = Vec::new();
        let mut cur = e;
        loop {
            match &cur.kind {
                ExprKind::Pi { implicit: true, .. } => {
                    let mut items = Vec::new();
                    while let ExprKind::Pi {
                        implicit: true,
                        mult,
                        names,
                        dom,
                        cod,
                    } = &cur.kind
                    {
                        // (The comments before the first item are before
                        // the type.)
                        let l = if items.is_empty() {
                            nil()
                        } else {
                            self.lead(cur.span)
                        };
                        let d = self.bracket_item(cur.span, *mult, names, dom);
                        let item = self.listed(concat(vec![l, d]), dom.span);
                        items.push(item);
                        cur = cod;
                    }
                    let b = self.delimited("[", items, "]");
                    segs.push(concat(vec![b, text(" ->")]));
                }
                ExprKind::Pi {
                    implicit: false,
                    mult,
                    names,
                    dom,
                    cod,
                } => {
                    let d = self.explicit_dom(cur.span, *mult, names, dom);
                    segs.push(concat(vec![d, text(" ->")]));
                    cur = cod;
                    if !segs.is_empty() {
                        let l = self.lead(cur.span);
                        segs.push(l);
                    }
                }
                _ => break,
            }
        }
        let last = self.expr(cur, Lvl::E);
        let mut s = Seq::new();
        let mut it = segs.into_iter();
        let first = it.next().unwrap_or_else(nil);
        for d in it {
            if !d.is_empty() && !matches!(d, Doc::Concat(ref v, _) if v.is_empty()) {
                s.push(Doc::Line);
                s.push(d);
            }
        }
        s.push(Doc::Line);
        s.push(last);
        group(concat(vec![first, nest(s.doc())]))
    }

    /// An item of a bracket: `implicit a : T`, `erased n : Nat`, `C a`.
    pub fn bracket_item(
        &mut self,
        sp: Span,
        mult: Option<Mult>,
        names: &[(String, Span)],
        dom: &Expr,
    ) -> Doc {
        match names {
            [] => {
                if mult != Some(Mult::Many) {
                    self.fail(sp, "an implicit parameter without a name");
                }
                self.expr(dom, Lvl::O)
            }
            [(x, _)] => {
                let w = match mult {
                    None => "implicit",
                    Some(Mult::Zero) => "erased",
                    Some(Mult::One) => "lin",
                    Some(Mult::Many) => "many",
                };
                let t = self.expr(dom, Lvl::E);
                concat(vec![text(format!("{w} {x} : ")), t])
            }
            _ => {
                self.fail(sp, "an implicit binder of several names");
                nil()
            }
        }
    }

    /// The domain of an explicit function type: `(x : A)`,
    /// `refined(x : A | p)`, or `A` without a name.
    pub fn explicit_dom(
        &mut self,
        sp: Span,
        mult: Option<Mult>,
        names: &[(String, Span)],
        dom: &Expr,
    ) -> Doc {
        match names {
            [] => {
                if mult.is_some() {
                    self.fail(sp, "a multiplicity without a name");
                }
                self.unnamed_dom(dom)
            }
            [(x, _)] => {
                if mult.is_none()
                    && x != "_"
                    && let ExprKind::Subset(y, _, a, p) = &dom.kind
                    && y == x
                {
                    let lead = self.lead(dom.span);
                    let r = self.refined(y, a, p);
                    return concat(vec![lead, r]);
                }
                let t = self.expr(dom, Lvl::E);
                concat(vec![
                    text(format!("({}{x} : ", mult_word(mult))),
                    t,
                    text(")"),
                ])
            }
            _ => {
                self.fail(sp, "a binder of several names");
                nil()
            }
        }
    }

    /// The domain of a function type without a name (`A -> B`): what would
    /// be read as a binder is in parentheses.
    pub fn unnamed_dom(&mut self, dom: &Expr) -> Doc {
        let binder_like = match &dom.kind {
            ExprKind::Subset(..) | ExprKind::List(_) => true,
            ExprKind::Ann(x, _) => matches!(x.kind, ExprKind::Var(_) | ExprKind::Wildcard),
            _ => false,
        };
        if binder_like {
            let lead = self.lead(dom.span);
            let d = self.expr_at(dom);
            concat(vec![lead, text("("), d, text(")")])
        } else {
            self.expr(dom, Lvl::O)
        }
    }

    // ---- blocks ----

    /// The body of a function, a test, a borrow or a branch of `if`:
    /// `do { … }`, or a block.
    pub fn body(&mut self, e: &Expr) -> Doc {
        let (d, one_line) = self.body_parts(e);
        if one_line { group(d) } else { broken(d) }
    }

    /// [`Printer::body`] without its group ([`Printer::braces_parts`]).
    fn body_parts(&mut self, e: &Expr) -> (Doc, bool) {
        if let ExprKind::Do(stmts) = &e.kind {
            let lead = self.lead(e.span);
            let (d, one_line) = self.do_parts(e, stmts);
            return (concat(vec![lead, d]), one_line);
        }
        self.block_parts(e)
    }

    /// `{ let x = a; e }`, or `{ e }`.
    pub fn block(&mut self, e: &Expr) -> Doc {
        let (d, one_line) = self.block_parts(e);
        if one_line { group(d) } else { broken(d) }
    }

    fn block_parts(&mut self, e: &Expr) -> (Doc, bool) {
        let (lets, value, node, close) = match &e.kind {
            ExprKind::Let(bs, body) => {
                let close = if self.real(e.span)
                    && self.src.as_bytes().get(e.span.end as usize - 1) == Some(&b'}')
                {
                    e.span.end - 1
                } else {
                    self.close_after(body.span)
                };
                (bs.as_slice(), body.as_ref(), e.span, close)
            }
            _ => (&[][..], e, e.span, self.close_after(e.span)),
        };
        let mut items: Vec<Item> = lets.iter().map(Item::Let).collect();
        items.push(Item::Value(value));
        let first = self.item_start(&items[0]);
        let one_line = self.one_line(node, Some(first));
        self.braces_parts(
            &items,
            |p, it| p.item_start(it),
            one_line,
            close,
            Semis::Between,
            |p, it| p.item(it),
        )
    }

    fn item_start(&self, it: &Item) -> Span {
        match it {
            Item::Let(b) => self.back_over(
                b.name_span,
                &[
                    Tok::Kw(Kw::Let),
                    Tok::Kw(Kw::Erased),
                    Tok::Kw(Kw::Lin),
                    Tok::Kw(Kw::Many),
                ],
            ),
            Item::Value(e) => e.span,
            Item::Stmt(s) => match s {
                Stmt::Bind(_, sp, _) => *sp,
                Stmt::Let(bs) => bs
                    .first()
                    .map_or(Span::DUMMY, |b| self.item_start(&Item::Let(b))),
                Stmt::Expr(e) => e.span,
                Stmt::Try(Some((_, sp)), _, _) => *sp,
                Stmt::Try(None, e, _) => e.span,
                Stmt::BindPat(p, _, _) => p.span,
            },
        }
    }

    fn item(&mut self, it: &Item) -> Doc {
        match it {
            Item::Let(b) => self.let_bind(b),
            Item::Value(e) => self.expr(e, Lvl::E),
            Item::Stmt(s) => self.stmt(s),
        }
    }

    /// `x = e` after `let`, or after `x <-`: on the same line when it is
    /// a closed form.
    fn rhs(&mut self, head: Doc, e: &Expr) -> Doc {
        let d = self.expr(e, Lvl::E);
        if block_like(e) && !d.starts_hard() {
            concat(vec![head, text(" "), d])
        } else {
            group(concat(vec![head, nest(concat(vec![Doc::Line, d]))]))
        }
    }

    pub fn let_bind(&mut self, b: &LetBind) -> Doc {
        if !b.args.is_empty() {
            self.fail(b.name_span, "a `let` with arguments");
        }
        let mut s = Seq::new();
        s.text(format!("let {}{}", mult_word(b.mult), b.name));
        if let Some(t) = &b.ty {
            s.text(" : ");
            let t = self.expr(t, Lvl::E);
            s.push(t);
        }
        s.text(" =");
        self.rhs(s.doc(), &b.rhs)
    }

    fn do_block(&mut self, e: &Expr, stmts: &[Stmt]) -> Doc {
        let (d, one_line) = self.do_parts(e, stmts);
        if one_line { group(d) } else { broken(d) }
    }

    fn do_parts(&mut self, e: &Expr, stmts: &[Stmt]) -> (Doc, bool) {
        let mut items = Vec::new();
        for st in stmts {
            match st {
                Stmt::Let(bs) => items.extend(bs.iter().map(Item::Let)),
                _ => items.push(Item::Stmt(st)),
            }
        }
        let close = self.end_brace(e.span);
        let first = items.first().map(|it| self.item_start(it));
        let one_line = self.one_line(e.span, first);
        let (b, one_line) = self.braces_parts(
            &items,
            |p, it| p.item_start(it),
            one_line,
            close,
            Semis::Between,
            |p, it| p.item(it),
        );
        (concat(vec![text("do "), b]), one_line)
    }

    /// The position of the `}` that ends the node at `sp`, if it does.
    pub fn end_brace(&self, sp: Span) -> u32 {
        if self.real(sp)
            && sp.end > 0
            && self.src.as_bytes().get(sp.end as usize - 1) == Some(&b'}')
        {
            sp.end - 1
        } else if self.real(sp) {
            sp.end
        } else {
            0
        }
    }

    fn stmt(&mut self, s: &Stmt) -> Doc {
        match s {
            Stmt::Bind(x, _, e) => self.rhs(text(format!("{x} <-")), e),
            Stmt::Let(_) => nil(),
            Stmt::Expr(e) => self.expr(e, Lvl::E),
            Stmt::Try(x, e, _) => {
                let d = self.expr(e, Lvl::E);
                let mut s = Seq::new();
                if let Some((x, _)) = x {
                    s.text(format!("{x} <- "));
                }
                s.push(d);
                s.text("?");
                s.doc()
            }
            Stmt::BindPat(p, e, alts) => {
                let pd = match &p.kind {
                    PatKind::Var(x) => text(format!("({x})")),
                    _ => self.pat(p, PLvl::Op),
                };
                let head = self.rhs(concat(vec![pd, text(" <-")]), e);
                let mut s = Seq::new();
                for a in alts {
                    let q = self.pat(&a.pat, PLvl::Op);
                    let r = self.expr(&a.rhs, Lvl::E);
                    s.push(Doc::Line);
                    s.push(concat(vec![text("| "), q, text(" => "), r]));
                }
                group(concat(vec![head, nest(s.doc())]))
            }
        }
    }

    fn matching(&mut self, word: &str, e: &Expr, s: &Expr, alts: &[Alt]) -> Doc {
        let subject = self.operand(s, Lvl::O);
        let close = self.end_brace(e.span);
        let first = alts.first().map(|a| a.pat.span);
        let one_line = self.one_line(e.span, first);
        let arms = self.braces(
            alts,
            |_, a| a.pat.span,
            one_line,
            close,
            Semis::All,
            |p, a| p.alt(a),
        );
        concat(vec![text(format!("{word} ")), subject, text(" "), arms])
    }

    fn alt(&mut self, a: &Alt) -> Doc {
        let p = self.pat(&a.pat, PLvl::Op);
        let r = self.expr(&a.rhs, Lvl::E);
        if block_like(&a.rhs) && !r.starts_hard() {
            concat(vec![p, text(" => "), r])
        } else {
            group(concat(vec![
                p,
                text(" =>"),
                nest(concat(vec![Doc::Line, r])),
            ]))
        }
    }

    /// `if (c) { a } else if (d) { b } else { e }`: the bodies of the
    /// chain share one group, so they are all on one line or all broken
    /// (12-cirkalang.md §9.1 設計判断 30). The comments between a body and
    /// its `else` stay before `else`, which then starts a line
    /// (`} -- why\nelse {`).
    fn if_expr(&mut self, e: &Expr) -> Doc {
        let mut s = Seq::new();
        let mut one_line = true;
        let mut cur = e;
        while let ExprKind::If(c, t, f) = &cur.kind {
            let c = self.expr(c, Lvl::E);
            s.text("if (");
            s.push(c);
            s.text(") ");
            let (body, ol) = self.body_parts(t);
            one_line &= ol;
            s.push(body);
            let comments = match self.else_after(t.span) {
                Some(at) => self.flush(at),
                None => nil(),
            };
            if comments.is_empty() {
                s.text(" else ");
            } else {
                s.push(comments);
                s.text("else ");
            }
            if matches!(f.kind, ExprKind::If(..)) {
                let l = self.lead(f.span);
                s.push(l);
                cur = f;
                continue;
            }
            let (f, ol) = self.body_parts(f);
            one_line &= ol;
            s.push(f);
            break;
        }
        if one_line {
            group(s.doc())
        } else {
            broken(s.doc())
        }
    }

    /// The position of the `else` after the branch at `sp` (and the `}`s
    /// that close it), if it is in the source.
    fn else_after(&self, sp: Span) -> Option<u32> {
        if !self.real(sp) {
            return None;
        }
        let toks = self.tokens_from(sp.end);
        toks.iter()
            .find(|t| t.tok != Tok::RBrace)
            .filter(|t| t.tok == Tok::Kw(Kw::Else))
            .map(|t| t.span.start)
    }

    // ---- patterns ----

    pub fn pat(&mut self, p: &Pat, need: PLvl) -> Doc {
        let lead = self.lead(p.span);
        let lvl = match &p.kind {
            PatKind::OpSeq(..) => PLvl::Op,
            PatKind::Con(_, args) if !args.is_empty() => PLvl::Con,
            _ => PLvl::Atom,
        };
        let d = self.pat_at(p);
        if lvl < need {
            concat(vec![lead, text("("), d, text(")")])
        } else {
            concat(vec![lead, d])
        }
    }

    fn pat_items(&mut self, ps: &[Pat]) -> Vec<(Doc, Doc)> {
        ps.iter()
            .map(|q| {
                let d = self.pat(q, PLvl::Op);
                self.listed(d, q.span)
            })
            .collect()
    }

    fn pat_at(&mut self, p: &Pat) -> Doc {
        match &p.kind {
            PatKind::Var(x) => text(x.clone()),
            PatKind::Wild => text("_"),
            PatKind::Con(q, args) => {
                if is_op_name(&q.name) {
                    self.fail(p.span, "a constructor operator applied in prefix");
                }
                let mut s = Seq::new();
                s.text(qname(q));
                for a in args {
                    s.push(Doc::Line);
                    let d = self.pat(a, PLvl::Atom);
                    s.push(d);
                }
                group(nest(s.doc()))
            }
            PatKind::Lit(_, neg) => text(self.literal(p.span, *neg)),
            PatKind::Unit => text("()"),
            PatKind::Tuple(ps) => {
                let items = self.pat_items(ps);
                self.delimited("(", items, ")")
            }
            PatKind::List(ps) => {
                let items = self.pat_items(ps);
                self.delimited("[", items, "]")
            }
            PatKind::OpSeq(ps, ops) => {
                let mut s = Seq::new();
                for (k, q) in ps.iter().enumerate() {
                    if k > 0 {
                        s.text(format!(" {} ", op_ref(&ops[k - 1])));
                    }
                    let d = self.pat(q, PLvl::Con);
                    s.push(d);
                }
                s.doc()
            }
        }
    }
}

/// An operator of an operator sequence: `+`, `M.+`, `` `div` ``.
pub(crate) fn op_ref(o: &OpRef) -> String {
    if o.backtick || !is_op_name(&o.name.name) {
        format!("`{}`", qname(&o.name))
    } else {
        qname(&o.name)
    }
}

/// Whether the last argument of an application follows the others on
/// their line when it breaks (`print (\n  a,\n  b\n)`): a tuple, a list, a
/// closed form, or a lambda whose body is one.
pub(crate) fn huggable(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Tuple(xs) | ExprKind::List(xs) => !xs.is_empty(),
        _ => block_like(e),
    }
}

/// `f a b`: the arguments on the line of the function, or one per line;
/// with `hug`, the last argument follows the others on their line when
/// they fit there flat ([`doc::hug`]).
pub(crate) fn spread(head: Doc, args: Vec<Doc>, hug: bool) -> Doc {
    let n = args.len();
    if n == 0 {
        return head;
    }
    let hug = hug && !args[n - 1].starts_hard();
    let mut args = args;
    let last = if hug { args.pop() } else { None };
    let mut s = Seq::new();
    for a in args {
        s.push(Doc::Line);
        s.push(a);
    }
    let lead = concat(vec![head, nest(s.doc())]);
    match last {
        Some(l) => doc::hug(lead, text(" "), nil(), l),
        None => group(lead),
    }
}

/// The operands `lo..=hi` of a sequence and the operators between them
/// (`ops[lo..hi]`), laid out by breaking only before the weakest
/// operators of the range (BUG-0212, ADR-353). The operands between them
/// are laid out by the same rule, each as a group of its own, so a run of
/// stronger operators stays on one line while it fits and else breaks one
/// step further in. `hug_last`: the last operand of the sequence is a
/// closed form that may follow the others on their line.
fn layout_ops(
    docs: &mut [Option<Doc>],
    ops: &[(String, u8)],
    lo: usize,
    hi: usize,
    hug_last: bool,
) -> Doc {
    if lo == hi {
        return docs[lo].take().unwrap_or_else(nil);
    }
    let weakest = ops[lo..hi].iter().map(|o| o.1).min().unwrap_or(0);
    // The runs between the weakest operators, as ranges of operands, and
    // the operators that separate them.
    let mut runs = Vec::new();
    let mut cuts = Vec::new();
    let mut start = lo;
    for k in lo..hi {
        if ops[k].1 == weakest {
            runs.push((start, k));
            cuts.push(k);
            start = k + 1;
        }
    }
    runs.push((start, hi));
    let n = runs.len();
    let hug = hug_last && runs[n - 1].0 == runs[n - 1].1;
    let mut run_docs = Vec::with_capacity(n);
    for (i, &(a, b)) in runs.iter().enumerate() {
        let d = layout_ops(docs, ops, a, b, hug_last && i + 1 == n);
        // (The lines of a first run that breaks are one step deeper than
        // the lines that start with an operator.)
        run_docs.push(if i == 0 && a < b { nest(d) } else { d });
    }
    let mut run_docs = run_docs.into_iter();
    let first = run_docs.next().unwrap_or_else(nil);
    let mut rest: Vec<(String, Doc)> = cuts
        .iter()
        .map(|&k| ops[k].0.clone())
        .zip(run_docs)
        .collect();
    let last = if hug { rest.pop() } else { None };
    let mut s = Seq::new();
    for (o, d) in rest {
        s.push(Doc::Line);
        s.text(format!("{o} "));
        s.push(d);
    }
    let lead = concat(vec![first, nest(s.doc())]);
    match last {
        Some((o, last)) => doc::hug(lead, text(format!(" {o} ")), text(format!("{o} ")), last),
        None => group(lead),
    }
}

/// A name as written where it is defined.
pub(crate) fn name(n: &str) -> String {
    def_name(n)
}
