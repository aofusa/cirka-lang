//! S-expression dump of the AST (`--dump=ast`, snapshot tests).

use crate::ast::*;
use std::fmt::Write;

/// The whole AST of a module (its `Debug` form) without its source
/// positions: two parses of a program have the same structure when they
/// build the same AST wherever its parts are (the v2 syntax and the legacy
/// one, FEAT-0304). Unlike [`print_module`], it shows every field.
pub fn structure(m: &Module) -> String {
    // `ConDecl::from_fields` says how the v2 source wrote the type of a
    // constructor (as its fields, `C a b;`), which the legacy syntax
    // writes only as a type: the two syntaxes give the same structure.
    erase_spans(&format!("{m:#?}"))
        .lines()
        .filter(|l| !l.trim_start().starts_with("from_fields: "))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Any part of the AST without its source positions, on one line: what
/// `cirka fmt` compares declaration by declaration (FEAT-0306). Unlike
/// [`structure`], it keeps `ConDecl::from_fields`: the formatter writes a
/// constructor in the form of its source, and a text of the other form is
/// not the same module to it.
pub fn structure_compact<T: std::fmt::Debug>(x: &T) -> String {
    erase_spans(&format!("{x:?}"))
}

/// Replaces each `Span { … }` of a `Debug` form by `Span`.
fn erase_spans(s: &str) -> String {
    const SPAN: &str = "Span {";
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(SPAN) {
        let after = &rest[i + SPAN.len()..];
        // A span has no braces inside: its fields are numbers.
        let is_span = after.trim_start().starts_with("file: FileId(");
        let end = after.find('}').filter(|_| is_span);
        out.push_str(&rest[..i]);
        match end {
            Some(j) => {
                out.push_str("Span");
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(SPAN);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn print_module(m: &Module) -> String {
    let mut s = String::new();
    if let Some((n, _)) = &m.name {
        let _ = writeln!(s, "(module {})", n.join("."));
    }
    for i in &m.imports {
        let _ = write!(s, "(import {}", i.path.join("."));
        if let Some((a, _)) = &i.alias {
            let _ = write!(s, " as {}", a.join("."));
        }
        if let Some(ns) = &i.names {
            let ns: Vec<&str> = ns.iter().map(|(n, _)| n.as_str()).collect();
            let _ = write!(s, " ({})", ns.join(" "));
        }
        s.push_str(")\n");
    }
    for d in &m.decls {
        s.push_str(&decl(d));
        s.push('\n');
    }
    s
}

fn mult(m: &Option<Mult>) -> &'static str {
    match m {
        None => "",
        Some(Mult::Zero) => "0 ",
        Some(Mult::One) => "1 ",
        Some(Mult::Many) => "w ",
    }
}

fn names(ns: &[(String, cirka_diagnostics::Span)]) -> String {
    ns.iter()
        .map(|n| n.0.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn decl(d: &Decl) -> String {
    let p = if d.private { "private " } else { "" };
    match &d.kind {
        DeclKind::Fixity { assoc, prec, ops } => {
            let a = match assoc {
                Assoc::Left => "infixl",
                Assoc::Right => "infixr",
                Assoc::None => "infix",
            };
            format!("({p}{a} {prec} {})", names(ops))
        }
        DeclKind::Sig {
            names: ns,
            ty,
            totality,
            trusted,
        } => {
            let t = match totality {
                Some((crate::ast::Totality::Total, _)) => "total ",
                Some((crate::ast::Totality::Covering, _)) => "covering ",
                Some((crate::ast::Totality::Partial, _)) => "partial ",
                None => "",
            };
            let tr = if trusted.is_some() { "trusted " } else { "" };
            format!("({p}{tr}{t}sig ({}) {})", names(ns), expr(ty))
        }
        DeclKind::Clause {
            name,
            pats,
            rhs,
            measure,
            ..
        } => {
            let ps: Vec<String> = pats.iter().map(pat).collect();
            let m = match measure {
                Some(m) => format!(" (decreasing {})", expr(m)),
                None => String::new(),
            };
            format!("({p}def {name} ({}) {}{m})", ps.join(" "), expr(rhs))
        }
        DeclKind::Prim { name, ty, .. } => format!("({p}prim {name} {})", expr(ty)),
        DeclKind::Test {
            name, params, body, ..
        } if params.is_empty() => format!("({p}test {name:?} {})", expr(body)),
        DeclKind::Test {
            name, params, body, ..
        } => {
            let ps: Vec<String> = params.iter().map(binder).collect();
            format!("({p}test {name:?} ({}) {})", ps.join(" "), expr(body))
        }
        DeclKind::Tests(ds) => {
            let ds: Vec<String> = ds.iter().map(decl).collect();
            format!("({p}tests {})", ds.join(" "))
        }
        DeclKind::Export(e) => match &e.symbol {
            Some((sym, _)) => format!("(export {} {sym:?})", e.name),
            None => format!("(export {})", e.name),
        },
        DeclKind::Extern(b) => {
            let abi = match b.abi {
                crate::ast::Abi::C => "C",
                crate::ast::Abi::Cirka => "cirka",
            };
            let link: String = b
                .links
                .iter()
                .map(|(l, _)| format!(" (link {l:?})"))
                .collect();
            let mut sigs: Vec<String> = b
                .sigs
                .iter()
                .map(|s| {
                    let sym = match &s.symbol {
                        Some((x, _)) => format!(" (symbol {x:?})"),
                        None => String::new(),
                    };
                    let var = match s.variadic {
                        Some((n, _)) => format!(" (variadic {n})"),
                        None => String::new(),
                    };
                    format!("({}{sym}{var} {})", s.name, expr(&s.ty))
                })
                .collect();
            sigs.extend(b.items.iter().map(extern_item));
            format!("({p}extern {abi:?}{link} {})", sigs.join(" "))
        }
        DeclKind::Effect(e) => {
            let ps: Vec<String> = e.params.iter().map(param).collect();
            let ops: Vec<String> = e.ops.iter().map(decl).collect();
            format!(
                "({p}effect {} ({}) {})",
                e.name,
                ps.join(" "),
                ops.join(" ")
            )
        }
        DeclKind::Trait(t) => {
            let ctx: Vec<String> = t.context.iter().map(expr).collect();
            let ps: Vec<String> = t.params.iter().map(param).collect();
            let items: Vec<String> = t.items.iter().map(decl).collect();
            format!(
                "({p}trait ({}) {} ({}) {})",
                ctx.join(" "),
                t.name,
                ps.join(" "),
                items.join(" ")
            )
        }
        DeclKind::Impl(i) => {
            let ctx: Vec<String> = i.context.iter().map(expr).collect();
            let items: Vec<String> = i.items.iter().map(decl).collect();
            let vars: String = i
                .binders
                .iter()
                .map(|v| match &v.kind {
                    Some(k) => format!("{{{}{} : {}}} ", mult(&v.mult), v.name, expr(k)),
                    None => format!("{{{}{}}} ", mult(&v.mult), v.name),
                })
                .collect();
            format!(
                "({p}impl {vars}({}) {} {})",
                ctx.join(" "),
                expr(&i.head),
                items.join(" ")
            )
        }
        DeclKind::Data(dd) => {
            let mut s = format!("({p}data {}", dd.name);
            for pr in &dd.params {
                let _ = write!(s, " {}", param(pr));
            }
            if let Some(t) = &dd.sig {
                let _ = write!(s, " : {}", expr(t));
            }
            for c in &dd.cons {
                let cp = if c.private { "private " } else { "" };
                match &c.body {
                    ConBody::Sig(t) => {
                        let _ = write!(s, "\n  ({cp}{} : {})", c.name, expr(t));
                    }
                    ConBody::Fields(fs) => {
                        let f: Vec<String> = fs.iter().map(expr).collect();
                        let _ = write!(s, "\n  ({cp}{} {})", c.name, f.join(" "));
                    }
                }
            }
            if !dd.deriving.is_empty() {
                let ds: Vec<String> = dd.deriving.iter().map(|d| d.0.to_string()).collect();
                let _ = write!(s, "\n  (deriving {})", ds.join(" "));
            }
            s.push(')');
            s
        }
    }
}

fn param(pr: &Param) -> String {
    match &pr.ty {
        Some(t) => format!("({}{} : {})", mult(&pr.mult), names(&pr.names), expr(t)),
        None => names(&pr.names),
    }
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Int(n) => n.to_string(),
        Lit::Float(x) => format!("{x:?}"),
        Lit::Char(c) => format!("{c:?}"),
        Lit::Str(s) => format!("{s:?}"),
    }
}

fn op(o: &OpRef) -> String {
    if o.backtick {
        format!("`{}`", o.name)
    } else {
        o.name.to_string()
    }
}

fn binder(b: &LamBinder) -> String {
    let n = b.name.clone().unwrap_or("_".into());
    match &b.ty {
        Some(t) => format!("({}{n} : {})", mult(&b.mult), expr(t)),
        None => n,
    }
}

pub fn expr(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Var(q) => q.to_string(),
        ExprKind::Lit(l) => lit(l),
        ExprKind::Hole(h) => format!("?{h}"),
        ExprKind::Wildcard => "_".into(),
        ExprKind::Type => "Type".into(),
        ExprKind::LType => "LType".into(),
        ExprKind::Unit => "()".into(),
        ExprKind::App(f, a) => {
            let mut args = vec![a];
            let mut h = f;
            while let ExprKind::App(g, b) = &h.kind {
                args.push(b);
                h = g;
            }
            args.reverse();
            let a: Vec<String> = args.iter().map(|x| expr(x)).collect();
            format!("({} {})", expr(h), a.join(" "))
        }
        ExprKind::Lam(bs, body) => {
            let b: Vec<String> = bs.iter().map(binder).collect();
            format!("(\\ ({}) {})", b.join(" "), expr(body))
        }
        ExprKind::Let(bs, body) => {
            let b: Vec<String> = bs.iter().map(let_bind).collect();
            format!("(let ({}) {})", b.join(" "), expr(body))
        }
        ExprKind::Case(s, alts) => {
            let a: Vec<String> = alts
                .iter()
                .map(|a| format!("({} => {})", pat(&a.pat), expr(&a.rhs)))
                .collect();
            format!("(case {} {})", expr(s), a.join(" "))
        }
        ExprKind::If(c, t, f) => format!("(if {} {} {})", expr(c), expr(t), expr(f)),
        ExprKind::Equal(a, b) => format!("(= {} {})", expr(a), expr(b)),
        ExprKind::Subset(x, _, a, p) => format!("(subset {x} {} {})", expr(a), expr(p)),
        ExprKind::Rewrite(p, e) => format!("(rewrite {} {})", expr(p), expr(e)),
        ExprKind::With(s, alts) => {
            let a: Vec<String> = alts
                .iter()
                .map(|a| format!("({} => {})", pat(&a.pat), expr(&a.rhs)))
                .collect();
            format!("(with {} {})", expr(s), a.join(" "))
        }
        ExprKind::Do(ss) => {
            let s: Vec<String> = ss
                .iter()
                .map(|s| match s {
                    Stmt::Bind(x, _, e) => format!("({x} <- {})", expr(e)),
                    Stmt::Let(bs) => {
                        let b: Vec<String> = bs.iter().map(let_bind).collect();
                        format!("(let {})", b.join(" "))
                    }
                    Stmt::Expr(e) => expr(e),
                    Stmt::Try(Some((x, _)), e, _) => format!("({x} <- {}?)", expr(e)),
                    Stmt::Try(None, e, _) => format!("({}?)", expr(e)),
                    Stmt::BindPat(p, e, alts) => {
                        let mut s = format!("({} <- {}", pat(p), expr(e));
                        for a in alts {
                            let _ = write!(s, " | {} => {}", pat(&a.pat), expr(&a.rhs));
                        }
                        s.push(')');
                        s
                    }
                })
                .collect();
            format!("(do {})", s.join(" "))
        }
        ExprKind::Pi {
            mult: m,
            implicit,
            names: ns,
            dom,
            cod,
        } => {
            if ns.is_empty() {
                format!("(-> {} {})", expr(dom), expr(cod))
            } else if *implicit {
                format!(
                    "(-> {{{}{} : {}}} {})",
                    mult(m),
                    names(ns),
                    expr(dom),
                    expr(cod)
                )
            } else {
                format!(
                    "(-> ({}{} : {}) {})",
                    mult(m),
                    names(ns),
                    expr(dom),
                    expr(cod)
                )
            }
        }
        ExprKind::Ann(e, t) => format!("(the {} {})", expr(t), expr(e)),
        ExprKind::Tuple(es) => {
            let a: Vec<String> = es.iter().map(expr).collect();
            format!("(tuple {})", a.join(" "))
        }
        ExprKind::List(es) => {
            let a: Vec<String> = es.iter().map(expr).collect();
            format!("[{}]", a.join(" "))
        }
        ExprKind::OpSeq { neg, operands, ops } => {
            let mut s = String::from("(ops");
            if neg.is_some() {
                s.push_str(" neg");
            }
            for (i, x) in operands.iter().enumerate() {
                if i > 0 {
                    let _ = write!(s, " {}", op(&ops[i - 1]));
                }
                let _ = write!(s, " {}", expr(x));
            }
            s.push(')');
            s
        }
        ExprKind::LeftSection(e, o) => format!("(section {} {})", expr(e), op(o)),
        ExprKind::RightSection(o, e) => format!("(section {} {})", op(o), expr(e)),
    }
}

fn let_bind(b: &LetBind) -> String {
    let mut s = format!("({}{}", mult(&b.mult), b.name);
    for a in &b.args {
        let _ = write!(s, " {}", pat(a));
    }
    if let Some(t) = &b.ty {
        let _ = write!(s, " : {}", expr(t));
    }
    let _ = write!(s, " = {})", expr(&b.rhs));
    s
}

pub fn pat(p: &Pat) -> String {
    match &p.kind {
        PatKind::Var(x) => x.clone(),
        PatKind::Wild => "_".into(),
        PatKind::Con(c, args) if args.is_empty() => c.to_string(),
        PatKind::Con(c, args) => {
            let a: Vec<String> = args.iter().map(pat).collect();
            format!("({c} {})", a.join(" "))
        }
        PatKind::Lit(l, neg) => format!("{}{}", if *neg { "-" } else { "" }, lit(l)),
        PatKind::Unit => "()".into(),
        PatKind::Tuple(ps) => {
            let a: Vec<String> = ps.iter().map(pat).collect();
            format!("(tuple {})", a.join(" "))
        }
        PatKind::List(ps) => {
            let a: Vec<String> = ps.iter().map(pat).collect();
            format!("[{}]", a.join(" "))
        }
        PatKind::OpSeq(ps, ops) => {
            let mut s = String::from("(ops");
            for (i, x) in ps.iter().enumerate() {
                if i > 0 {
                    let _ = write!(s, " {}", op(&ops[i - 1]));
                }
                let _ = write!(s, " {}", pat(x));
            }
            s.push(')');
            s
        }
    }
}

fn extern_item(i: &crate::ast::ExternItem) -> String {
    use crate::ast::ExternItemKind as K;
    match &i.kind {
        K::Opaque => format!("(type {})", i.name),
        K::Alias(t) => format!("(type {} {})", i.name, expr(t)),
        K::Const { ty, value } => format!("(const {} {} {})", i.name, expr(ty), expr(value)),
        K::Enum { repr, consts } => {
            let cs: Vec<String> = consts
                .iter()
                .map(|c| format!("({} {})", c.name, expr(&c.value)))
                .collect();
            format!("(enum {} {} {})", i.name, expr(repr), cs.join(" "))
        }
        K::Record {
            union,
            packed,
            fields,
        } => {
            let fs: Vec<String> = fields
                .iter()
                .map(|f| format!("({} {})", f.name, expr(&f.ty)))
                .collect();
            let w = match (union, packed) {
                (true, _) => "union",
                (false, true) => "packed-struct",
                (false, false) => "struct",
            };
            format!("({w} {} {})", i.name, fs.join(" "))
        }
    }
}
