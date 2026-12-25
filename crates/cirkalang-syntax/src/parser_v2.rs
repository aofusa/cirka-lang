//! Recursive-descent parser of the v2 syntax (12-cirkalang.md §9.1,
//! FEAT-0304).
//!
//! The v2 syntax has no layout rule: blocks are explicit `{ … }` and their
//! items are separated by `;`. The parser builds the AST of the legacy
//! syntax ([`crate::parser`]), so the later stages do not depend on the
//! syntax of a module:
//!
//! - `fn f[implicit a : Type, C a](x : A, lin y : B) -> R ensures (r =>
//!   q) { e }` is the signature `f : {a : Type} -> C a => (x : A) -> (1 y
//!   : B) -> R` with the contract of spec-v0.0.4.md §4 (`ensures (r => q)`
//!   is `ensures \r => q`: `r` names the result), and the clause `f x y =
//!   e`. A method of an `impl` has no types: `fn f(x, y) { e }`.
//! - `requires (p)` is a precondition of the whole function, which its
//!   callers prove: the erased implicit parameter `{0 requires$ : {u$ : ()
//!   | p}}`, after the last parameter that `p` names ([`requires_at`]).
//!   The legacy syntax refines the last explicit parameter instead.
//! - `{ let x = a; b }` is `let x = a in b`, `match e { P => a; … }` is
//!   `case`, `if (c) { a } else { b }` is `if`, `do { s; … }` is `do`. A
//!   body that is one `do` drops the block around it: `fn main() -> IO ()
//!   do { … }` (also the bodies of tests, borrows and `if` branches).
//! - `borrow x as a in r { e }` is `borrow x (\r, a => e)`; without `in r`
//!   the region has no name (`\_`).
//! - The names of the arguments of an `effect` operation are labels:
//!   `fn tick(n : Int) -> ();` is `tick : Int -> ()`.
//! - `refined(x : A | p)` is `{x : A | p}`, `a === b` is `a = b`, and the
//!   multiplicities `erased`, `lin`, `many` are `0`, `1`, `ω`.
//!
//! Errors carry their position; the parser recovers at `;` and `}` and
//! never panics, also on truncated input and deep nesting (E1010).

use crate::ast::*;
use crate::lexer::{Kw, Tok, Token};
use crate::parser::{
    check_effect_ops, check_impl_items, check_link, check_tests_block, check_trait_items,
    context_items, contract_error, extern_abi, refine_last_param, refine_result, strip_ellipsis,
    wild,
};
use crate::surface::FnParams;
use cirka_diagnostics::{Diagnostic, Span};
use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

type R<T> = Result<T, ()>;

/// How deeply declarations, expressions and patterns may nest. Deeper
/// input is reported (E1010) instead of exhausting the stack.
pub const MAX_DEPTH: u32 = 256;

/// The help for a declaration in a block of expressions.
const LOCAL_FN_HELP: &str =
    "write a local function as `let f = \\(x : A) => e;`, or declare it with `fn` at the top level";

/// Where a declaration is: what a `fn` may look like depends on it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Top,
    Tests,
    Trait,
    Impl,
    Effect,
}

/// The modifiers before a declaration.
#[derive(Default)]
struct Mods {
    private: bool,
    totality: Option<(Totality, Span)>,
    trusted: Option<Span>,
    /// The last modifier that applies only to a function.
    fn_only: Option<(Kw, Span)>,
    /// The first modifier.
    first: Option<(Kw, Span)>,
}

/// What a block of declarations contains: it decides which declarations
/// cannot be in it, where a `}` that is missing is found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Contents {
    /// The constructors of `data`.
    Cons,
    /// The declarations of `extern`.
    Extern,
    /// The constants of an extern `enum`, the fields of a `struct`.
    Fields,
    /// The functions of `trait`, `impl` and `effect`.
    Methods,
    /// The declarations of `tests`.
    Decls,
}

/// An item between `[` and `]`.
enum BItem {
    /// `implicit x : A` (`mult` is `None`), or `erased` / `lin` / `many`
    /// instead of `implicit`.
    Binder {
        mult: Option<Mult>,
        name: String,
        span: Span,
        ty: Expr,
        start: Span,
    },
    /// A constraint such as `Eq a`: an instance argument.
    Constraint(Expr),
}

/// A parameter between `(` and `)`.
enum PItem {
    /// `x : A` (also `refined(x : A | p)`, which names `x`).
    Named {
        mult: Option<Mult>,
        name: String,
        span: Span,
        ty: Expr,
        start: Span,
    },
    /// A name alone: an untyped parameter, or (in a declaration without a
    /// body) a type, such as a type variable declared in brackets.
    Bare {
        mult: Option<Mult>,
        name: String,
        span: Span,
        start: Span,
    },
    /// A type without a name.
    Type {
        mult: Option<Mult>,
        ty: Expr,
        start: Span,
    },
    /// `...`: the variadic arguments of an extern function.
    Dots(Span),
}

impl PItem {
    fn start(&self) -> Span {
        match self {
            PItem::Named { start, .. } | PItem::Bare { start, .. } | PItem::Type { start, .. } => {
                *start
            }
            PItem::Dots(sp) => *sp,
        }
    }
}

/// An item of a block expression.
enum BlockItem {
    Let(LetBind, Span),
    Expr(Expr),
}

/// The parts of `fn name[…](…) -> R requires (…) … ` before the body.
struct FnHeader {
    name: String,
    name_span: Span,
    brackets: Vec<BItem>,
    params: Vec<PItem>,
    result: Option<Expr>,
    requires: Vec<(Span, Expr)>,
    ensures: Vec<(Span, Expr)>,
    measure: Option<(Span, Expr)>,
    /// `fn put, replace(…)` (an error): the names after the first one,
    /// declared alike.
    others: Vec<(String, Span)>,
    /// The `,` after the first name and the start of the rest of the
    /// header, for the error.
    others_at: (Span, Span),
}

struct Parser<'s> {
    /// The source text, for helps that quote it (FEAT-0306).
    src: &'s str,
    toks: Vec<Token>,
    pos: usize,
    errs: Vec<Diagnostic>,
    depth: u32,
    /// E1010 was reported (once).
    too_deep: bool,
    /// For each token: whether a `}` after it closes the block it is in
    /// (the braces from it on do not balance), see [`Parser::closed_after`].
    closes: Vec<bool>,
    /// For each `[`: the position of its `]`, if any.
    rbracket: Vec<Option<usize>>,
    /// The position where a missing `}` was reported, so that the blocks
    /// around the innermost one do not report it again.
    unclosed_at: Option<usize>,
    /// The position after the body of the last function at the top level,
    /// and its name: a `where` there is a local `where` (FEAT-0306).
    after_fn_body: Option<(usize, String)>,
    /// The parameters of the function headers as written, when they are
    /// asked for ([`parse_module_with_surface`]).
    fn_params: Option<HashMap<Span, FnParams>>,
}

/// For each token, whether the braces from it on close a block that is
/// open before it: some depth after it is below the depth before it.
fn brace_closes(toks: &[Token]) -> Vec<bool> {
    let mut depth = Vec::with_capacity(toks.len() + 1);
    let mut d = 0i64;
    depth.push(d);
    for t in toks {
        d += match t.tok {
            Tok::LBrace => 1,
            Tok::RBrace => -1,
            _ => 0,
        };
        depth.push(d);
    }
    let mut out = vec![false; toks.len()];
    let mut min_after = i64::MAX;
    for i in (0..toks.len()).rev() {
        min_after = min_after.min(depth[i + 1]);
        out[i] = min_after < depth[i];
    }
    out
}

/// For each `[`, the position of the `]` that closes it.
fn bracket_pairs(toks: &[Token]) -> Vec<Option<usize>> {
    let mut out = vec![None; toks.len()];
    let mut open = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        match t.tok {
            Tok::LBracket => open.push(i),
            Tok::RBracket => {
                if let Some(o) = open.pop() {
                    out[o] = Some(i);
                }
            }
            _ => {}
        }
    }
    out
}

/// Parses a module from the tokens of [`crate::lexer::lex_v2`] of `src`.
pub fn parse_module(src: &str, toks: Vec<Token>) -> (Module, Vec<Diagnostic>) {
    let mut p = Parser::new(src, toks);
    let m = p.module();
    (m, p.errs)
}

/// [`parse_module`] that also returns the parameters of each function
/// header as written, by the span of the function's name (FEAT-0306,
/// [`crate::surface`]).
pub fn parse_module_with_surface(
    src: &str,
    toks: Vec<Token>,
) -> (Module, HashMap<Span, FnParams>, Vec<Diagnostic>) {
    let mut p = Parser::new(src, toks);
    p.fn_params = Some(HashMap::new());
    let m = p.module();
    (m, p.fn_params.take().unwrap_or_default(), p.errs)
}

/// Parses an expression that makes up all the tokens of `src`.
pub fn parse_expr_tokens(src: &str, toks: Vec<Token>) -> (Option<Expr>, Vec<Diagnostic>) {
    let mut p = Parser::new(src, toks);
    let e = p.expr().ok();
    if e.is_some() && !p.at(&Tok::Eof) {
        p.error_here("the end of the expression");
    }
    (e, p.errs)
}

fn var(name: String, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Var(QName::simple(name)),
        span,
    }
}

fn var_or_wild_pat(name: &str, span: Span) -> Pat {
    let kind = if name == "_" {
        PatKind::Wild
    } else {
        PatKind::Var(name.to_string())
    };
    Pat { kind, span }
}

/// `fn put, replace(…)` (an error, FEAT-0306): the declarations `decls` of
/// `put` again for each other name, as if each had its own `fn`.
fn declare_alike(decls: Vec<Decl>, others: &[(String, Span)]) -> Vec<Decl> {
    let mut all = decls.clone();
    for (n, sp) in others {
        for d in &decls {
            let mut d = d.clone();
            match &mut d.kind {
                DeclKind::Sig { names, .. } => *names = vec![(n.clone(), *sp)],
                DeclKind::Clause {
                    name, name_span, ..
                } => {
                    *name = n.clone();
                    *name_span = *sp;
                }
                _ => {}
            }
            all.push(d);
        }
    }
    all
}
fn pi(
    mult: Option<Mult>,
    implicit: bool,
    names: Vec<(String, Span)>,
    dom: Expr,
    cod: Expr,
    span: Span,
) -> Expr {
    Expr {
        kind: ExprKind::Pi {
            mult,
            implicit,
            names,
            dom: Box::new(dom),
            cod: Box::new(cod),
        },
        span,
    }
}

/// `C : f1 -> … -> T p1 … pn …`: the type of a constructor with fields in
/// the v2 syntax, for a hint. The final `…` stands for the indices, and a
/// field that cannot be shown is `…` too.
/// The word of a multiplicity in front of a binder (`lin `), or nothing.
fn mult_word_of(m: Option<Mult>) -> &'static str {
    match m {
        Some(Mult::Zero) => "erased ",
        Some(Mult::One) => "lin ",
        Some(Mult::Many) => "many ",
        None => "",
    }
}

fn con_type_hint(con: &str, fields: &[Expr], data: &str, params: &[Param]) -> String {
    let mut s = if con.starts_with(':') {
        format!("({con}) : ")
    } else {
        format!("{con} : ")
    };
    for f in fields {
        s.push_str(&surface_at(f, 1).unwrap_or_else(|| "…".into()));
        s.push_str(" -> ");
    }
    s.push_str(data);
    for (n, _) in params.iter().flat_map(|p| &p.names) {
        s.push(' ');
        s.push_str(n);
    }
    s.push_str(" …");
    s
}

/// A simple type in the v2 syntax (names, applications, arrows, tuples,
/// lists, literals) and its precedence: 0 an arrow, 1 an application, 2 an
/// atom. `None`: another form.
fn surface(e: &Expr) -> Option<(String, u8)> {
    let list = |es: &[Expr]| -> Option<String> {
        let items: Option<Vec<String>> = es.iter().map(|e| surface_at(e, 0)).collect();
        Some(items?.join(", "))
    };
    Some(match &e.kind {
        ExprKind::Var(q) if q.is_op() => (format!("({q})"), 2),
        ExprKind::Var(q) => (q.to_string(), 2),
        ExprKind::Type => ("Type".into(), 2),
        ExprKind::LType => ("LType".into(), 2),
        ExprKind::Unit => ("()".into(), 2),
        ExprKind::Wildcard => ("_".into(), 2),
        ExprKind::Lit(Lit::Int(n)) => (n.to_string(), 2),
        ExprKind::Lit(Lit::Str(s)) => (format!("{s:?}"), 2),
        ExprKind::Tuple(es) => (format!("({})", list(es)?), 2),
        ExprKind::List(es) => (format!("[{}]", list(es)?), 2),
        ExprKind::App(f, a) => (format!("{} {}", surface_at(f, 1)?, surface_at(a, 2)?), 1),
        ExprKind::Pi {
            mult: None,
            implicit: false,
            names,
            dom,
            cod,
        } if names.is_empty() => (
            format!("{} -> {}", surface_at(dom, 1)?, surface_at(cod, 0)?),
            0,
        ),
        _ => return None,
    })
}

/// [`surface`] in parentheses when its precedence is below `min`.
fn surface_at(e: &Expr, min: u8) -> Option<String> {
    let (s, prec) = surface(e)?;
    Some(if prec < min { format!("({s})") } else { s })
}

/// Is the name of an argument `x : A` of an operation of an `effect` a
/// label ([`Parser::effect_labels`])? Not with a multiplicity or a
/// refinement, which are left for the E1122 of [`check_effect_ops`].
fn is_label(mult: Option<Mult>, ty: &Expr) -> bool {
    mult.is_none() && !matches!(ty.kind, ExprKind::Subset(..))
}

/// The first use of `x`, the name of the argument `i` of an operation, by
/// the rest of its signature: the types of the later arguments (a name
/// alone is a type there), the result and `ensures`. A later argument of
/// the same name hides it.
fn label_use(h: &FnHeader, i: usize, x: &str) -> Option<Span> {
    for p in &h.params[i + 1..] {
        match p {
            PItem::Named { name, ty, .. } => {
                if let Some(sp) = mentions(ty, x) {
                    return Some(sp);
                }
                if name == x {
                    return None;
                }
            }
            PItem::Bare { name, span, .. } if name == x => return Some(*span),
            PItem::Type { ty, .. } => {
                if let Some(sp) = mentions(ty, x) {
                    return Some(sp);
                }
            }
            PItem::Bare { .. } | PItem::Dots(_) => {}
        }
    }
    // `requires` is E1008 on an operation ([`Parser::preconditions`]).
    let contracts = h.ensures.iter().map(|(_, e)| e);
    h.result
        .iter()
        .chain(contracts)
        .find_map(|e| mentions(e, x))
}

/// The first use of the unqualified name `x` in `e`, outside the binders
/// that hide it (of `Π`, lambdas, `let`, patterns, `<-` and subset types).
fn mentions(e: &Expr, x: &str) -> Option<Span> {
    let op = |o: &OpRef| (o.name.module.is_empty() && o.name.name == x).then_some(o.span);
    let alts = |alts: &[Alt]| {
        alts.iter()
            .filter(|a| !binds(&a.pat, x))
            .find_map(|a| mentions(&a.rhs, x))
    };
    match &e.kind {
        ExprKind::Var(q) => (q.module.is_empty() && q.name == x).then_some(e.span),
        ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => None,
        ExprKind::App(a, b)
        | ExprKind::Ann(a, b)
        | ExprKind::Equal(a, b)
        | ExprKind::Rewrite(a, b) => mentions(a, x).or_else(|| mentions(b, x)),
        ExprKind::If(c, a, b) => mentions(c, x)
            .or_else(|| mentions(a, x))
            .or_else(|| mentions(b, x)),
        ExprKind::Tuple(es) | ExprKind::List(es) => es.iter().find_map(|e| mentions(e, x)),
        ExprKind::OpSeq { operands, ops, .. } => operands
            .iter()
            .find_map(|e| mentions(e, x))
            .or_else(|| ops.iter().find_map(op)),
        ExprKind::LeftSection(a, o) | ExprKind::RightSection(o, a) => {
            mentions(a, x).or_else(|| op(o))
        }
        ExprKind::Pi {
            names, dom, cod, ..
        } => mentions(dom, x).or_else(|| {
            if names.iter().any(|(n, _)| n == x) {
                None
            } else {
                mentions(cod, x)
            }
        }),
        ExprKind::Subset(n, _, dom, p) => {
            mentions(dom, x).or_else(|| if n == x { None } else { mentions(p, x) })
        }
        ExprKind::Lam(bs, body) => {
            for b in bs {
                if let Some(sp) = b.ty.as_ref().and_then(|t| mentions(t, x)) {
                    return Some(sp);
                }
                if b.name.as_deref() == Some(x) {
                    return None;
                }
            }
            mentions(body, x)
        }
        ExprKind::Let(bs, body) => match lets_mention(bs, x) {
            ControlFlow::Break(found) => found,
            ControlFlow::Continue(()) => mentions(body, x),
        },
        ExprKind::Case(s, al) | ExprKind::With(s, al) => mentions(s, x).or_else(|| alts(al)),
        ExprKind::Do(stmts) => {
            for st in stmts {
                let (found, bound) = match st {
                    Stmt::Bind(n, _, e) => (mentions(e, x), n == x),
                    Stmt::Try(n, e, _) => (mentions(e, x), n.as_ref().is_some_and(|(n, _)| n == x)),
                    Stmt::Expr(e) => (mentions(e, x), false),
                    Stmt::BindPat(p, e, al) => (mentions(e, x).or_else(|| alts(al)), binds(p, x)),
                    Stmt::Let(bs) => match lets_mention(bs, x) {
                        ControlFlow::Break(found) => (found, true),
                        ControlFlow::Continue(()) => (None, false),
                    },
                };
                if found.is_some() || bound {
                    return found;
                }
            }
            None
        }
    }
}

/// The bindings of a `let`, in order ([`mentions`]): a use of `x`
/// (`Break(Some)`), a binding that hides it (`Break(None)`), or neither.
fn lets_mention(bs: &[LetBind], x: &str) -> ControlFlow<Option<Span>> {
    for b in bs {
        let ty = b.ty.as_ref().and_then(|t| mentions(t, x));
        let rhs = || {
            if b.args.iter().any(|p| binds(p, x)) {
                None
            } else {
                mentions(&b.rhs, x)
            }
        };
        if let Some(sp) = ty.or_else(rhs) {
            return ControlFlow::Break(Some(sp));
        }
        if b.name == x {
            return ControlFlow::Break(None);
        }
    }
    ControlFlow::Continue(())
}

/// A parameter of a function type: its multiplicity, whether it is
/// implicit, its names, its type and where it starts.
type Part = (Option<Mult>, bool, Vec<(String, Span)>, Expr, Span);

/// The parameters of a function type with its preconditions (`requires
/// (p)`, 12-cirkalang.md §9.1): each is the erased implicit parameter
/// `{0 requires$ : {u$ : () | p}}` at [`requires_at`], in the order of
/// the source. `end` is the span of the result.
fn with_preconditions(
    parts: Vec<Part>,
    nbrackets: usize,
    requires: Vec<(Span, Expr)>,
    end: Span,
) -> Vec<Part> {
    if requires.is_empty() {
        return parts;
    }
    let at: Vec<usize> = requires
        .iter()
        .map(|(_, p)| requires_at(&parts, nbrackets, p))
        .collect();
    // The span of a precondition's parameter is that of the type after it,
    // so that the spans of the type nest.
    let starts: Vec<Span> = parts.iter().map(|p| p.4).collect();
    let mut pre: Vec<Option<Part>> = requires
        .into_iter()
        .zip(&at)
        .map(|((sp, p), k)| {
            let clause = sp.to(p.span);
            let unit = Expr {
                kind: ExprKind::Unit,
                span: sp,
            };
            let ty = Expr {
                kind: ExprKind::Subset(UNIT_VAR.into(), sp, Box::new(unit), Box::new(p)),
                span: clause,
            };
            let start = starts.get(*k).copied().unwrap_or(end);
            Some((
                Some(Mult::Zero),
                true,
                vec![(REQUIRES_VAR.to_string(), sp)],
                ty,
                start,
            ))
        })
        .collect();
    let n = parts.len();
    let mut out = Vec::with_capacity(n + pre.len());
    for (i, part) in parts.into_iter().map(Some).chain([None]).enumerate() {
        for (j, k) in at.iter().enumerate() {
            if *k == i
                && let Some(p) = pre[j].take()
            {
                out.push(p);
            }
        }
        out.extend(part);
    }
    out
}

/// Where the precondition `p` goes among the parameters `parts` of a
/// function type, of which the first `nbrackets` are in brackets: after
/// the last parameter that `p` names, and after the brackets (so with
/// no parameter, it is the only one). The parameters before it are what
/// an application must supply to prove it, so that a partial application
/// such as `map (clamp lo hi) xs` proves it. A name is over-approximated
/// ([`names_in`]), which can only put the precondition later.
fn requires_at(parts: &[Part], nbrackets: usize, p: &Expr) -> usize {
    let mut names = HashSet::new();
    names_in(p, &mut names);
    let last = parts
        .iter()
        .rposition(|part| part.2.iter().any(|(x, _)| names.contains(x.as_str())));
    last.map_or(nbrackets, |i| (i + 1).max(nbrackets))
}

/// Every unqualified name that `e` uses, also where a binder of `e` hides
/// it (an over-approximation of the free variables of `e`).
fn names_in<'a>(e: &'a Expr, out: &mut HashSet<&'a str>) {
    let op = |o: &'a OpRef, out: &mut HashSet<&'a str>| {
        if o.name.module.is_empty() {
            out.insert(o.name.name.as_str());
        }
    };
    match &e.kind {
        ExprKind::Var(q) => {
            if q.module.is_empty() {
                out.insert(q.name.as_str());
            }
        }
        ExprKind::Lit(_)
        | ExprKind::Hole(_)
        | ExprKind::Wildcard
        | ExprKind::Type
        | ExprKind::LType
        | ExprKind::Unit => {}
        ExprKind::App(a, b)
        | ExprKind::Ann(a, b)
        | ExprKind::Equal(a, b)
        | ExprKind::Rewrite(a, b)
        | ExprKind::Pi { dom: a, cod: b, .. }
        | ExprKind::Subset(_, _, a, b) => {
            names_in(a, out);
            names_in(b, out);
        }
        ExprKind::If(c, a, b) => {
            names_in(c, out);
            names_in(a, out);
            names_in(b, out);
        }
        ExprKind::Tuple(es) | ExprKind::List(es) => es.iter().for_each(|e| names_in(e, out)),
        ExprKind::OpSeq { operands, ops, .. } => {
            operands.iter().for_each(|e| names_in(e, out));
            ops.iter().for_each(|o| op(o, out));
        }
        ExprKind::LeftSection(a, o) | ExprKind::RightSection(o, a) => {
            names_in(a, out);
            op(o, out);
        }
        ExprKind::Lam(bs, body) => {
            bs.iter()
                .filter_map(|b| b.ty.as_ref())
                .for_each(|t| names_in(t, out));
            names_in(body, out);
        }
        ExprKind::Let(bs, body) => {
            lets_names_in(bs, out);
            names_in(body, out);
        }
        ExprKind::Case(s, al) | ExprKind::With(s, al) => {
            names_in(s, out);
            al.iter().for_each(|a| names_in(&a.rhs, out));
        }
        ExprKind::Do(stmts) => {
            for st in stmts {
                match st {
                    Stmt::Bind(_, _, e) | Stmt::Try(_, e, _) | Stmt::Expr(e) => names_in(e, out),
                    Stmt::BindPat(_, e, al) => {
                        names_in(e, out);
                        al.iter().for_each(|a| names_in(&a.rhs, out));
                    }
                    Stmt::Let(bs) => lets_names_in(bs, out),
                }
            }
        }
    }
}

fn lets_names_in<'a>(bs: &'a [LetBind], out: &mut HashSet<&'a str>) {
    for b in bs {
        if let Some(t) = &b.ty {
            names_in(t, out);
        }
        names_in(&b.rhs, out);
    }
}

/// Does the pattern bind the variable `x`?
fn binds(p: &Pat, x: &str) -> bool {
    match &p.kind {
        PatKind::Var(n) => n == x,
        PatKind::Con(_, ps) | PatKind::Tuple(ps) | PatKind::List(ps) | PatKind::OpSeq(ps, _) => {
            ps.iter().any(|p| binds(p, x))
        }
        PatKind::Wild | PatKind::Lit(..) | PatKind::Unit => false,
    }
}

/// The left side of `=>` is a constraint, `C a` or `M.C a b` (a name in
/// upper case applied to arguments), or a tuple of them (open item 8):
/// not `x` nor `(x, y)`, a lambda without its `\`.
fn constraint_shaped(e: &Expr) -> bool {
    let applied = |e: &Expr| {
        let ExprKind::App(f, _) = &e.kind else {
            return false;
        };
        let mut h = &**f;
        while let ExprKind::App(g, _) = &h.kind {
            h = g;
        }
        matches!(&h.kind, ExprKind::Var(q) if q.name.starts_with(|c: char| c.is_uppercase()))
    };
    match &e.kind {
        ExprKind::Tuple(items) => items.iter().all(applied),
        _ => applied(e),
    }
}

/// The span of the application `e` from its head to its last argument
/// (without parentheses around it).
fn app_span(e: &Expr) -> Span {
    let ExprKind::App(_, last) = &e.kind else {
        return e.span;
    };
    let mut h = e;
    while let ExprKind::App(f, _) = &h.kind {
        h = f;
    }
    h.span.to(last.span)
}

/// The longest quote of the source that a help shows (FEAT-0306): longer
/// or multi-line parts are written with `…`.
const QUOTE_MAX: usize = 60;

impl<'s> Parser<'s> {
    fn new(src: &'s str, mut toks: Vec<Token>) -> Parser<'s> {
        if toks.is_empty() {
            toks.push(Token {
                tok: Tok::Eof,
                span: Span::default(),
                line: 1,
                col: 0,
            });
        }
        Parser {
            src,
            closes: brace_closes(&toks),
            rbracket: bracket_pairs(&toks),
            toks,
            pos: 0,
            errs: Vec::new(),
            depth: 0,
            too_deep: false,
            unclosed_at: None,
            after_fn_body: None,
            fn_params: None,
        }
    }

    // ---- quoting the source (helps, FEAT-0306) ----

    /// The source text of `sp` (empty if it is not in the source).
    fn text(&self, sp: Span) -> &'s str {
        self.src
            .get(sp.start as usize..sp.end as usize)
            .unwrap_or("")
    }

    /// The text of `sp` when a help can quote it: one line of at most
    /// [`QUOTE_MAX`] characters.
    fn quote(&self, sp: Span) -> Option<&'s str> {
        let t = self.text(sp);
        (!t.is_empty() && !t.contains('\n') && t.chars().count() <= QUOTE_MAX).then_some(t)
    }

    /// The text of `outer` with the `edits` (spans inside it, in order,
    /// not overlapping) replaced, when the result can be quoted.
    fn rewrite(&self, outer: Span, edits: &[(Span, &str)]) -> Option<String> {
        let mut out = String::new();
        let mut at = outer.start;
        for (sp, by) in edits {
            if sp.start < at || sp.end > outer.end {
                return None;
            }
            out.push_str(self.src.get(at as usize..sp.start as usize)?);
            out.push_str(by);
            at = sp.end;
        }
        out.push_str(self.src.get(at as usize..outer.end as usize)?);
        (!out.contains('\n') && out.chars().count() <= QUOTE_MAX).then_some(out)
    }

    /// The token `k` ahead starts an atom.
    fn starts_atom_at(&self, k: usize) -> bool {
        matches!(
            self.peek_at(k),
            Tok::LIdent(..)
                | Tok::UIdent(..)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::Char(_)
                | Tok::Str(_)
                | Tok::Hole(_)
                | Tok::Underscore
                | Tok::LParen
                | Tok::LBracket
                | Tok::Kw(Kw::Refined)
        )
    }

    /// At `//`, a line comment of C.
    fn at_c_comment(&self) -> bool {
        matches!(self.peek(), Tok::Op(q, n) if q.is_empty() && n == "//")
    }

    /// `// …` where a declaration or an item starts (FEAT-0306): the
    /// error of `what` with the line comment of the v2 syntax, and the rest
    /// of the line skipped.
    fn c_comment(&mut self, what: &str) {
        let start = self.span();
        let line = self.toks[self.pos.min(self.toks.len() - 1)].line;
        let d = self.expected(what);
        let mut end = start;
        while !self.at(&Tok::Eof) && self.toks[self.pos].line == line {
            end = self.bump().span;
        }
        let shown = match self.quote(start.to(end)) {
            Some(t) => format!(": `--{}`", &t[2..]),
            None => String::new(),
        };
        self.errs.push(
            d.with_help(format!(
                "a comment starts with `--` and runs to the end of the line{shown}"
            ))
            .with_suggestion(start, "--"),
        );
    }

    /// The position of the `)` that closes the `(` at `open`.
    fn closing_paren(&self, open: usize) -> Option<usize> {
        let mut depth = 0u32;
        for (k, t) in self.toks.iter().enumerate().skip(open) {
            match t.tok {
                Tok::LParen => depth += 1,
                Tok::RParen => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                Tok::LBrace | Tok::RBrace | Tok::Semi | Tok::Eof => return None,
                _ => {}
            }
        }
        None
    }

    /// `(e)` or `e == rhs` after `e` where `)` is expected: `=` compares
    /// nothing, values are compared with `==` (FEAT-0306). Reported, and
    /// read as `==`.
    fn equals_for_eq(&mut self, e: Expr) -> R<Expr> {
        if !self.at(&Tok::Equals) {
            return Ok(e);
        }
        let eq = self.span();
        let d = self.expected("`)`");
        self.bump();
        let rhs = self.opseq()?;
        let help = match self.rewrite(e.span.to(rhs.span), &[(eq, "==")]) {
            Some(t) => format!("compare values with `==`: `{t}`"),
            None => "compare values with `==`".to_string(),
        };
        self.errs.push(d.with_help(help).with_suggestion(eq, "=="));
        let op = var("==".into(), eq);
        let span = e.span.to(rhs.span);
        let lhs = Expr {
            kind: ExprKind::App(Box::new(op), Box::new(e)),
            span,
        };
        Ok(Expr {
            kind: ExprKind::App(Box::new(lhs), Box::new(rhs)),
            span,
        })
    }

    // ---- token helpers ----

    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_at(&self, k: usize) -> &Tok {
        &self.toks[self.pos.saturating_add(k).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }

    fn prev_end(&self) -> Span {
        if self.pos == 0 {
            return self.span();
        }
        self.toks[(self.pos - 1).min(self.toks.len() - 1)].span
    }

    /// The empty span just after the previous token: where a missing `;`
    /// goes.
    fn after_prev(&self) -> Span {
        if self.pos == 0 {
            return self.span();
        }
        let sp = self.prev_end();
        Span::new(sp.file, sp.end, sp.end)
    }

    /// Whether the block around the current token is closed after it:
    /// the braces from the current token on do not balance, a `}` closes
    /// a block that is open before it.
    fn closed_after(&self) -> bool {
        self.closes[self.pos.min(self.closes.len() - 1)]
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }

    fn at_kw(&self, k: Kw) -> bool {
        *self.peek() == Tok::Kw(k)
    }

    /// A word that is a keyword only in some places (`as`, `link`).
    fn at_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::LIdent(p, n) if p.is_empty() && n == w)
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expected(&self, what: &str) -> Diagnostic {
        let d = Diagnostic::error(format!("expected {what}, found {}", self.peek().describe()))
            .with_code("E1002")
            .with_label(self.span(), format!("expected {what}"));
        match self.angle_args() {
            Some((ty, sp, by)) => {
                let shown = self
                    .rewrite(ty.to(sp), &[(sp, &by)])
                    .unwrap_or_else(|| "List Int".to_string());
                d.with_help(format!(
                    "type arguments follow the type, without `<…>`: `{shown}`"
                ))
                .with_suggestion(sp, by)
            }
            None => d,
        }
    }

    /// At the `>` of `T<a, M b>` (FEAT-0306), whose arguments are names:
    /// the span of `T`, the span to replace and its replacement, which
    /// writes the type as the v2 syntax does: the arguments after the
    /// type, one of several names in parentheses (` a (M b)`), and all of
    /// it in parentheses when it is itself an argument (`Either a T<b>`:
    /// `(T b)`).
    fn angle_args(&self) -> Option<(Span, Span, String)> {
        let close = self.toks.get(self.pos)?;
        if !matches!(&close.tok, Tok::Op(q, n) if q.is_empty() && n == ">") {
            return None;
        }
        // The arguments, last first, each the names in it, last first.
        let mut args: Vec<Vec<&str>> = vec![Vec::new()];
        let mut k = self.pos;
        loop {
            k = k.checked_sub(1)?;
            match &self.toks[k].tok {
                Tok::LIdent(q, n) | Tok::UIdent(q, n) if q.is_empty() => args.last_mut()?.push(n),
                Tok::Comma => args.push(Vec::new()),
                Tok::Op(q, n) if q.is_empty() && n == "<" => break,
                _ => return None,
            }
        }
        let open = self.toks[k].span;
        let ty = self.toks.get(k.checked_sub(1)?)?;
        if args.iter().any(Vec::is_empty)
            || !matches!(ty.tok, Tok::UIdent(..))
            || ty.span.end != open.start
        {
            return None;
        }
        let text: String = args
            .iter()
            .rev()
            .map(|a| match a[..] {
                [n] => format!(" {n}"),
                _ => {
                    let names: Vec<&str> = a.iter().rev().copied().collect();
                    format!(" ({})", names.join(" "))
                }
            })
            .collect();
        let argument = k >= 2
            && matches!(
                self.toks[k - 2].tok,
                Tok::LIdent(..)
                    | Tok::UIdent(..)
                    | Tok::Int(_)
                    | Tok::Float(_)
                    | Tok::Char(_)
                    | Tok::Str(_)
                    | Tok::Hole(_)
                    | Tok::Underscore
                    | Tok::RParen
                    | Tok::RBracket
            );
        let all = open.to(close.span);
        if argument {
            let by = format!("({}{text})", self.text(ty.span));
            Some((ty.span, ty.span.to(all), by))
        } else {
            Some((ty.span, all, text))
        }
    }

    fn error_here(&mut self, what: &str) {
        let d = self.expected(what);
        self.errs.push(d);
    }

    fn expect(&mut self, t: &Tok, what: &str) -> R<Span> {
        if self.at(t) {
            Ok(self.bump().span)
        } else {
            self.error_here(what);
            Err(())
        }
    }

    fn from(&self, start: Span) -> Span {
        start.to(self.prev_end())
    }

    fn error(&mut self, code: &str, span: Span, msg: impl Into<String>, label: impl Into<String>) {
        self.errs.push(
            Diagnostic::error(msg)
                .with_code(code)
                .with_label(span, label),
        );
    }

    /// The state to come back to when an attempt fails.
    fn save(&self) -> (usize, usize, bool) {
        (self.pos, self.errs.len(), self.too_deep)
    }

    fn restore(&mut self, s: (usize, usize, bool)) {
        self.pos = s.0;
        self.errs.truncate(s.1);
        self.too_deep = s.2;
    }

    /// Counts a level of nesting; too many is an error (E1010).
    fn enter(&mut self) -> R<()> {
        if self.depth >= MAX_DEPTH {
            if !self.too_deep {
                self.too_deep = true;
                let sp = self.span();
                self.errs.push(
                    Diagnostic::error("the program is nested too deeply")
                        .with_code("E1010")
                        .with_label(sp, format!("more than {MAX_DEPTH} levels of nesting"))
                        .with_help("name the inner parts with `let` or with functions"),
                );
            }
            return Err(());
        }
        self.depth += 1;
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    // ---- blocks and recovery ----

    /// Whether the current token starts a declaration, where recovery
    /// stops.
    fn at_decl_start(&self) -> bool {
        match self.peek() {
            Tok::Kw(
                Kw::Fn
                | Kw::Data
                | Kw::Trait
                | Kw::Impl
                | Kw::Effect
                | Kw::Extern
                | Kw::Module
                | Kw::Import
                | Kw::Private
                | Kw::Total
                | Kw::Partial
                | Kw::Covering
                | Kw::Trusted
                | Kw::Infix
                | Kw::Infixl
                | Kw::Infixr
                | Kw::Prim
                | Kw::Mutual,
            ) => true,
            Tok::LIdent(p, w) if p.is_empty() => {
                (w == "test" && matches!(self.peek_at(1), Tok::Str(_)))
                    || (w == "tests" && matches!(self.peek_at(1), Tok::LBrace))
            }
            _ => false,
        }
    }

    /// A keyword that only starts a declaration (`fn`, `data`, …, not the
    /// contextual `test` and `tests`). No block of expressions contains
    /// one: there, either a `}` is missing before it or it is misplaced.
    fn at_decl_keyword(&self) -> bool {
        matches!(self.peek(), Tok::Kw(_)) && self.at_decl_start()
    }

    /// Whether the current token starts something that a block of
    /// `contents` cannot contain: a declaration of the enclosing scope.
    fn ends_block(&self, contents: Contents) -> bool {
        match contents {
            Contents::Cons => self.at_decl_start() && !self.at_kw(Kw::Private),
            // A `fn` with a body where the block is not closed: the `}`
            // is missing before it (FEAT-0306).
            Contents::Extern => {
                self.at_decl_start()
                    && (!self.at_kw(Kw::Fn) || (!self.closed_after() && self.fn_with_body()))
            }
            Contents::Fields => {
                self.at_decl_start()
                    || self.at_kw(Kw::Enum)
                    || self.at_kw(Kw::Struct)
                    || self.at_kw(Kw::Union)
                    || (self.at_word("packed") && *self.peek_at(1) == Tok::Kw(Kw::Struct))
                    || ((self.at_word("type") || self.at_word("const"))
                        && matches!(self.peek_at(1), Tok::UIdent(..)))
            }
            Contents::Methods => {
                self.at_decl_start()
                    && !matches!(
                        self.peek(),
                        Tok::Kw(
                            Kw::Fn
                                | Kw::Private
                                | Kw::Total
                                | Kw::Partial
                                | Kw::Covering
                                | Kw::Trusted
                        )
                    )
            }
            Contents::Decls => self.at_kw(Kw::Module) || self.at_kw(Kw::Import),
        }
    }

    /// At `fn`: the function has a body (`{` or `do` comes before `;`).
    fn fn_with_body(&self) -> bool {
        let mut depth = 0u32;
        for t in &self.toks[self.pos..] {
            match t.tok {
                Tok::LParen | Tok::LBracket => depth += 1,
                Tok::RParen | Tok::RBracket => depth = depth.saturating_sub(1),
                Tok::LBrace | Tok::Kw(Kw::Do) if depth == 0 => return true,
                Tok::Semi | Tok::RBrace | Tok::Eof if depth == 0 => return false,
                _ => {}
            }
        }
        false
    }

    /// `expected `}``, pointing also to the `{` of the block that is not
    /// closed. Reported once at a position: by the innermost block.
    fn unclosed(&mut self, open: Span) {
        self.unclosed_with(open, None);
    }

    fn unclosed_with(&mut self, open: Span, help: Option<String>) {
        if self.unclosed_at == Some(self.pos) {
            return;
        }
        self.unclosed_at = Some(self.pos);
        let mut d = self
            .expected("`}`")
            .with_secondary(open, "this block is not closed");
        if let Some(h) = help {
            d = d.with_help(h);
        }
        self.errs.push(d);
    }

    /// A declaration in a block that is closed after it (so a `}` is not
    /// missing before it): reported and skipped. `help`: how to write it
    /// instead.
    fn misplaced_decl(&mut self, open: Span, help: Option<&str>) {
        let sp = self.span();
        let mut d = Diagnostic::error("a declaration cannot appear inside a block")
            .with_code("E1003")
            .with_label(sp, "a declaration")
            .with_secondary(open, "in this block");
        if let Some(h) = help {
            d = d.with_help(h);
        }
        self.errs.push(d);
        self.skip_decl();
    }

    /// Skips a declaration from its first word: to its `;`, past the block
    /// that ends it, or to the `}` of the enclosing block.
    fn skip_decl(&mut self) {
        self.bump();
        let mut parens = 0u32;
        loop {
            match self.peek() {
                Tok::Eof | Tok::RBrace => return,
                Tok::LBrace => {
                    self.skip_block();
                    if parens == 0 {
                        return;
                    }
                    continue;
                }
                Tok::LParen | Tok::LBracket => parens += 1,
                Tok::RParen | Tok::RBracket => parens = parens.saturating_sub(1),
                Tok::Semi if parens == 0 => {
                    self.bump();
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// Skips the rest of a declaration after an error: past its `;` or the
    /// block that ends it, to the `}` of the enclosing block, or to the
    /// start of the next declaration. In a block (`in_block`), the
    /// declaration keyword where the error is does not stop it when the
    /// block goes on after it (`C : fn;`).
    fn recover(&mut self, in_block: bool) {
        let first = self.pos;
        let mut depth = 0u32;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        return;
                    }
                    continue;
                }
                Tok::Semi if depth == 0 => {
                    self.bump();
                    return;
                }
                _ if depth == 0
                    && self.at_decl_start()
                    && !(in_block
                        && self.pos == first
                        && self.at_decl_keyword()
                        && self.closed_after()) =>
                {
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// Skips the rest of an item of a block after an error: past the next
    /// `;`, or to the `}` that closes the block or a declaration keyword.
    /// The keyword where the error is (`let g = fn(x : A) …`) is skipped
    /// with the item when the block goes on after it.
    fn recover_item(&mut self) {
        let first = self.pos;
        let mut depth = 0u32;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                }
                Tok::Semi if depth == 0 => {
                    self.bump();
                    return;
                }
                _ if depth == 0
                    && self.at_decl_keyword()
                    && !(self.pos == first && self.closed_after()) =>
                {
                    return;
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// Skips a block `{ … }` from its `{`.
    fn skip_block(&mut self) {
        let mut depth = 0u32;
        loop {
            match self.peek() {
                Tok::Eof => return,
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        self.bump();
                        return;
                    }
                }
                _ => {}
            }
            self.bump();
        }
    }

    /// The `{` of a block, with a hint for the legacy forms in its place.
    fn open_block(&mut self) -> R<()> {
        if self.eat(&Tok::LBrace) {
            return Ok(());
        }
        let mut d = self.expected("`{`");
        d = match self.peek() {
            Tok::Kw(Kw::Where) => {
                d.with_help("the v2 syntax writes a block `{ … }` instead of `where`")
            }
            Tok::Kw(Kw::Then) => d.with_help("the v2 syntax writes `if (c) { … } else { … }`"),
            Tok::Kw(Kw::Of) => d.with_help("the v2 syntax writes `match e { P => e; … }`"),
            Tok::Kw(Kw::In) => d.with_help("the v2 syntax writes a block `{ … }` instead of `in`"),
            Tok::Equals => d.with_help("a body is a block: `{ … }`"),
            _ => d,
        };
        self.errs.push(d);
        Err(())
    }

    /// `expected `;` or `}``, with a hint for what was likely meant.
    fn sep_error(&mut self) {
        let d = self.expected("`;` or `}`");
        let d = match self.peek() {
            Tok::Comma => d.with_help("the items of a block are separated by `;`"),
            Tok::LArrow => d.with_help("bind the results of actions in a `do { … }` block"),
            Tok::Equals => {
                d.with_help("propositional equality is `===`; `=` only defines and binds")
            }
            Tok::Kw(Kw::In) => {
                d.with_help("the v2 syntax writes `{ let x = e; body }` instead of `let … in`")
            }
            // On a new line: the item before it lacks its `;`.
            _ if self.on_new_line() => Diagnostic::error(format!(
                "expected `;` or `}}`, found {}",
                self.peek().describe()
            ))
            .with_code("E1002")
            .with_label(self.after_prev(), "add `;` here"),
            _ => d,
        };
        self.errs.push(d);
    }

    /// `e where y = d` in a block, `e` the item from the token `item`
    /// (FEAT-0306): the v2 syntax binds with `let` before the value.
    fn local_where(&mut self, item: usize) {
        let w = self.span();
        let value = self.toks[item].span.to(self.prev_end());
        // The binding: to the `;` or the `}` of the block.
        let mut k = self.pos + 1;
        let mut depth = 0u32;
        while k < self.toks.len() {
            match self.toks[k].tok {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket => depth = depth.saturating_sub(1),
                Tok::RBrace if depth == 0 => break,
                Tok::RBrace => depth -= 1,
                Tok::Semi | Tok::Eof if depth == 0 => break,
                _ => {}
            }
            k += 1;
        }
        let binding =
            (k > self.pos + 1).then(|| self.toks[self.pos + 1].span.to(self.toks[k - 1].span));
        let shown = match (binding.and_then(|b| self.quote(b)), self.quote(value)) {
            (Some(b), Some(v)) if b.chars().count() + v.chars().count() <= QUOTE_MAX => {
                format!("{{ let {b}; {v} }}")
            }
            _ => "{ let y = e; … }".to_string(),
        };
        self.errs.push(
            Diagnostic::error(format!(
                "expected `;` or `}}`, found {}",
                self.peek().describe()
            ))
            .with_code("E1002")
            .with_label(w, "the v2 syntax has no `where`")
            .with_help(format!(
                "bind it with `let` before the expression that uses it: `{shown}`"
            )),
        );
    }

    /// The current token is on a later line than the previous one.
    fn on_new_line(&self) -> bool {
        let at = self.pos.min(self.toks.len() - 1);
        at > 0 && self.toks[at].line > self.toks[at - 1].line
    }

    /// `{ item; item; … }`: items separated by `;` (allowed after the last
    /// one too). After an error the following items are still parsed, to
    /// report their errors, and the result is an error.
    fn seq<T>(&mut self, mut item: impl FnMut(&mut Self) -> R<T>) -> R<Vec<T>> {
        let open = self.span();
        self.open_block()?;
        let mut out = Vec::new();
        let mut ok = true;
        loop {
            while self.eat(&Tok::Semi) {}
            if self.eat(&Tok::RBrace) {
                return if ok { Ok(out) } else { Err(()) };
            }
            // The end of the file, or a declaration (never an item) after
            // which the braces do not balance: the `}` is missing.
            if self.at(&Tok::Eof) || (self.at_decl_keyword() && !self.closed_after()) {
                self.unclosed(open);
                return Err(());
            }
            // A declaration in a block that goes on after it.
            if self.at_decl_keyword() {
                self.misplaced_decl(open, Some(LOCAL_FN_HELP));
                ok = false;
                continue;
            }
            // `// …` of C (FEAT-0306).
            if self.at_c_comment() {
                self.c_comment("an expression");
                ok = false;
                continue;
            }
            let start = self.pos;
            match item(self) {
                Ok(x) => {
                    out.push(x);
                    let end = self.at(&Tok::Semi)
                        || self.at(&Tok::RBrace)
                        || self.at(&Tok::Eof)
                        || self.at_decl_keyword();
                    if !end {
                        if self.at_kw(Kw::Where) {
                            self.local_where(start);
                        } else {
                            self.sep_error();
                        }
                        ok = false;
                        self.recover_item();
                    }
                }
                Err(()) => {
                    ok = false;
                    self.recover_item();
                    if self.pos == start
                        && !self.at(&Tok::RBrace)
                        && !self.at(&Tok::Eof)
                        && !self.at_decl_keyword()
                    {
                        self.bump();
                    }
                }
            }
        }
    }

    /// `{ decl … }`: declarations, each ending with `;` or with a block; the
    /// `;` after the last one may be left out. What the block cannot
    /// contain (`contents`) ends it where the braces after it do not
    /// balance: there, the `}` is missing.
    fn decl_block<T>(
        &mut self,
        contents: Contents,
        mut item: impl FnMut(&mut Self) -> R<T>,
    ) -> R<Vec<T>> {
        let open = self.span();
        self.open_block()?;
        let mut out = Vec::new();
        loop {
            while self.eat(&Tok::Semi) {}
            if self.eat(&Tok::RBrace) {
                return Ok(out);
            }
            if self.at(&Tok::Eof) || (self.ends_block(contents) && !self.closed_after()) {
                let help = (contents == Contents::Extern && self.at_kw(Kw::Fn)).then(|| {
                    let f = match self.peek_at(1) {
                        Tok::LIdent(_, n) => format!("fn {n}"),
                        _ => "fn".to_string(),
                    };
                    format!(
                        "an `extern` block holds declarations without bodies: close it with `}}` before `{f}`"
                    )
                });
                self.unclosed_with(open, help);
                return Ok(out);
            }
            // A declaration in a block of constructors or of extern
            // declarations that goes on after it. (A `trait` or `tests`
            // block reads it, to report what it may not contain.)
            if matches!(
                contents,
                Contents::Cons | Contents::Extern | Contents::Fields
            ) && self.ends_block(contents)
            {
                self.misplaced_decl(open, None);
                continue;
            }
            let start = self.pos;
            match item(self) {
                Ok(x) => out.push(x),
                Err(()) => {
                    self.recover(true);
                    if self.pos == start && !self.at(&Tok::RBrace) && !self.at(&Tok::Eof) {
                        self.bump();
                    }
                }
            }
        }
    }

    /// The `;` that ends a declaration without a block. In a block of
    /// declarations (`in_block`), the `}` of the block also ends its last
    /// item. When the `;` is missing before something that can follow, the
    /// declaration is kept. The error points to where the `;` goes, after
    /// the previous token.
    fn end_item(&mut self, in_block: bool) -> R<()> {
        if self.eat(&Tok::Semi) || (in_block && self.at(&Tok::RBrace)) {
            return Ok(());
        }
        let d = if self.at(&Tok::Equals) {
            self.expected("`;`")
                .with_help("propositional equality is `===`; `=` only defines and binds")
        } else {
            Diagnostic::error(format!("expected `;`, found {}", self.peek().describe()))
                .with_code("E1002")
                .with_label(self.after_prev(), "add `;` here")
        };
        self.errs.push(d);
        if self.at(&Tok::RBrace) || self.at(&Tok::Eof) || self.at_decl_start() {
            Ok(())
        } else {
            Err(())
        }
    }

    // ---- module ----

    fn module(&mut self) -> Module {
        let mut m = Module {
            name: None,
            imports: Vec::new(),
            decls: Vec::new(),
        };
        loop {
            while self.eat(&Tok::Semi) {}
            if self.at(&Tok::Eof) {
                break;
            }
            if self.at(&Tok::RBrace) {
                self.error_here("a declaration");
                self.bump();
                continue;
            }
            let start = self.pos;
            if self.top_item(&mut m).is_err() {
                self.recover(false);
                if self.pos == start && !self.at(&Tok::Eof) {
                    self.bump();
                }
            }
        }
        m
    }

    fn top_item(&mut self, m: &mut Module) -> R<()> {
        let start = self.span();
        match self.peek() {
            Tok::Kw(Kw::Module) => {
                self.bump();
                let path = self.modname()?;
                let span = self.from(start);
                if m.name.is_some() || !m.decls.is_empty() || !m.imports.is_empty() {
                    self.error(
                        "E1003",
                        span,
                        "`module` must be the first declaration",
                        "move this to the top of the file",
                    );
                }
                m.name = Some((path, span));
                self.end_item(false)
            }
            Tok::Kw(Kw::Import) => {
                self.bump();
                let path = self.modname()?;
                // `as` is a keyword only here.
                let alias = if self.at_word("as") {
                    self.bump();
                    let s = self.span();
                    let a = self.modname()?;
                    Some((a, self.from(s)))
                } else {
                    None
                };
                let names = if self.at(&Tok::LParen) {
                    Some(self.import_names()?)
                } else {
                    None
                };
                let span = self.from(start);
                if !m.decls.is_empty() {
                    self.error(
                        "E1003",
                        span,
                        "`import` must come before the declarations",
                        "move this import up",
                    );
                }
                m.imports.push(Import {
                    path,
                    alias,
                    names,
                    span,
                });
                self.end_item(false)
            }
            _ => {
                let ds = self.decl(Ctx::Top)?;
                m.decls.extend(ds);
                Ok(())
            }
        }
    }

    /// `(x, T, (+))`: the names of an import list.
    fn import_names(&mut self) -> R<Vec<(String, Span)>> {
        self.expect(&Tok::LParen, "`(`")?;
        let mut names = Vec::new();
        if self.eat(&Tok::RParen) {
            return Ok(names);
        }
        loop {
            let s = self.span();
            match self.peek().clone() {
                Tok::LIdent(q, n) | Tok::UIdent(q, n) if q.is_empty() => {
                    self.bump();
                    names.push((n, self.from(s)));
                }
                // The functions behind `borrow x as a { … }` (ADR-168).
                Tok::Kw(k @ (Kw::Borrow | Kw::BorrowIO)) => {
                    self.bump();
                    names.push((k.name().to_string(), s));
                }
                Tok::LParen => {
                    self.bump();
                    match self.peek().clone() {
                        Tok::Op(q, o) if q.is_empty() => {
                            self.bump();
                            self.expect(&Tok::RParen, "`)`")?;
                            names.push((o, self.from(s)));
                        }
                        _ => {
                            self.error_here("an operator");
                            return Err(());
                        }
                    }
                }
                _ => {
                    self.error_here("a name to import");
                    return Err(());
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`)` or `,`")?;
        Ok(names)
    }

    fn modname(&mut self) -> R<Vec<String>> {
        match self.peek().clone() {
            Tok::UIdent(mut path, last) => {
                self.bump();
                path.push(last);
                Ok(path)
            }
            _ => {
                self.error_here("a module name");
                Err(())
            }
        }
    }

    // ---- declarations ----

    fn decl(&mut self, ctx: Ctx) -> R<Vec<Decl>> {
        self.enter()?;
        let r = self.decl_inner(ctx);
        self.leave();
        r
    }

    fn decl_inner(&mut self, ctx: Ctx) -> R<Vec<Decl>> {
        let start = self.span();
        if self.at_word("export") && matches!(self.peek_at(1), Tok::Str(_)) {
            return self.export_decl(ctx, start);
        }
        let mods = self.modifiers();
        if let (Some((m, sp)), Tok::Kw(k @ (Kw::Import | Kw::Module))) = (mods.first, self.peek()) {
            let help = if *k == Kw::Import {
                "write `import M;`: the names it imports are never visible outside the module"
            } else {
                "write `module M;`"
            };
            self.errs.push(
                Diagnostic::error(format!("`{}` takes no modifiers", k.name()))
                    .with_code("E1005")
                    .with_label(sp, format!("remove `{}`", m.name()))
                    .with_help(help),
            );
            return Err(());
        }
        if let Some((k, sp)) = mods.fn_only
            && !self.at_kw(Kw::Fn)
        {
            self.error(
                "E1005",
                sp,
                format!("`{}` must be followed by a function", k.name()),
                "write `fn …` after it",
            );
            return Err(());
        }
        let private = mods.private;
        let kind = match self.peek().clone() {
            Tok::Kw(Kw::Fn) => return self.fn_decl(ctx, start, mods),
            Tok::Kw(Kw::Data) => DeclKind::Data(self.data()?),
            Tok::Kw(k @ (Kw::Infix | Kw::Infixl | Kw::Infixr)) => {
                let d = self.fixity(k)?;
                self.end_item(ctx != Ctx::Top)?;
                d
            }
            Tok::Kw(Kw::Prim) => {
                self.bump();
                // Primitive types have upper-case names (`prim Int : Type;`).
                let (name, name_span) = match self.peek().clone() {
                    Tok::UIdent(p, n) if p.is_empty() => (n, self.bump().span),
                    _ => self.def_name()?,
                };
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                self.end_item(ctx != Ctx::Top)?;
                DeclKind::Prim {
                    name,
                    name_span,
                    ty,
                }
            }
            Tok::Kw(Kw::Trait) => DeclKind::Trait(self.trait_decl()?),
            Tok::Kw(Kw::Impl) => {
                if private {
                    let sp = self.span();
                    self.error(
                        "E1006",
                        sp,
                        "`impl` cannot be private",
                        "instances are visible wherever their trait is",
                    );
                }
                DeclKind::Impl(self.impl_decl()?)
            }
            Tok::Kw(Kw::Effect) => DeclKind::Effect(self.effect_decl()?),
            Tok::Kw(Kw::Extern) => DeclKind::Extern(self.extern_block()?),
            // The C types of extern blocks, written as data types of other
            // languages.
            Tok::Kw(k @ (Kw::Struct | Kw::Enum | Kw::Union)) => {
                let n = match self.peek_at(1) {
                    Tok::UIdent(p, n) if p.is_empty() => n.clone(),
                    _ => "T".to_string(),
                };
                let example = match k {
                    Kw::Struct => format!("data {n} {{ Mk{n} A B; }}"),
                    Kw::Enum => format!("data {n} {{ A; B; }}"),
                    _ => format!("data {n} {{ A Int; B Bool; }}"),
                };
                let sp = self.span();
                self.errs.push(
                    Diagnostic::error(format!(
                        "`{}` declares a C type, only in an `extern` block",
                        k.name()
                    ))
                    .with_code("E1002")
                    .with_label(sp, "not a declaration of the program")
                    .with_help(format!("declare a data type with `data`: `{example}`")),
                );
                return Err(());
            }
            Tok::Kw(Kw::Mutual) => {
                let sp = self.bump().span;
                self.error(
                    "E1004",
                    sp,
                    "`mutual` is not supported",
                    "reserved for a later version",
                );
                if self.at(&Tok::LBrace) {
                    self.skip_block();
                }
                return Ok(Vec::new());
            }
            Tok::LIdent(p, w)
                if p.is_empty() && w == "test" && matches!(self.peek_at(1), Tok::Str(_)) =>
            {
                self.test_decl()?
            }
            Tok::LIdent(p, w)
                if p.is_empty() && w == "tests" && matches!(self.peek_at(1), Tok::LBrace) =>
            {
                self.bump();
                let ds = self.decl_items(Ctx::Tests)?;
                check_tests_block(&mut self.errs, &ds);
                DeclKind::Tests(ds)
            }
            // `// …` of C (FEAT-0306): reported, and its line skipped.
            _ if self.at_c_comment() => {
                self.c_comment("a declaration");
                return Ok(Vec::new());
            }
            _ => {
                self.decl_error();
                return Err(());
            }
        };
        Ok(vec![Decl {
            private,
            origin: Origin::Source,
            kind,
            span: self.from(start),
        }])
    }

    fn decl_error(&mut self) {
        let mut d = self.expected("a declaration");
        d = match self.peek() {
            Tok::LIdent(..) | Tok::LParen => {
                d.with_help("the v2 syntax declares a function with `fn name(x : A) -> R { … }`")
            }
            Tok::Kw(Kw::Module | Kw::Import) => {
                d.with_help("`module` and `import` come first, at the top level")
            }
            // `fn f(…) { … } where …` (FEAT-0306).
            Tok::Kw(Kw::Where)
                if self
                    .after_fn_body
                    .as_ref()
                    .is_some_and(|(at, _)| *at == self.pos) =>
            {
                let f = self.after_fn_body.as_ref().map_or("f", |(_, f)| f.as_str());
                d.with_help(format!(
                    "the v2 syntax has no `where`: bind local values with `let` at the start of the body, `fn {f}(…) -> R {{ let y = e; … }}`"
                ))
            }
            Tok::Kw(Kw::Where) => {
                d.with_help("the v2 syntax writes a block `{ … }` instead of `where`")
            }
            _ => d,
        };
        self.errs.push(d);
    }

    /// The declarations of a block `{ … }`.
    fn decl_items(&mut self, ctx: Ctx) -> R<Vec<Decl>> {
        let contents = match ctx {
            Ctx::Tests | Ctx::Top => Contents::Decls,
            Ctx::Trait | Ctx::Impl | Ctx::Effect => Contents::Methods,
        };
        Ok(self
            .decl_block(contents, |p| p.decl(ctx))?
            .into_iter()
            .flatten()
            .collect())
    }

    /// `private`, `total` / `partial` / `covering` and `trusted`, in any
    /// order (spec-v0.0.4.md §1, spec-v0.0.5.md §4.2).
    fn modifiers(&mut self) -> Mods {
        let mut m = Mods::default();
        loop {
            let sp = self.span();
            let k = match self.peek() {
                Tok::Kw(
                    k @ (Kw::Private | Kw::Total | Kw::Partial | Kw::Covering | Kw::Trusted),
                ) => *k,
                _ => return m,
            };
            self.bump();
            m.first.get_or_insert((k, sp));
            let twice = match k {
                Kw::Private => std::mem::replace(&mut m.private, true),
                Kw::Trusted => m.trusted.replace(sp).is_some(),
                _ => {
                    let t = match k {
                        Kw::Total => Totality::Total,
                        Kw::Partial => Totality::Partial,
                        _ => Totality::Covering,
                    };
                    m.totality.replace((t, sp)).is_some()
                }
            };
            if twice {
                self.error(
                    "E1005",
                    sp,
                    format!("`{}` repeats a modifier", k.name()),
                    "a function has one totality and is private or trusted at most once",
                );
            }
            if k != Kw::Private {
                m.fn_only = Some((k, sp));
            }
        }
    }

    fn fixity(&mut self, k: Kw) -> R<DeclKind> {
        self.bump();
        let assoc = match k {
            Kw::Infixl => Assoc::Left,
            Kw::Infixr => Assoc::Right,
            _ => Assoc::None,
        };
        let prec = match self.peek().clone() {
            Tok::Int(n) if n <= 9 => {
                self.bump();
                n as u8
            }
            _ => {
                self.error_here("a precedence between 0 and 9");
                return Err(());
            }
        };
        let mut ops = Vec::new();
        loop {
            let sp = self.span();
            match self.peek().clone() {
                Tok::Op(path, name) if path.is_empty() => {
                    self.bump();
                    ops.push((name, sp));
                }
                Tok::Backtick => {
                    self.bump();
                    let name = match self.peek().clone() {
                        Tok::LIdent(p, n) | Tok::UIdent(p, n) if p.is_empty() => {
                            self.bump();
                            n
                        }
                        _ => {
                            self.error_here("a name");
                            return Err(());
                        }
                    };
                    self.expect(&Tok::Backtick, "`` ` ``")?;
                    ops.push((name, self.from(sp)));
                }
                _ => {
                    self.error_here("an operator");
                    return Err(());
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        Ok(DeclKind::Fixity { assoc, prec, ops })
    }

    /// A defined name: `x` or `(op)`.
    fn def_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match (self.peek().clone(), self.peek_at(1).clone()) {
            (Tok::LIdent(p, n), _) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            (Tok::LParen, Tok::Op(p, n)) if p.is_empty() => {
                self.bump();
                self.bump();
                self.expect(&Tok::RParen, "`)`")?;
                Ok((n, self.from(sp)))
            }
            (Tok::Kw(k), Tok::LParen | Tok::LBracket)
                if !matches!(k, Kw::Borrow | Kw::BorrowIO) =>
            {
                Ok((self.keyword_as_name(k, "a function name"), sp))
            }
            _ => {
                // `fn (x : A) -> B { … }` has no name.
                let mut d = self.expected("a function name");
                if self.at(&Tok::LParen) {
                    d = d.with_help(
                        "declare a function as `fn name(x : A) -> R { … }`; a function without a name is a lambda: `\\(x : A) => e`",
                    );
                }
                self.errs.push(d);
                Err(())
            }
        }
    }

    /// A keyword of the v2 syntax where a name is declared (`fn total(…)`,
    /// `let match = …`, FEAT-0306): reported, and read as the name.
    fn keyword_as_name(&mut self, k: Kw, what: &str) -> String {
        let w = k.name();
        let d = self.expected(what).with_help(format!(
            "`{w}` is a keyword of the v2 syntax: choose another name (for example `{w}Of`)"
        ));
        self.errs.push(d);
        self.bump();
        w.to_string()
    }

    fn type_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            _ => {
                self.error_here("a type name");
                Err(())
            }
        }
    }

    fn binder_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            Tok::Underscore => {
                self.bump();
                Ok(("_".into(), sp))
            }
            _ => {
                self.error_here("a variable name");
                Err(())
            }
        }
    }

    /// `erased`, `lin` or `many`.
    fn mult_word(&mut self) -> Option<Mult> {
        let m = match self.peek() {
            Tok::Kw(Kw::Erased) => Mult::Zero,
            Tok::Kw(Kw::Lin) => Mult::One,
            Tok::Kw(Kw::Many) => Mult::Many,
            _ => return None,
        };
        self.bump();
        Some(m)
    }

    /// `0 x :` / `1 x :`: a multiplicity of the legacy syntax.
    fn legacy_mult(&mut self) -> R<()> {
        if matches!(self.peek(), Tok::Int(0 | 1))
            && matches!(self.peek_at(1), Tok::LIdent(..) | Tok::Underscore)
            && matches!(self.peek_at(2), Tok::Colon | Tok::Comma)
        {
            let sp = self.span();
            self.error(
                "E1002",
                sp,
                "multiplicities are words in the v2 syntax",
                "write `erased`, `lin` or `many`",
            );
            return Err(());
        }
        Ok(())
    }

    /// `(e)` after `requires`, `ensures`, `decreasing` and `invariant`.
    fn paren_arg(&mut self, kw: &str) -> R<Expr> {
        if !self.at(&Tok::LParen) {
            let d = self.expected("`(`").with_help(format!("write `{kw} (…)`"));
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let e = self.expr()?;
        let e = self.equals_for_eq(e)?;
        self.expect(&Tok::RParen, "`)`")?;
        Ok(e)
    }

    /// `(r => p)` after `ensures`: `r` names the result, as in `(\r => p)`
    /// (the binder needs no `\` here only). Any other function of the
    /// result is written as such: `(\r => p)`, `(isSorted)`.
    fn ensures_arg(&mut self) -> R<Expr> {
        if !self.at(&Tok::LParen) {
            let d = self
                .expected("`(`")
                .with_help("write `ensures (r => p)`: `r` names the result");
            self.errs.push(d);
            return Err(());
        }
        let binder = match self.peek_at(1) {
            Tok::LIdent(q, _) => q.is_empty(),
            t => *t == Tok::Underscore,
        };
        // `ensures (r -> p)`: the arrow of a lambda (FEAT-0306).
        if binder && *self.peek_at(2) == Tok::Arrow {
            self.bump(); // (
            let b = self.lam_binder()?;
            let arrow = self.span();
            let d = self.expected("`=>`");
            self.bump();
            let body = self.expr()?;
            let span = b.span.to(body.span);
            let x = b.name.clone().unwrap_or_else(|| "_".into());
            let help = match self.rewrite(span, &[(arrow, "=>")]) {
                Some(t) => format!("write `ensures ({t})`"),
                None => format!("write `ensures ({x} => …)`"),
            };
            self.errs.push(
                d.with_secondary(
                    b.span,
                    format!("`ensures ({x} => p)` names the result `{x}`"),
                )
                .with_help(help)
                .with_suggestion(arrow, "=>"),
            );
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::Lam(vec![b], Box::new(body)),
                span,
            });
        }
        // `ensures ((r : R) => p)`: the result has the result type.
        if *self.peek_at(1) == Tok::LParen
            && matches!(self.peek_at(2), Tok::LIdent(q, _) if q.is_empty())
            && *self.peek_at(3) == Tok::Colon
            && self
                .closing_paren(self.pos + 1)
                .is_some_and(|k| self.toks.get(k + 1).is_some_and(|t| t.tok == Tok::FatArrow))
        {
            self.bump(); // (
            let b = self.lam_binder()?;
            let x = b.name.clone().unwrap_or_else(|| "_".into());
            self.bump(); // =>
            let body = self.expr()?;
            let span = b.span.to(body.span);
            let help = match self.rewrite(span, &[(b.span, &x)]) {
                Some(t) => {
                    format!("the result has the result type of the function: `ensures ({t})`")
                }
                None => {
                    format!("the result has the result type of the function: `ensures ({x} => …)`")
                }
            };
            self.errs.push(
                Diagnostic::error("the result of `ensures` is named without a type")
                    .with_code("E1002")
                    .with_label(b.span, format!("write `{x}`"))
                    .with_help(help)
                    .with_suggestion(b.span, x.clone()),
            );
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::Lam(vec![b], Box::new(body)),
                span,
            });
        }
        if !binder || *self.peek_at(2) != Tok::FatArrow {
            return self.paren_arg("ensures");
        }
        self.bump(); // (
        let b = self.lam_binder()?;
        let start = b.span;
        self.bump(); // =>
        let body = self.expr()?;
        let span = self.from(start);
        self.expect(&Tok::RParen, "`)`")?;
        Ok(Expr {
            kind: ExprKind::Lam(vec![b], Box::new(body)),
            span,
        })
    }

    /// `[item, …]`: implicit parameters and constraints.
    fn bracket_items(&mut self) -> R<Vec<BItem>> {
        self.expect(&Tok::LBracket, "`[`")?;
        let mut out = Vec::new();
        if self.eat(&Tok::RBracket) {
            return Ok(out);
        }
        loop {
            out.push(self.bracket_item()?);
            let comma = self.span();
            if !self.eat(&Tok::Comma) || self.trailing_comma(comma, &Tok::RBracket) {
                break;
            }
        }
        self.expect(&Tok::RBracket, "`]` or `,`")?;
        Ok(out)
    }

    /// After the `,` at `comma`, the end of the list (`close`): the `,` is
    /// reported and the list read on.
    fn trailing_comma(&mut self, comma: Span, close: &Tok) -> bool {
        if !self.at(close) {
            return false;
        }
        let found = self.peek().describe();
        self.errs.push(
            Diagnostic::error(format!("expected a parameter after `,`, found {found}"))
                .with_code("E1002")
                .with_label(comma, "remove the trailing `,`"),
        );
        true
    }

    fn bracket_item(&mut self) -> R<BItem> {
        let start = self.span();
        let mult = match self.peek() {
            Tok::Kw(Kw::Implicit) => None,
            Tok::Kw(Kw::Erased) => Some(Mult::Zero),
            Tok::Kw(Kw::Lin) => Some(Mult::One),
            Tok::Kw(Kw::Many) => Some(Mult::Many),
            _ => {
                if matches!(self.peek(), Tok::LIdent(p, _) if p.is_empty())
                    && matches!(self.peek_at(1), Tok::Colon)
                {
                    self.error(
                        "E1002",
                        start,
                        "an implicit parameter starts with `implicit`",
                        "write `implicit x : A` (or `erased x : A`)",
                    );
                    return Err(());
                }
                self.legacy_mult()?;
                return Ok(BItem::Constraint(self.opseq()?));
            }
        };
        let word = self.bump().span;
        let (name, span) = self.binder_name()?;
        // `[implicit a b : Type]` (FEAT-0306): read as one binder per name.
        if self.names_before_colon() > 0 {
            let d = self.expected("`:`");
            let mut more = Vec::new();
            while !self.at(&Tok::Colon) {
                more.push(self.binder_name()?.0);
            }
            self.bump(); // :
            let ty = self.expr()?;
            let w = self.text(word);
            let each = std::iter::once(name.as_str())
                .chain(more.iter().map(String::as_str))
                .map(|n| format!("{w} {n} : {}", self.quote(ty.span).unwrap_or("A")))
                .collect::<Vec<_>>()
                .join(", ");
            let help = if each.chars().count() <= QUOTE_MAX {
                format!("each implicit parameter has its own binder: `[{each}]`")
            } else {
                "each implicit parameter has its own binder: `[implicit a : A, implicit b : A]`"
                    .to_string()
            };
            self.errs.push(d.with_help(help));
            return Ok(BItem::Binder {
                mult,
                name,
                span,
                ty,
                start,
            });
        }
        // `[implicit a]`: the sort is written, `_` to infer it (open item
        // 19 of 12-cirkalang.md §9.1). Reported, and read as `_`. A binder
        // passed at run time (`many`, `lin`) takes a value, never a type
        // (E1240): its type is written.
        if matches!(self.peek(), Tok::Comma | Tok::RBracket) {
            let w = self.text(word);
            let help = match mult {
                None | Some(Mult::Zero) => {
                    format!("write `{w} {name} : Type`, or `{w} {name} : _` to infer the sort")
                }
                Some(_) => format!(
                    "write `{w} {name} : A` with the type of `{name}`, or `{w} {name} : _` to \
                     infer it"
                ),
            };
            let d = self.expected("`:`").with_help(help);
            self.errs.push(d);
            return Ok(BItem::Binder {
                mult,
                name,
                span,
                ty: Expr {
                    kind: ExprKind::Wildcard,
                    span,
                },
                start,
            });
        }
        self.expect(&Tok::Colon, "`:`")?;
        let ty = self.expr()?;
        Ok(BItem::Binder {
            mult,
            name,
            span,
            ty,
            start,
        })
    }

    /// `(param, …)` of a function (`extern_`: `...` may be one).
    fn params(&mut self, extern_: bool) -> R<Vec<PItem>> {
        self.expect(&Tok::LParen, "`(`")?;
        let mut out = Vec::new();
        if self.eat(&Tok::RParen) {
            return Ok(out);
        }
        loop {
            if self.names_before_colon() > 1 {
                out.extend(self.multi_param()?);
            } else {
                out.push(self.param(extern_)?);
            }
            let comma = self.span();
            if !self.eat(&Tok::Comma) || self.trailing_comma(comma, &Tok::RParen) {
                break;
            }
        }
        if self.at(&Tok::Equals) {
            let d = self
                .expected("`)` or `,`")
                .with_help("propositional equality is `===`; `=` only defines and binds")
                .with_suggestion(self.span(), "===");
            self.errs.push(d);
            return Err(());
        }
        self.expect(&Tok::RParen, "`)` or `,`")?;
        Ok(out)
    }

    /// `[erased|lin|many] x y … :`: the number of names (written without
    /// `,`) before the `:`, or 0 for another shape.
    fn names_before_colon(&self) -> usize {
        let mut k = 0;
        if matches!(self.peek(), Tok::Kw(Kw::Erased | Kw::Lin | Kw::Many)) {
            k += 1;
        }
        let mut n = 0;
        loop {
            match self.peek_at(k) {
                Tok::LIdent(q, _) if q.is_empty() => n += 1,
                Tok::Underscore => n += 1,
                Tok::Colon => return n,
                _ => return 0,
            }
            k += 1;
        }
    }

    /// `(x y : A)` (FEAT-0306): a parameter names one variable. Reported,
    /// and read as `(x : A, y : A)`.
    fn multi_param(&mut self) -> R<Vec<PItem>> {
        let start = self.span();
        let mult = self.mult_word();
        let mut names = Vec::new();
        while !self.at(&Tok::Colon) {
            let (n, sp) = self.binder_name()?;
            names.push((n, sp));
        }
        let names_span = names[0].1.to(names[names.len() - 1].1);
        self.bump(); // :
        let ty = self.expr()?;
        // The multiplicity is that of each name.
        let m = mult_word_of(mult);
        let each = names
            .iter()
            .map(|(n, _)| format!("{m}{n} : {}", self.quote(ty.span).unwrap_or("A")))
            .collect::<Vec<_>>()
            .join(", ");
        let help = if each.chars().count() <= QUOTE_MAX {
            format!("give each its type: `({each})`")
        } else {
            format!("give each its type: `({m}x : A, {m}y : A)`")
        };
        self.errs.push(
            Diagnostic::error("a parameter names one variable")
                .with_code("E1005")
                .with_label(names_span, "write one name per parameter")
                .with_help(help),
        );
        Ok(names
            .into_iter()
            .map(|(name, span)| PItem::Named {
                mult,
                name,
                span,
                ty: ty.clone(),
                start,
            })
            .collect())
    }

    fn param(&mut self, extern_: bool) -> R<PItem> {
        let start = self.span();
        if extern_ && matches!(self.peek(), Tok::Op(p, n) if p.is_empty() && n == "...") {
            self.bump();
            return Ok(PItem::Dots(start));
        }
        self.legacy_mult()?;
        let mult = self.mult_word();
        let name = match (self.peek(), self.peek_at(1)) {
            (Tok::LIdent(p, n), next) if p.is_empty() => Some((n.clone(), next.clone())),
            (Tok::Underscore, next) => Some(("_".to_string(), next.clone())),
            _ => None,
        };
        match name {
            Some((name, Tok::Colon)) => {
                let span = self.bump().span;
                self.bump();
                let ty = self.expr()?;
                Ok(PItem::Named {
                    mult,
                    name,
                    span,
                    ty,
                    start,
                })
            }
            // `x :: A` of Haskell (FEAT-0306): read as `x : A`.
            Some((name, Tok::Op(q, op))) if q.is_empty() && op == "::" => {
                let span = self.bump().span;
                let colons = self.span();
                let d = Diagnostic::error("expected `:`, found `::`")
                    .with_code("E1002")
                    .with_label(colons, "a type annotation has one `:`");
                self.bump();
                let ty = self.expr()?;
                let help = match self.rewrite(span.to(ty.span), &[(colons, ":")]) {
                    Some(t) => format!("write `{t}`"),
                    None => "write `x : A`".to_string(),
                };
                self.errs
                    .push(d.with_help(help).with_suggestion(colons, ":"));
                Ok(PItem::Named {
                    mult,
                    name,
                    span,
                    ty,
                    start,
                })
            }
            Some((name, Tok::Comma | Tok::RParen)) => {
                let span = self.bump().span;
                Ok(PItem::Bare {
                    mult,
                    name,
                    span,
                    start,
                })
            }
            _ => {
                let refined = self.at_kw(Kw::Refined);
                let ty = self.expr()?;
                // `refined(x : A | p)` names the parameter `x`, like
                // `{x : A | p} -> B` in the legacy syntax.
                if refined && let ExprKind::Subset(x, xs, ..) = &ty.kind {
                    let (name, span) = (x.clone(), *xs);
                    return Ok(PItem::Named {
                        mult,
                        name,
                        span,
                        ty,
                        start,
                    });
                }
                Ok(PItem::Type { mult, ty, start })
            }
        }
    }

    /// `fn name[…](…) -> R requires (p) ensures (q) decreasing (m)`.
    fn fn_header(&mut self) -> R<FnHeader> {
        self.bump(); // fn
        let (name, name_span) = match (self.peek().clone(), self.peek_at(1)) {
            // A module may define the functions behind `borrow x as a { … }`
            // (ADR-168), which `Data.Borrow` does: in it, and in a module
            // that imports such a function, the sugar calls that one.
            (Tok::Kw(k @ (Kw::Borrow | Kw::BorrowIO)), Tok::LParen | Tok::LBracket) => {
                let sp = self.bump().span;
                (k.name().to_string(), sp)
            }
            _ => self.def_name()?,
        };
        // `fn put, replace(…)` (FEAT-0306): the other names are reported
        // once the header is read, and the header is read for `put`.
        let mut others: Vec<(String, Span)> = Vec::new();
        let comma = self.span();
        while *self.peek() == Tok::Comma
            && matches!(self.peek_at(1), Tok::LIdent(q, _) if q.is_empty())
        {
            self.bump();
            let (n, sp) = self.def_name()?;
            others.push((n, sp));
        }
        let rest_start = self.span();
        let brackets = if self.at(&Tok::LBracket) {
            self.bracket_items()?
        } else {
            Vec::new()
        };
        if !self.at(&Tok::LParen) {
            // `fn f{a : Type}(x : a)`: implicit parameters of the legacy syntax.
            let legacy_implicit = self.at(&Tok::LBrace)
                && matches!(self.peek_at(1), Tok::LIdent(p, _) if p.is_empty())
                && matches!(self.peek_at(2), Tok::Colon | Tok::Comma);
            let help = if legacy_implicit {
                "implicit parameters are written in brackets: `fn name[implicit a : Type](x : a) -> R`"
            } else {
                "a function without parameters is `fn name() -> R { … }`"
            };
            let d = self.expected("`(`").with_help(help);
            self.errs.push(d);
            if !legacy_implicit {
                return Err(());
            }
            // Read the rest of the declaration, which is not reported again.
            self.skip_block();
            if !self.at(&Tok::LParen) {
                return Err(());
            }
        }
        let params = self.params(false)?;
        let result = if self.eat(&Tok::Arrow) {
            Some(self.expr()?)
        } else {
            None
        };
        let mut h = FnHeader {
            name,
            name_span,
            brackets,
            params,
            result,
            requires: Vec::new(),
            ensures: Vec::new(),
            measure: None,
            others,
            others_at: (comma, rest_start),
        };
        loop {
            let sp = self.span();
            match self.peek() {
                Tok::Kw(Kw::Requires) => {
                    self.bump();
                    let e = self.paren_arg("requires")?;
                    h.requires.push((sp, e));
                }
                Tok::Kw(Kw::Ensures) => {
                    self.bump();
                    let e = self.ensures_arg()?;
                    h.ensures.push((sp, e));
                }
                Tok::Kw(Kw::Decreasing) => {
                    self.bump();
                    let e = self.paren_arg("decreasing")?;
                    if h.measure.replace((sp, e)).is_some() {
                        self.error(
                            "E1005",
                            sp,
                            "a function has one `decreasing` measure",
                            "second measure",
                        );
                    }
                }
                _ => {
                    if !h.others.is_empty() {
                        self.report_other_names(&h);
                    }
                    return Ok(h);
                }
            }
        }
    }

    /// The error of `fn put, replace(…)`, once its header `h` is read.
    fn report_other_names(&mut self, h: &FnHeader) {
        let (comma, rest_start) = h.others_at;
        let (first, others) = (&h.name, &h.others);
        let rest = rest_start.to(self.prev_end());
        let each = match self.quote(rest) {
            Some(r) => std::iter::once(first.as_str())
                .chain(others.iter().map(|(n, _)| n.as_str()))
                .map(|n| format!("fn {n}{r};"))
                .collect::<Vec<_>>()
                .join(" "),
            None => String::new(),
        };
        let help = if !each.is_empty() && each.chars().count() <= 2 * QUOTE_MAX {
            format!("declare each with its own `fn`: `{each}`")
        } else {
            let o = &others[0].0;
            format!("declare each with its own `fn`: `fn {first}(…) …; fn {o}(…) …;`")
        };
        self.errs.push(
            Diagnostic::error("a `fn` declares one function")
                .with_code("E1002")
                .with_label(comma, "a second name")
                .with_help(help),
        );
    }

    /// At `=` after the result type of a function: the `=` is part of the
    /// type (`-> n = n { … }`, meant as `===`) rather than the start of a
    /// body (`-> R = e;`): it is followed by an operand without the
    /// keywords of expressions, then by the body (a block or `do`).
    fn equality_before_block(&self) -> bool {
        let mut k = 1;
        let mut parens = 0u32;
        loop {
            match self.peek_at(k) {
                Tok::LBrace | Tok::Kw(Kw::Do) if parens == 0 => return k > 1,
                Tok::Semi | Tok::RBrace | Tok::Eof | Tok::Backslash => return false,
                Tok::Kw(
                    Kw::Requires
                    | Kw::Ensures
                    | Kw::Decreasing
                    | Kw::Refined
                    | Kw::Erased
                    | Kw::Lin
                    | Kw::Many
                    | Kw::Implicit,
                ) => {}
                Tok::Kw(_) => return false,
                Tok::LParen | Tok::LBracket => parens += 1,
                Tok::RParen | Tok::RBracket => parens = parens.saturating_sub(1),
                _ => {}
            }
            k += 1;
        }
    }

    /// `export "C" [= "sym"] [modifiers] fn …` (spec-v0.1.1.md §1): the
    /// declaration of the export, then those of the function.
    fn export_decl(&mut self, ctx: Ctx, start: Span) -> R<Vec<Decl>> {
        self.bump(); // export
        let abi_span = self.span();
        let Tok::Str(abi) = self.peek().clone() else {
            self.error_here("a calling convention such as \"C\"");
            return Err(());
        };
        self.bump();
        if abi != "C" {
            self.errs.push(
                Diagnostic::error(format!("unknown calling convention `{abi}`"))
                    .with_code("E1007")
                    .with_label(abi_span, "a function is exported with \"C\""),
            );
        }
        let symbol = if self.eat(&Tok::Equals) {
            match self.peek().clone() {
                Tok::Str(s) => Some((s, self.bump().span)),
                _ => {
                    self.error_here("the name of a symbol (a string)");
                    return Err(());
                }
            }
        } else {
            None
        };
        let head = self.from(start);
        let mods = self.modifiers();
        if !self.at_kw(Kw::Fn) {
            let d = self.expected("`fn`").with_code("E1274").with_help(
                "`export \"C\"` exports a function: `export \"C\" fn f(x : CInt) -> CInt { … }`",
            );
            self.errs.push(d);
            return Err(());
        }
        let decls = self.fn_decl(ctx, start, mods)?;
        if ctx != Ctx::Top {
            self.errs.push(
                Diagnostic::error("only a top-level function can be exported")
                    .with_code("E1274")
                    .with_label(head, "not at the top level of the module"),
            );
            return Ok(decls);
        }
        let names: Vec<(String, Span)> = decls
            .iter()
            .flat_map(|d| match &d.kind {
                DeclKind::Sig { names, .. } => names.clone(),
                _ => Vec::new(),
            })
            .collect();
        let name = match names.as_slice() {
            [n] => n.clone(),
            _ => {
                self.errs.push(
                    Diagnostic::error("`export` exports one function")
                        .with_code("E1274")
                        .with_label(head, "before several functions"),
                );
                return Ok(decls);
            }
        };
        let mut out = vec![Decl {
            private: false,
            origin: Origin::Source,
            kind: DeclKind::Export(ExportDecl {
                name: name.0,
                name_span: name.1,
                symbol,
            }),
            span: head,
        }];
        out.extend(decls);
        Ok(out)
    }

    /// A function: its signature and, with a body, its clause.
    fn fn_decl(&mut self, ctx: Ctx, start: Span, mods: Mods) -> R<Vec<Decl>> {
        let mut h = self.fn_header()?;
        let others = std::mem::take(&mut h.others);
        let decls = self.fn_decl_of(ctx, start, mods, h)?;
        Ok(declare_alike(decls, &others))
    }

    /// The declarations of the function whose header `h` is read.
    fn fn_decl_of(&mut self, ctx: Ctx, start: Span, mods: Mods, h: FnHeader) -> R<Vec<Decl>> {
        let header = self.from(start);
        self.record_params(h.name_span, &h.params, ctx == Ctx::Effect);
        let body = match self.peek() {
            Tok::LBrace | Tok::Kw(Kw::Do) => {
                let b = self.body_block()?;
                if ctx == Ctx::Top {
                    self.after_fn_body = Some((self.pos, h.name.clone()));
                }
                Some(b)
            }
            Tok::Semi => {
                self.bump();
                None
            }
            // The last item of a block of declarations: its `}` (read by
            // the block) ends the signature.
            Tok::RBrace if ctx != Ctx::Top => None,
            // The next method or operation on a new line: the `;` of this
            // one is missing (FEAT-0306), reported where it goes, as in an
            // `extern` block.
            _ if matches!(ctx, Ctx::Trait | Ctx::Effect)
                && self.at_decl_start()
                && self.on_new_line() =>
            {
                self.errs.push(
                    Diagnostic::error(format!("expected `;`, found {}", self.peek().describe()))
                        .with_code("E1002")
                        .with_label(self.after_prev(), "add `;` here"),
                );
                None
            }
            _ => {
                let mut d = self.expected("`{` or `;`");
                if self.at(&Tok::Equals) {
                    if *self.peek_at(1) == Tok::Kw(Kw::Do) {
                        d = d.with_help(
                            "the body follows the header without `=`: `fn f(x : A) -> R do { … }`",
                        );
                    } else if self.equality_before_block() {
                        d = d
                            .with_help(
                                "propositional equality is `===`; `=` only defines and binds",
                            )
                            .with_suggestion(self.span(), "===");
                    } else {
                        d = d.with_help(
                            "the body of a function is a block: `fn f(x : A) -> R { … }`",
                        );
                    }
                }
                self.errs.push(d);
                return Err(());
            }
        };
        // Also with a body: the body is the error of an operation
        // (`check_effect_ops`), and its signature follows the rules of
        // one without a body.
        let labels = ctx == Ctx::Effect;
        if labels {
            self.effect_labels(&h);
        }
        let span = self.from(start);
        let Some(result) = h.result else {
            return Ok(self.untyped_fn(
                ctx,
                mods,
                h.name,
                h.name_span,
                h.brackets,
                h.params,
                h.requires,
                h.ensures,
                h.measure,
                body,
                span,
            ));
        };
        let requires = self.preconditions(ctx, &h.name, h.requires);
        let (mut ty, pats) = self.fn_type(
            h.brackets,
            h.params,
            result,
            requires,
            body.is_some(),
            labels,
        );
        for (_, q) in h.ensures {
            refine_result(&mut ty, q);
        }
        let mut out = vec![Decl {
            private: mods.private,
            origin: Origin::Source,
            kind: DeclKind::Sig {
                names: vec![(h.name.clone(), h.name_span)],
                ty,
                totality: mods.totality,
                trusted: mods.trusted,
            },
            span: header,
        }];
        match body {
            Some(rhs) => out.push(Decl {
                // The signature carries the visibility.
                private: false,
                origin: Origin::Source,
                kind: DeclKind::Clause {
                    name: h.name,
                    name_span: h.name_span,
                    pats,
                    rhs,
                    measure: h.measure.map(|(_, m)| m),
                },
                span,
            }),
            None => {
                if let Some((sp, _)) = h.measure {
                    self.error(
                        "E1005",
                        sp,
                        "`decreasing` needs the body of the function",
                        "the measure of a function without a body",
                    );
                }
            }
        }
        Ok(out)
    }

    /// Records the parameters `params` of the function named at `name`,
    /// when they are asked for. With `labels` (an operation of an
    /// `effect`), the names that are labels ([`Parser::effect_labels`]).
    fn record_params(&mut self, name: Span, params: &[PItem], labels: bool) {
        let Some(table) = &mut self.fn_params else {
            return;
        };
        let labels: Vec<Option<(String, Span)>> = params
            .iter()
            .filter(|p| !matches!(p, PItem::Dots(_)))
            .map(|p| match p {
                PItem::Named {
                    mult,
                    name,
                    span,
                    ty,
                    ..
                } if labels && is_label(*mult, ty) => Some((name.clone(), *span)),
                _ => None,
            })
            .collect();
        table.insert(
            name,
            FnParams {
                count: labels.len(),
                labels,
            },
        );
    }

    /// The preconditions (`requires`) of a function in `ctx`: E1008 for
    /// what is not called by name, so that nothing proves a precondition
    /// of it: a method of a `trait`, an operation of an `effect` and
    /// `main`.
    fn preconditions(
        &mut self,
        ctx: Ctx,
        name: &str,
        requires: Vec<(Span, Expr)>,
    ) -> Vec<(Span, Expr)> {
        let (what, help) = match ctx {
            Ctx::Trait => (
                "a method of a `trait`",
                "write a function with the precondition that calls the method",
            ),
            Ctx::Effect => (
                "an operation of an `effect`",
                "write a function with the precondition that performs the operation",
            ),
            Ctx::Top if name == "main" => (
                "`main`",
                "`main` is run, not called: test the condition in its body",
            ),
            _ => return requires,
        };
        if let Some((sp, _)) = requires.first() {
            self.errs.push(
                Diagnostic::error(format!("{what} has no precondition"))
                    .with_code("E1008")
                    .with_label(*sp, "a precondition, which the callers of a function prove")
                    .with_help(help),
            );
        }
        Vec::new()
    }

    /// The names of the arguments of an operation of an `effect` are
    /// labels ([`is_label`]): an operation takes plain values, so its
    /// type is that of its arguments without names (`fn tick(n : Int) ->
    /// ()` is `tick : Int -> ()`; [`Parser::fn_type`] drops them). The
    /// rest of the signature cannot use a label, which would make the
    /// operation a dependent function (E1122).
    fn effect_labels(&mut self, h: &FnHeader) {
        for (i, p) in h.params.iter().enumerate() {
            let PItem::Named {
                mult,
                name,
                span,
                ty,
                ..
            } = p
            else {
                continue;
            };
            if !is_label(*mult, ty) || name == "_" {
                continue;
            }
            if let Some(used) = label_use(h, i, name) {
                self.errs.push(
                    Diagnostic::error(format!(
                        "the type of an operation cannot use its argument `{name}`"
                    ))
                    .with_code("E1122")
                    .with_label(used, "uses the name of the argument")
                    .with_secondary(*span, "a label: an operation takes plain values")
                    .with_help("rename the argument; its name is only a label"),
                );
            }
        }
    }

    /// A function without a result type: a method of an `impl`, whose
    /// type comes from the trait (`fn name(x, y) { … }`).
    #[allow(clippy::too_many_arguments)]
    fn untyped_fn(
        &mut self,
        ctx: Ctx,
        mods: Mods,
        name: String,
        name_span: Span,
        brackets: Vec<BItem>,
        params: Vec<PItem>,
        requires: Vec<(Span, Expr)>,
        ensures: Vec<(Span, Expr)>,
        measure: Option<(Span, Expr)>,
        body: Option<Expr>,
        span: Span,
    ) -> Vec<Decl> {
        if ctx != Ctx::Impl {
            self.errs.push(
                Diagnostic::error(format!("`{name}` needs a type"))
                    .with_code("E1005")
                    .with_label(name_span, "write `fn name(x : A) -> R`")
                    .with_help("only the methods of an `impl` are written without types"),
            );
            return Vec::new();
        }
        let untyped = |p: &mut Self, sp: Span| {
            p.errs.push(
                Diagnostic::error("a method of an `impl` is written without types")
                    .with_code("E1005")
                    .with_label(sp, "a type")
                    .with_help("its type comes from the trait: `fn name(x, y) { … }`"),
            );
        };
        let mut ok = true;
        if let Some(BItem::Binder { start, .. }) = brackets.first() {
            untyped(self, *start);
            ok = false;
        } else if let Some(BItem::Constraint(c)) = brackets.first() {
            untyped(self, c.span);
            ok = false;
        }
        let mut pats = Vec::new();
        for p in &params {
            match p {
                PItem::Bare {
                    mult: None,
                    name,
                    span,
                    ..
                } => pats.push(var_or_wild_pat(name, *span)),
                other => {
                    untyped(self, other.start());
                    ok = false;
                }
            }
        }
        if let Some((sp, _)) = requires.first().or(ensures.first()) {
            contract_error(
                &mut self.errs,
                *sp,
                "a contract needs the type of the function",
            );
            ok = false;
        }
        if let Some((k, sp)) = mods.fn_only {
            self.error(
                "E1005",
                sp,
                format!("`{}` needs the type of the function", k.name()),
                "a method of an `impl` has no modifiers",
            );
            ok = false;
        }
        let Some(rhs) = body else {
            self.error(
                "E1005",
                name_span,
                "a method of an `impl` needs a body",
                "write `{ … }` after the parameters",
            );
            return Vec::new();
        };
        if !ok {
            return Vec::new();
        }
        vec![Decl {
            private: mods.private,
            origin: Origin::Source,
            kind: DeclKind::Clause {
                name,
                name_span,
                pats,
                rhs,
                measure: measure.map(|(_, m)| m),
            },
            span,
        }]
    }

    /// The type of a function from its implicit and explicit parameters
    /// and its preconditions, and the patterns of its clause. A function
    /// with a `body` names its parameters. With `labels` (an operation of
    /// an `effect`), the names of plain arguments are only in the patterns
    /// ([`Parser::effect_labels`]).
    fn fn_type(
        &mut self,
        brackets: Vec<BItem>,
        params: Vec<PItem>,
        result: Expr,
        requires: Vec<(Span, Expr)>,
        body: bool,
        labels: bool,
    ) -> (Expr, Vec<Pat>) {
        let end = result.span;
        let mut parts: Vec<Part> = Vec::new();
        let mut pats = Vec::new();
        let nbrackets = brackets.len();
        for b in brackets {
            match b {
                BItem::Binder {
                    mult,
                    name,
                    span,
                    ty,
                    start,
                    ..
                } => parts.push((mult, true, vec![(name, span)], ty, start)),
                BItem::Constraint(c) => {
                    let s = c.span;
                    parts.push((Some(Mult::Many), true, Vec::new(), c, s));
                }
            }
        }
        for p in params {
            match p {
                PItem::Named {
                    mult,
                    name,
                    span,
                    ty,
                    start,
                } => {
                    pats.push(var_or_wild_pat(&name, span));
                    let names = if labels && is_label(mult, &ty) {
                        Vec::new()
                    } else {
                        vec![(name, span)]
                    };
                    parts.push((mult, false, names, ty, start));
                }
                PItem::Bare {
                    mult,
                    name,
                    span,
                    start,
                } => {
                    if body {
                        self.errs.push(
                            Diagnostic::error(format!("the parameter `{name}` needs a type"))
                                .with_code("E1005")
                                .with_label(span, format!("write `{name} : A`"))
                                .with_help("each parameter has its own type: `(x : A, y : B)`"),
                        );
                        pats.push(var_or_wild_pat(&name, span));
                    }
                    // In a declaration without a body, a type (type
                    // variables are declared in brackets: FEAT-0305).
                    let ty = if name == "_" {
                        wild(span)
                    } else {
                        var(name, span)
                    };
                    let names = match mult {
                        Some(_) => vec![("_".to_string(), span)],
                        None => Vec::new(),
                    };
                    parts.push((mult, false, names, ty, start));
                }
                PItem::Type { mult, ty, start } => {
                    if body {
                        self.errs.push(
                            Diagnostic::error("a parameter of a function with a body needs a name")
                                .with_code("E1005")
                                .with_label(ty.span, "a type without a name")
                                .with_help("write `x : A`, or `_ : A` when it is not used"),
                        );
                        pats.push(Pat {
                            kind: PatKind::Wild,
                            span: ty.span,
                        });
                    }
                    let names = match mult {
                        Some(_) => vec![("_".to_string(), start)],
                        None => Vec::new(),
                    };
                    parts.push((mult, false, names, ty, start));
                }
                PItem::Dots(sp) => {
                    parts.push((None, false, Vec::new(), var("...".into(), sp), sp));
                }
            }
        }
        let parts = with_preconditions(parts, nbrackets, requires, end);
        let ty = parts
            .into_iter()
            .rev()
            .fold(result, |cod, (mult, implicit, names, dom, s)| {
                pi(mult, implicit, names, dom, cod, s.to(end))
            });
        (ty, pats)
    }

    /// `test "name"(caps) { body }` (12-cirkalang.md §11), also `test
    /// "name" do { … }`.
    fn test_decl(&mut self) -> R<DeclKind> {
        self.bump(); // test
        let name_span = self.span();
        let Tok::Str(name) = self.peek().clone() else {
            self.error_here("the name of the test");
            return Err(());
        };
        self.bump();
        // The capabilities it receives (spec-v0.0.7.md §1.2); what is not a
        // capability is reported when tests are expanded.
        let mut params = Vec::new();
        if self.at(&Tok::LParen) {
            for p in self.params(false)? {
                match p {
                    PItem::Named {
                        mult,
                        name,
                        ty,
                        start,
                        ..
                    } => params.push(LamBinder {
                        name: if name == "_" { None } else { Some(name) },
                        span: start.to(ty.span),
                        mult,
                        ty: Some(ty),
                    }),
                    PItem::Bare {
                        mult, name, span, ..
                    } => params.push(LamBinder {
                        name: if name == "_" { None } else { Some(name) },
                        span,
                        mult,
                        ty: None,
                    }),
                    PItem::Type { ty, .. } => self.error(
                        "E1002",
                        ty.span,
                        "a parameter of a test has a name",
                        "write `x : A`",
                    ),
                    PItem::Dots(_) => {}
                }
            }
        }
        let body = self.body_block()?;
        Ok(DeclKind::Test {
            name,
            name_span,
            params,
            body,
        })
    }

    // ---- data, traits, effects ----

    /// `(a : Type, b)`: the parameters of a data type, a trait or an
    /// effect.
    fn type_params(&mut self) -> R<Vec<Param>> {
        self.expect(&Tok::LParen, "`(`")?;
        let mut out = Vec::new();
        if self.eat(&Tok::RParen) {
            return Ok(out);
        }
        loop {
            self.legacy_mult()?;
            let mult = self.mult_word();
            let sp = self.span();
            let n = match self.peek().clone() {
                Tok::LIdent(p, n) if p.is_empty() => {
                    self.bump();
                    n
                }
                _ => {
                    self.error_here("the name of a parameter");
                    return Err(());
                }
            };
            let ty = if self.eat(&Tok::Colon) {
                Some(self.expr()?)
            } else {
                None
            };
            if mult.is_some() && ty.is_none() {
                self.error_here("`:` and the type of the parameter");
                return Err(());
            }
            out.push(Param {
                mult,
                names: vec![(n, sp)],
                ty,
            });
            let comma = self.span();
            if !self.eat(&Tok::Comma) || self.trailing_comma(comma, &Tok::RParen) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`)` or `,`")?;
        Ok(out)
    }

    /// `deriving (C, D)`.
    fn deriving(&mut self) -> R<Vec<(QName, Span)>> {
        self.bump(); // deriving
        if !self.at(&Tok::LParen) {
            let d = self
                .expected("`(`")
                .with_help("write `deriving (Eq, Show)`");
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let mut out = Vec::new();
        if self.eat(&Tok::RParen) {
            return Ok(out);
        }
        loop {
            let sp = self.span();
            match self.peek().clone() {
                Tok::UIdent(m, n) => {
                    self.bump();
                    out.push((QName { module: m, name: n }, sp));
                }
                _ => {
                    self.error_here("a trait name");
                    return Err(());
                }
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`)` or `,`")?;
        Ok(out)
    }

    /// `data T(params) -> Sort deriving (…) { constructors }`.
    fn data(&mut self) -> R<DataDecl> {
        self.bump(); // data
        let (name, name_span) = self.type_name()?;
        let params = if self.at(&Tok::LParen) {
            self.type_params()?
        } else {
            Vec::new()
        };
        let sig = if self.eat(&Tok::Arrow) {
            Some(self.expr()?)
        } else {
            None
        };
        let deriving = if self.at_kw(Kw::Deriving) {
            self.deriving()?
        } else {
            Vec::new()
        };
        if !self.at(&Tok::LBrace) {
            let mut d = self.expected("`{`");
            d = match self.peek() {
                Tok::Equals | Tok::Kw(Kw::Where) => d.with_help(
                    "the v2 syntax lists the constructors in a block: `data T(a : Type) { C : T a; D a; }`",
                ),
                Tok::Colon => {
                    d.with_help("the sort of a data type follows `->`: `data T(…) -> Type { … }`")
                }
                _ => d,
            };
            self.errs.push(d);
            return Err(());
        }
        let cons: Vec<ConDecl> = self
            .decl_block(Contents::Cons, |p| p.con_item())?
            .into_iter()
            .flatten()
            .collect();
        // Without a sort, constructors with fields only are the short form
        // of the legacy syntax (`data T a = C a | D`): its universe is
        // inferred.
        let short = sig.is_none()
            && !cons.is_empty()
            && cons.iter().all(|c| matches!(c.body, ConBody::Fields(_)));
        let mut cons = cons;
        if !short {
            self.con_types(&name, &params, sig.as_ref(), &mut cons);
        }
        Ok(DataDecl {
            name,
            name_span,
            params,
            sig,
            cons,
            short,
            deriving,
        })
    }

    /// The constructors with fields (`C a b;`) of a data type that is not
    /// of the short form get their types, as the legacy syntax writes them
    /// (`C : a -> b -> T p1 … pn`). Under a sort with indices (`-> (erased
    /// n : Nat) -> Type`) their result is not known: an error.
    fn con_types(
        &mut self,
        data: &str,
        params: &[Param],
        sig: Option<&Expr>,
        cons: &mut [ConDecl],
    ) {
        let indexed = matches!(sig.map(|s| &s.kind), Some(ExprKind::Pi { .. }));
        for c in cons {
            let ConBody::Fields(fields) = &c.body else {
                continue;
            };
            if indexed {
                let hint = con_type_hint(&c.name, fields, data, params);
                let name = if c.name.starts_with(':') {
                    format!("({})", c.name)
                } else {
                    c.name.clone()
                };
                self.errs.push(
                    Diagnostic::error(format!(
                        "the constructor `{name}` of an indexed data type needs a type"
                    ))
                    .with_code("E1002")
                    .with_label(c.span, "a constructor without a type")
                    .with_help(format!(
                        "an indexed data type needs constructor types: `{hint};`"
                    )),
                );
                continue;
            }
            let at = c.span;
            let mut res = var(data.to_string(), at);
            for (n, _) in params.iter().flat_map(|p| &p.names) {
                res = Expr {
                    kind: ExprKind::App(Box::new(res), Box::new(var(n.clone(), at))),
                    span: at,
                };
            }
            let ty = fields.iter().rev().fold(res, |cod, f| {
                let span = f.span.to(cod.span);
                pi(None, false, Vec::new(), f.clone(), cod, span)
            });
            c.body = ConBody::Sig(ty);
            c.from_fields = true;
        }
    }

    /// `C : type invariant (p);` (also `C, D : type;`) or `C field…;`,
    /// possibly `private`.
    fn con_item(&mut self) -> R<Vec<ConDecl>> {
        let private = self.eat(&Tok::Kw(Kw::Private));
        let first = self.con_name()?;
        if self.at(&Tok::Colon) || self.at(&Tok::Comma) {
            let mut names = vec![first];
            while self.eat(&Tok::Comma) {
                names.push(self.con_name()?);
            }
            self.expect(&Tok::Colon, "`:`")?;
            let mut ty = self.expr()?;
            // `invariant (p)` refines the last field (spec-v0.0.4.md §4).
            while self.at_kw(Kw::Invariant) {
                let sp = self.bump().span;
                let p = self.paren_arg("invariant")?;
                if !refine_last_param(&mut ty, p) {
                    contract_error(&mut self.errs, sp, "`invariant` needs a field to refine");
                }
            }
            self.end_item(true)?;
            return Ok(names
                .into_iter()
                .map(|(n, sp)| ConDecl {
                    name: n,
                    span: sp,
                    body: ConBody::Sig(ty.clone()),
                    private,
                    from_fields: false,
                })
                .collect());
        }
        let (name, span) = first;
        let mut fields = Vec::new();
        while self.starts_atom() {
            fields.push(self.atom()?);
        }
        if self.at_kw(Kw::Invariant) {
            let sp = self.span();
            contract_error(
                &mut self.errs,
                sp,
                "`invariant` needs a constructor with a type: `C : (x : A) -> T invariant (p);`",
            );
            return Err(());
        }
        self.end_item(true)?;
        Ok(vec![ConDecl {
            name,
            span,
            body: ConBody::Fields(fields),
            private,
            from_fields: false,
        }])
    }

    fn con_name(&mut self) -> R<(String, Span)> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok((n, sp))
            }
            Tok::LParen => {
                self.bump();
                let n = match self.peek().clone() {
                    Tok::Op(p, n) if p.is_empty() && n.starts_with(':') => {
                        self.bump();
                        n
                    }
                    _ => {
                        self.error_here("a constructor operator (starting with `:`)");
                        return Err(());
                    }
                };
                self.expect(&Tok::RParen, "`)`")?;
                Ok((n, self.from(sp)))
            }
            _ => {
                self.error_here("a constructor name");
                Err(())
            }
        }
    }

    /// `trait C[constraints](params) { fn … }`.
    fn trait_decl(&mut self) -> R<TraitDecl> {
        self.bump(); // trait
        if self.at(&Tok::LBracket) {
            let d = self.expected("a type name").with_help(
                "the constraints of a trait follow its name: `trait Ord[Eq a](a : Type) { … }`",
            );
            self.errs.push(d);
            return Err(());
        }
        let (name, name_span) = self.type_name()?;
        let mut context = Vec::new();
        if self.at(&Tok::LBracket) {
            for it in self.bracket_items()? {
                match it {
                    BItem::Constraint(c) => context.push(c),
                    BItem::Binder { start, .. } => self.error(
                        "E1006",
                        start,
                        "a trait has no implicit parameters",
                        "declare the parameters of the trait in `(…)`",
                    ),
                }
            }
        }
        let params = if self.at(&Tok::LParen) {
            self.type_params()?
        } else {
            Vec::new()
        };
        let items = self.decl_items(Ctx::Trait)?;
        check_trait_items(&mut self.errs, &items);
        Ok(TraitDecl {
            context,
            name,
            name_span,
            params,
            items,
        })
    }

    /// `impl[implicit a : K, erased n : N, constraints] C t { fn m(x) { … } }`.
    /// The variables are `implicit` (multiplicity 0, as in a function: the
    /// resolver gives it, open item 19 of 12-cirkalang.md §9.1), `erased`
    /// or `many`; the head and the constraints use no other variables
    /// (FEAT-0305).
    fn impl_decl(&mut self) -> R<ImplDecl> {
        self.bump(); // impl
        let mut binders = Vec::new();
        let mut context = Vec::new();
        if self.at(&Tok::LBracket) {
            for it in self.bracket_items()? {
                match it {
                    BItem::Binder {
                        mult: Some(Mult::One),
                        start,
                        ..
                    } => self.error(
                        "E1006",
                        start,
                        "the variables of an `impl` are `implicit`, `erased` or `many`",
                        "write `implicit a : K`",
                    ),
                    BItem::Binder {
                        mult,
                        name,
                        span,
                        ty,
                        ..
                    } => binders.push(ImplVar {
                        name,
                        span,
                        mult,
                        kind: Some(ty),
                    }),
                    BItem::Constraint(c) => context.push(c),
                }
            }
        }
        let mut head = self.opseq()?;
        // `impl Show a => Show (List a)` of the legacy syntax: reported,
        // and the instance read on.
        if self.at(&Tok::FatArrow) {
            let d = self.expected("`{`").with_help(
                "the constraints of an `impl` are written in brackets: `impl[implicit a : Type, Show a] Show (List a) { … }`",
            );
            self.errs.push(d);
            self.bump();
            head = self.opseq()?;
        }
        let items = self.decl_items(Ctx::Impl)?;
        check_impl_items(
            &mut self.errs,
            &items,
            Some("write a method without types, which come from the trait: `fn name(x, y) { … }`"),
        );
        Ok(ImplDecl {
            binders,
            context,
            head,
            items,
        })
    }

    /// `effect E(params) { fn op(A) -> R; … }` (spec-v0.0.7.md §2.2).
    fn effect_decl(&mut self) -> R<EffectDecl> {
        self.bump(); // effect
        let (name, name_span) = self.type_name()?;
        let params = if self.at(&Tok::LParen) {
            self.type_params()?
        } else {
            Vec::new()
        };
        let ops = self.decl_items(Ctx::Effect)?;
        // The names of the arguments are labels (`effect_labels`).
        check_effect_ops(
            &mut self.errs,
            &ops,
            "an argument of an operation has no multiplicity, refinement or implicit parameter: `fn op(x : A, y : B) -> R;`",
        );
        Ok(EffectDecl {
            name,
            name_span,
            params,
            ops,
        })
    }

    // ---- extern blocks (spec-v0.0.6.md §1) ----

    /// `extern "C" link "lib" … { declarations }`.
    fn extern_block(&mut self) -> R<ExternBlock> {
        self.bump(); // extern
        let abi_span = self.span();
        let Tok::Str(abi) = self.peek().clone() else {
            self.error_here("a calling convention such as \"C\"");
            return Err(());
        };
        self.bump();
        let abi = extern_abi(&mut self.errs, &abi, abi_span);
        let mut links = Vec::new();
        while self.at_word("link") {
            self.bump();
            let sp = self.span();
            let Tok::Str(l) = self.peek().clone() else {
                self.error_here("a library name");
                return Err(());
            };
            self.bump();
            check_link(&mut self.errs, &l, sp);
            links.push((l, sp));
        }
        let mut sigs = Vec::new();
        let mut items = Vec::new();
        let open = self.span();
        for it in self.decl_block(Contents::Extern, |p| p.extern_item(open))? {
            match it {
                Ok(sig) => sigs.push(sig),
                Err(item) => items.push(item),
            }
        }
        Ok(ExternBlock {
            abi,
            abi_span,
            links,
            sigs,
            items,
        })
    }

    /// A function `fn name(A, …) -> R [= "symbol"];` or one of the
    /// declarations `type`, `const`, `enum`, `[packed] struct`, `union`,
    /// in the block that starts at `open`.
    fn extern_item(&mut self, open: Span) -> R<Result<ExternSig, ExternItem>> {
        let start = self.span();
        match self.peek().clone() {
            Tok::Kw(Kw::Fn) => Ok(Ok(self.extern_fn(open)?)),
            // `fn` starts every function, so these words start a declaration.
            Tok::LIdent(p, w) if p.is_empty() && (w == "type" || w == "const") => {
                self.bump();
                Ok(Err(self.extern_decl(&w, false, start)?))
            }
            Tok::Kw(k @ (Kw::Enum | Kw::Struct | Kw::Union)) => {
                self.bump();
                Ok(Err(self.extern_decl(k.name(), false, start)?))
            }
            Tok::LIdent(p, w)
                if p.is_empty() && w == "packed" && *self.peek_at(1) == Tok::Kw(Kw::Struct) =>
            {
                self.bump();
                self.bump();
                Ok(Err(self.extern_decl("struct", true, start)?))
            }
            _ => {
                let mut d = self.expected("an extern declaration");
                if matches!(self.peek(), Tok::LIdent(..) | Tok::Str(_)) {
                    d = d.with_help(
                        "declare a function as `fn name(A, B) -> R;` (and its symbol as `fn name(A) -> R = \"symbol\";`)",
                    );
                }
                self.errs.push(d);
                Err(())
            }
        }
    }

    fn extern_fn(&mut self, open: Span) -> R<ExternSig> {
        self.bump(); // fn
        let (name, name_span) = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => (n, self.bump().span),
            _ => {
                self.error_here("the name of a function");
                return Err(());
            }
        };
        let brackets = if self.at(&Tok::LBracket) {
            self.bracket_items()?
        } else {
            Vec::new()
        };
        let params = self.params(true)?;
        self.record_params(name_span, &params, false);
        if !self.at(&Tok::Arrow) {
            let d = self
                .expected("`->`")
                .with_help("an extern function declares its result type: `fn name(A) -> R;`");
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let result = self.expr()?;
        let symbol = if self.eat(&Tok::Equals) {
            match self.peek().clone() {
                Tok::Str(s) => Some((s, self.bump().span)),
                _ => {
                    self.error_here("the name of a symbol (a string)");
                    return Err(());
                }
            }
        } else {
            None
        };
        if self.at(&Tok::LBrace) || self.at_kw(Kw::Do) {
            // Also when the `}` of the block is missing before a function
            // of the program: show the block.
            let sp = self.span();
            self.errs.push(
                Diagnostic::error("an extern function has no body")
                    .with_code("E1007")
                    .with_label(sp, "it is defined in another language")
                    .with_secondary(open, "in this extern block"),
            );
            return Err(());
        }
        self.end_item(true)?;
        let (ty, _) = self.fn_type(brackets, params, result, Vec::new(), false, false);
        let (ty, variadic) = strip_ellipsis(&mut self.errs, ty);
        Ok(ExternSig {
            name,
            name_span,
            symbol,
            ty,
            variadic,
        })
    }

    /// The declaration after its first word (`type`, `const`, `enum`,
    /// `struct`, `union`).
    fn extern_decl(&mut self, word: &str, packed: bool, start: Span) -> R<ExternItem> {
        let (name, name_span) = match self.peek().clone() {
            Tok::UIdent(p, n) if p.is_empty() => (n, self.bump().span),
            _ => {
                self.error_here("a name starting with an upper-case letter");
                return Err(());
            }
        };
        let kind = match word {
            "type" => {
                let k = if self.eat(&Tok::Equals) {
                    ExternItemKind::Alias(self.expr()?)
                } else {
                    ExternItemKind::Opaque
                };
                self.end_item(true)?;
                k
            }
            "const" => {
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                self.expect(&Tok::Equals, "`=`")?;
                let value = self.extern_literal(true)?;
                self.end_item(true)?;
                ExternItemKind::Const { ty, value }
            }
            "enum" => {
                self.expect(&Tok::Colon, "`:`")?;
                let repr = self.opseq()?;
                let consts = self.decl_block(Contents::Fields, |p| {
                    let (name, span) = match p.peek().clone() {
                        Tok::UIdent(q, n) if q.is_empty() => (n, p.bump().span),
                        _ => {
                            p.error_here("the name of a constant");
                            return Err(());
                        }
                    };
                    p.expect(&Tok::Equals, "`=`")?;
                    let value = p.extern_literal(false)?;
                    p.end_item(true)?;
                    Ok(ExternConst { name, span, value })
                })?;
                ExternItemKind::Enum { repr, consts }
            }
            _ => {
                let fields = self.decl_block(Contents::Fields, |p| {
                    let (name, span) = match p.peek().clone() {
                        Tok::LIdent(q, n) if q.is_empty() => (n, p.bump().span),
                        _ => {
                            p.error_here("the name of a field");
                            return Err(());
                        }
                    };
                    p.expect(&Tok::Colon, "`:`")?;
                    let ty = p.expr()?;
                    p.end_item(true)?;
                    Ok(ExternField { name, span, ty })
                })?;
                ExternItemKind::Record {
                    union: word == "union",
                    packed,
                    fields,
                }
            }
        };
        Ok(ExternItem {
            name,
            name_span,
            span: self.from(start),
            kind,
        })
    }

    /// An integer literal (or, for constants, a floating point number or a
    /// string), possibly negated.
    fn extern_literal(&mut self, any: bool) -> R<Expr> {
        let start = self.span();
        let neg = match self.peek() {
            Tok::Op(p, n) if p.is_empty() && n == "-" => Some(self.bump().span),
            _ => None,
        };
        let sp = self.span();
        let lit = match self.peek().clone() {
            Tok::Int(n) => Lit::Int(n),
            Tok::Float(x) if any => Lit::Float(x),
            Tok::Str(s) if any && neg.is_none() => Lit::Str(s),
            _ => {
                self.error_here(if any { "a literal" } else { "an integer" });
                return Err(());
            }
        };
        self.bump();
        let e = Expr {
            kind: ExprKind::Lit(lit),
            span: sp,
        };
        Ok(match neg {
            None => e,
            Some(_) => Expr {
                kind: ExprKind::OpSeq {
                    neg,
                    operands: vec![e],
                    ops: Vec::new(),
                },
                span: self.from(start),
            },
        })
    }

    // ---- expressions ----

    fn expr(&mut self) -> R<Expr> {
        self.enter()?;
        let r = self.expr_inner();
        self.leave();
        r
    }

    fn expr_inner(&mut self) -> R<Expr> {
        let start = self.span();
        match self.peek() {
            Tok::Backslash => self.lambda(),
            // `[implicit a : A, C a] -> B` and `[C a] -> B`: a list is never
            // the domain of `->`.
            Tok::LBracket
                if matches!(
                    self.peek_at(1),
                    Tok::Kw(Kw::Implicit | Kw::Erased | Kw::Lin | Kw::Many)
                ) || self.brackets_before_arrow() =>
            {
                self.implicit_pi()
            }
            Tok::LParen => match self.binder_names() {
                Some(1) => self.binder_or_annot(start),
                Some(_) => self.multi_binder(start),
                None => self.arrow_expr(start, None),
            },
            _ => self.arrow_expr(start, None),
        }
    }

    /// At `[`: its `]` is followed by `->`.
    fn brackets_before_arrow(&self) -> bool {
        self.rbracket
            .get(self.pos)
            .copied()
            .flatten()
            .and_then(|close| self.toks.get(close + 1))
            .is_some_and(|t| t.tok == Tok::Arrow)
    }

    /// `(` [erased|lin|many] x {`,` y} `:`: the number of names, when the
    /// tokens have this shape (a binder or an annotation). Names without
    /// `,` (`(x y : A) -> B`, FEAT-0306) count when the `)` is followed by
    /// `->`: the annotation `(f a : T) -> B` is written `f a -> B`.
    fn binder_names(&self) -> Option<usize> {
        let mut k = 1;
        if matches!(self.peek_at(k), Tok::Kw(Kw::Erased | Kw::Lin | Kw::Many)) {
            k += 1;
        }
        let mut n = 0;
        let mut spaced = false;
        loop {
            let name = matches!(self.peek_at(k), Tok::LIdent(p, _) if p.is_empty())
                || matches!(self.peek_at(k), Tok::Underscore);
            if !name {
                return None;
            }
            n += 1;
            k += 1;
            match self.peek_at(k) {
                Tok::Comma => k += 1,
                Tok::Colon if spaced => {
                    let arrow = self
                        .closing_paren(self.pos)
                        .is_some_and(|c| self.toks.get(c + 1).is_some_and(|t| t.tok == Tok::Arrow));
                    return arrow.then_some(n);
                }
                Tok::Colon => return Some(n),
                Tok::LIdent(p, _) if p.is_empty() => spaced = true,
                Tok::Underscore => spaced = true,
                _ => return None,
            }
        }
    }

    /// `(x, y : A) -> B` and `(x y : A) -> B`: a binder names one variable.
    /// Reported; with `->` read as `(x : A) -> (y : A) -> B`.
    fn multi_binder(&mut self, start: Span) -> R<Expr> {
        let d =
            Diagnostic::error("a binder names one variable in the v2 syntax").with_code("E1002");
        self.bump(); // (
        let mult = self.mult_word();
        let mut names = Vec::new();
        while !self.at(&Tok::Colon) {
            if !self.eat(&Tok::Comma) {
                names.push(self.binder_name()?);
            }
        }
        self.bump(); // :
        let dom = self.expr()?;
        self.expect(&Tok::RParen, "`)`")?;
        let general = "write `(x : A) -> (y : A) -> B`";
        if !self.eat(&Tok::Arrow) {
            self.errs.push(d.with_label(start, general));
            return Err(());
        }
        let cod = self.expr()?;
        let label = match (self.quote(dom.span), self.quote(cod.span)) {
            (Some(a), Some(b)) => {
                let m = mult_word_of(mult);
                let mut t: String = names
                    .iter()
                    .map(|(n, _)| format!("({m}{n} : {a}) -> "))
                    .collect();
                t.push_str(b);
                if t.chars().count() <= QUOTE_MAX {
                    format!("write `{t}`")
                } else {
                    general.to_string()
                }
            }
            _ => general.to_string(),
        };
        self.errs.push(d.with_label(start, label));
        Ok(pi(mult, false, names, dom, cod, self.from(start)))
    }

    /// `(x : A) -> B`, or the annotation `(x : A)` and the rest of the
    /// expression (parsed once, without backtracking).
    fn binder_or_annot(&mut self, start: Span) -> R<Expr> {
        self.bump(); // (
        let mult = self.mult_word();
        let (name, nsp) = self.binder_name()?;
        self.expect(&Tok::Colon, "`:`")?;
        let dom = self.expr()?;
        if self.at(&Tok::Comma) {
            return self.binders_with_commas(start, mult, (name, nsp), dom);
        }
        self.expect(&Tok::RParen, "`)`")?;
        if self.eat(&Tok::Arrow) {
            let cod = self.expr()?;
            return Ok(pi(
                mult,
                false,
                vec![(name, nsp)],
                dom,
                cod,
                self.from(start),
            ));
        }
        if mult.is_some() {
            let d = self
                .expected("`->`")
                .with_help("a multiplicity belongs to a binder: `(lin x : A) -> B`");
            self.errs.push(d);
            return Err(());
        }
        let e = if name == "_" {
            wild(nsp)
        } else {
            var(name, nsp)
        };
        let ann = Expr {
            kind: ExprKind::Ann(Box::new(e), Box::new(dom)),
            span: self.from(start),
        };
        self.arrow_expr(start, Some(ann))
    }

    /// `(x : A, y : B) -> C` (FEAT-0306), at the first `,`: a function type
    /// takes one parameter at a time. Reported; with `->` read as
    /// `(x : A) -> (y : B) -> C`, each binder with its own multiplicity
    /// (as the parameters of a `fn`).
    fn binders_with_commas(
        &mut self,
        start: Span,
        mult: Option<Mult>,
        first: (String, Span),
        dom: Expr,
    ) -> R<Expr> {
        let d = self.expected("`)`");
        let mut bs = vec![(mult, first, dom)];
        while self.eat(&Tok::Comma) {
            let m = self.mult_word();
            let n = self.binder_name()?;
            self.expect(&Tok::Colon, "`:`")?;
            let ty = self.expr()?;
            bs.push((m, n, ty));
        }
        self.expect(&Tok::RParen, "`)`")?;
        if !self.eat(&Tok::Arrow) {
            self.errs.push(d);
            return Err(());
        }
        let cod = self.expr()?;
        let mut t = String::new();
        for (m, (n, _), ty) in &bs {
            let m = mult_word_of(*m);
            match self.quote(ty.span) {
                Some(a) => t.push_str(&format!("({m}{n} : {a}) -> ")),
                None => t.push_str(&format!("({m}{n} : …) -> ")),
            }
        }
        t.push_str(self.quote(cod.span).unwrap_or("…"));
        let shown = if t.chars().count() <= QUOTE_MAX {
            t
        } else {
            let m = |i: usize| mult_word_of(bs[i].0);
            format!("({}x : A) -> ({}y : B) -> C", m(0), m(1))
        };
        self.errs.push(d.with_help(format!(
            "a function type takes one parameter at a time: `{shown}`"
        )));
        let end = self.prev_end();
        Ok(bs.into_iter().rev().fold(cod, |cod, (m, n, ty)| {
            let s = start.to(end);
            pi(m, false, vec![n], ty, cod, s)
        }))
    }

    /// `[implicit a : A, C a] -> B` in a type.
    fn implicit_pi(&mut self) -> R<Expr> {
        let items = self.bracket_items()?;
        if !self.at(&Tok::Arrow) {
            let d = self.expected("`->`").with_help(
                "implicit parameters are followed by the rest of the type: `[implicit a : Type] -> a -> a`",
            );
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let cod = self.expr()?;
        let end = cod.span;
        Ok(items.into_iter().rev().fold(cod, |cod, it| match it {
            BItem::Binder {
                mult,
                name,
                span,
                ty,
                start,
                ..
            } => pi(mult, true, vec![(name, span)], ty, cod, start.to(end)),
            BItem::Constraint(c) => {
                let s = c.span.to(end);
                pi(Some(Mult::Many), true, Vec::new(), c, cod, s)
            }
        }))
    }

    /// `\x, (y : A) => e`.
    fn lambda(&mut self) -> R<Expr> {
        let start = self.bump().span; // \
        let mut bs = vec![self.lam_binder()?];
        while self.eat(&Tok::Comma) {
            bs.push(self.lam_binder()?);
        }
        // `\x -> e` of Haskell: reported, and read as `\x => e` (FEAT-0306).
        if self.at(&Tok::Arrow) {
            let arrow = self.span();
            let d = self.expected("`=>`");
            self.bump();
            let body = self.expr()?;
            let span = self.from(start);
            let help = match self.rewrite(span, &[(arrow, "=>")]) {
                Some(t) => format!("a lambda is `\\x => e`: `{t}`"),
                None => "a lambda is `\\x => e`".to_string(),
            };
            self.errs
                .push(d.with_help(help).with_suggestion(arrow, "=>"));
            return Ok(Expr {
                kind: ExprKind::Lam(bs, Box::new(body)),
                span,
            });
        }
        self.expect(&Tok::FatArrow, "`=>`")?;
        let body = self.expr()?;
        Ok(Expr {
            kind: ExprKind::Lam(bs, Box::new(body)),
            span: self.from(start),
        })
    }

    fn lam_binder(&mut self) -> R<LamBinder> {
        let sp = self.span();
        match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                Ok(LamBinder {
                    name: Some(n),
                    span: sp,
                    mult: None,
                    ty: None,
                })
            }
            Tok::Underscore => {
                self.bump();
                Ok(LamBinder {
                    name: None,
                    span: sp,
                    mult: None,
                    ty: None,
                })
            }
            Tok::LParen => {
                self.bump();
                self.legacy_mult()?;
                let mult = self.mult_word();
                let (name, _) = self.binder_name()?;
                self.expect(&Tok::Colon, "`:`")?;
                let ty = self.expr()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(LamBinder {
                    name: if name == "_" { None } else { Some(name) },
                    span: self.from(sp),
                    mult,
                    ty: Some(ty),
                })
            }
            _ => {
                self.error_here("a lambda parameter");
                Err(())
            }
        }
    }

    /// An operator sequence, then `=== e`, `-> B` or `C => B`. `first` is
    /// an already parsed first operand.
    fn arrow_expr(&mut self, start: Span, first: Option<Expr>) -> R<Expr> {
        let refined = first.is_none() && self.at_kw(Kw::Refined);
        let mut lhs = self.opseq_with(first)?;
        if self.eat(&Tok::TripleEq) {
            let rhs = self.opseq()?;
            lhs = Expr {
                kind: ExprKind::Equal(Box::new(lhs), Box::new(rhs)),
                span: self.from(start),
            };
            // `a === b === c`: reported, and the rest read.
            while self.at(&Tok::TripleEq) {
                let sp = self.bump().span;
                self.errs.push(
                    Diagnostic::error("`===` does not chain")
                        .with_code("E1002")
                        .with_label(sp, "a second `===`")
                        .with_help("`a === b` is a type: state each equality on its own"),
                );
                self.opseq()?;
            }
        }
        if self.eat(&Tok::Arrow) {
            // `refined(x : A | p) -> B` binds `x` in `B` too
            // (`(x : refined(x : A | p)) -> B`).
            let names = match &lhs.kind {
                ExprKind::Subset(x, xs, ..) if refined => vec![(x.clone(), *xs)],
                _ => Vec::new(),
            };
            let cod = self.expr()?;
            return Ok(pi(None, false, names, lhs, cod, self.from(start)));
        }
        // `C a => T`, `(C a, D b) => T`: instance arguments, which the v2
        // syntax writes in brackets, `[C a] -> T` (open item 8 of
        // 12-cirkalang.md §9.1): reported, and read as such. (`x => e` is
        // a lambda without its `\`, which the resolver reports.)
        if self.at(&Tok::FatArrow) {
            let arrow = self.bump().span;
            let cod = self.expr()?;
            let span = self.from(start);
            if constraint_shaped(&lhs) {
                self.constraint_arrow(&lhs, arrow, cod.span);
            }
            return Ok(context_items(lhs).into_iter().rev().fold(cod, |cod, c| {
                pi(Some(Mult::Many), true, Vec::new(), c, cod, span)
            }));
        }
        Ok(lhs)
    }

    /// `C a => T` (open item 8): E1002, with the edit to `[C a] -> T`.
    /// `lhs` is the constraint or the tuple of them, `arrow` the `=>` and
    /// `end` the type after it.
    fn constraint_arrow(&mut self, lhs: &Expr, arrow: Span, end: Span) {
        let at = |a: u32, b: u32| Span::new(lhs.span.file, a, b);
        // What comes before and after the constraints: the parentheses of
        // a tuple (or around one constraint) and the `=>`.
        let (open, close, what, label) = match &lhs.kind {
            ExprKind::Tuple(_) => (
                at(lhs.span.start, lhs.span.start + 1),
                at(lhs.span.end - 1, arrow.end),
                "them",
                "constraints before `=>`",
            ),
            _ => {
                let core = app_span(lhs);
                (
                    at(lhs.span.start, core.start),
                    at(core.end, arrow.end),
                    "it",
                    "a constraint before `=>`",
                )
            }
        };
        let inner = self.text(at(open.end, close.start)).to_string();
        let help = match self.rewrite(lhs.span.to(end), &[(open, "["), (close, "] ->")]) {
            Some(t) => format!("write {what} in brackets: `{t}`"),
            None => format!("write {what} in brackets: `[C a] -> T`"),
        };
        let edit = lhs.span.to(arrow);
        self.errs.push(
            Diagnostic::error("constraints are written in brackets in the v2 syntax")
                .with_code("E1002")
                .with_label(edit, label)
                .with_help(help)
                .with_suggestion(edit, format!("[{inner}] ->")),
        );
    }

    fn backtick_op(&mut self) -> R<OpRef> {
        let sp = self.span();
        self.expect(&Tok::Backtick, "`` ` ``")?;
        let name = match self.peek().clone() {
            Tok::LIdent(m, n) | Tok::UIdent(m, n) => {
                self.bump();
                QName { module: m, name: n }
            }
            _ => {
                self.error_here("a name");
                return Err(());
            }
        };
        self.expect(&Tok::Backtick, "`` ` ``")?;
        Ok(OpRef {
            name,
            span: self.from(sp),
            backtick: true,
        })
    }

    /// An operator at the current position, unless it is followed by `)`
    /// (a left section, handled by the caller).
    fn at_binop(&self) -> bool {
        match self.peek() {
            Tok::Op(..) => !matches!(self.peek_at(1), Tok::RParen),
            Tok::Backtick => !matches!(self.peek_at(3), Tok::RParen),
            _ => false,
        }
    }

    fn opseq(&mut self) -> R<Expr> {
        self.opseq_with(None)
    }

    fn opseq_with(&mut self, first: Option<Expr>) -> R<Expr> {
        let start = first.as_ref().map_or_else(|| self.span(), |e| e.span);
        let mut neg = None;
        let first = match first {
            Some(e) => self.app_with(Some(e))?,
            None => {
                if matches!(self.peek(), Tok::Op(p, n) if p.is_empty() && n == "-") {
                    neg = Some(self.bump().span);
                }
                self.operand()?
            }
        };
        if neg.is_none() && !self.at_binop() {
            return Ok(first);
        }
        let mut operands = vec![first];
        let mut ops = Vec::new();
        while self.at_binop() {
            let o = match self.peek().clone() {
                Tok::Op(m, n) => OpRef {
                    name: QName { module: m, name: n },
                    span: self.bump().span,
                    backtick: false,
                },
                _ => self.backtick_op()?,
            };
            ops.push(o);
            // A lambda extends to the right.
            let last = self.at(&Tok::Backslash);
            operands.push(self.operand()?);
            if last {
                break;
            }
        }
        Ok(Expr {
            kind: ExprKind::OpSeq { neg, operands, ops },
            span: self.from(start),
        })
    }

    /// An operand of an operator: an application, a lambda, or a construct
    /// closed by `}` (`if`, `match`, `do`, a block, …).
    fn operand(&mut self) -> R<Expr> {
        match self.peek() {
            Tok::Backslash => self.expr(),
            Tok::LBrace
            | Tok::Kw(
                Kw::If | Kw::Match | Kw::With | Kw::Rewrite | Kw::Do | Kw::Borrow | Kw::BorrowIO,
            ) => {
                self.enter()?;
                let r = self.closed_expr();
                self.leave();
                r
            }
            _ => self.app(),
        }
    }

    fn closed_expr(&mut self) -> R<Expr> {
        match self.peek() {
            Tok::Kw(Kw::If) => self.if_expr(),
            Tok::Kw(Kw::Match) => self.match_expr(false),
            Tok::Kw(Kw::With) => self.match_expr(true),
            Tok::Kw(Kw::Rewrite) => {
                // `rewrite p { e }`.
                let start = self.bump().span;
                let p = self.opseq()?;
                let e = self.block_expr()?;
                Ok(Expr {
                    kind: ExprKind::Rewrite(Box::new(p), Box::new(e)),
                    span: self.from(start),
                })
            }
            Tok::Kw(Kw::Do) => self.do_block(),
            Tok::Kw(Kw::Borrow | Kw::BorrowIO) => self.borrow_expr(),
            _ => self.block_expr(),
        }
    }

    /// `do { s; … }`: actions in sequence.
    fn do_block(&mut self) -> R<Expr> {
        let start = self.bump().span; // do
        // Consecutive `let`s are one group, as the bindings of one `let` in
        // the legacy syntax (they are sequential anyway).
        let mut stmts: Vec<Stmt> = Vec::new();
        for st in self.seq(|p| p.stmt())? {
            match (stmts.last_mut(), st) {
                (Some(Stmt::Let(bs)), Stmt::Let(more)) => bs.extend(more),
                (_, st) => stmts.push(st),
            }
        }
        Ok(Expr {
            kind: ExprKind::Do(stmts),
            span: self.from(start),
        })
    }

    /// The body of a function, a test, a borrow or a branch of `if`: a
    /// block, or a `do { … }` without the block around it (`fn main() ->
    /// IO () do { … }` is `fn main() -> IO () { do { … } }`).
    fn body_block(&mut self) -> R<Expr> {
        if self.at_kw(Kw::Do) {
            self.do_block()
        } else {
            self.block_expr()
        }
    }

    /// `if (c) { a } else if (d) { b } else { c }`; a branch may be
    /// `do { … }`.
    fn if_expr(&mut self) -> R<Expr> {
        let mut arms: Vec<(Span, Expr, Expr)> = Vec::new();
        loop {
            let start = self.bump().span; // if
            if !self.at(&Tok::LParen) {
                let d = self
                    .expected("`(`")
                    .with_help("the v2 syntax writes `if (c) { … } else { … }`");
                self.errs.push(d);
                return Err(());
            }
            self.bump();
            let c = self.expr()?;
            let c = self.equals_for_eq(c)?;
            if let ExprKind::Equal(..) = c.kind {
                self.errs.push(
                    Diagnostic::error("the condition of `if` is a propositional equality")
                        .with_code("E1002")
                        .with_label(c.span, "a type, not a `Bool`")
                        .with_help(
                            "`===` is propositional equality (a type); compare values with `==`",
                        ),
                );
            }
            self.expect(&Tok::RParen, "`)`")?;
            let t = self.body_block()?;
            arms.push((start, c, t));
            if !self.at_kw(Kw::Else) {
                let d = self
                    .expected("`else`")
                    .with_help("an `if` has an `else` branch: `if (c) { … } else { … }`");
                self.errs.push(d);
                return Err(());
            }
            self.bump();
            if !self.at_kw(Kw::If) {
                break;
            }
        }
        let mut acc = self.body_block()?;
        let end = self.prev_end();
        for (start, c, t) in arms.into_iter().rev() {
            acc = Expr {
                kind: ExprKind::If(Box::new(c), Box::new(t), Box::new(acc)),
                span: start.to(end),
            };
        }
        Ok(acc)
    }

    /// `match e { P => a; … }` (`with`: the `with` of proofs).
    fn match_expr(&mut self, with: bool) -> R<Expr> {
        let start = self.bump().span;
        let scrut = self.opseq()?;
        // The `->` written for `=>` (one error for the `match`).
        let mut arrows: Vec<(Span, Span)> = Vec::new();
        let alts = self.seq(|p| {
            let mut pat = p.pat()?;
            // `y : ys => e`: the list constructor is `::` (FEAT-0306).
            if p.at(&Tok::Colon) && p.starts_apat_at(1) {
                let colon = p.span();
                let d = p.expected("`=>`");
                p.bump();
                let rest = p.pat()?;
                let span = pat.span.to(rest.span);
                let help = match p.rewrite(span, &[(colon, "::")]) {
                    Some(t) => format!("the list constructor is `::`: `{t} => …`"),
                    None => "the list constructor is `::`: `x :: xs => …`".to_string(),
                };
                p.errs.push(d.with_help(help).with_suggestion(colon, "::"));
                let op = OpRef {
                    name: QName::simple("::"),
                    span: colon,
                    backtick: false,
                };
                pat = Pat {
                    kind: PatKind::OpSeq(vec![pat, rest], vec![op]),
                    span,
                };
            }
            if p.at(&Tok::Arrow) {
                let arrow = p.bump().span;
                let rhs = p.expr()?;
                arrows.push((arrow, pat.span.to(rhs.span)));
                return Ok(Alt { pat, rhs });
            }
            p.expect(&Tok::FatArrow, "`=>`")?;
            let rhs = p.expr()?;
            Ok(Alt { pat, rhs })
        });
        if let Some(&(first, alt)) = arrows.first() {
            let help = match self.rewrite(alt, &[(first, "=>")]) {
                Some(t) => format!("an alternative is `pattern => expression;`: `{t};`"),
                None => "an alternative is `pattern => expression;`".to_string(),
            };
            let mut d = Diagnostic::error("expected `=>`, found `->`")
                .with_code("E1002")
                .with_label(first, "expected `=>`")
                .with_help(help);
            for &(a, _) in &arrows[1..] {
                d = d.with_secondary(a, "also here");
            }
            for &(a, _) in &arrows {
                d = d.with_suggestion(a, "=>");
            }
            self.errs.push(d);
        }
        let alts = alts?;
        let kind = if with {
            ExprKind::With(Box::new(scrut), alts)
        } else {
            ExprKind::Case(Box::new(scrut), alts)
        };
        Ok(Expr {
            kind,
            span: self.from(start),
        })
    }

    /// `borrow x as a { e }` is `borrow x (\_, a => e)`, and likewise for
    /// `borrowIO` (spec-v0.0.3.md §2.2): the region is not named.
    /// `borrow x as a in r { e }` names it: `borrow x (\r, a => e)`.
    fn borrow_expr(&mut self) -> R<Expr> {
        let start = self.span();
        let f = if self.at_kw(Kw::Borrow) {
            "borrow"
        } else {
            "borrowIO"
        };
        self.bump();
        let x = self.atom()?;
        if !self.at_word("as") {
            let d = self.expected("`as`").with_help(format!(
                "write `{f} x as a {{ … }}`; `{f} x as a in r {{ … }}` also names the region"
            ));
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let sp = self.span();
        let name = match self.peek().clone() {
            Tok::LIdent(q, n) if q.is_empty() => {
                self.bump();
                n
            }
            _ => {
                self.error_here("a variable name");
                return Err(());
            }
        };
        let region = if self.at_kw(Kw::In) {
            self.borrow_region(f)?
        } else {
            None
        };
        if !self.at(&Tok::LBrace) && !self.at_kw(Kw::Do) {
            let d = self.expected("`{`").with_help(format!(
                "the body of a borrow is a block: `{f} x as a {{ … }}` or `{f} x as a in r {{ … }}`"
            ));
            self.errs.push(d);
            return Err(());
        }
        let body = self.body_block()?;
        let span = self.from(start);
        let bind = |name: Option<String>, span| LamBinder {
            name,
            span,
            mult: None,
            ty: None,
        };
        let region = match region {
            Some((r, rs)) => bind(Some(r), rs),
            None => bind(None, start),
        };
        let lam = Expr {
            kind: ExprKind::Lam(vec![region, bind(Some(name), sp)], Box::new(body)),
            span,
        };
        let head = Expr {
            kind: ExprKind::Var(QName::simple(f)),
            span: start,
        };
        let app = Expr {
            kind: ExprKind::App(Box::new(head), Box::new(x)),
            span,
        };
        Ok(Expr {
            kind: ExprKind::App(Box::new(app), Box::new(lam)),
            span,
        })
    }

    /// `in r` after `borrow x as a` (`f`): the name of the region. Without
    /// a name (`in _`, `in {`), an error, and the borrow is read on as one
    /// that does not name its region when its body follows.
    fn borrow_region(&mut self, f: &str) -> R<Option<(String, Span)>> {
        self.bump(); // in
        if let Tok::LIdent(q, r) = self.peek().clone()
            && q.is_empty()
        {
            return Ok(Some((r, self.bump().span)));
        }
        let help = if self.at(&Tok::Underscore) {
            format!("leave out `in _`: `{f} x as a {{ … }}`")
        } else {
            format!(
                "`in` names the region of the borrow: `{f} x as a in r {{ … }}`; without a name: `{f} x as a {{ … }}`"
            )
        };
        let d = self.expected("the name of a region").with_help(help);
        self.errs.push(d);
        self.eat(&Tok::Underscore);
        if self.at(&Tok::LBrace) || self.at_kw(Kw::Do) {
            Ok(None)
        } else {
            Err(())
        }
    }

    /// `{ let x = a; let y = b; e }`: `let` bindings, then the value.
    fn block_expr(&mut self) -> R<Expr> {
        let start = self.span();
        // `{x : A | p}` and `{a : Type} ->` of the legacy syntax.
        if self.at(&Tok::LBrace)
            && matches!(self.peek_at(1), Tok::LIdent(p, _) if p.is_empty())
            && matches!(self.peek_at(2), Tok::Colon)
        {
            self.errs.push(
                Diagnostic::error("`{x : A …}` is not part of the v2 syntax")
                    .with_code("E1002")
                    .with_label(start, "a block starts here")
                    .with_help(
                        "write a refinement type as `refined(x : A | p)` and an implicit parameter as `[implicit x : A]`",
                    ),
            );
            self.skip_block();
            return Err(());
        }
        let items = self.seq(|p| p.block_item())?;
        let mut lets = Vec::new();
        let mut value: Option<Expr> = None;
        let mut ok = true;
        for it in items {
            let sp = match &it {
                BlockItem::Let(_, sp) => *sp,
                BlockItem::Expr(e) => e.span,
            };
            match it {
                _ if value.is_some() => {
                    self.errs.push(
                        Diagnostic::error("the value of a block is its last item")
                            .with_code("E1002")
                            .with_label(sp, "after the value of the block")
                            .with_help("the other items are `let` bindings; sequence actions in `do { … }`"),
                    );
                    ok = false;
                }
                BlockItem::Let(b, _) => lets.push(b),
                BlockItem::Expr(e) => value = Some(e),
            }
        }
        let Some(body) = value else {
            let end = self.prev_end();
            self.errs.push(
                Diagnostic::error("a block ends with its value")
                    .with_code("E1002")
                    .with_label(end, "expected an expression before `}`"),
            );
            return Err(());
        };
        if !ok {
            return Err(());
        }
        if lets.is_empty() {
            return Ok(body);
        }
        Ok(Expr {
            kind: ExprKind::Let(lets, Box::new(body)),
            span: self.from(start),
        })
    }

    fn block_item(&mut self) -> R<BlockItem> {
        if self.at_kw(Kw::Let) {
            let sp = self.bump().span;
            let b = self.let_bind()?;
            return Ok(BlockItem::Let(b, sp));
        }
        Ok(BlockItem::Expr(self.expr()?))
    }

    /// `[erased|lin|many] x [: A] = e` after `let`.
    fn let_bind(&mut self) -> R<LetBind> {
        self.legacy_mult()?;
        let mult = self.mult_word();
        // `let mut x = e` of other languages (`mut` alone is a name).
        if self.at_word("mut") && matches!(self.peek_at(1), Tok::LIdent(..) | Tok::Underscore) {
            let sp = self.bump().span;
            self.errs.push(
                Diagnostic::error("bindings are immutable in the v2 syntax")
                    .with_code("E1002")
                    .with_label(sp, "there is no `let mut`")
                    .with_help("write `let x = e;`, and bind a new name for a new value"),
            );
        }
        let name_span = self.span();
        let name = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                n
            }
            Tok::Kw(k) if !matches!(k, Kw::Borrow | Kw::BorrowIO) => {
                self.keyword_as_name(k, "a variable name")
            }
            _ => {
                self.error_here("a variable name");
                return Err(());
            }
        };
        let ty = if self.eat(&Tok::Colon) {
            Some(self.expr()?)
        } else if matches!(self.peek(), Tok::Op(q, n) if q.is_empty() && n == "::") {
            // `let y :: Int = x` of Haskell (FEAT-0306).
            let colons = self.span();
            let d = self.expected("`=`");
            self.bump();
            let ty = self.expr()?;
            let help = match self.rewrite(name_span.to(ty.span), &[(colons, ":")]) {
                Some(t) => format!("a type annotation has one `:`: `let {t} = …;`"),
                None => "a type annotation has one `:`: `let x : A = …;`".to_string(),
            };
            self.errs
                .push(d.with_help(help).with_suggestion(colons, ":"));
            Some(ty)
        } else {
            None
        };
        if !self.at(&Tok::Equals) {
            let mut d = self.expected("`=`");
            if ty.is_none() && self.starts_apat() {
                d = d.with_help(
                    "`let` binds a variable; write a local function as `let f = \\x => e;`",
                );
            }
            self.errs.push(d);
            return Err(());
        }
        self.bump();
        let rhs = self.expr()?;
        Ok(LetBind {
            mult,
            name,
            name_span,
            ty,
            args: Vec::new(),
            rhs,
        })
    }

    /// A statement of `do { … }`.
    fn stmt(&mut self) -> R<Stmt> {
        if let (Tok::LIdent(p, n), Tok::LArrow) = (self.peek().clone(), self.peek_at(1))
            && p.is_empty()
        {
            let sp = self.bump().span;
            self.bump();
            let e = self.expr()?;
            if self.at(&Tok::Question) {
                let q = self.bump().span;
                return Ok(Stmt::Try(Some((n, sp)), e, q));
            }
            return Ok(Stmt::Bind(n, sp, e));
        }
        if self.at_kw(Kw::Let) {
            self.bump();
            let b = self.let_bind()?;
            return Ok(Stmt::Let(vec![b]));
        }
        // `p <- e` with a pattern: tried, and undone when no `<-` follows.
        if self.starts_apat() {
            let save = self.save();
            if let Ok(p) = self.pat()
                && self.at(&Tok::LArrow)
            {
                self.bump();
                let e = self.expr()?;
                let mut alts = Vec::new();
                while self.eat(&Tok::Bar) {
                    let q = self.pat()?;
                    self.expect(&Tok::FatArrow, "`=>`")?;
                    let rhs = self.expr()?;
                    alts.push(Alt { pat: q, rhs });
                }
                return Ok(Stmt::BindPat(p, e, alts));
            }
            self.restore(save);
        }
        let e = self.expr()?;
        if self.at(&Tok::Question) {
            let q = self.bump().span;
            return Ok(Stmt::Try(None, e, q));
        }
        Ok(Stmt::Expr(e))
    }

    fn app(&mut self) -> R<Expr> {
        self.app_with(None)
    }

    fn app_with(&mut self, first: Option<Expr>) -> R<Expr> {
        let mut f = match first {
            Some(e) => e,
            None => self.atom()?,
        };
        let start = f.span;
        while self.starts_atom() {
            let a = self.atom()?;
            f = Expr {
                kind: ExprKind::App(Box::new(f), Box::new(a)),
                span: self.from(start),
            };
        }
        Ok(f)
    }

    fn starts_atom(&self) -> bool {
        matches!(
            self.peek(),
            Tok::LIdent(..)
                | Tok::UIdent(..)
                | Tok::Int(_)
                | Tok::Float(_)
                | Tok::Char(_)
                | Tok::Str(_)
                | Tok::Hole(_)
                | Tok::Underscore
                | Tok::LParen
                | Tok::LBracket
                | Tok::Kw(Kw::Refined)
        )
    }

    fn atom(&mut self) -> R<Expr> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::LIdent(m, n) => {
                self.bump();
                ExprKind::Var(QName { module: m, name: n })
            }
            Tok::UIdent(m, n) => {
                self.bump();
                if m.is_empty() && n == "Type" {
                    ExprKind::Type
                } else if m.is_empty() && n == "LType" {
                    ExprKind::LType
                } else {
                    ExprKind::Var(QName { module: m, name: n })
                }
            }
            Tok::Int(n) => {
                self.bump();
                ExprKind::Lit(Lit::Int(n))
            }
            Tok::Float(x) => {
                self.bump();
                ExprKind::Lit(Lit::Float(x))
            }
            Tok::Char(c) => {
                self.bump();
                ExprKind::Lit(Lit::Char(c))
            }
            Tok::Str(s) => {
                self.bump();
                ExprKind::Lit(Lit::Str(s))
            }
            Tok::Hole(h) => {
                self.bump();
                ExprKind::Hole(h)
            }
            Tok::Underscore => {
                self.bump();
                ExprKind::Wildcard
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if !self.at(&Tok::RBracket) {
                    items.push(self.expr()?);
                    while self.eat(&Tok::Comma) {
                        items.push(self.expr()?);
                    }
                }
                self.expect(&Tok::RBracket, "`]` or `,`")?;
                ExprKind::List(items)
            }
            Tok::Kw(Kw::Refined) => return self.refined(),
            Tok::LParen => return self.paren(),
            // `&x` and `&mut x` of Rust (FEAT-0306): read as `x`.
            Tok::Op(q, n)
                if q.is_empty() && (n == "&" || n == "&&") && (self.starts_atom_at(1)) =>
            {
                let d = self.expected("an expression");
                let amp = self.bump().span;
                if self.at_word("mut") && self.starts_atom_at(1) {
                    self.bump();
                }
                let drop = Span::new(amp.file, amp.start, self.span().start);
                let a = self.atom()?;
                let help = match self.quote(a.span) {
                    Some(x) => format!(
                        "values are passed as they are: `{x}`; to lend a value, `borrow {x} as b {{ … }}`"
                    ),
                    None => "values are passed as they are; to lend a value, `borrow x as b { … }`"
                        .to_string(),
                };
                self.errs.push(d.with_help(help).with_suggestion(drop, ""));
                return Ok(a);
            }
            // `!b` and `!f x` of other languages (FEAT-0306): read as
            // `not b` and `not (f x)` (`!` applies to the call).
            Tok::Op(q, n) if q.is_empty() && n == "!" && self.starts_atom_at(1) => {
                let d = self.expected("an expression");
                self.bump();
                let b = self.atom()?;
                let alone = !self.starts_atom();
                let a = self.app_with(Some(b))?;
                let end = Span::new(a.span.file, a.span.end, a.span.end);
                let (edits, template): (&[(Span, &str)], _) = if alone {
                    (&[(start, "not ")], "not b")
                } else {
                    (&[(start, "not ("), (end, ")")], "not (f x)")
                };
                let help = match self.rewrite(start.to(a.span), edits) {
                    Some(t) => format!("negation is `not`: `{t}`"),
                    None => format!("negation is `not`: `{template}`"),
                };
                let d = edits
                    .iter()
                    .fold(d.with_help(help), |d, (sp, by)| d.with_suggestion(*sp, *by));
                self.errs.push(d);
                let span = self.from(start);
                return Ok(Expr {
                    kind: ExprKind::App(Box::new(var("not".into(), start)), Box::new(a)),
                    span,
                });
            }
            // `|x| e` of Rust (FEAT-0306): read as `\x => e`.
            Tok::Bar if self.bar_lambda().is_some() => {
                let d = self.expected("an expression");
                let close = self.bar_lambda().unwrap_or(self.pos);
                self.bump();
                let mut bs = Vec::new();
                while self.pos < close {
                    if !self.eat(&Tok::Comma) {
                        bs.push(self.lam_binder()?);
                    }
                }
                let bar = self.bump().span;
                let body = self.expr()?;
                let span = self.from(start);
                let help = match self.rewrite(span, &[(start, "\\"), (bar, " =>")]) {
                    Some(t) => format!("a lambda is `\\x => e`: `{t}`"),
                    None => "a lambda is `\\x => e`".to_string(),
                };
                self.errs.push(
                    d.with_help(help)
                        .with_suggestion(start, "\\")
                        .with_suggestion(bar, " =>"),
                );
                return Ok(Expr {
                    kind: ExprKind::Lam(bs, Box::new(body)),
                    span,
                });
            }
            _ => {
                self.expr_error();
                return Err(());
            }
        };
        Ok(Expr {
            kind,
            span: self.from(start),
        })
    }

    /// At `|` of `|x, y| e`: the position of the closing `|`.
    fn bar_lambda(&self) -> Option<usize> {
        let mut k = self.pos + 1;
        let mut names = 0;
        loop {
            match &self.toks.get(k)?.tok {
                Tok::LIdent(q, _) if q.is_empty() => names += 1,
                Tok::Underscore => names += 1,
                Tok::Comma => {}
                Tok::Bar if names > 0 => return Some(k),
                _ => return None,
            }
            k += 1;
        }
    }

    /// `expected an expression`, with a hint for the legacy forms.
    fn expr_error(&mut self) {
        let mut d = self.expected("an expression");
        d = match self.peek() {
            Tok::Kw(Kw::Case) => d.with_help("the v2 syntax writes `match e { P => e; … }`"),
            Tok::Kw(Kw::Let) => d.with_help("`let` binds in a block: `{ let x = e; body }`"),
            Tok::Kw(Kw::Then | Kw::Of | Kw::In | Kw::Where) => d.with_help(
                "the v2 syntax has blocks `{ … }` instead of `then`, `of`, `in` and `where`",
            ),
            Tok::Kw(Kw::Erased | Kw::Lin | Kw::Many) => {
                d.with_help("a multiplicity comes before a parameter: `(lin x : A) -> B`")
            }
            Tok::Kw(Kw::Implicit) => d.with_help(
                "implicit parameters are written in brackets: `[implicit a : Type] -> B`",
            ),
            Tok::Kw(Kw::Fn) => d.with_help("a local function is a lambda: `\\x => e`"),
            Tok::Equals => {
                d.with_help("propositional equality is `===`; `=` only defines and binds")
            }
            _ => d,
        };
        self.errs.push(d);
    }

    /// `refined(x : A | p)`: the values of `A` that satisfy `p`.
    fn refined(&mut self) -> R<Expr> {
        let start = self.bump().span; // refined
        self.expect(&Tok::LParen, "`(`")?;
        let (x, xs) = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => (n, self.bump().span),
            _ => {
                self.error_here("a variable name");
                return Err(());
            }
        };
        self.expect(&Tok::Colon, "`:`")?;
        let dom = self.expr()?;
        self.expect(&Tok::Bar, "`|`")?;
        let pred = self.expr()?;
        self.expect(&Tok::RParen, "`)`")?;
        Ok(Expr {
            kind: ExprKind::Subset(x, xs, Box::new(dom), Box::new(pred)),
            span: self.from(start),
        })
    }

    fn paren(&mut self) -> R<Expr> {
        let start = self.bump().span; // (
        if self.eat(&Tok::RParen) {
            return Ok(Expr {
                kind: ExprKind::Unit,
                span: self.from(start),
            });
        }
        self.legacy_mult()?;
        // `(op)` and right sections `(op e)`.
        let is_neg = matches!(self.peek(), Tok::Op(p, n) if p.is_empty() && n == "-")
            && !matches!(self.peek_at(1), Tok::RParen);
        if !is_neg && let Tok::Op(m, n) = self.peek().clone() {
            let sp = self.bump().span;
            let o = OpRef {
                name: QName { module: m, name: n },
                span: sp,
                backtick: false,
            };
            if self.eat(&Tok::RParen) {
                return Ok(Expr {
                    kind: ExprKind::Var(o.name),
                    span: self.from(start),
                });
            }
            let e = self.opseq()?;
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::RightSection(o, Box::new(e)),
                span: self.from(start),
            });
        }
        if self.at(&Tok::Backtick) {
            let o = self.backtick_op()?;
            let e = self.opseq()?;
            self.expect(&Tok::RParen, "`)`")?;
            return Ok(Expr {
                kind: ExprKind::RightSection(o, Box::new(e)),
                span: self.from(start),
            });
        }
        let e = self.expr()?;
        match self.peek().clone() {
            Tok::RParen => {
                self.bump();
                // Keep the parentheses' span.
                Ok(Expr {
                    kind: e.kind,
                    span: self.from(start),
                })
            }
            Tok::Comma => {
                let mut items = vec![e];
                while self.eat(&Tok::Comma) {
                    items.push(self.expr()?);
                }
                self.expect(&Tok::RParen, "`)` or `,`")?;
                Ok(Expr {
                    kind: ExprKind::Tuple(items),
                    span: self.from(start),
                })
            }
            Tok::Colon => {
                self.bump();
                let ty = self.expr()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::Ann(Box::new(e), Box::new(ty)),
                    span: self.from(start),
                })
            }
            Tok::Op(m, n) => {
                let sp = self.bump().span;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::LeftSection(
                        Box::new(e),
                        OpRef {
                            name: QName { module: m, name: n },
                            span: sp,
                            backtick: false,
                        },
                    ),
                    span: self.from(start),
                })
            }
            Tok::Backtick => {
                let o = self.backtick_op()?;
                self.expect(&Tok::RParen, "`)`")?;
                Ok(Expr {
                    kind: ExprKind::LeftSection(Box::new(e), o),
                    span: self.from(start),
                })
            }
            _ => {
                self.error_here("`)`");
                Err(())
            }
        }
    }

    // ---- patterns ----

    fn starts_apat(&self) -> bool {
        match self.peek() {
            Tok::LIdent(p, _) => p.is_empty(),
            Tok::UIdent(..)
            | Tok::Underscore
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Char(_)
            | Tok::Str(_)
            | Tok::LParen
            | Tok::LBracket => true,
            Tok::Op(p, n) => {
                p.is_empty() && n == "-" && matches!(self.peek_at(1), Tok::Int(_) | Tok::Float(_))
            }
            _ => false,
        }
    }

    /// The token `k` ahead starts an atomic pattern.
    fn starts_apat_at(&self, k: usize) -> bool {
        match self.peek_at(k) {
            Tok::LIdent(p, _) => p.is_empty(),
            Tok::UIdent(..)
            | Tok::Underscore
            | Tok::Int(_)
            | Tok::Float(_)
            | Tok::Char(_)
            | Tok::Str(_)
            | Tok::LParen
            | Tok::LBracket => true,
            _ => false,
        }
    }

    fn pat(&mut self) -> R<Pat> {
        self.enter()?;
        let r = self.pat_inner();
        self.leave();
        r
    }

    /// A constructor operator in a pattern: `::`, `` `Cons` ``.
    fn at_con_op(&self) -> bool {
        match self.peek() {
            Tok::Op(_, n) => n.starts_with(':'),
            Tok::Backtick => matches!(self.peek_at(1), Tok::UIdent(..)),
            _ => false,
        }
    }

    fn pat_inner(&mut self) -> R<Pat> {
        let start = self.span();
        let first = self.con_app_pat()?;
        if !self.at_con_op() {
            return Ok(first);
        }
        let mut pats = vec![first];
        let mut ops = Vec::new();
        while self.at_con_op() {
            ops.push(match self.peek().clone() {
                Tok::Op(m, n) => OpRef {
                    name: QName { module: m, name: n },
                    span: self.bump().span,
                    backtick: false,
                },
                _ => self.backtick_op()?,
            });
            pats.push(self.con_app_pat()?);
        }
        Ok(Pat {
            kind: PatKind::OpSeq(pats, ops),
            span: self.from(start),
        })
    }

    fn con_app_pat(&mut self) -> R<Pat> {
        let start = self.span();
        if let Tok::UIdent(m, n) = self.peek().clone() {
            self.bump();
            let mut args = Vec::new();
            while self.starts_apat() {
                args.push(self.apat()?);
            }
            return Ok(Pat {
                kind: PatKind::Con(QName { module: m, name: n }, args),
                span: self.from(start),
            });
        }
        self.apat()
    }

    fn apat(&mut self) -> R<Pat> {
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::LIdent(p, n) if p.is_empty() => {
                self.bump();
                PatKind::Var(n)
            }
            Tok::Underscore => {
                self.bump();
                PatKind::Wild
            }
            Tok::UIdent(m, n) => {
                self.bump();
                PatKind::Con(QName { module: m, name: n }, Vec::new())
            }
            Tok::Int(n) => {
                self.bump();
                PatKind::Lit(Lit::Int(n), false)
            }
            Tok::Float(x) => {
                self.bump();
                PatKind::Lit(Lit::Float(x), false)
            }
            Tok::Char(c) => {
                self.bump();
                PatKind::Lit(Lit::Char(c), false)
            }
            Tok::Str(s) => {
                self.bump();
                PatKind::Lit(Lit::Str(s), false)
            }
            Tok::Op(p, n) if p.is_empty() && n == "-" => {
                self.bump();
                match self.peek().clone() {
                    Tok::Int(k) => {
                        self.bump();
                        PatKind::Lit(Lit::Int(k), true)
                    }
                    Tok::Float(x) => {
                        self.bump();
                        PatKind::Lit(Lit::Float(-x), false)
                    }
                    _ => {
                        self.error_here("a number");
                        return Err(());
                    }
                }
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    PatKind::Unit
                } else {
                    let p = self.pat()?;
                    if self.at(&Tok::Comma) {
                        let mut items = vec![p];
                        while self.eat(&Tok::Comma) {
                            items.push(self.pat()?);
                        }
                        self.expect(&Tok::RParen, "`)` or `,`")?;
                        PatKind::Tuple(items)
                    } else {
                        self.expect(&Tok::RParen, "`)`")?;
                        p.kind
                    }
                }
            }
            Tok::LBracket => {
                self.bump();
                let mut items = Vec::new();
                if !self.at(&Tok::RBracket) {
                    items.push(self.pat()?);
                    while self.eat(&Tok::Comma) {
                        items.push(self.pat()?);
                    }
                }
                self.expect(&Tok::RBracket, "`]` or `,`")?;
                PatKind::List(items)
            }
            _ => {
                self.error_here("a pattern");
                return Err(());
            }
        };
        Ok(Pat {
            kind,
            span: self.from(start),
        })
    }
}
