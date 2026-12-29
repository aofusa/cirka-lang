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
/// programs here).
fn forces(m: &Module, f: &str) -> bool {
    crate::print::print_function(m, m.func(f).unwrap()).contains("force ")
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
