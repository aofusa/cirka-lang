//! Constructed product results (FEAT-0065, 06-ir.md §1.7, ADR-049).
//!
//! A top-level function whose every return builds the single constructor
//! of a product type (a tuple, `Ur`, a record) is split into a worker that
//! returns the fields as an *unboxed tuple* `UTup<n>` and a wrapper that
//! rebuilds the value:
//!
//! ```text
//! f    = λx̄. … (Tuple2 u (Ur (I# n))) … f ȳ …
//! ==>
//! f$c  = λx̄. … (UTup2 u n) … f$c ȳ …
//! f    = λx̄. case f$c x̄ of UTup2 a b -> Tuple2 a (Ur (I# b))
//! ```
//!
//! The wrapper is inlined at the call sites, where the rebuilt constructor
//! meets the `case` that takes it apart: nothing is allocated. Fields that
//! every return builds with a known constructor are flattened (the `Ur` and
//! `I#` above). The shapes of mutually recursive functions are a greatest
//! fixed point: a tail call of another such function contributes its shape.
//!
//! The first iteration (BUG-0255) judges each shape on what is known so
//! far: a call of a function whose shape is not known yet is skipped, and
//! a shape not worth a worker becomes a plain leaf. A function can then
//! rise from a leaf once a later function's shape is known, and in a cycle
//! of three or more tail calls such a leaf can circle forever (`f` builds
//! only `Nothing` and calls `g`, `g` calls `h`, `h` calls `f`, and `g` and
//! `h` build `Just`). When the first iteration has not settled after
//! [`Limits::free`] rounds, a second one starts again from "anything"
//! with a monotone step: each new shape is met with the old one, and
//! shapes not worth a worker stay as they are until the end. That step is
//! monotone, and the meet makes the shapes a semilattice: a shape only
//! goes down, and it is the meet of the returns along the tail calls
//! that reach it. From "anything", the iteration then settles in about
//! as many rounds as the longest path of tail calls plus two (the height
//! of a shape is no bound: a wide record has many fields).
//!
//! Both iterations are cheap by construction (BUG-0255: the selfhost has
//! about 200 candidates). A round walks only the functions whose callees'
//! shapes changed since their last walk (a function's shape depends only
//! on its own returns and the shapes of the functions it calls in return
//! position), so it computes the same shapes as a walk of all of them.
//! What is bounded is the walks of each function, not the rounds
//! ([`Limits`]): a function is walked again only after one of its callees
//! changed, so a long chain of tail calls takes many rounds but few walks
//! of each function. A function whose budget is spent while it still has
//! to be walked again gets no worker, which is always sound; the functions
//! returning its calls lose theirs in `keep_wanted`. The work is bounded
//! for any program: at most `16 + 8c` walks of each function with `c`
//! candidates called in return position, and one scan of the bindings per
//! round, with no more rounds than walks. It is not linear in the worst
//! case: a function that returns the calls of `n` functions settling one
//! after another is walked about `n` times over a body of size `n`.
//!
//! A function whose every return builds a constructor of one *sum* type
//! (FEAT-1008) returns the index of the constructor and the leaves of
//! every constructor it builds, zeros for those of the others:
//!
//! ```text
//! f    = λx̄. … Nothing … (Just (I# n)) … f ȳ …
//! ==>
//! f$c  = λx̄. … (UTup2 0 0) … (UTup2 1 n) … f$c ȳ …
//! f    = λx̄. case f$c x̄ of UTup2 t a -> case t of 0 -> Nothing; _ -> Just (I# a)
//! ```
//!
//! A single leaf is returned as it is when it is unboxed or evaluated at
//! every return (FEAT-0081), and otherwise in `UTup1`: a function must not
//! return a thunk, but the fields of an unboxed tuple may be thunks (as
//! the leaves of several are). A leaf is evaluated when it is a value (a
//! literal, a constructor, a lambda) or a variable known to be evaluated
//! (a strict `let`, a case binder, a strict or unboxed field, a parameter
//! every call passes evaluated); returned as it is, the callers know it
//! too. The box of an IO result (`Lazy x`, BUG-0048) is the common case:
//! the worker returns `x` (from a strict primitive) or `UTup1 x` (`return
//! (f y)`), and the box goes away where the inlined wrapper meets the bind
//! that takes it apart.
//!
//! At a call site that takes the result apart, case-of-case meets the
//! constructors of the inlined wrapper: `toInt` (a loop ending in `Just`
//! or `Nothing`) allocates neither the `Just` nor the `I#`. The leaves of
//! a sum must be cheap in every return (atoms or primitive operations on
//! them): returning them evaluates nothing a lazy field would have left
//! unevaluated. A boxed leaf (FEAT-1012: `Reply out rest | Bad` of two
//! strings) is returned as is; the returns of the other constructors give
//! it the static empty string, cast to its type, which nothing reads and
//! whose `dup` and `drop` do nothing. Its type must not be linear (a cast
//! cannot make a linear value).
//!
//! `UTup<n>` has no runtime representation. Core Lint ([`check_placement`])
//! only allows it to be built in the return position of a top-level
//! function body and taken apart by a `case` on a saturated call; MIR
//! returns its fields as the function's multiple results. A `case` may
//! also take apart the tuples that branches return (a join,
//! [`crate::join`], FEAT-1009): MIR passes them to a join block.

use crate::expr::*;
use crate::opt::walk;
use crate::ty::*;
use crate::ww::split_fun;
use std::collections::{HashMap, HashSet};

/// Constructors nested deeper than this are not flattened.
const MAX_DEPTH: usize = 3;

/// The bounds of the shape iteration (BUG-0255): the walks of each
/// function, `free` (or `cap`) plus `per_callee` for each candidate it
/// calls in return position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Walks of a function in the first iteration, whose step may let a
    /// shape rise. Programs it settles within them keep the plans they
    /// always had.
    pub free: usize,
    /// Walks of a function in the monotone iteration that follows when
    /// the first one has not settled.
    pub cap: usize,
    /// More walks for each candidate the function calls in return
    /// position.
    pub per_callee: usize,
}

impl Default for Limits {
    /// A function is walked once, then again only after a callee changed.
    /// A callee changes a few times (from unknown to a shape, a rise from
    /// a leaf, a fall), so a function with `c` callees needs about
    /// `1 + 3c` walks; `8 + 4c` leaves a margin (12 for one callee). The
    /// work is at most `16 + 8c` walks of each function: bounded for any
    /// program, though not linear in the worst case (the module comment).
    fn default() -> Limits {
        Limits {
            free: 8,
            cap: 8,
            per_callee: 4,
        }
    }
}

/// What the shape iteration did (BUG-0255).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    /// Rounds of the first iteration (that walked a function).
    pub free: usize,
    /// Rounds of the monotone iteration (0 when the first one settled).
    pub monotone: usize,
    /// Whether a function spent its walks in the monotone iteration.
    pub capped: bool,
    /// The candidates that spent their walks unsettled, given no worker.
    pub fell_back: usize,
    /// The return positions walked, in both iterations.
    pub walked: usize,
}

/// At most this many results.
const MAX_LEAVES: usize = 8;

/// The name of the unboxed tuple type (and constructor) with `n` fields.
pub fn utup_name(n: usize) -> String {
    format!("UTup{n}")
}

/// Whether `c` names an unboxed tuple type or constructor.
pub fn is_utup(c: &str) -> bool {
    c.strip_prefix("UTup")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Declares `UTup<n>` in `p` (once).
pub(crate) fn ensure_utup(p: &mut Program, n: usize) -> String {
    let name = utup_name(n);
    if p.data(&name).is_none() {
        let params: Vec<(TyVar, Kind)> = (0..n)
            .map(|i| (TyVar::fresh(&format!("t{i}")), Kind::Type))
            .collect();
        let fields = params.iter().map(|(v, _)| Type::Var(v.clone())).collect();
        p.datas.push(DataDecl {
            name: name.clone(),
            params,
            linear: false,
            ctors: vec![CtorDecl {
                name: name.clone(),
                fields,
                strict: vec![false; n],
            }],
            newtype: false,
        });
    }
    name
}

/// The result type of a top-level function type after its arguments.
fn result_of(t: &Type) -> &Type {
    let mut t = t;
    loop {
        match t {
            Type::Forall(_, _, b) | Type::Fun(_, _, b) => t = b,
            _ => return t,
        }
    }
}

/// Whether a function of type `t` returns an unboxed tuple.
pub(crate) fn returns_utup(t: &Type) -> bool {
    matches!(result_of(t), Type::Con(c, _) if is_utup(c))
}

/// The globals returning an unboxed tuple.
pub(crate) fn utup_functions(p: &Program) -> HashSet<String> {
    p.binds
        .iter()
        .filter(|b| matches!(result_of(&b.ty), Type::Con(c, _) if is_utup(c)))
        .map(|b| b.name.clone())
        .collect()
}

/// Core Lint's placement rule for unboxed tuples (06-ir.md §1.7), in a
/// program that declares them: `fs` are its [`utup_functions`].
pub(crate) fn check_placement(fs: &HashSet<String>, b: &TopBind) -> Result<(), String> {
    let (_, _, body) = split_fun(&b.expr);
    place(body, true, fs)
}

fn utup_type(t: &Type) -> bool {
    matches!(t, Type::Con(c, _) if is_utup(c))
}

fn call_head(e: &Expr) -> Option<&str> {
    let (mut h, _) = e.collect_args();
    while let Expr::TyApp(x, _) = h {
        h = x;
    }
    match h {
        Expr::Global(g) => Some(g),
        _ => None,
    }
}

/// A binder of an unboxed tuple: never allowed (a tuple is not a value).
fn no_tuple(b: &Binder) -> Result<(), String> {
    if utup_type(&b.ty) {
        Err(format!("`{}` binds an unboxed tuple", b.id.name))
    } else {
        Ok(())
    }
}

/// The scrutinee `s` of a case with binder `cb` and alternatives `alts`.
/// When the case takes an unboxed tuple apart, `s` builds one (see
/// [`tuple`]) and the binder is not used.
fn scrutinee(s: &Expr, cb: &Binder, alts: &[Alt], fs: &HashSet<String>) -> Result<(), String> {
    let takes_apart = alts
        .iter()
        .any(|a| matches!(&a.con, AltCon::Con(c, _) if is_utup(c)));
    if !(takes_apart || utup_type(&cb.ty)) {
        return place(s, false, fs);
    }
    tuple(s, fs)?;
    let mut used = false;
    for a in alts {
        walk(&a.rhs, &mut |x| {
            used |= matches!(x, Expr::Var(v) if v.id == cb.id.id);
        });
    }
    if used {
        return Err("the binder of an unboxed tuple is used".into());
    }
    Ok(())
}

/// An unboxed tuple that a case takes apart, after bindings (strictify
/// evaluates arguments first): a saturated call of a function returning
/// one, or branches whose returns are such tuples (a join, FEAT-1009):
/// the tuple itself, such a call, a panic, or more branches.
fn tuple(e: &Expr, fs: &HashSet<String>) -> Result<(), String> {
    let mut e = e;
    while let Expr::Let(Bind::NonRec(b, r), body) | Expr::LetStrict(b, r, body) = e {
        no_tuple(b)?;
        place(r, false, fs)?;
        e = body;
    }
    match e {
        Expr::Con(c, _, args) if is_utup(c) => args.iter().try_for_each(|a| place(a, false, fs)),
        Expr::Panic(..) => Ok(()),
        Expr::Case(s, cb, _, alts) => {
            scrutinee(s, cb, alts, fs)?;
            alts.iter().try_for_each(|a| {
                if let AltCon::Con(_, bs) = &a.con {
                    bs.iter().try_for_each(no_tuple)?;
                }
                tuple(&a.rhs, fs)
            })
        }
        _ if call_head(e).is_some_and(|g| fs.contains(g)) => {
            let (_, args) = e.collect_args();
            args.iter().try_for_each(|a| place(a, false, fs))
        }
        _ => Err("an unboxed tuple taken apart from something else than a call or branches".into()),
    }
}

fn place(e: &Expr, tail: bool, fs: &HashSet<String>) -> Result<(), String> {
    let no = no_tuple;
    match e {
        Expr::Con(c, _, args) => {
            if is_utup(c) && !tail {
                return Err(format!("`{c}` built outside a return position"));
            }
            args.iter().try_for_each(|a| place(a, false, fs))
        }
        Expr::Case(s, cb, _, alts) => {
            scrutinee(s, cb, alts, fs)?;
            alts.iter().try_for_each(|a| {
                if let AltCon::Con(_, bs) = &a.con {
                    bs.iter().try_for_each(no)?;
                }
                place(&a.rhs, tail, fs)
            })
        }
        Expr::Let(Bind::NonRec(b, r), body) | Expr::LetStrict(b, r, body) => {
            no(b)?;
            place(r, false, fs)?;
            place(body, tail, fs)
        }
        Expr::Let(Bind::Rec(bs), body) => {
            for (b, r) in bs {
                no(b)?;
                place(r, false, fs)?;
            }
            place(body, tail, fs)
        }
        Expr::Lam(b, body) => {
            no(b)?;
            place(body, false, fs)
        }
        Expr::App(..) => {
            if !tail && call_head(e).is_some_and(|g| fs.contains(g)) {
                return Err(format!(
                    "the unboxed tuple returned by `{}` is not taken apart",
                    call_head(e).unwrap_or("")
                ));
            }
            let (h, args) = e.collect_args();
            if call_head(e).is_none() {
                place(h, false, fs)?;
            }
            args.iter().try_for_each(|a| place(a, false, fs))
        }
        Expr::Global(g) => {
            if fs.contains(g.as_str()) && !tail {
                return Err(format!(
                    "`{g}` (returning an unboxed tuple) used as a value"
                ));
            }
            Ok(())
        }
        Expr::TyApp(x, _) => place(x, tail, fs),
        Expr::TyLam(_, _, x) | Expr::Cast(x, _) => place(x, false, fs),
        Expr::Prim(_, _, a) | Expr::Extern(_, a) => a.iter().try_for_each(|x| place(x, false, fs)),
        Expr::Var(_) | Expr::Lit(_) | Expr::Panic(..) => Ok(()),
    }
}

// ---- shapes ----

/// What every return of a function builds.
#[derive(Clone, Debug)]
enum Shape {
    /// Returned as is; whether it is evaluated at every return (the result
    /// of the function itself is; a lazy field may be a thunk).
    Leaf(Type, bool),
    /// The constructor `k` (of type `ty`, type arguments `ts`) with these
    /// fields.
    Con {
        k: String,
        ts: Vec<Type>,
        ty: Type,
        fields: Vec<Shape>,
    },
    /// One of the constructors of the sum type `ty` (type arguments `ts`),
    /// in declaration order, with the shapes of its fields, or `None` for
    /// one that no return builds (FEAT-1008). Only at the top. Its results
    /// are the index of the constructor (`Int#`), then the leaves of each
    /// constructor built, in order.
    Sum {
        ts: Vec<Type>,
        ty: Type,
        alts: Vec<(String, Option<Vec<Shape>>)>,
    },
}

impl Shape {
    fn ty(&self) -> &Type {
        match self {
            Shape::Leaf(t, _) | Shape::Con { ty: t, .. } | Shape::Sum { ty: t, .. } => t,
        }
    }

    /// Whether the value is evaluated at every return: a constructor is.
    fn evaluated(&self) -> bool {
        match self {
            Shape::Leaf(_, e) => *e,
            Shape::Con { .. } | Shape::Sum { .. } => true,
        }
    }

    /// Whether the worker returns the leaves in an unboxed tuple: unless
    /// there is a single one, unboxed or evaluated at every return.
    fn tupled(&self) -> bool {
        let mut ls = Vec::new();
        self.leaves(&mut ls);
        if ls.len() != 1 {
            return true;
        }
        let mut vs = Vec::new();
        self.leaf_values(&mut vs);
        !(ls[0].is_unboxed() || vs[0])
    }

    /// Whether each leaf (in the order of [`Shape::leaves`]) is evaluated.
    fn leaf_values(&self, out: &mut Vec<bool>) {
        match self {
            Shape::Leaf(_, e) => out.push(*e),
            Shape::Con { fields, .. } => fields.iter().for_each(|f| f.leaf_values(out)),
            Shape::Sum { alts, .. } => {
                out.push(true);
                for f in alts.iter().filter_map(|(_, fs)| fs.as_ref()).flatten() {
                    f.leaf_values(out);
                }
            }
        }
    }

    fn leaves(&self, out: &mut Vec<Type>) {
        match self {
            Shape::Leaf(t, _) => out.push(t.clone()),
            Shape::Con { fields, .. } => fields.iter().for_each(|f| f.leaves(out)),
            Shape::Sum { alts, .. } => {
                out.push(Type::int());
                for f in alts.iter().filter_map(|(_, fs)| fs.as_ref()).flatten() {
                    f.leaves(out);
                }
            }
        }
    }

    fn same(&self, o: &Shape) -> bool {
        match (self, o) {
            (Shape::Leaf(a, x), Shape::Leaf(b, y)) => a.alpha_eq(b) && x == y,
            (
                Shape::Con {
                    k: k1, fields: f1, ..
                },
                Shape::Con {
                    k: k2, fields: f2, ..
                },
            ) => k1 == k2 && same_fields(f1, f2),
            (Shape::Sum { alts: a1, .. }, Shape::Sum { alts: a2, .. }) => {
                a1.len() == a2.len()
                    && a1.iter().zip(a2).all(|((k1, f1), (k2, f2))| {
                        k1 == k2
                            && match (f1, f2) {
                                (None, None) => true,
                                (Some(x), Some(y)) => same_fields(x, y),
                                _ => false,
                            }
                    })
            }
            _ => false,
        }
    }

    /// The most precise shape below both.
    fn meet(self, o: &Shape) -> Shape {
        match (self, o) {
            (
                Shape::Con { k, ts, ty, fields },
                Shape::Con {
                    k: k2, fields: f2, ..
                },
            ) if &k == k2 && fields.len() == f2.len() => Shape::Con {
                k,
                ts,
                ty,
                fields: fields.into_iter().zip(f2).map(|(a, b)| a.meet(b)).collect(),
            },
            // The constructors either builds. One that both build must
            // have fields of the same shapes: a meet of the fields could
            // leave a boxed leaf in one function where another flattens
            // it, and a tail call between two sum workers passes the
            // leaves of a constructor both build as they are (`resum`).
            (Shape::Sum { ts, ty, alts }, Shape::Sum { alts: a2, .. })
                if alts.len() == a2.len()
                    && alts.iter().zip(a2).all(|((k1, f1), (k2, f2))| {
                        k1 == k2
                            && match (f1, f2) {
                                (Some(x), Some(y)) => same_fields(x, y),
                                _ => true,
                            }
                    }) =>
            {
                Shape::Sum {
                    ts,
                    ty,
                    alts: alts
                        .into_iter()
                        .zip(a2)
                        .map(|((k, f1), (_, f2))| (k, f1.or_else(|| f2.clone())))
                        .collect(),
                }
            }
            (s, o) => {
                let ev = s.evaluated() && o.evaluated();
                Shape::Leaf(s.ty().clone(), ev)
            }
        }
    }
}

fn same_fields(f1: &[Shape], f2: &[Shape]) -> bool {
    f1.len() == f2.len() && f1.iter().zip(f2).all(|(a, b)| a.same(b))
}

/// The number of leaves of the fields `fs`.
fn field_leaves(fs: &[Shape]) -> Vec<Type> {
    let mut out = Vec::new();
    fs.iter().for_each(|f| f.leaves(&mut out));
    out
}

/// A value of type `t` for the leaves of the constructors a return of a
/// sum does not build: zero of an unboxed type, and for a boxed type
/// (FEAT-1012) the static empty string, cast to `t`. Nothing reads it (the
/// wrapper builds the constructor of the index only), and as a static
/// object its `dup` and `drop` do nothing.
fn zero(t: &Type) -> Expr {
    match t {
        Type::Con(c, _) if c == UNIT => Expr::Lit(Lit::Unit),
        Type::Con(c, _) if c == DOUBLE => Expr::Lit(Lit::Double(0.0)),
        t if t.is_unboxed() => Expr::Lit(Lit::Int(0)),
        t if t.alpha_eq(&Type::bytes()) => Expr::Lit(Lit::Str(Vec::new())),
        t => Expr::Cast(Box::new(Expr::Lit(Lit::Str(Vec::new()))), t.clone()),
    }
}

/// The single constructor of the product type `t`, its type arguments and
/// field types.
fn product(p: &Program, t: &Type) -> Option<(String, Vec<Type>, Vec<Type>)> {
    let Type::Con(d, args) = t else { return None };
    if is_utup(d) {
        return None;
    }
    let d = p.data(d)?;
    if d.newtype || d.linear || d.ctors.len() != 1 || d.params.len() != args.len() {
        return None;
    }
    let s: Vec<(TyVar, Type)> = d
        .params
        .iter()
        .map(|x| x.0.clone())
        .zip(args.iter().cloned())
        .collect();
    let k = &d.ctors[0];
    Some((
        k.name.clone(),
        args.clone(),
        k.fields.iter().map(|f| f.subst_all(&s)).collect(),
    ))
}

/// The constructors (two or more) of the sum type `t`, its type arguments
/// and the field types of each constructor.
type SumType = (Vec<Type>, Vec<(String, Vec<Type>)>);

fn sum_type(p: &Program, t: &Type) -> Option<SumType> {
    let Type::Con(d, args) = t else { return None };
    if is_utup(d) {
        return None;
    }
    let d = p.data(d)?;
    if d.newtype || d.linear || d.ctors.len() < 2 || d.params.len() != args.len() {
        return None;
    }
    let s: Vec<(TyVar, Type)> = d
        .params
        .iter()
        .map(|x| x.0.clone())
        .zip(args.iter().cloned())
        .collect();
    Some((
        args.clone(),
        d.ctors
            .iter()
            .map(|k| {
                (
                    k.name.clone(),
                    k.fields.iter().map(|f| f.subst_all(&s)).collect(),
                )
            })
            .collect(),
    ))
}

/// Variables bound (with multiplicity ω) to a constructor application.
type Env = HashMap<u32, Expr>;

fn resolve<'a>(e: &'a Expr, env: &'a Env) -> &'a Expr {
    match e {
        Expr::Var(v) => env.get(&v.id).unwrap_or(e),
        e => e,
    }
}

/// Evaluating `e` terminates without effects and costs little: an atom,
/// or a primitive operation on such.
fn cheap(e: &Expr) -> bool {
    match e {
        Expr::Var(_) | Expr::Lit(_) => true,
        Expr::Prim(op, _, a) => !op.effectful() && a.iter().all(cheap),
        _ => false,
    }
}

/// Whether the leaves of `e` (of shape `s`) are [`cheap`]: returning them
/// evaluates nothing that a lazy field would have left unevaluated.
fn cheap_leaves(s: &Shape, e: &Expr, env: &Env) -> bool {
    match s {
        Shape::Leaf(..) => cheap(e),
        Shape::Con { fields, .. } => match resolve(e, env) {
            Expr::Con(_, _, args) => fields
                .iter()
                .zip(args)
                .all(|(f, a)| cheap_leaves(f, a, env)),
            _ => false,
        },
        Shape::Sum { .. } => false,
    }
}

/// The shape of the value `e` of type `t`; `ev` holds the variables known
/// to be evaluated.
fn shape_of(
    s: &crate::ww::Spec<'_>,
    e: &Expr,
    env: &Env,
    ev: &HashSet<u32>,
    t: &Type,
    depth: usize,
) -> Shape {
    let p = s.p;
    // A constructor of a sum type (FEAT-1008), at the top only, with
    // cheap leaves.
    if depth == 0
        && let Some((ts, ctors)) = sum_type(p, t)
        && let Expr::Con(c, _, args) = resolve(e, env)
        && let Some(i) = ctors.iter().position(|(k, _)| k == c)
        && args.len() == ctors[i].1.len()
    {
        let fields: Vec<Shape> = args
            .iter()
            .zip(&ctors[i].1)
            .map(|(a, ft)| shape_of(s, a, env, ev, ft, depth + 1))
            .collect();
        if !fields
            .iter()
            .zip(args)
            .all(|(f, a)| cheap_leaves(f, a, env))
        {
            return Shape::Leaf(t.clone(), true);
        }
        let mut fields = Some(fields);
        return Shape::Sum {
            ts,
            ty: t.clone(),
            alts: ctors
                .into_iter()
                .enumerate()
                .map(|(j, (k, _))| (k, if j == i { fields.take() } else { None }))
                .collect(),
        };
    }
    if depth < MAX_DEPTH
        && let Some((k, ts, fts)) = product(p, t)
        && let Expr::Con(c, _, args) = resolve(e, env)
        && *c == k
        && args.len() == fts.len()
    {
        return Shape::Con {
            k,
            ts,
            ty: t.clone(),
            fields: args
                .iter()
                .zip(&fts)
                .map(|(a, ft)| shape_of(s, a, env, ev, ft, depth + 1))
                .collect(),
        };
    }
    // A result of the function is evaluated; a field when it is a value.
    let value = depth == 0 || t.is_unboxed() || crate::ww::value_through_casts(&s.values, e, ev);
    Shape::Leaf(t.clone(), value)
}

/// A function that may return a product.
struct Cand {
    tvs: Vec<(TyVar, Kind)>,
    params: Vec<Binder>,
    res: Type,
}

/// A saturated call `g @ts args` of a candidate in return position, made
/// in `me`. A polymorphic `g` only when it is `me` at its own type
/// variables (the shapes are in terms of them).
fn cand_call<'a>(e: &'a Expr, me: &str, cands: &HashMap<String, Cand>) -> Option<&'a str> {
    let g = call_head(e)?;
    let c = cands.get(g)?;
    let (mut h, args) = e.collect_args();
    if args.len() != c.params.len() {
        return None;
    }
    let mut ts = Vec::new();
    while let Expr::TyApp(x, t) = h {
        ts.push(t);
        h = x;
    }
    ts.reverse();
    let own = g == me
        && ts.len() == c.tvs.len()
        && ts
            .iter()
            .zip(&c.tvs)
            .all(|(t, (v, _))| matches!(t, Type::Var(w) if w == v));
    (c.tvs.is_empty() || own).then_some(g)
}

/// Whether `x` is a call of a candidate whose result type is `t`.
fn same_result_call(x: &Expr, t: &Type, me: &str, cands: &HashMap<String, Cand>) -> bool {
    cand_call(x, me, cands).is_some_and(|g| cands[g].tvs.is_empty() && cands[g].res.alpha_eq(t))
}

/// The walk over the returns of a candidate `me` (result type `res`).
struct Rets<'a> {
    spec: &'a crate::ww::Spec<'a>,
    me: &'a str,
    res: &'a Type,
    cands: &'a HashMap<String, Cand>,
    shapes: &'a HashMap<String, Option<Shape>>,
    /// The return positions walked (BUG-0255).
    walked: std::cell::Cell<usize>,
}

impl Rets<'_> {
    /// Meets the shapes of the returns of `e` into `acc`; `ev` holds the
    /// variables known to be evaluated (binders are unique: no scopes),
    /// as [`crate::ww::whnf_results`] finds them.
    fn returns(&self, e: &Expr, env: &mut Env, ev: &mut HashSet<u32>, acc: &mut Option<Shape>) {
        self.walked.set(self.walked.get() + 1);
        let meet = |s: Shape, acc: &mut Option<Shape>| {
            *acc = Some(match acc.take() {
                None => s,
                Some(a) => a.meet(&s),
            });
        };
        match e {
            Expr::Let(Bind::NonRec(b, r), body) => {
                if b.mult == Mult::Many && matches!(&**r, Expr::Con(..)) {
                    env.insert(b.id.id, (**r).clone());
                }
                // Lowered as a value in a lazy position, not a thunk.
                if (crate::ww::is_value(&self.spec.values, r, ev) && !matches!(&**r, Expr::Lam(..)))
                    || b.ty.is_unboxed()
                {
                    ev.insert(b.id.id);
                }
                self.returns(body, env, ev, acc);
            }
            Expr::LetStrict(b, r, body) => {
                if b.mult == Mult::Many && matches!(&**r, Expr::Con(..)) {
                    env.insert(b.id.id, (**r).clone());
                }
                ev.insert(b.id.id);
                self.returns(body, env, ev, acc);
            }
            Expr::Let(Bind::Rec(_), body) => self.returns(body, env, ev, acc),
            Expr::Case(_, cb, _, alts) => {
                ev.insert(cb.id.id);
                for a in alts {
                    if let AltCon::Con(c, fs) = &a.con {
                        if is_utup(c) {
                            ev.extend(fs.iter().filter(|f| f.ty.is_unboxed()).map(|f| f.id.id));
                        } else {
                            let values = self.spec.evaluated_binders(c, fs);
                            ev.extend(values.into_iter().map(|f| f.id.id));
                        }
                    }
                    self.returns(&a.rhs, env, ev, acc);
                }
            }
            Expr::Panic(..) => {}
            // A call cast to its own result type (left by the state-token
            // workers, `io.rs`) is the call.
            Expr::Cast(x, t) if same_result_call(x, t, self.me, self.cands) => {
                self.returns(x, env, ev, acc)
            }
            e => match cand_call(e, self.me, self.cands) {
                Some(g) => {
                    if let Some(Some(s)) = self.shapes.get(g) {
                        meet(s.clone(), acc);
                    }
                }
                None => meet(shape_of(self.spec, e, env, ev, self.res, 0), acc),
            },
        }
    }
}

/// Whether a shape is worth a worker: a constructor with a few results
/// (a single boxed one in `UTup1` unless it is evaluated at every return,
/// FEAT-0081).
///
/// A sum (FEAT-1008): at least one leaf besides the index. Its boxed
/// leaves (FEAT-1012) must not be linear: the returns of the other
/// constructors give them a cast of the static empty string ([`zero`]).
///
/// The linearity of every type in the shape must be known (BUG-0255,
/// [`linear_known`]): the worker and the wrapper choose multiplicities by
/// it.
fn acceptable(p: &Program, tvs: &[(TyVar, Kind)], s: &Shape) -> bool {
    let mut ls = Vec::new();
    s.leaves(&mut ls);
    let ok = match s {
        Shape::Leaf(..) => false,
        Shape::Con { .. } => match ls.len() {
            0 => false,
            n => n <= MAX_LEAVES,
        },
        Shape::Sum { .. } => {
            ls.len() > 1
                && ls.len() <= MAX_LEAVES
                && ls.iter().all(|t| t.is_unboxed() || !linear(p, t, tvs))
        }
    };
    ok && linearity_known(p, tvs, s)
}

/// Whether [`linear_known`] answers for every type in `s`.
fn linearity_known(p: &Program, tvs: &[(TyVar, Kind)], s: &Shape) -> bool {
    match s {
        Shape::Leaf(t, _) => linear_known(p, t, tvs).is_some(),
        Shape::Con { ty, fields, .. } => {
            linear_known(p, ty, tvs).is_some() && fields.iter().all(|f| linearity_known(p, tvs, f))
        }
        Shape::Sum { alts, .. } => alts
            .iter()
            .filter_map(|(_, fs)| fs.as_ref())
            .flatten()
            .all(|f| linearity_known(p, tvs, f)),
    }
}

/// Whether `s` is a sum with a boxed leaf (FEAT-1012).
fn boxed_sum(s: &Shape) -> bool {
    let mut ls = Vec::new();
    s.leaves(&mut ls);
    matches!(s, Shape::Sum { .. }) && ls.iter().any(|t| !t.is_unboxed())
}

/// Drops the plans of sums with a boxed leaf whose results no `case` takes
/// apart (FEAT-1012). Their wrapper would only rebuild the value where it
/// is stored or passed on (`make`, which builds a tree), so the allocation
/// moves to the caller and the results add work. A function is wanted
/// when a `case` with constructor alternatives scrutinizes a saturated
/// call of it, directly or through a variable bound to the call, or when a
/// wanted function returns its call. The plans that remain are closed
/// under the calls in return position: the worker of one calls the
/// workers of the others.
fn keep_wanted(p: &Program, plans: &mut HashMap<String, Shape>, cands: &HashMap<String, Cand>) {
    let index = bind_index(p);
    let calls = |f: &str| -> Vec<String> {
        index
            .get(f)
            .map_or_else(Vec::new, |b| return_calls(b, cands))
    };
    if plans.values().any(boxed_sum) {
        // The candidate a saturated call `e` (under casts) makes.
        let callee = |e: &Expr| -> Option<String> {
            let mut e = e;
            while let Expr::Cast(x, _) = e {
                e = x;
            }
            let g = call_head(e)?;
            let c = cands.get(g)?;
            (e.collect_args().1.len() == c.params.len()).then(|| g.to_string())
        };
        // Binders are unique: no scoping is needed.
        let mut bound: HashMap<u32, String> = HashMap::new();
        for b in &p.binds {
            walk(&b.expr, &mut |e| {
                if let Expr::Let(Bind::NonRec(x, r), _) | Expr::LetStrict(x, r, _) = e
                    && let Some(g) = callee(r)
                {
                    bound.insert(x.id.id, g);
                }
            });
        }
        let mut wanted: HashSet<String> = HashSet::new();
        for b in &p.binds {
            walk(&b.expr, &mut |e| {
                let Expr::Case(s, _, _, alts) = e else {
                    return;
                };
                if !alts.iter().any(|a| matches!(a.con, AltCon::Con(..))) {
                    return;
                }
                let mut s = &**s;
                while let Expr::Cast(x, _) = s {
                    s = x;
                }
                let g = match s {
                    Expr::Var(x) => bound.get(&x.id).cloned(),
                    s => callee(s),
                };
                wanted.extend(g);
            });
        }
        // A function enters `work` only when it enters `wanted`: at most
        // once each.
        let mut work: Vec<String> = wanted.iter().cloned().collect();
        while let Some(f) = work.pop() {
            for g in calls(f.as_str()) {
                if wanted.insert(g.clone()) {
                    work.push(g);
                }
            }
        }
        plans.retain(|f, s| !boxed_sum(s) || wanted.contains(f));
    }
    // The greatest set of plans closed under the calls in return position,
    // with a worklist (BUG-0255): a plan is removed once, and its removal
    // looks at its callers once.
    let out: HashMap<String, Vec<String>> = plans
        .keys()
        .map(|f| (f.clone(), calls(f.as_str())))
        .collect();
    let mut callers: HashMap<&str, Vec<&str>> = HashMap::new();
    for (f, gs) in &out {
        for g in gs {
            callers.entry(g.as_str()).or_default().push(f.as_str());
        }
    }
    let mut work: Vec<String> = out
        .iter()
        .filter(|(_, gs)| gs.iter().any(|g| !plans.contains_key(g)))
        .map(|(f, _)| f.clone())
        .collect();
    while let Some(f) = work.pop() {
        if plans.remove(&f).is_none() {
            continue;
        }
        for c in callers.get(f.as_str()).into_iter().flatten() {
            if plans.contains_key(*c) {
                work.push(c.to_string());
            }
        }
    }
}

/// The top-level bindings by name.
fn bind_index(p: &Program) -> HashMap<&str, &TopBind> {
    p.binds.iter().map(|b| (b.name.as_str(), b)).collect()
}

/// The candidates that the function `b` calls in return position.
fn return_calls(b: &TopBind, cands: &HashMap<String, Cand>) -> Vec<String> {
    fn go(e: &Expr, me: &str, cands: &HashMap<String, Cand>, out: &mut Vec<String>) {
        match e {
            Expr::Let(_, body) | Expr::LetStrict(_, _, body) => go(body, me, cands, out),
            Expr::Case(_, _, _, alts) => alts.iter().for_each(|a| go(&a.rhs, me, cands, out)),
            Expr::Cast(x, t) if same_result_call(x, t, me, cands) => go(x, me, cands, out),
            e => {
                if let Some(g) = cand_call(e, me, cands) {
                    out.push(g.to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    let (_, _, body) = split_fun(&b.expr);
    go(body, &b.name, cands, &mut out);
    out
}

/// One run of the shape iteration from "anything" (`None`).
struct Run {
    shapes: HashMap<String, Option<Shape>>,
    rounds: usize,
    /// Whether no function spent its walks.
    settled: bool,
    /// The functions that had to be walked again with their walks spent:
    /// their shapes may not be final.
    unsettled: Vec<String>,
    /// The return positions walked.
    walked: usize,
}

/// The shapes of the candidates, a greatest fixed point (see the module
/// documentation, BUG-0255). The first step (`monotone` false) judges each
/// shape on what is known so far and makes one not worth a worker a leaf;
/// it may let a shape rise. The monotone step meets the new shape with the
/// old one and leaves acceptability to the end, so every change lowers a
/// shape.
///
/// A round goes through the functions in program order, as a walk of all
/// of them would, but walks only the dirty ones: those not walked yet and
/// the callers (in return position, `callers`) of a function that changed
/// since their last walk. A clean function would get the shape it has.
/// A function is walked at most `budget` times; one that is dirty with
/// its walks spent keeps its shape and is unsettled.
fn iterate(
    p: &Program,
    cands: &HashMap<String, Cand>,
    spec: &crate::ww::Spec<'_>,
    params: &HashMap<String, Vec<bool>>,
    callers: &HashMap<String, HashSet<String>>,
    budget: &HashMap<String, usize>,
    monotone: bool,
) -> Run {
    let mut shapes: HashMap<String, Option<Shape>> =
        cands.keys().map(|k| (k.clone(), None)).collect();
    let mut dirty: HashSet<String> = cands.keys().cloned().collect();
    let mut walks: HashMap<String, usize> = HashMap::new();
    let mut spent: HashSet<String> = HashSet::new();
    let mut rounds = 0;
    let mut walked = 0;
    // Every round walks a function or empties `dirty`, and the walks are
    // bounded: the loop ends.
    while !dirty.is_empty() {
        let mut any = false;
        for b in &p.binds {
            let Some(c) = cands.get(&b.name) else {
                continue;
            };
            if !dirty.remove(&b.name) {
                continue;
            }
            let w = walks.entry(b.name.clone()).or_insert(0);
            if *w >= budget.get(&b.name).copied().unwrap_or(0) {
                spent.insert(b.name.clone());
                continue;
            }
            *w += 1;
            any = true;
            let (_, xs, body) = split_fun(&b.expr);
            // The parameters that every call passes evaluated. The facts
            // count the parameters through every `Λ` (`ww::value_params`,
            // BUG-0339), of which those of `split_fun` are the first.
            let pv = params.get(&b.name).filter(|v| v.len() >= xs.len());
            let mut ev: HashSet<u32> = xs
                .iter()
                .enumerate()
                .filter(|(i, x)| x.ty.is_unboxed() || pv.is_some_and(|v| v[*i]))
                .map(|(_, x)| x.id.id)
                .collect();
            let mut acc = None;
            let walk = Rets {
                spec,
                me: &b.name,
                res: &c.res,
                cands,
                shapes: &shapes,
                walked: std::cell::Cell::new(0),
            };
            walk.returns(body, &mut Env::new(), &mut ev, &mut acc);
            walked += walk.walked.get();
            let old = &shapes[&b.name];
            let new = if monotone {
                match (old, acc) {
                    (Some(o), Some(s)) => Some(o.clone().meet(&s)),
                    // Only divergence and calls of functions not known
                    // yet: the meet with "anything".
                    (Some(o), None) => Some(o.clone()),
                    (None, s) => s,
                }
            } else {
                match acc {
                    Some(s) if acceptable(p, &c.tvs, &s) => Some(s),
                    Some(_) => Some(Shape::Leaf(c.res.clone(), true)),
                    // Only divergence and calls of functions not known yet.
                    None => None,
                }
            };
            let same = match (old, &new) {
                (None, None) => true,
                (Some(a), Some(b)) => a.same(b),
                _ => false,
            };
            if !same {
                shapes.insert(b.name.clone(), new);
                if let Some(cs) = callers.get(&b.name) {
                    dirty.extend(cs.iter().cloned());
                }
            }
        }
        if any {
            rounds += 1;
        }
    }
    Run {
        shapes,
        rounds,
        settled: spent.is_empty(),
        unsettled: spent.into_iter().collect(),
        walked,
    }
}

/// Splits the functions with constructed product results; returns how many.
pub fn product_results(p: &mut Program, next: &mut u32) -> usize {
    product_results_counted(p, next).0
}

/// [`product_results`], also reporting the rounds of the shape iteration.
pub fn product_results_counted(p: &mut Program, next: &mut u32) -> (usize, Rounds) {
    product_results_limited(p, next, None)
}

/// [`product_results`] with the bounds of the shape iteration (`None`:
/// the [`Limits::default`] caps), also reporting its rounds.
pub fn product_results_limited(
    p: &mut Program,
    next: &mut u32,
    limits: Option<Limits>,
) -> (usize, Rounds) {
    let mut rounds = Rounds::default();
    let mut cands = HashMap::new();
    for b in &p.binds {
        // Workers already split, and wrappers (they only call a worker).
        if b.name == "main" || b.name.ends_with("$c") || p.bind(&format!("{}$w", b.name)).is_some()
        {
            continue;
        }
        let (tvs, xs, _) = split_fun(&b.expr);
        if xs.is_empty() {
            continue;
        }
        // The result type in terms of the `Λ`-bound variables.
        let mut ty = b.ty.clone();
        let mut k = 0;
        while let Type::Forall(v, _, t) = ty {
            ty = match tvs.get(k) {
                Some((w, _)) => t.subst(&v, &Type::Var(w.clone())),
                None => *t,
            };
            k += 1;
        }
        if k != tvs.len() {
            continue;
        }
        let mut res = ty;
        let mut ok = true;
        for _ in 0..xs.len() {
            match res {
                Type::Fun(_, _, r) => res = *r,
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || (product(p, &res).is_none() && sum_type(p, &res).is_none()) {
            continue;
        }
        cands.insert(
            b.name.clone(),
            Cand {
                tvs,
                params: xs,
                res,
            },
        );
    }
    if cands.is_empty() {
        return (0, rounds);
    }
    // Answers of `linear_known` are kept for this call only.
    LINEAR.with(|c| c.borrow_mut().clear());
    let _clear = ClearLinear;
    // Greatest fixed point: start from "anything" (None) and weaken.
    let lim = limits.unwrap_or_default();
    let spec = crate::ww::Spec::new(p);
    let params = crate::ww::whnf_params(p);
    // The shape of `f` depends on the shapes of the candidates it calls in
    // return position: those calls make `f` their caller.
    let mut callers: HashMap<String, HashSet<String>> = HashMap::new();
    let mut callees: HashMap<String, usize> = HashMap::new();
    for b in &p.binds {
        if !cands.contains_key(&b.name) {
            continue;
        }
        let gs: HashSet<String> = return_calls(b, &cands).into_iter().collect();
        callees.insert(b.name.clone(), gs.len());
        for g in gs {
            callers.entry(g).or_default().insert(b.name.clone());
        }
    }
    let budget = |base: usize| -> HashMap<String, usize> {
        callees
            .iter()
            .map(|(f, n)| (f.clone(), base + lim.per_callee * n))
            .collect()
    };
    let first = iterate(
        p,
        &cands,
        &spec,
        &params,
        &callers,
        &budget(lim.free),
        false,
    );
    rounds.free = first.rounds;
    rounds.walked = first.walked;
    let run = if first.settled {
        first
    } else {
        // The first step is not monotone (BUG-0255): start again with the
        // monotone one.
        let run = iterate(p, &cands, &spec, &params, &callers, &budget(lim.cap), true);
        rounds.monotone = run.rounds;
        rounds.walked += run.walked;
        run
    };
    let mut shapes = run.shapes;
    if !run.settled {
        // The safe answer for the shapes that may not be final: no worker.
        // The functions returning their calls lose theirs in `keep_wanted`.
        rounds.capped = true;
        rounds.fell_back = run.unsettled.len();
        for f in run.unsettled {
            shapes.insert(f, None);
        }
    }
    let mut plans: HashMap<String, Shape> = shapes
        .into_iter()
        .filter_map(|(f, s)| {
            let tvs = &cands[&f].tvs;
            s.filter(|s| acceptable(p, tvs, s)).map(|s| (f, s))
        })
        .collect();
    keep_wanted(p, &mut plans, &cands);

    if plans.is_empty() {
        return (0, rounds);
    }
    let mut workers = HashMap::new();
    let names: HashSet<String> = p.binds.iter().map(|b| b.name.clone()).collect();
    for f in plans.keys() {
        let mut w = format!("{f}$c");
        let mut i = 1;
        while names.contains(&w) {
            i += 1;
            w = format!("{f}$c{i}");
        }
        workers.insert(f.clone(), w);
    }
    let mut n = 0;
    let mut i = 0;
    while i < p.binds.len() {
        let name = p.binds[i].name.clone();
        let Some(shape) = plans.get(&name) else {
            i += 1;
            continue;
        };
        let c = &cands[&name];
        let mut lts = Vec::new();
        shape.leaves(&mut lts);
        let wres = if !shape.tupled() {
            lts[0].clone()
        } else {
            let u = ensure_utup(p, lts.len());
            Type::Con(u, lts.clone())
        };
        let (_, _, body) = split_fun(&p.binds[i].expr);
        let body = body.clone();
        let t = Tr {
            p,
            plans: &plans,
            workers: &workers,
            cands: &cands,
            me: &name,
            shape,
            wres: &wres,
        };
        let wbody = t.expr(body, &mut Env::new(), next);
        let worker = workers[&name].clone();
        let wty = fun_type(&c.tvs, &c.params, &wres);
        let wexpr = abstract_fun(&c.tvs, &c.params, wbody);
        // Wrapper: call the worker and rebuild the value.
        let ps: Vec<Binder> = c
            .params
            .iter()
            .map(|x| {
                let b = Binder::new(Id::new(x.id.name.clone(), *next), x.mult, x.ty.clone());
                *next += 1;
                b
            })
            .collect();
        let mut call = Expr::Global(worker.clone());
        for (v, _) in &c.tvs {
            call = Expr::TyApp(Box::new(call), Type::Var(v.clone()));
        }
        let call = Expr::app(call, ps.iter().map(|b| Expr::var(&b.id)));
        let lbs: Vec<Binder> = lts
            .iter()
            .map(|t| {
                let m = if linear(p, t, &c.tvs) {
                    Mult::One
                } else {
                    Mult::Many
                };
                let b = Binder::new(Id::new("r", *next), m, t.clone());
                *next += 1;
                b
            })
            .collect();
        let rebuilt = match shape {
            Shape::Sum { .. } => rebuild_sum(p, &c.tvs, shape, &lbs, &c.res, next),
            _ => {
                let mut it = lbs.iter().map(|b| Expr::var(&b.id));
                build_bound(p, &c.tvs, shape, &mut it, next)
            }
        };
        let wrap = if !shape.tupled() {
            Expr::LetStrict(lbs[0].clone(), Box::new(call), Box::new(rebuilt))
        } else {
            let cb = Binder::new(Id::new("u", *next), Mult::Many, wres.clone());
            *next += 1;
            Expr::Case(
                Box::new(call),
                cb,
                c.res.clone(),
                vec![Alt {
                    con: AltCon::Con(utup_name(lbs.len()), lbs),
                    rhs: rebuilt,
                }],
            )
        };
        let span = p.binds[i].span;
        p.binds[i].expr = abstract_fun(&c.tvs, &ps, wrap);
        p.binds.insert(
            i + 1,
            TopBind {
                name: worker,
                ty: wty,
                expr: wexpr,
                span,
            },
        );
        n += 1;
        i += 2;
    }
    (n, rounds)
}

/// Whether values of type `t` are linear (kind `LType`), "linear" when
/// that is not known ([`linear_known`], the sound side: no worker for it).
fn linear(p: &Program, t: &Type, tvs: &[(TyVar, Kind)]) -> bool {
    linear_known(p, t, tvs).unwrap_or(true)
}

/// The most steps of one search of [`linear_counted`] (BUG-0255).
pub(crate) const LINEAR_STEPS: usize = 100_000;

thread_local! {
    /// The answers of [`linear_known`] during one [`product_results`]:
    /// the shape iteration asks for the same types at every walk.
    static LINEAR: std::cell::RefCell<HashMap<String, Option<bool>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Clears [`LINEAR`] when [`product_results_limited`] returns.
struct ClearLinear;

impl Drop for ClearLinear {
    fn drop(&mut self) {
        LINEAR.with(|c| c.borrow_mut().clear());
    }
}

/// Whether values of type `t` are linear, or `None` when the search ran
/// out of steps ([`linear_counted`]); remembered for the current call of
/// [`product_results`].
fn linear_known(p: &Program, t: &Type, tvs: &[(TyVar, Kind)]) -> Option<bool> {
    // `Debug` keeps the identities of type variables.
    let key = format!("{tvs:?} {t:?}");
    if let Some(r) = LINEAR.with(|c| c.borrow().get(&key).copied()) {
        return r;
    }
    let r = linear_counted(p, t, tvs, 0, &mut 0);
    LINEAR.with(|c| c.borrow_mut().insert(key, r));
    r
}

/// Whether values of type `t` are linear (kind `LType`): a type variable of
/// kind `LType`, or a data type that is linear or has a field of a linear
/// type, at most 8 fields deep; `None` after [`LINEAR_STEPS`] steps,
/// adding to `steps` the types it looks at (BUG-0255).
///
/// The search remembers the types it found not linear and how deep: a
/// type met again as deep or deeper has no more fields left to look at,
/// so it is not searched again. Without that, a recursive type with many
/// fields (the selfhost's `Expr`, about 50 fields over its constructors)
/// was searched along every path of 8 fields, about 50^8 steps, and the
/// CPR stage never ended. With it, each type is searched at most once per
/// depth, and the answer is the same. A nested type (`N a` with a field
/// `N (Pair a a)`) meets a new type on every path, hence the step bound.
pub(crate) fn linear_counted(
    p: &Program,
    t: &Type,
    tvs: &[(TyVar, Kind)],
    depth: usize,
    steps: &mut usize,
) -> Option<bool> {
    // The types found not linear, by their full form, at the least depth
    // searched.
    let mut not: HashMap<String, usize> = HashMap::new();
    linear_at(p, t, tvs, depth, &mut not, steps)
}

fn linear_at(
    p: &Program,
    t: &Type,
    tvs: &[(TyVar, Kind)],
    depth: usize,
    not: &mut HashMap<String, usize>,
    steps: &mut usize,
) -> Option<bool> {
    *steps += 1;
    if *steps > LINEAR_STEPS {
        return None;
    }
    if depth > 8 {
        return Some(false);
    }
    match t {
        Type::Var(v) => Some(tvs.iter().any(|(w, k)| w == v && *k == Kind::LType)),
        Type::Con(c, args) => {
            let Some(d) = p.data(c) else {
                return Some(false);
            };
            if d.linear {
                return Some(true);
            }
            let key = format!("{t:?}");
            if not.get(&key).is_some_and(|&at| at <= depth) {
                return Some(false);
            }
            let s: Vec<(TyVar, Type)> = d
                .params
                .iter()
                .map(|x| x.0.clone())
                .zip(args.iter().cloned())
                .collect();
            for f in d.ctors.iter().flat_map(|k| &k.fields) {
                if linear_at(p, &f.subst_all(&s), tvs, depth + 1, not, steps)? {
                    return Some(true);
                }
            }
            not.insert(key, depth);
            Some(false)
        }
        _ => Some(false),
    }
}

/// The value of shape `s` rebuilt from its leaves, with every inner
/// constructor bound by a `let!` first: each constructor is applied to
/// atoms, so the simplifier knows it where the wrapper is inlined.
fn build_bound(
    p: &Program,
    tvs: &[(TyVar, Kind)],
    s: &Shape,
    leaves: &mut impl Iterator<Item = Expr>,
    next: &mut u32,
) -> Expr {
    let mut binds = Vec::new();
    let e = atoms(p, tvs, s, leaves, next, &mut binds, true);
    binds.into_iter().rev().fold(e, |body, (b, r)| {
        Expr::LetStrict(b, Box::new(r), Box::new(body))
    })
}

fn atoms(
    p: &Program,
    tvs: &[(TyVar, Kind)],
    s: &Shape,
    leaves: &mut impl Iterator<Item = Expr>,
    next: &mut u32,
    binds: &mut Vec<(Binder, Expr)>,
    top: bool,
) -> Expr {
    match s {
        Shape::Leaf(..) => leaves.next().expect("one leaf per result"),
        Shape::Con { k, ts, ty, fields } => {
            let args = fields
                .iter()
                .map(|f| atoms(p, tvs, f, leaves, next, binds, false))
                .collect();
            let e = Expr::Con(k.clone(), ts.clone(), args);
            if top {
                return e;
            }
            let m = if linear(p, ty, tvs) {
                Mult::One
            } else {
                Mult::Many
            };
            let b = Binder::new(Id::new("v", *next), m, ty.clone());
            *next += 1;
            binds.push((b.clone(), e));
            Expr::var(&b.id)
        }
        Shape::Sum { .. } => unreachable!("a sum is rebuilt by `rebuild_sum`"),
    }
}

/// The value of the sum shape `s` (of type `res`) rebuilt from the binders
/// of its leaves: a case on the index of the constructor (the first leaf)
/// that builds the constructor from its own leaves.
fn rebuild_sum(
    p: &Program,
    tvs: &[(TyVar, Kind)],
    s: &Shape,
    lbs: &[Binder],
    res: &Type,
    next: &mut u32,
) -> Expr {
    let Shape::Sum { ts, alts, .. } = s else {
        unreachable!("a sum shape")
    };
    let mut rest = lbs[1..].iter();
    let mut built = Vec::new();
    for (i, (k, fs)) in alts.iter().enumerate() {
        let Some(fs) = fs else { continue };
        let n = field_leaves(fs).len();
        let mut mine = rest.by_ref().take(n).map(|b| Expr::var(&b.id));
        let con = Shape::Con {
            k: k.clone(),
            ts: ts.clone(),
            ty: res.clone(),
            fields: fs.clone(),
        };
        built.push((i, build_bound(p, tvs, &con, &mut mine, next)));
    }
    let last = built.len() - 1;
    let alts = built
        .into_iter()
        .enumerate()
        .map(|(n, (i, rhs))| Alt {
            con: if n == last {
                AltCon::Default
            } else {
                AltCon::Int(i as i64)
            },
            rhs,
        })
        .collect();
    let tb = Binder::new(Id::new("t", *next), Mult::Many, Type::int());
    *next += 1;
    Expr::Case(Box::new(Expr::var(&lbs[0].id)), tb, res.clone(), alts)
}

/// The value of shape `s` rebuilt from its leaves.
fn build(s: &Shape, leaves: &mut impl Iterator<Item = Expr>) -> Expr {
    match s {
        Shape::Leaf(..) => leaves.next().expect("one leaf per result"),
        Shape::Con { k, ts, fields, .. } => Expr::Con(
            k.clone(),
            ts.clone(),
            fields.iter().map(|f| build(f, leaves)).collect(),
        ),
        Shape::Sum { .. } => unreachable!("a sum is only at the top"),
    }
}

/// The leaves of the value `e` (of shape at least `s`).
fn leaves_of(s: &Shape, e: Expr, env: &Env, out: &mut Vec<Expr>) {
    match s {
        Shape::Leaf(..) => out.push(e),
        Shape::Sum { alts, .. } => {
            let e = match e {
                Expr::Var(v) if env.contains_key(&v.id) => env[&v.id].clone(),
                e => e,
            };
            let Expr::Con(c, _, args) = e else {
                unreachable!("shape analysis found a constructor here")
            };
            let i = alts
                .iter()
                .position(|(k, _)| *k == c)
                .expect("a constructor of the shape");
            out.push(Expr::Lit(Lit::Int(i as i64)));
            let mut args = Some(args);
            for (j, (_, fs)) in alts.iter().enumerate() {
                let Some(fs) = fs else { continue };
                if j == i {
                    for (f, a) in fs.iter().zip(args.take().unwrap_or_default()) {
                        leaves_of(f, a, env, out);
                    }
                } else {
                    out.extend(field_leaves(fs).iter().map(zero));
                }
            }
        }
        Shape::Con { fields, .. } => {
            let e = match e {
                Expr::Var(v) if env.contains_key(&v.id) => env[&v.id].clone(),
                e => e,
            };
            let Expr::Con(_, _, args) = e else {
                unreachable!("shape analysis found a constructor here")
            };
            for (f, a) in fields.iter().zip(args) {
                leaves_of(f, a, env, out);
            }
        }
    }
}

/// Rewrites the returns of a worker body.
struct Tr<'a> {
    p: &'a Program,
    plans: &'a HashMap<String, Shape>,
    workers: &'a HashMap<String, String>,
    cands: &'a HashMap<String, Cand>,
    me: &'a str,
    shape: &'a Shape,
    wres: &'a Type,
}

impl Tr<'_> {
    /// The results of the call of another sum worker (shape `gs`, the
    /// constructors `ga`) as ours (`ma`): the same index, its leaves for
    /// the constructors it builds (theirs are the same shapes: the meet of
    /// two sums keeps a constructor both build only with the same fields),
    /// zeros for the others.
    fn resum(
        &self,
        call: Expr,
        gs: &Shape,
        ga: &[(String, Option<Vec<Shape>>)],
        ma: &[(String, Option<Vec<Shape>>)],
        next: &mut u32,
    ) -> Expr {
        let mut gl = Vec::new();
        gs.leaves(&mut gl);
        let gbs: Vec<Binder> = gl
            .iter()
            .map(|t| {
                let b = Binder::new(Id::new("r", *next), Mult::Many, t.clone());
                *next += 1;
                b
            })
            .collect();
        let mut out = vec![Expr::var(&gbs[0].id)];
        let mut gi = 1;
        for ((_, mf), (_, gf)) in ma.iter().zip(ga) {
            let gn = gf.as_deref().map_or(0, |fs| field_leaves(fs).len());
            if let Some(mf) = mf {
                let mts = field_leaves(mf);
                if gf.is_some() {
                    debug_assert_eq!(gn, mts.len(), "the same shape where both build");
                    out.extend(gbs[gi..gi + gn].iter().map(|b| Expr::var(&b.id)));
                } else {
                    out.extend(mts.iter().map(zero));
                }
            }
            gi += gn;
        }
        let rhs = self.ret(out);
        let gt = Type::Con(utup_name(gl.len()), gl);
        let cb = Binder::new(Id::new("u", *next), Mult::Many, gt);
        *next += 1;
        Expr::Case(
            Box::new(call),
            cb,
            self.wres.clone(),
            vec![Alt {
                con: AltCon::Con(utup_name(gbs.len()), gbs),
                rhs,
            }],
        )
    }

    fn ret(&self, leaves: Vec<Expr>) -> Expr {
        if !self.shape.tupled() {
            return leaves.into_iter().next().unwrap();
        }
        let ts = match self.wres {
            Type::Con(_, ts) => ts.clone(),
            _ => unreachable!(),
        };
        Expr::Con(utup_name(leaves.len()), ts, leaves)
    }

    fn expr(&self, e: Expr, env: &mut Env, next: &mut u32) -> Expr {
        match e {
            Expr::Let(Bind::NonRec(b, r), body) => {
                if b.mult == Mult::Many && matches!(&*r, Expr::Con(..)) {
                    env.insert(b.id.id, (*r).clone());
                }
                Expr::Let(Bind::NonRec(b, r), Box::new(self.expr(*body, env, next)))
            }
            Expr::LetStrict(b, r, body) => {
                if b.mult == Mult::Many && matches!(&*r, Expr::Con(..)) {
                    env.insert(b.id.id, (*r).clone());
                }
                Expr::LetStrict(b, r, Box::new(self.expr(*body, env, next)))
            }
            Expr::Let(bs, body) => Expr::Let(bs, Box::new(self.expr(*body, env, next))),
            Expr::Case(s, cb, _, alts) => Expr::Case(
                s,
                cb,
                self.wres.clone(),
                alts.into_iter()
                    .map(|a| Alt {
                        con: a.con,
                        rhs: self.expr(a.rhs, env, next),
                    })
                    .collect(),
            ),
            Expr::Panic(m, _) => Expr::Panic(m, self.wres.clone()),
            Expr::Cast(x, t) if same_result_call(&x, &t, self.me, self.cands) => {
                self.expr(*x, env, next)
            }
            e => {
                let Some(g) = cand_call(&e, self.me, self.cands).map(str::to_string) else {
                    let mut out = Vec::new();
                    leaves_of(self.shape, e, env, &mut out);
                    return self.ret(out);
                };
                let gs = &self.plans[&g];
                let call = retarget(e, &self.workers[&g]);
                if gs.same(self.shape) {
                    return call;
                }
                if let (Shape::Sum { alts: ga, .. }, Shape::Sum { alts: ma, .. }) = (gs, self.shape)
                {
                    return self.resum(call, gs, ga, ma, next);
                }
                // Another shape: take its results apart, rebuild the value
                // and return the leaves of ours.
                let mut gl = Vec::new();
                gs.leaves(&mut gl);
                let gbs: Vec<Binder> = gl
                    .iter()
                    .map(|t| {
                        let m = if linear(self.p, t, &self.cands[self.me].tvs) {
                            Mult::One
                        } else {
                            Mult::Many
                        };
                        let b = Binder::new(Id::new("r", *next), m, t.clone());
                        *next += 1;
                        b
                    })
                    .collect();
                let mut it = gbs.iter().map(|b| Expr::var(&b.id));
                let value = build(gs, &mut it);
                let mut out = Vec::new();
                leaves_of(self.shape, value, env, &mut out);
                let rhs = self.ret(out);
                if !gs.tupled() {
                    Expr::LetStrict(gbs[0].clone(), Box::new(call), Box::new(rhs))
                } else {
                    let gt = Type::Con(utup_name(gl.len()), gl);
                    let cb = Binder::new(Id::new("u", *next), Mult::Many, gt);
                    *next += 1;
                    Expr::Case(
                        Box::new(call),
                        cb,
                        self.wres.clone(),
                        vec![Alt {
                            con: AltCon::Con(utup_name(gbs.len()), gbs),
                            rhs,
                        }],
                    )
                }
            }
        }
    }
}

/// `g @ts args` with `g` replaced by `w`.
fn retarget(e: Expr, w: &str) -> Expr {
    match e {
        Expr::App(f, a) => Expr::App(Box::new(retarget(*f, w)), a),
        Expr::TyApp(f, t) => Expr::TyApp(Box::new(retarget(*f, w)), t),
        Expr::Global(_) => Expr::Global(w.to_string()),
        e => e,
    }
}

fn fun_type(tvs: &[(TyVar, Kind)], xs: &[Binder], res: &Type) -> Type {
    let t = xs
        .iter()
        .rev()
        .fold(res.clone(), |r, x| Type::fun(x.mult, x.ty.clone(), r));
    tvs.iter().rev().fold(t, |t, (v, k)| {
        Type::Forall(v.clone(), k.clone(), Box::new(t))
    })
}

fn abstract_fun(tvs: &[(TyVar, Kind)], xs: &[Binder], body: Expr) -> Expr {
    let e = xs
        .iter()
        .rev()
        .fold(body, |b, x| Expr::Lam(x.clone(), Box::new(b)));
    tvs.iter().rev().fold(e, |b, (v, k)| {
        Expr::TyLam(v.clone(), k.clone(), Box::new(b))
    })
}
