//! The guard of Core → MIR on the facts of `ww` (BUG-0339): wherever the
//! lowering skips a `force` because the analyses say a parameter or a
//! result is evaluated, the value it passes or returns must be evaluated
//! by its own judgment, or the lowering stops with an internal error.

use crate::*;
use cirka_diagnostics::FileId;
use std::collections::HashMap;

fn core(src: &str) -> cirka_core::Program {
    let p = cirka_core::parse_program(FileId(0), src).unwrap();
    let errs = cirka_core::lint::lint_program(&p);
    assert!(
        errs.is_empty(),
        "{}",
        cirka_core::lint::render_errors(&errs)
    );
    p
}

fn facts(entries: &[(&str, &[bool])]) -> HashMap<String, Vec<bool>> {
    entries
        .iter()
        .map(|(f, v)| (f.to_string(), v.to_vec()))
        .collect()
}

/// The messages of the internal errors of lowering `p` with the facts
/// given (it must fail).
fn guard_errors(
    p: &cirka_core::Program,
    params: HashMap<String, Vec<bool>>,
    results: HashMap<String, Vec<bool>>,
) -> Vec<String> {
    let errs = match lower::lower_program_with_facts(p, params, results) {
        Ok(m) => panic!("the guard let wrong facts through:\n{}", print_module(&m)),
        Err(errs) => errs,
    };
    for e in &errs {
        assert_eq!(e.code.as_deref(), Some("C0200"), "{}", e.message);
        assert!(e.message.starts_with("ICE: "), "{}", e.message);
    }
    errs.into_iter().map(|e| e.message).collect()
}

/// Whether the MIR function `f` forces something (its parameter, in the
/// programs that use this: they apply no closure, and a closure call
/// always forces what it returns; see [`forces_var`]).
fn forces(m: &Module, f: &str) -> bool {
    crate::print::print_function(m, m.func(f).unwrap()).contains("force ")
}

/// Whether the MIR function `f` forces its variable `x`: a parameter,
/// printed `x`, or a join parameter, printed `x%n`. The force of what a
/// closure call returns does not count.
fn forces_var(m: &Module, f: &str, x: &str) -> bool {
    crate::print::print_function(m, m.func(f).unwrap())
        .lines()
        .filter_map(|l| l.split_once("force ").map(|(_, v)| v.trim()))
        .any(|v| v == x || v.strip_prefix(x).is_some_and(|r| r.starts_with('%')))
}

/// `main` passes `f` a call, which is a thunk in a lazy position.
const THUNK_ARG: &str = "(data Box () (B Int#))
     (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
     (def f (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
     (def main Int# (f (mk 4)))";

/// A parameter fact that a call breaks: the analysis gives `f` none (the
/// argument is no value), and with the wrong fact the guard stops at the
/// call, naming the function, the parameter and the argument.
#[test]
fn guard_stops_parameter_facts_that_a_call_breaks() {
    let p = core(THUNK_ARG);
    assert_eq!(cirka_core::ww::whnf_params(&p)["f"], vec![false]);
    let m = lower::lower_program(&p).unwrap();
    assert!(forces(&m, "f"), "{}", print_module(&m));
    let errs = guard_errors(&p, facts(&[("f", &[true])]), HashMap::new());
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("parameter 0 (`a`) of `f`") && errs[0].contains("a call of `mk`"),
        "{errs:?}"
    );
}

/// `g` returns a lazily bound call (a thunk) in the boxed field of its
/// unboxed tuple; `g2` returns the results of its tail call of `g`.
const THUNK_RESULT: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data Box () (B Int#))
     (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
     (def g (-> Int# (UTup2 Box Int#))
       (lam ((n Int#)) (let ((t Box (mk n))) (con UTup2 (Box Int#) t 0))))
     (def g2 (-> Int# (UTup2 Box Int#)) (lam ((n Int#)) (g n)))
     (def main Int#
       (case (g2 3) (r (UTup2 Box Int#)) Int#
         ((UTup2 b k) (case b (s Box) Int# ((B v) v)))))";

/// A result fact that a return breaks: the analysis does not call the
/// boxed field of `g` evaluated, and with the wrong fact the guard stops
/// at the return. A caller tail calling `g` may not claim more than `g`.
#[test]
fn guard_stops_result_facts_that_a_return_breaks() {
    let p = core(THUNK_RESULT);
    let res = cirka_core::ww::whnf_results(&p);
    assert_eq!(res["g"], vec![false, true]);
    assert_eq!(res["g2"], vec![false, true]);
    lower::lower_program(&p).unwrap();
    let errs = guard_errors(
        &p,
        HashMap::new(),
        facts(&[("g", &[true, true]), ("g2", &[true, true])]),
    );
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("field 0 of the unboxed tuple of `g`")
            && errs[0].contains("the variable `t`"),
        "{errs:?}"
    );
    let errs = guard_errors(
        &p,
        HashMap::new(),
        facts(&[("g", &[false, true]), ("g2", &[true, true])]),
    );
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(
        errs[0].contains("`g2` returns the results of its tail call of `g`"),
        "{errs:?}"
    );
}

/// `f` passed as a value and `g` partially applied, both to `app`.
const CLOSURES: &str = "(data Box () (B Int#))
     (def f (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
     (def g (-> Box Box Int#) (lam ((a Box) (b Box)) (case a (s Box) Int# ((B v) v))))
     (def app (-> (-> Box Int#) Box Int#) (lam ((h (-> Box Int#)) (x Box)) (h x)))
     (def main Int#
       (let! (y Int# (app f (con B () 1)))
         (let! (z Int# (app (g (con B () 2)) (con B () 3)))
           (prim add y z))))";

/// A function passed as a value, or partially applied, gets its
/// arguments from whoever applies the closure, maybe thunks: its
/// parameters stay unevaluated (forced in it), and a fact on one stops
/// the guard where the closure is made.
#[test]
fn closures_of_functions_keep_their_parameters_unevaluated() {
    let p = core(CLOSURES);
    let ev = cirka_core::ww::whnf_params(&p);
    assert_eq!(ev["f"], vec![false], "{ev:?}");
    assert_eq!(ev["g"], vec![false, false], "{ev:?}");
    let m = lower::lower_program(&p).unwrap();
    assert!(forces(&m, "f") && forces(&m, "g"), "{}", print_module(&m));
    let errs = guard_errors(&p, facts(&[("f", &[true])]), HashMap::new());
    assert!(
        errs.iter().any(|e| e.contains("makes a closure of `f`")),
        "{errs:?}"
    );
    let errs = guard_errors(&p, facts(&[("g", &[true, false])]), HashMap::new());
    assert!(
        errs.iter().any(|e| e.contains("makes a closure of `g`")),
        "{errs:?}"
    );
}

/// C calls a callback handler, and the runtime the uncaught-exception
/// hook, with values as they are, maybe thunks (08-ffi.md §7.2,
/// 05-runtime.md §6.5): no Core call shows what they get, their
/// parameters stay unevaluated and they force them.
#[test]
fn handlers_and_the_hook_keep_their_parameters_unevaluated() {
    let p = core(
        "(data Env () (Env Int#))
         (extern env_fn (Env) Int# (c (i64) i64) :callback env_h)
         (def env_h (-> Env Int# Int#)
           (lam ((e Env) (n Int#)) (case e (s Env) Int# ((Env v) (prim add v n)))))
         (def main Int# 0)",
    );
    assert_eq!(cirka_core::ww::whnf_params(&p)["env_h"], vec![false, false]);
    let m = lower::lower_program(&p).unwrap();
    assert!(forces(&m, "env_h"), "{}", print_module(&m));
    let mut p = core(
        "(data Int () (I# Int#))
         (def hook (-> Any Int#)
           (lam ((e Any)) (case (cast e Int) (s Int) Int# ((I# v) v))))
         (def main Int# 0)",
    );
    p.uncaught_hook = Some("hook".into());
    assert_eq!(cirka_core::ww::whnf_params(&p)["hook"], vec![false]);
    let m = lower::lower_program(&p).unwrap();
    assert!(forces(&m, "hook"), "{}", print_module(&m));
}

/// The guard costs one unit of the lowering's work (`Lowerer::work`,
/// which the linear-work tests of BUG-0129 and BUG-0193 bound) per
/// argument or field it checks, and nothing else: here the two calls of
/// `f` pass two boxed arguments each (4), the call of `g` one (1), and
/// the return of `g` one boxed field (1; the unboxed one is not checked).
#[test]
fn guard_costs_one_unit_per_checked_operand() {
    let p = core(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         (data Box () (B Int#))
         (def f (-> Box Box Int#) (lam ((a Box) (b Box)) (case a (s Box) Int# ((B v) v))))
         (def g (-> Box (UTup2 Box Int#)) (lam ((u Box)) (con UTup2 (Box Int#) u 0)))
         (def main Int#
           (let! (x Int# (f (con B () 1) (con B () 2)))
             (let! (y Int# (f (con B () 3) (con B () 4)))
               (case (g (con B () 5)) (r (UTup2 Box Int#)) Int#
                 ((UTup2 w k) (prim add x y))))))",
    );
    let (guarded, with) = lower::lower_program_counted(&p);
    let (unguarded, without) = lower::lower_program_counted_unguarded(&p);
    let (guarded, unguarded) = (guarded.unwrap(), unguarded.unwrap());
    assert_eq!(print_module(&guarded), print_module(&unguarded));
    assert_eq!(
        with - without,
        6,
        "work {with} with the guard, {without} without"
    );
}

/// Lowers `p`, inserts the reference counts and runs it: its exit code
/// (the `Int#` of `main`), with nothing leaked.
fn run_exit(p: &cirka_core::Program) -> i32 {
    let mut m = lower::lower_program(p).unwrap_or_else(|errs| {
        let msgs: Vec<_> = errs.iter().map(|e| e.message.clone()).collect();
        panic!("the lowering failed: {msgs:?}")
    });
    crate::perceus::run(&mut m);
    let r = crate::interp::run(&m, b"", 1_000_000).unwrap();
    assert_eq!(r.leaked, 0, "{}", print_module(&m));
    r.exit_code
}

/// `f` has a type binder between its value parameters (`λx. Λb. λy.`,
/// what CirkaLang makes of a type parameter of multiplicity 0 after a
/// value parameter) and passes `x` on to `g`.
const TYPE_BINDER_BETWEEN: &str = "(data Box () (B Int#))
     (def g (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
     (def f (-> Box (forall (b) (-> b Int#)))
       (lam ((x Box)) (tlam (b) (lam ((y b)) (g x)))))";

/// The analyses count the parameters of a function with a type binder
/// between its value parameters as the MIR does (two here, not one), so
/// the MIR keeps its facts and checks them: `f a @T b` is one saturated
/// call, which passes `x` evaluated, and `f` passes it on to `g` as such.
/// Counted as one, the facts of `f` (length 1) were dropped by the MIR,
/// which passed `x` to `g` as it is, while `g`'s fact took it evaluated
/// (an internal error of the guard on a program that worked).
#[test]
fn a_type_binder_between_parameters_counts_as_in_the_mir() {
    let p = core(&format!(
        "{TYPE_BINDER_BETWEEN}
         (def main Int# ((@ (f (con B () 4)) Box) (con B () 5)))"
    ));
    let ev = cirka_core::ww::whnf_params(&p);
    assert_eq!(ev["f"], vec![true, true], "{ev:?}");
    assert_eq!(ev["g"], vec![true], "{ev:?}");
    let (joint, _) = cirka_core::ww::whnf_params_and_results(&p);
    assert_eq!(joint["f"], vec![true, true], "{joint:?}");
    assert_eq!(run_exit(&p), 4);
}

/// `f` applied to `x` only is a partial application for the MIR (a
/// closure, `pap`) and so for the analyses: no parameter fact of `f` (nor
/// of `g`, passed `f`'s `x`), and the guard does not stop.
#[test]
fn a_type_binder_between_parameters_leaves_a_partial_application() {
    let p = core(&format!(
        "{TYPE_BINDER_BETWEEN}
         (def main Int#
           (let ((h (forall (b) (-> b Int#)) (f (con B () 4))))
             ((@ h Box) (con B () 5))))"
    ));
    let ev = cirka_core::ww::whnf_params(&p);
    assert_eq!(ev["f"], vec![false, false], "{ev:?}");
    assert_eq!(ev["g"], vec![false], "{ev:?}");
    let (joint, _) = cirka_core::ww::whnf_params_and_results(&p);
    assert_eq!(joint["f"], vec![false, false], "{joint:?}");
    assert_eq!(joint["g"], vec![false], "{joint:?}");
    assert_eq!(run_exit(&p), 4);
}

/// The one internal error of lowering `p` with the wrong parameter fact
/// `fact` of `f`, which C or the runtime calls.
fn entry_error(p: &cirka_core::Program, f: &str, fact: &[bool]) -> String {
    let errs = guard_errors(p, facts(&[(f, fact)]), HashMap::new());
    assert_eq!(errs.len(), 1, "{errs:?}");
    errs.into_iter().next().unwrap()
}

/// A callback handler, an exported function and the uncaught-exception
/// hook are called from C or the runtime, never by a Core call or a
/// `pap`, so no check at a call sees their facts: the lowering checks
/// them once where it computes the facts, and a parameter fact of one of
/// them stops it, naming the function and the parameter.
#[test]
fn guard_stops_parameter_facts_of_functions_called_from_c() {
    let p = core(
        "(data Env () (Env Int#))
         (extern env_fn (Env) Int# (c (i64) i64) :callback env_h)
         (def env_h (-> Env Int# Int#)
           (lam ((e Env) (n Int#)) (case e (s Env) Int# ((Env v) (prim add v n)))))
         (def main Int# 0)",
    );
    let err = entry_error(&p, "env_h", &[true, false]);
    assert!(
        err.contains("parameter 0 (`e`) of `env_h`") && err.contains("C or the runtime"),
        "{err}"
    );
    let mut p = core(
        "(data Box () (B Int#))
         (def ex (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def main Int# 0)",
    );
    p.exports.push(cirka_core::Export {
        symbol: "ex_c".into(),
        handler: "ex".into(),
        c_sig: cirka_core::CSig::scalars(&[cirka_core::CTy::I64], cirka_core::CTy::I64),
    });
    assert_eq!(cirka_core::ww::whnf_params(&p)["ex"], vec![false]);
    let err = entry_error(&p, "ex", &[true]);
    assert!(
        err.contains("parameter 0 (`a`) of `ex`") && err.contains("C or the runtime"),
        "{err}"
    );
    let mut p = core(
        "(data Int () (I# Int#))
         (def hook (-> Any Int#)
           (lam ((e Any)) (case (cast e Int) (s Int) Int# ((I# v) v))))
         (def main Int# 0)",
    );
    p.uncaught_hook = Some("hook".into());
    let err = entry_error(&p, "hook", &[true]);
    assert!(
        err.contains("parameter 0 (`e`) of `hook`") && err.contains("C or the runtime"),
        "{err}"
    );
}

/// `f`'s product join (FEAT-1009): one tail passes the static global
/// `one` and a lambda, the other a value built at the jump and a lambda.
const JOIN_OF_VALUES: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data Box () (B Int#))
     (def one Box (con B () 1))
     (def f (-> Int# Int#)
       (lam ((n Int#))
         (case (case n (c Int#) (UTup2 Box (-> Int# Int#))
                 (0 (con UTup2 (Box (-> Int# Int#)) one (lam ((k Int#)) (prim add k 1))))
                 (_ (con UTup2 (Box (-> Int# Int#)) (con B () n) (lam ((k Int#)) (prim add k n)))))
               (r (UTup2 Box (-> Int# Int#))) Int#
           ((UTup2 b g) (case b (s Box) Int# ((B v) (g v)))))))
     (def main Int#
       (let! (x Int# (f 0)) (let! (y Int# (f 1)) (prim add x y))))";

/// Core → MIR judges the boxed field that a tail of a product join
/// passes as it judges a call argument (`lazy_judged`, BUG-0344): a
/// static object, a closure or a value built at the jump is evaluated,
/// so the join parameters are bound in WHNF and `f` forces neither the
/// box before its `case` nor the closure before applying it. Before, only
/// a literal or a variable in WHNF counted, and `f` forced both.
#[test]
fn join_flag_uses_lazy_judged() {
    let p = core(JOIN_OF_VALUES);
    let m = lower::lower_program(&p).unwrap();
    // The call of the closure forces what it returns, not the closure.
    assert!(
        !forces_var(&m, "f", "b") && !forces_var(&m, "f", "g"),
        "{}",
        print_module(&m)
    );
    // 1 + 1 and 1 + 1.
    assert_eq!(run_exit(&p), 4);
}

// ---- BUG-0344, FEAT-1055: the rules of the joint analysis ----

/// The number of thunks the module makes (`mkthunk`).
fn mk_thunks(m: &Module) -> usize {
    m.funcs
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.instrs)
        .filter(|i| {
            matches!(
                i,
                Instr::Let {
                    rhs: Rhs::MkThunk { .. },
                    ..
                }
            )
        })
        .count()
}

/// The parameter facts of the joint analysis, which Core → MIR takes.
fn joint_params(p: &cirka_core::Program) -> HashMap<String, Vec<bool>> {
    cirka_core::ww::whnf_params_and_results(p).0
}

/// `g` passes `f` the variable its `case` scrutinizes; `main` passes `g`
/// a call, so `g`'s parameter has no fact.
const SCRUTINEE_PASSED: &str = "(data Box () (B Int#))
     (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
     (def f (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
     (def g (-> Box Int#) (lam ((x Box)) (case x (b Box) Int# ((B a) (f x)))))
     (def main Int# (g (mk 4)))";

/// R2 (BUG-0344): the variable a `case` scrutinizes is evaluated in its
/// alternatives, as Core → MIR forces it before them, so `f`'s parameter
/// keeps its fact, `f` does not force it and the guard agrees.
#[test]
fn scrutinee_variable_passed_keeps_the_fact() {
    let p = core(SCRUTINEE_PASSED);
    assert_eq!(joint_params(&p)["f"], vec![true]);
    let m = lower::lower_program(&p).unwrap();
    assert!(!forces(&m, "f"), "{}", print_module(&m));
    assert!(forces(&m, "g"), "{}", print_module(&m));
    assert_eq!(run_exit(&p), 4);
}

/// `ga` scrutinizes its parameter under a cast and passes it on; `gd`
/// scrutinizes its parameter with a default alternative only.
const SCRUTINEE_CAST_AND_DEFAULT: &str = "(data Box () (B Int#))
     (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
     (def fa (-> Any Int#) (lam ((a Any)) (case (cast a Box) (s Box) Int# ((B v) v))))
     (def ga (-> Any Int#)
       (lam ((x Any)) (case (cast x Box) (b Box) Int# ((B w) (fa x)))))
     (def fd (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
     (def gd (-> Box Int#) (lam ((x Box)) (case x (b Box) Int# (_ (fd x)))))
     (def main Int#
       (let! (y Int# (ga (cast (mk 4) Any)))
         (let! (z Int# (gd (mk 5)))
           (prim add y z))))";

/// R2's limits (BUG-0344): a variable scrutinized under a cast is not
/// counted (weaker than Core → MIR, which forces it too: safe), and one
/// scrutinized by a default alternative alone is, as Core → MIR forces it
/// before that alternative too.
#[test]
fn scrutinee_rule_skips_casts_and_handles_default_only() {
    let p = core(SCRUTINEE_CAST_AND_DEFAULT);
    let joint = joint_params(&p);
    assert_eq!(joint["fa"], vec![false], "{joint:?}");
    assert_eq!(joint["fd"], vec![true], "{joint:?}");
    let m = lower::lower_program(&p).unwrap();
    assert!(forces(&m, "fa"), "{}", print_module(&m));
    assert!(!forces(&m, "fd"), "{}", print_module(&m));
    assert_eq!(run_exit(&p), 9);
}

/// `g`'s product join: its tails pass `let!` variables and constructors
/// that are values; `g2`'s: one tail passes a lazily bound call (a thunk)
/// and the other is a call returning the tuple, whose boxed results the
/// join does not count.
const PRODUCT_JOIN_FIELDS: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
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
     (def main Int# (let! (x Int# (g 3)) (let! (y Int# (g2 3)) (prim add x y))))";

/// R1 (BUG-0344, FEAT-1055): the fields of a product join are evaluated
/// when every tail passes them evaluated by the judgment of a call
/// argument, as Core → MIR binds the join's parameters (part A), so `f`
/// keeps its facts. A lazily bound thunk in one tail, or a tail that is a
/// call (whose results the join does not take, even those the call's
/// facts give evaluated: `h`'s are), leaves `f2` without them.
#[test]
fn product_join_fields_are_evaluated() {
    let p = core(PRODUCT_JOIN_FIELDS);
    let (params, results) = cirka_core::ww::whnf_params_and_results(&p);
    assert_eq!(params["f"], vec![true, true], "{params:?}");
    assert_eq!(params["f2"], vec![false, false], "{params:?}");
    assert_eq!(results["h"], vec![true, true], "{results:?}");
    let m = lower::lower_program(&p).unwrap();
    assert!(!forces(&m, "f"), "{}", print_module(&m));
    assert!(forces(&m, "f2"), "{}", print_module(&m));
    // (3 + 3) + (3 + 3).
    assert_eq!(run_exit(&p), 12);
}

/// R3 and R4 (BUG-0344): after `let! b = x`, `x`; after `let! w = W p`
/// (a strict field), `p`; and a lambda bound by `let`: each is passed to a
/// function, and `main` passes `g` calls, so `g`'s parameters have no fact.
#[test]
fn forced_variables_and_let_lambdas_keep_the_fact() {
    let p = core(
        "(data Box () (B Int#))
         (data W () (W (! Box)))
         (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
         (def fb (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def fw (-> Box Int#) (lam ((a Box)) (case a (s Box) Int# ((B v) v))))
         (def fl (-> (-> Int# Int#) Int#) (lam ((h (-> Int# Int#))) (h 1)))
         (def g (-> Box Box Int# Int#)
           (lam ((x Box) (p Box) (n Int#))
             (let! (b Box x)
               (let! (w W (con W () p))
                 (let ((l (-> Int# Int#) (lam ((k Int#)) (prim add k n))))
                   (let! (r1 Int# (fb x))
                     (let! (r2 Int# (fw p))
                       (let! (r3 Int# (fl l))
                         (let! (s Int# (prim add r2 r3)) (prim add r1 s))))))))))
         (def main Int# (g (mk 1) (mk 2) 3))",
    );
    let joint = joint_params(&p);
    for f in ["fb", "fw", "fl"] {
        assert_eq!(joint[f], vec![true], "{f}: {joint:?}");
        assert_eq!(cirka_core::ww::whnf_params(&p)[f], vec![false], "{f}");
    }
    let m = lower::lower_program(&p).unwrap();
    for f in ["fb", "fw"] {
        assert!(!forces(&m, f), "{f}:\n{}", print_module(&m));
    }
    // `fl` forces what the closure returns, not the closure.
    assert!(!forces_var(&m, "fl", "h"), "{}", print_module(&m));
    // 1 + 2 + (1 + 3).
    assert_eq!(run_exit(&p), 7);
}

/// The worker of FEAT-1055 (`Prelude.foldl$f5$w$w`): `loop` reboxes its
/// accumulators `z1` and `z2` into the strict pair `z` that `N` returns;
/// the `C` branch passes them through a product join, or passes on a
/// cons of the scrutinized list (`let t = C x hs`, Reviewer 2's
/// counterexample).
const WORKER_WITH_PRODUCT_JOIN: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data L () (N) (C Int# (! L)))
     (data P () (MkP (! L) (! L)))
     (def len (-> L Int# Int#)
       (lam ((l L) (a Int#))
         (case l (s L) Int# ((N) a) ((C x r) (len r (prim add a 1))))))
     (def loop (-> L L L P)
       (lam ((hs L) (z1 L) (z2 L))
         (let ((z P (con MkP () z1 z2)))
           (case hs (s L) P
             ((N) z)
             ((C x rest)
               (case x (k Int#) P
                 (1 (let ((t L (con C () x hs))) (loop rest t z2)))
                 (_ (case (case x (k2 Int#) (UTup2 L L)
                            (0 (let! (t L (con C () x z1)) (con UTup2 (L L) t z2)))
                            (_ (let! (u L (con C () x z2)) (con UTup2 (L L) z1 u))))
                          (j (UTup2 L L)) P
                      ((UTup2 a b) (loop rest a b))))))))))
     (def main Int#
       (let! (l0 L (con N ()))
         (let! (l1 L (con C () 2 l0))
           (let! (l2 L (con C () 1 l1))
             (let! (l3 L (con C () 0 l2))
               (case (loop l3 l0 l0) (r P) Int#
                 ((MkP a b)
                   (let! (m Int# (len a 0)) (let! (q Int# (len b 0)) (prim add m q))))))))))";

/// FEAT-1055: with R1 (the join's fields) and R2 (the scrutinized list
/// in the sibling cons), every call of `loop` passes its accumulators
/// evaluated, so the rebox and the cons are values and the MIR makes no
/// thunk; before, the rebox was a thunk at every return through `N`. Also
/// after the Core optimizations, the guard agrees with the facts. The
/// count of thunks is that of the worker as written, before the Core
/// optimizations (which reshape it: CPR, float-in); the optimized program
/// is only lowered with the guard on and run. The thunks of the real
/// worker after the whole pipeline are counted by the IR gate's
/// `IRTHUNKFN` lines (10-testing.md §6.2).
#[test]
fn worker_with_product_join_builds_no_thunk() {
    let p = core(WORKER_WITH_PRODUCT_JOIN);
    assert_eq!(joint_params(&p)["loop"], vec![true, true, true]);
    let m = lower::lower_program(&p).unwrap();
    assert_eq!(mk_thunks(&m), 0, "{}", print_module(&m));
    // [1, 1, 2] and [2].
    assert_eq!(run_exit(&p), 4);
    let mut q = p.clone();
    cirka_core::opt::optimize(&mut q).unwrap();
    assert_eq!(run_exit(&q), 4);
}

/// The type of the letrec functions of [`letrec_in_join`].
const FN: &str = "(-> Int# Int#)";

/// A function of `m` that binds the letrec function `go`, forces it in
/// the tails of a product join, by a `case` (R2) or a `let!` (R3), and
/// passes it, or `y` bound lazily to it, in the join's boxed field; `rest`
/// takes the join apart into `f` and `n`. With `inside`, the letrec is
/// the join's scrutinee itself, which Core Lint does not allow (its tails
/// are bindings, cases and tuples, `cpr::tuple`), so the program is not
/// linted: a set of letrec binders filled while walking would miss it,
/// as `RetWalk` never walks a scrutinee.
fn letrec_in_join(name: &str, alias: bool, inside: bool, ret: &str, rest: &str) -> String {
    let tail = |n: u32| {
        if alias {
            format!("(let ((y {FN} go)) (con UTup2 ({FN} Int#) y {n}))")
        } else {
            format!("(con UTup2 ({FN} Int#) go {n})")
        }
    };
    let go = format!(
        "(letrec ((go {FN} (lam ((k Int#)) (case k (c Int#) Int# (0 7) (_ (go (prim sub k 1)))))))"
    );
    let join = format!(
        "(case m (d Int#) (UTup2 {FN} Int#)
           (0 (case go (g {FN}) (UTup2 {FN} Int#) (_ {})))
           (_ (let! (a {FN} go) {})))",
        tail(1),
        tail(2)
    );
    let body = if inside {
        format!("(case {go} {join}) (r (UTup2 {FN} Int#)) {ret} ((UTup2 f n) {rest}))")
    } else {
        format!("{go} (case {join} (r (UTup2 {FN} Int#)) {ret} ((UTup2 f n) {rest})))")
    };
    format!("(def {name} (-> Int# {ret}) (lam ((m Int#)) {body}))")
}

/// `take h n` applies `h` to 1 after `n` steps: recursive, not inlined.
fn take(name: &str) -> String {
    format!(
        "(def {name} (-> {FN} Int# Int#)
           (lam ((h {FN}) (n Int#))
             (case n (c Int#) Int# (0 (h 1)) (_ ({name} h (prim sub n 1))))))"
    )
}

/// Letrec binders are never counted evaluated by the joint rules (review
/// v2's blocker, review v3's third major): Core → MIR keeps `go` a known
/// function, and `let y = go` binds `y` as a value that may be a thunk,
/// so a fact through `go` would stop the guard at the call of `takeb`
/// (`check_param_fact`) or at the return of `gc` (`check_result_fact`).
/// (a) `go` in the join's field, passed to `takea`; (b) `y`, passed to
/// `takeb`; (c) `y`, returned by `gc` and passed to `takec`; (d) as (c)
/// with the letrec inside the join's scrutinee (not linted).
#[test]
fn letrec_lambda_in_a_join_tail_lowers_without_ice() {
    let tup = format!("(UTup2 {FN} Int#)");
    let ret = format!("(con UTup2 ({FN} Int#) f n)");
    let src = format!(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         {} {} {}
         {} {} {}
         (def main Int#
           (let! (x Int# (ga 1))
             (let! (y Int# (gb 1))
               (case (gc 1) (r {tup}) Int#
                 ((UTup2 h k)
                   (let! (z Int# (takec h k)) (let! (s Int# (prim add y z)) (prim add x s))))))))",
        take("takea"),
        take("takeb"),
        take("takec"),
        letrec_in_join("ga", false, false, "Int#", "(takea f n)"),
        letrec_in_join("gb", true, false, "Int#", "(takeb f n)"),
        letrec_in_join("gc", true, false, &tup, &ret),
    );
    let p = core(&src);
    let (params, results) = cirka_core::ww::whnf_params_and_results(&p);
    for f in ["takea", "takeb", "takec"] {
        assert!(!params[f][0], "{f}: {params:?}");
    }
    assert_eq!(results["gc"], vec![false, true], "{results:?}");
    lower::lower_program(&p).unwrap();
    assert_eq!(run_exit(&p), 21);
    let src = format!(
        "(data UTup2 (t0 t1) (UTup2 t0 t1))
         {}
         {}
         (def main Int# (case (gd 1) (r {tup}) Int# ((UTup2 h k) (taked h k))))",
        take("taked"),
        letrec_in_join("gd", true, true, &tup, &ret),
    );
    let p = cirka_core::parse_program(FileId(0), &src).unwrap();
    let (params, results) = cirka_core::ww::whnf_params_and_results(&p);
    assert!(!params["taked"][0], "{params:?}");
    assert_eq!(results["gd"], vec![false, true], "{results:?}");
    lower::lower_program(&p).unwrap();
}

/// A product join whose tails build strict conses of the static global
/// `nil` (the `let! f = g` of product_joins, substituted by the
/// simplifier), and `g` conses onto the join's field. `N` has a field so
/// that `nil` is a static constant: `cirka_core::value::static_globals`
/// takes only constructors with fields, and the joint analysis does not
/// count a global bound to `N` alone evaluated.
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

/// A static global in a join's tail is evaluated on both sides (review
/// v2's major): `cnt`'s parameters keep their facts, and `t = C n z1`,
/// whose strict field is the join's field, is built at once, no thunk.
/// Also after the Core optimizations, the guard agrees with the facts.
/// As in [`worker_with_product_join_builds_no_thunk`], the count of thunks
/// is that of the program as written, before the Core optimizations.
#[test]
fn static_global_join_tail_keeps_the_fact() {
    let p = core(STATIC_GLOBAL_JOIN_TAIL);
    assert_eq!(joint_params(&p)["cnt"], vec![true, true]);
    let m = lower::lower_program(&p).unwrap();
    assert_eq!(mk_thunks(&m), 0, "{}", print_module(&m));
    // [0] and [] (1), then [1, 1] and [] (2).
    assert_eq!(run_exit(&p), 3);
    let mut q = p.clone();
    cirka_core::opt::optimize(&mut q).unwrap();
    assert_eq!(run_exit(&q), 3);
}

/// An inner join in an outer join's tail, and a call taken apart there
/// (`g1`); an inner join and a tail that is a call (`g2`).
const NESTED_PRODUCT_JOIN: &str = "(data UTup2 (t0 t1) (UTup2 t0 t1))
     (data Box () (B Int#))
     (def mk (-> Int# Box) (lam ((i Int#)) (con B () i)))
     (def h (-> Int# (UTup2 Box Box))
       (lam ((i Int#)) (let! (a Box (mk i)) (con UTup2 (Box Box) a (con B () i)))))
     (def f1 (-> Box Box Int#)
       (lam ((a Box) (c Box))
         (case a (s Box) Int# ((B v) (case c (t Box) Int# ((B w) (prim add v w)))))))
     (def f2 (-> Box Box Int#)
       (lam ((a Box) (c Box))
         (case a (s Box) Int# ((B v) (case c (t Box) Int# ((B w) (prim add v w)))))))
     (def g1 (-> Int# Int# Int#)
       (lam ((d Int#) (e Int#))
         (case (case d (k Int#) (UTup2 Box Box)
                 (0 INNER)
                 (1 (case (h e) (r3 (UTup2 Box Box)) (UTup2 Box Box)
                      ((UTup2 u v) (con UTup2 (Box Box) u v))))
                 (_ (let! (y3 Box (mk 4)) (con UTup2 (Box Box) y3 y3))))
               (r (UTup2 Box Box)) Int#
           ((UTup2 a b) (f1 a b)))))
     (def g2 (-> Int# Int# Int#)
       (lam ((d Int#) (e Int#))
         (case (case d (k Int#) (UTup2 Box Box) (0 INNER) (_ (h e)))
               (r (UTup2 Box Box)) Int#
           ((UTup2 a b) (f2 a b)))))
     (def main Int# (let! (x Int# (g1 0 0)) (let! (y Int# (g2 1 1)) (prim add x y))))";

/// The inner join of [`NESTED_PRODUCT_JOIN`]: its tails pass `let!`
/// variables and a value.
const INNER_JOIN: &str = "(case (case e (k2 Int#) (UTup2 Box Box)
                (0 (let! (y1 Box (mk 1)) (con UTup2 (Box Box) y1 (con B () 2))))
                (_ (let! (y2 Box (mk 2)) (let! (c2 Box (mk 3)) (con UTup2 (Box Box) y2 c2)))))
              (r2 (UTup2 Box Box)) (UTup2 Box Box)
          ((UTup2 p q) (con UTup2 (Box Box) p q)))";

/// R1 on nested tuples (review v2's minor): a tail of the outer join that
/// takes an inner join apart passes its fields evaluated when the inner
/// join's tails do, one that takes a call apart when the call's result
/// facts say so, as Core → MIR binds them, so `f1` keeps its facts. A
/// tail that is a call gives the outer join none of its boxed results
/// (`join_into` takes no result facts there), so `f2` has none, though
/// `h`'s results are evaluated.
#[test]
fn nested_product_join_matches_mir() {
    let p = core(&NESTED_PRODUCT_JOIN.replace("INNER", INNER_JOIN));
    let (params, results) = cirka_core::ww::whnf_params_and_results(&p);
    assert_eq!(params["f1"], vec![true, true], "{params:?}");
    assert_eq!(params["f2"], vec![false, false], "{params:?}");
    assert_eq!(results["h"], vec![true, true], "{results:?}");
    let m = lower::lower_program(&p).unwrap();
    assert!(!forces(&m, "f1"), "{}", print_module(&m));
    assert!(forces(&m, "f2"), "{}", print_module(&m));
    // 1 + 2, then 1 + 1.
    assert_eq!(run_exit(&p), 5);
}

/// The program of cirka-core's `opened_lazy_constructors_lose_seeds_counted_not_fatal`
/// with the body `body` of `g`: `x = W y` bound lazily (`y` may be a
/// thunk), mentioned in a call of `h`, forced, and passed to `f`, whose
/// parameter is seeded at first and whose seed is lost.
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

/// A lost seed is no error of the lowering (BUG-0344): after the Core
/// optimizations, the thunk `x` that `force_fields` left bound is passed
/// to `f`, whose fact is then false, so Core → MIR forces it where it
/// needs its value, and the guard (on in every build) agrees with every
/// fact. The four shapes: a `case`, a `let!`, a `let!` of a cast, and an
/// alias out of case-of-known-constructor.
#[test]
fn opened_lazy_constructors_lose_seeds_counted_not_fatal() {
    let bodies = [
        "(let ((x W (con W () y)))
           (case (h x) (r Int#) R (_ (case x (s W) R (_ (f x n))))))",
        "(let ((x W (con W () y)))
           (case (h x) (r Int#) R (_ (let! (b W x) (f b n)))))",
        "(let ((w Any (cast (con W () y) Any)))
           (case (h (cast w W)) (r Int#) R (_ (let! (b W (cast w W)) (f b n)))))",
        "(let ((x W (con W () y)))
           (let ((t T (con MkT () x)))
             (case (h x) (r Int#) R
               (_ (case t (s T) R ((MkT a) (case a (sa W) R (_ (f a n)))))))))",
    ];
    for body in bodies {
        let p = core(&opened_lazy_constructor(body));
        lower::lower_program(&p).unwrap_or_else(|errs| panic!("{body}: {errs:?}"));
        let mut q = p.clone();
        cirka_core::opt::optimize(&mut q).unwrap();
        lower::lower_program(&q).unwrap_or_else(|errs| panic!("{body}: {errs:?}"));
    }
}
