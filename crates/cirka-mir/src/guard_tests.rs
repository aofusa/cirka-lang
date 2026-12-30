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
