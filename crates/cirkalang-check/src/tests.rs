use crate::{Checked, Contracts, check, check_with, check_without_solver, insert_checks};
use cirka_diagnostics::SourceMap;
use cirkalang_elab::tt::{Global, Mult, Program, Term};
use cirkalang_resolve::{MemLoader, Options, Syntax, resolve_program};
use std::collections::{HashMap, HashSet};

const PRELUDE: &str = r#"module Prelude

infixl 6 +, -
infixr 5 ::

prim Int : Type
prim String : Type
prim IO : Type -> Type

data Bool = False | True
data Unit = MkUnit
data Nat = Z | S Nat
data List a = Nil | a :: List a

prim primAddInt : Int -> Int -> Int
prim primSubInt : Int -> Int -> Int
prim primLeInt : Int -> Int -> Bool
prim panic : {a : LType} -> String -> a
prim subsetOf : (a : Type) -> (a -> Bool) -> Type
prim primRefine : {a : Type} -> (0 p : a -> Bool) -> (0 site : Int) -> a -> a
prim primCoerce : {a : Type} -> {b : Type} -> (0 w : a -> b) -> a -> b

(+) : Int -> Int -> Int
x + y = primAddInt x y

(-) : Int -> Int -> Int
x - y = primSubInt x y

checkContract : (p : a -> Bool) -> String -> a -> a
checkContract p msg x = if p x then x else panic msg
"#;

/// The options of resolving the programs of these tests, which are in the
/// legacy syntax as the test Prelude is: chosen, not left to the default
/// syntax (FEAT-0307).
fn legacy() -> Options {
    Options {
        syntax: Syntax::Legacy,
        ..Default::default()
    }
}

/// The codes of the totality errors of `src`.
fn totality(src: &str) -> Vec<String> {
    checked(src, &[], &HashSet::new())
}

/// The elaborated program of `src` (with the test Prelude) and its checks
/// with `--contracts=<mode>`.
fn checked_in(src: &str, mode: Contracts) -> (Program, Checked) {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), PRELUDE.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let mut loader = MemLoader(files);
    let rp = resolve_program(&mut sm, id, src, &mut loader, &legacy())
        .unwrap_or_else(|e| panic!("{:?}", e.iter().map(|d| &d.message).collect::<Vec<_>>()));
    let el = cirkalang_elab::elaborate(&rp);
    let Some(prog) = el.program else {
        panic!(
            "elaboration failed: {:?}",
            el.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    };
    let checked = check_with(&rp, &prog, None, mode, &HashSet::new());
    (prog, checked)
}

fn messages(c: &Checked) -> Vec<String> {
    c.diags
        .iter()
        .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
        .collect()
}

/// The diagnostics of `src` whose imports `modules` are given, without
/// checking the obligations of the modules in `verified`.
fn checked(src: &str, modules: &[(&str, &str)], verified: &HashSet<String>) -> Vec<String> {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), PRELUDE.into());
    for (name, text) in modules {
        files.insert(name.to_string(), text.to_string());
    }
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let mut loader = MemLoader(files);
    let rp = match resolve_program(&mut sm, id, src, &mut loader, &legacy()) {
        Ok(p) => p,
        Err(e) => panic!(
            "resolve errors: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        ),
    };
    let el = cirkalang_elab::elaborate(&rp);
    let Some(prog) = el.program else {
        panic!(
            "elaboration failed: {:?}",
            el.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    };
    let diags = if verified.is_empty() {
        check(&rp, &prog, None)
    } else {
        check_with(&rp, &prog, None, Contracts::Verify, verified).diags
    };
    diags
        .iter()
        .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
        .collect()
}

/// A trusted `total` (spec-v0.0.5.md §4.2) is assumed: the body of `spin`
/// is not looked at, and functions using it are total.
#[test]
fn trusted_totality_is_assumed() {
    let src = |trusted: &str| {
        format!(
            "module Main\n\
             {trusted}total\n\
             spin : Nat -> Nat\n\
             spin n = spin n\n\
             total\n\
             next : Nat -> Nat\n\
             next n = S (spin n)\n"
        )
    };
    let e = totality(&src("trusted "));
    assert!(e.is_empty(), "{e:?}");
    let e = totality(&src(""));
    assert_eq!(
        e,
        vec![
            "E0502: cannot show that `spin` terminates",
            "E0504: `next` is declared `total` but is not total"
        ]
    );
}

/// The obligations of the libraries are verified by their own tests
/// (spec-v0.0.5.md §4.3): those of a module given as verified are not
/// checked.
#[test]
fn obligations_of_verified_modules_are_not_checked() {
    let lib = "module Lib\n\
               small : {x : Int | primLeInt x 3} -> Int\n\
               small x = x\n\
               five : Int\n\
               five = small 5\n";
    let main = "module Main\nimport Lib\nsix : Int\nsix = five + 1\n";
    let e = checked(main, &[("Lib", lib)], &HashSet::new());
    assert!(e.iter().any(|d| d.starts_with("E0501")), "{e:?}");
    let e = checked(main, &[("Lib", lib)], &HashSet::from(["Lib".to_string()]));
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn structural_recursion_is_total() {
    let e = totality(
        "module Main\n\
         total\n\
         ack : Nat -> Nat -> Nat\n\
         ack Z n = S n\n\
         ack (S m) Z = ack m (S Z)\n\
         ack (S m) (S n) = ack m (ack (S m) n)\n\
         total\n\
         len : List a -> Int\n\
         len [] = 0\n\
         len (_ :: xs) = 1 + len xs\n",
    );
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn permuted_arguments_terminate() {
    // p (S x) y = p y x: the size-change graphs compose to a decrease.
    let e = totality(
        "module Main\n\
         total\n\
         p : Nat -> Nat -> Nat\n\
         p Z y = y\n\
         p (S x) y = p y x\n",
    );
    assert!(e.is_empty(), "{e:?}");
}

/// A match on a tuple of variables is compiled like clauses (FEAT-0305,
/// 12-cirkalang.md §9.1): the size-change principle sees the variables
/// taken apart, also when the recursive call permutes them.
#[test]
fn tuple_matches_terminate() {
    let e = totality(
        "module Main\n\
         total\n\
         zip2 : List Int -> List Int -> List Int\n\
         zip2 xs ys = case (xs, ys) of\n  \
         (x :: xt, y :: yt) => (x + y) :: zip2 xt yt\n  \
         _ => Nil\n\
         total\n\
         down3 : Nat -> Nat -> Nat -> Nat\n\
         down3 a b c = case (a, b, c) of\n  \
         (S x, S y, S z) => down3 x y z\n  \
         _ => Z\n\
         total\n\
         swapDown : Nat -> Nat -> Nat\n\
         swapDown a b = case (a, b) of\n  \
         (S x, y) => swapDown y x\n  \
         (Z, _) => Z\n",
    );
    assert!(e.is_empty(), "{e:?}");
}

/// A tuple match whose recursive call takes nothing apart still loops.
#[test]
fn tuple_matches_that_loop_are_rejected() {
    let e = totality(
        "module Main\n\
         total\n\
         spin : List Int -> List Int -> Int\n\
         spin xs ys = case (xs, ys) of\n  \
         (Nil, _) => 0\n  \
         _ => spin xs ys\n",
    );
    assert_eq!(e, vec!["E0502: cannot show that `spin` terminates"]);
}

#[test]
fn mutual_recursion_terminates() {
    let e = totality(
        "module Main\n\
         total\n\
         even : Nat -> Bool\n\
         even Z = True\n\
         even (S n) = odd n\n\
         odd : Nat -> Bool\n\
         odd Z = False\n\
         odd (S n) = even n\n",
    );
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn non_terminating_functions_are_rejected() {
    let e = totality(
        "module Main\n\
         total\n\
         f : Nat -> Nat\n\
         f n = f n\n",
    );
    assert_eq!(e, vec!["E0502: cannot show that `f` terminates"]);
    let e = totality(
        "module Main\n\
         total\n\
         g : Nat -> Nat -> Nat\n\
         g Z y = y\n\
         g (S x) y = g (S y) x\n",
    );
    assert_eq!(e, vec!["E0502: cannot show that `g` terminates"]);
}

#[test]
fn total_functions_only_use_total_functions() {
    let e = totality(
        "module Main\n\
         partial\n\
         pred : Nat -> Nat\n\
         pred (S n) = n\n\
         total\n\
         two : Nat -> Nat\n\
         two n = pred (pred n)\n",
    );
    assert_eq!(e, vec!["E0504: `two` is declared `total` but is not total"]);
    let e = totality(
        "module Main\n\
         total\n\
         boom : Nat -> Nat\n\
         boom n = panic \"no\"\n",
    );
    assert_eq!(
        e,
        vec!["E0504: `boom` is declared `total` but is not total"]
    );
}

#[test]
fn covering_functions_are_not_checked() {
    let e = totality(
        "module Main\n\
         f : Nat -> Nat\n\
         f n = f n\n\
         covering\n\
         g : Nat -> Nat\n\
         g n = g n\n",
    );
    assert!(e.is_empty(), "{e:?}");
}

#[test]
fn non_positive_types_are_not_total() {
    let e = totality(
        "module Main\n\
         data Bad = MkBad (Bad -> Int)\n\
         total\n\
         app : Bad -> Int\n\
         app (MkBad f) = f (MkBad f)\n",
    );
    assert_eq!(e, vec!["E0504: `app` is declared `total` but is not total"]);
}

#[test]
fn functions_in_types_must_be_total() {
    let e = totality(
        "module Main\n\
         data T (n : Nat) = MkT\n\
         bad : Nat -> Nat\n\
         bad n = bad n\n\
         use : T (bad Z) -> Int\n\
         use _ = 0\n",
    );
    assert_eq!(e, vec!["E0505: `bad` is used in a type but is not total"]);
}

#[test]
fn int_recursion_needs_z3() {
    // With Z3, the decreasing `Int` parameter is found automatically.
    if cirka_smt::Solver::from_env().is_none() {
        eprintln!("z3 not found: skipped");
        return;
    }
    let e = totality(
        "module Main\n\
         total\n\
         down : Int -> Int\n\
         down n = case primLeInt n 0 of\n  True => 0\n  False => down (n - 1)\n",
    );
    assert!(e.is_empty(), "{e:?}");
    let e = totality(
        "module Main\n\
         total\n\
         up : Int -> Int\n\
         up n = case primLeInt n 0 of\n  True => 0\n  False => up (n + 1)\n",
    );
    assert_eq!(e, vec!["E0502: cannot show that `up` terminates"]);
}

/// The body of the definition `name`, without its leading lambdas.
fn body_of<'a>(prog: &'a Program, name: &str) -> &'a Term {
    let i = prog
        .names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no `{name}`"));
    let Global::Def { body: Some(b), .. } = &prog.globals[i] else {
        panic!("`{name}` has no body");
    };
    let mut t = b;
    while let Term::Lam(_, _, _, _, b) = t {
        t = b;
    }
    t
}

fn mentions_global(prog: &Program, t: &Term, name: &str) -> bool {
    match t {
        Term::Global(g) => prog.name(*g) == name,
        Term::App(f, a, _) => mentions_global(prog, f, name) || mentions_global(prog, a, name),
        Term::Lam(_, _, _, _, b) => mentions_global(prog, b, name),
        Term::Let(_, _, _, v, b) => {
            mentions_global(prog, v, name) || mentions_global(prog, b, name)
        }
        _ => false,
    }
}

/// A precondition (FEAT-0305, `requires` in the v2 syntax): an erased
/// implicit parameter of type `{u : () | p}` is not inferred. Each
/// application that reaches it proves `p`, here by evaluation: a full
/// call, a partial application and the use of a function without
/// parameters. Before, such an argument could not be inferred (E1210).
#[test]
fn preconditions_are_proved_where_functions_are_applied() {
    let src = "module Main\n\
               clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
               clamp lo hi x = x\n\
               ok : Int\n\
               ok = clamp 1 5 3\n\
               bad : Int\n\
               bad = clamp 5 1 3\n\
               pbad : Int -> Int\n\
               pbad = clamp 5 1\n\
               limit : {0 r : {u : () | primLeInt 2 1}} -> Int\n\
               limit = 3\n\
               use : Int\n\
               use = limit\n";
    let (_, c) = checked_in(src, Contracts::Verify);
    assert_eq!(
        messages(&c),
        vec![
            "E0501: the precondition of `Main.clamp` does not hold: `5 <= 1`",
            "E0501: the precondition of `Main.clamp` does not hold: `5 <= 1`",
            "E0501: the precondition of `Main.limit` does not hold: `2 <= 1`",
        ]
    );
    // Also with `check`: they evaluate to `False`.
    let (_, c) = checked_in(src, Contracts::Check);
    assert_eq!(c.diags.len(), 3, "{:?}", messages(&c));
    assert!(c.unproved.is_empty());
    // A function under the same precondition proves it from its own
    // (with Z3: the body assumes its preconditions).
    let (_, c) = checked_in(
        "module Main\n\
         clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
         clamp lo hi x = x\n\
         good : (a : Int) -> (b : Int) -> {0 r : {u : () | primLeInt a b}} -> Int\n\
         good a b = clamp a b 0\n",
        Contracts::Verify,
    );
    if cirka_smt::Solver::from_env().is_some() {
        assert!(c.diags.is_empty(), "{:?}", messages(&c));
    } else {
        assert_eq!(
            messages(&c),
            ["E0501: cannot verify the precondition of `Main.clamp`: `a <= b`"]
        );
    }
}

/// With `--contracts=check`, a precondition that is not proved is
/// checked before the application (FEAT-0305): the proof is an erased
/// argument, which lowering drops, so the check is a strict `let` around
/// the application, not in place.
#[test]
fn unproved_preconditions_are_checked_before_the_application() {
    let src = "module Main\n\
               clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
               clamp lo hi x = x\n\
               use : (a : Int) -> (b : Int) -> Int\n\
               use a b = clamp a b 3\n";
    let (mut prog, c) = checked_in(src, Contracts::Check);
    assert_eq!(
        messages(&c),
        vec![if cirka_smt::Solver::from_env().is_some() {
            "W0507: checked at run time: cannot prove the precondition of `Main.clamp`: `a <= b`"
        } else {
            "W0507: checked at run time: cannot verify the precondition of `Main.clamp`: `a <= b`"
        }]
    );
    assert_eq!(c.unproved.len(), 1);
    assert_eq!(
        c.unproved[0].1,
        "contract violated in `Main.use`: precondition of `Main.clamp`: a <= b"
    );
    insert_checks(&mut prog, &c.unproved);
    let Term::Let(x, Mult::Many, _, v, b) = body_of(&prog, "Main.use") else {
        panic!("not checked before the application")
    };
    assert_eq!(x.as_ref(), "pre$");
    assert!(mentions_global(&prog, v, "Prelude.checkContract"));
    assert!(mentions_global(&prog, b, "Main.clamp"));
    assert!(!mentions_global(&prog, b, "Prelude.checkContract"));
    assert!(!mentions_global(&prog, b, "Prelude.primRefine"));
}

/// With `--contracts=check`, a refinement of an erased argument of an
/// application that is not proved is checked before the application, as
/// a precondition is (BUG-0075): lowering drops the argument, so the
/// check is a strict `let` around the application. Before, W0507 said
/// that it was checked at run time, but the check was dropped with the
/// argument. Its value and its predicate are then code, which cannot use
/// an erased variable; a check that never runs where it is (on a value
/// inside an erased argument, in an erased `let`, in a type) cannot be
/// done at run time: E0501, never W0507.
#[test]
fn unproved_erased_arguments_are_checked_before_the_application() {
    let src = "module Main\n\
               half : (0 n : {k : Int | primLeInt 1 k}) -> (x : Int) -> Int\n\
               half n x = x\n\
               use : (a : Int) -> Int\n\
               use a = half a 3\n";
    let (mut prog, c) = checked_in(src, Contracts::Check);
    let ms = messages(&c);
    assert_eq!(ms.len(), 1, "{ms:?}");
    assert!(
        ms[0].starts_with("W0507: checked at run time: cannot")
            && ms[0].ends_with("the refinement `1 <= a`"),
        "{ms:?}"
    );
    assert_eq!(c.unproved.len(), 1);
    assert_eq!(c.unproved[0].1, "contract violated in `Main.use`: 1 <= a");
    insert_checks(&mut prog, &c.unproved);
    let Term::Let(x, Mult::Many, _, v, b) = body_of(&prog, "Main.use") else {
        panic!("not checked before the application")
    };
    assert_eq!(x.as_ref(), "pre$");
    assert!(mentions_global(&prog, v, "Prelude.checkContract"));
    assert!(mentions_global(&prog, b, "Main.half"));
    assert!(!mentions_global(&prog, b, "Prelude.checkContract"));
    assert!(!mentions_global(&prog, b, "Prelude.primRefine"));
    let (_, c) = checked_in(
        "module Main\n\
         half : (0 n : {k : Int | primLeInt 1 k}) -> (x : Int) -> Int\n\
         half n x = x\n\
         useE : (0 m : Int) -> Int -> Int\n\
         useE m a = half m a\n\
         pickR : (0 n : Int) -> (0 x : {k : Int | primLeInt n k}) -> Int -> Int\n\
         pickR n x y = y\n\
         useP : (0 m : Int) -> Int -> Int\n\
         useP m a = pickR m a a\n\
         branch : Bool -> Int -> Int\n\
         branch c a = half (if c then a else 1) 3\n\
         useL : Int -> Int\n\
         useL a = let 0 y : {k : Int | primLeInt 1 k} = a in a\n",
        Contracts::Check,
    );
    assert_eq!(
        messages(&c),
        vec![
            "E0501: the refinement `1 <= m` cannot be checked at run time: it uses the erased `m`",
            "E0501: the refinement `m <= a` cannot be checked at run time: it uses the erased `m`",
            "E0501: the refinement `1 <= a` cannot be checked at run time: the value is erased",
            "E0501: the refinement `1 <= a` cannot be checked at run time: the value is erased",
        ]
    );
    assert!(c.unproved.is_empty());
}

/// A run-time check is code: a predicate that uses an erased variable at
/// run time cannot become one (E0501, before: an internal error of
/// lowering). A variable used only where it is erased (an erased argument
/// of a function in the predicate) can.
#[test]
fn checks_cannot_use_erased_variables() {
    let (_, c) = checked_in(
        "module Main\n\
         pick : (0 n : Int) -> {0 r : {u : () | primLeInt 1 n}} -> (x : Int) -> Int\n\
         pick n x = x\n\
         use : (0 m : Int) -> Int -> Int\n\
         use m a = pick m a\n\
         pickR : (0 n : Int) -> {x : Int | primLeInt n x} -> Int\n\
         pickR n x = x\n\
         useR : (0 m : Int) -> Int -> Int\n\
         useR m a = pickR m a\n",
        Contracts::Check,
    );
    assert_eq!(
        messages(&c),
        vec![
            "E0501: the precondition of `Main.pick` cannot be checked at run time: it uses the erased `m`",
            "E0501: the refinement `m <= a` cannot be checked at run time: it uses the erased `m`",
        ]
    );
    assert!(c.unproved.is_empty());
    let (_, c) = checked_in(
        "module Main\n\
         first : (0 n : Int) -> Int -> Int\n\
         first n x = x\n\
         pick : (0 n : Int) -> (k : Int) -> {0 r : {u : () | primLeInt 1 (first n k)}} -> Int\n\
         pick n k = k\n\
         use : (0 m : Int) -> Int -> Int\n\
         use m a = pick m a\n",
        Contracts::Check,
    );
    assert_eq!(c.unproved.len(), 1, "{:?}", messages(&c));
    assert!(messages(&c)[0].starts_with("W0507"), "{:?}", messages(&c));
}

/// A check in a method that uses an erased variable of its `impl` at run
/// time (E0501): when the variable holds a value, the help tells how to
/// declare it in the `impl` to pass it at run time (open item 19 of
/// 12-cirkalang.md §9.1, `Program::impl_var_decls`). For an erased
/// parameter of a function, the help stays as it was.
#[test]
fn checks_on_erased_impl_variables_tell_how_to_pass_them() {
    let (_, c) = checked_in(
        "module Main\n\
         data Tagged (n : Int) (a : Type) = MkTagged a\n\
         trait Width a where\n  width : a -> Int\n\
         firstOf : {n : Int} -> {0 r : {u : () | primLeInt 1 n}} -> Tagged n Unit -> Int\n\
         firstOf t = 1\n\
         impl Width (Tagged n Unit) where\n  width t = firstOf t\n\
         g : (0 m : Int) -> Tagged m Unit -> Int\n\
         g m t = firstOf t\n",
        Contracts::Check,
    );
    assert_eq!(c.diags.len(), 2, "{:?}", messages(&c));
    let help = |x: &str| {
        let d = c
            .diags
            .iter()
            .find(|d| d.message.ends_with(&format!("it uses the erased `{x}`")))
            .unwrap_or_else(|| panic!("{x}: {:?}", messages(&c)));
        assert_eq!(d.code.as_deref(), Some("E0501"));
        d.help.clone()
    };
    assert_eq!(
        help("n"),
        [
            "prove it (with a condition `if` or `requires`), or pass `n` at run time: declare it \
             in the `impl` (`impl {n : Int} -> …`)"
        ]
    );
    assert_eq!(
        help("m"),
        [
            "prove it (with a condition `if` or `requires`), or compute what it uses at run time: \
             an erased variable does not exist then"
        ]
    );
}

/// Lowering runs the first branch of a match on an erased value
/// (`erased_case`): a check may take an erased value apart with one
/// branch, but not choose a branch by it (E0501; before, the check tested
/// the first branch alone, whatever the value). A branch and a default
/// are two branches too.
#[test]
fn checks_cannot_choose_branches_by_erased_values() {
    let (_, c) = checked_in(
        "module Main\n\
         pick : (0 s : Bool) -> (x : Int) -> {0 r : {u : () | if s then primLeInt 1 x else True}} -> Int\n\
         pick s x = x\n\
         use : (0 m : Bool) -> Int -> Int\n\
         use m a = pick m a\n\
         lit : (0 n : Int) -> (x : Int) -> {0 r : {u : () | case n of { 0 => True; _ => primLeInt 1 x }}} -> Int\n\
         lit n x = x\n\
         useLit : (0 k : Int) -> Int -> Int\n\
         useLit k a = lit k a\n\
         pickR : (0 s : Bool) -> {x : Int | if s then primLeInt 1 x else True} -> Int\n\
         pickR s x = x\n\
         useR : (0 m : Bool) -> Int -> Int\n\
         useR m a = pickR m a\n",
        Contracts::Check,
    );
    assert_eq!(
        messages(&c),
        vec![
            "E0501: the precondition of `Main.pick` cannot be checked at run time: it uses the erased `m`",
            "E0501: the precondition of `Main.lit` cannot be checked at run time: it uses the erased `k`",
            "E0501: the refinement `if m then 1 <= a else True` cannot be checked at run time: it uses the erased `m`",
        ]
    );
    assert!(c.unproved.is_empty());
    // One branch, whose field is not used: checked at run time.
    let (_, c) = checked_in(
        "module Main\n\
         one : (0 w : Unit) -> (x : Int) -> {0 r : {u : () | case w of { MkUnit => primLeInt 1 x }}} -> Int\n\
         one w x = x\n\
         use : (0 v : Unit) -> Int -> Int\n\
         use v a = one v a\n",
        Contracts::Check,
    );
    assert_eq!(c.unproved.len(), 1, "{:?}", messages(&c));
    assert!(messages(&c)[0].starts_with("W0507"), "{:?}", messages(&c));
}

/// How many times `t` uses the global `name`.
fn count_global(prog: &Program, t: &Term, name: &str) -> usize {
    let go = |t: &Term| count_global(prog, t, name);
    match t {
        Term::Global(g) => usize::from(prog.name(*g) == name),
        Term::App(f, a, _) => go(f) + go(a),
        Term::Lam(_, _, _, _, b) => go(b),
        Term::Let(_, _, _, v, b) => go(v) + go(b),
        Term::Case(c) => {
            go(&c.scrut)
                + c.alts
                    .iter()
                    .map(|a| match a {
                        cirkalang_elab::tt::Alt::Con { body, .. }
                        | cirkalang_elab::tt::Alt::Lit { body, .. } => go(body),
                    })
                    .sum::<usize>()
                + c.default.as_ref().map_or(0, go)
        }
        _ => 0,
    }
}

/// A mark in the predicate of another (the precondition of `g`, which
/// the precondition of `f` uses) is checked at run time only where that
/// predicate is, and decided there: its site is made where the predicate
/// is written and shared by its uses. Here the check of `f`'s
/// precondition in `caller` would run `g`'s on the erased `j`: E0501
/// (before, the site was taken as erased, and lowering failed with an
/// internal error).
#[test]
fn checks_in_predicates_are_decided_where_they_run() {
    let (_, c) = checked_in(
        "module Main\n\
         g : (0 k : Int) -> {0 r : {u : () | primLeInt 1 k}} -> (x : Int) -> Int\n\
         g k x = x\n\
         f : (0 m : Int) -> (x : Int) -> {0 r : {u : () | primLeInt 1 (g m x)}} -> Int\n\
         f m x = x\n\
         caller : (0 j : Int) -> Int -> Int\n\
         caller j a = f j a\n",
        Contracts::Check,
    );
    let ms = messages(&c);
    assert_eq!(ms.len(), 2, "{ms:?}");
    assert!(
        ms[0].starts_with("W0507: checked at run time: cannot")
            && ms[0].contains("the precondition of `Main.f`"),
        "{ms:?}"
    );
    assert_eq!(
        ms[1],
        "E0501: the precondition of `Main.g` cannot be checked at run time: it uses the erased `j`"
    );
    // Shown where the check would run.
    let labels: Vec<&str> = c.diags[1]
        .labels
        .iter()
        .map(|l| l.message.as_str())
        .collect();
    assert_eq!(
        labels,
        ["in `Main.f`", "it would be checked here, in `Main.caller`"]
    );
    // The same predicate in two places: `g 5`'s precondition holds in
    // `c1`, where only `f`'s is checked; `g a`'s is not proved in `c2`,
    // where both are, with the message of `c2`. `f`'s is not proved in
    // `c1` with or without Z3: neither evaluation nor Z3 knows
    // `primAndInt` (Z3 proved `1 <= primDivInt (g 5) 1`, unfolding `g`).
    let src = "module Main\n\
               prim primAndInt : Int -> Int -> Int\n\
               g : (x : Int) -> {0 r : {u : () | primLeInt 1 x}} -> Int\n\
               g x = x\n\
               f : (x : Int) -> {0 r : {u : () | primLeInt 1 (primAndInt (g x) 1)}} -> Int\n\
               f x = x\n\
               c1 : Int\n\
               c1 = f 5\n\
               c2 : Int -> Int\n\
               c2 a = f a\n";
    let (mut prog, c) = checked_in(src, Contracts::Check);
    assert_eq!(c.unproved.len(), 3, "{:?}", messages(&c));
    assert!(
        c.unproved
            .iter()
            .any(|(_, m)| m == "contract violated in `Main.c2`: precondition of `Main.g`: 1 <= a"),
        "{:?}",
        c.unproved
    );
    insert_checks(&mut prog, &c.unproved);
    let chk = "Prelude.checkContract";
    assert_eq!(count_global(&prog, body_of(&prog, "Main.c1"), chk), 1);
    assert_eq!(count_global(&prog, body_of(&prog, "Main.c2"), chk), 2);
}

/// A precondition of a function that is not applied by its name (the
/// result of `ident`, a local) is named by its predicate (FEAT-0305;
/// before, after the head of the application: `Main.ident`, or the
/// printed term).
#[test]
fn preconditions_of_unnamed_functions_are_named_by_their_predicates() {
    let (_, c) = checked_in(
        "module Main\n\
         clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
         clamp lo hi x = x\n\
         ident : a -> a\n\
         ident x = x\n\
         bad : Int\n\
         bad = ident clamp 5 1 3\n\
         open : Int -> Int\n\
         open a = let f = clamp in f a 5 3\n",
        Contracts::Check,
    );
    let ms = messages(&c);
    assert_eq!(ms.len(), 2, "{ms:?}");
    assert_eq!(ms[0], "E0501: the precondition `5 <= 1` does not hold");
    assert!(
        ms[1].starts_with("W0507: checked at run time: cannot")
            && ms[1].ends_with(" the precondition `a <= 5`"),
        "{ms:?}"
    );
    let msgs: Vec<&str> = c.unproved.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(
        msgs,
        ["contract violated in `Main.open`: precondition: a <= 5"]
    );
}

/// A function value used at a type whose parameter does not have its
/// refinement (BUG-0074): `mapL (safeDiv 10) xs` with `xs : List Int`
/// gives any `Int` to `safeDiv 10`. The refinement is an obligation of the
/// use, about the parameter of `safeDiv`. With `--contracts=check`, it is
/// checked in the wrapper of the value, which then runs (`let coerced$ =
/// safeDiv 10 in \d => coerced$ (checkContract … d)`); a coercion whose
/// refinement is proved leaves the value as it is.
#[test]
fn coerced_refinements_are_obligations() {
    let src = "module Main\n\
               mapL : (a -> b) -> List a -> List b\n\
               mapL f Nil = Nil\n\
               mapL f (x :: xs) = f x :: mapL f xs\n\
               safeDiv : (n : Int) -> {d : Int | primLeInt 1 d} -> Int\n\
               safeDiv n d = n + d\n\
               divAll : List Int -> List Int\n\
               divAll xs = mapL (safeDiv 10) xs\n\
               always : (n : Int) -> {d : Int | primLeInt 1 2} -> Int\n\
               always n d = n + d\n\
               fine : List Int -> List Int\n\
               fine xs = mapL (always 10) xs\n";
    let (_, c) = checked_in(src, Contracts::Verify);
    let verb = if cirka_smt::Solver::from_env().is_some() {
        "prove"
    } else {
        "verify"
    };
    assert_eq!(
        messages(&c),
        [format!(
            "E0501: cannot {verb} the refinement of the parameter `d` of `Main.safeDiv`: `1 <= d`"
        )]
    );
    assert!(
        c.diags[0].notes.iter().any(|n| n
            == "it is used as a value of type `Int -> Int`, whose parameter does not have this \
                refinement"),
        "{:?}",
        c.diags[0]
    );
    let (mut prog, c) = checked_in(src, Contracts::Check);
    assert_eq!(
        messages(&c),
        [format!(
            "W0507: checked at run time: cannot {verb} the refinement of the parameter `d` of \
             `Main.safeDiv`: `1 <= d`"
        )]
    );
    assert_eq!(
        c.unproved
            .iter()
            .map(|(_, m)| m.as_str())
            .collect::<Vec<_>>(),
        ["contract violated in `Main.divAll`: parameter `d` of `Main.safeDiv`: 1 <= d"]
    );
    insert_checks(&mut prog, &c.unproved);
    let div_all = body_of(&prog, "Main.divAll");
    assert!(mentions_global(&prog, div_all, "Prelude.checkContract"));
    assert!(!mentions_global(&prog, div_all, "Prelude.primCoerce"));
    let fine = body_of(&prog, "Main.fine");
    assert!(!mentions_global(&prog, fine, "Prelude.primCoerce"));
    assert!(!mentions_global(&prog, fine, "Prelude.checkContract"));
    assert!(mentions_global(&prog, fine, "Main.always"));
}

/// What a type alias of a refinement type says is assumed (BUG-0082): the
/// facts gathered from the type of a variable, a field or a `let`, and
/// from the result of a call, unfold the aliases (an alias of an alias, an
/// alias with a parameter, and both refinements of a refinement of an
/// alias). Before, an alias gave no fact.
#[test]
fn aliases_of_refinements_are_assumed() {
    use crate::walk::{result_refinements, subset_layers};
    use cirkalang_elab::eval::{Ev, Metas};
    use cirkalang_elab::tt::{Elim, GName, Head, Icit, Lit, Val};
    use std::cell::Cell;
    let src = "module Main\n\
               nz : Type\n\
               nz = {d : Int | primLeInt 1 d}\n\
               nz2 : Type\n\
               nz2 = nz\n\
               small : Type\n\
               small = {x : nz | primLeInt x 9}\n\
               above : Int -> Type\n\
               above n = {x : Int | primLeInt n x}\n\
               one : Int -> nz2\n\
               one n = 1\n";
    let (prog, c) = checked_in(src, Contracts::Verify);
    assert!(c.diags.is_empty(), "{:?}", messages(&c));
    let metas = Metas::default();
    let (fuel, oof) = (Cell::new(10_000), Cell::new(false));
    let ev = Ev::new(&prog, &metas, &fuel, &oof);
    let g = |name: &str| {
        let i = prog.names.iter().position(|n| n == name).unwrap();
        GName(i as u32)
    };
    let int = |n: i64| Elim::App(Val::Lit(Lit::Int(n)), Icit::Expl);
    let ty = |name: &str, args: Vec<Elim>| Val::Neutral(Head::Global(g(name)), args);
    // Whether each predicate holds of `n`, outermost first.
    let holds = |preds: Vec<Val>, n: i64| -> Vec<bool> {
        preds
            .into_iter()
            .map(|p| {
                let v = ev.whnf(ev.apply(p, Val::Lit(Lit::Int(n)), Icit::Expl));
                matches!(v, Val::Con(c, _) if prog.name(c) == "Prelude.True")
            })
            .collect()
    };
    let layers =
        |t: Val| -> Vec<Val> { subset_layers(&ev, &t).into_iter().map(|(_, p)| p).collect() };
    assert_eq!(holds(layers(ty("Main.nz", vec![])), 0), [false]);
    assert_eq!(holds(layers(ty("Main.nz2", vec![])), 5), [true]);
    assert_eq!(holds(layers(ty("Main.small", vec![])), 10), [false, true]);
    assert_eq!(holds(layers(ty("Main.small", vec![])), 0), [true, false]);
    assert_eq!(holds(layers(ty("Main.above", vec![int(3)])), 2), [false]);
    assert_eq!(
        holds(result_refinements(&prog, &ev, g("Main.one"), &[int(7)]), 1),
        [true]
    );
    assert!(!oof.get());
}

/// Values checked against a refinement inside the argument of a data type
/// are obligations (BUG-0080): where a refined list is expected, the
/// results of the function that `mapL` applies (its result type is
/// unified with the expected type before its arguments are checked), and
/// the elements of a list whose element type the refined result of `pos`
/// gives (`choose pos`). Decided by evaluation here: before, nothing was
/// checked, and the lists were taken to have only positive elements.
#[test]
fn refinements_inside_data_arguments_are_obligations() {
    let src = "module Main\n\
               mapL : (a -> b) -> List a -> List b\n\
               mapL f Nil = Nil\n\
               mapL f (x :: xs) = f x :: mapL f xs\n\
               zeros : List ({d : Int | primLeInt 1 d})\n\
               zeros = mapL (\\x => 0) (1 :: Nil)\n\
               twos : List ({d : Int | primLeInt 1 d})\n\
               twos = mapL (\\x => 2) (0 :: Nil)\n\
               pos : Int -> {r : Int | primLeInt 1 r}\n\
               pos x = 1\n\
               choose : (Int -> a) -> List a -> a\n\
               choose h Nil = h 0\n\
               choose h (y :: _) = y\n\
               chosen : Int\n\
               chosen = choose pos (0 :: Nil)\n";
    let (_, c) = checked_in(src, Contracts::Verify);
    assert_eq!(
        messages(&c),
        [
            "E0501: the refinement `1 <= 0` does not hold",
            "E0501: the refinement `1 <= 0` does not hold"
        ]
    );
}

/// The result of a function with a trait constraint, applied to refined
/// values, is a value of the base type (BUG-0081): `sumL 1 ys` is not
/// taken to have the refinement of the elements of `ys` (the instance
/// makes new values with `add`), so `pos` needs it shown, also with the
/// refinement written through a type alias of a type alias. Before, the
/// refinement was assumed, and nothing was proved or checked. With
/// `--contracts=check`, it is checked at run time.
#[test]
fn results_of_trait_constrained_functions_are_not_trusted() {
    let src = "module Main\n\
               trait Add a where\n\
               \x20 add : a -> a -> a\n\
               impl Add Int where\n\
               \x20 add x y = primAddInt x y\n\
               sumL : Add a => a -> List a -> a\n\
               sumL z Nil = z\n\
               sumL z (x :: xs) = add x (sumL z xs)\n\
               nz : Type\n\
               nz = {d : Int | primLeInt 1 d}\n\
               nz2 : Type\n\
               nz2 = nz\n\
               pos : {d : Int | primLeInt 1 d} -> Int\n\
               pos d = d\n\
               direct : List ({d : Int | primLeInt 1 d}) -> Int\n\
               direct ys = pos (sumL 1 ys)\n\
               alias2 : List nz2 -> Int\n\
               alias2 ys = pos (sumL 1 ys)\n";
    let verb = if cirka_smt::Solver::from_env().is_some() {
        "prove"
    } else {
        "verify"
    };
    let (_, c) = checked_in(src, Contracts::Verify);
    let error = format!("E0501: cannot {verb} the refinement `1 <= (sumL 1 ys)`");
    assert_eq!(messages(&c), [error.clone(), error]);
    let (mut prog, c) = checked_in(src, Contracts::Check);
    assert_eq!(
        c.unproved
            .iter()
            .map(|(_, m)| m.as_str())
            .collect::<Vec<_>>(),
        [
            "contract violated in `Main.direct`: 1 <= (sumL 1 ys)",
            "contract violated in `Main.alias2`: 1 <= (sumL 1 ys)"
        ]
    );
    insert_checks(&mut prog, &c.unproved);
    for f in ["Main.direct", "Main.alias2"] {
        assert!(mentions_global(
            &prog,
            body_of(&prog, f),
            "Prelude.checkContract"
        ));
    }
}

/// A counterexample leaves out the values that are unfolded definitions,
/// told by the notation they are printed in (open item 34 of
/// 12-cirkalang.md §9.1): the legacy notation by the text `case ` as
/// before, so its counterexamples do not change; the v2 one by the
/// keyword `match`, not by a name that ends in it (`rematch n`) or that
/// has `case` in it (`lowercase n`).
#[test]
fn counterexamples_leave_out_unfolded_definitions_by_notation() {
    use crate::refine::unfolded;
    use cirkalang_elab::tt::Notation::{Legacy, V2};
    assert!(unfolded("case x of { Z => 1; S n => 2 }", Legacy));
    assert!(!unfolded("rematch n", Legacy));
    assert!(unfolded("lowercase n", Legacy));
    assert!(unfolded("match x { Z => 1; S n => 2 }", V2));
    assert!(unfolded("f (match x { Z => 1 })", V2));
    assert!(!unfolded("rematch n", V2));
    assert!(!unfolded("f rematch n", V2));
    assert!(!unfolded("lowercase n", V2));
}

/// The checks of `src` without the solver ([`check_without_solver`]).
fn without_solver(src: &str) -> Vec<String> {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), PRELUDE.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let mut loader = MemLoader(files);
    let rp = resolve_program(&mut sm, id, src, &mut loader, &legacy())
        .unwrap_or_else(|e| panic!("{:?}", e.iter().map(|d| &d.message).collect::<Vec<_>>()));
    let el = cirkalang_elab::elaborate(&rp);
    let Some(prog) = el.program else {
        panic!(
            "elaboration failed: {:?}",
            el.diags.iter().map(|d| &d.message).collect::<Vec<_>>()
        );
    };
    messages(&check_without_solver(&rp, &prog, &HashSet::new()))
}

/// Without the solver (a language server while a document is edited,
/// FEAT-0311): what needs no solver is reported as with it; refinements
/// are not checked; a recursion that only Z3 could show to terminate (on
/// an `Int` or `Nat` parameter) is taken as terminating.
#[test]
fn checks_without_the_solver() {
    let partial = "module Main\n\
                   partial\n\
                   pred : Nat -> Nat\n\
                   pred (S n) = n\n\
                   total\n\
                   two : Nat -> Nat\n\
                   two n = pred (pred n)\n";
    assert_eq!(
        without_solver(partial),
        ["E0504: `two` is declared `total` but is not total"]
    );
    let no_int = "module Main\n\
                  total\n\
                  spin : String -> Int\n\
                  spin s = spin s\n";
    assert_eq!(
        without_solver(no_int),
        ["E0502: cannot show that `spin` terminates"]
    );
    let int = "module Main\n\
               total\n\
               up : Int -> Int\n\
               up n = up (n + 1)\n";
    assert!(without_solver(int).is_empty());
    let refined = "module Main\n\
                   clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
                   clamp lo hi x = x\n\
                   good : (a : Int) -> (b : Int) -> {0 r : {u : () | primLeInt a b}} -> Int\n\
                   good a b = clamp a b 0\n\
                   bad : Int\n\
                   bad = clamp 5 1 0\n";
    assert!(without_solver(refined).is_empty());
    let (_, c) = checked_in(refined, Contracts::Verify);
    assert!(
        messages(&c).iter().any(|m| m.starts_with("E0501")),
        "{:?}",
        messages(&c)
    );
}

/// A value whose read back holds `Error` never shares an SMT term
/// (BUG-0250, round 5): two different values whose evaluation ran out of
/// fuel would both read back as `Error`, and one term for both proved
/// `f a - f b == 0`. Each is a new unknown, and has no stand-in; a value
/// without `Error` still shares its term.
#[test]
fn values_with_errors_share_no_smt_term() {
    use cirkalang_elab::tt::{Elim, Head, Icit, Lit, Val};
    let (prog, _) = checked_in("module Main\nf : Int -> Int\nf x = x\n", Contracts::Verify);
    let g = cirkalang_elab::tt::GName(
        prog.names
            .iter()
            .position(|n| n == "Main.f")
            .expect("Main.f") as u32,
    );
    let metas = cirkalang_elab::eval::Metas::default();
    let fuel = std::cell::Cell::new(cirkalang_elab::eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = cirkalang_elab::eval::Ev::new(&prog, &metas, &fuel, &out_of_fuel);
    let facts = crate::walk::Facts::default();
    let names = HashMap::new();
    let mut tr = crate::measure::Tr::new(&ev, &facts, &names);
    let call = |x: Val| Val::Neutral(Head::Global(g), vec![Elim::App(x, Icit::Expl)]);
    let int = cirka_smt::Sort::Int;
    let a = tr.opaque(&call(Val::Error), int);
    let b = tr.opaque(&call(Val::Error), int);
    assert_ne!(a, b);
    assert!(tr.stand_in(&call(Val::Error), 0).is_none());
    let c = tr.opaque(&call(Val::Lit(Lit::Int(1))), int);
    let d = tr.opaque(&call(Val::Lit(Lit::Int(1))), int);
    assert_eq!(c, d);
}

/// A field of a value of a one-constructor type that is not matched, as
/// the translation reads it (a match with `Error` as its return type and
/// field types, and `Main.MkWindow` alone), shares its SMT term
/// (BUG-0250, round 6): through a call of a definition that unfolds to it
/// (`width w`) and read directly (as in the invariant of the type), and in
/// two occurrences of the call (`length v - 1 < length v`). Before, the
/// `Error` of its annotations left it without a key, and each occurrence
/// was a new unknown (record_views.cirka, string_views.cirka).
#[test]
fn fields_share_their_smt_terms() {
    use cirkalang_elab::tt::{Alt, Case, Elim, GName, Head, Icit, Mult, Name, Val};
    use std::rc::Rc;
    let (prog, _) = checked_in(
        "module Main\n\
         data Window = MkWindow Int Int\n\
         total\n\
         same : Int -> Int\n\
         same x = x\n",
        Contracts::Verify,
    );
    let global = |name: &str| {
        GName(
            prog.names
                .iter()
                .position(|n| n == name)
                .unwrap_or_else(|| panic!("{name}")) as u32,
        )
    };
    let (con, same) = (global("Main.MkWindow"), global("Main.same"));
    let metas = cirkalang_elab::eval::Metas::default();
    let fuel = std::cell::Cell::new(cirkalang_elab::eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = cirkalang_elab::eval::Ev::new(&prog, &metas, &fuel, &out_of_fuel);
    let facts = crate::walk::Facts::default();
    let names = HashMap::new();
    let mut tr = crate::measure::Tr::new(&ev, &facts, &names);
    let field = || {
        let proj = Rc::new(Case {
            scrut: Term::Var(0),
            ret: Term::Error,
            alts: vec![Alt::Con {
                con,
                fields: vec![(Name::from("_"), Mult::Many, Term::Error); 2],
                refine: Vec::new(),
                body: Term::Var(0),
            }],
            default: None,
        });
        Val::Neutral(Head::Var(0), vec![Elim::Case(Rc::new(Vec::new()), proj)])
    };
    let call = || Val::Neutral(Head::Global(same), vec![Elim::App(field(), Icit::Expl)]);
    let a = tr.int(&call(), 0);
    let b = tr.int(&field(), 0);
    let c = tr.int(&call(), 0);
    assert_eq!(a, b);
    assert_eq!(a, c);
    assert_eq!(tr.opaque(&field(), cirka_smt::Sort::Int), b);
}
