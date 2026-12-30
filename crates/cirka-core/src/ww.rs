//! Worker/wrapper transformation with unboxing (FEAT-0041, 06-ir.md §1.3).
//!
//! A *box type* is a data type with a single constructor whose single
//! field is strict and unboxed (`Int = I# !Int#`, `Float = F# !Double#`).
//! For a top-level function `f = Λas. λx₁..xₙ. body` the pass
//!
//! - unboxes every parameter of a box type in which `f` is strict
//!   (evaluating `f`'s body to WHNF certainly evaluates the parameter, so
//!   evaluating it before the call does not change the meaning), and
//! - unboxes the result when it is of a box type and every return of the
//!   body builds the box (constructed product result), and
//!
//! splits `f` into a worker `f$w` over the unboxed values and a small
//! wrapper `f`, which the simplifier inlines at call sites:
//!
//! ```text
//! f   = Λas. λx₁..xₙ. case xᵢ of K uᵢ -> K (f$w @as .. uᵢ ..)
//! f$w = Λas. λ.. uᵢ .. . let xᵢ = K uᵢ in ⟦body⟧
//! ```
//!
//! where `⟦body⟧` replaces each return `K e` by `e` (and calls of `f`
//! itself in return position by calls of the worker). The strictness
//! analysis is a greatest fixed point over all top-level functions.
//!
//! A parameter in which `f` is not strict is unboxed too when every call
//! of `f` passes a value whose evaluation is free of effects and failure
//! (FEAT-0056, [`evaluated_params`]): evaluating it before the call then
//! cannot change the meaning either. This covers call-by-value frontends
//! (CirkaLang) and loops whose accumulators are only used on some paths.
//!
//! A parameter or result whose type is a newtype of a box type is unboxed
//! the same way, through a `cast` (FEAT-0061: a newtype costs nothing).
//!
//! A parameter that the body only passes to its own position in self-calls
//! (or does not use) is *absent*: the worker does without it (FEAT-0061: the
//! token of a borrow). This also applies to functions with linear
//! parameters, which are otherwise left alone.
//!
//! A parameter of a *product type* (one constructor, not linear, not a
//! newtype: a record such as a loop's accumulator or a string view) is
//! unboxed into its fields the same way when, besides being strict, every
//! use of it is the scrutinee of a `case` or its own position in a
//! self-call: the worker then never needs the box again (no reboxing), and
//! the `case`s meet the rebuilt constructor (FEAT-0079).

use crate::expr::*;
use crate::ty::*;
use std::collections::{HashMap, HashSet};

/// The strictness of an expression: the variables certainly evaluated
/// when the expression is evaluated to WHNF; `None` when it diverges.
pub(crate) type Strict = Option<HashSet<u32>>;

fn union(a: Strict, b: Strict) -> Strict {
    match (a, b) {
        (Some(mut x), Some(y)) => {
            x.extend(y);
            Some(x)
        }
        _ => None,
    }
}

fn inter(a: Strict, b: Strict) -> Strict {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.intersection(&y).copied().collect()),
        (None, s) | (s, None) => s,
    }
}

fn without(s: Strict, xs: &[u32]) -> Strict {
    s.map(|mut s| {
        for x in xs {
            s.remove(x);
        }
        s
    })
}

/// The parameters of a top-level function: type variables and value
/// binders of its leading `Λ`s and `λ`s, and the body.
pub(crate) fn split_fun(e: &Expr) -> (Vec<(TyVar, Kind)>, Vec<Binder>, &Expr) {
    let mut tvs = Vec::new();
    let mut e = e;
    while let Expr::TyLam(v, k, b) = e {
        tvs.push((v.clone(), k.clone()));
        e = b;
    }
    let mut xs = Vec::new();
    while let Expr::Lam(b, body) = e {
        xs.push(b.clone());
        e = body;
    }
    (tvs, xs, e)
}

/// The value parameters of a top-level function as Core → MIR counts
/// them (`lam_chain` in `cirka-mir`, which calls this): every `λ` of the
/// chain through every `Λ`, leading or between the `λ`s, and the body
/// after them (behind its own leading `Λ`s). `split_fun` stops at the
/// first `Λ` after a `λ`: for `λx. Λb. λy. e` it counts one parameter
/// where the MIR counts two (CirkaLang makes this shape when a type
/// binder of multiplicity 0 comes after a value parameter).
///
/// The analyses whose facts Core → MIR and float-in trust
/// ([`whnf_params_and_results`], and the walks it shares with
/// [`whnf_params`] and [`whnf_results`]) count a function's
/// parameters with this, and take calls apart with [`value_spine`], never
/// with `split_fun` (BUG-0339). The MIR drops the facts of a function
/// whose number of facts differs from its number of parameters, so it
/// neither trusts nor checks them, and its callers may pass a parameter
/// as a thunk; but an analysis that counted fewer parameters still took
/// the first ones as evaluated inside the body, and passed that on to the
/// functions the body calls (`g x`), whose facts the MIR then trusts while
/// it passes `x` as it is. Counted alike, every fact has the MIR's length,
/// and a call is saturated, partial or over-saturated for both alike.
pub fn value_params(e: &Expr) -> (Vec<&Binder>, &Expr) {
    let mut xs = Vec::new();
    let mut e = strip_tylams(e);
    while let Expr::Lam(b, body) = e {
        xs.push(b);
        e = strip_tylams(body);
    }
    (xs, e)
}

/// The head of an application and its value arguments, through every
/// type application (`f a @T b` is `f` applied to `a` and `b`), as Core →
/// MIR takes calls apart (`spine` in `cirka-mir`, which calls this). With
/// [`value_params`], what makes a call saturated for the analyses and
/// for the MIR alike (BUG-0339).
pub fn value_spine(e: &Expr) -> (&Expr, Vec<&Expr>) {
    let mut args = Vec::new();
    let mut e = e;
    loop {
        match e {
            Expr::App(f, a) => {
                args.push(&**a);
                e = f;
            }
            Expr::TyApp(f, _) => e = f,
            _ => break,
        }
    }
    args.reverse();
    (e, args)
}

/// `e` behind its leading `Λ`s.
fn strip_tylams(mut e: &Expr) -> &Expr {
    while let Expr::TyLam(_, _, b) = e {
        e = b;
    }
    e
}

pub(crate) struct Analysis<'a> {
    pub(crate) p: &'a Program,
    /// Strict parameter positions of the top-level functions.
    pub(crate) strict: HashMap<String, (usize, Vec<bool>)>,
    /// What may have an effect.
    effects: Effects,
}

/// What may have an effect (06-ir.md §1.8, ADR-134): what is evaluated
/// after an effect must not move before it (GHC's IO hack, precise
/// exceptions). The strictness analysis does not take the demands that
/// follow such an evaluation (the value of a `let!`, the scrutinee of a
/// `case`, an operand, an argument evaluated at a call) across it: moved
/// before it, a failing demand would prevent output already made, or
/// raise another exception than the one `raise_io` throws, or escape the
/// `catch` that would have caught it (FEAT-0040's barrier, of which this
/// is the general case).
///
/// Effects are the calls of C functions not listed as quiet
/// ([`QUIET_EXTERNS`], [`pure_extern`]), `raise_io` and `catch`, a call of
/// an unknown function with the state token (an action run), and what
/// calls a top-level or local function or forces a local thunk with one
/// (a least fixed point). In a program with a `catch`, the writes to the
/// program's memory are effects too ([`WRITE_EXTERNS`], [`shared_store`]).
/// A failure is no effect: `raise`, `panic` and the `cirka_panic_bytes`
/// before them stay bottom, so a function that only fails
/// (`prim$div_zero`, called with the token) is no barrier. A thunk or a
/// function with an effect that was built elsewhere (an argument, a field)
/// and is forced or called without the token is not seen, as in GHC
/// (`unsafePerformIO`).
struct Effects {
    /// The number of leading `λ`s of the top-level functions (behind `Λ`s
    /// and `cast`s: an `IO` action is a function of the token).
    arity: HashMap<String, usize>,
    /// Top-level functions whose call (with that many arguments) may have
    /// an effect, and other top-level bindings whose evaluation may.
    globals: HashSet<String>,
    /// Local lazy bindings of a thunk whose evaluation may have one.
    thunks: HashSet<u32>,
    /// The number of leading `λ`s of the local functions.
    local_arity: HashMap<u32, usize>,
    /// Local functions whose call (with that many arguments) may have one.
    funs: HashSet<u32>,
    /// Binders of type `Unit#` (the state token).
    tokens: HashSet<u32>,
    /// The C functions of the program without effects.
    quiet: HashSet<String>,
    /// Whether the program has a `catch` ([`crate::opt::has_catch`]): its
    /// writes to memory are effects.
    catches: bool,
}

/// The runtime's C functions without effects (06-ir.md §1.8), besides
/// [`PURE_EXTERNS`]: some may fail, which is no effect, and the memory
/// they read or make is the program's own. Those that write to it are
/// [`WRITE_EXTERNS`]. Any other C function is an effect: input and output,
/// clocks, random numbers, the end of the process, `cirka_errno` and the
/// results the last call left, threads, and the functions of the user.
pub const QUIET_EXTERNS: &[&str] = &[
    // Failures, and the message of a failed output (BUG-0062).
    "cirka_panic_bytes",
    "cirka_std_put_message",
    // Numbers: shown, read and converted.
    "cirka_f64_show_hs",
    "cirka_f32_show_hs",
    "cirka_f64_to_bytes",
    "cirka_parse_f64",
    "cirka_f32_round",
    "cirka_f64_bits",
    "cirka_f64_from_bits",
    // Integer.
    "cirka_big_from_int",
    "cirka_big_fits_int",
    "cirka_big_to_int",
    "cirka_big_to_double",
    "cirka_big_from_double",
    "cirka_big_op",
    "cirka_big_cmp",
    "cirka_big_show",
    "cirka_big_read",
    // The program's name and arguments, the text of an error number, the
    // kind of a raised value.
    "cirka_prog_name",
    "cirka_argc",
    "cirka_arg",
    "cirka_strerror",
    "cirka_exception_is_message",
    // The program's memory, read or made: mutable variables (`IORef`, the
    // cells of handlers), raw memory, regions, byte arrays and C strings.
    "cirka_mutvar_new",
    "cirka_mutvar_read",
    "cirka_mem_read",
    "cirka_mem_read_f",
    "cirka_region_new",
    "cirka_region_free",
    "cirka_region_cell",
    "cirka_region_get",
    "cirka_bytes_index",
    "cirka_bytes_eq",
    "cirka_utf8_decode",
    "cirka_bytes_touch",
    "cirka_bytes_addr",
    "cirka_bytes_load",
    "cirka_cstring_new",
    "cirka_cstring_peek",
    // Dense arrays (19-dense-simd.md §8.1): reads, and the functions that
    // make an array (a new one, a copy, or the array itself when it may be
    // written in place).
    "cirka_dense_new",
    "cirka_dense_len",
    "cirka_dense_bytes",
    "cirka_dense_code",
    "cirka_dense_unique",
    "cirka_dense_copy",
    "cirka_dense_writable",
    "cirka_dense_get_f",
    "cirka_dense_get_i",
    "cirka_dense_byte",
    "cirka_dense_from_bytes",
    "cirka_dense_from_words",
    "cirka_dense_to_words",
    "cirka_dense_dot",
    "cirka_dense_addr",
    "cirka_dense_touch",
    "cirka_dense_kernels",
];

/// The runtime's C functions that write to the program's memory (06-ir.md
/// §1.8): mutable variables, raw memory, the cells of regions and byte
/// arrays. They are effects only in a program with a `catch`. There, a
/// failing demand moved before the write would lose it, and the handler or
/// what follows the `catch` would read the old contents (GHC keeps such a
/// write before `print` and `evaluate`; only a bare `seq` loses it).
/// Without a `catch`, the exception ends the program (abort mode,
/// 05-runtime.md §6.1): nothing sees the lost write, and a loop that writes
/// keeps the strictness of its accumulators. `cirka_bytes_copy` and
/// `cirka_bytes_fill` write a unique byte array, which only its own later
/// uses read (as the unique stores of [`shared_store`]); they are counted
/// too, to stay safe.
pub const WRITE_EXTERNS: &[&str] = &[
    "cirka_mutvar_write",
    "cirka_mem_write",
    "cirka_mem_write_f",
    "cirka_region_set",
    "cirka_bytes_copy",
    "cirka_bytes_fill",
    "cirka_bytes_store",
    // Dense arrays (19-dense-simd.md §8.1): the writes to an array made
    // writable by `cirka_dense_unique`, and the copy to C memory.
    "cirka_dense_set_f",
    "cirka_dense_set_i",
    "cirka_dense_convert",
    "cirka_dense_map",
    "cirka_dense_rmsnorm",
    "cirka_dense_rope_cache",
    "cirka_dense_rope",
    "cirka_dense_gemv",
    "cirka_dense_gemm",
    "cirka_dense_store",
    "cirka_dense_load",
];

/// The primitive operations that write to memory another value shares: the
/// stores through a mutable borrow (FEAT-0124), which update the owner. As
/// [`WRITE_EXTERNS`], effects in a program with a `catch`. The other stores
/// need a unique object, whose writes only its own later uses see.
fn shared_store(op: PrimOp) -> bool {
    matches!(
        op,
        PrimOp::ArraySetShared | PrimOp::BytesSet64Shared | PrimOp::BytesSetFShared
    )
}

impl Effects {
    fn of(p: &Program) -> Effects {
        let unit = Type::unit();
        let catches = crate::opt::has_catch(p);
        let mut fx = Effects {
            arity: HashMap::new(),
            globals: HashSet::new(),
            thunks: HashSet::new(),
            local_arity: HashMap::new(),
            funs: HashSet::new(),
            tokens: HashSet::new(),
            quiet: p
                .externs
                .iter()
                .filter(|d| match d.kind {
                    // An address or a fresh function pointer: no call.
                    ExternKind::Addr | ExternKind::Callback(_) => true,
                    ExternKind::Dynamic => false,
                    // The runtime's functions are declared without a C
                    // signature; a user's C function of the same name is
                    // an effect.
                    ExternKind::Call => {
                        pure_extern(p, &d.name)
                            || (d.c_sig.is_none()
                                && (QUIET_EXTERNS.contains(&d.symbol())
                                    || (!catches && WRITE_EXTERNS.contains(&d.symbol()))))
                    }
                })
                .map(|d| d.name.clone())
                .collect(),
            catches,
        };
        let mut locals = Vec::new();
        for b in &p.binds {
            let (n, _) = lambdas(&b.expr);
            if n > 0 {
                fx.arity.insert(b.name.clone(), n);
            }
            for (id, x) in crate::strict::binder_types(&b.expr) {
                if x.ty.alpha_eq(&unit) {
                    fx.tokens.insert(id);
                }
            }
            local_binds(&b.expr, &mut locals);
        }
        for &(x, r, _) in &locals {
            let (n, _) = lambdas(r);
            if n > 0 {
                fx.local_arity.insert(x, n);
            }
        }
        // Least fixed point: what calls or forces what may have an effect
        // may have one.
        loop {
            let mut changed = false;
            for b in &p.binds {
                if fx.globals.contains(&b.name) {
                    continue;
                }
                let (n, body) = lambdas(&b.expr);
                if fx.eff(if n == 0 { &b.expr } else { body }) {
                    fx.globals.insert(b.name.clone());
                    changed = true;
                }
            }
            for &(x, r, lazy) in &locals {
                let (n, body) = lambdas(r);
                if n > 0 {
                    if !fx.funs.contains(&x) && fx.eff(body) {
                        fx.funs.insert(x);
                        changed = true;
                    }
                } else if lazy && !fx.thunks.contains(&x) && fx.eff(r) {
                    fx.thunks.insert(x);
                    changed = true;
                }
            }
            if !changed {
                return fx;
            }
        }
    }

    /// Whether evaluating `e` (to WHNF) may have an effect. The thunks and
    /// closures it builds count when they are forced or called.
    fn eff(&self, e: &Expr) -> bool {
        match e {
            Expr::Var(x) => self.thunks.contains(&x.id),
            // A top-level function is a value; another binding is
            // evaluated (once).
            Expr::Global(g) => !self.arity.contains_key(g) && self.globals.contains(g),
            Expr::Lit(_) | Expr::Lam(..) | Expr::Panic(..) => false,
            Expr::TyLam(_, _, x) | Expr::TyApp(x, _) | Expr::Cast(x, _) => self.eff(x),
            Expr::Con(_, _, args) => args.iter().any(|a| self.eff(a)),
            // `raise` is a failure; `raise_io` and `catch` (and `cleanup`,
            // replaced before any analysis) are effects, which do not
            // evaluate their arguments first.
            Expr::Prim(PrimOp::Raise, ..) => false,
            Expr::Prim(op, ..) if !op.evaluates_args() => true,
            Expr::Prim(op, _, args) => {
                (self.catches && shared_store(*op)) || args.iter().any(|a| self.eff(a))
            }
            Expr::Extern(f, args) => !self.quiet.contains(f) || args.iter().any(|a| self.eff(a)),
            Expr::App(..) => self.call(e),
            Expr::Let(_, body) => self.eff(body),
            Expr::LetStrict(_, r, body) => self.eff(r) || self.eff(body),
            Expr::Case(s, _, _, alts) => self.eff(s) || alts.iter().any(|a| self.eff(&a.rhs)),
        }
    }

    /// [`Effects::eff`] of a call.
    fn call(&self, e: &Expr) -> bool {
        let (h, args) = e.collect_args();
        let mut h = h;
        while let Expr::TyApp(x, _) | Expr::Cast(x, _) = h {
            h = x;
        }
        // Any argument with an effect makes the call one: an unboxed
        // argument is evaluated at the call; a boxed one (a thunk the callee
        // may force) is counted too, to stay safe.
        if args.iter().any(|a| self.eff(a)) {
            return true;
        }
        // What the arguments from `i` on are passed to is unknown: it may
        // be an action, run with the state token.
        let token = |i: usize| args.iter().skip(i).any(|a| self.token(a));
        match h {
            Expr::Global(g) => match self.arity.get(g) {
                Some(&n) if args.len() >= n => self.globals.contains(g) || token(n),
                // A partial application is a value.
                Some(_) => false,
                None => self.globals.contains(g) || token(0),
            },
            Expr::Var(x) => match self.local_arity.get(&x.id) {
                Some(&n) if args.len() >= n => self.funs.contains(&x.id) || token(n),
                Some(_) => false,
                None => self.thunks.contains(&x.id) || token(0),
            },
            Expr::Lam(..) => {
                let (n, body) = lambdas(h);
                args.len() >= n && (self.eff(body) || token(n))
            }
            _ => self.eff(h) || token(0),
        }
    }

    /// Whether `a` is the state token: a binder of type `Unit#` or `unit`.
    fn token(&self, a: &Expr) -> bool {
        match a {
            Expr::Lit(Lit::Unit) => true,
            Expr::Var(v) => self.tokens.contains(&v.id),
            Expr::Cast(x, _) => self.token(x),
            _ => false,
        }
    }
}

/// The local bindings in `e` with their values, lazy (`let`) or not
/// (`let!`, which binds an evaluated value: only a function matters).
fn local_binds<'e>(e: &'e Expr, out: &mut Vec<(u32, &'e Expr, bool)>) {
    match e {
        Expr::Var(_) | Expr::Global(_) | Expr::Lit(_) | Expr::Panic(..) => {}
        Expr::Con(_, _, a) | Expr::Prim(_, _, a) | Expr::Extern(_, a) => {
            a.iter().for_each(|x| local_binds(x, out))
        }
        Expr::App(f, a) => {
            local_binds(f, out);
            local_binds(a, out);
        }
        Expr::TyApp(x, _) | Expr::TyLam(_, _, x) | Expr::Cast(x, _) | Expr::Lam(_, x) => {
            local_binds(x, out)
        }
        Expr::Let(Bind::NonRec(b, r), body) => {
            out.push((b.id.id, r, true));
            local_binds(r, out);
            local_binds(body, out);
        }
        Expr::Let(Bind::Rec(bs), body) => {
            for (b, r) in bs {
                out.push((b.id.id, r, true));
                local_binds(r, out);
            }
            local_binds(body, out);
        }
        Expr::LetStrict(b, r, body) => {
            out.push((b.id.id, r, false));
            local_binds(r, out);
            local_binds(body, out);
        }
        Expr::Case(s, _, _, alts) => {
            local_binds(s, out);
            alts.iter().for_each(|a| local_binds(&a.rhs, out));
        }
    }
}

/// The number of leading `λ`s of a function value (behind `Λ`s and
/// `cast`s) and its body.
fn lambdas(e: &Expr) -> (usize, &Expr) {
    let mut e = e;
    while let Expr::TyLam(_, _, x) | Expr::Cast(x, _) = e {
        e = x;
    }
    let mut n = 0;
    while let Expr::Lam(_, body) = e {
        n += 1;
        e = body;
    }
    (n, e)
}

impl Analysis<'_> {
    /// Whether what follows the evaluation of `e` must not move before it
    /// ([`Effects`]).
    pub(crate) fn barrier(&self, e: &Expr) -> bool {
        self.effects.eff(e)
    }

    /// The operands `args`, evaluated in order (strict where `strict`).
    fn operands<'e>(&self, args: impl Iterator<Item = (&'e Expr, bool)>) -> Strict {
        let mut s = Some(HashSet::new());
        for (a, strict) in args {
            if strict {
                s = union(s, self.expr(a));
                if self.barrier(a) {
                    break;
                }
            }
        }
        s
    }

    pub(crate) fn expr(&self, e: &Expr) -> Strict {
        match e {
            Expr::Var(x) => Some(HashSet::from([x.id])),
            Expr::Global(_) | Expr::Lit(_) | Expr::Lam(..) | Expr::TyLam(..) => {
                Some(HashSet::new())
            }
            Expr::Panic(..) => None,
            Expr::TyApp(x, _) | Expr::Cast(x, _) => self.expr(x),
            Expr::App(..) => {
                let (h, args) = e.collect_args();
                // What the callee evaluates comes after the effect of any
                // argument: an unboxed one is evaluated at the call; a boxed
                // one (a thunk the callee may force first) is counted too,
                // to stay safe.
                if args.iter().any(|a| self.barrier(a)) {
                    return Some(HashSet::new());
                }
                let mut h = h;
                while let Expr::TyApp(x, _) = h {
                    h = x;
                }
                match h {
                    Expr::Global(g) => match self.strict.get(g) {
                        Some((n, st)) if args.len() >= *n => {
                            let mut s = Some(HashSet::new());
                            for (a, st) in args.iter().zip(st) {
                                if *st {
                                    s = union(s, self.expr(a));
                                }
                            }
                            s
                        }
                        _ => Some(HashSet::new()),
                    },
                    Expr::Var(x) => Some(HashSet::from([x.id])),
                    _ => Some(HashSet::new()),
                }
            }
            Expr::Con(k, _, args) => {
                // A newtype is its field: evaluating one evaluates the
                // other; a strict or unboxed field is computed (BUG-0046).
                let (computes, newtype) = self
                    .p
                    .ctor(k)
                    .map(|(d, i)| {
                        let k = &d.ctors[i];
                        (
                            (0..k.fields.len()).map(|j| k.computes(j)).collect(),
                            d.newtype,
                        )
                    })
                    .unwrap_or_else(|| (Vec::new(), false));
                self.operands(args.iter().zip(computes).map(|(a, st)| (a, st || newtype)))
            }
            // `raise` diverges. `raise_io` is an effect that returns
            // (GHC's `exnDiv`): as a divergence, it would make strict what
            // the other branches need, which would then be evaluated before
            // the exception is thrown. `catch` (and `cleanup`, replaced
            // before any analysis) evaluates its closures inside, where
            // their exceptions are caught (06-ir.md §1.8).
            Expr::Prim(PrimOp::Raise, ..) => None,
            Expr::Prim(op, ..) if !op.evaluates_args() => Some(HashSet::new()),
            Expr::Prim(op, _, args) => self.operands(args.iter().enumerate().map(|(i, a)| {
                let lazy = matches!(
                    (op, i),
                    (PrimOp::ArrayNew, 1) | (PrimOp::ArraySet | PrimOp::ArraySetShared, 2)
                );
                (a, !lazy)
            })),
            Expr::Extern(_, args) => self.operands(args.iter().map(|a| (a, true))),
            Expr::Let(Bind::NonRec(b, r), body) => {
                let sb = self.expr(body);
                let forced = sb.as_ref().is_none_or(|s| s.contains(&b.id.id));
                let s = without(sb, &[b.id.id]);
                if forced { union(s, self.expr(r)) } else { s }
            }
            Expr::Let(Bind::Rec(bs), body) => {
                let ids: Vec<u32> = bs.iter().map(|(b, _)| b.id.id).collect();
                without(self.expr(body), &ids)
            }
            Expr::LetStrict(b, r, body) => {
                if self.barrier(r) {
                    return self.expr(r);
                }
                union(self.expr(r), without(self.expr(body), &[b.id.id]))
            }
            Expr::Case(s, b, _, alts) => {
                if self.barrier(s) {
                    return self.expr(s);
                }
                let mut acc: Strict = None;
                for a in alts {
                    let mut bound = vec![b.id.id];
                    if let AltCon::Con(_, fs) = &a.con {
                        bound.extend(fs.iter().map(|f| f.id.id));
                    }
                    acc = inter(acc, without(self.expr(&a.rhs), &bound));
                }
                union(self.expr(s), acc)
            }
        }
    }
}

/// Strict parameters of every top-level function (greatest fixed point).
pub(crate) fn strictness(p: &Program) -> HashMap<String, (usize, Vec<bool>)> {
    analysis(p).strict
}

/// The analysis of `p`: its [`Effects`] and the strict parameters of its
/// functions ([`strictness`]).
pub(crate) fn analysis(p: &Program) -> Analysis<'_> {
    let mut a = Analysis {
        p,
        strict: HashMap::new(),
        effects: Effects::of(p),
    };
    for b in &p.binds {
        let (_, xs, _) = split_fun(&b.expr);
        if !xs.is_empty() {
            a.strict
                .insert(b.name.clone(), (xs.len(), vec![true; xs.len()]));
        }
    }
    loop {
        let mut changed = false;
        for b in &p.binds {
            let (_, xs, body) = split_fun(&b.expr);
            if xs.is_empty() {
                continue;
            }
            let s = a.expr(body);
            let st: Vec<bool> = xs
                .iter()
                .map(|x| s.as_ref().is_none_or(|s| s.contains(&x.id.id)))
                .collect();
            let old = &a.strict[&b.name].1;
            // Monotone: a parameter only stops being strict.
            let st: Vec<bool> = st.iter().zip(old).map(|(n, o)| *n && *o).collect();
            if &st != old {
                changed = true;
                a.strict.insert(b.name.clone(), (xs.len(), st));
            }
        }
        if !changed {
            return a;
        }
    }
}

/// Primitive operations without effects that cannot fail.
pub fn total_prim(op: PrimOp) -> bool {
    use PrimOp::*;
    matches!(
        op,
        Add | Sub
            | Mul
            | Neg
            | And
            | Or
            | Xor
            | Eq
            | Ne
            | Lt
            | Le
            | Gt
            | Ge
            | FAdd
            | FSub
            | FMul
            | FDiv
            | FNeg
            | FEq
            | FLt
            | FLe
            | IntToDouble
            | BytesLen
            | ArrayLen
    )
}

/// C functions without effects that cannot fail (FEAT-0083), with their
/// parameter and result types (`d` = `Double#`, `i` = `Int#`): libm on
/// doubles (a domain error gives NaN, and `errno` is not observable) and
/// the runtime's bit conversions.
const PURE_EXTERNS: &[(&str, &str, char)] = &[
    ("sqrt", "d", 'd'),
    ("fabs", "d", 'd'),
    ("floor", "d", 'd'),
    ("ceil", "d", 'd'),
    ("trunc", "d", 'd'),
    ("exp", "d", 'd'),
    ("log", "d", 'd'),
    ("sin", "d", 'd'),
    ("cos", "d", 'd'),
    ("tan", "d", 'd'),
    ("asin", "d", 'd'),
    ("acos", "d", 'd'),
    ("atan", "d", 'd'),
    ("sinh", "d", 'd'),
    ("cosh", "d", 'd'),
    ("tanh", "d", 'd'),
    ("atan2", "dd", 'd'),
    ("pow", "dd", 'd'),
    ("cirka_f32_round", "d", 'd'),
    ("cirka_f64_bits", "d", 'i'),
    ("cirka_f64_from_bits", "i", 'd'),
];

/// Whether the C function `f` of `p` is pure and total: one of
/// [`PURE_EXTERNS`] declared with its signature in the runtime's
/// convention (not a foreign function of the same name and another type).
pub fn pure_extern(p: &Program, f: &str) -> bool {
    let ty = |c: char| {
        if c == 'd' {
            Type::double()
        } else {
            Type::int()
        }
    };
    let Some((_, params, ret)) = PURE_EXTERNS.iter().find(|(n, _, _)| *n == f) else {
        return false;
    };
    p.extern_decl(f).is_some_and(|d| {
        d.c_sig.is_none()
            && d.ret == ty(*ret)
            && d.params.len() == params.len()
            && d.params
                .iter()
                .zip(params.chars())
                .all(|(t, c)| *t == ty(c))
    })
}

/// Size bound of an argument evaluated early by a wrapper (it may be work
/// the callee does not need).
const SPEC_SIZE: usize = 24;

/// Size bound of what speculation evaluates instead of building a thunk
/// (FEAT-0083): about a dozen arithmetic operations and a constructor.
pub(crate) const SPEC_THUNK_SIZE: usize = 48;

/// What deciding speculation needs to know of the program.
pub(crate) struct Spec<'a> {
    pub(crate) p: &'a Program,
    /// Top-level functions: their value is a closure, never a thunk.
    funs: HashSet<&'a str>,
    /// What the one judgment of values knows of the program (BUG-0339).
    pub(crate) values: crate::value::Values,
}

impl<'a> Spec<'a> {
    pub(crate) fn new(p: &'a Program) -> Spec<'a> {
        let funs = p
            .binds
            .iter()
            .filter(|b| !split_fun(&b.expr).1.is_empty())
            .map(|b| b.name.as_str())
            .collect();
        Spec {
            p,
            funs,
            values: crate::value::Values::new(p),
        }
    }

    /// Whether evaluating `e` (to WHNF) now is cheap and certainly
    /// terminates without effects or failure (GHC's
    /// `exprOkForSpeculation`, bounded by `limit` Core nodes), given the
    /// variables `ev` already evaluated. The right-hand side of a strict
    /// binding in `done` was checked when the binding was made and is not
    /// counted again.
    pub(crate) fn ok(
        &self,
        e: &Expr,
        ev: &HashSet<u32>,
        done: &HashSet<u32>,
        limit: usize,
    ) -> bool {
        let mut w = SpecWalk {
            s: self,
            ev,
            done,
            local: Vec::new(),
            size: 0,
            limit,
        };
        w.ok(e)
    }

    /// The fields of constructor `c` at type arguments `ts` that its
    /// construction evaluates: strict fields and fields of an unboxed type
    /// (`None` for an unknown or linear data type or a newtype).
    pub(crate) fn evaluated_fields(&self, c: &str, ts: &[Type]) -> Option<Vec<bool>> {
        let (d, i) = self.p.ctor(c)?;
        if d.linear || d.newtype || d.params.len() != ts.len() {
            return None;
        }
        let k = &d.ctors[i];
        let s: Vec<(TyVar, Type)> = d
            .params
            .iter()
            .map(|(v, _)| v.clone())
            .zip(ts.iter().cloned())
            .collect();
        Some(
            k.fields
                .iter()
                .enumerate()
                .map(|(j, t)| {
                    k.strict.get(j).copied().unwrap_or(true) || t.subst_all(&s).is_unboxed()
                })
                .collect(),
        )
    }

    /// The binders of an alternative of constructor `c` whose values are
    /// evaluated: the fields of strict or unboxed type, and the field of a
    /// newtype (the evaluated scrutinee itself).
    pub(crate) fn evaluated_binders<'b>(&self, c: &str, fs: &'b [Binder]) -> Vec<&'b Binder> {
        let Some((d, i)) = self.p.ctor(c) else {
            return Vec::new();
        };
        let k = &d.ctors[i];
        fs.iter()
            .enumerate()
            .filter(|(j, f)| {
                d.newtype || f.ty.is_unboxed() || k.strict.get(*j).copied().unwrap_or(false)
            })
            .map(|(_, f)| f)
            .collect()
    }
}

struct SpecWalk<'a, 'p> {
    s: &'a Spec<'p>,
    ev: &'a HashSet<u32>,
    done: &'a HashSet<u32>,
    /// Variables bound inside the expression and evaluated (binders are
    /// unique, so no scoping is needed).
    local: Vec<u32>,
    size: usize,
    limit: usize,
}

impl SpecWalk<'_, '_> {
    fn evaluated(&self, x: u32) -> bool {
        self.ev.contains(&x) || self.local.contains(&x)
    }

    fn ok(&mut self, e: &Expr) -> bool {
        self.size += 1;
        if self.size > self.limit {
            return false;
        }
        match e {
            Expr::Lit(_) | Expr::Lam(..) => true,
            Expr::Var(x) => self.evaluated(x.id),
            Expr::Global(g) => self.s.funs.contains(g.as_str()),
            // Types are erased: `Λa. e` evaluates `e`.
            Expr::Cast(x, _) | Expr::TyApp(x, _) | Expr::TyLam(_, _, x) => self.ok(x),
            Expr::Prim(op, _, args) => total_prim(*op) && args.iter().all(|a| self.ok(a)),
            Expr::Extern(f, args) => {
                // A call costs more than an instruction.
                self.size += 3;
                pure_extern(self.s.p, f) && args.iter().all(|a| self.ok(a))
            }
            Expr::Con(c, ts, args) => {
                if self.s.p.ctor(c).is_some_and(|(d, _)| d.newtype) {
                    return args.first().is_some_and(|a| self.ok(a));
                }
                let Some(evaluated) = self.s.evaluated_fields(c, ts) else {
                    return false;
                };
                // A lazy field becomes a thunk if it is not an atom: no
                // evaluation, so no failure (one more allocation).
                args.iter().zip(evaluated).all(|(a, ev)| {
                    if ev {
                        self.ok(a)
                    } else {
                        self.size += usize::from(!a.is_atom());
                        self.size <= self.limit
                    }
                })
            }
            Expr::LetStrict(b, rhs, body) => {
                if !self.done.contains(&b.id.id) && !self.ok(rhs) {
                    return false;
                }
                self.local.push(b.id.id);
                self.ok(body)
            }
            // A value bound lazily is built now (a thunk if a strict field
            // waits for an unevaluated variable).
            Expr::Let(Bind::NonRec(b, rhs), body) => {
                if !rhs.is_value() {
                    return false;
                }
                if self.ok(rhs) {
                    self.local.push(b.id.id);
                }
                self.ok(body)
            }
            Expr::Case(scrut, b, _, alts) => {
                if !self.ok(scrut) {
                    return false;
                }
                self.local.push(b.id.id);
                alts.iter().all(|a| {
                    if let AltCon::Con(c, fs) = &a.con {
                        let values = self.s.evaluated_binders(c, fs);
                        self.local.extend(values.into_iter().map(|f| f.id.id));
                    }
                    self.ok(&a.rhs)
                })
            }
            _ => false,
        }
    }
}

/// For every top-level function, the parameters that are certainly values
/// (or safely evaluable) at every call: the greatest fixed point over the
/// saturated calls. A function used other than by a saturated call (passed
/// as a value, partially applied) gets none.
pub(crate) fn evaluated_params(p: &Program) -> HashMap<String, Vec<bool>> {
    params_at_calls(p, false, false, None, None, None, &mut 0)
}

/// For every top-level function, the parameters that every call passes
/// already evaluated (FEAT-0066): an evaluated variable, a literal, a
/// lambda or a constructor (not of a newtype), never an expression to
/// evaluate first. Alone, it proves nothing through the results of the
/// functions returning unboxed tuples; float-in and Core → MIR take the
/// joint facts ([`whnf_params_and_results`], BUG-0339).
pub fn whnf_params(p: &Program) -> HashMap<String, Vec<bool>> {
    whnf_params_counted(p, &mut 0)
}

/// [`whnf_params`], adding to `work` the nodes its walks visited and the
/// variables they added to their set of evaluated variables (BUG-0129;
/// Core → MIR counts the work of the joint analysis instead,
/// [`JointCost::work`]).
pub fn whnf_params_counted(p: &Program, work: &mut u64) -> HashMap<String, Vec<bool>> {
    params_at_calls(p, true, false, None, None, None, work)
}

/// [`whnf_params`] and [`whnf_results`] as one greatest fixed point
/// (BUG-0339's a56): a call also passes evaluated a field of an unboxed
/// tuple that the function it took apart returns evaluated, so a loop
/// that passes on the array a worker returned it keeps its parameter
/// evaluated, and the worker, passed it, its result. Both start from
/// everything evaluated and only lose facts, alternately, until neither
/// changes: the pair is then consistent, and it holds at every call and
/// return for the same reason each one alone does (by induction over the
/// steps of a run, from `main`). Separately, neither sees the other's
/// facts, and each loses what only the other could prove. Float-in and
/// Core → MIR both take these joint facts (BUG-0339's second unit), and
/// the MIR checks them at every call and return that trusts them, against
/// its own judgment of the value passed or returned, in every build: the
/// guard (`check_param_fact`, `check_no_closure`, `check_result_fact`,
/// `check_tail_results` and, for the functions that C or the runtime
/// calls, `check_entry_facts`, in `cirka-mir`'s `lower.rs`), which stops
/// with an internal error wherever the two disagree.
///
/// Only the calls and returns in the bindings that the roots reach count
/// (`main`, the callback handlers and, when something they reach raises
/// a value, the uncaught-exception hook: `opt::live_globals`, as
/// `opt::dce_globals` and the simplifier judge them; BUG-0339's
/// `borrow_loop`, whose dead entries passed a closure's parameter to the
/// loop). The same induction holds: a run starts at a root, and a binding
/// that the roots reach names only bindings they reach, so every call
/// that runs is in a live binding, and the facts of a live function hold
/// at all of them. The facts of a dead binding stay where they start
/// (evaluated), as those of a function nothing calls: they are vacuous,
/// mean nothing, and must not be used (float-in leaves those bindings as
/// they are). This rests on no later pass making a new reference to a
/// dead binding: new references come only from inlining or copying
/// bindings that live code names, and the lookups by name (worker/wrapper
/// skipping `f` when `f$w` exists, the wrapper test of the simplifier)
/// only skip work. Without `main` every binding counts, as before.
///
/// Both walks of the joint analysis also have four rules that the two
/// analyses alone lack (BUG-0344, FEAT-1055; `joint` of
/// [`params_at_calls`]), each a variable that Core → MIR binds in WHNF:
/// the fields of a product join that every tail passes evaluated
/// ([`join_fields`], as `join_into` judges the jumps), the variable a
/// `case` scrutinizes, the variables a `let!` forces and a lambda bound
/// by a `let`; never a letrec binder ([`rec_binders`]). Worker/wrapper,
/// speculation and CPR do not see them (FEAT-1056). The joint walks also
/// add nothing for a newtype `case` whose force the simplifier may drop
/// ([`unforced_newtype_case`]): the seeds of the simplifier take these
/// facts, and must not outlive that force.
pub fn whnf_params_and_results(
    p: &Program,
) -> (HashMap<String, Vec<bool>>, HashMap<String, Vec<bool>>) {
    let live = crate::opt::live_globals(p);
    whnf_params_and_results_counted(p, live.as_ref(), &mut JointCost::default())
}

/// The cost of [`whnf_params_and_results`] (BUG-0339): what the IR gate
/// prints, to see how many rounds the joint fixed point takes on real
/// programs and what they cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JointCost {
    /// The rounds of the joint loop (each one both analyses).
    pub rounds: usize,
    /// The work of both analyses in all rounds: the nodes their walks
    /// visited and the variables they added to their sets of evaluated
    /// variables (as [`whnf_params_counted`] and [`whnf_results_counted`]).
    pub work: u64,
    /// The work of the first round's parameter analysis alone. It starts
    /// from everything evaluated, like [`whnf_params`], so it stands for
    /// what float-in spent before the joint analysis; it walks only the
    /// live bindings (those [`whnf_params_and_results_counted`] is given),
    /// where [`whnf_params`] walks them all. Since BUG-0344 it also holds
    /// the work of the rules only the joint analysis has (the letrec
    /// binders, [`rec_binders`], and R1's walks of the tails of product
    /// joins, [`join_fields`]), so it is above what [`whnf_params`] costs.
    pub first: u64,
}

/// [`whnf_params_and_results`], adding its rounds and work to `cost`
/// (`rounds` adds too; a caller wanting the most of several calls keeps
/// them apart). `live`: the bindings the roots reach
/// (`opt::live_globals`), the only ones whose calls and returns
/// count; `None` (no `main`) counts every binding. The facts it gives for
/// the other bindings are vacuous ([`whnf_params_and_results`]): the
/// caller must not use them, and should take `live` from the same
/// program it then rewrites (float-in computes it once for both). Core →
/// MIR passes `None`: it lowers every binding it is given, so none of its
/// facts may be vacuous; after the last `opt::dce_globals` every binding
/// is live and the facts are float-in's, and with dead bindings left they
/// are only weaker (more calls and returns count).
///
/// Each round starts both analyses from the last round's facts instead of
/// everything evaluated (the warm start). The two only ever turn facts
/// false, and each is monotone in the other's facts: fewer evaluated
/// results prove fewer evaluated parameters, and fewer parameters fewer
/// results. The results only shrink from round to round, so the greatest
/// fixed point of a round's parameter analysis is at most the last
/// round's, and that of its result analysis at most the last round's
/// results. A chaotic iteration of a monotone analysis that only lowers
/// facts, started from any point at or above its greatest fixed point,
/// stays at or above it and stops at a fixed point: at that greatest
/// fixed point. So the warm start gives exactly the facts of starting
/// every round from everything evaluated, with less work.
pub fn whnf_params_and_results_counted(
    p: &Program,
    live: Option<&HashSet<String>>,
    cost: &mut JointCost,
) -> (HashMap<String, Vec<bool>>, HashMap<String, Vec<bool>>) {
    let mut res = utup_results(p);
    let mut params: Option<HashMap<String, Vec<bool>>> = None;
    loop {
        cost.rounds += 1;
        let mut work = 0;
        let now = params_at_calls(p, true, true, params.as_ref(), Some(&res), live, &mut work);
        if params.is_none() {
            cost.first += work;
        }
        let next = results_from(p, &now, res.clone(), live, true, &mut work);
        cost.work += work;
        // Never a fact back: the warm start only lowers facts.
        debug_assert!(below(&now, params.as_ref()), "parameter facts grew");
        debug_assert!(below(&next, Some(&res)), "result facts grew");
        if next == res {
            return (now, res);
        }
        res = next;
        params = Some(now);
    }
}

/// Whether every fact of `new` holds in `old` too (`None`: everything
/// evaluated), with the same functions.
fn below(new: &HashMap<String, Vec<bool>>, old: Option<&HashMap<String, Vec<bool>>>) -> bool {
    let Some(old) = old else { return true };
    new.len() == old.len()
        && new.iter().all(|(f, n)| {
            old.get(f)
                .is_some_and(|o| o.len() == n.len() && n.iter().zip(o).all(|(x, y)| !*x || *y))
        })
}

/// [`whnf_params_and_results`] as it was before the warm start: every
/// round starts both analyses from everything evaluated, and the results
/// are intersected with the last round's. For the test that the warm start
/// gives the same facts; `live` as for [`whnf_params_and_results_counted`]
/// (the test gives both the same set).
#[cfg(test)]
pub(crate) fn whnf_params_and_results_cold(
    p: &Program,
    live: Option<&HashSet<String>>,
) -> (HashMap<String, Vec<bool>>, HashMap<String, Vec<bool>>) {
    let mut res = utup_results(p);
    loop {
        let params = params_at_calls(p, true, true, None, Some(&res), live, &mut 0);
        let mut next = results_from(p, &params, utup_results(p), live, true, &mut 0);
        for (f, r) in next.iter_mut() {
            if let Some(old) = res.get(f) {
                r.iter_mut().zip(old).for_each(|(x, y)| *x &= *y);
            }
        }
        if next == res {
            return (params, res);
        }
        res = next;
    }
}

/// `start`: the facts to start from (a greatest fixed point at most
/// them, [`whnf_params_and_results_counted`]); `None` starts from every
/// parameter evaluated. `results`: the evaluated results of the functions
/// returning unboxed tuples, whose fields a `case` taking a call apart
/// binds evaluated ([`whnf_params_and_results`]); `None` counts no such
/// field. `live`: only the calls in these bindings count (the bindings the
/// roots reach, [`whnf_params_and_results`]); the others keep their
/// entries, unwalked; `None` walks every binding. `joint`: the joint
/// analysis ([`whnf_params_and_results_counted`]) with the rules that
/// only it has (BUG-0344, FEAT-1055): the fields of a product join
/// ([`join_fields`]), the variable a `case` scrutinizes
/// ([`scrutinee_var`]), the variables a `let!` forces ([`forced_vars`])
/// and a lambda bound lazily ([`lazy_value`]). Each adds a variable that
/// Core → MIR binds in WHNF from then on. Worker/wrapper
/// ([`evaluated_params`]), speculation and CPR ([`whnf_params`]) keep
/// their facts without them (`false`; FEAT-1056).
fn params_at_calls(
    p: &Program,
    values: bool,
    joint: bool,
    start: Option<&HashMap<String, Vec<bool>>>,
    results: Option<&HashMap<String, Vec<bool>>>,
    live: Option<&HashSet<String>>,
    work: &mut u64,
) -> HashMap<String, Vec<bool>> {
    let spec = Spec::new(p);
    let none = HashSet::new();
    // The parameters as Core → MIR counts them ([`value_params`]).
    let mut arity: HashMap<&str, usize> = HashMap::new();
    for b in &p.binds {
        let n = value_params(&b.expr).0.len();
        if n > 0 {
            arity.insert(&b.name, n);
        }
    }
    let mut ev: HashMap<String, Vec<bool>> = match start {
        Some(s) => s.clone(),
        None => arity
            .iter()
            .map(|(n, k)| (n.to_string(), vec![true; *k]))
            .collect(),
    };
    debug_assert!(
        ev.len() == arity.len()
            && arity
                .iter()
                .all(|(n, k)| ev.get(*n).is_some_and(|e| e.len() == *k)),
        "the start is not of this program's functions"
    );
    // C calls the handlers of callbacks (08-ffi.md §7.2), and the runtime
    // the uncaught-exception hook, with the raised value as it is: maybe a
    // thunk or an indirection (05-runtime.md §6.5). No Core call shows
    // what they are passed. (Again on a warm start: it changes nothing.)
    for h in p.callback_handlers().chain(p.uncaught_hook.as_deref()) {
        if let Some(e) = ev.get_mut(h) {
            e.fill(false);
        }
    }
    // The letrec binders of each binding walked, once, before any walk
    // (the joint analysis only; [`rec_binders`]).
    let recs = rec_binders_of(p, joint, live, |_| true, work);
    loop {
        let mut changed = false;
        for (b, rec) in p.binds.iter().zip(&recs) {
            if live.is_some_and(|l| !l.contains(&b.name)) {
                continue;
            }
            let (xs, body) = value_params(&b.expr);
            let mut env = HashSet::new();
            if let Some(e) = ev.get(&b.name) {
                for (x, ok) in xs.iter().zip(e) {
                    // A value of an unboxed type cannot be a thunk.
                    if *ok || x.ty.is_unboxed() {
                        env.insert(x.id.id);
                    }
                }
            }
            let mut w = CallWalk {
                spec: &spec,
                none: &none,
                arity: &arity,
                ev: &mut ev,
                changed: false,
                values,
                results,
                joint,
                rec,
                work: 0,
            };
            w.expr(if xs.is_empty() { &b.expr } else { body }, &mut env);
            changed |= w.changed;
            *work += w.work;
        }
        if !changed {
            return ev;
        }
    }
}

/// The one judgment of values ([`crate::value::Values::value`], BUG-0339)
/// with the variables of `env` evaluated: a literal, a lambda, a function
/// or a static constant, or a constructor whose strict fields get values
/// (or total operations on values, the code generator builds it in a lazy
/// position right away). A global that may be an unevaluated CAF is not
/// one, nor a constructor that holds one in a strict field.
pub(crate) fn is_value(v: &crate::value::Values, e: &Expr, env: &HashSet<u32>) -> bool {
    v.value(e, &|x: &Id| env.contains(&x.id))
}

/// Which results of each function returning an unboxed tuple (CPR,
/// 06-ir.md §1.7) are evaluated at every return, so that the code does
/// not `force` them where a `case` takes the call apart (FEAT-1012: the boxed
/// fields of a strict constructor). A result is evaluated when every
/// return gives it a value ([`is_value`], through casts) or a variable
/// known to be evaluated: a parameter every call passes evaluated
/// ([`whnf_params`]), a strict `let`, a case binder, a strict or unboxed
/// field, a lazily bound value, or an evaluated result of a call taken
/// apart. A return that calls such a function shares its results. A
/// greatest fixed point; anything else in return position makes every
/// result unknown. Results of unboxed types are always evaluated. Core →
/// MIR and float-in take these results from the joint fixed point with
/// the parameters ([`whnf_params_and_results`], BUG-0339).
pub fn whnf_results(p: &Program) -> HashMap<String, Vec<bool>> {
    whnf_results_with(p, &whnf_params(p))
}

/// [`whnf_results`] given the [`whnf_params`] of `p`, for a caller that
/// has them already.
pub fn whnf_results_with(
    p: &Program,
    params: &HashMap<String, Vec<bool>>,
) -> HashMap<String, Vec<bool>> {
    whnf_results_counted(p, params, &mut 0)
}

/// [`whnf_results_with`], adding to `work` the nodes its walk visited and
/// the variables it added to its set of evaluated variables (BUG-0193;
/// Core → MIR counts the work of the joint analysis instead,
/// [`JointCost::work`]).
pub fn whnf_results_counted(
    p: &Program,
    params: &HashMap<String, Vec<bool>>,
    work: &mut u64,
) -> HashMap<String, Vec<bool>> {
    results_from(p, params, utup_results(p), None, false, work)
}

/// The greatest fixed point of [`whnf_results_counted`] at most `res`,
/// starting from it: [`utup_results`], or the last round's results of
/// [`whnf_params_and_results_counted`] (which are at or above the fixed
/// point of its new parameters). `live`: only the returns of these
/// bindings count, as in [`params_at_calls`]; the others keep their
/// results; `None` walks every binding. `joint`: with the rules of the
/// joint analysis, as in [`params_at_calls`].
fn results_from(
    p: &Program,
    params: &HashMap<String, Vec<bool>>,
    mut res: HashMap<String, Vec<bool>>,
    live: Option<&HashSet<String>>,
    joint: bool,
    work: &mut u64,
) -> HashMap<String, Vec<bool>> {
    let spec = Spec::new(p);
    let recs = rec_binders_of(p, joint, live, |b| res.contains_key(&b.name), work);
    loop {
        let mut changed = false;
        for (b, rec) in p.binds.iter().zip(&recs) {
            if live.is_some_and(|l| !l.contains(&b.name)) {
                continue;
            }
            let Some(cur) = res.get(&b.name).cloned() else {
                continue;
            };
            let (xs, body) = value_params(&b.expr);
            let mut env = HashSet::new();
            let ev = params.get(&b.name).filter(|e| e.len() == xs.len());
            for (i, x) in xs.iter().enumerate() {
                if x.ty.is_unboxed() || ev.is_some_and(|e| e[i]) {
                    env.insert(x.id.id);
                }
            }
            let mut flags = cur.clone();
            let mut w = RetWalk {
                p,
                spec: &spec,
                res: &res,
                joint,
                rec,
                work: 0,
            };
            w.ret(body, &mut env, &mut flags);
            *work += w.work;
            if flags != cur {
                res.insert(b.name.clone(), flags);
                changed = true;
            }
        }
        if !changed {
            return res;
        }
    }
}

/// [`rec_binders`] of each binding of `p` that a walk visits (one that
/// `live` names, or every one without it, and `walked`), in the order of
/// `p.binds`, adding the nodes it visits to `work`; an empty set for each
/// of the others, and for all of them outside the joint analysis
/// (`joint` false), which has no rule that needs them.
fn rec_binders_of(
    p: &Program,
    joint: bool,
    live: Option<&HashSet<String>>,
    walked: impl Fn(&TopBind) -> bool,
    work: &mut u64,
) -> Vec<HashSet<u32>> {
    p.binds
        .iter()
        .map(|b| {
            if joint && live.is_none_or(|l| l.contains(&b.name)) && walked(b) {
                rec_binders(&b.expr, work)
            } else {
                HashSet::new()
            }
        })
        .collect()
}

/// The binders of every `letrec` in `e`, at any depth (case and join
/// scrutinees, lambda bodies, right sides of `let`s), adding the nodes it
/// visits to `work` (BUG-0344). The rules of the joint analysis never add
/// one to the evaluated variables ([`scrutinee_var`], [`forced_vars`]),
/// and so neither does the rule of a lazily bound variable
/// ([`lazy_value`]: `let y = go` with `go` evaluated): Core → MIR keeps a
/// letrec binder as a known function, not as a value in WHNF, and binds
/// `y` unevaluated, so a fact through it would be one the MIR's own
/// judgment (`lazy_judged`) does not share, an internal error at the call
/// or the return. Filled once per binding before any walk: `RetWalk`
/// never walks a case's scrutinee, and [`join_fields`] reads the set
/// before `CallWalk` walks the join's scrutinee.
fn rec_binders(e: &Expr, work: &mut u64) -> HashSet<u32> {
    let mut rec = HashSet::new();
    crate::opt::walk(e, &mut |x| {
        *work += 1;
        if let Expr::Let(Bind::Rec(bs), _) = x {
            rec.extend(bs.iter().map(|(b, _)| b.id.id));
        }
    });
    rec
}

/// Whether `let b = rhs` binds a value, not a thunk, with the variables
/// of `env` evaluated: a value bound lazily ([`is_value`]) is lowered as
/// a value in a lazy position, and a value of an unboxed type is computed
/// right away. A lambda counts only in the joint analysis (`joint`, R4 of
/// BUG-0344): Core → MIR binds a non-recursive lambda as its closure, in
/// WHNF (`builds_value` of a lambda is true; a letrec function is no
/// `let`). The other analyses keep the rule of FEAT-0066, constructors
/// and literals (FEAT-1056).
fn lazy_value(
    v: &crate::value::Values,
    joint: bool,
    b: &Binder,
    rhs: &Expr,
    env: &HashSet<u32>,
) -> bool {
    (is_value(v, rhs, env) && (joint || !matches!(rhs, Expr::Lam(..)))) || b.ty.is_unboxed()
}

/// R3 of the joint analysis (BUG-0344): the variables that `let! b = rhs`
/// evaluates besides `b`, pushed onto `out`: `rhs` itself when it is a
/// variable, or each variable in a computed (strict or unboxed) field of a
/// constructor that is not a newtype's ([`Spec::evaluated_fields`]).
/// Core → MIR lowers the right side of a `let!` with `whnf`, which forces
/// such a variable (each strict field of a constructor through `whnf`)
/// and binds it in WHNF for the rest of the scope. Letrec binders (`rec`,
/// [`rec_binders`]) are left out.
fn forced_vars(spec: &Spec, rec: &HashSet<u32>, rhs: &Expr, out: &mut Vec<u32>) {
    match rhs {
        Expr::Var(x) if !rec.contains(&x.id) => out.push(x.id),
        Expr::Con(c, ts, args) => {
            let Some(computed) = spec.evaluated_fields(c, ts) else {
                return;
            };
            for (a, comp) in args.iter().zip(computed) {
                if comp
                    && let Expr::Var(x) = a
                    && !rec.contains(&x.id)
                {
                    out.push(x.id);
                }
            }
        }
        _ => {}
    }
}

/// R2 of the joint analysis (BUG-0344): the variable that `case s of …`
/// evaluates before its alternatives, when `s` is a plain variable (not
/// one under a cast) that is not a letrec binder (`rec`, [`rec_binders`]).
/// Core → MIR lowers the scrutinee with `whnf`, which forces the variable
/// and binds it in WHNF for every alternative. Not for a case that takes
/// an unboxed tuple apart ([`single_utup`]), whose scrutinee is never a
/// variable.
fn scrutinee_var(s: &Expr, rec: &HashSet<u32>) -> Option<u32> {
    match s {
        Expr::Var(x) if !rec.contains(&x.id) => Some(x.id),
        _ => None,
    }
}

/// Whether `case s of alts` takes a newtype apart with a scrutinee whose
/// force the simplifier may drop (the joint analysis, BUG-0344). Core →
/// MIR forces the scrutinee of every `case`, a newtype's too, but the
/// simplifier turns a newtype constructor into a cast and
/// `case (cast x N) as b of N g -> e` into `e[b := cast x N, g := cast x F]`
/// (`Simp::case`), which forces nothing. A fact through the case binder,
/// the newtype's field or the scrutinized variable would then let a seed
/// (`opt::seed_params`) drop the callee's own force of an argument that
/// may be any thunk, against invariant (I) (06-ir.md §1.9). So the joint
/// walks add none of them for such a `case`, unless the scrutinee, under
/// casts and newtype constructors, is a variable of `env`: it is evaluated
/// before the `case`, and so is its cast. Weaker than MIR's judgment, so
/// always safe for the guard. The alternatives of other data types are
/// not touched: their force stays.
fn unforced_newtype_case(spec: &Spec, s: &Expr, alts: &[Alt], env: &HashSet<u32>) -> bool {
    let newtype = |c: &str| spec.p.ctor(c).is_some_and(|(d, _)| d.newtype);
    if !alts
        .iter()
        .any(|a| matches!(&a.con, AltCon::Con(c, _) if newtype(c.as_str())))
    {
        return false;
    }
    let mut s = s;
    loop {
        match s {
            Expr::Cast(x, _) => s = x,
            Expr::Con(c, _, args) if args.len() == 1 && newtype(c.as_str()) => s = &args[0],
            Expr::Var(x) => return !env.contains(&x.id),
            _ => return true,
        }
    }
}

/// The fields and the right side of the alternative of a `case` that
/// takes an unboxed tuple apart: one alternative, of an unboxed tuple, as
/// Core → MIR's `case` hands it to `case_multi`.
fn single_utup(alts: &[Alt]) -> Option<(&[Binder], &Expr)> {
    match alts {
        [
            Alt {
                con: AltCon::Con(c, fs),
                rhs,
            },
        ] if crate::cpr::is_utup(c) => Some((fs.as_slice(), rhs)),
        _ => None,
    }
}

/// R1 of the joint analysis (BUG-0344, FEAT-1055): which fields of the
/// product join `scrut` (a `case` takes it apart, and it is no saturated
/// call of a function returning an unboxed tuple: `taken_results` gives
/// nothing) every tail gives evaluated, of its `n` fields. The tails are
/// walked as Core → MIR's `join_into` lowers them, each a jump to the join
/// whose parameter is bound in WHNF only when every jump passes it
/// evaluated by `lazy_judged` (BUG-0344's part A): a field of a tail
/// `UTup<n> ā` counts when `ā[i]` is a variable in `env` or a value
/// ([`is_value`], the judgment of a call argument, which implies
/// `lazy_judged`'s), and a tail that is a call counts none of its boxed
/// fields (`join_into` takes no result facts there). On the way, the
/// bindings and alternatives add their variables as the walks do, with the
/// joint rules: `env` is the same afterwards. `taken`: the result facts of
/// a call taken apart ([`taken_results`]) for a nested tuple; a nested
/// join is walked the same way. The unboxed fields count anyway (the
/// caller adds them), as values of an unboxed type cannot be thunks.
fn join_fields(
    spec: &Spec,
    rec: &HashSet<u32>,
    taken: &dyn Fn(&Expr) -> Option<Vec<bool>>,
    scrut: &Expr,
    n: usize,
    env: &mut HashSet<u32>,
    work: &mut u64,
) -> Vec<bool> {
    let mut w = JoinWalk {
        spec,
        rec,
        taken,
        work: 0,
    };
    let mut ok = vec![true; n];
    w.tails(scrut, env, &mut ok);
    *work += w.work;
    ok
}

/// The walk of [`join_fields`] over the tails of a product join.
struct JoinWalk<'a> {
    spec: &'a Spec<'a>,
    rec: &'a HashSet<u32>,
    taken: &'a dyn Fn(&Expr) -> Option<Vec<bool>>,
    /// Nodes visited and variables added to `env`.
    work: u64,
}

impl JoinWalk<'_> {
    /// Walks the tails of `e` with `xs` added to `env`, then takes out
    /// again those that were not there before.
    fn tails_with(&mut self, e: &Expr, env: &mut HashSet<u32>, xs: &[u32], ok: &mut [bool]) {
        self.work += 1 + xs.len() as u64;
        let added: Vec<u32> = xs.iter().copied().filter(|x| env.insert(*x)).collect();
        self.tails(e, env, ok);
        for x in added {
            env.remove(&x);
        }
    }

    /// Clears `ok[i]` for each field `i` that a tail of `e` may give
    /// unevaluated; `env` is the same afterwards.
    fn tails(&mut self, e: &Expr, env: &mut HashSet<u32>, ok: &mut [bool]) {
        self.work += 1;
        match e {
            Expr::Let(Bind::NonRec(b, rhs), body) => {
                if lazy_value(&self.spec.values, true, b, rhs, env) {
                    self.tails_with(body, env, &[b.id.id], ok);
                } else {
                    self.tails(body, env, ok);
                }
            }
            Expr::Let(Bind::Rec(_), body) => self.tails(body, env, ok),
            Expr::LetStrict(b, rhs, body) => {
                let mut xs = vec![b.id.id];
                forced_vars(self.spec, self.rec, rhs, &mut xs);
                self.tails_with(body, env, &xs, ok);
            }
            Expr::Case(s, cb, _, alts) => {
                let scrut: &Expr = s;
                if let Some((fs, rhs)) = single_utup(alts) {
                    // A nested tuple: the fields as the walks add them, the
                    // results of a call taken apart or the fields of a
                    // join, and the unboxed ones.
                    let inner = (self.taken)(scrut).unwrap_or_else(|| {
                        let mut inner = vec![true; fs.len()];
                        self.tails(scrut, env, &mut inner);
                        inner
                    });
                    let mut xs: Vec<u32> = fs
                        .iter()
                        .zip(&inner)
                        .filter(|(_, evaluated)| **evaluated)
                        .map(|(f, _)| f.id.id)
                        .collect();
                    xs.extend(fs.iter().filter(|f| f.ty.is_unboxed()).map(|f| f.id.id));
                    self.tails_with(rhs, env, &xs, ok);
                } else {
                    // A newtype `case` whose force the simplifier may drop
                    // adds nothing ([`unforced_newtype_case`]).
                    let opaque = unforced_newtype_case(self.spec, scrut, alts, env);
                    let mut xs = Vec::new();
                    if !opaque {
                        xs.push(cb.id.id);
                        xs.extend(scrutinee_var(scrut, self.rec));
                    }
                    for a in alts {
                        let mut ys = xs.clone();
                        if let AltCon::Con(c, fs) = &a.con {
                            ys.extend(
                                self.spec
                                    .evaluated_binders(c, fs)
                                    .iter()
                                    .filter(|f| !opaque || f.ty.is_unboxed())
                                    .map(|f| f.id.id),
                            );
                        }
                        self.tails_with(&a.rhs, env, &ys, ok);
                    }
                }
            }
            Expr::Cast(x, _) | Expr::TyLam(_, _, x) => self.tails(x, env, ok),
            Expr::Panic(..) => {}
            Expr::Con(c, ts, args) if crate::cpr::is_utup(c) => {
                for (i, a) in args.iter().enumerate() {
                    let unboxed = ts.get(i).is_some_and(Type::is_unboxed);
                    if !unboxed
                        && !is_value(&self.spec.values, a, env)
                        && let Some(f) = ok.get_mut(i)
                    {
                        *f = false;
                    }
                }
            }
            // A call returning the tuple: only its unboxed results count
            // at the join (MIR's `join_into` takes no result facts there).
            _ => ok.iter_mut().for_each(|f| *f = false),
        }
    }
}

/// Every result of every function returning an unboxed tuple, evaluated:
/// where the greatest fixed points start.
fn utup_results(p: &Program) -> HashMap<String, Vec<bool>> {
    let mut res: HashMap<String, Vec<bool>> = HashMap::new();
    for b in &p.binds {
        let mut t = &b.ty;
        while let Type::Forall(_, _, x) | Type::Fun(_, _, x) = t {
            t = x;
        }
        if let Type::Con(c, ts) = t
            && crate::cpr::is_utup(c)
        {
            res.insert(b.name.clone(), vec![true; ts.len()]);
        }
    }
    res
}

/// The results in `res` of the function returning an unboxed tuple that
/// `e` calls saturated (after the bindings Core Lint allows before it);
/// `arity` gives the number of parameters of a top-level function, as
/// [`value_params`] counts them, and the arguments are taken through the
/// type applications between them ([`value_spine`]), as Core → MIR's
/// `case_multi` takes the call apart (BUG-0339).
pub(crate) fn taken_results<'r>(
    e: &Expr,
    arity: impl Fn(&str) -> Option<usize>,
    res: &'r HashMap<String, Vec<bool>>,
) -> Option<&'r Vec<bool>> {
    let mut e = e;
    while let Expr::Let(_, b) | Expr::LetStrict(_, _, b) = e {
        e = b;
    }
    let (h, args) = value_spine(e);
    let Expr::Global(g) = h else { return None };
    (arity(g.as_str())? == args.len())
        .then(|| res.get(g.as_str()))
        .flatten()
}

/// The walk of [`whnf_results`] over the returns of a function body.
struct RetWalk<'a> {
    p: &'a Program,
    spec: &'a Spec<'a>,
    res: &'a HashMap<String, Vec<bool>>,
    /// With the rules of the joint analysis ([`params_at_calls`]).
    joint: bool,
    /// The letrec binders of the binding walked ([`rec_binders`]).
    rec: &'a HashSet<u32>,
    /// Nodes visited and variables added to `env` (BUG-0193).
    work: u64,
}

impl RetWalk<'_> {
    /// The results of the function returning an unboxed tuple that `e`
    /// calls saturated (after the bindings Core Lint allows before it).
    fn call(&self, e: &Expr) -> Option<&Vec<bool>> {
        let p = self.p;
        taken_results(
            e,
            |g| p.bind(g).map(|b| value_params(&b.expr).0.len()),
            self.res,
        )
    }

    /// Walks `e` with `x` added to `env`, then takes `x` out again unless
    /// it was there before (as `CallWalk::expr_with`).
    fn ret_with(&mut self, e: &Expr, env: &mut HashSet<u32>, x: u32, flags: &mut [bool]) {
        self.work += 1;
        let added = env.insert(x);
        self.ret(e, env, flags);
        if added {
            env.remove(&x);
        }
    }

    /// [`RetWalk::ret_with`] with several variables.
    fn ret_with_all(&mut self, e: &Expr, env: &mut HashSet<u32>, xs: &[u32], flags: &mut [bool]) {
        self.work += xs.len() as u64;
        let added: Vec<u32> = xs.iter().copied().filter(|x| env.insert(*x)).collect();
        self.ret(e, env, flags);
        for x in added {
            env.remove(&x);
        }
    }

    /// The fields of the product join `s` that every tail gives evaluated
    /// ([`join_fields`]).
    fn join_fields(&mut self, s: &Expr, n: usize, env: &mut HashSet<u32>) -> Vec<bool> {
        let (p, res) = (self.p, self.res);
        let taken = move |e: &Expr| {
            taken_results(e, |g| p.bind(g).map(|b| value_params(&b.expr).0.len()), res).cloned()
        };
        join_fields(self.spec, self.rec, &taken, s, n, env, &mut self.work)
    }

    /// Walks the returns of `e`; `env` (the evaluated variables in scope)
    /// is the same afterwards. The alternatives of a `case` add their
    /// fields and take them out again instead of copying the set, which a
    /// chain of `n` nested `case`s did `n` times (BUG-0193).
    fn ret(&mut self, e: &Expr, env: &mut HashSet<u32>, flags: &mut [bool]) {
        self.work += 1;
        match e {
            Expr::Let(Bind::NonRec(b, r), body) => {
                // Lowered as a value in a lazy position, not a thunk.
                if lazy_value(&self.spec.values, self.joint, b, r, env) {
                    self.ret_with(body, env, b.id.id, flags);
                } else {
                    self.ret(body, env, flags);
                }
            }
            Expr::Let(Bind::Rec(_), body) => self.ret(body, env, flags),
            Expr::LetStrict(b, r, body) => {
                // R3: what the `let!` forces (the joint analysis).
                let mut xs = Vec::new();
                if self.joint {
                    forced_vars(self.spec, self.rec, r, &mut xs);
                }
                if xs.is_empty() {
                    self.ret_with(body, env, b.id.id, flags);
                } else {
                    xs.push(b.id.id);
                    self.ret_with_all(body, env, &xs, flags);
                }
            }
            Expr::Case(s, cb, _, alts) => {
                // A newtype `case` whose force the simplifier may drop
                // adds nothing (the joint analysis, [`unforced_newtype_case`]).
                let opaque = self.joint && unforced_newtype_case(self.spec, s, alts, env);
                let scrut_added = !opaque && env.insert(cb.id.id);
                let mut taken = self.call(s).cloned();
                // R1: the fields of a product join (the joint analysis).
                if self.joint
                    && taken.is_none()
                    && let Some((fs, _)) = single_utup(alts)
                {
                    taken = Some(self.join_fields(s, fs.len(), env));
                }
                // R2: the variable scrutinized, evaluated in every
                // alternative (the joint analysis).
                let r2 = self.joint && !opaque && single_utup(alts).is_none();
                let forced = scrutinee_var(s, self.rec).filter(|x| r2 && env.insert(*x));
                for a in alts {
                    let mut added = Vec::new();
                    if let AltCon::Con(c, fs) = &a.con {
                        if crate::cpr::is_utup(c) {
                            for (i, f) in fs.iter().enumerate() {
                                let known = taken.as_ref().is_some_and(|t| t.get(i) == Some(&true));
                                if (known || f.ty.is_unboxed()) && env.insert(f.id.id) {
                                    added.push(f.id.id);
                                }
                            }
                        } else {
                            for f in self.spec.evaluated_binders(c, fs) {
                                if (!opaque || f.ty.is_unboxed()) && env.insert(f.id.id) {
                                    added.push(f.id.id);
                                }
                            }
                        }
                    }
                    self.work += added.len() as u64;
                    self.ret(&a.rhs, env, flags);
                    for x in added {
                        env.remove(&x);
                    }
                }
                if let Some(x) = forced {
                    env.remove(&x);
                }
                if scrut_added {
                    env.remove(&cb.id.id);
                }
            }
            Expr::Panic(..) => {}
            Expr::Cast(x, _) => self.ret(x, env, flags),
            Expr::Con(c, ts, args) if crate::cpr::is_utup(c) => {
                for (i, a) in args.iter().enumerate() {
                    let unboxed = ts.get(i).is_some_and(Type::is_unboxed);
                    if !unboxed
                        && !value_through_casts(&self.spec.values, a, env)
                        && let Some(f) = flags.get_mut(i)
                    {
                        *f = false;
                    }
                }
            }
            e => match self.call(e) {
                Some(g) if g.len() == flags.len() => {
                    for (f, v) in flags.iter_mut().zip(g) {
                        *f &= *v;
                    }
                }
                _ => flags.iter_mut().for_each(|f| *f = false),
            },
        }
    }
}

/// [`is_value`] behind casts (the zeros of the other constructors of a
/// sum are casts of a literal).
pub(crate) fn value_through_casts(v: &crate::value::Values, e: &Expr, env: &HashSet<u32>) -> bool {
    match e {
        Expr::Cast(x, _) => value_through_casts(v, x, env),
        e => is_value(v, e, env),
    }
}

struct CallWalk<'a> {
    spec: &'a Spec<'a>,
    none: &'a HashSet<u32>,
    arity: &'a HashMap<&'a str, usize>,
    ev: &'a mut HashMap<String, Vec<bool>>,
    changed: bool,
    /// Only values count (not speculatable expressions).
    values: bool,
    /// The evaluated results of the functions returning unboxed tuples
    /// ([`whnf_params_and_results`]), if known.
    results: Option<&'a HashMap<String, Vec<bool>>>,
    /// With the rules of the joint analysis ([`params_at_calls`]).
    joint: bool,
    /// The letrec binders of the binding walked ([`rec_binders`]).
    rec: &'a HashSet<u32>,
    /// Nodes visited and variables added to `env` (BUG-0129).
    work: u64,
}

impl CallWalk<'_> {
    fn is_value(&self, e: &Expr, env: &HashSet<u32>) -> bool {
        is_value(&self.spec.values, e, env)
    }

    fn clear(&mut self, f: &str, from: usize) {
        if let Some(e) = self.ev.get_mut(f) {
            for x in e.iter_mut().skip(from) {
                if *x {
                    *x = false;
                    self.changed = true;
                }
            }
        }
    }

    /// Walks `e` with `x` added to `env`, then takes `x` out again unless
    /// it was there before. `expr` leaves `env` as it found it, and a walk
    /// only ever adds to the set, so every read inside `e` sees the same set
    /// as with a copy of `env` that has `x`; this way the set is not copied
    /// at every binding. The bindings of a list literal nest as deep as it
    /// is long, and the copies took time and memory in the square of that
    /// (BUG-0129).
    fn expr_with(&mut self, e: &Expr, env: &mut HashSet<u32>, x: u32) {
        self.work += 1;
        let added = env.insert(x);
        self.expr(e, env);
        if added {
            env.remove(&x);
        }
    }

    /// [`CallWalk::expr_with`] with several variables.
    fn expr_with_all(&mut self, e: &Expr, env: &mut HashSet<u32>, xs: &[u32]) {
        self.work += xs.len() as u64;
        let added: Vec<u32> = xs.iter().copied().filter(|x| env.insert(*x)).collect();
        self.expr(e, env);
        for x in added {
            env.remove(&x);
        }
    }

    /// The fields of the product join `scrut` that every tail gives
    /// evaluated ([`join_fields`]).
    fn join_fields(&mut self, scrut: &Expr, n: usize, env: &mut HashSet<u32>) -> Vec<bool> {
        let (arity, results) = (self.arity, self.results);
        let taken = move |e: &Expr| {
            results
                .and_then(|r| taken_results(e, |g| arity.get(g).copied(), r))
                .cloned()
        };
        join_fields(self.spec, self.rec, &taken, scrut, n, env, &mut self.work)
    }

    /// Walks `e`; `env` (the evaluated variables in scope) is the same
    /// afterwards.
    fn expr(&mut self, e: &Expr, env: &mut HashSet<u32>) {
        self.work += 1;
        match e {
            Expr::Global(g) => self.clear(g, 0),
            Expr::App(..) => {
                // Through the type applications between the arguments
                // (`f a @T b`), with the arity of `value_params`: the
                // saturated calls of Core → MIR (BUG-0339).
                let (head, args) = value_spine(e);
                match head {
                    Expr::Global(g)
                        if self.arity.get(g.as_str()).is_some_and(|&k| args.len() >= k) =>
                    {
                        let k = self.arity[g.as_str()];
                        for (i, a) in args.iter().take(k).enumerate() {
                            let ok = match a {
                                Expr::Var(x) => env.contains(&x.id),
                                _ if self.values => self.is_value(a, env),
                                _ => self.spec.ok(a, env, self.none, SPEC_SIZE),
                            };
                            if !ok
                                && let Some(v) = self.ev.get_mut(g.as_str())
                                && v[i]
                            {
                                v[i] = false;
                                self.changed = true;
                            }
                        }
                    }
                    _ => self.expr(head, env),
                }
                for a in args {
                    self.expr(a, env);
                }
            }
            Expr::TyApp(f, _) | Expr::Cast(f, _) | Expr::TyLam(_, _, f) => self.expr(f, env),
            // A value of an unboxed type cannot be a thunk.
            Expr::Lam(x, b) if x.ty.is_unboxed() => self.expr_with(b, env, x.id.id),
            Expr::Lam(_, b) => self.expr(b, env),
            Expr::Con(_, _, args) | Expr::Prim(_, _, args) | Expr::Extern(_, args) => {
                for a in args {
                    self.expr(a, env);
                }
            }
            Expr::Let(bind, body) => match bind {
                Bind::NonRec(b, rhs) => {
                    self.expr(rhs, env);
                    // A constructor or literal bound lazily is no thunk,
                    // and an unboxed value is computed right away (in the
                    // joint analysis a lambda too, R4).
                    if lazy_value(&self.spec.values, self.joint, b, rhs, env) {
                        self.expr_with(body, env, b.id.id);
                    } else {
                        self.expr(body, env);
                    }
                }
                Bind::Rec(bs) => {
                    for (_, rhs) in bs {
                        self.expr(rhs, env);
                    }
                    self.expr(body, env);
                }
            },
            Expr::LetStrict(b, rhs, body) => {
                self.expr(rhs, env);
                // R3: what the `let!` forces (the joint analysis).
                let mut xs = Vec::new();
                if self.joint {
                    forced_vars(self.spec, self.rec, rhs, &mut xs);
                }
                if xs.is_empty() {
                    self.expr_with(body, env, b.id.id);
                } else {
                    xs.push(b.id.id);
                    self.expr_with_all(body, env, &xs);
                }
            }
            Expr::Case(scrut, b, _, alts) => {
                self.expr(scrut, env);
                // A newtype `case` whose force the simplifier may drop
                // adds nothing (the joint analysis, [`unforced_newtype_case`]).
                let opaque = self.joint && unforced_newtype_case(self.spec, scrut, alts, env);
                let scrut_added = !opaque && env.insert(b.id.id);
                let arity = self.arity;
                let mut taken = self
                    .results
                    .and_then(|r| taken_results(scrut, |g| arity.get(g).copied(), r))
                    .cloned();
                // R1: the fields of a product join (the joint analysis).
                if self.joint
                    && taken.is_none()
                    && let Some((fs, _)) = single_utup(alts)
                {
                    taken = Some(self.join_fields(scrut, fs.len(), env));
                }
                // R2: the variable scrutinized, evaluated in every
                // alternative (the joint analysis).
                let r2 = self.joint && !opaque && single_utup(alts).is_none();
                let forced = scrutinee_var(scrut, self.rec).filter(|x| r2 && env.insert(*x));
                for a in alts {
                    // The field of a newtype is the evaluated scrutinee, a
                    // strict field was evaluated before construction, and
                    // a value of an unboxed type cannot be a thunk. A
                    // field of an unboxed tuple is what the call returns.
                    let mut added = Vec::new();
                    if let AltCon::Con(c, fs) = &a.con {
                        if crate::cpr::is_utup(c)
                            && let Some(t) = &taken
                        {
                            for (f, ok) in fs.iter().zip(t) {
                                if *ok && env.insert(f.id.id) {
                                    added.push(f.id.id);
                                }
                            }
                        }
                        for f in self.spec.evaluated_binders(c, fs) {
                            if (!opaque || f.ty.is_unboxed()) && env.insert(f.id.id) {
                                added.push(f.id.id);
                            }
                        }
                    }
                    self.work += added.len() as u64;
                    self.expr(&a.rhs, env);
                    for x in added {
                        env.remove(&x);
                    }
                }
                if let Some(x) = forced {
                    env.remove(&x);
                }
                if scrut_added {
                    env.remove(&b.id.id);
                }
            }
            Expr::Var(_) | Expr::Lit(_) | Expr::Panic(..) => {}
        }
    }
}

/// The constructor and field type of a box type.
pub(crate) fn box_of(p: &Program, t: &Type) -> Option<(String, Type)> {
    let Type::Con(d, args) = t else { return None };
    if !args.is_empty() {
        return None;
    }
    let d = p.data(d)?;
    if d.linear || d.newtype || d.ctors.len() != 1 {
        return None;
    }
    let k = &d.ctors[0];
    if k.fields.len() != 1 || !k.strict[0] || !k.fields[0].is_unboxed() {
        return None;
    }
    Some((k.name.clone(), k.fields[0].clone()))
}

/// The representation of `t` behind newtypes (not linear ones): the field
/// type of the newtype, repeatedly; `None` when `t` is not a newtype (or a
/// newtype that contains itself).
pub(crate) fn newtype_rep(p: &Program, t: &Type) -> Option<Type> {
    let mut cur = t.clone();
    for depth in 0..16 {
        let Type::Con(d, args) = &cur else {
            return (depth > 0).then_some(cur);
        };
        let Some(dd) = p.data(d) else {
            return (depth > 0).then_some(cur);
        };
        if !dd.newtype
            || dd.linear
            || dd.ctors.len() != 1
            || dd.ctors[0].fields.len() != 1
            || dd.params.len() != args.len()
        {
            return (depth > 0).then_some(cur);
        }
        let s: Vec<(TyVar, Type)> = dd
            .params
            .iter()
            .map(|(v, _)| v.clone())
            .zip(args.iter().cloned())
            .collect();
        cur = dd.ctors[0].fields[0].subst_all(&s);
    }
    None
}

/// The box of `t` (see [`box_of`]), also behind newtypes (FEAT-0061: a
/// newtype costs nothing): the box and the type to cast `t` to before
/// taking it apart (`None` when `t` is the box type itself).
pub(crate) fn box_via(p: &Program, t: &Type) -> Option<((String, Type), Option<Type>)> {
    if let Some(b) = box_of(p, t) {
        return Some((b, None));
    }
    let r = newtype_rep(p, t)?;
    box_of(p, &r).map(|b| (b, Some(r)))
}

/// Every return of `e` builds constructor `k` (or diverges, or calls
/// `f` itself with at least `n` arguments).
fn returns_con(e: &Expr, k: &str, f: &str, n: usize, boxed: &HashSet<u32>) -> bool {
    match e {
        Expr::Con(c, _, _) => c == k,
        // A parameter that the worker receives unboxed.
        Expr::Var(x) => boxed.contains(&x.id),
        // To or from a newtype of the box.
        Expr::Cast(x, _) => returns_con(x, k, f, n, boxed),
        Expr::Panic(..) => true,
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => returns_con(b, k, f, n, boxed),
        Expr::Case(_, _, _, alts) => alts.iter().all(|a| returns_con(&a.rhs, k, f, n, boxed)),
        Expr::App(..) => is_self_call(e, f, n),
        _ => false,
    }
}

fn is_self_call(e: &Expr, f: &str, n: usize) -> bool {
    let (h, args) = e.collect_args();
    let mut h = h;
    while let Expr::TyApp(x, _) = h {
        h = x;
    }
    matches!(h, Expr::Global(g) if g == f) && args.len() == n
}

/// The constructor, type arguments and field types of a product type
/// (see the module documentation); box types are left to [`box_of`].
fn prod_of(p: &Program, t: &Type) -> Option<Unbox> {
    let Type::Con(d, args) = t else { return None };
    let d = p.data(d)?;
    if d.linear || d.newtype || d.ctors.len() != 1 || d.params.len() != args.len() {
        return None;
    }
    let k = &d.ctors[0];
    if k.fields.is_empty() || k.fields.len() > 8 || box_of(p, t).is_some() {
        return None;
    }
    let s: Vec<(TyVar, Type)> = d
        .params
        .iter()
        .map(|(v, _)| v.clone())
        .zip(args.iter().cloned())
        .collect();
    Some(Unbox {
        con: k.name.clone(),
        targs: args.clone(),
        fields: k.fields.iter().map(|f| f.subst_all(&s)).collect(),
        via: None,
    })
}

/// Every occurrence of `x` in `e` is the scrutinee of a `case` or argument
/// `pos` of a self-call `f` with `n` arguments; in a loop (a function with
/// self-calls) also a return of `x` (reboxed once, when the loop ends).
fn only_scrutinized(e: &Expr, x: u32, f: &str, pos: usize, n: usize) -> bool {
    let mut all = 0usize;
    let mut ok = 0usize;
    let mut loops = false;
    crate::opt::walk(e, &mut |s| match s {
        Expr::Var(v) if v.id == x => all += 1,
        Expr::Case(sc, ..) if matches!(&**sc, Expr::Var(v) if v.id == x) => ok += 1,
        Expr::App(..) if is_self_call(s, f, n) => {
            loops = true;
            let (_, args) = s.collect_args();
            if matches!(args[pos], Expr::Var(v) if v.id == x) {
                ok += 1;
            }
        }
        _ => {}
    });
    if loops {
        ok += returns_of(e, x);
    }
    all == ok
}

/// Parameter `x` (position `pos` of `f`'s `n`) is *absent*: it occurs only
/// as argument `pos` of saturated self-calls, or not at all (FEAT-0061: the
/// token of a borrow, a parameter whose uses were inlined away). The
/// worker does without it.
fn absent(e: &Expr, x: u32, f: &str, pos: usize, n: usize) -> bool {
    let mut all = 0usize;
    let mut ok = 0usize;
    crate::opt::walk(e, &mut |s| match s {
        Expr::Var(v) if v.id == x => all += 1,
        Expr::App(..) if is_self_call(s, f, n) => {
            let (_, args) = s.collect_args();
            if matches!(args[pos], Expr::Var(v) if v.id == x) {
                ok += 1;
            }
        }
        _ => {}
    });
    all == ok
}

/// The returns of `e` that are the variable `x`.
fn returns_of(e: &Expr, x: u32) -> usize {
    match e {
        Expr::Var(v) => usize::from(v.id == x),
        Expr::Let(_, b) | Expr::LetStrict(_, _, b) => returns_of(b, x),
        Expr::Case(_, _, _, alts) => alts.iter().map(|a| returns_of(&a.rhs, x)).sum(),
        _ => 0,
    }
}

/// How a parameter is unboxed: its constructor (with type arguments) and
/// the types of the fields the worker takes instead.
#[derive(Clone)]
struct Unbox {
    con: String,
    targs: Vec<Type>,
    fields: Vec<Type>,
    /// The box type behind the parameter's newtype, if it is one.
    via: Option<Type>,
}

impl Unbox {
    fn of_box(((con, ft), via): ((String, Type), Option<Type>)) -> Unbox {
        Unbox {
            con,
            targs: Vec::new(),
            fields: vec![ft],
            via,
        }
    }

    /// `x` (of the parameter's type) as a value of the constructor's type.
    fn scrutinee(&self, x: Expr) -> Expr {
        match &self.via {
            Some(t) => Expr::Cast(Box::new(x), t.clone()),
            None => x,
        }
    }
}

/// What the worker of a function unboxes.
struct Plan {
    name: String,
    worker: String,
    tvs: Vec<(TyVar, Kind)>,
    params: Vec<Binder>,
    /// For each parameter: how it is unboxed, if it is.
    unbox: Vec<Option<Unbox>>,
    /// For each parameter: whether the worker does without it.
    absent: Vec<bool>,
    /// The result's box when the result is unboxed (CPR), and the box type
    /// when the result is a newtype of it.
    cpr: Option<(String, Type)>,
    cpr_via: Option<Type>,
    res: Type,
}

/// Whether `name` has a form the splits give their workers: a last
/// `$`-segment `w` (worker/wrapper, `f$w`), `c` or `c<N>` (CPR, `f$c`,
/// `f$c2`) or `io` (state-token workers, `f$io`). Worker/wrapper, CPR and
/// the inliner tell workers and wrappers by these names, so no other pass
/// makes a name of this form ([`crate::strict::lifted_name`], BUG-0284,
/// ADR-362).
pub fn is_split_form(name: &str) -> bool {
    let Some((_, last)) = name.rsplit_once('$') else {
        return false;
    };
    match last.strip_prefix('c') {
        Some(n) => n.bytes().all(|d| d.is_ascii_digit()),
        None => last == "w" || last == "io",
    }
}

/// Splits the eligible top-level functions into workers and wrappers.
/// Returns the number of functions split.
pub fn worker_wrapper(p: &mut Program, next: &mut u32) -> usize {
    let strict = strictness(p);
    let evaluated = evaluated_params(p);
    let mut plans = Vec::new();
    for b in &p.binds {
        // Wrappers, already split in an earlier round. A worker can be split
        // again: its arguments may have become values since (FEAT-0068). Each
        // split removes a box, so this stops.
        if b.name == "main" || p.bind(&format!("{}$w", b.name)).is_some() {
            continue;
        }
        let (tvs, xs, body) = split_fun(&b.expr);
        if xs.is_empty() {
            continue;
        }
        // Linear parameters stay as they are; absent parameters are left
        // out even then.
        let all_many = xs.iter().all(|x| x.mult == Mult::Many);
        let Some((_, st)) = strict.get(&b.name) else {
            continue;
        };
        let ev = evaluated.get(&b.name);
        let n = xs.len();
        // A state token (`Unit#`) stays, and so does one parameter at
        // least: a worker without parameters would be a CAF, evaluated once.
        // Unboxed parameters stay too (the worker binds an absent one to a
        // `panic` that is never evaluated, which only a lazy `let` can do).
        let mut absent: Vec<bool> = xs
            .iter()
            .enumerate()
            .map(|(i, x)| {
                x.mult == Mult::Many && !x.ty.is_unboxed() && absent(body, x.id.id, &b.name, i, n)
            })
            .collect();
        if absent.iter().all(|a| *a) {
            absent[n - 1] = false;
        }
        let unbox: Vec<Option<Unbox>> = xs
            .iter()
            .zip(st)
            .enumerate()
            .map(|(i, (x, s))| {
                if !all_many || absent[i] || !(*s || ev.is_some_and(|e| e[i])) {
                    return None;
                }
                box_via(p, &x.ty).map(Unbox::of_box).or_else(|| {
                    prod_of(p, &x.ty).filter(|_| only_scrutinized(body, x.id.id, &b.name, i, n))
                })
            })
            .collect();
        // The result type after the parameters.
        // The signature's type variables are those of the `Λ`s (which
        // `uniquify` may have renamed).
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
        let mut res = &ty;
        let mut ok = true;
        for _ in 0..xs.len() {
            match res {
                Type::Fun(_, _, r) => res = r,
                _ => ok = false,
            }
        }
        if !ok {
            continue;
        }
        let cpr = box_via(p, res).filter(|_| all_many).filter(|((k, _), _)| {
            let boxed: HashSet<u32> = xs
                .iter()
                .zip(&unbox)
                .filter(|(_, u)| {
                    u.as_ref()
                        .is_some_and(|u| u.con == *k && u.fields.len() == 1)
                })
                .map(|(x, _)| x.id.id)
                .collect();
            returns_con(body, k, &b.name, xs.len(), &boxed)
        });
        if cpr.is_none() && unbox.iter().all(Option::is_none) && !absent.contains(&true) {
            continue;
        }
        let (cpr, cpr_via) = match cpr {
            Some((b, via)) => (Some(b), via),
            None => (None, None),
        };
        plans.push(Plan {
            name: b.name.clone(),
            worker: format!("{}$w", b.name),
            tvs,
            params: xs,
            unbox,
            absent,
            cpr,
            cpr_via,
            res: res.clone(),
        });
    }
    let n = plans.len();
    for plan in plans {
        let i = p.binds.iter().position(|b| b.name == plan.name).unwrap();
        let (_, _, body) = split_fun(&p.binds[i].expr);
        let body = body.clone();
        let fresh = |next: &mut u32, name: &str| {
            let id = Id::new(name, *next);
            *next += 1;
            id
        };
        // Worker parameters: the unboxed fields replace the boxes.
        let mut wparams = Vec::new();
        let mut rebox = Vec::new();
        let mut gone = Vec::new();
        for ((x, u), ab) in plan.params.iter().zip(&plan.unbox).zip(&plan.absent) {
            if *ab {
                gone.push(x.clone());
                continue;
            }
            match u {
                Some(u) => {
                    let ubs: Vec<Binder> = u
                        .fields
                        .iter()
                        .map(|ft| Binder::new(fresh(next, &x.id.name), Mult::Many, ft.clone()))
                        .collect();
                    let ids: Vec<Id> = ubs.iter().map(|b| b.id.clone()).collect();
                    rebox.push((x.clone(), u.clone(), ids));
                    wparams.extend(ubs);
                }
                None => wparams.push(x.clone()),
            }
        }
        let wres = match &plan.cpr {
            Some((_, ft)) => ft.clone(),
            None => plan.res.clone(),
        };
        let mut wbody = match &plan.cpr {
            Some((k, ft)) => {
                let m: HashMap<u32, Id> = rebox
                    .iter()
                    .filter(|(_, u, ids)| u.con == *k && ids.len() == 1)
                    .map(|(x, _, ids)| (x.id.id, ids[0].clone()))
                    .collect();
                unbox_returns(body, ft, &plan, &m, next)
            }
            None => body,
        };
        for (x, u, ids) in rebox.into_iter().rev() {
            let mut con = Expr::Con(u.con, u.targs, ids.into_iter().map(Expr::Var).collect());
            if u.via.is_some() {
                con = Expr::Cast(Box::new(con), x.ty.clone());
            }
            wbody = Expr::Let(Bind::NonRec(x, Box::new(con)), Box::new(wbody));
        }
        // An absent parameter is only passed to the wrapper in self-calls,
        // which drops it: once the wrapper is inlined, the binding is dead.
        for x in gone {
            let ty = x.ty.clone();
            let never = Expr::Panic("absent argument".into(), ty);
            wbody = Expr::Let(Bind::NonRec(x, Box::new(never)), Box::new(wbody));
        }
        let wty = fun_type(&plan.tvs, &wparams, &wres);
        let wexpr = abstract_fun(&plan.tvs, &wparams, wbody);
        // Wrapper: unbox the arguments, call the worker, box the result.
        let wparams_w: Vec<Binder> = plan
            .params
            .iter()
            .map(|x| Binder::new(fresh(next, &x.id.name), x.mult, x.ty.clone()))
            .collect();
        let mut call = Expr::Global(plan.worker.clone());
        for (v, _) in &plan.tvs {
            call = Expr::TyApp(Box::new(call), Type::Var(v.clone()));
        }
        let mut cases = Vec::new();
        let mut args = Vec::new();
        for ((x, u), ab) in wparams_w.iter().zip(&plan.unbox).zip(&plan.absent) {
            if *ab {
                continue;
            }
            match u {
                Some(u) => {
                    let ubs: Vec<Binder> = u
                        .fields
                        .iter()
                        .map(|ft| Binder::new(fresh(next, &x.id.name), Mult::Many, ft.clone()))
                        .collect();
                    args.extend(ubs.iter().map(|b| Expr::Var(b.id.clone())));
                    cases.push((x.clone(), u.clone(), ubs));
                }
                None => args.push(Expr::Var(x.id.clone())),
            }
        }
        let mut wrap = Expr::app(call, args);
        if let Some((k, _)) = &plan.cpr {
            wrap = Expr::Con(k.clone(), Vec::new(), vec![wrap]);
            if plan.cpr_via.is_some() {
                wrap = Expr::Cast(Box::new(wrap), plan.res.clone());
            }
        }
        for (x, u, ubs) in cases.into_iter().rev() {
            let cty = u.via.clone().unwrap_or_else(|| x.ty.clone());
            let cb = Binder::new(fresh(next, "s"), Mult::Many, cty);
            let scrut = u.scrutinee(Expr::Var(x.id.clone()));
            let k = u.con;
            wrap = Expr::Case(
                Box::new(scrut),
                cb,
                plan.res.clone(),
                vec![Alt {
                    con: AltCon::Con(k, ubs),
                    rhs: wrap,
                }],
            );
        }
        let wrapper = abstract_fun(&plan.tvs, &wparams_w, wrap);
        let span = p.binds[i].span;
        p.binds[i].expr = wrapper;
        p.binds.insert(
            i + 1,
            TopBind {
                name: plan.worker.clone(),
                ty: wty,
                expr: wexpr,
                span,
            },
        );
    }
    n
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

/// Replaces the returns `K e` of `e` by `e`, divergence by divergence at
/// the unboxed type, and self-calls by worker calls.
fn unbox_returns(e: Expr, ft: &Type, plan: &Plan, m: &HashMap<u32, Id>, next: &mut u32) -> Expr {
    match e {
        Expr::Var(x) if m.contains_key(&x.id) => Expr::Var(m[&x.id].clone()),
        Expr::Con(_, _, mut args) => args.pop().unwrap(),
        // To or from a newtype of the box (see `returns_con`).
        Expr::Cast(x, _) => unbox_returns(*x, ft, plan, m, next),
        Expr::Panic(m, _) => Expr::Panic(m, ft.clone()),
        Expr::Let(b, body) => Expr::Let(b, Box::new(unbox_returns(*body, ft, plan, m, next))),
        Expr::LetStrict(b, r, body) => {
            Expr::LetStrict(b, r, Box::new(unbox_returns(*body, ft, plan, m, next)))
        }
        Expr::Case(s, b, _, alts) => Expr::Case(
            s,
            b,
            ft.clone(),
            alts.into_iter()
                .map(|a| Alt {
                    con: a.con,
                    rhs: unbox_returns(a.rhs, ft, plan, m, next),
                })
                .collect(),
        ),
        e => {
            // A self-call `f @ts a₁..aₙ`: call the worker, unboxing the
            // arguments it takes unboxed.
            let (mut h, args) = e.into_args();
            let mut ty_args = Vec::new();
            while let Expr::TyApp(x, t) = h {
                ty_args.push(t);
                h = *x;
            }
            ty_args.reverse();
            let mut call = Expr::Global(plan.worker.clone());
            for t in ty_args {
                call = Expr::TyApp(Box::new(call), t);
            }
            let mut binds = Vec::new();
            let mut cargs = Vec::new();
            for (((a, u), x), ab) in args
                .into_iter()
                .zip(&plan.unbox)
                .zip(&plan.params)
                .zip(&plan.absent)
            {
                if *ab {
                    continue;
                }
                match u {
                    Some(u) => {
                        let ubs: Vec<Binder> = u
                            .fields
                            .iter()
                            .map(|bt| {
                                *next += 1;
                                Binder::new(Id::new("u", *next - 1), Mult::Many, bt.clone())
                            })
                            .collect();
                        cargs.extend(ubs.iter().map(|b| Expr::Var(b.id.clone())));
                        let bty = u.via.clone().unwrap_or_else(|| x.ty.clone());
                        binds.push((u.scrutinee(a), u.con.clone(), ubs, bty));
                    }
                    None => cargs.push(a),
                }
            }
            let mut out = Expr::app(call, cargs);
            for (a, bk, ubs, bty) in binds.into_iter().rev() {
                let cb = Binder::new(Id::new("s", *next), Mult::Many, bty);
                *next += 1;
                out = Expr::Case(
                    Box::new(a),
                    cb,
                    ft.clone(),
                    vec![Alt {
                        con: AltCon::Con(bk, ubs),
                        rhs: out,
                    }],
                );
            }
            out
        }
    }
}
