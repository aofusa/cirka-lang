use crate::build::B;
use crate::*;
use cirka_diagnostics::FileId;

#[test]
fn mult_semiring() {
    use Mult::*;
    assert_eq!(One.plus(One), Many);
    assert_eq!(Zero.plus(One), One);
    assert_eq!(Zero.times(Many), Zero);
    assert_eq!(One.times(Many), Many);
    assert_eq!(One.times(One), One);
}

#[test]
fn substitution_avoids_capture() {
    // (forall (b) (-> a b))[b/a] must not capture the inner b.
    let a = TyVar::new("a", 1);
    let b = TyVar::new("b", 2);
    let t = Type::Forall(
        b.clone(),
        Kind::Type,
        Box::new(Type::fun(
            Mult::Many,
            Type::Var(a.clone()),
            Type::Var(b.clone()),
        )),
    );
    let r = t.subst(&a, &Type::Var(b.clone()));
    let Type::Forall(b2, _, body) = &r else {
        panic!()
    };
    assert_ne!(b2, &b);
    assert!(body.alpha_eq(&Type::fun(
        Mult::Many,
        Type::Var(b.clone()),
        Type::Var(b2.clone())
    )));
}

#[test]
fn alpha_equivalence() {
    let t1 = parse::parse_type(FileId(0), "(forall (a) (-> a a))").unwrap();
    let t2 = parse::parse_type(FileId(0), "(forall (b) (-> b b))").unwrap();
    let t3 = parse::parse_type(FileId(0), "(forall (b) (-> 1 b b))").unwrap();
    assert!(t1.alpha_eq(&t2));
    assert!(!t1.alpha_eq(&t3));
}

#[test]
fn higher_kinded_application_normalizes() {
    let f = TyVar::new("f", 1);
    let t = Type::mk_app(Type::Var(f.clone()), vec![Type::int()]);
    let r = t.subst(&f, &Type::Con("Maybe".into(), vec![]));
    assert_eq!(r, Type::Con("Maybe".into(), vec![Type::int()]));
}

#[test]
fn partial_arrow_applied_is_a_function_type() {
    // `m a` with `m := (->) r` is `r -> a` (FEAT-0156): the type
    // constructor `->` is only ever partially applied.
    let m = TyVar::new("m", 1);
    let r = TyVar::new("r", 2);
    let t = Type::mk_app(Type::Var(m.clone()), vec![Type::int()]);
    let arrow_r = Type::Con(ARROW.into(), vec![Type::Var(r.clone())]);
    assert_eq!(
        t.subst(&m, &arrow_r),
        Type::fun(Mult::Many, Type::Var(r), Type::int())
    );
}

/// The building DSL produces programs that Lint accepts, and Lint rejects
/// a U-Bind violation built the same way.
#[test]
fn dsl_builds_linted_programs() {
    let mut b = B::new();
    let handle = DataDecl {
        name: "Handle".into(),
        params: vec![],
        linear: true,
        ctors: vec![CtorDecl {
            name: "MkHandle".into(),
            fields: vec![Type::int()],
            strict: vec![false],
        }],
        newtype: false,
    };
    let hty = Type::con("Handle");
    let mk = |b: &mut B, m: Mult| {
        let h = b.binder("h", m, hty.clone());
        let s = b.binder("s", Mult::One, hty.clone());
        let fd = b.binder("fd", Mult::Many, Type::int());
        B::lam(
            &h,
            B::case(
                Expr::var(&h.id),
                &s,
                Type::int(),
                vec![B::alt_con("MkHandle", vec![fd.clone()], Expr::var(&fd.id))],
            ),
        )
    };
    let good = mk(&mut b, Mult::One);
    let bad = mk(&mut b, Mult::Many);
    let prog = |e: Expr, m: Mult| Program {
        datas: vec![handle.clone()],
        caggs: vec![],
        externs: vec![],
        collect_cycles: false,
        strict_arrays: false,
        libs: vec![],
        uncaught_hook: None,
        exports: Vec::new(),
        c_long_uses: Vec::new(),
        binds: vec![
            TopBind {
                name: "close".into(),
                ty: Type::fun(m, hty.clone(), Type::int()),
                expr: e,
                span: cirka_diagnostics::Span::DUMMY,
            },
            TopBind {
                name: "main".into(),
                ty: Type::int(),
                expr: Expr::int(0),
                span: cirka_diagnostics::Span::DUMMY,
            },
        ],
    };
    assert!(lint::lint_program(&prog(good, Mult::One)).is_empty());
    let errs = lint::lint_program(&prog(bad, Mult::Many));
    assert!(
        lint::render_errors(&errs).contains("U-Bind"),
        "{}",
        lint::render_errors(&errs)
    );
}

#[test]
fn printer_disambiguates_shadowed_names() {
    let mut b = B::new();
    let x1 = b.binder("x", Mult::Many, Type::int());
    let x2 = b.binder("x", Mult::Many, Type::int());
    // \x -> \x -> x1 + x2  (both named x)
    let e = B::lam(
        &x1,
        B::lam(
            &x2,
            B::prim(PrimOp::Add, vec![Expr::var(&x1.id), Expr::var(&x2.id)]),
        ),
    );
    let s = print::print_expr(&e);
    assert!(s.contains("x~1") && s.contains("x~2"), "{s}");
}

/// Optimizes `src` and returns the printed `main`.
fn opt_main(src: &str) -> (String, opt::Stats) {
    let mut p = parse_program(FileId(0), src).unwrap();
    let errs = lint::lint_program(&p);
    assert!(errs.is_empty(), "{errs:?}");
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = p.bind("main").unwrap();
    (print::print_expr(&m.expr), st)
}

const PRELUDE: &str = "(data Int () (I# Int#))\n(data Pair (a b) (P a b))\n";

#[test]
fn opt_beta_and_constant_folding() {
    let src = format!(
        "{PRELUDE}(def main Int# ((lam ((x Int#) (y Int#)) (prim add x (prim mul y 2))) 1 20))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(m.trim(), "41");
    assert!(st.beta >= 2 && st.folded >= 2, "{st:?}");
}

#[test]
fn opt_folds_length_and_bytes_of_string_literals() {
    // FEAT-0097: the length of a literal reaching `bytes_len` through an
    // inlined function, and its byte at a constant index ('7' is 55).
    let src = format!(
        "{PRELUDE}(def len (-> Bytes Int#) (lam ((s Bytes)) (prim bytes_len s)))
         (def main Int# (prim add (len \"tag7\") (prim bytes_get \"tag7\" 3)))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(m.trim(), "59");
    assert!(st.folded >= 3, "{st:?}");
    // An index outside the literal stays (it panics when run).
    let src = format!("{PRELUDE}(def main Int# (prim bytes_get \"ab\" 2))");
    let (m, _) = opt_main(&src);
    assert!(m.contains("bytes_get"), "{m}");
}

#[test]
fn opt_inlines_small_functions_and_removes_them() {
    let src = format!(
        "{PRELUDE}(def unI (-> Int Int#) (lam ((x Int)) (case x (s Int) Int# ((I# v) v))))
         (def main Int# (unI (con I# () 7)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert_eq!(print::print_expr(&p.bind("main").unwrap().expr).trim(), "7");
    // `unI` and the worker split from it (if any) are both gone.
    assert!(st.removed_globals >= 1, "{st:?}");
    assert!(p.bind("unI").is_none());
    assert!(p.bind("unI$w").is_none());
}

#[test]
fn opt_case_of_known_constructor() {
    // fst (P a b) with a lazy, non-atomic second component: the pair and
    // the thunk for the unused field disappear.
    let src = format!(
        "{PRELUDE}(def main Int#
           (case (con P (Int Int) (con I# () 3) (con I# () (prim add 1 2))) (p (Pair Int Int)) Int#
             ((P a b) (case a (s Int) Int# ((I# v) v)))))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(m.trim(), "3");
    assert!(st.known_case >= 2, "{st:?}");
}

#[test]
fn opt_keeps_strictness_and_effects() {
    // `let!` of an extern call and of a possibly-diverging variable must
    // stay; an unused lazy `let` goes away.
    let src = format!(
        "{PRELUDE}(extern f (Int#) Unit#)
         (def g Int (let! (v Unit# (extern f 2)) (con I# () 1)))
         (def main Int#
           (let ((dead Int (con I# () (prim add 1 1))))
             (let! (u Unit# (extern f 1))
               (let! (w Int g)
                 0))))"
    );
    let (m, st) = opt_main(&src);
    assert!(m.contains("extern f"), "{m}");
    assert!(m.contains("(w Int g)"), "{m}");
    assert!(!m.contains("dead"), "{m}");
    assert!(st.dead >= 1);
}

#[test]
fn opt_single_use_thunk_moves_to_its_use() {
    // A lazy let used once (not under a lambda) is moved to its use; one
    // used under a lambda is kept (work would be repeated).
    let src = format!(
        "{PRELUDE}(def h (-> Int Int) (lam ((x Int)) x))
         (def main Int#
           (let ((t Int (h (con I# () 5))))
             (let ((k (-> Int# Int) (lam ((z Int#)) t)))
               (case (k 0) (s Int) Int# ((I# v) v)))))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "5", "{m}");
}

#[test]
fn opt_respects_linearity() {
    // A linear argument that is not a value is substituted at its single
    // use instead of becoming a lazy let (Strict-Linear).
    let src = format!(
        "{PRELUDE}(def id1 (-> 1 Int Int) (lam ((x 1 Int)) x))
         (def big (-> Int Int) (lam ((y Int)) y))
         (def main Int#
           ((lam ((q 1 Int)) (case (id1 q) (s Int) Int# ((I# v) v))) (big (con I# () 9))))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "9", "{m}");
}

const STRICT_INT: &str = "(data Int () (I# (! Int#)))\n";

#[test]
fn opt_worker_wrapper_unboxes_strict_loops() {
    // A loop strict in two boxed accumulators: the worker takes and
    // returns `Int#`, and no `I#` is built inside it.
    let src = format!(
        "{STRICT_INT}(def sum (-> Int Int Int)
           (lam ((n Int) (acc Int))
             (case n (s Int) Int
               ((I# k) (case k (kk Int#) Int
                 (0 acc)
                 (_ (case acc (t Int) Int
                   ((I# a) (sum (con I# () (prim sub k 1)) (con I# () (prim add a k)))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (sum (con I# () x) (con I# () 0)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert_eq!(st.worker_wrapper, 1, "{st:?}");
    let w = p.bind("sum$w").expect("worker");
    let s = print::print_expr(&w.expr);
    assert!(!s.contains("I#"), "{s}");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int#))");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("sum$w") && !m.contains("I#"), "{m}");
}

#[test]
fn opt_strict_let_of_returned_call_is_the_call() {
    // `let! r = f x in r` is `f x` (a call returns a value in WHNF): the
    // self-call stays in tail position and the result is unboxed (CPR).
    // The check of a refined result leaves this form around a self-call
    // (`primRefine`, the `ensures` of a CirkaLang function: FEAT-0254).
    let src = format!(
        "{STRICT_INT}(def sum (-> Int Int Int)
           (lam ((n Int) (acc Int))
             (case n (s Int) Int
               ((I# k) (case k (kk Int#) Int
                 (0 acc)
                 (_ (case acc (t Int) Int
                   ((I# a) (let! (r Int (sum (con I# () (prim sub k 1)) (con I# () (prim add a k))))
                     r)))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (sum (con I# () x) (con I# () 0)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let w = p.bind("sum$w").expect("worker");
    let s = print::print_expr(&w.expr);
    assert!(!s.contains("I#") && !s.contains("(let! (r "), "{s}");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int#))", "{st:?}");
}

#[test]
fn opt_removes_dead_constructor_bindings_float_in_made_lazy() {
    // A dead strict binding of a constructor (the case binder of a pair a
    // `case` took apart, BUG-0032) stays in the simplifier: building `SP`
    // evaluates its strict fields, and `u` may be a thunk. Float-in makes
    // it lazy (a constructor of atoms is a value), which is a change: the
    // simplifier runs again and removes it. Kept, it would hold a second
    // reference to `u` (a unique array copied by every write).
    let src = format!(
        "{STRICT_INT}(data SP (a b) (SP (! a) (! b)))
         (def f (-> Int Int# Int#)
           (lam ((u Int) (n Int#))
             (let! (b (SP Int Int) (con SP (Int Int) u u))
               (case (prim le n 0) (c Int#) Int#
                 (0 (f u (prim sub n 1)))
                 (_ (case u (s Int) Int# ((I# v) v)))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (f (con I# () x) x)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(!all.contains("con SP"), "{st:?}\n{all}");
}

/// The box of a suspended computation (`Lazy#`, a lazy field of a pointer
/// type) bound strictly and used nowhere, as CPR leaves it when it copies
/// the box's field into the unboxed tuple it returns (BUG-0348). `FIELD`
/// is the field's declaration; the field gets a `case` of an external call.
fn dead_strict_box(field: &str) -> String {
    format!(
        "{PRELUDE}(data Lazy (a) (Lazy# {field}))
         (extern arg () Int#)
         (extern mk (Int#) Int)
         (def main Int#
           (let! (x Int# (extern arg))
             (let! (b (Lazy Int) (con Lazy# (Int)
                 (case (extern mk x) (s Int) Int ((I# v) (con I# () (prim add v 1))))))
               x)))"
    )
}

#[test]
fn opt_removes_dead_strict_box_of_a_suspended_field() {
    // Building `Lazy#` only suspends its field (a thunk in MIR): the
    // unused `let!` is total and goes, and the call with it.
    let mut p = parse_program(FileId(0), &dead_strict_box("a")).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    // The declarations `(data Lazy ...)` and `(extern mk ...)` are printed
    // in any case: look for the constructor and the call.
    assert!(
        !all.contains("con Lazy#") && !all.contains("(extern mk x"),
        "{st:?}\n{all}"
    );
    assert!(st.dead >= 1, "{st:?}");
}

#[test]
fn opt_keeps_dead_strict_box_of_a_strict_field() {
    // A strict field is computed when the box is built: the call may
    // diverge, so the unused `let!` (or the evaluation of its field) stays.
    let mut p = parse_program(FileId(0), &dead_strict_box("(! a)")).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(all.contains("(extern mk x"), "{all}");
}

#[test]
fn opt_keeps_dead_strict_box_of_an_unboxed_field() {
    // A field of an unboxed type is computed when the box is built, lazy
    // or not (BUG-0046), so it is not suspended: the call stays.
    let src = format!(
        "{PRELUDE}(data Box () (B Int#))
         (extern arg () Int#)
         (extern mk (Int#) Int)
         (def main Int#
           (let! (x Int# (extern arg))
             (let! (b Box (con B () (case (extern mk x) (s Int) Int# ((I# v) v))))
               x)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(all.contains("(extern mk x"), "{all}");
}

#[test]
fn opt_keeps_dead_strict_box_of_a_suspended_linear_variable() {
    // The suspended field takes the linear `q` apart: `Lazy Int` holds no
    // closure, so the `let!` uses `q` once (Core Lint), and it is `q`'s
    // only use. Removed, `q` would be used never.
    let src = format!(
        "{PRELUDE}(data Lazy (a) (Lazy# a))
         (data Box () (B Int#))
         (def g (-> 1 Box Int#)
           (lam ((q 1 Box))
             (let! (b (Lazy Int) (con Lazy# (Int) (case q (s Box) Int ((B n) (con I# () n)))))
               7)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let errs = lint::lint_program(&p);
    assert!(errs.is_empty(), "{errs:?}");
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(all.contains("con Lazy#"), "{all}");
}

#[test]
fn opt_worker_wrapper_unboxes_parameters_passed_evaluated() {
    // `loop` returns `acc` without using `step` when `n` is 0, so it is not
    // strict in `step`; but every call passes `step` evaluated (a
    // constructor, or `step` itself), so `step` is unboxed as well
    // (FEAT-0056).
    let src = format!(
        "{STRICT_INT}(def loop (-> Int# Int Int Int)
           (lam ((n Int#) (step Int) (acc Int))
             (case n (k Int#) Int
               (0 acc)
               (_ (case step (s Int) Int
                 ((I# d) (case acc (t Int) Int
                   ((I# a) (loop (prim sub n 1) step (con I# () (prim add a d)))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (loop x (con I# () x) (con I# () 0)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert_eq!(st.worker_wrapper, 1, "{st:?}");
    let w = p.bind("loop$w").expect("worker");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# (-> Int# Int#)))");
    assert!(!print::print_expr(&w.expr).contains("I#"));
}

#[test]
fn opt_worker_wrapper_unboxes_newtypes() {
    // A loop over `M`, a newtype of `Int` (FEAT-0061): the accumulator and
    // the result are unboxed through the casts, as for `Int` itself.
    let src = format!(
        "{STRICT_INT}(data M () :newtype (MkM Int))
         (def total (-> M Int M)
           (lam ((acc M) (n Int))
             (case n (s Int) M
               ((I# k) (case k (kk Int#) M
                 (0 acc)
                 (_ (case (cast acc Int) (t Int) M
                   ((I# a) (total (con MkM () (con I# () (prim add a k)))
                                  (con I# () (prim sub k 1)))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (cast (total (con MkM () (con I# () 0)) (con I# () x)) Int) (r Int) Int#
               ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(st.worker_wrapper >= 1, "{st:?}");
    let w = p.bind("total$w").expect("worker");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int#))");
    let s = print::print_expr(&w.expr);
    assert!(
        !s.contains("I#") && !s.contains("MkM") && !s.contains("cast"),
        "{s}"
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("I#") && !m.contains("MkM"), "{m}");
}

#[test]
fn opt_worker_wrapper_drops_absent_parameters() {
    // `loop` only passes the token `t` along to itself: its worker does
    // without it (FEAT-0061). A state token (`Unit#`) stays, and so does
    // the last parameter when all are absent (no worker becomes a CAF).
    let src = format!(
        "{STRICT_INT}(data Tok () (Tok))
         (extern arg () Int#)
         (def loop (-> Tok Int# Int# Int#)
           (lam ((t Tok) (n Int#) (acc Int#))
             (case n (k Int#) Int#
               (0 acc)
               (_ (loop t (prim sub n 1) (prim add acc n))))))
         (def eff (-> Unit# Int# Int#)
           (lam ((w Unit#) (n Int#))
             (case n (k Int#) Int# (0 0) (_ (eff w (prim sub n 1))))))
         (def spin (-> Tok Int#) (lam ((t Tok)) (spin t)))
         (def main Int#
           (let! (x Int# (extern arg))
             (case x (c Int#) Int#
               (12345 (spin (con Tok ())))
               (_ (prim add (loop (con Tok ()) x 0) (eff unit x))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let w = p.bind("loop$w").expect("worker");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int#))", "{all}");
    assert!(!print::print_expr(&w.expr).contains("absent"), "{all}");
    assert!(
        p.bind("eff$w").is_none() && p.bind("spin$w").is_none(),
        "{all}"
    );
}

#[test]
fn worker_wrapper_splits_workers_again() {
    // A worker can get arguments that became values after it was split: a
    // `$w` function is split like any other (FEAT-0068).
    let src = format!(
        "{STRICT_INT}(def loop$w (-> Int# Int Int#)
           (lam ((n Int#) (step Int))
             (case n (k Int#) Int#
               (0 0)
               (_ (case step (s Int) Int#
                 ((I# d) (loop$w (prim sub n d) (con I# () d))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (loop$w x (con I# () x))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let w = p.bind("loop$w$w").expect("worker of the worker");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int#))");
    assert!(!print_program(&p).contains("con I#"));
}

#[test]
fn opt_unboxes_parameters_that_become_values_late() {
    // The shape of a loop with a seed (FEAT-0068): `step` is unused when the
    // loop ends, so `go` is not strict in it, and its next value divides, so
    // it is no value before the strictness passes see that `next` forces it.
    // Only a worker/wrapper round after those passes can unbox it.
    let src = format!(
        "{STRICT_INT}(data R () (R Int#))
         (extern arg () Int#)
         (def next (-> Int R Int#)
           (lam ((s Int) (r R))
             (case s (t Int) Int#
               ((I# x) (case r (u R) Int# ((R y) (prim add x y)))))))
         (def go (-> Int# Int Int# Int#)
           (lam ((n Int#) (step Int) (acc Int#))
             (case n (k Int#) Int#
               (0 acc)
               (_ (let ((t Int (case step (b Int) Int
                                 ((I# x) (con I# () (prim rem x 7))))))
                    (go (prim sub n 1) t (prim add acc (next t (con R () n)))))))))
         (def main Int#
           (let! (x Int# (extern arg))
             (go x (con I# () x) 0)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let all = print_program(&p);
    assert!(!all.contains("con I#"), "{all}");
}

#[test]
fn worker_wrapper_keeps_lazy_parameters_passed_unevaluated() {
    // A caller passes a lazily bound, possibly failing value for the
    // non-strict `step`: evaluating it before the call could fail, so
    // `step` stays boxed.
    let src = format!(
        "{STRICT_INT}(def loop (-> Int# Int Int Int)
           (lam ((n Int#) (step Int) (acc Int))
             (case n (k Int#) Int
               (0 acc)
               (_ (case step (s Int) Int
                 ((I# d) (case acc (t Int) Int
                   ((I# a) (loop (prim sub n 1) step (con I# () (prim add a d)))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (let ((bad Int (case x (k Int#) Int (0 (panic \"zero\" Int)) (_ (con I# () x)))))
               (case (loop x bad (con I# () 0)) (r Int) Int# ((I# v) v)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let ev = crate::ww::evaluated_params(&p);
    assert_eq!(ev["loop"], vec![true, false, true]);
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let w = p.bind("loop$w").expect("worker");
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int (-> Int# Int#)))");
}

#[test]
fn opt_unpacks_strict_boxed_fields() {
    let src = format!(
        "{STRICT_INT}(data V () (V (! Int) (! Int)) (W Int))
         (extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (con V () (con I# () x) (con I# () (prim add x 1))) (v V) Int#
               ((V a b) (case a (s Int) Int# ((I# y) y)))
               ((W c) 0))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert_eq!(st.unpacked_fields, 2, "{st:?}");
    let v = p.data("V").unwrap();
    assert_eq!(v.ctors[0].fields[0].to_string(), "Int#");
    // The lazy field of `W` stays boxed.
    assert_eq!(v.ctors[1].fields[0].to_string(), "Int");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("I#"), "{m}");
}

#[test]
fn opt_case_of_case() {
    // case (case c of 0 -> I# 1; _ -> I# 2) of I# v -> v + 10
    //   ⇒ case c of 0 -> 11; _ -> 12
    let src = format!(
        "{STRICT_INT}(extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case (case c (k Int#) Int (0 (con I# () 1)) (_ (con I# () 2))) (s Int) Int#
               ((I# v) (prim add v 10)))))"
    );
    let (m, st) = opt_main(&src);
    assert!(!m.contains("I#"), "{m}");
    assert!(m.contains("11") && m.contains("12"), "{m}");
    assert!(st.known_case >= 3, "{st:?}");
}

// ---- FEAT-0112: lambda lifting, specialization, strictify, float-in ----

#[test]
fn opt_lambda_lifts_saturated_local_loops() {
    // A local loop capturing `n` becomes a global taking `n`; worker/wrapper
    // then unboxes its strict accumulator.
    let src = format!(
        "{STRICT_INT}(extern arg () Int#)
         (def main Int#
           (let! (x Int# (extern arg))
             (let ((n Int (con I# () x)))
               (letrec ((go (-> Int Int Int)
                          (lam ((acc Int) (i Int))
                            (case i (s Int) Int
                              ((I# k) (case n (t Int) Int
                                ((I# m) (case (prim gt k m) (c Int#) Int
                                  (0 (case acc (u Int) Int
                                    ((I# a) (go (con I# () (prim add a k)) (con I# () (prim add k 1))))))
                                  (_ acc)))))))))
                 (case (go (con I# () 0) (con I# () 1)) (r Int) Int# ((I# v) v))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert_eq!(st.lifted, 1, "{st:?}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("letrec") && m.contains("main$go"), "{m}");
    assert!(
        p.binds
            .iter()
            .any(|b| b.name.starts_with("main$go") && b.name.ends_with("$w"))
    );
}

#[test]
fn lambda_lift_keeps_functions_used_as_values() {
    // `go` is passed to `twice` unapplied: lifting would build a partial
    // application at every use, so the closure stays.
    let src = format!(
        "{PRELUDE}(def twice (-> (-> Int# Int#) Int# Int#) (lam ((f (-> Int# Int#)) (x Int#)) (f (f x))))
         (def main Int#
           (let! (k Int# 7)
             (letrec ((go (-> Int# Int#) (lam ((i Int#)) (prim add i k))))
               (twice go 1))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let mut next = p.max_id() + 1;
    assert_eq!(strict::lambda_lift(&mut p, &mut next), 0);
}

#[test]
fn opt_specializes_constant_dictionaries() {
    // `double` is overloaded over a one-method class; called with the
    // constant dictionary it is specialized and the method call resolved.
    let src = format!(
        "{STRICT_INT}(data Add (a) (Add$Dict (-> a a a)))
         (def plusInt (-> Int Int Int)
           (lam ((x Int) (y Int))
             (case x (s Int) Int ((I# a) (case y (t Int) Int ((I# b) (con I# () (prim add a b))))))))
         (def dAddInt (Add Int) (con Add$Dict (Int) plusInt))
         (def double (forall (a) (-> (Add a) Int# a a))
           (tlam (a) (lam ((d (Add a)) (n Int#) (x a))
             (case n (k Int#) a
               (0 x)
               (_ (case d (s (Add a)) a
                 ((Add$Dict op) ((@ double a) d (prim sub n 1) (op x x)))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case ((@ double Int) dAddInt c (con I# () 1)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(st.specialized >= 1, "{st:?}");
    let all = print_program(&p);
    // The specialized loop is monomorphic and unboxed.
    let spec = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("double$s") && b.name.ends_with("$w"))
        .unwrap_or_else(|| panic!("{all}"));
    let s = print::print_expr(&spec.expr);
    assert!(!s.contains("dAddInt") && !s.contains("I#"), "{s}");
}

#[test]
fn opt_specializes_lifted_overloaded_local_loops() {
    // An overloaded local loop capturing `k`, called with a constant
    // dictionary from a second local function: lifting the outer group
    // first keeps the calls saturated, the lifted function takes its
    // dictionary first, and specialization makes it monomorphic.
    let src = format!(
        "{STRICT_INT}(data Add (a) (Add$Dict (-> a a a)))
         (def plusInt (-> Int Int Int)
           (lam ((x Int) (y Int))
             (case x (s Int) Int ((I# a) (case y (t Int) Int ((I# b) (con I# () (prim add a b))))))))
         (def dAddInt (Add Int) (con Add$Dict (Int) plusInt))
         (extern arg () Int#)
         (def main Int#
           (let! (k Int# (extern arg))
             (letrec ((go (forall (a) (-> (Add a) Int# a a))
                        (tlam (a) (lam ((d (Add a)) (n Int#) (x a))
                          (case (prim lt n k) (c Int#) a
                            (0 x)
                            (_ (case d (s (Add a)) a
                              ((Add$Dict op) ((@ go a) d (prim add n 1) (op x x))))))))))
               (letrec ((run (-> Int# Int)
                          (lam ((m Int#)) ((@ go Int) dAddInt m (con I# () 1)))))
                 (case (run 0) (r Int) Int# ((I# v) v))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(st.lifted >= 1 && st.specialized >= 1, "{st:?}");
    let all = print_program(&p);
    let spec = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("main$go$s") && b.name.ends_with("$w"))
        .unwrap_or_else(|| panic!("{all}"));
    let s = print::print_expr(&spec.expr);
    assert!(!s.contains("dAddInt") && !s.contains("I#"), "{s}");
}

#[test]
fn strictify_evaluates_strict_arguments_eagerly() {
    // `len` is strict in its list; the non-atomic argument `(build 3)` is
    // evaluated with `let!` instead of being passed as a thunk.
    let src = format!(
        "{PRELUDE}(data L () (N) (C Int# L))
         (def build (-> Int# L)
           (lam ((n Int#)) (case n (k Int#) L (0 (con N ())) (_ (con C () n (build (prim sub n 1)))))))
         (def len (-> L Int#)
           (lam ((l L)) (case l (s L) Int# ((N) 0) ((C x r) (prim add 1 (len r))))))
         (def main Int# (len (build 3)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let mut next = p.max_id() + 1;
    let n = strict::strictify(&mut p, &mut next);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(n >= 1);
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.starts_with("(let! (s"), "{m}");
}

#[test]
fn strictify_turns_forced_lets_strict() {
    let src = format!(
        "{PRELUDE}(def f (-> Int Int) (lam ((x Int)) x))
         (def main Int#
           (let ((t Int (f (con I# () 5))))
             (case t (s Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let mut next = p.max_id() + 1;
    assert_eq!(strict::strictify(&mut p, &mut next), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.starts_with("(let! (t"), "{m}");
}

/// `main` wraps the result of a call in `ctor` and passes it to a function
/// that evaluates it.
fn wrapped_argument(ctor: &str) -> String {
    format!(
        "{PRELUDE}(data W () (W Int#))
         (data N () :newtype (N W))
         (data B () (B W))
         (def eval_n (-> N Int#)
           (lam ((v N)) (case v (s N) Int# ((N w) (case w (t W) Int# ((W b) b))))))
         (def eval_b (-> B Int#) (lam ((v B)) (case v (s B) Int# ((B w) 0))))
         (def f (-> Int# W) (lam ((i Int#)) (con W () i)))
         (def main Int#
           (let ((a W (f 1)))
             (let ((u {ctor} (con {ctor} () a)))
               (eval_{} u))))",
        ctor.to_lowercase()
    )
}

#[test]
fn strictify_sees_through_newtype_constructors() {
    // Evaluating `u` evaluates `a`, which it only wraps.
    let mut p = parse_program(FileId(0), &wrapped_argument("N")).unwrap();
    let mut next = p.max_id() + 1;
    assert_eq!(strict::strictify(&mut p, &mut next), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.starts_with("(let! (a"), "{m}");
    // A field of a real constructor stays lazy.
    let mut p = parse_program(FileId(0), &wrapped_argument("B")).unwrap();
    let mut next = p.max_id() + 1;
    assert_eq!(strict::strictify(&mut p, &mut next), 0);
}

/// A function that forces `x` inside a `catch` (`protect`), one that runs
/// an action and then needs `x` (`run`), and `f`, which binds `x` lazily
/// and evaluates `shape`.
fn catch_shape(shape: &str) -> String {
    format!(
        "{PRELUDE}(def div (-> Int# Int# Int) (lam ((a Int#) (b Int#)) (con I# () (prim quot a b))))
         (def protect (-> Int Unit# Int)
           (lam ((x Int) (w Unit#))
             (prim catch (Int) (lam ((w1 Unit#)) (case x (s Int) Int ((I# v) (con I# () v))))
               (lam ((e Any) (w2 Unit#)) (con I# () 0)) w)))
         (def run (-> (-> Unit# Int) Int Unit# Int#)
           (lam ((act (-> Unit# Int)) (x Int) (w Unit#))
             (let! (r Int (act w)) (case x (s Int) Int# ((I# v) v)))))
         (def f (-> Unit# Int#)
           (lam ((w Unit#)) (let ((x Int (div 7 0))) {shape})))
         (def main Int# (f unit))"
    )
}

/// What follows a `catch` is not evaluated before it (FEAT-0040, 06-ir.md
/// §1.8): `x`, forced inside a `catch` and needed after it, stays lazy,
/// whether the `catch` is in the function, in a function it calls, in a
/// lazy binding or in an unknown action run with the state token.
#[test]
fn strictify_does_not_move_evaluation_before_a_catch() {
    let after = "(case x (s2 Int) Int# ((I# v2) v2))";
    let action = "(lam ((w1 Unit#)) (protect x w1))";
    let shapes = [
        format!(
            "(let! (r Int (prim catch (Int) (lam ((w1 Unit#)) (case x (s Int) Int ((I# v) (con I# () v)))) \
             (lam ((e Any) (w2 Unit#)) (con I# () 0)) w)) {after})"
        ),
        format!("(let! (r Int (protect x w)) {after})"),
        format!("(let ((y Int (protect x w))) (case y (s3 Int) Int# ((I# v3) {after})))"),
        format!("(let ((k (-> Unit# Int) {action})) (let! (r Int (k w)) {after}))"),
        format!("(run {action} x w)"),
        // Forced on one path only, the lazy binding stays lazy: what
        // follows its `case` must not count.
        format!(
            "(let ((y Int (protect x w))) (case (prim add 0 0) (k Int#) Int# \
             (0 (case y (s3 Int) Int# ((I# v3) {after}))) (_ {after})))"
        ),
    ];
    for shape in &shapes {
        let mut p = parse_program(FileId(0), &catch_shape(shape)).unwrap();
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        let st = ww::strictness(&p);
        assert!(!st["run"].1[1], "`run` is strict in x: {:?}", st["run"]);
        let mut next = p.max_id() + 1;
        strict::strictify(&mut p, &mut next);
        let m = print::print_expr(&p.bind("f").unwrap().expr);
        assert!(!m.contains("(let! (x"), "{m}");
    }
    // Without the `catch`, `x` is evaluated first.
    let shape = format!("(let! (r Int (con I# () 1)) {after})");
    let mut p = parse_program(FileId(0), &catch_shape(&shape)).unwrap();
    let mut next = p.max_id() + 1;
    strict::strictify(&mut p, &mut next);
    let m = print::print_expr(&p.bind("f").unwrap().expr);
    assert!(m.contains("(let! (x"), "{m}");
}

/// A strict binding of a constructor of atoms is a value only when its
/// strict fields are (BUG-0339): a global that is not a function may be a
/// CAF that fails, which building the constructor evaluates, so float-in
/// keeps its `let!`. A global bound to a constructor of literals (a static
/// object, BUG-0048) is a value, and the binding still becomes lazy.
/// `main` names `f` so that float-in works on it (BUG-0339).
#[test]
fn float_in_keeps_strict_constructors_of_unevaluated_globals() {
    let src = |field: &str| {
        format!(
            "(data Box () (B Int#))
             (data W () (W (! Box)))
             (extern arg () Int#)
             (def bad Box
               (case (extern arg) (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1))))
             (def good Box (con B () 5))
             (def f Int# (let! (w W (con W () {field})) 3))
             (def main Int# f)"
        )
    };
    let floated = |field: &str| {
        let mut p = parse_program(FileId(0), &src(field)).unwrap();
        let mut next = p.max_id() + 1;
        strict::float_in(&mut p, &mut next);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        print::print_expr(&p.bind("f").unwrap().expr)
    };
    let m = floated("bad");
    assert!(m.contains("(let! (w"), "{m}");
    let m = floated("good");
    assert!(m.contains("(let ((w"), "{m}");
}

/// `let! b = K (K2 bad)` evaluates `bad`, a CAF that may fail, even when
/// nothing uses `b` (BUG-0339): `K2 bad` holds `bad` in a strict field, so
/// it is not a value, and the simplifier's `let_strict` binds it strictly
/// instead of lazily (a lazy binding nothing used would be dropped, and
/// `bad` never evaluated). After the optimizations `main` still evaluates
/// `bad`. `Box` has two constructors, so that no strict field of it is
/// unpacked (which would take `bad` apart with a `case`).
#[test]
fn let_strict_keeps_constructors_of_unevaluated_globals_strict() {
    let src = "(data Box () (B Int#) (E))
         (data K2T () (K2 (! Box)))
         (data KT () (K (! K2T)))
         (extern arg () Int#)
         (def bad Box
           (case (extern arg) (k Int#) Box (0 (panic \"too big\" Box)) (_ (con B () 1))))
         (def main Int# (let! (b KT (con K () (con K2 () bad))) 3))";
    let mut p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("bad"), "{all}");
}

/// The Core of a global `wbad = W bad`, a constructor of atoms (a known
/// global) whose strict field holds `bad`, a CAF that may fail
/// (BUG-0339): `wbad` is a CAF, not a value, so evaluating it may fail.
/// `body` uses it in `main` without using what it gives.
fn known_global_shape(body: &str) -> String {
    format!(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def bad Box
           (case (extern arg) (k Int#) Box (0 (panic \"too big\" Box)) (_ (con B () 1))))
         (def wbad W (con W () bad))
         (def main Int# {body})"
    )
}

/// `main` still evaluates `wbad` after the optimizations of `body`.
fn keeps_known_global(body: &str) {
    let mut p = parse_program(FileId(0), &known_global_shape(body)).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("wbad"), "{all}");
}

/// `let! x = wbad` with `x` unused evaluates `wbad` (BUG-0339): a known
/// global is not evaluated already unless it is a value, so the strict
/// binding is no plain substitution.
#[test]
fn let_strict_of_a_known_global_keeps_its_evaluation() {
    keeps_known_global("(let! (x W wbad) 3)");
}

/// `case wbad of W y -> 3` with `y` unused forces `wbad` (BUG-0339): a
/// known global that is not a value is not taken apart without its
/// evaluation.
#[test]
fn case_of_a_known_global_keeps_its_force() {
    keeps_known_global("(case wbad (s W) Int# ((W y) 3))");
}

/// Known globals are those whose building evaluates nothing (BUG-0339): a
/// dictionary of functions (lazy fields) stays known, so the method is
/// still selected statically, and `wbad = W bad` (a CAF in a strict field)
/// is not known.
#[test]
fn known_globals_are_values() {
    let src = known_global_shape("(case d (s Dict) Int# ((Dict f) (f 2)))").replace(
        "(def main",
        "(data Dict () (Dict (-> Int# Int#)))
         (def inc (-> Int# Int#) (lam ((n Int#)) (prim add n 1)))
         (def d Dict (con Dict () inc))
         (def main",
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let kg = opt::known_globals(&p, &value::Values::new(&p));
    assert!(kg.contains_key("d"), "{kg:?}");
    assert!(!kg.contains_key("wbad"), "{kg:?}");
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("case d"), "{all}");
}

/// A dictionary reached through `let`s keeps a strict `let` of a
/// constructor whose strict field holds a lazily bound non-value
/// (BUG-0340): building it evaluates that variable, so it is no value, and
/// moved to a global it would be evaluated when first used, not where the
/// dictionary is built.
#[test]
fn float_dict_lets_keep_strict_constructors_of_lazy_variables() {
    let src = "(data Box () (B Int#))
         (data W () (W (! Box)))
         (data D () (D$Dict (-> Int# Int#)))
         (extern arg () Int#)
         (def d D
           (let ((x Box (case (extern arg) (k Int#) Box (0 (panic \"too big\" Box)) (_ (con B () 1)))))
             (let! (w W (con W () x))
               (con D$Dict () (lam ((n Int#)) n)))))
         (def main Int# 0)";
    let mut p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    strict::float_dict_fields(&mut p);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let d = print::print_expr(&p.bind("d").unwrap().expr);
    assert!(d.contains("(con W"), "{all}");
}

/// A `case` of a lazily bound constructor whose strict field holds a
/// variable that may be a thunk forces that variable (BUG-0340, the
/// simplifier's known constructors): `g x = let w = W x in case w of …`
/// (aCHC's ``w `seq` 3``), with `x` a lazy parameter. `main` passes `g`
/// the same lazily bound thunk `t`, which may fail, twice, so that `t`
/// stays a variable where `g` is inlined, as a parameter does where it is
/// not. Building `W t` evaluates `t`, so `w` is no evaluated constructor:
/// the `case` keeps its force, and `main` still evaluates `t`, with the
/// default alternative and with the constructor's.
#[test]
fn case_of_a_lazy_constructor_keeps_the_force_of_its_strict_fields() {
    for alt in ["(_ 3)", "((W y) 3)"] {
        keeps_force_of_lazy_constructor(&format!(
            "(let ((w W (con W () x))) (case w (s W) Int# {alt}))"
        ));
    }
}

/// `main` still evaluates the thunk `t` it passes `g` twice after the
/// optimizations, with `g = λx:Box. BODY` and `W` a constructor whose one
/// field is strict ([`case_of_a_lazy_constructor_keeps_the_force_of_its_strict_fields`]).
fn keeps_force_of_lazy_constructor(body: &str) {
    let src = format!(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def g (-> Box Int#) (lam ((x Box)) {body}))
         (def main Int#
           (let ((t Box (case (extern arg) (k Int#) Box
                          (0 (panic \"bad\" Box)) (_ (con B () 1)))))
             (prim add (g t) (g t))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("panic"), "{body}:\n{all}");
}

/// A strict binding of a lazily bound constructor whose strict field holds
/// a variable that may be a thunk evaluates that variable (BUG-0340):
/// `let! y = w` is no plain substitution (`let_strict`'s evaluated
/// variables).
#[test]
fn strict_binding_of_a_lazy_constructor_keeps_the_force_of_its_strict_fields() {
    keeps_force_of_lazy_constructor("(let ((w W (con W () x))) (let! (y W w) 3))");
}

/// The same constructor packed into `Any` and cast back to its type
/// (BUG-0340): the packed variable is no known constructor either, built
/// from a variable bound to it or from the constructor itself, so the
/// `case` of the cast back keeps its force (the copy of known constructors
/// under a cast to `Any`, and `cast_known`). The packed variable is used
/// twice, so that it stays bound.
#[test]
fn case_of_a_lazy_constructor_packed_into_any_keeps_the_force_of_its_strict_fields() {
    let cases = "(prim add (case (cast a W) (s W) Int# (_ 3))
                           (case (cast a W) (s2 W) Int# ((W y) 4)))";
    keeps_force_of_lazy_constructor(&format!(
        "(let ((w W (con W () x))) (let ((a Any (cast w Any))) {cases}))"
    ));
    keeps_force_of_lazy_constructor(&format!("(let ((a Any (cast (con W () x) Any))) {cases})"));
}

/// The printed `main` of `src` after the optimizations has no `case` of
/// the variable `w` left, nor the constructor `con` it was bound to:
/// case-of-known-constructor took it apart.
fn drops_case_of_known_constructor(src: &str, con: &str) {
    let (m, _) = opt_main(src);
    assert!(
        !m.contains("(case w") && !m.contains(&format!("(con {con}")),
        "{m}"
    );
}

/// A lazily bound constructor whose strict field holds a variable bound
/// by `let!` is an evaluated constructor (BUG-0340): its `case` is taken
/// apart. `bad` is a CAF, so `v` stays a strict binding.
#[test]
fn case_of_a_lazy_constructor_of_a_strict_variable_is_known() {
    drops_case_of_known_constructor(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def bad Box
           (case (extern arg) (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1))))
         (def main Int#
           (let! (v Box bad)
             (let ((w W (con W () v))) (case w (s W) Int# (_ 3)))))",
        "W",
    );
}

/// The same with an unboxed variable in the strict field (BUG-0340): the
/// field `n` of a `case` alternative is evaluated because it is unboxed,
/// though no strict binding binds it.
#[test]
fn case_of_a_lazy_constructor_of_an_unboxed_variable_is_known() {
    drops_case_of_known_constructor(
        "(data P () (P Int#))
         (data U () (U (! Int#)))
         (extern arg () Int#)
         (def pp P (case (extern arg) (k Int#) P (_ (con P () k))))
         (def main Int#
           (case pp (p P) Int#
             ((P n) (let ((w U (con U () n)))
                      (case w (s U) Int# ((U m) (prim add m 1)))))))",
        "U",
    );
}

/// The same with a variable known to be bound to a value in the strict
/// field (BUG-0340): `v = B n` (`n` unboxed) is a known constructor, so
/// `W v` is a value.
#[test]
fn case_of_a_lazy_constructor_of_a_known_value_is_known() {
    drops_case_of_known_constructor(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def main Int#
           (let! (n Int# (extern arg))
             (let ((v Box (con B () n)))
               (let ((w W (con W () v))) (case w (s W) Int# (_ 3))))))",
        "W",
    );
}

/// A lazily bound constructor whose strict field gets a total expression
/// becomes `let! u = e in let w = W u` (`let_lazy`): `u` is evaluated, so
/// `w` is still a known constructor and its `case` is taken apart
/// (BUG-0340).
#[test]
fn case_of_a_lazy_constructor_of_a_total_field_is_known() {
    drops_case_of_known_constructor(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (def main Int#
           (let ((w W (con W () (con B () 1)))) (case w (s W) Int# (_ 3))))",
        "W",
    );
}

/// The printed `main` after the optimizations of a program where `main`
/// calls the function the top-level form `g` defines twice, as `call`,
/// on one path only, with the lazily bound thunks `t1` and `t2`, which
/// may fail ("bad1", "bad2"). Used twice and not on every path, they stay lazily bound
/// variables (not made strict), as a parameter does where `g` is not
/// inlined. `W` has one strict field and `W2` two.
fn lazy_constructor_main(g: &str, call: &str) -> String {
    let src = format!(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (data W2 () (W2 (! Box) (! Box)))
         (extern arg () Int#)
         {g}
         (def main Int#
           (let ((t1 Box (case (extern arg) (k Int#) Box
                           (0 (panic \"bad1\" Box)) (_ (con B () 1)))))
             (let ((t2 Box (case (extern arg) (k2 Int#) Box
                             (1 (panic \"bad2\" Box)) (_ (con B () 2)))))
               (case (extern arg) (c Int#) Int#
                 (0 0)
                 (_ (prim add {call} {call}))))))"
    );
    opt_main(&src).0
}

/// A `case` of a lazily bound constructor that is not a value is the
/// strict binding of its computed fields (BUG-0340, the rework): building
/// `w = W x` only evaluates `x`, so `case w of W y -> 3` (and `_ -> 3`) is
/// `let! u = x in 3`. No `case w` remains, nor the binding of `w`, which
/// nothing else uses: only `let! u = t1` in each copy of `g`.
#[test]
fn case_of_a_lazy_constructor_is_the_strict_binding_of_its_field() {
    for alt in ["(_ 3)", "((W y) 3)"] {
        let m = lazy_constructor_main(
            &format!(
                "(def g (-> Box Int#)
                   (lam ((x Box)) (let ((w W (con W () x))) (case w (s W) Int# {alt}))))"
            ),
            "(g t1)",
        );
        assert!(
            !m.contains("(case w") && !m.contains("(con W ") && m.contains("Box t1)"),
            "{alt}:\n{m}"
        );
        assert!(m.contains("bad1"), "{alt}:\n{m}");
    }
}

/// With two computed fields, the strict bindings come in the order of
/// the fields (BUG-0340): `W2 x y` evaluates `x`, then `y`. `g` takes `y`
/// first, so that the order of the parameters (and of the lazily bound
/// arguments `t2`, `t1`) is not that of the fields.
#[test]
fn case_of_a_lazy_constructor_binds_its_fields_in_order() {
    let m = lazy_constructor_main(
        "(def g (-> Box Box Int#)
           (lam ((y Box) (x Box))
             (let ((w W2 (con W2 () x y))) (case w (s W2) Int# (_ 3)))))",
        "(g t2 t1)",
    );
    assert!(!m.contains("(case w") && !m.contains("(con W2 "), "{m}");
    let (Some(i1), Some(i2)) = (m.find("Box t1)"), m.find("Box t2)")) else {
        panic!("no strict binding of the fields:\n{m}");
    };
    assert!(i1 < i2, "{m}");
}

/// A second `case w` inside the alternative of the first is taken apart
/// with what the first bound (BUG-0340): `w` is known there, so its
/// field is not bound again. One `let! u = t1` in each copy of `g`.
#[test]
fn case_of_an_opened_lazy_constructor_binds_its_field_once() {
    let m = lazy_constructor_main(
        "(def g (-> Box Int#)
           (lam ((x Box))
             (let ((w W (con W () x)))
               (case w (s W) Int# (_ (case w (s2 W) Int# ((W y) 3)))))))",
        "(g t1)",
    );
    assert!(!m.contains("(case w") && !m.contains("(con W "), "{m}");
    assert_eq!(m.matches("Box t1)").count(), 2, "{m}");
}

/// A strict binding of a lazily bound constructor that is not a value is
/// opened the same way (BUG-0340): `let! y = w` is `let! u = x`, and `y`
/// (that is `w`) is known in the rest, so the `case y` there binds no
/// field again.
#[test]
fn strict_binding_of_a_lazy_constructor_is_the_strict_binding_of_its_field() {
    let m = lazy_constructor_main(
        "(def g (-> Box Int#)
           (lam ((x Box))
             (let ((w W (con W () x)))
               (let! (y W w) (case y (s W) Int# ((W v) 3))))))",
        "(g t1)",
    );
    assert!(
        !m.contains("(con W ") && !m.contains("(let! (y") && !m.contains("(case y"),
        "{m}"
    );
    assert_eq!(m.matches("Box t1)").count(), 2, "{m}");
}

/// A lazily bound constructor of a linear parameter (BUG-0340): `w` and
/// its field are linear, so the `case` is not opened into `let! u = x`,
/// which would use `x` in the binding of `w` and again in `let! u`, and
/// `w` not at all. The simplified `h` (each round lints it, before it is
/// inlined into `main`) and the result pass Core Lint, and `main` still
/// evaluates the argument.
#[test]
fn case_of_a_lazy_constructor_of_a_linear_variable_passes_lint() {
    let (m, _) = opt_main(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def h (-> 1 Box Int#)
           (lam ((x 1 Box))
             (let ((w 1 W (con W () x)))
               (case w (s W) Int# ((W y) (case y (z Box) Int# ((B n) n) ((E) 0)))))))
         (def main Int#
           (h (case (extern arg) (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1)))))",
    );
    assert!(m.contains("bad"), "{m}");
}

/// A loop over a worker returning an unboxed tuple (CPR), as the inlined
/// wrappers leave it (BUG-0339's a56: `owned_loop`): `loop` takes the
/// result of `step` apart, rebuilds the box `P v k` strictly, and uses it
/// only on its exit. `RET` is what `step` returns on its exit, with the
/// array `u` it was passed. `main` passes `loop` an evaluated array, and
/// `loop` passes `step` and itself the arrays they get.
fn cpr_loop(ret: &str) -> String {
    cpr_loop_with(ret, CPR_MAIN)
}

/// The `main` of [`cpr_loop`]: it passes `loop` an evaluated array.
const CPR_MAIN: &str = "(def main Int#
       (let! (s Bytes (prim bytes_new 3)) (loop s (extern arg))))";

/// The return of `step` in [`cpr_loop`] that gives back the array it was
/// passed, evaluated when that is.
const CPR_RET: &str = "(con UTup2 (Bytes Int#) u 0)";

/// [`cpr_loop`] with `rest` (more top-level forms, `main` among them or
/// not) in place of its `main`.
fn cpr_loop_with(ret: &str, rest: &str) -> String {
    let src = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data P () (P (! Bytes) Int#))
     (extern arg () Int#)
     (def step (-> Bytes Int# (UTup2 Bytes Int#))
       (lam ((u Bytes) (i Int#))
         (case i (c Int#) (UTup2 Bytes Int#)
           (0 RET)
           (_ (step u (prim sub i 1))))))
     (def loop (-> Bytes Int# Int#)
       (lam ((a Bytes) (n Int#))
         (case (step a n) (r (UTup2 Bytes Int#)) Int#
           ((UTup2 v k)
             (let! (b P (con P () v k))
               (case (prim eq k 0) (d Int#) Int#
                 (0 (loop v (prim sub n 1)))
                 (_ (case b (s P) Int# ((P w j) (prim bytes_len w))))))))))
     ";
    format!("{}{rest}", src.replace("RET", ret))
}

/// An entry of [`cpr_loop_with`] that returns a closure passing `loop` its
/// parameter `w`, which may be a thunk (BUG-0339: `Main.sink$w`, the
/// closure of the Borrow monad). The closure stays under a `let`, so `w`
/// is no parameter of `entry`.
const CLOSURE_ENTRY: &str = "(def entry (-> Int# (-> Bytes Int#))
       (lam ((n Int#))
         (let ((g (-> Bytes Int#) (lam ((w Bytes)) (loop w n)))) g)))
     ";

/// A `main` for [`cpr_loop_with`] that calls [`CLOSURE_ENTRY`]'s closure
/// with a lazily bound thunk that may fail: `loop`'s array may be that
/// thunk.
const CLOSURE_MAIN: &str = "(def main Int#
       (let ((t Bytes (case (extern arg) (e Int#) Bytes
                        (0 (panic \"bad\" Bytes)) (_ (prim bytes_new 3)))))
         (let! (g (-> Bytes Int#) (entry (extern arg)))
           (g t))))";

/// `loop` after float-in.
fn floated_cpr_loop(ret: &str) -> String {
    floated_loop(&cpr_loop(ret))
}

/// `loop` of the program `src` after float-in, with Core Lint before and
/// after.
fn floated_loop(src: &str) -> String {
    let mut p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    strict::float_in(&mut p, &mut next);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    print::print_expr(&p.bind("loop").unwrap().expr)
}

/// The boxed field `v` of the unboxed tuple that `step` returns is
/// evaluated (BUG-0339's a56): `step` returns the array it was passed,
/// and every call passes it an evaluated one: `main`'s `let!`, and what
/// an earlier call of `step` returned. So `P v k` is a value, and
/// float-in sinks its binding into the only alternative that uses it
/// instead of building the box on every step of the loop. Knowing `v`
/// takes the parameters and the results together: `loop`'s array is
/// evaluated only if `step`'s result is, and that only if `step`'s
/// parameter is, which `loop` passes.
#[test]
fn float_in_sinks_constructors_of_evaluated_cpr_fields() {
    let m = floated_cpr_loop("(con UTup2 (Bytes Int#) u 0)");
    assert!(m.contains("(_ (let ((b P (con P () v k)))"), "{m}");
    assert!(!m.contains("(let! (b"), "{m}");
}

/// The same loop where `step` returns a lazily bound thunk that may fail
/// in the boxed field (BUG-0340): `v` may be a thunk, which building
/// `P v k` evaluates, so its `let!` stays.
#[test]
fn float_in_keeps_constructors_of_lazy_cpr_fields() {
    let m = floated_cpr_loop(
        "(let ((t Bytes (case (extern arg) (e Int#) Bytes (0 (panic \"bad\" Bytes)) (_ u))))
           (con UTup2 (Bytes Int#) t 0))",
    );
    assert!(m.contains("(let! (b P"), "{m}");
}

/// [`cpr_loop`] with an entry that `main` does not reach, passing `loop`
/// the parameter of a closure (BUG-0339: `borrow_loop`, whose dead
/// entries `Main.sink$w` → … → `Main.sink$io$w` pass the Borrow monad's
/// array to the loop). No run calls `entry`, so its call does not count:
/// `loop`'s array is still evaluated, and float-in sinks `P v k` as in
/// [`float_in_sinks_constructors_of_evaluated_cpr_fields`].
#[test]
fn float_in_sinks_constructors_past_calls_main_does_not_reach() {
    let m = floated_loop(&cpr_loop_with(
        CPR_RET,
        &format!("{CLOSURE_ENTRY}{CPR_MAIN}"),
    ));
    assert!(m.contains("(_ (let ((b P (con P () v k)))"), "{m}");
    assert!(!m.contains("(let! (b"), "{m}");
}

/// The same entry, reached: `main` calls its closure with a lazily bound
/// thunk that may fail ([`CLOSURE_MAIN`]), so `loop`'s array may be that
/// thunk, which building `P v k` evaluates: its `let!` stays.
#[test]
fn float_in_keeps_constructors_of_closure_parameters_main_reaches() {
    let m = floated_loop(&cpr_loop_with(
        CPR_RET,
        &format!("{CLOSURE_ENTRY}{CLOSURE_MAIN}"),
    ));
    assert!(m.contains("(let! (b P"), "{m}");
}

/// A callback handler is a root as `main` is (BUG-0339): C calls it, and
/// what it reaches runs. `hentry`, which `main` does not reach but the
/// handler `env_h` does, passes `loop` a lazily bound thunk that may fail,
/// so `loop`'s array may be one and the `let!` of `P v k` stays.
#[test]
fn float_in_counts_the_calls_callback_handlers_reach() {
    let m = floated_loop(&cpr_loop_with(CPR_RET, CALLBACK_ENTRY));
    assert!(m.contains("(let! (b P"), "{m}");
}

/// The forms of [`float_in_counts_the_calls_callback_handlers_reach`]:
/// [`CPR_MAIN`], and a callback handler that calls `hentry`.
const CALLBACK_ENTRY: &str = "(data Env () (Env Int#))
     (extern env_fn (Env) Int# (c (i64) i64) :callback env_h)
     (def env_h (-> Env Int# Int#) (lam ((e Env) (i Int#)) (hentry i)))
     (def hentry (-> Int# Int#)
       (lam ((m Int#))
         (let ((t Bytes (case m (c2 Int#) Bytes
                          (0 (panic \"bad\" Bytes)) (_ (prim bytes_new 3)))))
           (loop t m))))
     (def main Int#
       (let! (s Bytes (prim bytes_new 3)) (loop s (extern arg))))";

/// A function nothing calls, whose `let!` of `P x n` float-in would make
/// lazy and sink if it took `x` for evaluated (vacuously: no call passes
/// it anything).
const DEAD_FN: &str = "(def dead (-> Bytes Int# Int#)
       (lam ((x Bytes) (q Int#))
         (let! (cb P (con P () x q))
           (case (prim eq q 0) (dq Int#) Int#
             (0 q)
             (_ (case cb (sb P) Int# ((P y z) (prim bytes_len y))))))))
     ";

/// Float-in leaves the bindings that `main` does not reach as they are
/// (BUG-0339): their facts are vacuous, not proven, and a body rewritten
/// with them would keep a changed meaning for a later pass. `dead`'s
/// `x` would count as evaluated, and its `let!` become lazy; it stays.
/// Float-in still works on `loop` in the same program.
#[test]
fn float_in_leaves_bindings_main_does_not_reach() {
    let src = cpr_loop_with(CPR_RET, &format!("{CLOSURE_ENTRY}{DEAD_FN}{CPR_MAIN}"));
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let before = print::print_expr(&p.bind("dead").unwrap().expr);
    let entry = print::print_expr(&p.bind("entry").unwrap().expr);
    let mut next = p.max_id() + 1;
    assert!(strict::float_in(&mut p, &mut next) > 0);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert_eq!(
        print::print_expr(&p.bind("dead").unwrap().expr),
        before,
        "{all}"
    );
    assert_eq!(
        print::print_expr(&p.bind("entry").unwrap().expr),
        entry,
        "{all}"
    );
    let m = print::print_expr(&p.bind("loop").unwrap().expr);
    assert!(m.contains("(_ (let ((b P (con P () v k)))"), "{all}");
}

/// `main` names `f` so that float-in works on it (BUG-0339).
#[test]
fn float_in_moves_lets_into_their_only_alternative() {
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def f Int
           (let! (x Int# (extern arg))
             (let ((b Int (con I# () x)))
               (let! (c Int# (prim eq x 0))
                 (case c (k Int#) Int (0 b) (_ (con I# () 1)))))))
         (def main Int# (case f (r Int) Int# ((I# v) v)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let mut next = p.max_id() + 1;
    assert_eq!(strict::float_in(&mut p, &mut next), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = print::print_expr(&p.bind("f").unwrap().expr);
    assert!(m.contains("(0 (let ((b"), "{m}");
}

#[test]
fn dictionary_fields_become_globals() {
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a)))
         (def dInt (D Int) (con D$Dict (Int) (lam ((x Int)) x)))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert_eq!(strict::float_dict_fields(&mut p), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let d = print::print_expr(&p.bind("dInt").unwrap().expr);
    assert!(d.contains("dInt$f0"), "{d}");
}

#[test]
fn dictionary_reached_through_lets_is_floated_whole() {
    // A specialized instance with a context: the lets move to globals so
    // that the dictionary is a constructor of atoms (FEAT-0210).
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a) (-> a a)))
         (def dInt (D Int)
           (let! (f (-> Int Int) (lam ((x Int)) x))
             (let ((g (-> Int Int) (lam ((y Int)) (f y))))
               (con D$Dict (Int) f g))))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert_eq!(strict::float_dict_fields(&mut p), 2);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let d = print::print_expr(&p.bind("dInt").unwrap().expr);
    assert!(d.starts_with("(con D$Dict"), "{d}");
    assert!(d.contains("dInt$l0") && d.contains("dInt$l1"), "{d}");
    // The right-hand sides refer to what was moved before them.
    let g = print::print_expr(&p.bind("dInt$l1").unwrap().expr);
    assert!(g.contains("dInt$l0"), "{g}");
}

#[test]
fn dictionary_lets_with_work_are_not_floated() {
    // A strict let that is not a value runs when the global is evaluated:
    // the dictionary stays as it is.
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a)))
         (extern e (Int#) Unit#)
         (def dInt (D Int)
           (let! (u Unit# (extern e 1))
             (con D$Dict (Int) (lam ((x Int)) x))))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert_eq!(strict::float_dict_fields(&mut p), 0);
    let d = print::print_expr(&p.bind("dInt").unwrap().expr);
    assert!(d.contains("extern e"), "{d}");
}

#[test]
fn opt_method_of_constant_dictionary_through_strict_let() {
    // `let! d = dInt in case d of ...` with a global dictionary (the shape
    // of a do block) reduces like the case on the global itself.
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a)))
         (def dInt (D Int) (con D$Dict (Int) (lam ((x Int)) x)))
         (def main Int#
           (let! (d (D Int) dInt)
             (case d (s (D Int)) Int#
               ((D$Dict f) (case (f (con I# () 5)) (r Int) Int# ((I# v) v))))))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(m.trim(), "5");
    assert!(st.known_case >= 1, "{st:?}");
}

#[test]
fn opt_strict_let_of_known_constructor_is_substituted() {
    // `let t = I# 1 in let! u = t in case u of I# v -> ...` builds no box.
    let src = format!(
        "{PRELUDE}(def main Int#
           (let ((t Int (con I# () 1)))
             (let! (u Int t)
               (case u (s Int) Int# ((I# v) (prim add v 1))))))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "2");
}

#[test]
fn opt_inlines_lambda_bound_strictly() {
    // A strict let of a lambda is a lazy one: it moves to its only use, in
    // a lambda too, where it is then applied.
    let src = format!(
        "{PRELUDE}(def main Int#
           (let! (f (-> Int# Int#) (lam ((x Int#)) (prim add x 1)))
             (let! (g (-> Int# Int#) (lam ((y Int#)) (f y)))
               (g 2))))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "3");
}

#[test]
fn opt_dictionary_built_at_its_use_is_known() {
    // A dictionary with a lambda field, as left by inlining an instance
    // function, is known to the `case` that takes it apart.
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a)))
         (def main Int#
           (let! (d (D Int) (con D$Dict (Int) (lam ((x Int)) x)))
             (case d (s (D Int)) Int#
               ((D$Dict f) (case (f (con I# () 5)) (r Int) Int# ((I# v) v))))))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "5");
}

#[test]
fn opt_lazy_dictionary_taken_apart_is_known() {
    // A dictionary bound lazily and taken apart in two branches (an
    // instance with a context inlined before the continuation of a `do`
    // block was copied, FEAT-0156): its fields are bound, and both
    // selections are static.
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a) (-> a a)))
         (extern arg () Int#)
         (def main Int#
           (let ((d (D Int) (con D$Dict (Int) (lam ((x Int)) x)
                   (lam ((y Int)) (case y (t Int) Int ((I# n) (con I# () (prim add n 1))))))))
             (let! (c Int# (extern arg))
               (case c (k Int#) Int#
                 (0 (case d (s (D Int)) Int#
                      ((D$Dict f g) (case (f (con I# () 5)) (r Int) Int# ((I# v) v)))))
                 (_ (case d (s2 (D Int)) Int#
                      ((D$Dict f2 g2) (case (g2 (con I# () 7)) (r2 Int) Int# ((I# w) w)))))))))"
    );
    let (m, st) = opt_main(&src);
    assert!(!m.contains("D$Dict"), "{m}");
    assert!(m.contains(" 5)") && m.contains(" 8)"), "{m}");
    assert!(st.known_case >= 2, "{st:?}");
}

#[test]
fn opt_resolves_polymorphic_dictionary_under_type_application() {
    // An instance for a type constructor is `Λr. D$Dict …` with a lambda
    // field: the field moves to `dF$f0 = Λr. λx. x`, and a method call
    // through `dF @Int` is resolved and inlined (BUG-0011).
    let src = format!(
        "{PRELUDE}(data D (a) (D$Dict (-> a a)))
         (def dF (forall (r) (D r)) (tlam (r) (con D$Dict (r) (lam ((x r)) x))))
         (def main Int#
           (case (@ dF Int) (d (D Int)) Int#
             ((D$Dict f) (case (f (con I# () 5)) (s Int) Int# ((I# v) v)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    assert_eq!(strict::float_dict_fields(&mut p), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let f = print::print_expr(&p.bind("dF").unwrap().expr);
    assert!(f.contains("dF$f0"), "{f}");
    let (m, st) = opt_main(&src);
    assert_eq!(m.trim(), "5");
    assert!(st.known_case >= 1, "{st:?}");
}

#[test]
fn opt_applies_through_casts() {
    // `ret = cast retImpl` (IO's `primReturnIO` over `prim$io_return`) is
    // inlined as an alias, and the application goes through the cast.
    let src = format!(
        "{PRELUDE}(def retImpl (-> Int Int) (lam ((x Int)) x))
         (def ret (-> Int Int) (cast retImpl (-> Int Int)))
         (def main Int# (case (ret (con I# () 7)) (s Int) Int# ((I# v) v)))"
    );
    let (m, _) = opt_main(&src);
    assert_eq!(m.trim(), "7");
}

#[test]
fn opt_gives_io_functions_the_state_token() {
    // `loop` returns an IO action (a newtype over `Unit# -> a`): it gets a
    // worker `loop$io` taking the token, and running `loop a` becomes a
    // direct call without building the action's closure (BUG-0011). With
    // the casts of the result to its own type gone, CPR then returns the
    // `Int` unboxed (`loop$io$c`, FEAT-0090). (The count is not a literal:
    // a loop on literals would be unrolled, FEAT-0094.)
    let src = format!(
        "{PRELUDE}(data IO (a) :newtype (IO# (-> Unit# a)))
         (extern arg () Int#)
         (def ret (-> Int (IO Int)) (lam ((x Int)) (cast (lam ((w Unit#)) x) (IO Int))))
         (def loop (-> Int# (IO Int))
           (lam ((n Int#))
             (case n (k Int#) (IO Int)
               (0 (ret (con I# () 7)))
               (_ (loop (prim sub n 1))))))
         (def main Int#
           (let! (a Int# (extern arg))
             (case ((cast (loop a) (-> Unit# Int)) unit) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.io_arity >= 1, "{st:?}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("(loop$io$c a unit)"), "{m}");
}

#[test]
fn opt_gives_parameterless_actions_the_state_token() {
    // A top-level action that is not a state λ (`act`, run twice) gets a
    // worker taking the token instead of staying a CAF, which would keep
    // the actions it evaluated to (BUG-0067): `act` becomes a state λ (the
    // worker, called only by it, is inlined back). An action that is a λ
    // already (`one`) is not split.
    let src = format!(
        "{PRELUDE}(data IO (a) :newtype (IO# (-> Unit# a)))
         (extern arg () Int#)
         (extern out (Int#) Unit#)
         (def put (-> Int# (IO Int))
           (lam ((x Int#)) (cast (lam ((w Unit#)) (let! (u Unit# (extern out x)) (con I# () x))) (IO Int))))
         (def act (IO Int) (let! (a Int# (extern arg)) (put a)))
         (def one (IO Int) (cast (lam ((w Unit#)) (con I# () 1)) (IO Int)))
         (def run (-> (IO Int) Int#)
           (lam ((m (IO Int))) (case ((cast m (-> Unit# Int)) unit) (r Int) Int# ((I# v) v))))
         (def main Int# (prim add (prim add (run act) (run act)) (run one)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.io_arity >= 1, "{st:?}");
    assert!(io::is_state_lam(&p.bind("act").unwrap().expr), "{all}");
    assert!(p.bind("one$io").is_none(), "{all}");
}

#[test]
fn split_actions_without_optimizations() {
    // Builds without the Core optimizations (`-O0`) split the top-level
    // actions without parameters too (BUG-0067): `act` becomes a wrapper
    // calling its worker. A function and an action that is a λ already
    // stay as they are.
    let src = format!(
        "{PRELUDE}(data IO (a) :newtype (IO# (-> Unit# a)))
         (extern arg () Int#)
         (extern out (Int#) Unit#)
         (def put (-> Int# (IO Int))
           (lam ((x Int#)) (cast (lam ((w Unit#)) (let! (u Unit# (extern out x)) (con I# () x))) (IO Int))))
         (def act (IO Int) (let! (a Int# (extern arg)) (put a)))
         (def one (IO Int) (cast (lam ((w Unit#)) (con I# () 1)) (IO Int)))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert_eq!(io::split_actions(&mut p).unwrap(), 1);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(p.bind("act$io").is_some(), "{all}");
    assert!(io::is_state_lam(&p.bind("act").unwrap().expr), "{all}");
    assert!(p.bind("put$io").is_none(), "{all}");
    assert!(p.bind("one$io").is_none(), "{all}");
}

#[test]
fn opt_gives_state_functions_the_state() {
    // `loop` returns a newtype over a state function `Int -> P Int Int`
    // (CirkaLang's `Borrow`, FEAT-0220): like an IO action, it gets a
    // worker `loop$io` taking the state, and running `loop c` becomes a
    // direct call; CPR then sees through the cast of the tail call.
    let src = format!(
        "{PRELUDE}(data P (a b) (MkP a b))
         (data St (s a) :newtype (St# (-> s (P s a))))
         (def done (-> Int (St Int Int))
           (lam ((x Int)) (cast (lam ((w Int)) (con MkP (Int Int) w x)) (St Int Int))))
         (def loop (-> Int# (St Int Int))
           (lam ((n Int#))
             (case n (k Int#) (St Int Int)
               (0 (done (con I# () 7)))
               (_ (loop (prim sub n 1))))))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case ((cast (loop c) (-> Int (P Int Int))) (con I# () 1)) (r (P Int Int)) Int#
               ((MkP a b) (case b (q Int) Int# ((I# v) v))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.io_arity >= 1, "{st:?}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("loop$io"), "{m}");
    assert!(!m.contains("(con MkP"), "{all}");
}

#[test]
fn state_token_needs_a_newtype_for_other_states() {
    // A function returning a plain function type is not split: only
    // `Unit# -> a` or a newtype says the result is run once.
    let src = format!(
        "{PRELUDE}(def f (-> Int# (-> Int Int))
           (lam ((n Int#)) (let ((t Int (con I# () n))) (lam ((x Int)) t))))
         (def main Int# (case ((f 3) (con I# () 1)) (r Int) Int# ((I# v) v)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert_eq!(st.io_arity, 0, "{st:?}");
}

// ---- FEAT-0123: evaluated scrutinees, value fields, let! of a case ----

/// A comparison bound by a strict `let` and then scrutinized (CirkaLang's
/// `if`). `TAIL` is what the `False` branch does.
const STRICT_BOOL: &str = "(data Bool () (False) (True))
 (extern arg () Int#)
 (def pick (-> Bool Int# Int#)
   (lam ((b Bool) (n Int#))
     (case n (m Int#) Int#
       (0 (case b (c Bool) Int# ((False) 1) ((True) 2)))
       (_ (pick b (prim sub n 1))))))
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (s Bool (case (prim lt k 3) (c Int#) Bool
                     (0 (con False ()))
                     (_ (con True ()))))
       (case s (t Bool) Int#
         ((False) TAIL)
         ((True) 20)))))";

#[test]
fn opt_case_of_a_strict_let_of_a_comparison_builds_no_bool() {
    let (m, st) = opt_main(&STRICT_BOOL.replace("TAIL", "10"));
    assert!(!m.contains("con False"), "{m}");
    assert!(!m.contains("con True"), "{m}");
    assert!(st.known_case > 0, "{st:?}");
}

#[test]
fn opt_case_of_case_uses_variables_bound_to_constructors() {
    // One branch is an existing box, the other a new one (`if c then acc
    // else acc + 1` of an unboxed accumulator): neither is built.
    let src = "(data Int () (I# Int#))
 (extern arg () Int#)
 (def main Int#
   (let! (k Int# (extern arg))
     (let ((acc Int (con I# () k)))
       (let! (t Int (case (prim lt k 3) (c Int#) Int
                      (0 acc)
                      (_ (con I# () (prim add k 1)))))
         (case t (s Int) Int#
           ((I# u) (prim mul u 2)))))))";
    let (m, _) = opt_main(src);
    assert!(!m.contains("con I#"), "{m}");
}

#[test]
fn opt_drops_a_case_of_equal_alternatives() {
    // A case on an evaluated unboxed value whose alternatives are all the
    // same expression only chooses between equal results (BUG-0063): it
    // and the comparison it tests go.
    let src = "(extern arg () Int#)
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (c Int# (prim gt k 0))
       (case c (c1 Int#) Int#
         (0 (prim mul k 3))
         (_ (prim mul k 3))))))";
    let (m, _) = opt_main(src);
    assert!(!m.contains("(case"), "{m}");
    assert!(!m.contains("prim gt"), "{m}");
    // The case binder in the alternatives keeps the case.
    let src = "(extern arg () Int#)
 (def main Int#
   (let! (k Int# (extern arg))
     (case k (c1 Int#) Int#
       (0 (prim mul c1 3))
       (_ (prim mul c1 3)))))";
    let (m, _) = opt_main(src);
    assert!(m.contains("(case"), "{m}");
}

#[test]
fn opt_unboxes_the_returns_of_a_case_with_large_branches() {
    // `x mod 25000` inlined before a large rest (a loop printing on some
    // iterations, BUG-0063): its inner test `r > 0` chooses between equal
    // results (its other test folded) and goes, so the returns are the
    // existing box `r` and a new one. The rest is too large to copy into
    // each; the returns give the field instead: no box is built.
    let mut big = String::from("u");
    for i in 0..30 {
        big = format!("(prim add (prim mul u {i}) {big})");
    }
    let src = format!(
        "{STRICT_INT}(extern arg () Int#)
 (def main Int#
   (let! (k Int# (extern arg))
     (let ((r Int (con I# () k)))
       (let! (c Int# (prim lt k 0))
         (case (case c (c1 Int#) Int
                 (0 (let! (c2 Int# (prim gt k 0))
                      (case c2 (c3 Int#) Int (0 r) (_ r))))
                 (_ (con I# () (prim add k 7))))
               (s Int) Int#
           ((I# u) {big}))))))"
    );
    let (m, _) = opt_main(&src);
    assert!(!m.contains("con I#"), "{m}");
}

#[test]
fn opt_keeps_a_strict_let_used_by_a_branch() {
    // The value of `s` is also passed on, so the binding stays.
    let p = optimized(&STRICT_BOOL.replace("TAIL", "(pick s k)"));
    let text = print_program(&p);
    assert!(text.contains("(pick s"), "{text}");
    assert!(text.contains("(let! (s Bool"), "{text}");
}

#[test]
fn opt_keeps_a_strict_let_of_a_case_with_large_branches() {
    // Nothing is known about the inner results, and the outer branches are
    // too large to copy into both alternatives.
    let big = "(prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k (prim add k k))))))))))))))))))))";
    let src = format!(
        "(data Bool () (False) (True))
 (extern arg () Int#)
 (def isz (-> Int# Bool)
   (lam ((n Int#))
     (case n (m Int#) Bool
       (0 (con True ()))
       (_ (isz (prim sub n 1))))))
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (s Bool (case (prim lt k 3) (c Int#) Bool
                     (0 (isz k))
                     (_ (isz (prim add k 1)))))
       (case s (t Bool) Int#
         ((False) {big})
         ((True) {big})))))"
    );
    let text = print_program(&optimized(&src));
    assert!(text.contains("(let! (s Bool"), "{text}");
}

#[test]
fn opt_case_of_case_into_nested_known_returns() {
    // `if k < 3 && k > n then .. else ..` with `&&` inlined: every inner
    // return is `True` or `False` (under a nested case). `big` is larger
    // than `INLINE_SIZE`.
    let big = format!("{}k{}", "(prim add k ".repeat(40), ")".repeat(40));
    let small = "(prim sub k 1)";
    let src = |if_false: &str, if_true: &str| {
        format!(
            "(data Bool () (False) (True))
 (extern arg () Int#)
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (n Int# (extern arg))
       (let! (s Bool (case (prim lt k 3) (c Int#) Bool
                       (0 (con False ()))
                       (_ (case (prim gt k n) (d Int#) Bool
                            (0 (con False ()))
                            (_ (con True ()))))))
         (case s (t Bool) Int#
           ((False) {if_false})
           ((True) {if_true}))))))"
        )
    };
    // The large branch is selected once: the branches move into the
    // nested case and no `Bool` is built or examined (FEAT-1029); the
    // small one is copied for each `False`.
    let (m, _) = opt_main(&src(small, &big));
    assert!(!m.contains("Bool"), "{m}");
    assert_eq!(m.matches("(prim add k k)").count(), 1, "{m}");
    assert_eq!(m.matches(small).count(), 2, "{m}");
    // A large branch selected by two returns is not copied.
    let (m, _) = opt_main(&src(&big, small));
    assert!(m.contains("Bool"), "{m}");
    assert_eq!(m.matches("(prim add k k)").count(), 1, "{m}");
}

#[test]
fn opt_keeps_a_strict_let_before_a_case_of_another_variable() {
    // `s` is evaluated for its effect (it may diverge), and the `case` that
    // follows is about `o`.
    let src = "(data Bool () (False) (True))
 (extern arg () Int#)
 (def isz (-> Int# Bool)
   (lam ((n Int#))
     (case n (m Int#) Bool
       (0 (con True ()))
       (_ (isz (prim sub n 1))))))
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (o Bool (isz k))
       (let! (s Bool (case k (c Int#) Bool
                       (0 (con False ()))
                       (_ (isz k))))
         (case o (t Bool) Int#
           ((False) 10)
           ((True) 20))))))";
    let text = print_program(&optimized(src));
    assert!(text.contains("(case o"), "{text}");
    assert!(text.contains("(let! (s Bool"), "{text}");
}

#[test]
fn opt_keeps_a_strict_let_of_a_call() {
    // Nothing is known about the result of a call.
    let src = "(data Bool () (False) (True))
 (extern arg () Int#)
 (def isz (-> Int# Bool)
   (lam ((n Int#))
     (case n (m Int#) Bool
       (0 (con True ()))
       (_ (isz (prim sub n 1))))))
 (def main Int#
   (let! (k Int# (extern arg))
     (let! (s Bool (isz k))
       (case s (t Bool) Int#
         ((False) 10)
         ((True) 20)))))";
    let p = optimized(src);
    let text = print_program(&p);
    assert!(text.contains("(let! (s Bool (isz"), "{text}");
}

#[test]
fn opt_default_case_of_evaluated_variable() {
    // let! x = mk 1 in case x of _ -> ...  ⇒  the default-only `case` (the
    // `seq` of a bang pattern) disappears.
    let src = format!(
        "{PRELUDE}(extern mk (Int#) Int)
         (def main Int#
           (let! (x Int (extern mk 1))
             (case x (s Int) Int# (_ (case s (t Int) Int# ((I# v) v))))))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(m.matches("(case").count(), 1, "{m}");
    assert!(st.known_case >= 1, "{st:?}");
}

#[test]
fn opt_let_strict_of_constructor_with_value_fields() {
    // let! p = P (I# x) y in case p of P a b -> a  ⇒  the pair is never
    // built: the value field is floated out and `p` is a known constructor.
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (extern mk (Int#) Int)
         (def main Int#
           (let! (x Int# (extern arg))
             (let! (y Int (extern mk x))
               (let! (p (Pair Int Int) (con P (Int Int) (con I# () x) y))
                 (case p (s (Pair Int Int)) Int# ((P a b) (case a (t Int) Int# ((I# v) v))))))))"
    );
    let (m, st) = opt_main(&src);
    assert!(!m.contains("con P"), "{m}");
    assert!(st.known_case >= 1, "{st:?}");
}

#[test]
fn opt_let_strict_of_single_alternative_case() {
    // let! t = (case q of P a b -> P b a) in case t of P c d -> c
    //   ⇒ case q of P a b -> b  (no intermediate pair)
    let src = format!(
        "{PRELUDE}(extern mkp (Int#) (Pair Int Int))
         (def main Int#
           (let! (q (Pair Int Int) (extern mkp 1))
             (let! (t (Pair Int Int) (case q (s (Pair Int Int)) (Pair Int Int) ((P a b) (con P (Int Int) b a))))
               (case t (s2 (Pair Int Int)) Int# ((P c d) (case c (u Int) Int# ((I# v) v)))))))"
    );
    let (m, st) = opt_main(&src);
    assert!(!m.contains("con P"), "{m}");
    assert!(st.floated >= 1 && st.known_case >= 1, "{st:?}");
}

#[test]
fn opt_case_of_panic_drops_the_alternatives() {
    // FEAT-0147: case-of-case copies the outer `case` into the failing
    // branch of the inner one; the copy on the panic is dead:
    //   case (case x of 0 -> panic; _ -> mk x) of I# v -> v + v + v
    //   ⇒ case x of 0 -> panic; _ -> case mk x of I# v -> v + v + v
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (extern mk (Int#) Int)
         (def main Int#
           (let! (x Int# (extern arg))
             (case (case x (z Int#) Int (0 (panic \"boom\" Int)) (_ (extern mk x))) (s Int) Int#
               ((I# v) (prim add v (prim add v v))))))"
    );
    let (m, st) = opt_main(&src);
    assert!(m.contains("(panic \"boom\" Int#)"), "{m}");
    assert!(!m.contains("(case (panic"), "{m}");
    assert_eq!(m.matches("prim add").count(), 2, "{m}");
    assert!(st.known_case >= 1, "{st:?}");
}

// ---- FEAT-0061: specialization on static function arguments ----

#[test]
fn opt_specializes_static_function_arguments() {
    // `sumf` passes `f` unchanged to itself and only calls it: the call
    // with a lambda (capturing `k`) gets a copy `sumf$f1 k …` in which the
    // lambda is applied in place, so `I#` boxes no longer cross a call.
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def sumf (-> (-> Int Int) Int# Int# Int#)
           (lam ((f (-> Int Int)) (i Int#) (acc Int#))
             (case (prim ge i 10) (c Int#) Int#
               (0 (case (f (con I# () i)) (r Int) Int#
                    ((I# v) (sumf f (prim add i 1) (prim add acc v)))))
               (_ acc))))
         (def main Int#
           (let! (k Int# (extern arg))
             (sumf (lam ((x Int)) (case x (s Int) Int ((I# y) (con I# () (prim mul y k))))) k 0)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.fun_args >= 1, "{st:?}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("sumf$f1") && !m.contains("lam"), "{m}");
    let copy = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("sumf$f1"))
        .map(|b| print::print_expr(&b.expr))
        .unwrap();
    assert!(!copy.contains("con I#"), "{copy}");
}

#[test]
fn opt_specializes_aliases_and_partial_applications() {
    // `fold` is called with `plus2`, an alias of `plus`, and with `addk x`,
    // a partial application of a global: both are known functions (the
    // alias is replaced by what it names wherever it occurs), so both calls
    // get copies in which the function is applied in place.
    let src = format!(
        "{STRICT_INT}(extern arg () Int#)
         (def plus (-> Int Int Int)
           (lam ((a Int) (b Int))
             (case a (s Int) Int ((I# x) (case b (t Int) Int ((I# y) (con I# () (prim add x y))))))))
         (def plus2 (-> Int Int Int) plus)
         (def addk (-> Int# Int Int Int)
           (lam ((k Int#) (a Int) (b Int))
             (case a (s Int) Int
               ((I# x) (case b (t Int) Int ((I# y) (con I# () (prim add x (prim mul k y)))))))))
         (def fold (-> (-> Int Int Int) Int Int# Int)
           (lam ((f (-> Int Int Int)) (acc Int) (n Int#))
             (case n (k Int#) Int
               (0 acc)
               (_ (fold f (f acc (con I# () n)) (prim sub n 1))))))
         (def main Int#
           (let! (x Int# (extern arg))
             (case (fold plus2 (con I# () 0) x) (r Int) Int#
               ((I# v) (case (fold (addk x) (con I# () 0) x) (q Int) Int#
                 ((I# w) (prim add v w)))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert_eq!(st.fun_args, 2, "{st:?}\n{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("plus2") && !m.contains("addk"), "{m}");
    for b in p.binds.iter().filter(|b| b.name.starts_with("fold$f")) {
        let e = print::print_expr(&b.expr);
        assert!(!e.contains("con I#") && !e.contains("lam ((f"), "{e}");
    }
}

#[test]
fn opt_replaces_constants_by_their_values() {
    // FEAT-1004: `hello` (a string) and `minus1` (a constructor of a
    // literal) would be CAFs, static thunks forced at every use. The
    // string is replaced by its value wherever it occurs; `minus1` where
    // it is taken apart (also in `pick` once it is inlined and the `case`
    // on its result moves into its branches), and its box goes away.
    let src = format!(
        "{STRICT_INT}(extern put (Bytes) Unit#)
         (extern arg () Int#)
         (def hello Bytes \"hi\")
         (def minus1 Int (con I# () -1))
         (def pick (-> Int# Int)
           (lam ((x Int#)) (case x (k Int#) Int (0 minus1) (_ (con I# () x)))))
         (def main Int#
           (let! (u Unit# (extern put hello))
             (let! (u2 Unit# (extern put hello))
               (case minus1 (s Int) Int#
                 ((I# v) (case (pick (extern arg)) (t Int) Int# ((I# w) (prim add v w))))))))"
    );
    let p = optimized(&src);
    let all = print_program(&p);
    assert!(
        p.bind("hello").is_none() && p.bind("minus1").is_none(),
        "{all}"
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert_eq!(m.matches("\"hi\"").count(), 2, "{m}");
    assert!(!m.contains("minus1") && !m.contains("hello"), "{m}");
}

#[test]
fn opt_keeps_constant_fields_of_dictionaries() {
    // FEAT-1004: a field of a dictionary that is a constructor of a literal
    // is floated to a global (`dI$f1`). The global is a constant, but it
    // stays in the dictionary: its value there would not be an atom, and
    // the floating of dictionary fields (run again after the
    // specialization of `loop`) would define `dI$f1` a second time. Taken
    // apart in `loop`, the field is replaced by its value.
    let src = format!(
        "{STRICT_INT}(data D (a) (D$Dict (-> a a) Int))
         (def inc (-> Int Int)
           (lam ((x Int)) (case x (s Int) Int ((I# v) (con I# () (prim add v 1))))))
         (def dI (D Int) (con D$Dict (Int) inc (con I# () 7)))
         (def loop (forall (a) (-> (D a) Int# a a))
           (tlam (a) (lam ((d (D a)) (n Int#) (x a))
             (case n (k Int#) a
               (0 x)
               (_ (case d (s (D a)) a
                 ((D$Dict f c) (case c (t Int) a
                   ((I# m) ((@ loop a) d (prim sub n m) (f x)))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case ((@ loop Int) dI c (con I# () 0)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
}

#[test]
fn opt_keeps_polymorphic_aliases_in_dictionaries() {
    // The field `dF$f0` of the dictionary is a polymorphic alias. Replaced
    // without its type applications it would leave a `Λ` in the dictionary,
    // which the floating of dictionary fields (run again after the
    // specialization of `loop`) would define a second time as `dF$f0`.
    let src = format!(
        "{STRICT_INT}(data F (a) (F$Dict (forall (b) (-> b b)) (-> a a)))
         (def idImpl (forall (b) (-> b b)) (tlam (b) (lam ((x b)) x)))
         (def dF$f0 (forall (b) (-> b b)) (tlam (b) (@ idImpl b)))
         (def inc (-> Int Int)
           (lam ((x Int)) (case x (s Int) Int ((I# v) (con I# () (prim add v 1))))))
         (def dF (F Int) (con F$Dict (Int) dF$f0 inc))
         (def loop (forall (a) (-> (F a) Int# a a))
           (tlam (a) (lam ((d (F a)) (n Int#) (x a))
             (case n (k Int#) a
               (0 x)
               (_ (case d (s (F a)) a
                 ((F$Dict i f) ((@ loop a) d (prim sub n 1) (f ((@ i a) x))))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case ((@ loop Int) dF c (con I# () 0)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.specialized >= 1, "{st:?}");
}

// ---- FEAT-0261: evidence passing (spec-v0.0.7.md §2.7) ----

#[test]
fn opt_applies_an_action_chosen_by_a_case_in_its_branches() {
    // BUG-0034: `if c then out i else pure ()` as a step of a `do` block
    // binds the chosen action, then runs it. The action is called only
    // there, first: it is applied in the branches of the `case`, not built
    // as a closure in each iteration.
    let src = format!(
        "{PRELUDE}(data U () (MkU))
         (data IO (a) :newtype (IO# (-> Unit# a)))
         (extern out (Int#) Unit#)
         (def step (-> Int# Unit# Int#)
           (lam ((i Int#) (w Unit#))
             (case i (k Int#) Int#
               (0 0)
               (_ (let! (t (IO U) (case (prim eq (prim rem i 3) 0) (b Int#) (IO U)
                      (0 (cast (lam ((a Unit#)) (con MkU ())) (IO U)))
                      (_ (cast (lam ((a Unit#)) (let! (v Unit# (extern out i)) (con MkU ())))
                               (IO U)))))
                    (let! (x U ((cast t (-> Unit# U)) w))
                      (step (prim sub i 1) w)))))))
         (extern arg () Int#)
         (def main Int# (step (extern arg) unit))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(
        !all.contains("lam ((a") && all.contains("extern out"),
        "{all}"
    );
}

#[test]
fn opt_runs_an_action_chosen_by_cases_in_a_pure_function() {
    // FEAT-0088: a pure function runs an IO function defined by clauses
    // (`gemm a b c = primUnsafeRunIO (gemmIO a b c)` of FEAT-0252) on
    // top-level values. The action is chosen by the cases on them, after a
    // strict binding (the size of the memory, a `max`), and applied to
    // `unit` under a cast. It is applied in the branches, not built as a
    // closure that holds the fields (the array that the action updates in
    // place).
    let src = format!(
        "{PRELUDE}(data B () (MkB Int# Int#))
         (data IO (a) :newtype (IO# (-> Unit# a)))
         (extern out (Int# Int#) Unit#)
         (extern arg () Int#)
         (def ga B (let! (u Int# (extern arg)) (con MkB () u 3)))
         (def gb B (let! (u Int# (extern arg)) (con MkB () 4 u)))
         (def step (-> Int# Int#)
           (lam ((i Int#))
             (case i (k Int#) Int#
               (0 0)
               (_ (let! (t (IO B) (case ga (sa B) (IO B)
                      ((MkB p q) (case gb (sb B) (IO B)
                        ((MkB n x) (let! (m Int# (case (prim le n 1) (c Int#) Int# (0 n) (_ 1)))
                          (cast (lam ((w Unit#))
                                  (let! (v Unit# (extern out (prim mul m p) x)) (con MkB () (prim add n q) x)))
                                (IO B))))))))
                    (let! (r B (cast ((cast t (-> Unit# B)) unit) B))
                      (case r (sr B) Int#
                        ((MkB y z) (prim add z (step (prim sub i y)))))))))))
         (def main Int# (step (extern arg)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(
        !all.contains("lam ((w") && all.contains("extern out"),
        "{all}"
    );
}

#[test]
fn opt_moves_an_action_into_the_alternatives_that_run_it() {
    // BUG-0035: `when (i `mod` 3 == 0) (put (digits i))` as a step of a
    // `do` block. The action `m` (a partial application whose argument
    // is work) is used in three alternatives of the `case` deciding
    // whether to run it: it is built in those alternatives only, not as
    // a thunk in every iteration.
    let src = format!(
        "{PRELUDE}(data U () (MkU))
         (data IO (a) :newtype (IO# (-> Unit# a)))
         (extern out (Int#) Unit#)
         (def digits (-> Int# Int#)
           (lam ((n Int#))
             (case (prim lt n 10) (c Int#) Int#
               (0 (prim add (digits (prim quot n 10)) 1))
               (_ 1))))
         (def put (-> Int# Unit# U)
           (lam ((n Int#) (a Unit#))
             (case (prim lt n 10) (c Int#) U
               (0 (let! (u U (put (prim quot n 10) a))
                    (let! (v Unit# (extern out (prim rem n 10))) (con MkU ()))))
               (_ (let! (v Unit# (extern out n)) (con MkU ()))))))
         (def step (-> Int# Unit# Int#)
           (lam ((i Int#) (w Unit#))
             (case i (k Int#) Int#
               (0 0)
               (_ (let! (r Int# (prim rem i 3))
                    (let ((m (-> Unit# U) (cast ((cast put (-> Int# (IO U))) (digits i)) (-> Unit# U))))
                      (let! (x U (case (prim lt r 0) (c Int#) U
                                   (0 (case (prim gt r 0) (d Int#) U
                                        (0 (case (prim eq r 0) (g Int#) U
                                             (0 (con MkU ()))
                                             (_ (m w))))
                                        (_ (case (prim eq r 0) (h Int#) U
                                             (0 (con MkU ()))
                                             (_ (m w))))))
                                   (_ (case (prim eq (prim add r 3) 0) (e Int#) U
                                        (0 (con MkU ()))
                                        (_ (m w))))))
                        (step (prim sub i 1) w))))))))
         (extern arg () Int#)
         (def main Int# (step (extern arg) unit))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let step = print::print_expr(&p.bind("step").unwrap().expr);
    // Nothing of the action before the `case`: each running alternative
    // has its own copy.
    let head = &step[..step.find("(case (prim lt").expect(&step)];
    assert!(!head.contains("digits"), "{step}");
    assert_eq!(step.matches("(digits i)").count(), 3, "{step}");
}

#[test]
fn opt_gives_nested_newtypes_every_state() {
    // `Eff a` is a newtype over `Env -> IO a`: applying the environment
    // runs nothing, so `loop` gets one worker taking the environment and
    // the token, and running `loop 3` is a direct call.
    let src = format!(
        "{PRELUDE}(data IO (a) :newtype (IO# (-> Unit# a)))
         (data Env () (E0 Int#))
         (data Eff (a) :newtype (Eff# (-> Env (IO a))))
         (def ret (-> Int# (Eff Int))
           (lam ((x Int#))
             (cast (lam ((e Env))
                     (cast (lam ((w Unit#))
                             (case e (s Env) Int ((E0 k) (con I# () (prim add k x)))))
                           (IO Int)))
                   (Eff Int))))
         (def loop (-> Int# (Eff Int))
           (lam ((n Int#))
             (case n (k Int#) (Eff Int)
               (0 (ret 7))
               (_ (loop (prim sub n 1))))))
         (extern arg () Int#)
         (def main Int#
           (let! (a Int# (extern arg))
             (case ((cast ((cast (loop a) (-> Env (IO Int))) (con E0 () 1)) (-> Unit# Int)) unit)
               (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.io_arity >= 1, "{st:?}");
    // One worker takes both states (worker/wrapper then unboxes `Env` and
    // the result).
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("loop$io"))
        .expect(&all);
    let t = w.ty.to_string();
    assert!(
        t.contains("Unit#") && !t.contains("Eff") && !t.contains("IO"),
        "{t}\n{all}"
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("loop$io") && !m.contains("lam"), "{m}");
}

#[test]
fn opt_specializes_polymorphic_constant_dictionaries() {
    // `dId` is a dictionary for every type (an instance without a context,
    // `Λa. D$Dict …`): applied to `Int`, it is a constant, and `loop` is
    // specialized to it like to a monomorphic dictionary.
    let src = format!(
        "{STRICT_INT}(data D (a) (D$Dict (-> a a)))
         (def idf (forall (a) (-> a a)) (tlam (a) (lam ((x a)) x)))
         (def dId (forall (a) (D a)) (tlam (a) (con D$Dict (a) (@ idf a))))
         (def loop (forall (a) (-> (D a) Int# a a))
           (tlam (a) (lam ((d (D a)) (n Int#) (x a))
             (case n (k Int#) a
               (0 x)
               (_ (case d (s (D a)) a
                 ((D$Dict f) ((@ loop a) d (prim sub n 1) (f x)))))))))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case ((@ loop Int) (@ dId Int) c (con I# () 7)) (r Int) Int# ((I# v) v))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.specialized >= 1, "{st:?}\n{all}");
    assert!(!all.contains("(case d"), "{all}");
}

#[test]
fn opt_specializes_static_known_values() {
    // `h` is a list of handlers (functions in constructors), passed
    // unchanged and only scrutinized: the call with a known list, bound by
    // `let`s, gets a copy in which the `case`s on it are gone and the
    // handler is applied in place. Its free variable `k` becomes a
    // parameter of the copy.
    let src = format!(
        "{PRELUDE}(data H () (H0) (H1 (! (-> Int# Int#)) (! H)))
         (def loop (-> H Int# Int# Int#)
           (lam ((h H) (i Int#) (acc Int#))
             (case (prim ge i 10) (c Int#) Int#
               (0 (case h (s H) Int#
                    ((H1 f t) (loop h (prim add i 1) (prim add acc (f i))))
                    (_ acc)))
               (_ acc))))
         (extern arg () Int#)
         (def main Int#
           (let! (k Int# (extern arg))
             (let ((g (-> Int# Int#) (lam ((x Int#)) (prim mul x k))))
               (let ((h0 H (con H0 ())))
                 (let ((h H (con H1 () g h0)))
                   (loop h k 0))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.fun_args >= 1, "{st:?}\n{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("loop$f1") && !m.contains("con H1"), "{m}");
    let copy = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("loop$f1"))
        .map(|b| print::print_expr(&b.expr))
        .expect(&all);
    assert!(!copy.contains("H1") && copy.contains("prim mul"), "{copy}");
}

#[test]
fn opt_knows_constructors_packed_into_any() {
    // An existential field holds its value cast to `Any` (the handler in
    // a list of handlers): the cast back to its own type meets a known
    // constructor, the lambda of its field is applied in place, and the
    // packed value, now dead, is not built.
    let src = format!(
        "{PRELUDE}(data S () (MkS (! (-> Int# Int#))))
         (extern arg () Int#)
         (def main Int#
           (let! (k Int# (extern arg))
             (let! (h Any (cast (con MkS () (lam ((x Int#)) (prim mul x k))) Any))
               (let! (t S (cast h S))
                 (case t (s S) Int# ((MkS f) (f 3)))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(
        !m.contains("MkS") && !m.contains("lam") && m.contains("prim mul"),
        "{st:?}\n{m}"
    );
}

#[test]
fn opt_keeps_values_that_escape_or_are_unknown() {
    // `h` is stored in a constructor by `keep` (not only scrutinized), and
    // `loop` is called with a list read from memory: neither is copied.
    let src = format!(
        "{PRELUDE}(data H () (H0) (H1 (! (-> Int# Int#)) (! H)))
         (data Box () (B (! H)))
         (def keep (-> H Int# Box)
           (lam ((h H) (i Int#))
             (case i (c Int#) Box (0 (con B () h)) (_ (keep h (prim sub i 1))))))
         (def loop (-> H Int# Int#)
           (lam ((h H) (i Int#))
             (case i (c Int#) Int#
               (0 0)
               (_ (case h (s H) Int# ((H1 f t) (prim add (f i) (loop h (prim sub i 1)))) (_ 0))))))
         (extern arg () Int#)
         (extern readH () H)
         (def main Int#
           (let! (k Int# (extern arg))
             (let ((h H (con H1 () (lam ((x Int#)) (prim mul x k)) (con H0 ()))))
               (case (keep h k) (b Box) Int#
                 ((B q) (prim add (loop q 3) (loop (extern readH) 3)))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert_eq!(st.fun_args, 0, "{all}");
}

#[test]
fn opt_keeps_function_arguments_that_change_or_escape() {
    // `f` is not static: the recursive call passes another function, and
    // `g` stores its function in a constructor. Neither is copied.
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (data Box () (B (-> Int# Int#)))
         (def h (-> Int# Int#) (lam ((x Int#)) (prim add x 1)))
         (def f (-> (-> Int# Int#) Int# Int#)
           (lam ((k (-> Int# Int#)) (i Int#))
             (case i (c Int#) Int# (0 (k 0)) (_ (f h (prim sub i 1))))))
         (def g (-> (-> Int# Int#) Int# Box)
           (lam ((k (-> Int# Int#)) (i Int#))
             (case i (c Int#) Box (0 (con B () k)) (_ (g k (prim sub i 1))))))
         (def main Int#
           (let! (n Int# (extern arg))
             (case (g h n) (b Box) Int# ((B q) (prim add (f h n) (q 1))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert_eq!(st.fun_args, 0, "{all}");
}

// ---- FEAT-0063: redundant uniqueness checks ----

#[test]
fn opt_removes_checks_of_values_already_unique() {
    // `c1` is the result of a check and is only written in place before
    // being checked again: the second check is `c1` itself.
    let src = format!(
        "{PRELUDE}(extern buf () Bytes)
         (def main Int#
           (let! (a Bytes (extern buf))
             (let! (c1 Bytes (prim bytes_unique a))
               (let! (u1 Unit# (prim bytes_set c1 0 1))
                 (let! (c2 Bytes (prim bytes_unique c1))
                   (let! (u2 Unit# (prim bytes_set c2 1 2))
                     (prim bytes_get c2 0)))))))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(st.unique_checks, 1, "{m}");
    assert_eq!(m.matches("bytes_unique").count(), 1, "{m}");
}

#[test]
fn opt_keeps_checks_after_sharing() {
    // `c1` is passed to a C function (which may keep it) before the second
    // check, and in `g` the checked value is still used after the check,
    // so the check must copy: both checks stay.
    let src = format!(
        "{PRELUDE}(extern buf () Bytes)
         (extern keep (Bytes) Unit#)
         (def g (-> Bytes Int#)
           (lam ((a Bytes))
             (let! (c1 Bytes (prim bytes_unique a))
               (let! (c2 Bytes (prim bytes_unique c1))
                 (let! (u Unit# (prim bytes_set c2 0 1))
                   (prim bytes_get c1 0))))))
         (def main Int#
           (let! (a Bytes (extern buf))
             (let! (c1 Bytes (prim bytes_unique a))
               (let! (u1 Unit# (extern keep c1))
                 (let! (c2 Bytes (prim bytes_unique c1))
                   (let! (u2 Unit# (prim bytes_set c2 1 2))
                     (prim add (prim bytes_get c2 0) (g (extern buf)))))))))"
    );
    let (m, st) = opt_main(&src);
    assert_eq!(st.unique_checks, 0, "{m}");
}

// ---- FEAT-0064: pairs of inlined reads, float-in ----

#[test]
fn opt_floats_strict_case_into_a_later_scrutinizing_let() {
    // `c` is a pair built under a one-alternative case and taken apart by
    // the right-hand side of the next `let!`: the pair is never built.
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def main Int#
           (let! (x Int (con I# () (extern arg)))
             (let! (c (Pair Int Int) (case x (s Int) (Pair Int Int)
                   ((I# v) (con P (Int Int) x x))))
               (let! (d Int# (case c (t (Pair Int Int)) Int#
                     ((P a b) (case a (s2 Int) Int# ((I# w) w)))))
                 (prim mul d 2)))))"
    );
    let (m, _) = opt_main(&src);
    assert!(!m.contains("con P"), "{m}");
}

#[test]
fn float_in_passes_lazy_lets_and_copies_forced_bindings() {
    // `b` moves past the lazy `y` into its only alternative; `s` is used by
    // both alternatives and scrutinized by one, so each gets a copy.
    // `main` names `f` so that float-in works on it (BUG-0339).
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def f Int
           (let! (x Int# (extern arg))
             (let ((b Int (con I# () x)))
               (let ((y Int (con I# () 2)))
                 (let ((s Int (con I# () (prim add x 1))))
                   (let! (c Int# (prim eq x 0))
                     (case c (k Int#) Int
                       (0 (case s (s3 Int) Int ((I# z) (con I# () (prim add z 1)))))
                       (_ (case b (s4 Int) Int ((I# q) (case y (s5 Int) Int ((I# r) s))))))))))))
         (def main Int# (case f (t Int) Int# ((I# v) v)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    let mut next = p.max_id() + 1;
    assert!(strict::float_in(&mut p, &mut next) >= 2);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = print::print_expr(&p.bind("f").unwrap().expr);
    assert!(m.contains("(0 (let ((s"), "{m}");
    assert!(m.contains("(_ (let ((b"), "{m}");
    assert_eq!(m.matches("(prim add x 1)").count(), 2, "{m}");
}

// ---- FEAT-0065: constructed product results ----

#[test]
fn opt_returns_products_as_unboxed_tuples() {
    // `go` returns a pair of boxed Ints on every path: its worker returns
    // the two Int#s, and `main` takes them apart without a `P` or `I#`.
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def go (-> Int# Int# Int# (Pair Int Int))
           (lam ((i Int#) (a Int#) (b Int#))
             (case (prim ge i 10) (c Int#) (Pair Int Int)
               (0 (go (prim add i 1) (prim add a i) (prim mul b 2)))
               (_ (con P (Int Int) (con I# () a) (con I# () b))))))
         (def main Int#
           (case (go (extern arg) 0 1) (r (Pair Int Int)) Int#
             ((P x y) (case x (s Int) Int# ((I# u) (case y (t Int) Int# ((I# v) (prim add u v))))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.product_results >= 1, "{st:?}\n{all}");
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("go") && b.name.contains("$c"));
    let w = w.unwrap_or_else(|| panic!("{all}"));
    assert_eq!(
        w.ty.to_string().matches("UTup2 Int# Int#").count(),
        1,
        "{all}"
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("con P") && !m.contains("con I#"), "{m}");
}

// ---- FEAT-0081: a single boxed leaf ----

/// `mk` counts `k` up to `i` and returns a box built by `RET0` or `RET1`.
fn single_leaf(ret0: &str, ret1: &str) -> Program {
    let src = format!(
        "{PRELUDE}(data Box (a) (Box a))
         (def h (-> Int# Int) (lam ((x Int#)) (con I# () x)))
         (def mk (-> Int# Int# (Box Int))
           (lam ((i Int#) (k Int#))
             (case (prim lt k i) (c Int#) (Box Int)
               (0 (case (prim rem i 2) (d Int#) (Box Int) (0 {ret0}) (_ {ret1})))
               (_ (mk i (prim add k 1))))))
         (def main Int# (case (mk 3 0) (b (Box Int)) Int# ((Box x) (case x (s Int) Int# ((I# n) n)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    // `h` (an unboxed leaf in `I#`) and `mk`.
    assert_eq!(
        cpr::product_results(&mut p, &mut next),
        2,
        "{}",
        print_program(&p)
    );
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    p
}

#[test]
fn cpr_returns_an_evaluated_single_leaf() {
    // The field is a `let!` binder on one path and a constructor on the
    // other: the worker returns it as it is, and the wrapper boxes it.
    let p = single_leaf(
        "(let! (v Int (h i)) (con Box (Int) v))",
        "(con Box (Int) (con I# () 7))",
    );
    let all = print_program(&p);
    let w = p.bind("mk$c").unwrap_or_else(|| panic!("{all}"));
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# Int))", "{all}");
    let we = print::print_expr(&w.expr);
    assert!(!we.contains("con Box") && !we.contains("UTup"), "{we}");
    assert!(we.contains("(mk$c i (prim add k 1))"), "{we}");
    let m = print::print_expr(&p.bind("mk").unwrap().expr);
    assert!(m.contains("(let! (r"), "{m}");
    assert!(m.contains("(con Box (Int) r"), "{m}");
}

#[test]
fn cpr_returns_a_lazy_single_leaf_in_a_tuple() {
    // A thunk in the field on one path: the worker returns `UTup1` (its
    // field may be one), never the thunk itself.
    let p = single_leaf("(con Box (Int) (h i))", "(con Box (Int) (con I# () 7))");
    let all = print_program(&p);
    let w = p.bind("mk$c").unwrap_or_else(|| panic!("{all}"));
    assert_eq!(w.ty.to_string(), "(-> Int# (-> Int# (UTup1 Int)))", "{all}");
    let we = print::print_expr(&w.expr);
    assert!(we.contains("(con UTup1 (Int) (h i))"), "{we}");
    assert!(!we.contains("con Box"), "{we}");
    let m = print::print_expr(&p.bind("mk").unwrap().expr);
    assert!(m.contains("((UTup1 r"), "{m}");
    assert!(p.data("UTup1").is_some(), "{all}");
}

// ---- FEAT-1008: constructed sum results ----

/// `go` searches [i, n) for an `i` with `i * i == k`: `Nothing` or
/// `Just (I# i)` from a loop. `RET` is what it returns when found.
const SUM_LOOP: &str = "(data Maybe (a) (Nothing) (Just a))
 (extern arg () Int#)
 (def go (-> Int# Int# Int# (Maybe Int))
   (lam ((i Int#) (n Int#) (k Int#))
     (case (prim ge i n) (c Int#) (Maybe Int)
       (0 (case (prim eq (prim mul i i) k) (d Int#) (Maybe Int)
            (0 (go (prim add i 1) n k))
            (_ RET)))
       (_ (con Nothing (Int))))))
 (def main Int#
   (case (go 0 (extern arg) (extern arg)) (r (Maybe Int)) Int#
     ((Nothing) 7)
     ((Just x) (case x (s Int) Int# ((I# u) u)))))";

#[test]
fn opt_returns_sums_as_unboxed_tuples() {
    // The worker returns the index of the constructor and the `Int#`, and
    // `main` takes them apart without a `Just` or an `I#`.
    let src = format!(
        "{PRELUDE}{}",
        SUM_LOOP.replace("RET", "(con Just (Int) (con I# () i))")
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.product_results >= 1, "{st:?}\n{all}");
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("go") && b.name.contains("$c"));
    let w = w.unwrap_or_else(|| panic!("{all}"));
    assert_eq!(
        w.ty.to_string().matches("UTup2 Int# Int#").count(),
        1,
        "{all}"
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("con Just") && !m.contains("con I#"), "{m}");
}

#[test]
fn opt_flattens_products_inside_sum_results() {
    // `Just` of a pair of `Int`s: the worker returns the index and both
    // `Int#`s.
    let src = format!(
        "{PRELUDE}{}",
        SUM_LOOP
            .replace("(Maybe Int)", "(Maybe (Pair Int Int))")
            .replace("(con Nothing (Int))", "(con Nothing ((Pair Int Int)))")
            .replace(
                "RET",
                "(con Just ((Pair Int Int)) (con P (Int Int) (con I# () i) (con I# () n)))"
            )
            .replace(
                "((Just x) (case x (s Int) Int# ((I# u) u)))",
                "((Just x) 8)"
            )
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("go") && b.name.contains("$c"));
    let w = w.unwrap_or_else(|| panic!("{all}"));
    assert!(w.ty.to_string().contains("UTup3 Int# Int# Int#"), "{all}");
}

/// `go` returns its string argument in a `Just` when it finds `i` with
/// `i * i == 49`, `Nothing` at the end (FEAT-1012).
const SUM_BOXED: &str = "(data Maybe (a) (Nothing) (Just a))
 (extern arg () Int#)
 (def go (-> Int# Int# TY (Maybe TY))
   (lam ((i Int#) (n Int#) (s TY))
     (case (prim ge i n) (c Int#) (Maybe TY)
       (0 (case (prim eq (prim mul i i) 49) (d Int#) (Maybe TY)
            (0 (go (prim add i 1) n s))
            (_ (con Just (TY) s))))
       (_ (con Nothing (TY))))))
 (def main Int#
   (case (go 0 (extern arg) ARG) (r (Maybe TY)) Int#
     ((Nothing) 7)
     ((Just x) USE)))";

#[test]
fn opt_returns_sums_with_boxed_fields() {
    // The worker returns the index and the string itself; `Nothing` gives
    // the string the static empty one. `main` builds no `Just`.
    let src = format!(
        "{PRELUDE}{}",
        SUM_BOXED
            .replace("TY", "Bytes")
            .replace("ARG", "\"seven\"")
            .replace("USE", "(prim bytes_len x)")
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.product_results >= 1, "{st:?}\n{all}");
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("go") && b.name.contains("$c"));
    let w = w.unwrap_or_else(|| panic!("{all}"));
    assert!(w.ty.to_string().contains("UTup2 Int# Bytes"), "{all}");
    assert!(print::print_expr(&w.expr).contains("\"\""), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("con Just"), "{m}");
}

#[test]
fn opt_returns_sums_with_boxed_fields_of_any_type() {
    // A boxed `Int` leaf: `Nothing` gives it the empty string cast to `Int`.
    let src = format!(
        "{PRELUDE}{}",
        SUM_BOXED
            .replace("TY", "Int")
            .replace("ARG", "(con I# () (extern arg))")
            .replace("USE", "(case x (s Int) Int# ((I# u) u))")
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let w = p
        .binds
        .iter()
        .find(|b| b.name.starts_with("go") && b.name.contains("$c"));
    let w = w.unwrap_or_else(|| panic!("{all}"));
    assert!(w.ty.to_string().contains("UTup2 Int# Int"), "{all}");
    assert!(
        print::print_expr(&w.expr).contains("(cast \"\" Int)"),
        "{all}"
    );
}

/// Optimizes a program where `make` builds a `Node` in every return and
/// `main` is `main_body`; tells whether `make` got a worker, and prints the
/// program.
fn make_gets_worker(main_body: &str) -> (bool, String) {
    let src = format!(
        "{PRELUDE}(data Tree () (Leaf) (Node (! Tree) (! Tree)))
         (extern arg () Int#)
         (def make (-> Int# Tree)
           (lam ((d Int#))
             (case d (c Int#) Tree
               (0 (let ((a Tree (con Leaf ()))) (let ((b Tree (con Leaf ()))) (con Node () a b))))
               (_ (let! (l Tree (make (prim sub d 1)))
                    (let! (r Tree (make (prim sub d 1)))
                      (con Node () l r)))))))
         (def check (-> Tree Int#)
           (lam ((t Tree))
             (case t (u Tree) Int#
               ((Leaf) 0)
               ((Node l r) (prim add 1 (prim add (check l) (check r)))))))
         (def main Int# {main_body})"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let w = p
        .binds
        .iter()
        .any(|b| b.name.starts_with("make") && b.name.contains("$c"));
    (w, all)
}

#[test]
fn opt_splits_sums_with_boxed_fields_only_where_taken_apart() {
    // The tree is stored in fields and passed to `check`: a worker would
    // only move the allocation of each `Node` to its callers (FEAT-1012,
    // binary-trees).
    let (w, all) = make_gets_worker("(check (make (extern arg)))");
    assert!(!w, "{all}");
    // A `case` takes the result apart: the `Node` is not built.
    let (w, all) = make_gets_worker(
        "(case (make (extern arg)) (t Tree) Int# ((Leaf) 0) ((Node l r) (prim add (check l) 1)))",
    );
    assert!(w, "{all}");
    // Also through a variable bound to the call.
    let (w, all) = make_gets_worker(
        "(let! (t Tree (make (extern arg))) (case t (u Tree) Int# ((Leaf) 0) ((Node l r) (prim add (check l) (check t)))))",
    );
    assert!(w, "{all}");
}

#[test]
fn whnf_results_follow_every_return() {
    let src = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data Box (a) (B a))
     (extern arg () Int#)
     (def get (-> (Box Bytes) (UTup2 Int# Bytes))
       (lam ((b (Box Bytes)))
         (case b (c (Box Bytes)) (UTup2 Int# Bytes)
           ((B x) (con UTup2 (Int# Bytes) 1 x)))))
     (def made (-> Int# (UTup2 Int# Bytes))
       (lam ((n Int#))
         (case n (c Int#) (UTup2 Int# Bytes)
           (0 (con UTup2 (Int# Bytes) 0 \"\"))
           (1 (let! (s Bytes (prim bytes_new n)) (con UTup2 (Int# Bytes) 1 s)))
           (_ (made (prim sub n 1))))))
     (def main Int#
       (case (get (con B (Bytes) \"x\")) (u (UTup2 Int# Bytes)) Int#
         ((UTup2 t s) (case (made (extern arg)) (v (UTup2 Int# Bytes)) Int#
           ((UTup2 k w) (prim add (prim bytes_len s) (prim bytes_len w)))))))";
    let p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let r = crate::ww::whnf_results(&p);
    // The field of a lazy constructor may be a thunk.
    assert_eq!(r["get"], vec![true, false]);
    // A literal, a strict `let`, and the recursive call's own results.
    assert_eq!(r["made"], vec![true, true]);
    assert!(!r.contains_key("main"));
}

#[test]
fn opt_keeps_sums_with_boxed_fields() {
    // `Just` of a `Maybe` built by the return (a sum is not flattened
    // inside a field, and the boxed leaf is not an atom): no worker.
    let src = format!(
        "{PRELUDE}{}",
        SUM_LOOP
            .replace("(Maybe Int)", "(Maybe (Maybe Int))")
            .replace("(con Nothing (Int))", "(con Nothing ((Maybe Int)))")
            .replace(
                "RET",
                "(con Just ((Maybe Int)) (con Just (Int) (con I# () i)))"
            )
            .replace(
                "((Just x) (case x (s Int) Int# ((I# u) u)))",
                "((Just x) 8)"
            )
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(
        !p.binds
            .iter()
            .any(|b| b.name.starts_with("go") && b.name.contains("$c")),
        "{all}"
    );
}

#[test]
fn opt_sum_results_need_cheap_leaves() {
    // The `Int#` of the `Just` comes from a lazily bound call: returning it
    // flattened would make the call when the function returns, which the
    // lazy field does not. No worker.
    let src = format!(
        "{PRELUDE}(extern slow (Int#) Int#){}",
        SUM_LOOP.replace(
            "RET",
            "(let ((v Int (con I# () (extern slow i)))) (con Just (Int) v))"
        )
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(
        !p.binds
            .iter()
            .any(|b| b.name.starts_with("go") && b.name.contains("$c")),
        "{all}"
    );
}

/// FEAT-0082: the accumulator built in both branches of an `if` is taken
/// apart by the next iteration's `case`, with the increment of the index
/// in between (the shape of `foldLines` after the step is inlined).
const ACC_LOOP: &str = "(data Acc () (A (! Int#) (! Int#)))
 (extern arg () Int#)
 (def go (-> Int# Int# Int# Int# Acc)
   (lam ((i Int#) (n Int#) (x Int#) (y Int#))
     (case (prim ge i n) (c Int#) Acc
       (0 (let! (t Acc (case (prim lt i 5) (d Int#) Acc
                         (0 (let! (x2 Int# (prim add x 1)) (con A () x2 y)))
                         (_ (let! (y2 Int# (prim add y i)) (con A () x y2)))))
            (let! (j Int# (prim add i 1))
              (case t (s Acc) Acc
                ((A p q) (go j n p q))))))
       (_ (con A () x y)))))
 (def main Int#
   (case (go 0 (extern arg) 0 0) (r Acc) Int#
     ((A p q) (prim add p q))))";

#[test]
fn opt_takes_accumulators_apart_across_cheap_bindings() {
    let mut p = parse_program(FileId(0), ACC_LOOP).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    // No strict binding of an `A` is left: each branch calls the loop with
    // its fields, and no `A` is built per iteration.
    assert!(!all.contains(" Acc (case"), "{all}");
}

#[test]
fn opt_keeps_effects_between_accumulator_and_case() {
    // A binding that may fail (`quot`) is not computed before the `case`
    // that builds the accumulator: the strict binding of the record stays.
    let src = ACC_LOOP.replace(
        "(let! (j Int# (prim add i 1))",
        "(let! (j Int# (prim quot n i))",
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(all.contains(" Acc (case"), "{all}");
}

// ---- FEAT-1009: product joins ----

/// `go` builds a `P` in both branches of a case, one of them through the
/// worker of the recursive `grow` (CPR), and takes it apart right away; the
/// continuation is too large for case-of-case to copy into each branch.
/// `tail` ends the continuation.
fn join_loop(tail: &str) -> String {
    let mut big = tail.to_string();
    for k in (1..=16).rev() {
        let prev = if k == 1 {
            "x".to_string()
        } else {
            format!("v{}", k - 1)
        };
        let op = if k % 2 == 0 { "mul" } else { "add" };
        big = format!("(let! (v{k} Int# (prim {op} {prev} y)) {big})");
    }
    format!(
        "(data P () (MkP (! Int#) (! Int#)))
         (extern arg () Int#)
         (def grow (-> Int# Int# P)
           (lam ((a Int#) (b Int#))
             (case (prim lt a b) (c Int#) P
               (0 (con MkP () a b))
               (_ (grow (prim mul a 2) b)))))
         (def go (-> Int# Int# Int# Int#)
           (lam ((i Int#) (a Int#) (b Int#))
             (case (prim le i 0) (c Int#) Int#
               (0 (let! (s P (case (prim lt a b) (d Int#) P
                               (0 (con MkP () a b))
                               (_ (grow a b))))
                    (case s (t P) Int# ((MkP x y) {big}))))
               (_ (prim add a b)))))
         (def main Int# (go (extern arg) (extern arg) (extern arg)))"
    )
}

#[test]
fn opt_joins_products_built_in_branches() {
    // The branches pass the fields of `P` to a join point: the loop builds
    // no `MkP`, and its continuation is there once.
    let src = join_loop("(go (prim sub i 1) v16 y)");
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.product_joins >= 1, "{st:?}\n{all}");
    let go: String = p
        .binds
        .iter()
        .filter(|b| b.name.starts_with("go"))
        .map(|b| print::print_expr(&b.expr))
        .collect();
    assert!(!go.contains("con MkP"), "{all}");
    assert!(go.contains("UTup2"), "{all}");
    assert_eq!(all.matches("(prim mul v15").count(), 1, "{all}");
}

#[test]
fn join_passes_fields_and_keeps_panics() {
    // The pass alone: each constructor's return becomes the tuple (a strict
    // boxed field that may be a thunk evaluated first, a literal as is),
    // and the panic gets the tuple's type.
    let src = format!(
        "{PRELUDE}(data Q () (MkQ (! Int) Int#))
         (def f (-> Int# Int Int Int#)
           (lam ((c Int#) (v Int) (w Int))
             (let! (s Q (case c (d Int#) Q
                          (0 (con MkQ () v 3))
                          (1 (panic \"no\" Q))
                          (_ (con MkQ () w 4))))
               (case s (t Q) Int#
                 ((MkQ a n) (case a (u Int) Int# ((I# m) (prim add m n))))))))
         (def main Int# (f 0 (con I# () 4) (con I# () 5)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    assert_eq!(join::product_joins(&mut p, &mut next), 1);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let f = print::print_expr(&p.bind("f").unwrap().expr);
    assert!(!f.contains("con MkQ"), "{f}");
    assert_eq!(f.matches("(con UTup2 (Int Int#)").count(), 2, "{f}");
    assert_eq!(f.matches("(let! (f").count(), 2, "{f}");
    assert!(f.contains("(panic \"no\" (UTup2 Int Int#))"), "{f}");
}

#[test]
fn join_keeps_products_used_as_values() {
    // `s` is passed on, so it must be allocated (`f`). A branch that returns
    // an existing value would have to take it apart, and its cell, which the
    // continuation may reuse, would be freed (`h`, `k`).
    let src = format!(
        "{PRELUDE}(data Q () (MkQ (! Int) Int#))
         (def g (-> Q Int#) (lam ((q Q)) (case q (t Q) Int# ((MkQ a n) n))))
         (def f (-> Int# Int Q Int#)
           (lam ((c Int#) (v Int) (q Q))
             (let! (s Q (case c (d Int#) Q (0 (con MkQ () v 3)) (_ q)))
               (case s (t Q) Int# ((MkQ a n) (prim add n (g s)))))))
         (def h (-> Int# Q Q Int#)
           (lam ((c Int#) (q Q) (r Q))
             (let! (s Q (case c (d Int#) Q (0 r) (_ q)))
               (case s (t Q) Int# ((MkQ a n) n)))))
         (def k (-> Int# Int Q Q)
           (lam ((c Int#) (v Int) (q Q))
             (let! (s Q (case c (d Int#) Q (0 (con MkQ () v 3)) (_ q)))
               (case s (t Q) Q ((MkQ a n) (con MkQ () a (prim add n 1)))))))
         (def main Int#
           (let! (q Q (con MkQ () (con I# () 5) 6))
             (prim add (prim add (f 0 (con I# () 4) q) (h 1 q q))
               (case (k 1 (con I# () 4) q) (r Q) Int# ((MkQ a n) n)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    let n = join::product_joins(&mut p, &mut next);
    assert_eq!(n, 0, "{}", print_program(&p));
}

#[test]
fn lint_accepts_tuples_returned_by_branches() {
    // A case takes apart the tuple that branches return: built there, by a
    // call, or by more branches, after bindings (a join, FEAT-1009).
    let src = format!(
        "{PRELUDE}(data UTup2 (a b) (UTup2 a b))
         (extern arg () Int#)
         (def w (-> Int# (UTup2 Int# Int#)) (lam ((i Int#)) (con UTup2 (Int# Int#) i i)))
         (def main Int#
           (let! (c Int# (extern arg))
             (case (case c (k Int#) (UTup2 Int# Int#)
                     (0 (con UTup2 (Int# Int#) 1 2))
                     (1 (w 3))
                     (_ (case (prim lt c 5) (m Int#) (UTup2 Int# Int#)
                          (0 (panic \"no\" (UTup2 Int# Int#)))
                          (_ (let! (d Int# (prim add c 1)) (con UTup2 (Int# Int#) d c))))))
                   (j (UTup2 Int# Int#)) Int#
               ((UTup2 a b) (prim add a b)))))"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let errs = lint::render_errors(&lint::lint_program(&p));
    assert!(errs.is_empty(), "{errs}");
}

#[test]
fn opt_case_of_case_on_tuples_binds_no_tuple() {
    // Case-of-case copies the small alternative that takes the tuple apart
    // into both branches, which build the tuple: each copy meets a known
    // constructor without binding the tuple to its case binder, which has
    // no occurrence information yet (FEAT-1009).
    let src = "(data UTup2 (a b) (UTup2 a b))
         (extern arg () Int#)
         (def main Int#
           (let! (c Int# (extern arg))
             (case (case c (k Int#) (UTup2 Int# Int#)
                     (0 (con UTup2 (Int# Int#) 1 2))
                     (_ (con UTup2 (Int# Int#) c 3)))
                   (j (UTup2 Int# Int#)) Int#
               ((UTup2 a b) (prim add a b)))))";
    let mut p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    opt::optimize(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(!all.contains("(con UTup2"), "{all}");
}

#[test]
fn lint_rejects_misplaced_unboxed_tuples() {
    // A worker's unboxed tuple bound to a variable instead of taken apart.
    let src = format!(
        "{PRELUDE}(data UTup2 (a b) (UTup2 a b))
         (def w (-> Int# (UTup2 Int# Int#)) (lam ((i Int#)) (con UTup2 (Int# Int#) i i)))
         (def main Int#
           (let! (r (UTup2 Int# Int#) (w 1))
             (case r (s (UTup2 Int# Int#)) Int# ((UTup2 a b) a))))"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let errs = lint::render_errors(&lint::lint_program(&p));
    assert!(errs.contains("unboxed tuple"), "{errs}");
}

#[test]
fn opt_floats_single_alternative_cases_out_of_strict_lets() {
    // `let! x = case a of W b -> I# (f b) in …`: the case moves out, so `x`
    // is a known constructor and its box disappears (FEAT-0066).
    let src = format!(
        "{STRICT_INT}(data W () (W Int#))
         (extern arg () Int#)
         (def get (-> W Int# Int#)
           (lam ((w W) (n Int#))
             (let! (x Int (case w (s W) Int ((W b) (con I# () (prim add b n)))))
               (let! (y Int# (prim mul n 2))
                 (case x (t Int) Int# ((I# v) (prim add v y)))))))
         (def main Int# (get (con W () (extern arg)) (extern arg)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let all = print_program(&p);
    assert!(!all.contains("con I#"), "{all}");
}

/// The parameters and results together (BUG-0339's a56): in
/// [`cpr_loop`], `loop` passes itself the array `step` returned, and
/// `step` returns the array `loop` passed it. Each fact needs the other,
/// so the two analyses alone prove neither; together they prove both. A
/// thunk that may fail in the result proves neither. The box `P` here
/// holds the array in a lazy field: with [`cpr_loop`]'s strict field,
/// `let! b = P v k` evaluates `v` before `loop` passes it on, and the
/// joint analysis proves the parameters from that alone (R3, BUG-0344),
/// with the thunk that may fail too, but still not the result.
#[test]
fn whnf_params_and_results_prove_each_other() {
    let lazy = |ret: &str| cpr_loop(ret).replace("(P (! Bytes) Int#)", "(P Bytes Int#)");
    let p = parse_program(FileId(0), &lazy("(con UTup2 (Bytes Int#) u 0)")).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(!crate::ww::whnf_params(&p)["loop"][0]);
    assert_eq!(crate::ww::whnf_results(&p)["step"], vec![false, true]);
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert!(params["loop"][0] && params["step"][0], "{params:?}");
    assert_eq!(results["step"], vec![true, true]);
    let failing =
        "(let ((t Bytes (case (extern arg) (e Int#) Bytes (0 (panic \"bad\" Bytes)) (_ u))))
               (con UTup2 (Bytes Int#) t 0))";
    let p = parse_program(FileId(0), &lazy(failing)).unwrap();
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert!(!params["loop"][0] && !params["step"][0], "{params:?}");
    assert_eq!(results["step"], vec![false, true]);
    // The strict field (R3): the parameters, not the result.
    let p = parse_program(FileId(0), &cpr_loop(failing)).unwrap();
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert!(params["loop"][0] && params["step"][0], "{params:?}");
    assert_eq!(results["step"], vec![false, true]);
}

/// The parameters and the results of the joint analysis.
type JointFacts = (
    std::collections::HashMap<String, Vec<bool>>,
    std::collections::HashMap<String, Vec<bool>>,
);

/// Parses `src` and runs the joint analysis warm, as float-in does
/// (`ww::whnf_params_and_results_counted`), and cold, every round from
/// everything evaluated (`ww::whnf_params_and_results_cold`), both with
/// the same bindings that `main` reaches (`opt::live_globals`): the facts,
/// which must be the same (BUG-0339), with the cost of the warm one. On a
/// large stack: the `case`s of [`cpr_chain`] nest as deep as it is long.
fn joint_warm_and_cold(src: String) -> (JointFacts, crate::ww::JointCost) {
    std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let p = parse_program(FileId(0), &src).unwrap();
            assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
            let mut cost = crate::ww::JointCost::default();
            let live = crate::opt::live_globals(&p);
            let warm = crate::ww::whnf_params_and_results_counted(&p, live.as_ref(), &mut cost);
            let cold = crate::ww::whnf_params_and_results_cold(&p, live.as_ref());
            assert_eq!(warm, cold, "the warm start changed the facts");
            (warm, cost)
        })
        .unwrap()
        .join()
        .unwrap()
}

/// A chain of `n` CPR steps threading an array (BUG-0339): `main` takes
/// `s1 a0 0` apart into `a1 k1`, passes them to `s2`, and so on, and
/// returns the length of `an`; every `si` returns its parameters. `a0` is
/// evaluated (a `let!` of `bytes_new`), or with `lazy` a lazily bound
/// thunk that may fail (as in [`float_in_keeps_constructors_of_lazy_cpr_fields`]).
fn cpr_chain(n: usize, lazy: bool) -> String {
    let mut src = String::from("(data UTup2 (t0 t1) (UTup2 t0 t1))\n(extern arg () Int#)\n");
    for i in 1..=n {
        src.push_str(&format!(
            "(def s{i} (-> Bytes Int# (UTup2 Bytes Int#))
               (lam ((u{i} Bytes) (j{i} Int#)) (con UTup2 (Bytes Int#) u{i} j{i})))\n"
        ));
    }
    let mut body = format!("(prim bytes_len a{n})");
    for i in (1..=n).rev() {
        let k = if i == 1 {
            "0".to_string()
        } else {
            format!("k{}", i - 1)
        };
        body = format!(
            "(case (s{i} a{} {k}) (r{i} (UTup2 Bytes Int#)) Int# ((UTup2 a{i} k{i}) {body}))",
            i - 1
        );
    }
    let main = if lazy {
        format!(
            "(let ((a0 Bytes (case (extern arg) (e Int#) Bytes
                                (0 (panic \"bad\" Bytes)) (_ (prim bytes_new 3)))))
               {body})"
        )
    } else {
        format!("(let! (a0 Bytes (prim bytes_new 3)) {body})")
    };
    src.push_str(&format!("(def main Int# {main})\n"));
    src
}

/// The warm start of the joint analysis (each round from the last one's
/// facts) gives the facts of starting every round from everything
/// evaluated (BUG-0339): on [`cpr_loop`] with both returns.
#[test]
fn joint_analysis_warm_start_gives_the_cold_facts() {
    for ret in [
        "(con UTup2 (Bytes Int#) u 0)",
        "(let ((t Bytes (case (extern arg) (e Int#) Bytes (0 (panic \"bad\" Bytes)) (_ u))))
           (con UTup2 (Bytes Int#) t 0))",
    ] {
        joint_warm_and_cold(cpr_loop(ret));
    }
}

/// The joint analysis counts only the calls in the bindings that `main`
/// and the callback handlers reach (BUG-0339): with [`CLOSURE_ENTRY`]
/// unreached, `loop`'s array is evaluated, while Core → MIR's
/// `ww::whnf_params`, which counts every call, does not take it for one.
/// With the entry reached ([`CLOSURE_MAIN`]), or a handler passing a
/// thunk ([`CALLBACK_ENTRY`]), neither does. The warm and the cold joint
/// analyses agree on all of them.
#[test]
fn joint_analysis_counts_the_calls_the_roots_reach() {
    let dead = cpr_loop_with(CPR_RET, &format!("{CLOSURE_ENTRY}{CPR_MAIN}"));
    let p = parse_program(FileId(0), &dead).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(!crate::ww::whnf_params(&p)["loop"][0]);
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert!(params["loop"][0] && params["step"][0], "{params:?}");
    assert_eq!(results["step"], vec![true, true]);
    for src in [
        cpr_loop_with(CPR_RET, &format!("{CLOSURE_ENTRY}{CLOSURE_MAIN}")),
        cpr_loop_with(CPR_RET, CALLBACK_ENTRY),
    ] {
        let p = parse_program(FileId(0), &src).unwrap();
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        assert!(!crate::ww::whnf_params(&p)["loop"][0]);
        let (params, results) = crate::ww::whnf_params_and_results(&p);
        assert!(!params["loop"][0] && !params["step"][0], "{params:?}");
        assert_eq!(results["step"], vec![false, true]);
        joint_warm_and_cold(src);
    }
    joint_warm_and_cold(dead);
}

/// A program without `main` keeps every binding (`opt::dce_globals`
/// removes none), and the joint analysis counts every call, as before
/// BUG-0339: [`CLOSURE_ENTRY`]'s call lowers `loop`'s array.
#[test]
fn joint_analysis_without_main_counts_every_call() {
    let p = parse_program(FileId(0), &cpr_loop_with(CPR_RET, CLOSURE_ENTRY)).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let (params, _) = crate::ww::whnf_params_and_results(&p);
    assert!(!params["loop"][0], "{params:?}");
}

/// The rounds of the joint analysis on [`cpr_chain`] (BUG-0339). With
/// `a0` evaluated, every fact holds from the start: one round. With `a0`
/// a thunk, round `i` finds that `si`'s parameter and so its result are
/// not evaluated (`s(i+1)`'s parameter is the field of `si`'s result), one
/// link per round, and round `n + 1` changes nothing.
#[test]
fn joint_analysis_rounds_on_cpr_chains() {
    for n in [1, 5, 100] {
        let ((params, results), cost) = joint_warm_and_cold(cpr_chain(n, false));
        assert_eq!(cost.rounds, 1, "n = {n}: {cost:?}");
        for i in 1..=n {
            let s = format!("s{i}");
            assert_eq!(params[&s], vec![true, true], "n = {n}, {s}");
            assert_eq!(results[&s], vec![true, true], "n = {n}, {s}");
        }
        let ((params, results), cost) = joint_warm_and_cold(cpr_chain(n, true));
        assert_eq!(cost.rounds, n + 1, "n = {n}: {cost:?}");
        for i in 1..=n {
            let s = format!("s{i}");
            assert_eq!(params[&s], vec![false, true], "n = {n}, {s}");
            assert_eq!(results[&s], vec![false, true], "n = {n}, {s}");
        }
    }
}

/// The joint analysis of an evaluated [`cpr_chain`] takes work in
/// proportion to its length (BUG-0339): one round of each analysis. A
/// lazy chain is the worst case, a link per round, and so in the square
/// of its length even with the warm start; its work goes to the log only.
#[test]
fn joint_analysis_of_evaluated_chains_takes_linear_work() {
    const N: usize = 100;
    let (_, small) = joint_warm_and_cold(cpr_chain(N, false));
    let (_, large) = joint_warm_and_cold(cpr_chain(2 * N, false));
    assert!(
        large.work * 10 <= small.work * 22,
        "work {} for {N} steps, {} for {}",
        small.work,
        large.work,
        2 * N
    );
    for n in [N, 2 * N] {
        let (_, lazy) = joint_warm_and_cold(cpr_chain(n, true));
        eprintln!(
            "joint analysis of a lazy chain of {n} steps: {} rounds, work {}, first round's \
             parameters {}",
            lazy.rounds, lazy.work, lazy.first
        );
    }
}

#[test]
fn whnf_params_need_values_at_every_call() {
    // `go` gets an evaluated `W` from `main` and itself (through a newtype
    // pattern and constructor); `h` gets a thunk.
    let src = format!(
        "{STRICT_INT}(data W () (W Int#))
         (data N () :newtype (N W))
         (extern arg () Int#)
         (def go (-> N Int# Int#)
           (lam ((v N) (i Int#))
             (case i (k Int#) Int#
               (0 0)
               (_ (case v (s N) Int# ((N w) (let ((u N (con N () w))) (go u (prim sub i 1)))))))))
         (def h (-> W Int#) (lam ((w W)) (case w (s W) Int# ((W b) b))))
         (def main Int#
           (let! (a Int# (extern arg))
             (let ((t W (case a (k Int#) W (_ (con W () a)))))
               (prim add (go (con N () (con W () a)) a) (h t)))))"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let ev = crate::ww::whnf_params(&p);
    // (The `Int#` argument is no value but never needs forcing.)
    assert!(ev["go"][0]);
    assert_eq!(ev["h"], vec![false]);
}

#[test]
fn the_hook_parameter_is_never_taken_as_evaluated() {
    // No Core call passes `hook` anything, so every call passes a value
    // (vacuously). As the uncaught-exception hook, the runtime calls it
    // with the raised value as it is, maybe a thunk (05-runtime.md §6.5):
    // neither code generation nor worker/wrapper may take it as evaluated
    // (FEAT-0145). `h` is no hook.
    let src = format!(
        "{STRICT_INT}(def hook (-> Any Int#)
           (lam ((e Any)) (case (cast e Int) (s Int) Int# ((I# v) v))))
         (def h (-> Any Int#)
           (lam ((e Any)) (case (cast e Int) (s Int) Int# ((I# v) v))))
         (def main Int#
           (case (prim raise (Int) (cast (con I# () 1) Any)) (r Int) Int# ((I# v) v)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert_eq!(crate::ww::whnf_params(&p)["hook"], vec![true]);
    p.uncaught_hook = Some("hook".into());
    assert_eq!(crate::ww::whnf_params(&p)["hook"], vec![false]);
    assert_eq!(crate::ww::evaluated_params(&p)["hook"], vec![false]);
    assert_eq!(crate::ww::whnf_params(&p)["h"], vec![true]);
}

#[test]
fn evaluated_params_count_unboxed_binders() {
    // An argument of `go` uses an unboxed field, one of `h` an unboxed
    // parameter that is not safe to evaluate at the call: both are values.
    let src = format!(
        "{STRICT_INT}(data D () (D# Double#))
         (data P () (P D))
         (extern arg () Int#)
         (def go (-> D Int# D)
           (lam ((d D) (n Int#))
             (case n (k Int#) D
               (0 d)
               (_ (case d (s D) D
                    ((D# x) (go (let! (y Double# (prim fmul x x)) (con D# () y)) (prim sub n 1))))))))
         (def h (-> D Int# D)
           (lam ((d D) (n Int#))
             (case n (k Int#) D
               (0 d)
               (_ (h (let! (y Double# (prim int_to_double n)) (con D# () y)) (prim sub n 1))))))
         (def boxed (-> D P Int# D)
           (lam ((d D) (p P) (n Int#))
             (case n (k Int#) D
               (0 d)
               (_ (case p (s P) D
                    ((P x) (boxed (case x (t D) D ((D# y) (con D# () y))) p (prim sub n 1))))))))
         (def nested (-> D D Int# D)
           (lam ((d D) (e D) (n Int#))
             (case n (k Int#) D
               (0 d)
               (_ (nested (case e (s D) D
                            ((D# y) (let! (q Double# (prim fmul y y)) (con D# () q))))
                          e (prim sub n 1))))))
         (def nested_boxed (-> D P Int# D)
           (lam ((d D) (p P) (n Int#))
             (case n (k Int#) D
               (0 d)
               (_ (nested_boxed (case p (s P) D
                                  ((P x) (case x (t D) D ((D# y) (con D# () y)))))
                                p (prim sub n 1))))))
         (def main Int#
           (let! (a Int# (extern arg))
             (case (go (con D# () 1.0) a) (r1 D) Int#
               ((D# v1) (case (h (con D# () 2.0) (extern arg)) (r2 D) Int#
                 ((D# v2) (case (boxed (con D# () 3.0) (con P () (con D# () 4.0)) a) (r3 D) Int#
                   ((D# v3) (case (nested (con D# () 5.0) (con D# () 6.0) a) (r4 D) Int#
                     ((D# v4) (case (nested_boxed (con D# () 7.0) (con P () (con D# () 8.0)) a) (r5 D) Int#
                       ((D# v5) a))))))))))))"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let ev = crate::ww::evaluated_params(&p);
    assert_eq!(ev["go"], vec![true, true]);
    assert_eq!(ev["h"], vec![true, false]);
    // A field of an unboxed type read inside the argument itself.
    assert_eq!(ev["nested"], vec![true, true, true]);
    // A boxed field can be a thunk.
    assert_eq!(ev["boxed"], vec![false, true, true]);
    assert_eq!(ev["nested_boxed"], vec![false, true, true]);
}

#[test]
fn unboxed_parameters_make_later_arguments_values() {
    // `outer` is strict in `f`, which a caller passes unevaluated, so the
    // first round of worker/wrapper unboxes it. The argument of `go` reads
    // `f`: only with `f` unboxed it is safe to evaluate early, and `go`,
    // which is not strict in `z`, can be unboxed by a later round
    // (FEAT-0078).
    let src = "(data D () (D# (! Double#)))
         (extern arg () Int#)
         (def go (-> Int# D Int#)
           (lam ((n Int#) (z D))
             (case n (k Int#) Int#
               (0 0)
               (_ (case z (s D) Int#
                    ((D# v) (go (prim sub n 1)
                              (let! (y Double# (prim fmul v v)) (con D# () y)))))))))
         (def outer (-> D Int# Double#)
           (lam ((f D) (n Int#))
             (case n (k Int#) Double#
               (0 (case f (s D) Double# ((D# g) g)))
               (_ (case (go n (case f (s D) D
                                ((D# h) (let! (y Double# (prim fadd h h)) (con D# () y)))))
                        (r Int#) Double#
                    (_ (let ((t D (case f (s D) D
                                    ((D# g) (let! (y Double# (prim fmul g g)) (con D# () y))))))
                         (case t (u D) Double#
                           ((D# w) (case (outer t (prim sub n 1)) (b Double#) Double#
                                     (_ (prim fadd w b)))))))))))) 
         (def main Int#
           (let! (x Int# (extern arg))
             (let ((bad D (case x (k Int#) D (0 (panic \"zero\" D)) (_ (con D# () 1.0)))))
               (case (outer bad x) (r Double#) Int# (_ x)))))";
    let mut p = parse_program(FileId(0), src).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let all = print_program(&p);
    let go = p
        .bind("go$w")
        .unwrap_or_else(|| panic!("no worker of go:\n{all}"));
    assert_eq!(go.ty.to_string(), "(-> Int# (-> Double# Int#))", "{all}");
}

#[test]
fn newtype_constructors_cancel_with_casts() {
    // A pattern on a newtype is a cast of the value and its constructor is
    // a cast too (BUG-0008): the two cancel, and the box underneath shows
    // through to the `case`.
    let src = format!(
        "{STRICT_INT}(data N () :newtype (MkN Int))
         (extern arg () Int#)
         (def get (-> N Int#)
           (lam ((v N))
             (let ((f Int (cast v Int)))
               (case f (s Int) Int# ((I# x) x)))))
         (def main Int#
           (let! (a Int# (extern arg))
             (get (con MkN () (con I# () a)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(!m.contains("MkN") && !m.contains("I#"), "{m}");
}

#[test]
fn newtype_constructors_that_cannot_be_casts_stay() {
    // A cast can neither change linearity nor touch an unboxed value: these
    // two constructors stay. `mk` and `mku` loop so that they are not
    // inlined into a `case` that would cancel the constructors.
    let src = format!(
        "{STRICT_INT}(data H () :linear :newtype (MkH Int))
         (data U () :newtype (MkU Int#))
         (extern arg () Int#)
         (def mk (-> Int# Int H)
           (lam ((n Int#) (v Int))
             (case n (k Int#) H
               (0 (con MkH () v))
               (_ (mk (prim sub n 1) v)))))
         (def mku (-> Int# U)
           (lam ((n Int#))
             (case n (k Int#) U
               (0 (con MkU () n))
               (_ (mku (prim sub n 1))))))
         (def main Int#
           (let! (a Int# (extern arg))
             (let! (h 1 H (mk a (con I# () a)))
               (case h (s 1 H) Int#
                 ((MkH v)
                  (case v (t Int) Int#
                    ((I# x)
                     (case (mku a) (u U) Int# ((MkU y) (prim add x y))))))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    opt::optimize(&mut p).unwrap();
    let out = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{out}");
    assert!(out.contains("con MkH"), "{out}");
    assert!(out.contains("con MkU"), "{out}");
}

// ---- FEAT-0071: loop breakers of mutually recursive functions ----

/// `src` after the optimizer, which must keep it well typed.
fn optimized(src: &str) -> Program {
    let mut p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    p
}

/// Two functions calling each other, `ev` called from `main`.
const EVEN_ODD: &str = "(extern arg () Int#)
 (def ev (-> Int# Int#)
   (lam ((n Int#))
     (case n (k Int#) Int#
       (0 1)
       (_ (od (prim sub n 1))))))
 (def od (-> Int# Int#)
   (lam ((n Int#))
     (case n (k Int#) Int#
       (0 0)
       (_ (ev (prim sub n 1))))))
 (def main Int# (ev (extern arg)))";

#[test]
fn opt_inlines_one_of_two_mutually_recursive_functions() {
    let p = optimized(EVEN_ODD);
    // Of two functions of the same size the first by name stays; the other
    // is inlined into it, which makes it a self-recursive loop.
    assert!(p.bind("od").is_none(), "{}", print_program(&p));
    let ev = print::print_expr(&p.bind("ev").unwrap().expr);
    assert!(ev.contains("(ev "), "{ev}");
    assert!(!ev.contains("od"), "{ev}");
}

#[test]
fn opt_keeps_the_largest_mutually_recursive_function() {
    // `big` is the largest of the cycle big -> small -> tiny -> big, even
    // though `main` calls `tiny`.
    let src = "(extern arg () Int#)
     (def tiny (-> Int# Int#) (lam ((n Int#)) (big n)))
     (def small (-> Int# Int#) (lam ((n Int#)) (tiny (prim add n 1))))
     (def big (-> Int# Int#)
       (lam ((n Int#))
         (case n (k Int#) Int#
           (0 0)
           (_ (prim add (prim mul n 3) (small (prim sub n 2)))))))
     (def main Int# (tiny (extern arg)))";
    let p = optimized(src);
    let text = print_program(&p);
    assert!(p.bind("small").is_none(), "{text}");
    assert!(p.bind("tiny").is_none(), "{text}");
    let big = print::print_expr(&p.bind("big").unwrap().expr);
    assert!(big.contains("(big "), "{big}");
}

/// `g0 … g{n-1}`, each big and calling the small `f{k+1}` twice; `f{k}`
/// only calls `g{k}`.
fn chain_of_calls(n: usize) -> String {
    let mut src = String::from("(extern arg () Int#)\n(extern h (Int#) Int#)\n");
    for k in 0..n {
        let next = if k + 1 < n {
            format!("f{}", k + 1)
        } else {
            "h".into()
        };
        let call = |a: &str| {
            if k + 1 < n {
                format!("({next} {a})")
            } else {
                format!("(extern h {a})")
            }
        };
        let mut alts = format!(
            "(0 (prim add {} {}))",
            call("(prim add n 1)"),
            call("(prim mul n 2)")
        );
        for i in 1..8 {
            alts += &format!(
                " ({i} (prim sub (extern h (prim add n {i})) (extern h (prim mul n {i}))))"
            );
        }
        src += &format!(
            "(def g{k} (-> Int# Int#) (lam ((n Int#)) (case (extern h n) (c Int#) Int# {alts} (_ 0))))\n"
        );
        if k > 0 {
            src += &format!("(def f{k} (-> Int# Int#) (lam ((n Int#)) (g{k} n)))\n");
        }
    }
    src + "(def main Int# (g0 (extern arg)))"
}

#[test]
fn opt_bounds_the_copies_made_by_inlining() {
    // `g{k}` is called once, from `f{k}`, but `f{k}` is small and inlined
    // at both its calls: inlining `g{k}` as called once would copy it
    // 2^k times (BUG-0021). Each function adds at most `COPY_BUDGET` nodes,
    // after which the deeper ones stay calls.
    let n = 10;
    let src = chain_of_calls(n);
    let before = parse_program(FileId(0), &src).unwrap();
    assert!(opt::size(&before.bind("g1").unwrap().expr) > opt::INLINE_SIZE);
    let p = optimized(&src);
    let total: usize = p.binds.iter().map(|b| opt::size(&b.expr)).sum();
    let start: usize = before.binds.iter().map(|b| opt::size(&b.expr)).sum();
    assert!(
        total <= start + n * opt::COPY_BUDGET,
        "{total} nodes from {start}"
    );
    let kept = (1..n)
        .filter(|k| p.bind(&format!("g{k}")).is_some())
        .count();
    assert!(kept >= 2, "{}", print_program(&p));
}

/// `k0 … k{n-1}`, small, each calling the next from both alternatives of
/// a `case` (as the copies of an unrolled loop that goes on from two
/// branches do); the last calls the extern `h`.
fn chain_of_small_calls(n: usize) -> String {
    let mut src = String::from("(extern arg () Int#)\n(extern h (Int#) Int#)\n");
    for k in 0..n {
        let call = |a: &str| {
            if k + 1 < n {
                format!("(k{} {a})", k + 1)
            } else {
                format!("(extern h {a})")
            }
        };
        src += &format!(
            "(def k{k} (-> Int# Int#) (lam ((n Int#)) (case (extern h n) (c Int#) Int# (0 {}) (_ {}))))\n",
            call("(prim add n 1)"),
            call("(prim sub n 1)")
        );
    }
    src + "(def main Int# (k0 (extern arg)))"
}

#[test]
fn opt_bounds_the_copies_of_small_functions() {
    // Each `k{i}` is small and calls `k{i+1}` twice: inlining every small
    // function at every copy of its calls would copy `k{n-1}` 2^(n-1)
    // times within one round (BUG-0039). The copies beyond a function's
    // own calls add at most `SMALL_COPY_BUDGET` nodes, after which the
    // deeper ones stay calls.
    let n = 40;
    let src = chain_of_small_calls(n);
    let before = parse_program(FileId(0), &src).unwrap();
    assert!(opt::size(&before.bind("k1").unwrap().expr) <= opt::INLINE_SIZE);
    let p = optimized(&src);
    let total: usize = p.binds.iter().map(|b| opt::size(&b.expr)).sum();
    let start: usize = before.binds.iter().map(|b| opt::size(&b.expr)).sum();
    assert!(
        total <= start + n * opt::SMALL_COPY_BUDGET,
        "{total} nodes from {start}"
    );
    eprintln!("chain of {n} small functions: {total} nodes from {start}");
    let kept = (1..n)
        .filter(|k| p.bind(&format!("k{k}")).is_some())
        .count();
    assert!(kept >= 2, "{}", print_program(&p));
}

#[test]
fn opt_does_not_inline_self_recursive_functions() {
    let src = "(extern arg () Int#)
     (def down (-> Int# Int#)
       (lam ((n Int#))
         (case n (k Int#) Int#
           (0 0)
           (_ (down (prim sub n 1))))))
     (def main Int# (down (extern arg)))";
    let p = optimized(src);
    assert!(p.bind("down").is_some());
    let main = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(main.contains("(down "), "{main}");
    // Not one iteration of the loop is unrolled into `main`.
    assert!(!main.contains("case"), "{main}");
}

#[test]
fn opt_breaks_every_cycle_of_a_group() {
    // Two cycles through `hub`: taking `hub` breaks both. Then `left` and
    // `right` are inlined.
    let src = "(extern arg () Int#)
     (def left (-> Int# Int#) (lam ((n Int#)) (hub (prim sub n 1))))
     (def right (-> Int# Int#) (lam ((n Int#)) (hub (prim sub n 2))))
     (def hub (-> Int# Int#)
       (lam ((n Int#))
         (case (prim gt n 0) (k Int#) Int#
           (0 (prim add (prim mul n n) (prim mul n 3)))
           (_ (case (prim and n 1) (j Int#) Int#
             (0 (left n))
             (_ (right n)))))))
     (def main Int# (hub (extern arg)))";
    let p = optimized(src);
    let text = print_program(&p);
    assert!(p.bind("left").is_none(), "{text}");
    assert!(p.bind("right").is_none(), "{text}");
    assert!(p.bind("hub").is_some(), "{text}");
}

#[test]
fn opt_breaks_cycles_left_after_the_largest_function() {
    // big <-> x and x <-> y: taking `big` leaves the cycle x <-> y, which
    // needs a loop breaker of its own.
    let src = "(extern arg () Int#)
     (def y (-> Int# Int#)
       (lam ((n Int#))
         (case n (k Int#) Int#
           (0 0)
           (_ (x (prim sub n 1))))))
     (def x (-> Int# Int#)
       (lam ((n Int#))
         (case n (k Int#) Int#
           (0 (big 3))
           (1 (prim add n 1))
           (_ (y (prim sub n 1))))))
     (def big (-> Int# Int#)
       (lam ((n Int#))
         (case n (k Int#) Int#
           (0 (prim add (prim mul n 3) (prim mul n 5)))
           (1 (prim add (prim mul n 7) (prim mul n 11)))
           (_ (x (prim sub n 2))))))
     (def main Int# (big (extern arg)))";
    let p = optimized(src);
    let text = print_program(&p);
    assert!(p.bind("big").is_some(), "{text}");
    assert!(p.bind("x").is_some(), "{text}");
    assert!(p.bind("y").is_none(), "{text}");
}

#[test]
fn opt_floats_strict_binding_into_single_alternative_of_call() {
    // `let! b = case (call) of p -> P x y in case b of P u v -> ..`: the
    // binding moves into the alternative, where `b` is a known
    // constructor, so the pair is never built (FEAT-0079).
    let src = format!(
        "{PRELUDE}(extern arg () Int#)
         (def main Int#
           (let! (b (Pair Int Int)
                    (case (extern arg) (k Int#) (Pair Int Int)
                      (_ (con P (Int Int) (con I# () k) (con I# () k)))))
             (case b (s (Pair Int Int)) Int#
               ((P u v) (case u (s1 Int) Int# ((I# x) (case v (s2 Int) Int# ((I# y) (prim mul x y)))))))))"
    );
    let (m, _) = opt_main(&src);
    assert!(!m.contains("con P"), "{m}");
}

/// The pairs step of n-body (FEAT-0083): `mag` is floating-point
/// arithmetic and `sqrt` on evaluated values, and so are the new bodies,
/// passed to the recursive call and stored in a lazy field.
const SPECULATED_PAIRS: &str = "(data D () (D# (! Double#)))
     (data B () (B (! Double#) (! Double#)))
     (data L () (N) (C B L))
     (extern sqrt (Double#) Double#)
     (def go (-> Double# B L L)
       (lam ((dt Double#) (b B) (l L))
         (case l (s L) L
           ((N) (con C () b (con N ())))
           ((C c r) (case b (sb B) L
             ((B x m) (case c (sc B) L
               ((B x2 m2)
                 (let! (d Double# (prim fsub x x2))
                   (let ((mag D (let! (q Double# (extern sqrt d)) (con D# () (prim fdiv dt q)))))
                     (con C ()
                       (case mag (t D) B ((D# g) (con B () x (prim fmul m2 g))))
                       (go dt (case mag (t2 D) B ((D# g2) (con B () x2 (prim fmul m g2)))) r))))))))))))
     (def main Int#
       (case (go 0.5 (con B () 1.0 2.0) (con C () (con B () 3.0 4.0) (con N ()))) (s L) Int#
         ((N) 0)
         ((C h t) 1)))";

#[test]
fn speculate_evaluates_cheap_bindings_arguments_and_fields() {
    let mut p = parse_program(FileId(0), SPECULATED_PAIRS).unwrap();
    let mut next = p.max_id() + 1;
    // `mag`, the field of `C` and the argument of `go`.
    assert_eq!(strict::speculate(&mut p, &mut next), 3);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let go = print::print_expr(&p.bind("go").unwrap().expr);
    assert!(go.contains("(let! (mag D"), "{go}");
    // The field is bound before the constructor, the argument before the
    // call (inside the thunk of the lazy tail).
    assert!(go.contains("(let! (sp~"), "{go}");
    assert!(go.contains("(con C () sp~"), "{go}");
    assert!(go.contains("(go dt sp~"), "{go}");
    // The whole pipeline speculates them too.
    let mut p = parse_program(FileId(0), SPECULATED_PAIRS).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(st.speculated >= 3, "{st:?}");
}

/// `main` with a lazy binding `t = rhs` that it then uses.
fn speculated_let(decls: &str, ty: &str, rhs: &str) -> usize {
    let src = format!(
        "{STRICT_INT}(data D () (D# (! Double#)))
         (extern arg () Int#)
         {decls}
         (def f (-> Int Int) (lam ((x Int)) x))
         (def main Int#
           (let! (a Int# (extern arg))
             (let! (b Int# (extern arg))
               (let ((u Int (f (con I# () a))))
                 (let ((t {ty} {rhs}))
                   (case (f u) (s Int) Int# ((I# v) (prim add v (extern arg)))))))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{src}");
    let mut next = p.max_id() + 1;
    let n = strict::speculate(&mut p, &mut next);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    n
}

#[test]
fn speculate_keeps_what_may_fail_or_cost() {
    // Cheap and safe: arithmetic (floating-point division too) on
    // evaluated values, a pure C function.
    assert_eq!(speculated_let("", "Int", "(con I# () (prim mul a b))"), 1);
    let fdiv = "(con D# () (prim fdiv (prim int_to_double a) (prim int_to_double b)))";
    assert_eq!(speculated_let("", "D", fdiv), 1);
    let sqrt = "(extern sqrt (Double#) Double#)";
    let root = "(con D# () (extern sqrt (prim int_to_double a)))";
    assert_eq!(speculated_let(sqrt, "D", root), 1);
    // Integer division may fail.
    assert_eq!(speculated_let("", "Int", "(con I# () (prim quot a b))"), 0);
    // A call may not terminate.
    assert_eq!(speculated_let("", "Int", "(f (con I# () a))"), 0);
    // `u` is a thunk: evaluating it may run anything.
    let of_thunk = "(case u (s Int) Int ((I# y) (con I# () (prim add y 1))))";
    assert_eq!(speculated_let("", "Int", of_thunk), 0);
    // An effectful C function, and a foreign `sqrt` of another signature.
    let effect = "(con I# () (extern arg))";
    assert_eq!(speculated_let("", "Int", effect), 0);
    let foreign = "(extern sqrt (Int#) Int#)";
    assert_eq!(
        speculated_let(foreign, "Int", "(con I# () (extern sqrt a))"),
        0
    );
    // Too much work for a value that may go unused.
    let mut big = "a".to_string();
    for _ in 0..24 {
        big = format!("(prim add {big} b)");
    }
    assert_eq!(speculated_let("", "Int", &format!("(con I# () {big})")), 0);
}

// ---- FEAT-0090: case-of-case of let-wrapped constructors ----

/// A chain of `n` extern calls threading `p` and `q`: an alternative
/// larger than `INLINE_SIZE`, so that only the shape of the inner results
/// allows the case-of-case.
fn extern_chain(n: usize) -> String {
    let mut s = format!("(prim add r{} q)", n - 1);
    for k in (0..n).rev() {
        let prev = if k == 0 {
            "p".to_string()
        } else {
            format!("r{}", k - 1)
        };
        s = format!("(let! (r{k} Int# (extern work {prev} q)) {s})");
    }
    s
}

#[test]
fn opt_case_of_case_through_let_wrapped_constructors_and_a_cast() {
    // `offer` of `Std.Session` after inlining: each branch builds an
    // endpoint and wraps it, the result goes through a cast to its own
    // type (from `IO1`'s bind), and the caller takes it apart right away.
    // Neither the branch nor the endpoint is allocated.
    let big = extern_chain(16);
    let src = format!(
        "{STRICT_INT}(data Ch () (MkCh Int# Int#))
         (data Br () (L (! Ch)) (R (! Ch)))
         (extern flag () Int#)
         (extern work (Int# Int#) Int#)
         (def main Int#
           (let! (a Int# (extern flag))
             (let! (t Br (case a (k Int#) Br
                           (0 (let ((c Ch (con MkCh () a a))) (con R () c)))
                           (_ (let! (c Ch (con MkCh () a 7)) (con L () c)))))
               (let! (x Br (cast t Br))
                 (case x (s Br) Int#
                   ((L c) (case c (u Ch) Int# ((MkCh p q) {big})))
                   ((R c) (case c (u Ch) Int# ((MkCh p q) (prim add p q)))))))))"
    );
    let (m, st) = opt_main(&src);
    assert!(!m.contains("con") && !m.contains("cast"), "{m}");
    assert_eq!(m.matches("extern work").count(), 16, "{m}");
    assert!(st.known_case >= 2, "{st:?}");
}

#[test]
fn opt_keeps_casts_that_change_the_type() {
    // Only a cast to the variable's own type goes: `Any` and back stays a
    // pair of casts the lint accepts.
    let src = format!(
        "{STRICT_INT}(extern arg () Int#)
         (extern keep (Any) Int#)
         (def main Int#
           (let! (a Int# (extern arg))
             (let! (b Int (con I# () a))
               (extern keep (cast b Any)))))"
    );
    let (m, _) = opt_main(&src);
    assert!(m.contains("(cast"), "{m}");
}

// ---- FEAT-0094: loops on literal arguments ----

const FIXED_LOOPS: &str = "(extern arg () Int#)
(def pairs (-> Int# Int# Int# Int#)
  (lam ((acc Int#) (i Int#) (j Int#))
    (case (prim le 3 i) (c Int#) Int#
      (0 (case (prim le 3 j) (d Int#) Int#
           (0 (pairs (prim add acc (prim mul i j)) i (prim add j 1)))
           (_ (pairs acc (prim add i 1) (prim add i 2)))))
      (_ acc))))
(def count (-> Int# Int# Int# Int#)
  (lam ((acc Int#) (i Int#) (n Int#))
    (case (prim le n i) (c Int#) Int#
      (0 (count (prim add acc i) (prim add i 1) n))
      (_ acc))))
(def steps (-> Int# Int# Int# Int#)
  (lam ((acc Int#) (n Int#) (i Int#))
    (case (prim le n 0) (c Int#) Int#
      (0 (case (prim le 2 i) (d Int#) Int#
           (0 (steps (prim add acc i) n (prim add i 1)))
           (_ (steps acc (prim sub n 1) 0))))
      (_ acc))))
(def tree (-> Int# Int# Int#)
  (lam ((acc Int#) (n Int#))
    (case (prim lt n 2) (c Int#) Int#
      (0 (prim add (tree acc (prim sub n 1)) (tree acc (prim sub n 2))))
      (_ acc))))
(def main Int#
  (let! (a Int# (extern arg))
    (prim add (pairs a 0 1)
      (prim add (count a 0 (prim add a 9))
        (prim add (steps a 1000 0) (tree a 10))))))";

#[test]
fn unrolls_loops_with_literal_bounds() {
    let mut p = parse_program(FileId(0), FIXED_LOOPS).unwrap();
    let mut next = p.max_id() + 1;
    let n = unroll::unroll_literal_loops(&mut p, &mut next);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let main = print::print_expr(&p.bind("main").unwrap().expr);
    // `pairs a 0 1` calls the copy for i = 0, j = 1, in which the six
    // others are inlined (one tail call reaches each).
    assert!(main.contains("(pairs$kx_0_1 a)"), "{main}");
    assert!(p.bind("pairs$kx_0_2").is_none(), "{}", print_program(&p));
    // `steps a 1000 0`: a copy per step would be too many, so the step
    // count stays a parameter and only the inner loop is unrolled.
    assert!(main.contains("(steps$kx_x_0 a 1000)"), "{main}");
    // A loop bounded by a variable, and a recursion that is not a loop,
    // are left alone.
    assert!(main.contains("(count a 0"), "{main}");
    assert!(main.contains("(tree a 10)"), "{main}");
    assert_eq!(n, 7 + 3, "{}", print_program(&p));
    // The pipeline unrolls them too, and the copies stay well typed.
    let mut p = parse_program(FileId(0), FIXED_LOOPS).unwrap();
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert_eq!(st.unrolled, 10, "{st:?}");
}

// ---- FEAT-0145: `raise_io` and `cleanup` ----

/// A linear handle and the function that consumes it, for the tests below.
const HANDLE: &str = "(data Int () (I# Int#))
     (data Handle () :linear (MkHandle Int#))
     (def close (-> 1 Handle Int#) (lam ((h 1 Handle)) (case h (s 1 Handle) Int# ((MkHandle fd) fd))))\n";

fn lint_text(src: &str) -> String {
    lint::render_errors(&lint::lint_program(&parse_program(FileId(0), src).unwrap()))
}

/// `raise_io` diverges for Lint, as `raise` does (06-ir.md §1.2): a branch
/// that throws need not consume a linear value, one that returns must.
#[test]
fn lint_takes_raise_io_for_a_divergence() {
    let prog = |other: &str| {
        format!(
            "{HANDLE}(def f (-> Int# (-> 1 Handle (-> Unit# Int#)))
               (lam ((k Int#) (h 1 Handle) (w Unit#))
                 (case k (s Int#) Int#
                   (0 (close h))
                   (_ {other}))))
             (def main Int# 0)"
        )
    };
    let throw = "(case (prim raise_io (Int) (cast (con I# () 1) Any) w) (r Int) Int# ((I# v) v))";
    assert_eq!(lint_text(&prog(throw)), "");
    assert!(
        lint_text(&prog("0")).contains("used differently"),
        "{}",
        lint_text(&prog("0"))
    );
}

/// The program `guarded`/`main` around `act`: `guarded` runs `act` with a
/// `cleanup` that says 99; `catcher` has a `catch`, which `main` reaches
/// only when `act` names it.
fn cleanup_program(act: &str) -> Program {
    let src = format!(
        "(data Int () (I# Int#))
         (extern say (Int#) Unit#)
         (def guarded (-> (-> Unit# Int) Unit# Int)
           (lam ((act (-> Unit# Int)) (w Unit#))
             (prim cleanup (Int) act (lam ((e Any) (w1 Unit#)) (extern say 99)) w)))
         (def catcher (-> Unit# Int)
           (lam ((w Unit#))
             (prim catch (Int) (lam ((w1 Unit#)) (con I# () 1))
               (lam ((e Any) (w2 Unit#)) (con I# () 0)) w)))
         (def main Int# (case (guarded {act} unit) (r Int) Int# ((I# v) v)))"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    p
}

/// `resolve_cleanups` (FEAT-0145, 06-ir.md §1.8) decides on what `main`
/// reaches: with the `catch` of `catcher` live, the `cleanup` becomes a
/// `catch` that releases and throws again; with `catcher` dead, which DCE
/// removes first, it becomes the action alone and the release goes.
#[test]
fn resolve_cleanups_follows_the_catches_main_reaches() {
    let mut p = cleanup_program("catcher");
    assert_eq!(opt::resolve_cleanups(&mut p).unwrap(), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let g = print::print_expr(&p.bind("guarded").unwrap().expr);
    assert!(!g.contains("cleanup"), "{g}");
    assert!(g.contains("(prim catch (Int) act"), "{g}");
    assert!(g.contains("(extern say 99)"), "{g}");
    assert!(g.contains("(prim raise_io (Int) exn"), "{g}");

    let mut p = cleanup_program("(lam ((w Unit#)) (con I# () 2))");
    assert_eq!(opt::resolve_cleanups(&mut p).unwrap(), 1);
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    assert!(p.bind("catcher").is_none(), "{}", print_program(&p));
    let g = print::print_expr(&p.bind("guarded").unwrap().expr);
    for gone in ["cleanup", "catch", "raise_io", "say"] {
        assert!(!g.contains(gone), "{g}");
    }
    assert!(g.contains("(act w"), "{g}");
}

/// Nested `cleanup`s are all replaced, a linear token included (the
/// action alone uses it once, through a strict binding), and `optimize`
/// replaces them as well.
#[test]
fn resolve_cleanups_replaces_nested_ones_and_keeps_lint() {
    let src = |token: &str| {
        format!(
            "(data Int () (I# Int#))
             (extern say (Int#) Unit#)
             (def twice (-> {token} Unit# Int)
               (lam ((w {token} Unit#))
                 (prim cleanup (Int)
                   (lam ((w1 Unit#))
                     (prim cleanup (Int) (lam ((w2 Unit#)) (con I# () 3))
                       (lam ((e Any) (w3 Unit#)) (extern say 98)) w1))
                   (lam ((e Any) (w4 Unit#)) (extern say 99)) w)))
             (def main Int# (case (twice unit) (r Int) Int# ((I# v) v)))"
        )
    };
    for token in ["", "1"] {
        let mut p = parse_program(FileId(0), &src(token)).unwrap();
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        assert_eq!(opt::resolve_cleanups(&mut p).unwrap(), 2);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        assert!(
            !print_program(&p).contains("cleanup"),
            "{}",
            print_program(&p)
        );
        // Nothing is left to replace.
        assert_eq!(opt::resolve_cleanups(&mut p).unwrap(), 0);
    }
    let mut p = parse_program(FileId(0), &src("")).unwrap();
    opt::optimize(&mut p).unwrap();
    assert!(
        !print_program(&p).contains("cleanup"),
        "{}",
        print_program(&p)
    );
}

/// A program whose `main` is `body`, with `hook` (which calls `helper`)
/// as its uncaught-exception hook; `thrower` raises an `Int`.
fn hook_program(body: &str) -> Program {
    let src = format!(
        "(data Int () (I# Int#))
         (extern say (Int#) Unit#)
         (def helper (-> Int# Int#)
           (lam ((n Int#)) (let! (u Unit# (extern say n)) n)))
         (def hook (-> Any Int#)
           (lam ((e Any)) (case (cast e Int) (s Int) Int# ((I# v) (helper v)))))
         (def thrower (-> Int# Unit# Int)
           (lam ((n Int#) (w Unit#)) (prim raise_io (Int) (cast (con I# () n) Any) w)))
         (def main Int# {body})"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    p.uncaught_hook = Some("hook".into());
    let errs = lint::lint_program(&p);
    assert!(errs.is_empty(), "{}", lint::render_errors(&errs));
    p
}

/// The uncaught-exception hook (FEAT-0145, 06-ir.md §1.8) is a root of the
/// dead code elimination while what `main` reaches raises a value
/// (`raise`, `raise_io`): it stays with what it calls, through the
/// optimizations too. Without such a raise (nothing, or only messages of
/// the runtime) it goes with its field, as in a program without a hook.
#[test]
fn dce_keeps_the_uncaught_hook_while_main_can_raise() {
    for body in [
        "(case (thrower 3 unit) (r Int) Int# ((I# v) v))",
        "(case (prim raise (Int) (cast (con I# () 4) Any)) (r Int) Int# ((I# v) v))",
    ] {
        let mut p = hook_program(body);
        opt::dce_globals(&mut p);
        assert_eq!(p.uncaught_hook.as_deref(), Some("hook"), "{body}");
        assert!(p.bind("hook").is_some() && p.bind("helper").is_some());
        let mut q = hook_program(body);
        opt::optimize(&mut q).unwrap();
        assert_eq!(q.uncaught_hook.as_deref(), Some("hook"));
        assert!(q.bind("hook").is_some(), "{}", print_program(&q));
        assert!(lint::lint_program(&q).is_empty(), "{}", print_program(&q));
    }
    for body in ["0", "(case (panic \"boom\" Int) (r Int) Int# ((I# v) v))"] {
        let mut p = hook_program(body);
        assert_eq!(opt::dce_globals(&mut p), 3, "{body}");
        assert_eq!(p.uncaught_hook, None);
        let mut q = hook_program(body);
        opt::optimize(&mut q).unwrap();
        assert_eq!(q.uncaught_hook, None, "{}", print_program(&q));
        assert!(q.bind("hook").is_none() && q.bind("helper").is_none());
    }
}

/// Lint checks the hook: a top-level function of type `(-> Any Int#)`.
#[test]
fn lint_checks_the_uncaught_hook() {
    let lint_hook = |hook: &str| {
        let mut p = hook_program("0");
        p.uncaught_hook = Some(hook.into());
        lint::render_errors(&lint::lint_program(&p))
    };
    assert_eq!(lint_hook("hook"), "");
    assert!(
        lint_hook("helper").contains("must have type (-> Any Int#)"),
        "{}",
        lint_hook("helper")
    );
    assert!(lint_hook("nothing").contains("is not a top-level binding"));
    let mut p = parse_program(
        FileId(0),
        "(def hook (-> Any Int#) other)
         (def other (-> Any Int#) (lam ((e Any)) 1))
         (def main Int# 0)",
    )
    .unwrap();
    p.uncaught_hook = Some("hook".into());
    let errs = lint::render_errors(&lint::lint_program(&p));
    assert!(errs.contains("must be a lambda"), "{errs}");
}

/// `raise_io` returns for the strictness analysis (FEAT-0145, GHC's
/// `exnDiv`): a function that throws with it on one path before it needs
/// `x` on another is not strict in `x`, so `x` is not evaluated before the
/// call; with `raise`, which diverges, it is.
#[test]
fn strictness_takes_raise_io_for_an_effect_that_returns() {
    let strict_in_x = |throw: &str| {
        let src = format!(
            "(data Int () (I# Int#))
             (def check (-> Int Int# Unit# Int)
               (lam ((x Int) (m Int#) (w Unit#))
                 (case m (k Int#) Int
                   (0 {throw})
                   (_ (case x (s Int) Int ((I# v) (con I# () (prim add v 1))))))))
             (def main Int# 0)"
        );
        let p = parse_program(FileId(0), &src).unwrap();
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        ww::strictness(&p)["check"].1[0]
    };
    assert!(strict_in_x("(prim raise (Int) (cast (con I# () 7) Any))"));
    assert!(!strict_in_x(
        "(prim raise_io (Int) (cast (con I# () 7) Any) w)"
    ));
}

/// The functions of the effect tests below: `say` prints, `put` prints
/// through a call, `pure` takes the token and has no effect, `div_zero`
/// only fails (as `prim$div_zero`), `need` needs its `Int` after evaluating
/// its `Int#`, `ret` and `tick` are actions (a newtype of a function of
/// the token, as aCHC's `IO`) of which `tick` prints, and `f` evaluates
/// `shape` with `x`, an action `act`, an `Int#` `m` and the token `w`.
/// `main` has no `catch`.
fn effect_shape(shape: &str) -> Program {
    effect_program(shape, false)
}

/// [`effect_shape`], with a `catch` in `main` when `catch` is set.
fn effect_program(shape: &str, catch: bool) -> Program {
    let main = if catch {
        "(let! (r Int (prim catch (Int) (lam ((w1 Unit#)) (con I# () 1)) \
           (lam ((e Any) (w2 Unit#)) (con I# () 0)) unit)) 0)"
    } else {
        "0"
    };
    let src = format!(
        "(data Int () (I# (! Int#)))
         (data Env () (Env Int#))
         (data Act () :newtype (MkAct (-> Unit# Int)))
         (extern say (Int#) Unit#)
         (extern clock () Int#)
         (extern sqrt (Double#) Double#)
         (extern cirka_argc () Int#)
         (extern cirka_mutvar_new (Any) Any)
         (extern cirka_mutvar_read (Any) Any)
         (extern cirka_mutvar_write (Any Any) Unit#)
         (extern cirka_mem_read (Int# Int#) Int#)
         (extern cirka_mem_write (Int# Int# Int#) Unit#)
         (extern cirka_mem_write_f (Int# Int# Double#) Unit#)
         (extern cirka_region_get (Int#) Any)
         (extern cirka_region_set (Int# Any) Int#)
         (extern cirka_bytes_copy (Bytes Int# Bytes Int# Int#) Int#)
         (extern cirka_bytes_fill (Bytes Int#) Int#)
         (extern cirka_bytes_store (Bytes Int#) Int#)
         (extern cirka_bytes_load (Int# Int#) Bytes)
         (extern cirka_bytes_eq (Bytes Int# Bytes Int# Int#) Int#)
         (extern cirka_panic_bytes (Bytes) Unit#)
         (extern argc_c () Int# (c () i64) :link cirka_argc)
         (extern call_at (Int# Int#) Int# (c (i64) i64) :dynamic)
         (extern labs_at () Int# (c (i64) i64) :addr :link labs)
         (extern env_fn (Env) Int# (c (i64) i64) :callback env_h)
         (def env_h (-> Env Int# Int#) (lam ((e Env) (n Int#)) n))
         (def put (-> Int# Unit# Unit#) (lam ((n Int#) (w Unit#)) (extern say n)))
         (def pure (-> Unit# Int) (lam ((w Unit#)) (con I# () 1)))
         (def div_zero (-> Unit# Int)
           (lam ((u Unit#))
             (let! (v Unit# (extern cirka_panic_bytes \"divide by zero\")) (panic \"unreachable\" Int))))
         (def need (-> Int# Int Int#) (lam ((n Int#) (y Int)) (case y (s Int) Int# ((I# v) v))))
         (def ret Act (cast (lam ((w Unit#)) (con I# () 1)) Act))
         (def tick Act
           (cast (lam ((w Unit#)) (let! (u Unit# (extern say 1)) (con I# () 1))) Act))
         (def f (-> Int (-> Unit# Unit#) Int# Unit# Int#)
           (lam ((x Int) (act (-> Unit# Unit#)) (m Int#) (w Unit#)) {shape}))
         (def main Int# {main})"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    p
}

/// What is evaluated after an effect is not evaluated before it (FEAT-0145,
/// 06-ir.md §1.8: GHC's IO hack): `f`, which needs `x` after each of these
/// effects, is not strict in `x`, so neither strictify nor worker/wrapper
/// evaluates `x` before the effect. A C function called through a pointer
/// (`:dynamic`) is an effect, and so is a C function declared with a C
/// signature, even under the name of a quiet runtime function. Without an
/// effect before it, the demand counts: reading memory, libm and failures
/// are no effects, the address of a symbol (`:addr`) and a fresh callback
/// pointer (`:callback`) are no calls, and neither is a call that takes
/// the token but has no effect or only fails, a partial application or a
/// closure that is not run.
#[test]
fn strictness_keeps_demands_after_effects() {
    let after = "(case x (s2 Int) Int# ((I# v2) v2))";
    let strict_in_x = |shape: &str| ww::strictness(&effect_shape(shape))["f"].1[0];
    let effects = [
        format!("(let! (u Unit# (extern say 1)) {after})"),
        format!("(let! (u Unit# (put 1 w)) {after})"),
        format!("(let! (u Unit# (act w)) {after})"),
        format!("(let! (u Unit# (act unit)) {after})"),
        format!("(let! (u Int (prim raise_io (Int) (cast (con I# () 7) Any) w)) {after})"),
        format!(
            "(let! (u Int (prim catch (Int) (lam ((w1 Unit#)) (con I# () 1)) \
             (lam ((e Any) (w2 Unit#)) (con I# () 0)) w)) {after})"
        ),
        // The scrutinee of a `case`, an operand, a branch of the value of
        // a `let!`, a thunk forced and a local function called.
        format!("(case (extern say 1) (u Unit#) Int# (_ {after}))"),
        format!("(prim add (extern clock) {after})"),
        format!("(let! (u Unit# (case m (k Int#) Unit# (0 (extern say 1)) (_ unit))) {after})"),
        format!(
            "(let ((t Int (let! (u Unit# (extern say 1)) (con I# () 1)))) \
             (case t (s1 Int) Int# ((I# v1) {after})))"
        ),
        format!(
            "(let ((k (-> Int# Unit#) (lam ((n Int#)) (extern say n)))) \
             (let! (u Unit# (k 1)) {after}))"
        ),
        // A top-level action that prints, run with the token.
        format!("(let! (r Int ((cast tick (-> Unit# Int)) w)) {after})"),
        // A local function that returns an action, run with the token.
        format!(
            "(let ((k (-> Int# (-> Unit# Unit#)) (lam ((n Int#)) (put n)))) \
             (let! (u Unit# (k 1 w)) {after}))"
        ),
        // An argument evaluated at the call, before `need` needs `x`.
        "(need (extern clock) x)".to_string(),
        // A function pointer called, and `cirka_argc` declared as a C
        // function.
        format!("(let! (r Int# (extern call_at m 1)) {after})"),
        format!("(let! (n Int# (extern argc_c)) {after})"),
    ];
    for shape in &effects {
        assert!(!strict_in_x(shape), "strict in x after an effect: {shape}");
    }
    let quiet = [
        after.to_string(),
        format!("(let! (d Double# (extern sqrt 2.0)) {after})"),
        format!("(let! (r Any (extern cirka_mutvar_read (cast (con I# () 1) Any))) {after})"),
        format!("(let! (r Int (pure w)) {after})"),
        format!("(let! (r Int (div_zero unit)) {after})"),
        format!(
            "(let! (q Int (case m (k Int#) Int (0 (div_zero unit)) (_ (con I# () m)))) {after})"
        ),
        format!("(let! (k (-> Unit# Unit#) (put 1)) {after})"),
        format!("(let! (k (-> Unit# Unit#) (lam ((w1 Unit#)) (extern say 1))) {after})"),
        format!(
            "(let ((k (-> Int# Unit#) (lam ((n Int#)) (extern say n)))) \
             (let! (r Int (pure w)) {after}))"
        ),
        // A top-level action and a local function without an effect, run
        // or called with the token.
        format!("(let! (r Int ((cast ret (-> Unit# Int)) w)) {after})"),
        format!(
            "(let ((k (-> Unit# Int) (lam ((w1 Unit#)) (con I# () 1)))) \
             (let! (r Int (k w)) {after}))"
        ),
        "(need (extern cirka_argc) x)".to_string(),
        // The address of a symbol and a fresh callback pointer.
        format!("(let! (a Int# (extern labs_at)) {after})"),
        format!("(let! (c Int# (extern env_fn (con Env () m))) {after})"),
    ];
    for shape in &quiet {
        assert!(strict_in_x(shape), "not strict in x: {shape}");
    }
}

/// A write to the program's memory is an effect only in a program with a
/// `catch` (FEAT-0145, 06-ir.md §1.8): there, a failing demand moved before
/// the write would lose it, and the handler or what follows the `catch`
/// would read the old contents. Without a `catch`, the exception ends the
/// program, and the demand counts as before. Reading memory and making new
/// cells are no effects either way.
#[test]
fn strictness_counts_writes_only_with_a_catch() {
    let after = "(case x (s2 Int) Int# ((I# v2) v2))";
    let strict_in_x =
        |shape: &str, catch: bool| ww::strictness(&effect_program(shape, catch))["f"].1[0];
    let one = "(cast (con I# () 1) Any)";
    let array = "(prim array_new (Int) 1 (con I# () 0))";
    let writes = [
        format!("(let! (u Unit# (extern cirka_mutvar_write {one} {one})) {after})"),
        format!("(let! (u Unit# (extern cirka_mem_write m 0 1)) {after})"),
        format!("(let! (u Unit# (extern cirka_mem_write_f m 0 1.0)) {after})"),
        format!("(let! (u Int# (extern cirka_region_set m {one})) {after})"),
        format!("(let! (u Int# (extern cirka_bytes_copy \"ab\" 0 \"cd\" 0 2)) {after})"),
        format!("(let! (u Int# (extern cirka_bytes_fill \"ab\" m)) {after})"),
        format!("(let! (u Int# (extern cirka_bytes_store \"ab\" m)) {after})"),
        // The stores through a mutable borrow.
        format!("(let! (u Unit# (prim array_set_shared (Int) {array} 0 (con I# () 1))) {after})"),
        format!("(let! (u Unit# (prim bytes_set64_shared \"abcdefgh\" 0 1)) {after})"),
        format!("(let! (u Unit# (prim bytes_setf_shared \"abcdefgh\" 0 1.0)) {after})"),
        // A local function that writes, called.
        format!(
            "(let ((k (-> Int# Unit#) (lam ((n Int#)) (extern cirka_mem_write n 0 1)))) \
             (let! (u Unit# (k m)) {after}))"
        ),
    ];
    for shape in &writes {
        assert!(
            strict_in_x(shape, false),
            "not strict in x without a catch: {shape}"
        );
        assert!(
            !strict_in_x(shape, true),
            "strict in x after a write: {shape}"
        );
    }
    let reads = [
        format!("(let! (r Any (extern cirka_mutvar_new {one})) {after})"),
        format!("(let! (r Any (extern cirka_mutvar_read {one})) {after})"),
        format!("(let! (r Int# (extern cirka_mem_read m 0)) {after})"),
        format!("(let! (r Any (extern cirka_region_get m)) {after})"),
        format!("(let! (r Bytes (extern cirka_bytes_load 2 m)) {after})"),
        format!("(let! (r Int# (extern cirka_bytes_eq \"ab\" 0 \"cd\" 0 2)) {after})"),
        format!("(let! (r Int (prim array_get (Int) {array} 0)) {after})"),
    ];
    for shape in &reads {
        assert!(strict_in_x(shape, false), "not strict in x: {shape}");
        assert!(
            strict_in_x(shape, true),
            "not strict in x with a catch: {shape}"
        );
    }
}

/// strictify keeps a lazy binding needed after a write to memory lazy in a
/// program with a `catch`, and evaluates it first in one without
/// (FEAT-0145).
#[test]
fn strictify_counts_writes_only_with_a_catch() {
    let strictified = |catch: bool| {
        let one = "(cast (con I# () 1) Any)";
        let shape = format!(
            "(let ((y Int (pure unit))) \
             (let! (u Unit# (extern cirka_mutvar_write {one} {one})) \
             (case y (s Int) Int# ((I# v) v))))"
        );
        let mut p = effect_program(&shape, catch);
        let mut next = p.max_id() + 1;
        strict::strictify(&mut p, &mut next);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        print::print_expr(&p.bind("f").unwrap().expr)
    };
    let f = strictified(false);
    assert!(f.contains("(let! (y"), "{f}");
    let f = strictified(true);
    assert!(!f.contains("(let! (y"), "{f}");
}

/// A failure is no effect (FEAT-0145, 06-ir.md §1.8): the branch that
/// prints its message with `cirka_panic_bytes` and panics stays bottom, so
/// `f` is strict in what the other branch needs, as before; a function
/// that only fails (`div_zero`, as `prim$div_zero` called with `unit`)
/// is no barrier.
#[test]
fn strictness_keeps_failures_bottom() {
    let strict_in_x = |shape: &str| ww::strictness(&effect_shape(shape))["f"].1[0];
    let fail = "(let! (v Unit# (extern cirka_panic_bytes \"boom\")) (panic \"unreachable\" Int#))";
    assert!(strict_in_x(&format!(
        "(case m (k Int#) Int# (0 {fail}) (_ (case x (s Int) Int# ((I# v) v))))"
    )));
    // A branch that prints first does not fail at once: `x` is lazy.
    let print_then_fail = format!("(let! (u Unit# (extern say 1)) {fail})");
    assert!(!strict_in_x(&format!(
        "(case m (k Int#) Int# (0 {print_then_fail}) (_ (case x (s Int) Int# ((I# v) v))))"
    )));
}

/// strictify keeps a lazy binding needed after an effect lazy (FEAT-0145):
/// evaluated first, its failure would come before the output. Needed
/// before the effect, it is evaluated strictly. An argument of a known
/// strict function is not evaluated before the call when another argument
/// is evaluated at the call with an effect.
#[test]
fn strictify_keeps_demands_after_effects() {
    let strictified = |shape: &str| {
        let mut p = effect_shape(&format!("(let ((y Int (pure unit))) {shape})"));
        let mut next = p.max_id() + 1;
        strict::strictify(&mut p, &mut next);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        print::print_expr(&p.bind("f").unwrap().expr)
    };
    let need_y = "(case y (s Int) Int# ((I# v) v))";
    let f = strictified(&format!("(let! (u Unit# (extern say 1)) {need_y})"));
    assert!(!f.contains("(let! (y"), "{f}");
    let f = strictified("(case y (s Int) Int# ((I# v) (let! (u Unit# (extern say v)) v)))");
    assert!(f.contains("(let! (y"), "{f}");
    let f = strictified("(need (extern clock) y)");
    assert!(!f.contains("(let! (y"), "{f}");
    // Without the effect, `pure unit` is evaluated before `need`.
    let mut p = effect_shape("(need 1 (pure unit))");
    let mut next = p.max_id() + 1;
    assert_eq!(strict::strictify(&mut p, &mut next), 1);
    let mut p = effect_shape("(need (extern clock) (pure unit))");
    let mut next = p.max_id() + 1;
    assert_eq!(strict::strictify(&mut p, &mut next), 0);
}

#[test]
fn statics_bind_constant_constructors_to_globals() {
    // A constant application in a function becomes a global (one for both
    // copies), a nested one a global of its own; a top-level constant
    // keeps its binding, with a global for its field; polymorphic, linear
    // and non-constant applications stay where they are.
    let src = format!(
        "{PRELUDE}(data Unit () (Unit))
         (data Box (a) (Box a))
         (data List (a) (Nil) (Cons a (List a)))
         (data Lin () :linear (MkLin Int#))
         (def f (-> Int# (Box Unit))
           (lam ((x Int#))
             (case x (y Int#) (Box Unit)
               (0 (con Box (Unit) (con Unit ())))
               (_ (con Box (Unit) (con Unit ()))))))
         (def g (-> Int# (Box (Box Int)))
           (lam ((x Int#)) (con Box ((Box Int)) (con Box (Int) (con I# () 5)))))
         (def h (forall (a) (-> Int# (Box (List a))))
           (tlam (a) (lam ((x Int#)) (con Box ((List a)) (con Nil (a))))))
         (def l (-> Int# Lin) (lam ((x Int#)) (con MkLin () 3)))
         (def v (-> Int# (Box Int)) (lam ((x Int#)) (con Box (Int) (con I# () x))))
         (def k (Box Int) (con Box (Int) (con I# () 7)))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    // `f` twice, `g` three times (its fields first), the field of `k`.
    assert_eq!(statics::static_cons(&mut p), 6);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let body = |n: &str| print::print_expr(&p.bind(n).unwrap().expr);
    assert!(!body("f").contains("con Box"), "{all}");
    assert_eq!(body("f").matches("$static0").count(), 2, "{all}");
    assert_eq!(body("$static0"), "(con Box (Unit) (con Unit ()))", "{all}");
    assert_eq!(body("$static1"), "(con I# () 5)", "{all}");
    assert_eq!(body("$static2"), "(con Box (Int) $static1)", "{all}");
    assert_eq!(body("$static3"), "(con Box ((Box Int)) $static2)", "{all}");
    assert!(body("g").ends_with(" $static3)"), "{all}");
    assert!(
        body("h").contains("(con Box ((List a)) (con Nil (a)))"),
        "{all}"
    );
    assert!(body("l").contains("(con MkLin () 3)"), "{all}");
    assert!(body("v").contains("(con I# () x)"), "{all}");
    assert_eq!(body("k"), "(con Box (Int) $static4)", "{all}");
    assert_eq!(body("$static4"), "(con I# () 7)", "{all}");
}

fn nested_boxes(n: usize) -> String {
    let mut body = String::new();
    for i in 0..n {
        body.push_str(&format!("(case x{i} (y{i} Int) Int# ((I# m{i}) "));
    }
    let mut sum = "0".to_string();
    for i in 0..n {
        sum = format!("(prim add m{i} {sum})");
    }
    body.push_str(&sum);
    body.push_str(&")".repeat(2 * n));
    for i in (0..n).rev() {
        body = format!(
            "(case (case c{i} (d{i} Int#) (Box Int)
                     (0 (con Box (Int) (g c{i})))
                     (_ (con Box (Int) (g 7))))
               (s{i} (Box Int)) Int#
               ((Box x{i}) {body}))"
        );
    }
    let params: String = (0..n).map(|i| format!("(c{i} Int#) ")).collect();
    let tys = "Int# ".repeat(n);
    let args = "1 ".repeat(n);
    format!(
        "{PRELUDE}(data Box (a) (Box a))
         (def g (-> Int# Int)
           (lam ((x Int#))
             (case x (d Int#) Int (0 (con I# () 0)) (_ (g (prim sub x 1))))))
         (def f (-> {tys}Int#) (lam ({params}) {body}))
         (def main Int# (f {args}))"
    )
}

#[test]
fn case_of_case_copies_of_known_returns_are_bounded() {
    // Fourteen nested `case (case c of 0 -> Box t; _ -> Box u) of Box x ->
    // …` whose fields are thunks (no join): every inner return builds the
    // box, so case-of-case may push the outer alternative into both, but
    // copying the rest at every level makes 2^14 copies, and so does
    // copying small rests that are copied again inside (BUG-0048). `f`,
    // called twice, stays a function of its own.
    let src = nested_boxes(14).replace(
        "(def main Int# (f 1 1 1 1 1 1 1 1 1 1 1 1 1 1 ))",
        "(def main Int# (prim add (f 1 1 1 1 1 1 1 1 1 1 1 1 1 1 ) (f 0 0 0 0 0 0 0 0 0 0 0 0 0 0 )))",
    );
    assert!(src.contains("(prim add (f 1"), "{src}");
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let st = opt::optimize_with_stats(&mut p).unwrap();
    // Each round may copy within its budget; unbounded, 2^14 copies of
    // the innermost hundred nodes.
    let total: usize = p.binds.iter().map(|b| opt::size(&b.expr)).sum();
    assert!(total < 20_000, "{total} nodes");
    // About 2^14 cases taken apart without the bounds.
    assert!(st.known_case < 5_000, "{st:?}");
}

#[test]
fn join_passes_one_field() {
    // A product of one lazy field that both branches build from a value
    // (a strict `let` and a constructor) reaches the case as the field
    // itself (BUG-0048: the box of an IO result); with a thunk in a field
    // it travels in `UTup1`, not evaluated.
    let src = format!(
        "{PRELUDE}(data Box (a) (Box a))
         (def h (-> Int# Int) (lam ((x Int#)) (con I# () x)))
         (def f (-> Int# Int# Int)
           (lam ((c Int#) (y Int#))
             (case (case c (d Int#) (Box Int)
                     (0 (let! (r Int (h y)) (con Box (Int) r)))
                     (_ (con Box (Int) (con I# () 3))))
               (s (Box Int)) Int
               ((Box v) v))))
         (def k (-> Int# Int# Int)
           (lam ((c Int#) (y Int#))
             (case (case c (d Int#) (Box Int)
                     (0 (con Box (Int) (h y)))
                     (_ (con Box (Int) (con I# () 3))))
               (s (Box Int)) Int
               ((Box v) v))))
         (def main Int# (case (f 0 1) (z Int) Int# ((I# n) (case (k 0 n) (w Int) Int# ((I# m) m)))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    assert_eq!(join::product_joins(&mut p, &mut next), 2);
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let f = print::print_expr(&p.bind("f").unwrap().expr);
    assert!(!f.contains("con Box"), "{f}");
    assert!(f.contains("(let! (v"), "{f}");
    let k = print::print_expr(&p.bind("k").unwrap().expr);
    assert!(!k.contains("con Box"), "{k}");
    assert!(k.contains("(con UTup1 (Int) (h y))"), "{k}");
    assert!(k.contains("((UTup1 v) v)"), "{k}");
    assert!(p.data("UTup1").is_some(), "{all}");
}

/// `Any` is a type of any kind (FEAT-0146): an existential type
/// constructor erased to `Any` is the argument of a higher-kinded
/// parameter (`Functor Any`), and applied it is still `Any`.
#[test]
fn any_stands_for_a_type_of_any_kind() {
    assert_eq!(Type::mk_app(Type::Any, vec![Type::con("Int")]), Type::Any);
    let f = TyVar::new("f", 0);
    let fa = Type::App(Box::new(Type::Var(f.clone())), vec![Type::con("Int")]);
    assert_eq!(fa.subst(&f, &Type::Any), Type::Any);
    // `data Box = forall f. Functor f => Box (f Int)` with
    // `bump (Box x) = Box (fmap id x)`.
    let src = "(data Int () (I# Int#))
         (data Functor ((f (-> Type Type)))
           (MkFunctor (forall (a b) (-> (-> a b) (f a) (f b)))))
         (data Box () (MkBox (Functor Any) Any))
         (def fmap (forall ((f (-> Type Type)) a b) (-> (Functor f) (-> a b) (f a) (f b)))
           (tlam ((f (-> Type Type)) a b) (lam ((d (Functor f)))
             (case d (s (Functor f)) (-> (-> a b) (f a) (f b))
               ((MkFunctor m) (@ m a b))))))
         (def inc (-> Int Int) (lam ((x Int)) x))
         (def bump (-> Box Box)
           (lam ((b Box))
             (case b (s Box) Box
               ((MkBox d v) (con MkBox () d ((@ fmap Any Int Int) d inc v))))))";
    assert_eq!(lint_text(src), "");
}

/// The depth of nesting that decides whether a program is optimized is
/// found without recursion, also for a nest far deeper than the stack
/// would allow recursing over (BUG-0069).
#[test]
fn nesting_depth_without_recursion() {
    let mut e = Expr::int(0);
    for _ in 0..100 {
        e = Expr::App(Box::new(Expr::Global("f".into())), Box::new(e));
    }
    assert!(opt::nests_deeper(&e, 50));
    assert!(!opt::nests_deeper(&e, 100));
    assert_eq!(opt::depth(&e), 100);
    // The deepest binding is named with its depth.
    let p = Program {
        binds: [("shallow", Expr::int(1)), ("deep", e.clone())]
            .into_iter()
            .map(|(name, expr)| TopBind {
                name: name.into(),
                ty: Type::int(),
                expr,
                span: cirka_diagnostics::Span::DUMMY,
            })
            .collect(),
        ..Program::default()
    };
    let deep = opt::Deepest {
        binding: "deep".into(),
        depth: 100,
    };
    assert_eq!(opt::deepest(&p), Some(deep.clone()));
    assert_eq!(opt::deeper_than(&p, 99), Some(deep));
    assert_eq!(opt::deeper_than(&p, 100), None);
    // A stack sized for the depth lets the optimizations recurse over it
    // twice over.
    assert!(opt::stack_for_depth(100) / opt::STACK_PER_LEVEL >= 2 * 100);
    let mut deep = Expr::int(0);
    for _ in 0..1_000_000 {
        deep = Expr::Cast(Box::new(deep), Type::int());
    }
    assert!(opt::nests_deeper(&deep, 999_999));
    assert_eq!(opt::depth(&deep), 1_000_000);
    // Taken apart without recursion too (dropping it recursively could
    // overflow the test's stack).
    let mut e = deep;
    while let Expr::Cast(x, _) = std::mem::replace(&mut e, Expr::int(0)) {
        e = *x;
    }
}

// ---- BUG-0255: the CPR shape iteration always ends ----

/// `f` builds only `Nothing` and calls `g`, `g` calls `h`, `h` calls `f`;
/// `g` and `h` build `Just (I# _)`. In the first iteration `f` is a leaf
/// until `g` is known (one leaf is not worth a worker), and that leaf
/// circles the cycle forever: `f` and `h` are sums in even rounds and
/// leaves in odd ones, `g` the other way round.
const CPR_CYCLE: &str = "(data Maybe (a) (Nothing) (Just a))
 (def f (-> Int# (Maybe Int))
   (lam ((i Int#))
     (case (prim ge i 10) (c1 Int#) (Maybe Int)
       (0 (g (prim add i 1)))
       (_ (con Nothing (Int))))))
 (def g (-> Int# (Maybe Int))
   (lam ((j Int#))
     (case (prim ge j 20) (c2 Int#) (Maybe Int)
       (0 (h (prim add j 1)))
       (_ (con Just (Int) (con I# () j))))))
 (def h (-> Int# (Maybe Int))
   (lam ((n Int#))
     (case (prim ge n 30) (c3 Int#) (Maybe Int)
       (0 (f (prim add n 1)))
       (_ (con Just (Int) (con I# () n))))))
 EXTRA
 (def main Int# 0)";

#[test]
fn cpr_shape_cycle_settles_in_the_monotone_iteration() {
    let src = format!("{PRELUDE}{}", CPR_CYCLE.replace("EXTRA", ""));
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    let (n, rounds) = cpr::product_results_limited(&mut p, &mut next, None);
    let all = print_program(&p);
    // The first iteration does not settle (it never did: the pass did not
    // end); the monotone one does, at the greatest fixed point: all three
    // return `Nothing` or `Just` as the index and the `Int#`.
    // Each function calls one candidate: 8 + 4 walks.
    let lim = cpr::Limits::default();
    assert_eq!(rounds.free, lim.free + lim.per_callee, "{rounds:?}");
    assert!(rounds.monotone == 3 && !rounds.capped, "{rounds:?}");
    assert_eq!(rounds.fell_back, 0, "{rounds:?}");
    assert_eq!(n, 3, "{all}");
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    for f in ["f$c", "g$c", "h$c"] {
        let w = p.bind(f).unwrap_or_else(|| panic!("{f}\n{all}"));
        assert!(w.ty.to_string().contains("UTup2 Int# Int#"), "{all}");
    }
    let fw = print::print_expr(&p.bind("f$c").unwrap().expr);
    assert!(fw.contains("(g$c (prim add i 1))"), "{fw}");
}

#[test]
fn cpr_shape_cap_gives_no_worker_to_the_changing_functions() {
    // `k` (a pair from a loop) settles in the first round. At the cap,
    // `g` has changed after the last walk of `f`, so the shape of `f` may
    // not be final; `h` returns a call of `f` and `g` one of `h`.
    let k = "(def k (-> Int# (Pair Int Int))
       (lam ((m Int#))
         (case (prim ge m 5) (c4 Int#) (Pair Int Int)
           (0 (k (prim add m 1)))
           (_ (con P (Int Int) (con I# () m) (con I# () m))))))";
    let src = format!("{PRELUDE}{}", CPR_CYCLE.replace("EXTRA", k));
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    let lim = cpr::Limits {
        free: 2,
        cap: 2,
        per_callee: 0,
    };
    let (n, rounds) = cpr::product_results_limited(&mut p, &mut next, Some(lim));
    let all = print_program(&p);
    assert_eq!(
        (
            rounds.free,
            rounds.monotone,
            rounds.capped,
            rounds.fell_back
        ),
        (2, 2, true, 1),
        "{rounds:?}\n{all}"
    );
    assert_eq!(n, 1, "{all}");
    assert!(p.bind("k$c").is_some(), "{all}");
    for f in ["f$c", "g$c", "h$c"] {
        assert!(p.bind(f).is_none(), "{f}\n{all}");
    }
    assert!(lint::lint_program(&p).is_empty(), "{all}");
}

#[test]
fn cpr_shape_may_rise_in_the_first_iteration() {
    // `f` builds only `Nothing` and returns a call of `g`, defined after
    // it: `f` is a leaf until `g` is known, then a sum. The first
    // iteration settles with both workers, as it always did; a step met
    // with the old shape from the start would leave `f` a leaf.
    let src = format!(
        "{PRELUDE}(data Maybe (a) (Nothing) (Just a))
         (def f (-> Int# (Maybe Int))
           (lam ((i Int#))
             (case (prim ge i 10) (c1 Int#) (Maybe Int)
               (0 (g (prim add i 1)))
               (_ (con Nothing (Int))))))
         (def g (-> Int# (Maybe Int))
           (lam ((j Int#))
             (case (prim ge j 20) (c2 Int#) (Maybe Int)
               (0 (g (prim add j 2)))
               (_ (con Just (Int) (con I# () j))))))
         (def main Int# 0)"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let mut next = p.max_id() + 1;
    let (n, rounds) = cpr::product_results_limited(&mut p, &mut next, None);
    let all = print_program(&p);
    // Two rounds: `f` is walked again only after `g` changed.
    assert_eq!(
        (rounds.free, rounds.monotone, rounds.capped, rounds.walked),
        (2, 0, false, 12),
        "{rounds:?}\n{all}"
    );
    assert_eq!(n, 2, "{all}");
    assert!(p.bind("f$c").is_some() && p.bind("g$c").is_some(), "{all}");
    assert!(lint::lint_program(&p).is_empty(), "{all}");
}

#[test]
fn opt_cpr_shape_cycle_of_large_functions() {
    // The cycle of `CPR_CYCLE` through the whole optimizer: each function
    // is larger than `INLINE_SIZE` and called from `main` too, so none is
    // inlined and the cycle reaches the CPR stage in the order `f`, `g`,
    // `h`, where the first iteration does not settle.
    let src = format!(
        "{PRELUDE}(data Maybe (a) (Nothing) (Just a))
         (extern arg () Int#)
         (def f (-> Int# (Maybe Int))
           (lam ((i Int#))
             (case (prim ge i 1000) (ci Int#) (Maybe Int)
               (0 (case (prim rem i 8) (di Int#) (Maybe Int)
              (0 (g (prim add (prim add i 1) (prim rem i 2))))
              (1 (g (prim add (prim add i 2) (prim rem i 3))))
              (2 (g (prim add (prim add i 3) (prim rem i 4))))
              (3 (g (prim add (prim add i 4) (prim rem i 5))))
              (4 (g (prim add (prim add i 5) (prim rem i 6))))
              (5 (g (prim add (prim add i 6) (prim rem i 7))))
              (6 (g (prim add (prim add i 7) (prim rem i 8))))
              (_ (g (prim add (prim add i 8) (prim rem i 9))))))
               (_ (con Nothing (Int))))))
         (def g (-> Int# (Maybe Int))
           (lam ((j Int#))
             (case (prim ge j 2000) (cj Int#) (Maybe Int)
               (0 (case (prim rem j 8) (dj Int#) (Maybe Int)
              (0 (h (prim add (prim add j 1) (prim rem j 2))))
              (1 (h (prim add (prim add j 2) (prim rem j 3))))
              (2 (h (prim add (prim add j 3) (prim rem j 4))))
              (3 (h (prim add (prim add j 4) (prim rem j 5))))
              (4 (h (prim add (prim add j 5) (prim rem j 6))))
              (5 (h (prim add (prim add j 6) (prim rem j 7))))
              (6 (h (prim add (prim add j 7) (prim rem j 8))))
              (_ (h (prim add (prim add j 8) (prim rem j 9))))))
               (_ (con Just (Int) (con I# () (prim add j 1)))))))
         (def h (-> Int# (Maybe Int))
           (lam ((n Int#))
             (case (prim ge n 3000) (cn Int#) (Maybe Int)
               (0 (case (prim rem n 8) (dn Int#) (Maybe Int)
              (0 (f (prim add (prim add n 1) (prim rem n 2))))
              (1 (f (prim add (prim add n 2) (prim rem n 3))))
              (2 (f (prim add (prim add n 3) (prim rem n 4))))
              (3 (f (prim add (prim add n 4) (prim rem n 5))))
              (4 (f (prim add (prim add n 5) (prim rem n 6))))
              (5 (f (prim add (prim add n 6) (prim rem n 7))))
              (6 (f (prim add (prim add n 7) (prim rem n 8))))
              (_ (f (prim add (prim add n 8) (prim rem n 9))))))
               (_ (con Just (Int) (con I# () (prim add n 2)))))))
         (def main Int#
           (case (f (extern arg)) (r1 (Maybe Int)) Int#
             ((Nothing) (case (g (extern arg)) (r2 (Maybe Int)) Int#
               ((Nothing) (case (h (extern arg)) (r3 (Maybe Int)) Int#
                 ((Nothing) 0)
                 ((Just z) 3)))
               ((Just y) 2)))
             ((Just x) 1)))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    for f in ["f", "g", "h"] {
        let s = opt::size(&p.bind(f).unwrap().expr);
        assert!(s > opt::INLINE_SIZE + 20, "{f}: {s}");
    }
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    let r = st.cpr_rounds;
    assert!(r.free > 0 && r.monotone > 0 && !r.capped, "{st:?}\n{all}");
    assert_eq!(st.product_results, 3, "{st:?}\n{all}");
}

#[test]
fn cpr_shape_iteration_is_bounded_on_a_large_program() {
    // 66 copies of the cycle of `CPR_CYCLE` (198 candidates, about the
    // selfhost's count). The rounds do not grow with the number of
    // functions, and a round walks only the functions whose callees
    // changed: at most 24 walks of each function's 3 return positions.
    let mut src = format!("{PRELUDE}(data Maybe (a) (Nothing) (Just a))\n");
    for c in 0..66 {
        src.push_str(&format!(
            "(def f{c} (-> Int# (Maybe Int))
               (lam ((i Int#))
                 (case (prim ge i 10) (c1 Int#) (Maybe Int)
                   (0 (g{c} (prim add i 1)))
                   (_ (con Nothing (Int))))))
             (def g{c} (-> Int# (Maybe Int))
               (lam ((j Int#))
                 (case (prim ge j 20) (c2 Int#) (Maybe Int)
                   (0 (h{c} (prim add j 1)))
                   (_ (con Just (Int) (con I# () j))))))
             (def h{c} (-> Int# (Maybe Int))
               (lam ((n Int#))
                 (case (prim ge n 30) (c3 Int#) (Maybe Int)
                   (0 (f{c} (prim add n 1)))
                   (_ (con Just (Int) (con I# () n))))))\n"
        ));
    }
    src.push_str("(def main Int# 0)");
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let mut next = p.max_id() + 1;
    let (n, rounds) = cpr::product_results_counted(&mut p, &mut next);
    let lim = cpr::Limits::default();
    assert_eq!(rounds.free, lim.free + lim.per_callee, "{rounds:?}");
    assert!(rounds.monotone == 3 && !rounds.capped, "{rounds:?}");
    assert!(
        rounds.walked > 0 && rounds.walked <= (lim.free + lim.cap + 2 * lim.per_callee) * 3 * 198,
        "{rounds:?}"
    );
    assert_eq!(n, 198);
    assert!(lint::lint_program(&p).is_empty());
}

#[test]
fn cpr_linear_search_is_polynomial() {
    // `T` has 16 fields of type `T`: a search along every path of 8 fields
    // took about 17^8 steps (BUG-0255). Each type is now searched at most
    // once per depth.
    let ts = "T ".repeat(8);
    let src = format!(
        "{PRELUDE}(data Lin () :linear (MkLin Int#))
         (data T () (A {ts}) (B {ts}) (L Int))
         (data U () (C T T U) (D U U Lin))
         (data List (a) (Nil) (Cons a (List a)))
         (def main Int# 0)"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let mut steps = 0;
    let t = Type::con("T");
    assert_eq!(cpr::linear_counted(&p, &t, &[], 0, &mut steps), Some(false));
    assert!(steps <= 400, "{steps}");
    let mut steps = 0;
    let u = Type::con("U");
    assert_eq!(cpr::linear_counted(&p, &u, &[], 0, &mut steps), Some(true));
    assert!(steps <= 400, "{steps}");
    // Through a type argument, and not deeper than 8 fields.
    let list = |t: Type| Type::Con("List".into(), vec![t]);
    let lin = list(Type::con("Lin"));
    assert_eq!(cpr::linear_counted(&p, &lin, &[], 0, &mut 0), Some(true));
    assert_eq!(
        cpr::linear_counted(&p, &list(t), &[], 0, &mut 0),
        Some(false)
    );
    assert_eq!(cpr::linear_counted(&p, &u, &[], 8, &mut 0), Some(false));
    assert_eq!(cpr::linear_counted(&p, &u, &[], 7, &mut 0), Some(true));
}

#[test]
fn cpr_linear_search_of_a_nested_type_is_bounded() {
    // `N a` has fields `N (Box a)`, `N (Pair a a)`, ...: every path of
    // fields meets a new type, so remembering types does not help. The
    // search stops after `LINEAR_STEPS` steps and answers that it does not
    // know (the sound side: such a leaf gets no worker).
    let src = format!(
        "{PRELUDE}(data Box (a) (MkBox a))
         (data N (a)
           (N1 (N (Box a))) (N2 (N (Pair a a))) (N3 (N (Pair a Int)))
           (N4 (N (Pair Int a))) (N5 (N (Box (Pair a a))))
           (N6 (N (Pair a (Box a)))) (N7 (N (Pair (Box a) a))) (N8 a))
         (def main Int# 0)"
    );
    let p = parse_program(FileId(0), &src).unwrap();
    let mut steps = 0;
    let n = Type::Con("N".into(), vec![Type::con("Int")]);
    assert_eq!(cpr::linear_counted(&p, &n, &[], 0, &mut steps), None);
    assert!(steps <= cpr::LINEAR_STEPS + 1, "{steps}");
}

#[test]
fn cpr_long_chain_keeps_every_worker() {
    // `f1` ... `f40` in this order: each returns `Just` or a tail call of
    // the next, and `f40` returns `Nothing` or `Just`. The shape of `f40`
    // moves back one function per round (40 rounds), but each function is
    // walked only when its callee changed: at most 4 times.
    let mut src = format!("{PRELUDE}(data Maybe (a) (Nothing) (Just a))\n");
    for i in 1..40 {
        let next = i + 1;
        src.push_str(&format!(
            "(def f{i} (-> Int# (Maybe Int))
               (lam ((x Int#))
                 (case (prim ge x 10) (c Int#) (Maybe Int)
                   (0 (f{next} (prim add x 1)))
                   (_ (con Just (Int) (con I# () x))))))\n"
        ));
    }
    src.push_str(
        "(def f40 (-> Int# (Maybe Int))
           (lam ((x Int#))
             (case (prim ge x 10) (c Int#) (Maybe Int)
               (0 (con Nothing (Int)))
               (_ (con Just (Int) (con I# () x))))))
         (def main Int# 0)",
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let mut next = p.max_id() + 1;
    let (n, rounds) = cpr::product_results_counted(&mut p, &mut next);
    assert_eq!(
        (rounds.free, rounds.monotone, rounds.capped),
        (40, 0, false),
        "{rounds:?}"
    );
    assert!(rounds.walked <= 4 * 3 * 40, "{rounds:?}");
    assert_eq!(n, 40);
    for i in 1..=40 {
        assert!(p.bind(&format!("f{i}$c")).is_some(), "f{i}");
    }
    assert!(lint::lint_program(&p).is_empty());
}

// ---- BUG-0281: the copies of case-of-case are bounded on every path ----

/// The string comparison of `crates/cirkalang-lower/src/support.core`
/// that a match on string literals calls for each literal.
const BYTES_EQ: &str = "(extern cirka_bytes_eq (Bytes Int# Bytes Int# Int#) Int#)
(def cirka$bytes_eq_loop (-> Bytes Bytes Int# Int# Int#)
  (lam ((a Bytes) (b Bytes) (i Int#) (n Int#))
    (extern cirka_bytes_eq a i b i (prim sub n i))))
(def cirka$bytes_eq (-> Bytes Bytes Int#)
  (lam ((a Bytes) (b Bytes))
    (let! (n Int# (prim bytes_len a))
      (case (prim eq n (prim bytes_len b)) (c Int#) Int#
        (0 0)
        (_ (cirka$bytes_eq_loop a b 0 n))))))
";

fn total_size(p: &Program) -> usize {
    p.binds.iter().map(|b| opt::size(&b.expr)).sum()
}

#[test]
fn case_of_case_copies_of_string_tests_are_bounded() {
    // `ToMir.aliasOf` of the selfhost (BUG-0281): a match on ten string
    // literals, lowered to a chain of `cirka$bytes_eq` tests, whose default
    // calls a function called once that matches six more. Inlined, each
    // test is `0` when the lengths differ and the extern comparison
    // otherwise, and both select the rest of the chain: copying the rest
    // into both doubles it at every level (2^16 copies, each small when it
    // is made). Every path of case-of-case charges its copies to the
    // binding, which may copy about its own size (06-ir.md §1.3).
    let chain = |name: &str, first: usize, n: usize, default: &str| {
        let mut e = default.to_string();
        for k in (first..first + n).rev() {
            e = format!(
                "(case (cirka$bytes_eq s \"key{k}\") (k{k} Int#) Int# (0 {e}) (_ {}))",
                k + 1
            );
        }
        format!("(def {name} (-> Bytes Int#) (lam ((s Bytes)) {e}))\n")
    };
    let src = format!(
        "{BYTES_EQ}(extern key () Bytes)\n{}{}\
         (def main Int# (prim add (pick (extern key)) (pick (extern key))))",
        chain("more", 10, 6, "0"),
        chain("pick", 0, 10, "(more s)"),
    );
    let before = parse_program(FileId(0), &src).unwrap();
    let start = total_size(&before);
    let p = optimized(&src);
    let total = total_size(&p);
    // Inlining the comparison makes each test about three times as large;
    // the copies add at most that much again, and a constant. Unbounded,
    // the copies come to about 2^16 times the input.
    assert!(
        total <= 6 * start + 2 * opt::CASE_COPY_BUDGET,
        "{total} nodes from {start}"
    );
    let text = print_program(&p);
    for k in 0..16 {
        assert!(text.contains(&format!("\"key{k}\"")), "key{k}: {text}");
    }
}

#[test]
fn case_of_case_copies_of_conjunctions_are_bounded() {
    // The same chain of tests `if lo < n && n < hi` (`&&` inlined: the
    // `False` of either comparison selects the rest of the chain), eight
    // in `g0` and eight in `g1`, called once from the default of `g0`.
    let chain = |name: &str, first: usize, default: &str| {
        let mut e = default.to_string();
        for k in (first..first + 8).rev() {
            let lo = 10 * k;
            e = format!(
                "(case (within n {lo} {}) (t{k} Bool) Int# ((False) {e}) ((True) {}))",
                lo + 5,
                k + 1
            );
        }
        format!("(def {name} (-> Int# Int#) (lam ((n Int#)) {e}))\n")
    };
    let src = format!(
        "(data Bool () (False) (True))
         (extern arg () Int#)
         (def within (-> Int# Int# Int# Bool)
           (lam ((n Int#) (lo Int#) (hi Int#))
             (case (prim gt n lo) (c Int#) Bool
               (0 (con False ()))
               (_ (case (prim lt n hi) (d Int#) Bool
                    (0 (con False ()))
                    (_ (con True ())))))))
         {}{}\
         (def main Int# (prim add (g0 (extern arg)) (g0 (extern arg))))",
        chain("g1", 8, "0"),
        chain("g0", 0, "(g1 n)"),
    );
    let before = parse_program(FileId(0), &src).unwrap();
    let start = total_size(&before);
    let p = optimized(&src);
    let total = total_size(&p);
    assert!(
        total <= 6 * start + 2 * opt::CASE_COPY_BUDGET,
        "{total} nodes from {start}"
    );
    let text = print_program(&p);
    assert!(text.matches("(prim gt").count() >= 16, "{text}");
}

#[test]
fn case_of_case_copies_follow_the_body_to_workers() {
    // The chain of string tests in a function that worker/wrapper splits
    // (strict in a boxed `Int`) and CPR may split again (it returns a
    // product): the worker and its own worker take the copies of the body
    // with it, so the steps the first binding refused stay refused, and
    // the wrapper holds none (BUG-0281). The bound holds for the sum over
    // every binding made from `pick`. `pick` calls itself from its default,
    // so it is a loop breaker: neither it nor its worker is inlined into
    // `main` (a worker called once, by its inlined wrapper, would be).
    let chain = |first: usize, n: usize, default: &str| {
        let mut e = default.to_string();
        for k in (first..first + n).rev() {
            e = format!(
                "(case (cirka$bytes_eq s \"key{k}\") (k{k} Int#) Two (0 {e}) (_ (con Two () {} m)))",
                k + 1
            );
        }
        e
    };
    let src = format!(
        "{STRICT_INT}{BYTES_EQ}(data Two () (Two Int# Int#))
         (extern key () Bytes)
         (extern arg () Int#)
         (def more (-> Bytes Int# Two) (lam ((s Bytes) (m Int#)) {}))
         (def pick (-> Bytes Int Two)
           (lam ((s Bytes) (x Int)) (case x (xb Int) Two ((I# m) {}))))
         (def main Int#
           (prim add
             (case (pick (extern key) (con I# () (extern arg))) (r Two) Int#
               ((Two a b) (prim add a b)))
             (case (pick (extern key) (con I# () (extern arg))) (q Two) Int#
               ((Two c d) (prim sub c d)))))",
        chain(10, 6, "(con Two () 0 m)"),
        chain(
            0,
            10,
            "(case m (z Int#) Two (0 (more s m)) (_ (pick s (con I# () (prim sub m 1)))))"
        ),
    );
    let before = parse_program(FileId(0), &src).unwrap();
    let start = total_size(&before);
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    let total = total_size(&p);
    assert!(st.worker_wrapper >= 1, "{st:?}");
    assert!(
        p.binds.iter().any(|b| b.name.starts_with("pick$")),
        "{}",
        print_program(&p)
    );
    assert!(
        total <= 6 * start + 2 * opt::CASE_COPY_BUDGET,
        "{total} nodes from {start}"
    );
    let text = print_program(&p);
    for k in 0..16 {
        assert!(text.contains(&format!("\"key{k}\"")), "key{k}: {text}");
    }
}

#[test]
fn case_copies_follow_renamed_bodies() {
    // A worker split (told by the pass that makes it, not by the name)
    // moves the copies of its origin's body to the worker, and the small
    // wrapper left behind holds none, so the callers that inline it are
    // charged nothing. A specialized copy and a lifted function inherit
    // them, also a lifted local called `w`, and the origin keeps its own
    // (BUG-0281).
    let big = format!("{}n{}", "(prim add n ".repeat(40), ")".repeat(40));
    let program =
        |defs: &str| parse_program(FileId(0), &format!("{defs}(def main Int# 0)")).unwrap();
    let def =
        |name: &str, body: &str| format!("(def {name} (-> Int# Int#) (lam ((n Int#)) {body}))\n");
    let mut cc = opt::CaseCopies::default();
    cc.adopt(&program(&(def("f", &big) + &def("g", &big))));
    cc.spent.insert("f".into(), 50);
    cc.own.insert("f".into(), 20);
    cc.spent.insert("g".into(), 70);
    cc.own.insert("g".into(), 30);
    // Worker/wrapper splits `f`.
    let split = def("f", "(f$w n)") + &def("f$w", &big) + &def("g", &big);
    cc.adopt(&program(&(def("f", &big) + &def("g", &big))));
    cc.adopt_workers(&program(&split));
    assert_eq!(cc.spent.get("f"), None);
    assert_eq!(cc.own.get("f"), None);
    assert_eq!(cc.spent.get("f$w"), Some(&50));
    assert_eq!(cc.own.get("f$w"), Some(&20));
    // Specialization and lambda lifting copy from `g`.
    let copies =
        split.clone() + &def("g$s1", &big) + &def("g$l1", "n") + &def("g$w", "(prim add n 1)");
    cc.adopt(&program(&copies));
    assert_eq!(cc.spent.get("g"), Some(&70));
    assert_eq!(cc.own.get("g"), Some(&30));
    for name in ["g$s1", "g$l1", "g$w"] {
        assert_eq!(cc.spent.get(name), Some(&70), "{name}");
        assert_eq!(cc.own.get(name), None, "{name}");
    }
    assert_eq!(cc.spent.get("main"), None);
}

#[test]
fn case_of_case_copies_count_functions_inlined_deep_in_copies() {
    // The default of the chain calls `d1`, which calls `d2`, which calls
    // `more` (each called once): a copy of the rest of the chain inlines
    // all three, so its size counts their bodies at every depth, not only
    // the first two (BUG-0281).
    let chain = |name: &str, first: usize, n: usize, default: &str| {
        let mut e = default.to_string();
        for k in (first..first + n).rev() {
            e = format!(
                "(case (cirka$bytes_eq s \"key{k}\") (k{k} Int#) Int# (0 {e}) (_ {}))",
                k + 1
            );
        }
        format!("(def {name} (-> Bytes Int#) (lam ((s Bytes)) {e}))\n")
    };
    let src = format!(
        "{BYTES_EQ}(extern key () Bytes)\n{}\
         (def d2 (-> Bytes Int#) (lam ((s Bytes)) (prim add (more s) 1)))
         (def d1 (-> Bytes Int#) (lam ((s Bytes)) (prim add (d2 s) 2)))
         {}(def main Int# (prim add (pick (extern key)) (pick (extern key))))",
        chain("more", 10, 6, "0"),
        chain("pick", 0, 10, "(d1 s)"),
    );
    let before = parse_program(FileId(0), &src).unwrap();
    let start = total_size(&before);
    let p = optimized(&src);
    let total = total_size(&p);
    assert!(
        total <= 6 * start + 2 * opt::CASE_COPY_BUDGET,
        "{total} nodes from {start}"
    );
}

#[test]
fn lifted_loops_keep_room_for_small_copies() {
    // `main` spends its allowance on a chain of string tests, and its
    // local loop `go` (about 280 nodes) is lambda-lifted: `main$go`
    // inherits all of `main`'s copies, as many as its size, which leaves
    // no allowance. The copies a binding made itself never use up
    // CASE_COPY_BUDGET, so the `&&` in the loop still becomes branches
    // (FEAT-1029): no `Bool` is built or examined (BUG-0281). Whether
    // `main` really spent as much as the loop's size depends on the order
    // it is simplified in; `opt::room_tests` checks the room directly.
    let mut chain = "0".to_string();
    for k in (0..16).rev() {
        chain = format!(
            "(case (cirka$bytes_eq s \"key{k}\") (k{k} Int#) Int# (0 {chain}) (_ {}))",
            k + 1
        );
    }
    let big = format!("{}k{}", "(prim add k ".repeat(120), ")".repeat(120));
    let src = format!(
        "(data Bool () (False) (True))
         {BYTES_EQ}(extern key () Bytes)
         (extern arg () Int#)
         (def main Int#
           (let! (n Int# (extern arg))
             (let! (m Int# (extern arg))
               (let! (s Bytes (extern key))
                 (let! (r Int# {chain})
                   (letrec ((go (-> Int# Int#)
                              (lam ((k Int#))
                                (case (prim ge k n) (e Int#) Int#
                                  (0 (let! (t Bool (case (prim lt k 3) (c Int#) Bool
                                                     (0 (con False ()))
                                                     (_ (case (prim gt k m) (d Int#) Bool
                                                          (0 (con False ()))
                                                          (_ (con True ()))))))
                                       (case t (u Bool) Int#
                                         ((False) (go (prim add k 1)))
                                         ((True) (prim add {big} (go (prim add k 2)))))))
                                  (_ k)))))
                     (go r)))))))"
    );
    let p = optimized(&src);
    assert!(
        p.binds.iter().any(|b| b.name.starts_with("main$")),
        "{}",
        print_program(&p)
    );
    for b in &p.binds {
        let e = print::print_expr(&b.expr);
        assert!(!e.contains("Bool"), "{}: {e}", b.name);
    }
}

// ---- BUG-0284: a lifted local named like a worker ----

/// The ticket's program: `g` is strict in its boxed argument and has a
/// local loop named `LOCAL`, which captures nothing and is lifted. `g`
/// calls itself, so it is a loop breaker: it is not inlined into `main`
/// before lambda lifting, and is lifted from and split as itself.
fn lifted_like_worker(local: &str) -> String {
    format!(
        "{STRICT_INT}(extern arg () Int#)
         (def g (-> Int Int#)
           (lam ((x Int))
             (case x (xb Int) Int#
               ((I# v)
                (case v (vv Int#) Int#
                  (0 (letrec (({local} (-> Int# Int#)
                                (lam ((k Int#))
                                  (case k (kk Int#) Int# (0 0) (_ ({local} (prim sub k 1)))))))
                       (prim add ({local} 7) ({local} 1))))
                  (_ (g (con I# () (prim sub v 1)))))))))
         (def main Int# (prim add (g (con I# () (extern arg))) (g (con I# () 2))))"
    )
}

#[test]
fn opt_splits_a_function_whose_lifted_local_is_named_like_a_worker() {
    // Lifted as `g$w`, the loop made `g` pass for a wrapper already split,
    // and `g` kept its box (BUG-0284). Only `w` fails without the fix
    // here: with `c`, `g` is split all the same (the loop has no product
    // result for CPR), and `io` is a guard only, as `io_arity` runs before
    // lambda lifting and `io::is_wrapper` also checks the body. The `c`
    // case of CPR is `opt_splits_the_product_result_of_a_lifted_local_named_c`.
    for local in ["w", "c", "io"] {
        let mut p = parse_program(FileId(0), &lifted_like_worker(local)).unwrap();
        assert!(lint::lint_program(&p).is_empty());
        let st = opt::optimize_with_stats(&mut p).unwrap();
        let all = print_program(&p);
        assert!(lint::lint_program(&p).is_empty(), "{all}");
        assert!(st.lifted >= 1, "{local}: {st:?}\n{all}");
        assert!(st.worker_wrapper >= 1, "{local}: {st:?}\n{all}");
        let m = print::print_expr(&p.bind("main").unwrap().expr);
        assert!(!m.contains("con I#"), "{local}: {m}");
    }
}

#[test]
fn opt_splits_the_product_result_of_a_lifted_local_named_c() {
    // Lifted as `g$c`, the loop passed for a CPR worker already split and
    // kept returning a boxed pair (BUG-0284). Lifted as `g$c_`, CPR splits
    // it: nothing else here has a product result.
    let src = format!(
        "{STRICT_INT}(data Pair (a b) (P a b))
         (extern arg () Int#)
         (def g (-> Int Int#)
           (lam ((x Int))
             (case x (xb Int) Int#
               ((I# v)
                (letrec ((c (-> Int# Int# (Pair Int Int))
                           (lam ((i Int#) (a Int#))
                             (case (prim ge i 10) (e Int#) (Pair Int Int)
                               (0 (c (prim add i 1) (prim add a i)))
                               (_ (con P (Int Int) (con I# () a) (con I# () i)))))))
                  (case (c v 0) (r (Pair Int Int)) Int#
                    ((P y z) (case y (s Int) Int#
                      ((I# u) (case z (t Int) Int# ((I# q) (prim add u q))))))))))))
         (def main Int# (prim add (g (con I# () (extern arg))) (g (con I# () 2))))"
    );
    let mut p = parse_program(FileId(0), &src).unwrap();
    assert!(lint::lint_program(&p).is_empty());
    let st = opt::optimize_with_stats(&mut p).unwrap();
    let all = print_program(&p);
    assert!(lint::lint_program(&p).is_empty(), "{all}");
    assert!(st.lifted >= 1, "{st:?}\n{all}");
    assert!(st.product_results >= 1, "{st:?}\n{all}");
    assert!(p.bind("g$c").is_none(), "{all}");
}

#[test]
fn lambda_lift_avoids_the_names_of_workers() {
    // The lifted loop gets a name no split check takes for a worker, and
    // `g` is then split with the worker `g$w` (BUG-0284, ADR-362).
    for (local, lifted) in [("w", "g$w_"), ("c", "g$c_"), ("io", "g$io_"), ("u", "g$u")] {
        let mut p = parse_program(FileId(0), &lifted_like_worker(local)).unwrap();
        let mut next = p.max_id() + 1;
        assert_eq!(strict::lambda_lift(&mut p, &mut next), 1);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        assert!(p.bind(lifted).is_some(), "{local}: {}", print_program(&p));
        assert!(!p.binds.iter().any(|b| ww::is_split_form(&b.name)));
        assert!(ww::worker_wrapper(&mut p, &mut next) >= 1);
        assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
        let w = p
            .bind("g$w")
            .unwrap_or_else(|| panic!("{}", print_program(&p)));
        assert_eq!(w.ty.to_string(), "(-> Int# Int#)");
    }
}

#[test]
fn lifted_names_are_never_in_the_form_of_a_worker() {
    for (owner, local, k, name) in [
        ("g", "w", 1, "g$w_"),
        ("g", "c", 1, "g$c_"),
        ("g", "c", 2, "g$c2_"),
        ("g", "c3", 1, "g$c3_"),
        ("g", "io", 1, "g$io_"),
        ("g", "x$w", 1, "g$x$w_"),
        ("g", "go", 1, "g$go"),
        ("g", "go", 2, "g$go2"),
        ("g", "w", 2, "g$w2"),
        ("g", "cw", 1, "g$cw"),
        ("g$w", "x", 1, "g$w$x"),
    ] {
        let n = strict::lifted_name(owner, local, k);
        assert_eq!(n, name);
        assert!(!ww::is_split_form(&n), "{n}");
    }
    for n in ["g$w", "g$c", "g$c2", "g$io", "g$w$c", "a$b$w"] {
        assert!(ww::is_split_form(n), "{n}");
    }
    for n in [
        "w", "c", "io", "g$go", "g$cw", "g$c_", "g$w2", "g$s1", "g$f1", "g$x",
    ] {
        assert!(!ww::is_split_form(n), "{n}");
    }
}

// ---- BUG-0344, FEAT-1055: the rules of the joint analysis ----

/// Parses and lints `src`.
fn linted(src: &str) -> Program {
    let p = parse_program(FileId(0), src).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    p
}

/// R2 (BUG-0344): `g` passes `f` the variable its `case` scrutinizes,
/// evaluated in the alternatives (Core → MIR forces it before them), and
/// `main` passes `g` a call. The joint analysis keeps `f`'s fact; the
/// facts of worker/wrapper and of speculation and CPR stay without it.
#[test]
fn scrutinee_variable_passed_keeps_the_fact() {
    let p = linted(
        "(data Box () (B Int#))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def f (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def g (-> Box Int#) (lam ((x Box)) (case x (b Box) Int# ((B a) (f x)))))
         (def main Int# (g (mk 4)))",
    );
    let (params, _) = crate::ww::whnf_params_and_results(&p);
    assert_eq!(params["f"], vec![true], "{params:?}");
    assert_eq!(params["g"], vec![false], "{params:?}");
    assert_eq!(crate::ww::whnf_params(&p)["f"], vec![false]);
    assert_eq!(crate::ww::evaluated_params(&p)["f"], vec![false]);
}

/// R1 (BUG-0344, FEAT-1055): `f` gets the fields of `g`'s product join,
/// whose tails pass a `let!` variable, a constructor that is a value and
/// a lazily bound value; `f2` those of `g2`'s, where one tail passes a
/// lazily bound call (a thunk) and the other is a call returning the
/// tuple, whose boxed results the join does not count (as Core → MIR's
/// `join_into`), though `h`'s facts give them evaluated.
#[test]
fn product_join_fields_are_evaluated() {
    let p = linted(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (data Box () (B Int#))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def h (-> Int# (UTup2 Box Box))
           (lam ((i Int#)) (con UTup2 (Box Box) (con B () i) (con B () i))))
         (def f (-> Box Box Int#)
           (lam ((a Box) (c Box))
             (case a (s Box) Int# ((B v) (case c (t Box) Int# ((B w) (prim add v w)))))))
         (def f2 (-> Box Box Int#)
           (lam ((a Box) (c Box))
             (case a (s Box) Int# ((B v) (case c (t Box) Int# ((B w) (prim add v w)))))))
         (def g (-> Int# Int#)
           (lam ((n Int#))
             (case (case n (k Int#) (UTup2 Box Box)
                     (0 (let! (y Box (mk 1)) (con UTup2 (Box Box) y (con B () 2))))
                     (_ (let! (z Box (mk n))
                          (let ((w Box (con B () n))) (con UTup2 (Box Box) w z)))))
                   (r (UTup2 Box Box)) Int#
               ((UTup2 p q) (f p q)))))
         (def g2 (-> Int# Int#)
           (lam ((n Int#))
             (case (case n (k Int#) (UTup2 Box Box)
                     (0 (let ((t Box (mk 1))) (con UTup2 (Box Box) t (con B () 2))))
                     (_ (h n)))
                   (r (UTup2 Box Box)) Int#
               ((UTup2 p q) (f2 p q)))))
         (def main Int# (let! (x Int# (g 3)) (let! (y Int# (g2 3)) (prim add x y))))",
    );
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert_eq!(params["f"], vec![true, true], "{params:?}");
    assert_eq!(params["f2"], vec![false, false], "{params:?}");
    assert_eq!(results["h"], vec![true, true], "{results:?}");
    assert_eq!(crate::ww::whnf_params(&p)["f"], vec![false, false]);
}

/// R2's limits (BUG-0344): `ga` scrutinizes its parameter under a cast,
/// which R2 does not count (weaker than Core → MIR: safe); `gd` with a
/// default alternative alone, which it does.
#[test]
fn scrutinee_rule_skips_casts_and_handles_default_only() {
    let p = linted(
        "(data Box () (B Int#))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def fa (-> Any Int#) (lam ((a Any)) (case (cast a Box) (s Box) Int# ((B v) v))))
         (def ga (-> Any Int#)
           (lam ((x Any)) (case (cast x Box) (b Box) Int# ((B w) (fa x)))))
         (def fd (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def gd (-> Box Int#) (lam ((x Box)) (case x (b Box) Int# (_ (fd x)))))
         (def main Int#
           (let! (y Int# (ga (cast (mk 4) Any)))
             (let! (z Int# (gd (mk 5)))
               (prim add y z))))",
    );
    let (params, _) = crate::ww::whnf_params_and_results(&p);
    assert_eq!(params["fa"], vec![false], "{params:?}");
    assert_eq!(params["fd"], vec![true], "{params:?}");
}

/// The rules R1-R4 are the joint analysis's only (BUG-0344's flag): in
/// `g`, `x` is evaluated only by R2 (`case x`) and `p` only by R3 (`let! w
/// = W p`, a strict field); in `ret`, `y` only by R2. Worker/wrapper's
/// `evaluated_params`, speculation's and CPR's `whnf_params` and
/// `whnf_results` keep their facts as before (FEAT-1056 extends them);
/// the joint analysis, which float-in and Core → MIR take, counts them.
#[test]
fn other_consumers_unchanged_under_the_flag() {
    let p = linted(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (data Box () (B Int#))
         (data W () (W (! Box)))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def f2 (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def f3 (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def g (-> Box Box Int#)
           (lam ((x Box) (p Box))
             (case x (b Box) Int#
               ((B i)
                 (let! (w W (con W () p))
                   (let! (r Int# (f2 x)) (let! (s Int# (f3 p)) (prim add r s))))))))
         (def ret (-> Box (UTup2 Box Int#))
           (lam ((y Box)) (case y (c Box) (UTup2 Box Int#) (_ (con UTup2 (Box Int#) y 0)))))
         (def main Int#
           (let! (u Int# (g (mk 1) (mk 2)))
             (case (ret (mk 3)) (r (UTup2 Box Int#)) Int#
               ((UTup2 z k) (case z (s Box) Int# ((B v) (prim add u v)))))))",
    );
    let ev = crate::ww::evaluated_params(&p);
    assert_eq!(
        (&ev["f2"], &ev["f3"]),
        (&vec![false], &vec![false]),
        "{ev:?}"
    );
    let ev = crate::ww::whnf_params(&p);
    assert_eq!(
        (&ev["f2"], &ev["f3"]),
        (&vec![false], &vec![false]),
        "{ev:?}"
    );
    assert_eq!(crate::ww::whnf_results(&p)["ret"], vec![false, true]);
    let (params, results) = crate::ww::whnf_params_and_results(&p);
    assert_eq!(params["f2"], vec![true], "{params:?}");
    assert_eq!(params["f3"], vec![true], "{params:?}");
    assert_eq!(results["ret"], vec![true, true], "{results:?}");
}

// ---- BUG-0344: the simplifier's seeds ----

/// The positions of the value parameters of the function `e` that a
/// `let!` in its body binds again (`let! u = x`, `x` a parameter).
fn own_params_bound(e: &Expr) -> Vec<usize> {
    let (xs, body) = crate::ww::value_params(e);
    let mut bound = Vec::new();
    opt::walk(body, &mut |s| {
        if let Expr::LetStrict(_, r, _) = s
            && let Expr::Var(v) = &**r
            && let Some(i) = xs.iter().position(|x| x.id.id == v.id)
        {
            bound.push(i);
        }
    });
    bound
}

/// Whether a `let!` in the body of the function `e` binds one of its own
/// value parameters again: BUG-0344's sign, a parameter the simplifier did
/// not know to be evaluated.
fn binds_own_param(e: &Expr) -> bool {
    !own_params_bound(e).is_empty()
}

/// Whether the function `e` evaluates one of its value parameters: a
/// `let!` or a `case` of it.
fn forces_own_param(e: &Expr) -> bool {
    let (xs, body) = crate::ww::value_params(e);
    let mut found = false;
    opt::walk(body, &mut |s| {
        let v = match s {
            Expr::LetStrict(_, r, _) => &**r,
            Expr::Case(sc, ..) => &**sc,
            _ => return,
        };
        if let Expr::Var(v) = v {
            found |= xs.iter().any(|x| x.id.id == v.id);
        }
    });
    found
}

/// `src`, linted and made unique as the pipeline does, after the first
/// call of the simplifier alone (`opt::simplify_rounds`), with what it
/// recorded: the seeds it took from the program it was given.
fn first_simplify(src: &str) -> (Program, opt::Stats) {
    let mut p = linted(src);
    let mut next = p.max_id() + 1;
    for b in &mut p.binds {
        b.expr = opt::freshen(&b.expr, &mut next);
    }
    let mut st = opt::Stats::default();
    let mut copied = opt::CaseCopies::default();
    opt::simplify_rounds(&mut p, &mut st, &mut next, &mut copied).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    (p, st)
}

/// `src` after the optimizations (Lint before and after), with their
/// statistics.
fn optimized_with_stats(src: &str) -> (Program, opt::Stats) {
    let mut p = linted(src);
    let st = opt::optimize_with_stats(&mut p).unwrap();
    assert!(lint::lint_program(&p).is_empty(), "{}", print_program(&p));
    (p, st)
}

/// The shape of `nth` in tests/cirkalang/run/v003/lazy_stream.cirka: a
/// stream with a strict head and a strict `Lazy` tail, taken apart by
/// `headS` and `tailS` (`force` of the tail), and built by `from`.
const LAZY_STREAM_NTH: &str = "(data Int () (I# (! Int#)))
     (data Unit () (MkUnit))
     (data Lazy (a) (Lazy# a))
     (data Stream (a) (Cons (! a) (! (Lazy (Stream a)))))
     (extern arg () Int#)
     (def delay (forall (a) (-> (-> Unit a) (Lazy a)))
       (tlam (a) (lam ((f (-> Unit a)))
         (let ((t a (f (con MkUnit ())))) (con Lazy# (a) t)))))
     (def force (forall (a) (-> (Lazy a) a))
       (tlam (a) (lam ((l (Lazy a)))
         (case l (s (Lazy a)) a ((Lazy# x) (let! (y a x) y))))))
     (def headS (forall (a) (-> (Stream a) a))
       (tlam (a) (lam ((x0 (Stream a)))
         (case x0 (s (Stream a)) a ((Cons c0 c1) c0)))))
     (def tailS (forall (a) (-> (Stream a) (Stream a)))
       (tlam (a) (lam ((x0 (Stream a)))
         (case x0 (s (Stream a)) (Stream a) ((Cons c0 t) ((@ force (Stream a)) t))))))
     (def from (-> Int (Stream Int))
       (lam ((n Int))
         (let! (t (Lazy (Stream Int))
                 ((@ delay (Stream Int))
                   (lam ((u Unit))
                     (case n (s Int) (Stream Int)
                       ((I# k) (from (con I# () (prim add k 1))))))))
           (con Cons (Int) n t))))
     (def nth (forall (a) (-> Int (Stream a) a))
       (tlam (a) (lam ((k Int) (s (Stream a)))
         (case k (kb Int) a
           ((I# kk) (case (prim le kk 0) (b Int#) a
             (0 (let! (t (Stream a) ((@ tailS a) s))
                  ((@ nth a) (con I# () (prim sub kk 1)) t)))
             (_ ((@ headS a) s))))))))
     (def main Int#
       (let! (x Int# (extern arg))
         (case ((@ nth Int) (con I# () x) (from (con I# () 0))) (r Int) Int#
           ((I# v) v))))";

/// BUG-0344 (lazy_stream): the first worker of `nth` takes the fields of
/// the stream, and reboxes them for its body; every call passes them
/// evaluated (fields of a strict constructor), so the seeds make the rebox
/// a known constructor and `case` of it binds no field again by `let!`.
/// The later split then unboxes the `Lazy` tail, as before BUG-0340's
/// rework: `nth$w$w` takes the stream inside it. Its `let!` of that last
/// parameter is the `force` of the lazy field, which may be a thunk; no
/// worker binds any other parameter again.
#[test]
fn worker_rebox_of_evaluated_fields_is_known() {
    let (p, _) = optimized_with_stats(LAZY_STREAM_NTH);
    let all = print_program(&p);
    let w = p.bind("nth$w$w").unwrap_or_else(|| panic!("{all}"));
    let (xs, _) = crate::ww::value_params(&w.expr);
    let last = xs.last().unwrap_or_else(|| panic!("{all}"));
    assert!(last.ty.to_string().starts_with("(Stream "), "{all}");
    for b in p.binds.iter().filter(|b| b.name.contains("$w")) {
        let bound = own_params_bound(&b.expr);
        let lazy_tail = b.name == "nth$w$w" && bound.iter().all(|i| *i + 1 == xs.len());
        assert!(
            bound.is_empty() || lazy_tail,
            "{}: {bound:?}\n{all}",
            b.name
        );
    }
}

/// A seed needs every call (BUG-0344): `g` is called with a value and with
/// a lazily bound thunk that may fail, so its parameter has no fact and
/// `g` keeps the force of `x` that `case w` (a strict field) makes. `g` is
/// recursive, and lazy in `x` (`n` = 0), so it is neither inlined nor is
/// the thunk evaluated before the call.
#[test]
fn seeded_parameter_keeps_force_when_one_call_passes_a_thunk() {
    let (p, st) = optimized_with_stats(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (extern arg () Int#)
         (def g (-> Box Int# Int#)
           (lam ((x Box) (n Int#))
             (case n (c Int#) Int#
               (0 0)
               (1 (let ((w W (con W () x))) (case w (s W) Int# (_ 3))))
               (_ (g x (prim sub n 1))))))
         (def main Int#
           (let! (n Int# (extern arg))
             (let ((t Box (case n (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1)))))
               (prim add (g (con B () 1) n) (g t n)))))",
    );
    let all = print_program(&p);
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("panic"), "{all}");
    let g = p.bind("g").unwrap_or_else(|| panic!("{all}"));
    assert!(forces_own_param(&g.expr), "{all}");
    assert!(
        !st.seeded.iter().any(|(f, i, _)| f == "g" && *i == 0),
        "{st:?}"
    );
}

/// Seeds pair by binder ids (BUG-0344): `f` has one value parameter when
/// the facts are first computed, and its body returns the lambda `g`,
/// which the simplifier moves into the chain (`f = λx y. …`). The new
/// parameter `y` is not seeded from `x`'s fact, nor from the later
/// facts: `main` passes it a lazily bound thunk that may fail.
#[test]
fn seeds_pair_by_binder_ids_after_arity_growth() {
    let (p, st) = optimized_with_stats(
        "(data Box () (B Int#) (E))
         (data K () (K Box))
         (extern arg () Int#)
         (def f (-> Box Box K)
           (lam ((x Box))
             (let ((g (-> Box K)
                     (lam ((y Box))
                       (case x (sx Box) K
                         ((B n) (case n (c Int#) K
                           (0 (case y (sy Box) K (_ (con K () y))))
                           (_ (f (con B () (prim sub n 1)) y))))
                         ((E) (con K () y))))))
               g)))
         (def main Int#
           (let! (m Int# (extern arg))
             (let ((t Box (case m (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1)))))
               (case (f (con B () m) t) (r K) Int# ((K z) 1)))))",
    );
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("panic"), "{}", print_program(&p));
    assert!(
        !st.seeded.iter().any(|(f, i, _)| f == "f" && *i == 1),
        "{st:?}"
    );
}

/// `h`'s only call that passes a lazily bound thunk is in `dead`, which
/// the roots do not reach, and `dead`'s own parameter has a vacuous fact
/// (nothing calls it).
const DEAD_CALLER: &str = "(data Box () (B Int#) (E))
     (extern arg () Int#)
     (def h (-> Box Int# Int#)
       (lam ((y Box) (n Int#))
         (case n (c Int#) Int#
           (0 (case y (s Box) Int# ((B v) v) ((E) 0)))
           (_ (h y (prim sub n 1))))))
     (def mkb (-> Int# Box)
       (lam ((m Int#))
         (case m (c Int#) Box (0 (con B () 0)) (_ (mkb (prim sub m 1))))))
     (def dead (-> Box Int#)
       (lam ((x Box))
         (let! (u Box x)
           (let ((t Box (case (extern arg) (k Int#) Box
                          (0 (panic \"dead\" Box)) (_ (con B () 1)))))
             (h t (extern arg))))))
     (def main Int#
       (let! (a Box (mkb (extern arg)))
         (h a (extern arg))))";

/// Dead bindings give no seed and take none (BUG-0344): in the first call
/// of the simplifier, `dead` (which the pipeline's first `dce` would have
/// removed) is not simplified and its vacuous fact seeds nothing, and its
/// call does not count against `h`'s, which the live calls give. The
/// optimizations remove `dead`, and `main` keeps its `let!` of the call.
#[test]
fn dead_callers_give_no_seed() {
    let before = {
        let mut p = linted(DEAD_CALLER);
        let mut next = p.max_id() + 1;
        for b in &mut p.binds {
            b.expr = opt::freshen(&b.expr, &mut next);
        }
        print::print_expr(&p.bind("dead").unwrap().expr)
    };
    let (p, st) = first_simplify(DEAD_CALLER);
    assert_eq!(print::print_expr(&p.bind("dead").unwrap().expr), before);
    assert!(!st.seeded.iter().any(|(f, _, _)| f == "dead"), "{st:?}");
    assert!(st.seeded.contains(&("h".to_string(), 0, 2)), "{st:?}");
    let (p, _) = optimized_with_stats(DEAD_CALLER);
    let all = print_program(&p);
    assert!(p.bind("dead").is_none(), "{all}");
    let m = print::print_expr(&p.bind("main").unwrap().expr);
    assert!(m.contains("(let! (a"), "{all}");
}

/// A callback handler gets no seed (BUG-0344): C calls it with what it
/// has, maybe a thunk, and no Core call shows it, so its facts are false
/// and the force of `e` that `case w` (a strict field) makes stays, in the
/// handler or in a worker it calls.
#[test]
fn callback_handler_parameters_are_not_seeded() {
    let (p, st) = optimized_with_stats(
        "(data Env () (Env Int#))
         (data W () (W (! Env)))
         (extern env_fn (Env) Int# (c (i64) i64) :callback env_h)
         (def env_h (-> Env Int# Int#)
           (lam ((e Env) (i Int#))
             (let ((w W (con W () e))) (case w (s W) Int# (_ 0)))))
         (def main Int# 0)",
    );
    let all = print_program(&p);
    let hs: Vec<_> = p
        .binds
        .iter()
        .filter(|b| b.name.starts_with("env_h"))
        .collect();
    assert!(
        hs.iter().any(|b| b.name == "env_h") && hs.iter().any(|b| forces_own_param(&b.expr)),
        "{all}"
    );
    assert!(
        !st.seeded.iter().any(|(f, _, _)| f.starts_with("env_h")),
        "{st:?}"
    );
}

/// The shape of net_http's request (BUG-0344): a record of four strict
/// fields, passed by `outer` to `inner`, a loop that only uses the first
/// two and passes the record to itself. Worker/wrapper unboxes the record
/// in both; with the seeds, the reboxes are known constructors, so the
/// workers do not bind the fields again by `let!`, and fields 3 and 4 are
/// only passed to the self-calls: the next splits (after CPR, which `go`
/// gives work, and the last) leave them out, from `inner` first, then
/// from `outer`, which then passes them to nothing. (A third function
/// between them, as net_http's specialized copy, would take one more
/// split than the pipeline has.)
#[test]
fn net_http_shaped_workers_drop_reforced_fields() {
    let (p, _) = optimized_with_stats(&format!(
        "{PRELUDE}(data Box () (B Int#) (E))
         (data H () (H1 Int#) (H2))
         (data Bd () (Bd1 Int#) (Bd2))
         (data Rq () (MkRq (! Box) (! Box) (! H) (! Bd)))
         (extern arg () Int#)
         (def inner (-> Rq Int# Int#)
           (lam ((r Rq) (n Int#))
             (case r (sr Rq) Int#
               ((MkRq a b c d)
                 (case n (k Int#) Int#
                   (0 (case a (sa Box) Int#
                        ((B x) (case b (sb Box) Int# ((B y) (prim add x y)) ((E) x)))
                        ((E) 0)))
                   (_ (inner r (prim sub n 1))))))))
         (def outer (-> Rq Int# Int# Int#)
           (lam ((r Rq) (m Int#) (n Int#))
             (case r (sr Rq) Int#
               ((MkRq a b c d)
                 (case m (k Int#) Int#
                   (0 (inner (con MkRq () a b c d) n))
                   (_ (outer r (prim sub m 1) n)))))))
         (def go (-> Int# Int# Int# (Pair Int Int))
           (lam ((i Int#) (a Int#) (b Int#))
             (case (prim ge i 10) (c Int#) (Pair Int Int)
               (0 (go (prim add i 1) (prim add a i) (prim mul b 2)))
               (_ (con P (Int Int) (con I# () a) (con I# () b))))))
         (def main Int#
           (let! (x Int# (extern arg))
             (let! (s Int# (outer (con MkRq () (con B () 1) (con B () 2) (con H1 () 3) (con Bd1 () 4))
                                  x x))
               (case (go x 0 1) (r (Pair Int Int)) Int#
                 ((P u v) (case u (su Int) Int# ((I# i) (prim add s i))))))))"
    ));
    let all = print_program(&p);
    let fs: Vec<_> = p
        .binds
        .iter()
        .filter(|b| b.name.starts_with("inner") || b.name.starts_with("outer"))
        .collect();
    assert!(
        fs.iter().any(|b| b.name.starts_with("inner"))
            && fs.iter().any(|b| b.name.starts_with("outer")),
        "{all}"
    );
    for b in &fs {
        let (xs, _) = crate::ww::value_params(&b.expr);
        for x in &xs {
            assert!(
                !matches!(&x.ty, Type::Con(t, _) if t == "H" || t == "Bd" || t == "Rq"),
                "{}: {}\n{all}",
                b.name,
                x.ty
            );
        }
        assert!(!binds_own_param(&b.expr), "{}\n{all}", b.name);
    }
}

/// `g` takes `con N () a` apart, where `N` is a newtype and `a` the thunk
/// of `panic` that `main` binds lazily, and passes ARG to `f`: the case
/// binder `b`, or the field `w` under the constructor again. `f` forces
/// its parameter (`let! u = v`) and otherwise only passes it to itself.
fn newtype_case_program(arg: &str) -> String {
    format!(
        "(data W () (W Int#))
         (data N () :newtype (N W))
         (def f (-> N Int# Int#)
           (lam ((v N) (n Int#))
             (case n (k Int#) Int#
               (0 (let! (u N v) 3))
               (_ (f v (prim sub n 1))))))
         (def g (-> W Int# Int#)
           (lam ((a W) (m Int#))
             (case m (j Int#) Int#
               (0 (case (con N () a) (b N) Int# ((N w) (f {arg} 1))))
               (_ (g a (prim sub m 1))))))
         (def main Int# (let ((t W (panic \"bad\" W))) (g t 1)))"
    )
}

/// A newtype `case` gives no seed through what it binds (BUG-0344, review
/// of e682e428): Core → MIR forces `con N () a`, but the simplifier makes
/// the constructor a cast and the `case` of it `e[b := cast a N,
/// w := cast a W]`, which forces nothing (`ww::unforced_newtype_case`). A
/// seed of `f`'s parameter would drop `f`'s `let!` of it, then the
/// parameter as unused, and the panic with it. Neither `b` nor `w` seeds
/// it, and the program keeps the panic.
#[test]
fn newtype_case_gives_no_seed() {
    for arg in ["b", "(con N () w)"] {
        let src = newtype_case_program(arg);
        let (p, st) = first_simplify(&src);
        assert!(
            !st.seeded.iter().any(|(f, i, _)| f == "f" && *i == 0),
            "{arg}: {st:?}\n{}",
            print_program(&p)
        );
        let (p, _) = optimized_with_stats(&src);
        let all = print_program(&p);
        assert!(all.contains("panic"), "{arg}: {all}");
    }
}

// ---- BUG-0344: lost seeds ----

/// A program where `g` binds `x = W y` lazily (`y` may be a thunk: `main`
/// passes `g` one), mentions it in a call of `h` and then passes it, after
/// a `seq`-like force (BODY), to `f`, whose parameter every call passes
/// evaluated at first: `main` a `let!`-bound `W`, `f` itself, and `g`
/// what the force made evaluated (R2, a `let!`). `f` keeps its parameter
/// (in a lazy field of `L`, a sum), so worker/wrapper neither unboxes nor
/// drops it, and its counter is no literal, so nothing unrolls it.
fn opened_lazy_constructor(body: &str) -> String {
    format!(
        "(data Box () (B Int#) (E))
         (data W () (W (! Box)))
         (data T () (MkT W))
         (data R () (L W) (N))
         (extern arg () Int#)
         (def f (-> W Int# R)
           (lam ((p W) (n Int#))
             (case n (c Int#) R (0 (con L () p)) (_ (f p (prim sub n 1))))))
         (def h (-> W Int#)
           (lam ((q W))
             (case q (s W) Int#
               ((W b) (case b (sb Box) Int#
                 ((B k) (case (prim gt k 100) (c Int#) Int#
                   (0 k)
                   (_ (h (con W () (con B () (prim sub k 1)))))))
                 ((E) 0))))))
         (def g (-> Box Int# R) (lam ((y Box) (n Int#)) {body}))
         (def main Int#
           (let! (n Int# (extern arg))
             (let ((t Box (case n (k Int#) Box (0 (panic \"bad\" Box)) (_ (con B () 1)))))
               (let! (wv W (con W () (con B () 2)))
                 (case (f wv n) (r1 R) Int#
                   ((L a) (case (g t n) (r2 R) Int# ((L b) 1) ((N) 2)))
                   ((N) 3))))))"
    )
}

/// The bodies of `g` in [`opened_lazy_constructor`]: the three ways
/// `force_fields` opens a lazily bound constructor (a `case`, a `let!` of
/// the variable, a `let!` of a cast of it), and an alias of it out of
/// case-of-known-constructor.
const OPENED_LAZY_CONSTRUCTORS: [(&str, &str); 4] = [
    (
        "case",
        "(let ((x W (con W () y)))
           (case (h x) (r Int#) R (_ (case x (s W) R (_ (f x n))))))",
    ),
    (
        "let!",
        "(let ((x W (con W () y)))
           (case (h x) (r Int#) R (_ (let! (b W x) (f b n)))))",
    ),
    (
        "cast",
        "(let ((w Any (cast (con W () y) Any)))
           (case (h (cast w W)) (r Int#) R (_ (let! (b W (cast w W)) (f b n)))))",
    ),
    (
        "alias",
        "(let ((x W (con W () y)))
           (let ((t T (con MkT () x)))
             (case (h x) (r Int#) R
               (_ (case t (s T) R ((MkT a) (case a (sa W) R (_ (f a n)))))))))",
    ),
];

/// Seeds can be lost, and that is counted, never fatal (BUG-0344, the
/// widened invariant (I)): `force_fields` binds `y` by `let!` and makes
/// `x` known, but `x` stays bound to its thunk above, as `h x` mentions it
/// (float-in cannot sink it), so the call passes `f` that thunk and `f`'s
/// fact is false at the end. The first call of the simplifier seeds `f`
/// and loses the seed (checked on its output alone: later passes may give
/// it back, e.g. by evaluating `t` early). The whole pipeline goes
/// through, still has `f` (or CPR's `f$c`, a copy `lost_seeds` does not
/// check) with its two parameters and loses no other
/// seed, and `main` still evaluates the thunk that may fail.
#[test]
fn opened_lazy_constructors_lose_seeds_counted_not_fatal() {
    let seed = ("f".to_string(), 0, 2);
    let lost = ("f".to_string(), 0);
    for (shape, body) in OPENED_LAZY_CONSTRUCTORS {
        let src = opened_lazy_constructor(body);
        let (p, st) = first_simplify(&src);
        assert!(st.seeded.contains(&seed), "{shape}: {st:?}");
        let gone = opt::lost_seeds(&p, &st.seeded);
        assert!(
            gone.contains(&lost),
            "{shape}: {gone:?}\n{}",
            print_program(&p)
        );
        // Another number of parameters is another function.
        let other = std::collections::BTreeSet::from([("f".to_string(), 0, 3)]);
        assert!(opt::lost_seeds(&p, &other).is_empty(), "{shape}");
        let (p, st) = optimized_with_stats(&src);
        let all = print_program(&p);
        assert!(st.seeded.contains(&seed), "{shape}: {st:?}");
        // CPR makes `f`, which returns a sum, `f$c`.
        let f = p
            .bind("f")
            .or_else(|| p.bind("f$c"))
            .unwrap_or_else(|| panic!("{shape}:\n{all}"));
        assert_eq!(
            crate::ww::value_params(&f.expr).0.len(),
            2,
            "{shape}:\n{all}"
        );
        assert!(
            st.seeds_lost.iter().all(|s| *s == lost),
            "{shape}: {:?}\n{all}",
            st.seeds_lost
        );
        let m = print::print_expr(&p.bind("main").unwrap().expr);
        assert!(m.contains("panic"), "{shape}:\n{all}");
    }
}

/// The program of `static_global_join_tail_keeps_the_fact` (cirka-mir's
/// guard tests): a product join whose tails pass the static global `nil`.
/// `N` has a field so that `nil` is a static constant
/// ([`crate::value::static_globals`] takes only constructors with fields).
const STATIC_GLOBAL_JOIN_TAIL: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data L () (N Int#) (C Int# (! L)))
     (def nil L (con N () 0))
     (def len (-> L Int# Int#)
       (lam ((l L) (a Int#))
         (case l (s L) Int# ((N z) a) ((C x r) (len r (prim add a 1))))))
     (def cnt (-> L L Int#)
       (lam ((a L) (b L))
         (let! (x Int# (len a 0)) (let! (y Int# (len b 0)) (prim add x y)))))
     (def g (-> Int# Int#)
       (lam ((n Int#))
         (case (case n (k Int#) (UTup2 L L)
                 (0 (con UTup2 (L L) nil nil))
                 (_ (let! (w L (con C () n nil)) (con UTup2 (L L) w nil))))
               (r (UTup2 L L)) Int#
           ((UTup2 z1 z2) (let ((t L (con C () n z1))) (cnt t z2))))))
     (def main Int# (let! (x Int# (g 0)) (let! (y Int# (g 1)) (prim add x y))))";

/// A static global in a join's tail keeps its seed (BUG-0344, part A):
/// the joint analysis and Core → MIR both count it evaluated, so `cnt`
/// is seeded and no seed is lost at the end.
#[test]
fn static_global_tail_keeps_its_seed() {
    let (_, st) = optimized_with_stats(STATIC_GLOBAL_JOIN_TAIL);
    assert!(st.seeded.contains(&("cnt".to_string(), 0, 2)), "{st:?}");
    assert!(st.seeds_lost.is_empty(), "{st:?}");
}
