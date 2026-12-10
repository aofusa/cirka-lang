//! The typed program produced by the type checker: surface sugar is gone
//! except pattern matching, which the desugarer compiles.

use crate::types::*;
pub use achc_syntax::ast::LitStr;
use cirka_diagnostics::Span;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Int(i64),
    /// An integer literal above `i64::MAX` (only as an overloaded literal;
    /// resolved by the type checker).
    BigInt(u128),
    Double(f64),
    /// A character's code point (a surrogate among them, BUG-0068).
    Char(u32),
    /// A string literal of type `String` (`[Char]`).
    Str(LitStr),
}

#[derive(Clone, Debug)]
pub enum Expr {
    Local(String, Ty),
    /// A global with the instantiation of its scheme's variables.
    Global(String, Vec<Ty>),
    /// A constructor with the instantiation of its data type's parameters,
    /// then of its existential variables (FEAT-0140). The dictionaries of
    /// its context are its first arguments.
    Con(String, Vec<Ty>),
    Lit(Lit),
    App(Box<Expr>, Box<Expr>),
    Lam(String, Ty, Box<Expr>),
    Let(Vec<BindGroup>, Box<Expr>),
    /// Matches the variables against the clauses in order; falls through
    /// on pattern or guard failure. When no clause matches, the program
    /// fails as [`Fail`] says.
    Match(Vec<(String, Ty)>, Vec<Clause>, Ty, Fail),
    /// Runtime error (missing record field, failed match).
    Error(String, Ty),
    /// A class dictionary to be found by constraint solving (only during
    /// type checking).
    Hole(u32),
    /// An overloaded numeric literal at a type with the `Num` /
    /// `Fractional` dictionary in a hole (only during type checking).
    OverLit(Lit, Ty, u32),
    /// A representation-preserving conversion to the type (the
    /// dictionaries of newtype-derived instances).
    Coerce(Box<Expr>, Ty),
    /// The expression at a source span with its type, where `drop` /
    /// `release` may be inserted and linear-only arguments made strict
    /// (FEAT-0122). Only during type checking.
    Mark(Span, Box<Expr>, Ty),
}

/// What a match reports when no clause matches (BUG-0005): GHC 9.4's
/// text, `<loc>: Non-exhaustive patterns in function f` and the like. A
/// lazy pattern of the match that does not match fails at the same
/// location (`<loc>: Non-exhaustive patterns in Just x`).
#[derive(Clone, Debug, Default)]
pub struct Fail {
    /// GHC's location of the binding or expression (`f.hs:3:1-7`), when
    /// the source is known.
    pub loc: Option<String>,
    /// The text after the location (`Non-exhaustive patterns in case`);
    /// empty for a match the type checker generated, which reports the
    /// desugarer's own text.
    pub what: String,
}

impl Fail {
    pub fn new(loc: Option<String>, what: impl Into<String>) -> Fail {
        Fail {
            loc,
            what: what.into(),
        }
    }

    /// GHC's text of a failure at `loc`: `<loc>: <what>` and a newline
    /// (GHC's `untangle` ends the texts of `PatternMatchFail` with one).
    pub fn text(loc: Option<&str>, what: &str) -> String {
        match loc {
            Some(l) => format!("{l}: {what}\n"),
            None => format!("{what}\n"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Clause {
    pub pats: Vec<Pat>,
    pub rhs: Rhs,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Rhs {
    pub wheres: Vec<BindGroup>,
    pub body: Vec<(Vec<Guard>, Expr)>,
}

#[derive(Clone, Debug)]
pub enum Guard {
    Bool(Expr),
    /// `p <- e`; the span of the guard is the key of its GADT equalities
    /// in [`crate::infer::Tc::clause_refine`] (FEAT-0146).
    Bind(Pat, Expr, Span),
    Let(Vec<BindGroup>),
}

#[derive(Clone, Debug)]
pub enum Pat {
    Var(String, Ty),
    Wild(Ty),
    Lit(Lit, Ty),
    /// The column type's parameters, then the skolems bound for the
    /// existential variables (FEAT-0140); the sub-patterns of all the
    /// fields, the context's dictionaries (`$edictN` variables) first.
    Con(String, Vec<Ty>, Vec<Pat>),
    As(String, Ty, Box<Pat>),
    /// `~p`, with GHC's text of `p` for its failure (`Just x`, [`Fail`]).
    Lazy(Box<Pat>, String),
    Bang(Box<Pat>),
    /// An overloaded numeric literal: matches when the `Bool`-valued test
    /// (`(== lit)`) applied to the scrutinee is `True`.
    OverLit(Lit, Box<Expr>, Ty),
    /// Matches the column at the type, equal to the column's type under
    /// the GADT equalities of the clause's earlier patterns (FEAT-0140):
    /// the column is cast to the type, then matched by the pattern. The
    /// number is how many of the clause's own equalities were in force at
    /// the pattern (the type checker's final pass applies only those).
    Coerce(Ty, Box<Pat>, usize),
    /// Matches a column of a polymorphic type (RankNTypes, FEAT-0155)
    /// instantiated: the function that instantiates it (applying the
    /// dictionaries of its context), the column's type, the instantiated
    /// type, and the pattern that matches there.
    View(Box<Expr>, Ty, Ty, Box<Pat>),
}

#[derive(Clone, Debug)]
pub enum BindGroup {
    NonRec(Bind),
    Rec(Vec<Bind>),
}

impl BindGroup {
    pub fn binds(&self) -> &[Bind] {
        match self {
            BindGroup::NonRec(b) => std::slice::from_ref(b),
            BindGroup::Rec(bs) => bs,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Bind {
    pub name: String,
    /// Quantified type variables with their kinds.
    pub tvs: Vec<(String, Kind)>,
    pub ty: Ty,
    pub rhs: Expr,
    pub span: Span,
    /// Evaluated before the body of the `let` (a bang pattern binding).
    pub strict: bool,
}

#[derive(Clone, Debug)]
pub struct DataDecl {
    pub name: String,
    pub params: Vec<(String, Kind)>,
    pub cons: Vec<ConDecl>,
    pub newtype: bool,
}

#[derive(Clone, Debug)]
pub struct ConDecl {
    pub name: String,
    /// All the fields of the value: the `ndicts` dictionaries of the
    /// constructor's context, then the source fields. They mention the
    /// data type's parameters and the names of `exists`.
    pub fields: Vec<Ty>,
    pub strict: Vec<bool>,
    /// The number of leading dictionary fields (FEAT-0140; lazy).
    pub ndicts: usize,
    /// The existential type variables (unique names) with their kinds.
    pub exists: Vec<(String, Kind)>,
    /// The local type equalities `param i ~ t` of a GADT constructor.
    pub eqs: Vec<(usize, Ty)>,
}

impl ConDecl {
    /// A constructor with no existential variables, context or
    /// equalities: what Haskell 98 can declare.
    pub fn vanilla(&self) -> bool {
        self.ndicts == 0 && self.exists.is_empty() && self.eqs.is_empty()
    }
}

/// `foreign import prim "name"` or `foreign import ccall "name"`.
#[derive(Clone, Debug)]
pub struct Foreign {
    pub name: String,
    pub callconv: String,
    pub entity: String,
    pub tvs: Vec<(String, Kind)>,
    pub ty: Ty,
    pub span: Span,
    /// A function of an `extern "C"` block (FEAT-0130): `Maybe` of a
    /// pointer may be passed and returned (NULL is `Nothing`).
    pub ext: bool,
    /// `link "name"` of its extern block.
    pub link: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Program {
    pub datas: Vec<DataDecl>,
    pub foreigns: Vec<Foreign>,
    /// Top-level bindings of all modules in dependency order.
    pub binds: Vec<BindGroup>,
    /// `Main.main`, if present.
    pub main: Option<String>,
    pub warnings: Vec<cirka_diagnostics::Diagnostic>,
    /// The existential type variables of constructors and the skolems
    /// bound for them by patterns (FEAT-0140): `Any` in Core.
    pub any_vars: HashSet<String>,
    /// The type and data families (FEAT-0141) and their arities: their
    /// applications are `Any` in Core.
    pub families: HashMap<String, usize>,
    /// The representation kinds of the parameters of every type
    /// constructor (FEAT-0142): a type argument of an arrow kind at a
    /// parameter of kind `Type` (a poly-kinded or promoted-kind one) is
    /// `Any` in Core.
    pub con_kinds: HashMap<String, Vec<Kind>>,
}

// ---- printing (`--dump=tc`) ----

pub fn print_program(p: &Program) -> String {
    let mut s = String::new();
    for d in &p.datas {
        let ps: Vec<&str> = d.params.iter().map(|x| x.0.as_str()).collect();
        let _ = writeln!(s, "data {} {}", d.name, ps.join(" "));
        for c in &d.cons {
            let fs: Vec<String> = c
                .fields
                .iter()
                .zip(&c.strict)
                .map(|(t, st)| format!("{}{}", if *st { "!" } else { "" }, show_atom(t)))
                .collect();
            let _ = write!(s, "  {} {}", c.name, fs.join(" "));
            // GADT and existential constructors (FEAT-0140) only.
            if !c.exists.is_empty() {
                let vs: Vec<&str> = c.exists.iter().map(|x| x.0.as_str()).collect();
                let _ = write!(s, " (exists {})", vs.join(" "));
            }
            for (i, t) in &c.eqs {
                let p = d.params.get(*i).map(|x| x.0.as_str()).unwrap_or("?");
                let _ = write!(s, " ({p} ~ {})", show(t));
            }
            let _ = writeln!(s);
        }
    }
    for f in &p.foreigns {
        let _ = writeln!(
            s,
            "foreign {} {:?} {} :: {}",
            f.callconv,
            f.entity,
            f.name,
            show(&f.ty)
        );
    }
    for g in &p.binds {
        print_group(g, 0, &mut s);
    }
    s
}

/// The bindings of one module (snapshot tests).
pub fn print_module_binds(p: &Program, module: &str) -> String {
    let prefix = format!("{module}.");
    let mut s = String::new();
    for g in &p.binds {
        if g.binds().iter().any(|b| b.name.starts_with(&prefix)) {
            print_group(g, 0, &mut s);
        }
    }
    s
}

fn show_atom(t: &Ty) -> String {
    let x = show(t);
    if x.contains(' ') && !x.starts_with('[') && !x.starts_with('(') {
        format!("({x})")
    } else {
        x
    }
}

fn indent(n: usize, s: &mut String) {
    for _ in 0..n {
        s.push_str("  ");
    }
}

fn print_group(g: &BindGroup, n: usize, s: &mut String) {
    if let BindGroup::Rec(_) = g {
        indent(n, s);
        s.push_str("rec\n");
    }
    for b in g.binds() {
        indent(n, s);
        let tvs: Vec<&str> = b
            .tvs
            .iter()
            .map(|x| achc_rename::display_name(&x.0))
            .collect();
        let q = if tvs.is_empty() {
            String::new()
        } else {
            format!("forall {}. ", tvs.join(" "))
        };
        let _ = writeln!(s, "{} :: {q}{}", b.name, show(&b.ty));
        indent(n, s);
        let _ = write!(s, "{} = ", b.name);
        expr(&b.rhs, n + 1, s);
        s.push('\n');
    }
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Int(n) => n.to_string(),
        Lit::BigInt(n) => n.to_string(),
        Lit::Double(x) => format!("{x:?}"),
        Lit::Char(c) => achc_syntax::ast::show_char(*c),
        Lit::Str(t) => format!("{t:?}"),
    }
}

fn tys(ts: &[Ty]) -> String {
    ts.iter().map(|t| format!(" @{}", show_atom(t))).collect()
}

pub fn pat(p: &Pat) -> String {
    match p {
        Pat::Var(v, _) => v.clone(),
        Pat::Wild(_) => "_".into(),
        Pat::Lit(l, _) => lit(l),
        Pat::Con(c, _, ps) if ps.is_empty() => short(c).to_string(),
        Pat::Con(c, _, ps) => {
            let v: Vec<String> = ps.iter().map(pat).collect();
            format!("({} {})", short(c), v.join(" "))
        }
        Pat::As(v, _, p) => format!("{v}@{}", pat(p)),
        Pat::Lazy(p, _) => format!("~{}", pat(p)),
        Pat::Bang(p) => format!("!{}", pat(p)),
        Pat::OverLit(l, _, _) => format!("{}?", lit(l)),
        Pat::Coerce(t, p, _) => format!("(coerce {} :: {})", pat(p), show(t)),
        Pat::View(_, _, t, p) => format!("(inst {} :: {})", pat(p), show(t)),
    }
}

fn expr(e: &Expr, n: usize, s: &mut String) {
    match e {
        Expr::Local(v, _) => s.push_str(v),
        Expr::Global(g, ts) | Expr::Con(g, ts) => {
            s.push_str(g);
            s.push_str(&tys(ts));
        }
        Expr::Lit(l) => s.push_str(&lit(l)),
        Expr::App(f, a) => {
            s.push('(');
            expr(f, n, s);
            s.push(' ');
            expr(a, n, s);
            s.push(')');
        }
        Expr::Lam(x, t, b) => {
            let _ = write!(s, "(\\({x} :: {}) -> ", show(t));
            expr(b, n, s);
            s.push(')');
        }
        Expr::Let(gs, b) => {
            s.push_str("let\n");
            for g in gs {
                print_group(g, n + 1, s);
            }
            indent(n, s);
            s.push_str("in ");
            expr(b, n, s);
        }
        Expr::Match(vs, cls, _, _) => {
            let v: Vec<&str> = vs.iter().map(|x| x.0.as_str()).collect();
            let _ = write!(s, "match {} {{", v.join(" "));
            for c in cls {
                s.push('\n');
                indent(n + 1, s);
                let ps: Vec<String> = c.pats.iter().map(pat).collect();
                s.push_str(&ps.join(" "));
                rhs(&c.rhs, n + 2, s);
            }
            s.push('\n');
            indent(n, s);
            s.push('}');
        }
        Expr::Error(m, _) => {
            let _ = write!(s, "error {m:?}");
        }
        Expr::Hole(h) => {
            let _ = write!(s, "?dict{h}");
        }
        Expr::OverLit(l, _, h) => {
            let _ = write!(s, "(fromLit ?dict{h} {})", lit(l));
        }
        Expr::Coerce(x, t) => {
            s.push_str("(coerce ");
            expr(x, n, s);
            let _ = write!(s, " :: {})", show(t));
        }
        Expr::Mark(_, x, _) => expr(x, n, s),
    }
}

fn rhs(r: &Rhs, n: usize, s: &mut String) {
    for (gs, e) in &r.body {
        if gs.is_empty() {
            s.push_str(" -> ");
        } else {
            s.push_str(" | ");
            for (i, g) in gs.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                match g {
                    Guard::Bool(e) => expr(e, n, s),
                    Guard::Bind(p, e, _) => {
                        let _ = write!(s, "{} <- ", pat(p));
                        expr(e, n, s);
                    }
                    Guard::Let(_) => s.push_str("let .."),
                }
            }
            s.push_str(" -> ");
        }
        expr(e, n, s);
    }
    if !r.wheres.is_empty() {
        s.push('\n');
        indent(n, s);
        s.push_str("where\n");
        for g in &r.wheres {
            print_group(g, n + 1, s);
        }
    }
}
