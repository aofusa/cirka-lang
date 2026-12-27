use crate::*;
use cirka_diagnostics::SourceMap;
use cirkalang_resolve::{MemLoader, Options, resolve_program};
use std::collections::{HashMap, HashSet};

pub(crate) const PRELUDE: &str = r#"module Prelude

infixl 6 +, -
infixr 5 ::
infix 4 ==
infixl 1 >>=, >>

prim Int : Type
prim UInt : Type
prim Float : Type
prim Char : Type
prim String : Type
prim IO : Type -> Type
prim Unique : Type -> LType

data Bool = False | True
data Unit = MkUnit
data Nat = Z | S Nat
data Pair a b = MkPair a b
data List a = Nil | a :: List a

prim primAddInt : Int -> Int -> Int
prim primSubInt : Int -> Int -> Int
prim primEqInt : Int -> Int -> Bool
prim primPure : a -> IO a
prim primBind : IO a -> (a -> IO b) -> IO b
prim printInt : Int -> IO ()
prim unique : a -> Unique a
prim freeze : (1 u : Unique a) -> a

trait Drop (a : LType) where
  drop : (1 x : a) -> ()

prim dropFree : {a : LType} -> (1 x : a) -> ()

pure : a -> IO a
pure x = primPure x

negate : Int -> Int
negate x = primSubInt 0 x

(+) : Int -> Int -> Int
x + y = primAddInt x y

(-) : Int -> Int -> Int
x - y = primSubInt x y

(==) : Int -> Int -> Bool
x == y = primEqInt x y

(>>=) : IO a -> (a -> IO b) -> IO b
m >>= f = primBind m f

(>>) : IO a -> IO b -> IO b
m >> k = primBind m (\_ => k)
"#;

fn elab(src: &str) -> (Elaborated, SourceMap) {
    elab_with(PRELUDE, src)
}

/// Elaborates `src` with the given Prelude, both in the legacy syntax
/// (chosen, not left to the default syntax: FEAT-0307).
fn elab_with(prelude: &str, src: &str) -> (Elaborated, SourceMap) {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), prelude.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let mut loader = MemLoader(files);
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::Legacy,
        ..Default::default()
    };
    let rp = match resolve_program(&mut sm, id, src, &mut loader, &opts) {
        Ok(p) => p,
        Err(e) => panic!(
            "resolve errors: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        ),
    };
    // With the sources: helps quote them (FEAT-0306).
    let e = elaborate_in(&rp, &sm, false);
    (e, sm)
}

fn codes(e: &Elaborated) -> Vec<String> {
    e.diags
        .iter()
        .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
        .collect()
}

fn ok(src: &str) -> tt::Program {
    let (e, _) = elab(src);
    let errs: Vec<String> = codes(&e);
    match e.program {
        Some(p) => p,
        None => panic!("elaboration failed:\n{}", errs.join("\n")),
    }
}

fn fails(src: &str, code: &str) {
    let (e, _) = elab(src);
    let cs = codes(&e);
    assert!(
        e.program.is_none(),
        "expected {code}, but it succeeded: {cs:?}"
    );
    assert!(
        cs.iter().any(|c| c.starts_with(code)),
        "expected {code}, got {cs:?}"
    );
}

#[test]
fn prelude_elaborates() {
    let p = ok("main : IO ()\nmain = printInt 1\n");
    let out = tt::print_program(&p);
    assert!(
        out.contains("Prelude.+ = \\x => \\y => primAddInt x y"),
        "{out}"
    );
}

const VECT: &str = r#"
data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil : Vect Z a
  VCons : a -> Vect n a -> Vect (S n) a

plus : Nat -> Nat -> Nat
plus Z m = m
plus (S k) m = S (plus k m)

append : Vect n a -> Vect m a -> Vect (plus n m) a
append VNil ys = ys
append (VCons x xs) ys = VCons x (append xs ys)

vhead : Vect (S n) a -> a
vhead (VCons x _) = x

vlength : Vect n a -> Int
vlength VNil = 0
vlength (VCons _ xs) = 1 + vlength xs

three : Vect 3 Int
three = append (VCons 1 VNil) (VCons 2 (VCons 3 VNil))

main : IO ()
main = do
  printInt (vlength three)
  printInt (vhead three)
"#;

#[test]
fn dependent_vectors() {
    let p = ok(VECT);
    let out = tt::print_program(&p);
    assert!(out.contains("Main.append : {n : Nat} -> {a : Type} -> {m : Nat} -> Vect n a -> Vect m a -> Vect (plus n m) a"), "{out}");
    // `vhead` has no VNil branch: it is absurd.
    assert!(
        out.contains(
            "Main.vhead = \\{n} => \\{a} => \\x0 => case x0 of { VCons {a1} {n1} x v3 => x }"
        ),
        "{out}"
    );
}

#[test]
fn wrong_length_is_a_type_error() {
    let src = VECT.replace("three : Vect 3 Int", "three : Vect 2 Int");
    fails(&src, "E1200");
}

#[test]
fn ownership_ok() {
    ok(r#"
useOnce : (1 x : Unique Int) -> Int
useOnce x = freeze x

swap : (1 p : (a, b)) -> (b, a)
swap (x, y) = (y, x)

dropIt : (1 x : Unique Int) -> Int
dropIt x = 0

both : (1 x : Unique Int) -> Bool -> Int
both x b = if b then freeze x else 0

main : IO ()
main = printInt (useOnce (unique 1))
"#);
}

#[test]
fn ownership_errors() {
    fails(
        "twice : (1 x : Unique Int) -> Int\ntwice x = freeze x + freeze x\nmain : IO ()\nmain = pure ()\n",
        "E0303",
    );
    fails(
        "shared : Unique Int -> Int\nshared x = freeze x\nmain : IO ()\nmain = pure ()\n",
        "E0301",
    );
    fails(
        "leak : {a : LType} -> (1 x : a) -> Int\nleak x = 0\nmain : IO ()\nmain = pure ()\n",
        "E0302",
    );
    fails(
        "bad : (0 n : Int) -> Int\nbad n = n\nmain : IO ()\nmain = pure ()\n",
        "E0304",
    );
    fails(
        "apply2 : (Int -> Int) -> Int\napply2 f = f (f 0)\ncap : (1 x : Unique Int) -> Int\ncap x = apply2 (\\y => freeze x)\nmain : IO ()\nmain = pure ()\n",
        "E0305",
    );
    fails(
        "br : {a : LType} -> (1 x : a) -> (1 k : (1 y : a) -> Int) -> Bool -> Int\nbr x k b = if b then k x else 0\nmain : IO ()\nmain = pure ()\n",
        "E0306",
    );
}

#[test]
fn type_errors() {
    fails("f : Int\nf = True\nmain : IO ()\nmain = pure ()\n", "E1200");
    fails(
        "g : Bool -> Int\ng True = 1\nmain : IO ()\nmain = pure ()\n",
        "E1230",
    );
    fails(
        "h : Int -> Int\nh x = ?goal\nmain : IO ()\nmain = pure ()\n",
        "E1211",
    );
    fails("k : Int\nk = 1 2\nmain : IO ()\nmain = pure ()\n", "E1204");
    fails("main : Int\nmain = 1\n", "E1200");
    fails(
        "data Bad : Type where\n  MkBad : Unique Int -> Bad\nmain : IO ()\nmain = pure ()\n",
        "E1203",
    );
    fails(
        "data T : Type where\n  MkT : Int\nmain : IO ()\nmain = pure ()\n",
        "E1201",
    );
    fails(
        "f : (1 t : Type) -> Int\nf t = 0\nmain : IO ()\nmain = pure ()\n",
        "E1240",
    );
    let (e, _) = elab("g : Bool -> Int\ng _ = 1\ng True = 2\nmain : IO ()\nmain = pure ()\n");
    assert!(e.program.is_some());
    assert!(
        codes(&e).iter().any(|c| c.starts_with("W1231")),
        "{:?}",
        codes(&e)
    );
}

#[test]
fn literals_and_sugar() {
    ok(r#"
isZero : Int -> Bool
isZero 0 = True
isZero _ = False

pred : Nat -> Nat
pred 0 = 0
pred (S n) = n

len : List a -> Int
len [] = 0
len (_ :: xs) = 1 + len xs

xs : List Int
xs = [1, 2, -3]

fst : (a, b) -> a
fst (x, _) = x

main : IO ()
main = do
  n <- pure (len xs)
  let m = n + 1
  printInt (fst (m, True))
"#);
}

#[test]
fn lint_catches_bad_terms() {
    use tt::*;
    let mut p = ok("main : IO ()\nmain = pure ()\n");
    let g = p.main.unwrap();
    // Replace main's body with an ill-typed term (an Int literal).
    if let Global::Def { body, .. } = &mut p.globals[g.0 as usize] {
        *body = Some(Term::Lit(Lit::Int(1)));
    }
    assert!(lint::lint_program(&p).is_err());
}

#[test]
fn spec_example() {
    ok(r#"
data Tree = Leaf | Node Tree Tree

make : Int -> Tree
make 0 = Node Leaf Leaf
make d = Node (make (d - 1)) (make (d - 1))

check : Tree -> Int
check Leaf = 0
check (Node l r) = 1 + check l + check r

data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil  : Vect 0 a
  VCons : a -> Vect n a -> Vect (S n) a

swap : (1 p : (a, b)) -> (b, a)
swap (x, y) = (y, x)

data Box : LType where
  MkBox : (1 u : Unique Int) -> Box

open : (1 b : Box) -> Int
open (MkBox u) = freeze u

main : IO ()
main = do
  printInt (check (make 10))
  printInt (open (MkBox (unique 3)))
"#);
}

/// Regression: a solved meta applied to arguments must be beta-reduced
/// when zonked (it left lambdas with error annotations).
#[test]
fn zonk_reduces_applied_metas() {
    ok(
        "foldl : (b -> a -> b) -> b -> List a -> b\nfoldl f z Nil = z\nfoldl f z (x :: xs) = foldl f (f z x) xs\nlength : List a -> Int\nlength xs = foldl (\\n, _ => n + 1) 0 xs\nmain : IO ()\nmain = pure ()\n",
    );
}

#[test]
fn resource_free_arguments_and_empty_matches() {
    // `freeze u` is an Int: passing it to the ω arguments of `+` uses `u`
    // once (ADR-030).
    ok(
        "f : (1 u : Unique Int) -> Int\nf u = freeze u + 1\ng : (1 u : Unique Int) -> Int\ng u = let n = freeze u in n + n\nmain : IO ()\nmain = pure ()\n",
    );
    // ... but a closure is not resource-free.
    fails(
        "k : (1 u : Unique Int) -> Int -> Int\nk u = \\x => x + freeze u\nh : (Int -> Int) -> Int\nh f = f (f 0)\nbad : (1 u : Unique Int) -> Int\nbad u = h (k u)\nmain : IO ()\nmain = pure ()\n",
        "E0303",
    );
    // An empty match on an empty type, and on an impossible index.
    ok(
        "data Void : LType where\nabsurd : (1 v : Void) -> a\nabsurd v = case v of {}\nmain : IO ()\nmain = pure ()\n",
    );
}

/// The argument type `List ?a` is resource-free once `?a := Int` is solved
/// by checking the argument itself.
#[test]
fn resource_free_after_solving_metas() {
    ok(
        "len : List a -> Int\nlen _ = 0\ndata Box : LType where\n  MkBox : (1 u : Unique Int) -> (1 xs : List Int) -> Box\nf : (1 b : Box) -> Int\nf (MkBox u xs) = len xs\nmain : IO ()\nmain = pure ()\n",
    );
    fails(
        "len : List a -> Int\nlen _ = 0\ng : (1 u : Unique Int) -> Int\ng u = len [u]\nmain : IO ()\nmain = pure ()\n",
        "E0303",
    );
}

#[test]
fn shift_moves_free_variables() {
    use std::rc::Rc;
    use tt::*;
    // \x => f x y   (y free: index 1 under the binder)
    let t = Term::Lam(
        "x".into(),
        Mult::Many,
        Icit::Expl,
        Rc::new(Term::Type),
        Rc::new(Term::App(
            Rc::new(Term::App(
                Rc::new(Term::Var(2)),
                Rc::new(Term::Var(0)),
                Icit::Expl,
            )),
            Rc::new(Term::Var(1)),
            Icit::Expl,
        )),
    );
    let s = shift(&t, 0, 1);
    let Term::Lam(_, _, _, _, b) = &s else {
        panic!("{s:?}")
    };
    let Term::App(f, y, _) = &**b else {
        panic!("{b:?}")
    };
    assert_eq!(**y, Term::Var(2));
    let Term::App(g, x, _) = &**f else {
        panic!("{f:?}")
    };
    assert_eq!(**x, Term::Var(0));
    assert_eq!(**g, Term::Var(3));
}

const TOK: &str = "data Tok : LType where\n  MkTok : Int -> Tok\nuse : (1 t : Tok) -> Int -> Int\nuse t k = case t of\n  MkTok n => n + k\nuseIO : (1 t : Tok) -> IO ()\nuseIO t = printInt (use t 0)\n";

/// A value whose type does not show the linear value it holds is linear
/// itself, and a top-level value cannot hold one (BUG-0015).
#[test]
fn holders_are_linear() {
    fails(
        &format!("{TOK}main : IO ()\nmain = let g = use (MkTok 3) in printInt (g 1 + g 2)\n"),
        "E0303",
    );
    ok(&format!(
        "{TOK}main : IO ()\nmain = let g = use (MkTok 3) in printInt (g 1)\n"
    ));
    fails(
        &format!("{TOK}tok : Tok\ntok = MkTok 1\nmain : IO ()\nmain = pure ()\n"),
        "E0301",
    );
    fails(
        &format!("{TOK}f : Int -> Int\nf = use (MkTok 1)\nmain : IO ()\nmain = pure ()\n"),
        "E0305",
    );
    // An action creates the value at each run.
    let p = ok(&format!(
        "{TOK}act : IO ()\nact = useIO (MkTok 1)\nmain : IO ()\nmain = act >> act\n"
    ));
    let out = tt::print_program(&p);
    assert!(
        out.contains("act = primBind (primPure MkUnit) (\\_ => useIO (MkTok 1))"),
        "{out}"
    );
}

/// Values without resources may be used many times (spec-v0.0.2.md §5.1).
#[test]
fn resource_free_binders_are_copied() {
    ok("double : (1 n : Int) -> Int\ndouble n = n + n\nmain : IO ()\nmain = pure ()\n");
    fails(
        &format!(
            "{TOK}twice : (1 t : Tok) -> Int\ntwice t = use t (use t 0)\nmain : IO ()\nmain = pure ()\n"
        ),
        "E0303",
    );
}

/// `drop` is inserted before the rest of a path that does not use a value,
/// after the parameters that follow (the arity stays) (spec-v0.0.2.md §5.3).
#[test]
fn drops_keep_the_arity() {
    let p = ok(
        "data Buf : LType where\n  MkBuf : Int -> Buf\nimpl Drop Buf where\n  drop (MkBuf _) = MkUnit\nignore : (1 b : Buf) -> Int -> Int\nignore b n = n\npick : Bool -> (1 b : Buf) -> Int\npick c b = case c of\n  True => (case b of\n    MkBuf n => n)\n  False => 0\nmain : IO ()\nmain = pure ()\n",
    );
    let out = tt::print_program(&p);
    assert!(
        out.contains("ignore = \\b => \\n => let drop$ = drop b in n"),
        "{out}"
    );
    assert!(out.contains("False => let drop$ = drop b in 0"), "{out}");
}

/// A holder of a value with a finalizer that is never used drops it
/// without the finalizer: a leak, reported as a warning (spec-v0.0.2.md
/// §5.5).
#[test]
fn unused_holders_of_finalized_values_warn() {
    const BUF: &str = "data Buf : LType where\n  MkBuf : Int -> Buf\nimpl Drop Buf where\n  drop (MkBuf _) = MkUnit\nuse : (1 b : Buf) -> Int -> Int\nuse (MkBuf n) k = n + k\n";
    let (e, _) = elab(&format!(
        "{BUF}f : Int -> Int\nf n = let g = use (MkBuf n) in n\nmain : IO ()\nmain = pure ()\n"
    ));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert!(
        codes(&e).iter().any(|c| c.starts_with("W0308")),
        "{:?}",
        codes(&e)
    );
    // Using the holder runs the finalizer: no warning.
    let (e, _) = elab(&format!(
        "{BUF}f : Int -> Int\nf n = let g = use (MkBuf n) in g 1\nmain : IO ()\nmain = pure ()\n"
    ));
    assert!(codes(&e).is_empty(), "{:?}", codes(&e));
    // A holder of a value without a finalizer is freed by Perceus.
    let (e, _) = elab(&format!(
        "{TOK}f : Int -> Int\nf n = let g = use (MkTok n) in n\nmain : IO ()\nmain = pure ()\n"
    ));
    assert!(codes(&e).is_empty(), "{:?}", codes(&e));
}

const LIST_FNS: &str = "map : (a -> b) -> List a -> List b\nmap f Nil = Nil\nmap f (x :: xs) = f x :: map f xs\nfoldl : (b -> a -> b) -> b -> List a -> b\nfoldl f z Nil = z\nfoldl f z (x :: xs) = foldl f (f z x) xs\nlen : List a -> Int\nlen xs = foldl (\\n, _ => n + 1) 0 xs\n";

/// A meta that may depend on a lambda's variable is pruned when it is
/// part of the solution of an outer meta (`map (\w => MkPair w 1)`).
#[test]
fn metas_are_pruned() {
    ok(&format!(
        "{LIST_FNS}ps : List (Pair Int Int)\nps = map (\\w => MkPair w 1) (1 :: 2 :: Nil)\nmain : IO ()\nmain = printInt (len (map (\\w => MkPair w 1) (3 :: Nil)))\n"
    ));
}

/// A case on a value of unknown type takes the data type of its
/// constructor patterns (`\c, b => case b of True => ..`).
#[test]
fn constructor_patterns_decide_unknown_types() {
    ok(&format!(
        "{LIST_FNS}count : List Bool -> Int\ncount xs = foldl (\\c, b => case b of\n  True => c + 1\n  False => c) 0 xs\nmain : IO ()\nmain = printInt (count (True :: False :: Nil))\n"
    ));
}

/// An argument of an `ω` parameter whose type is decided later (a literal
/// element) consumes a linear variable once, checked at the end.
#[test]
fn resource_freedom_decided_after_literals() {
    ok(&format!(
        "{LIST_FNS}main : IO ()\nmain = let u = unique (1 :: Nil) in printInt (len (freeze u))\n"
    ));
}

/// A top-level value holding `Lazy` keeps what is forced from it until the
/// program ends (spec-v0.0.3.md §4.2): W0310. A function does not.
#[test]
fn top_level_lazy_values_warn() {
    const LAZY: &str = "prim Lazy : Type -> Type\nprim primDelay : {a : Type} -> (() -> a) -> Lazy a\ndata Stream (a : Type) = Cons a (Lazy (Stream a))\nfrom : Int -> Stream Int\nfrom n = Cons n (primDelay (\\_ => from (n + 1)))\n";
    let (e, _) = elab(&format!(
        "{LAZY}nats : Stream Int\nnats = from 0\nmain : IO ()\nmain = pure ()\n"
    ));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert!(
        codes(&e).iter().any(|c| c.starts_with("W0310")),
        "{:?}",
        codes(&e)
    );
    let (e, _) = elab(&format!(
        "{LAZY}nats : () -> Stream Int\nnats _ = from 0\nmain : IO ()\nmain = pure ()\n"
    ));
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// A primitive that does not reduce leaves its arguments unevaluated
/// (BUG-0029): the size of an array made by a loop is not found by running
/// the loop (which took exponential time on unique arrays).
#[test]
fn stuck_primitives_do_not_evaluate_their_arguments() {
    let p = ok("prim UArray : Type -> Type
prim primUArrayNew : {a : Type} -> Int -> Unique (UArray a)
prim primUArraySize : {a : Type} -> UArray a -> Int

build : Int -> UArray Int -> UArray Int
build n a = if primEqInt n 0 then a else build (n - 1) a

arraySize : Int
arraySize = primUArraySize (build 1000 (freeze (primUArrayNew 3)))
");
    let g = p
        .names
        .iter()
        .position(|n| n == "Main.arraySize")
        .expect("Main.arraySize");
    let tt::Global::Def {
        body: Some(body), ..
    } = p.get(tt::GName(g as u32))
    else {
        panic!("not a definition");
    };
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let v = ev.whnf(ev.eval(&[], body));
    assert!(matches!(v, tt::Val::Neutral(..)), "{v:?}");
    assert_eq!(fuel.get(), eval::FUEL, "the loop was evaluated");
}

/// The checks that every application and every comparison makes look at
/// the head of a type without copying it (`Ev::force_ref`,
/// `Ev::whnf_ref`; a copy of a value is deep): a value in weak head
/// normal form is borrowed, and one with a solved meta or a definition at
/// its head is forced or unfolded exactly as `Ev::force` and `Ev::whnf`
/// do (FEAT-0306: the elaboration of the Vulkan module).
#[test]
fn heads_are_read_without_copies() {
    use std::borrow::Cow;
    let p = ok("two : Type
two = Int
");
    let global = |name: &str| {
        let g = p.names.iter().position(|n| n == name).expect(name);
        tt::Val::Neutral(tt::Head::Global(tt::GName(g as u32)), Vec::new())
    };
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let shown = |v: &tt::Val| format!("{v:?}");
    let m = metas.fresh();
    let meta = tt::Val::Neutral(tt::Head::Meta(m), Vec::new());
    // In weak head normal form: an unsolved meta forces to itself, and a
    // primitive type does not unfold.
    let int = global("Prelude.Int");
    for v in [tt::Val::Type, tt::Val::var(0), meta.clone(), int.clone()] {
        assert!(matches!(ev.force_ref(&v), Cow::Borrowed(_)), "{v:?}");
    }
    for v in [tt::Val::Type, tt::Val::var(0), meta.clone(), int] {
        assert!(matches!(ev.whnf_ref(&v), Cow::Borrowed(_)), "{v:?}");
    }
    assert_eq!(fuel.get(), eval::FUEL);
    // A solved meta.
    metas.sol.borrow_mut()[m as usize] = Some(tt::Val::LType);
    let forced = ev.force_ref(&meta);
    assert!(matches!(forced, Cow::Owned(tt::Val::LType)), "{forced:?}");
    let whnf_forced = ev.whnf_ref(&meta);
    assert!(
        matches!(whnf_forced, Cow::Owned(tt::Val::LType)),
        "{whnf_forced:?}"
    );
    // A definition at the head, unfolded as `whnf` does.
    let def = global("Main.two");
    let unfolded = ev.whnf_ref(&def);
    assert!(matches!(unfolded, Cow::Owned(_)), "{unfolded:?}");
    assert_eq!(shown(&unfolded), shown(&ev.whnf(def.clone())));
    assert_ne!(shown(&unfolded), shown(&def), "`two` was not unfolded");
}

/// The body of the definition `Main.<name>` in a printed program.
fn body_of(out: &str, name: &str) -> String {
    let prefix = format!("Main.{name} = ");
    out.lines()
        .find_map(|l| l.strip_prefix(prefix.as_str()))
        .unwrap_or_else(|| panic!("no `{name}` in\n{out}"))
        .to_string()
}

/// Nat literal patterns become constructor patterns in the columns of type
/// `Nat` only (`f 0 0` with an `Int` second argument), with clauses and with
/// a match on a tuple.
#[test]
fn nat_literals_stay_in_their_column() {
    let out = tt::print_program(&ok("f : Nat -> Int -> Int\n\
         f 0 0 = 1\n\
         f _ _ = 2\n\
         g : Nat -> Int -> Int\n\
         g n i = case (n, i) of\n  \
         (1, 0) => 1\n  \
         _ => 2\n\
         main : IO ()\nmain = pure ()\n"));
    assert!(
        body_of(&out, "f").contains("Z => case x1 of { 0 => 1"),
        "{out}"
    );
}

/// In a `partial` function a match panics on its missing cases, as the
/// clauses do (12-cirkalang.md §9.1), but not in an erased value: it is
/// never computed.
#[test]
fn partial_matches_panic_on_missing_cases() {
    let src = |modifier: &str, rhs: &str| {
        format!(
            "prim panic : {{a : LType}} -> String -> a\n\
             {modifier}\n\
             hd : List Int -> Int\n\
             hd xs =\n  {rhs}\n\
             main : IO ()\nmain = pure ()\n"
        )
    };
    let case = "case xs of\n    x :: _ => x";
    let out = tt::print_program(&ok(&src("partial", case)));
    assert!(
        body_of(&out, "hd").contains("panic \"Main.hd: missing case `Nil`\""),
        "{out}"
    );
    fails(&src("", case), "E1230");
    let erased = "let 0 k : Int = case xs of\n        x :: _ => x\n  in 0";
    fails(&src("partial", erased), "E1230");
}

/// The help of a missing case names the alternative to add, and offers
/// `partial` only where it would make the case panic (FEAT-0306).
#[test]
fn missing_alternative_help_names_partial() {
    let help = |rhs: &str| {
        let (e, _) = elab(&format!(
            "hd : List Int -> Int\nhd xs =\n  {rhs}\nmain : IO ()\nmain = pure ()\n"
        ));
        let d = e
            .diags
            .iter()
            .find(|d| d.code.as_deref() == Some("E1230"))
            .unwrap_or_else(|| panic!("no E1230: {:?}", codes(&e)));
        d.help.clone()
    };
    assert_eq!(
        help("case xs of\n    x :: _ => x"),
        vec![
            "add an alternative for it, `Nil => …` (use `panic` if it cannot happen), or \
             declare the function `partial`"
        ]
    );
    assert_eq!(
        help("let 0 k : Int = case xs of\n        x :: _ => x\n  in 0"),
        vec!["add an alternative for it, `Nil => …` (use `panic` if it cannot happen)"]
    );
}

/// `add(1, 2)` gives `add` one tuple (FEAT-0306): one E1200, whose help
/// applies `add` to each component, which are checked as its arguments.
#[test]
fn tuple_argument_to_a_curried_function() {
    let (e, sm) = elab(
        "add : Int -> Int -> Int\nadd x y = x + y\n\
         main : IO ()\nmain = printInt (add(1, 2))\n",
    );
    let errs: Vec<&Diagnostic> = e.diags.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errs.len(), 1, "{:?}", codes(&e));
    let d = errs[0];
    assert_eq!(d.code.as_deref(), Some("E1200"));
    assert_eq!(d.help, vec!["apply it to each argument in turn: `add 1 2`"]);
    assert!(
        d.notes.contains(&"   found `Pair Int Int`".to_string()),
        "{d:?}"
    );
    let [s] = d.suggestions.as_slice() else {
        panic!("{d:?}");
    };
    assert_eq!(sm.snippet(s.span, 60), Some("add(1, 2)"));
    assert_eq!(s.replacement, "add 1 2");
    // A component of the wrong type is reported as an argument.
    let (e, _) = elab(
        "add : Int -> Int -> Int\nadd x y = x + y\n\
         main : IO ()\nmain = printInt (add(1, True))\n",
    );
    let found: Vec<Vec<String>> = e.diags.iter().map(|d| d.notes.clone()).collect();
    assert_eq!(found.len(), 2, "{:?}", codes(&e));
    assert!(
        found[0].contains(&"   found `Bool`".to_string()),
        "{found:?}"
    );
    assert!(!found[1].iter().any(|n| n.contains("found")), "{found:?}");
}

/// A tuple given where a pair or a type may be is not a call of the
/// other languages: `first(1, 2)` with a pair parameter, and the type
/// `Two (Int, Int) Int`.
#[test]
fn tuple_argument_to_a_pair_parameter_is_accepted() {
    ok("data Two a b = MkTwo a b\n\
        first : Pair Int Int -> Int\nfirst p = case p of\n  MkPair a _ => a\n\
        size : Two (Int, Int) Int -> Int\nsize t = 0\n\
        main : IO ()\nmain = printInt (first(1, 2) + size (MkTwo (1, 2) 3))\n");
}

/// The function of a precondition help is the head of the lambda's body
/// as it is only when nothing outside parentheses would bind looser.
#[test]
fn precondition_help_heads() {
    use crate::elab::applies_as_head;
    for s in [
        "safeDiv 10",
        "Data.List.map (f . g)",
        "f \"a . b\" x",
        "g (if c then f else h)",
    ] {
        assert!(applies_as_head(s), "{s}");
    }
    for s in [
        "f . g",
        "if c then f else g",
        "\\x => x",
        "f $ x",
        "a + b",
        "x `div` y",
    ] {
        assert!(!applies_as_head(s), "{s}");
    }
}

/// `zero()` applies a value that takes no arguments (FEAT-0306).
#[test]
fn unit_argument_to_a_value() {
    let (e, sm) = elab("zero : Int\nzero = 0\nmain : IO ()\nmain = printInt (zero())\n");
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1204"))
        .unwrap_or_else(|| panic!("no E1204: {:?}", codes(&e)));
    assert_eq!(d.help, vec!["`zero` takes no arguments: write `zero`"]);
    let [s] = d.suggestions.as_slice() else {
        panic!("{d:?}");
    };
    assert_eq!(sm.snippet(s.span, 60), Some("()"));
    assert_eq!(s.replacement, "");
}

/// A literal whose type was not known when it was compared takes its
/// default: `(\x => 1) 5` is an `Int` (BUG-0083).
#[test]
fn applied_lambda_literal_takes_its_default() {
    ok("main : IO ()\nmain = printInt ((\\x => 1) 5)\n");
}

const VZIP: &str = r#"
data Vect : (0 n : Nat) -> (a : Type) -> Type where
  VNil : Vect Z a
  VCons : a -> Vect n a -> Vect (S n) a

zip : (xs : Vect n a) -> (ys : Vect n b) -> Vect n (a, b)
zip xs ys = case (xs, ys) of
  (VNil, VNil) => VNil
  (VCons x xt, VCons y yt) => VCons (x, y) (zip xt yt)

zipC : (xs : Vect n a) -> (ys : Vect n b) -> Vect n (a, b)
zipC VNil VNil = VNil
zipC (VCons x xt) (VCons y yt) = VCons (x, y) (zipC xt yt)

main : IO ()
main = pure ()
"#;

/// A match on a tuple of variables is compiled like the clauses of a
/// function of them (12-cirkalang.md §9.1, FEAT-0305): no pair is built.
#[test]
fn tuple_match_on_variables_is_clauses() {
    let out = tt::print_program(&ok(VZIP));
    let zip = body_of(&out, "zip");
    assert!(!zip.contains("scrut$"), "{zip}");
    assert_eq!(zip, body_of(&out, "zipC").replace("zipC", "zip"));
}

/// Each variable of a tuple match is refined in the alternatives: the type
/// of `xs` follows `n`, and an impossible combination needs no
/// alternative (one written for it is unreachable).
#[test]
fn tuple_match_refines_each_variable() {
    let src = |extra: &str| {
        format!(
            "data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
             VNil : Vect Z a\n  \
             VCons : a -> Vect n a -> Vect (S n) a\n\
             vlen : (n : Nat) -> Vect n a -> Int\n\
             vlen n xs = case (n, xs) of\n  \
             (Z, VNil) => 0\n  \
             (S k, VCons _ xt) => 1 + vlen k xt\n{extra}\
             main : IO ()\nmain = pure ()\n"
        )
    };
    ok(&src(""));
    let (e, _) = elab(&src("  (Z, VCons _ _) => 0\n"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert_eq!(codes(&e), vec!["W1231: unreachable alternative"]);
}

/// Other matches on tuples build the pair and match it as before: a
/// component that is not a variable, a variable written twice, a `let`
/// variable, an alternative that names the whole tuple, and a tuple
/// pattern of another length.
#[test]
fn tuple_match_fallbacks_build_the_pair() {
    let out = tt::print_program(&ok(r#"
first : (a, b) -> a
first (x, _) = x

plusOne : (x : Int) -> (ys : List Int) -> Int
plusOne x ys = case (x + 1, ys) of
  (n, _ :: _) => n
  (_, Nil) => 1

same : (x : Nat) -> Int
same x = case (x, x) of
  (Z, Z) => 0
  _ => 1

local : (x : Nat) -> (y : Nat) -> Int
local x y =
  let z = y
  in case (x, z) of
       (Z, Z) => 0
       _ => 1

whole : (x : Nat) -> (y : Nat) -> Nat
whole x y = case (x, y) of
  (Z, _) => y
  p => first p

rest : (x : Int) -> (y : Int) -> (z : Int) -> Int
rest x y z = case (x, y, z) of
  (a, r) => a + first r

main : IO ()
main = pure ()
"#));
    for f in ["plusOne", "same", "local", "whole", "rest"] {
        assert!(body_of(&out, f).contains("scrut$"), "{f}: {out}");
    }
}

/// The variables of a tuple match are consumed as by clauses: a linear
/// variable bound by an alternative is used once.
#[test]
fn tuple_match_keeps_linearity() {
    let src = |rhs: &str| {
        format!(
            "both : (1 x : Unique Int) -> (1 y : Unique Int) -> Int\n\
             both x y = case (x, y) of\n  (a, b) => {rhs}\n\
             main : IO ()\nmain = pure ()\n"
        )
    };
    ok(&src("freeze a + freeze b"));
    fails(&src("freeze a + freeze a"), "E0303");
}

/// Vectors and their sum, whose implicit length is solved from the vector.
const VSUM: &str = "data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
                    VNil : Vect Z a\n  \
                    VCons : a -> Vect n a -> Vect (S n) a\n\
                    vsum : Vect k Int -> Int\n\
                    vsum VNil = 0\n\
                    vsum (VCons x r) = x + vsum r\n";

/// An inferred match on a tuple of variables has a type that does not
/// depend on the variables it takes apart (BUG-0022): its branches refine
/// them, so `(S _, VCons x _)` is the only case with a `VCons`.
#[test]
fn inferred_tuple_matches() {
    ok(&format!(
        "{VSUM}\
         vhd : (n : Nat) -> Vect n Int -> Int\n\
         vhd n xs =\n  \
         let k = case (n, xs) of\n            \
         (Z, VNil) => 0\n            \
         (S _, VCons x _) => x\n  \
         in k + 1\n\
         main : IO ()\nmain = pure ()\n"
    ));
}

/// A variable that an alternative takes apart is refined as by a match on
/// it alone, so the type of a match whose expected type is not known yet
/// cannot depend on it (BUG-0022): the first alternative fixes it. An
/// annotation gives the type.
#[test]
fn tuple_match_types_follow_single_matches() {
    let src = |body: &str| {
        format!(
            "{VSUM}\
             f : (n : Nat) -> (m : Nat) -> Vect n Int -> Int\n\
             f n m v =\n  {body}\n\
             main : IO ()\nmain = pure ()\n"
        )
    };
    fails(
        &src("vsum (case (n, m) of\n    (Z, _) => v\n    _ => v)"),
        "E1200",
    );
    fails(&src("vsum (case n of\n    Z => v\n    _ => v)"), "E1200");
    ok(&src(
        "let w : Vect n Int = case (n, m) of\n        (Z, _) => v\n        _ => v\n  in vsum w",
    ));
}

/// Only the variables of a tuple match that an alternative takes apart are
/// refined: the type of a match whose expected type is not known yet (an
/// implicit argument, an unannotated `let`) may depend on a variable
/// matched by `_` only, as with the pair that the match used to build.
#[test]
fn tuple_match_keeps_unsplit_variables() {
    ok(&format!(
        "{VSUM}\
         viaApp : (n : Nat) -> (b : Bool) -> Vect n Int -> Int\n\
         viaApp n b v = vsum (case (b, n) of\n  \
         (True, _) => v\n  \
         _ => v)\n\
         viaLet : (n : Nat) -> (b : Bool) -> Vect n Int -> Int\n\
         viaLet n b v =\n  \
         let w = case (b, n) of\n            \
         (True, _) => v\n            \
         _ => v\n  \
         in vsum w\n\
         main : IO ()\nmain = pure ()\n"
    ));
}

/// A variable that the indices of another column refined is matched
/// knowing its value, so the index may come after the vector it indexes,
/// in a tuple match and in clauses whose first clause binds the index by
/// a variable: `(VNil, S _)` is impossible (an alternative for it is
/// unreachable), and `k` is the length of `xt`. A literal index is known
/// too, so `i` is not compared again.
#[test]
fn refined_columns_are_matched_knowing_their_value() {
    let src = |extra: &str| {
        format!(
            "{VSUM}\
             vlen : (n : Nat) -> Vect n a -> Int\n\
             vlen n xs = case (xs, n) of\n  \
             (VNil, Z) => 0\n  \
             (VCons _ xt, S k) => 1 + vlen k xt\n{extra}\
             vlenC : (n : Nat) -> Vect n a -> Int\n\
             vlenC n VNil = 0\n\
             vlenC (S k) (VCons _ xt) = 1 + vlenC k xt\n\
             data T : Int -> Type where\n  \
             A : T 0\n  \
             B : T 1\n\
             tag : (i : Int) -> T i -> Int\n\
             tag i t = case (t, i) of\n  \
             (A, 0) => 10\n  \
             (B, 1) => 20\n\
             main : IO ()\nmain = pure ()\n"
        )
    };
    let out = tt::print_program(&ok(&src("")));
    assert!(
        body_of(&out, "vlen").ends_with("case n of { S k => 1 + vlen k xt } }"),
        "{out}"
    );
    assert!(
        body_of(&out, "tag").ends_with("case t of { A => 10; B => 20 }"),
        "{out}"
    );
    let (e, _) = elab(&src("  (VNil, S _) => 0\n"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert_eq!(codes(&e), vec!["W1231: unreachable alternative"]);
}

/// The missing case of a tuple match is a tuple (operators between their
/// fields), not the pair it used to build.
#[test]
fn tuple_match_missing_case_is_a_tuple() {
    let (e, _) = elab(
        "mix : Bool -> List Int -> Int\n\
         mix b xs = case (b, xs) of\n  \
         (True, _) => 0\n  \
         (False, Nil) => 1\n\
         main : IO ()\nmain = pure ()\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1230"))
        .unwrap_or_else(|| panic!("no E1230: {:?}", codes(&e)));
    assert_eq!(d.notes, vec!["missing case: `(False, _ :: _)`"]);
}

/// A loader whose modules (the Prelude) are libraries in the legacy
/// syntax.
struct LegacyLib(MemLoader);

impl cirkalang_resolve::Loader for LegacyLib {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<cirkalang_resolve::Source> {
        let src = self.0.load(sm, path)?;
        Some(cirkalang_resolve::Source {
            syntax: Some((
                cirkalang_resolve::Syntax::Legacy,
                cirkalang_resolve::Chooser::Compiler,
            )),
            ..src
        })
    }
}

/// `src` (the module `Main`) elaborated in the v2 syntax, with the
/// [`PRELUDE`] in the legacy syntax.
fn elab_v2(src: &str) -> Elaborated {
    elab_v2_with(PRELUDE, &[], src)
}

/// [`elab_v2`] with the given Prelude and modules (in the legacy syntax).
fn elab_v2_with(prelude: &str, modules: &[(&str, &str)], src: &str) -> Elaborated {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), prelude.into());
    for (name, text) in modules {
        files.insert(name.to_string(), text.to_string());
    }
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::V2,
        ..Default::default()
    };
    match resolve_program(&mut sm, id, src, &mut LegacyLib(MemLoader(files)), &opts) {
        Ok(p) => elaborate(&p),
        Err(e) => panic!(
            "resolve errors: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        ),
    }
}

const SH_V2: &str = "data V(a : Type, n : Nat) { MkV a; }\n\
                     trait Sh(a : Type) { fn sh(a) -> Int; }\n";

/// The variables of the dictionary `Main.impl$Sh$0` of `src` (in the v2
/// syntax) and their multiplicities.
fn dict_mults(src: &str) -> Vec<(String, tt::Mult)> {
    dict_mults_of(&elab_v2(src))
}

/// [`dict_mults`] of `src` in the legacy syntax.
fn dict_mults_legacy(src: &str) -> Vec<(String, tt::Mult)> {
    dict_mults_of(&elab(src).0)
}

/// The variables of the dictionary `Main.impl$Sh$0` of `e` and their
/// multiplicities.
fn dict_mults_of(e: &Elaborated) -> Vec<(String, tt::Mult)> {
    let Some(p) = &e.program else {
        panic!("elaboration failed: {:?}", codes(e))
    };
    let g = (0..p.names.len() as u32)
        .map(tt::GName)
        .find(|g| p.name(*g) == "Main.impl$Sh$0")
        .expect("the dictionary");
    let mut ty = p.type_of(g).expect("its type");
    let mut out = Vec::new();
    while let tt::Term::Pi(x, m, tt::Icit::Impl, _, b) = ty {
        out.push((x.to_string(), *m));
        ty = b;
    }
    out
}

/// The variables of an `impl` of the v2 syntax take the multiplicity they
/// declare: `implicit` is 0 whatever the sort, as in a function, as is
/// `erased`, and `many` is ω (FEAT-0305, open item 19 of 12-cirkalang.md
/// §9.1).
#[test]
fn impl_variables_take_their_declared_multiplicities() {
    use tt::Mult::{Many, Zero};
    let mults = |vars: &str| {
        dict_mults(&format!(
            "{SH_V2}impl[{vars}] Sh (V a n) {{ fn sh(_) {{ 1 }} }}\n\
             fn main() -> IO () {{ pure () }}\n"
        ))
    };
    let (a, n) = ("a".to_string(), "n".to_string());
    let erased = [(a.clone(), Zero), (n.clone(), Zero)];
    assert_eq!(mults("implicit a : Type, erased n : Nat"), erased);
    assert_eq!(mults("implicit a : Type, implicit n : Nat"), erased);
    assert_eq!(mults("implicit a : _, implicit n : _"), erased);
    let runtime = [(a, Zero), (n, Many)];
    assert_eq!(mults("implicit a : Type, many n : Nat"), runtime);
    assert_eq!(mults("erased a : Type, many n : Nat"), runtime);
    assert_eq!(mults("implicit a : _, many n : _"), runtime);
}

/// The variables that a legacy `impl` declares take their multiplicities
/// from their sorts once its metas are solved (spec-v0.0.6.md §1.2,
/// BUG-0072): 0 for a type, also a sort written `_` that the head solves
/// as a type or as an earlier variable; ω for the type of a value, written
/// or solved from `_` (by the head, or by the default of a literal). The
/// variables that the head binds are 0.
#[test]
fn legacy_impl_variables_take_their_multiplicities_from_their_sorts() {
    use tt::Mult::{Many, Zero};
    let mults = |data: &str, vars: &str, head: &str| {
        dict_mults_legacy(&format!(
            "{data}\ntrait Sh t where\n  sh : t -> Int\n\
             impl {vars}Sh ({head}) where\n  sh _ = 1\n\
             main : IO ()\nmain = pure ()\n"
        ))
    };
    let s = |x: &str| x.to_string();
    let v = "data V (a : Type) (n : Nat) = MkV a";
    assert_eq!(
        mults(v, "{a : _} -> {n : Nat} -> ", "V a n"),
        [(s("a"), Zero), (s("n"), Many)]
    );
    assert_eq!(
        mults(v, "{a : Type} -> {n : _} -> ", "V a n"),
        [(s("a"), Zero), (s("n"), Many)]
    );
    assert_eq!(
        mults(v, "{n : _} -> ", "V a n"),
        [(s("n"), Many), (s("a"), Zero)]
    );
    let p = "data P (k : Type) (a : k) = MkP";
    assert_eq!(
        mults(p, "{k : Type} -> {a : _} -> ", "P k a"),
        [(s("k"), Zero), (s("a"), Zero)]
    );
    let f = "data F (f : Type -> Type) = MkF";
    assert_eq!(mults(f, "{f : _} -> ", "F f"), [(s("f"), Zero)]);
    // A sort that only the default of a literal solves (`Int`, for the
    // `3` of `Q n 3`), when the metas of the `impl` are solved: before,
    // it was decided after the head, unsolved, and 0 (review of
    // FEAT-0307).
    let q =
        "data Q : {a : Type} -> (0 x : a) -> (0 y : a) -> Type where\n  MkQ : {0 x : a} -> Q x x";
    assert_eq!(mults(q, "{n : _} -> ", "Q n 3"), [(s("n"), Many)]);
}

#[test]
fn impl_variables_of_types_are_erased() {
    // `many` on a type: types do not exist at run time. Also when the sort
    // is written `_` and the head shows it is `Type`, once, at the
    // variable (the use of the instance is not reported too).
    for sort in ["Type", "_"] {
        let e = elab_v2(&format!(
            "{SH_V2}impl[many a : {sort}, erased n : Nat] Sh (V a n) {{ fn sh(_) {{ 1 }} }}\n\
             fn main() -> IO () {{ printInt (sh (MkV 1 : V Int Z)) }}\n"
        ));
        assert!(e.program.is_none());
        let errs: Vec<_> = e.diags.iter().filter(|d| d.is_error()).collect();
        assert_eq!(errs.len(), 1, "{:?}", codes(&e));
        assert_eq!(errs[0].code.as_deref(), Some("E1240"), "{:?}", codes(&e));
        assert_eq!(
            errs[0].help,
            ["declare it `implicit a : Type` or `erased a : Type`"]
        );
    }
    // An `implicit` index of the type of a value is erased, as an
    // `erased` one is, so a function that erases it can use the instance;
    // a `many` one is passed at run time, which such a function cannot
    // (12-cirkalang.md §9.1, open item 19).
    let user = "fn size[implicit a : Type, implicit n : Nat](v : V a n) -> Int { sh v }\n\
                fn main() -> IO () { pure () }\n";
    for n in ["implicit n : Nat", "erased n : Nat"] {
        let e = elab_v2(&format!(
            "{SH_V2}impl[implicit a : Type, {n}] Sh (V a n) {{ fn sh(_) {{ 1 }} }}\n{user}"
        ));
        assert!(e.program.is_some(), "{n}: {:?}", codes(&e));
    }
    let e = elab_v2(&format!(
        "{SH_V2}impl[implicit a : Type, many n : Nat] Sh (V a n) {{ fn sh(_) {{ 1 }} }}\n{user}"
    ));
    let errs: Vec<_> = e.diags.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errs.len(), 1, "{:?}", codes(&e));
    assert_eq!(errs[0].code.as_deref(), Some("E0304"), "{:?}", codes(&e));
    // In the words of the v2 syntax.
    assert_eq!(errs[0].help, ["bind `n` with `many` (`many n : …`)"]);
}

/// The help of E0301 shows the form of the binder that is bound: a `let`
/// binding is `let lin x : A = …;` in v2 (BUG-0122).
#[test]
fn linear_let_binding_help_is_a_let() {
    let e = elab_v2(
        "module Main;\n\
         fn f(lin u : Unique Int) -> Int { let many x : Unique Int = u; freeze x }\n\
         fn main() -> IO () { pure () }\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E0301"))
        .unwrap_or_else(|| panic!("no E0301: {:?}", codes(&e)));
    assert!(
        d.message.starts_with("let binding of linear type"),
        "{}",
        d.message
    );
    assert_eq!(
        d.help,
        ["bind it with `lin`, e.g. `let lin x : A = …;`, or make it shareable with `freeze`"]
    );
}

/// W0310 shows the function that replaces the value, with the name of an
/// operator in parentheses (BUG-0122).
#[test]
fn lazy_value_warning_help_is_worded_in_the_syntax_of_its_file() {
    let (e, _) = elab(
        "prim Lazy : Type -> Type\nprim primDelay : {a : Type} -> (() -> a) -> Lazy a\n\
         data Stream (a : Type) = Cons a (Lazy (Stream a))\n\
         from : Int -> Stream Int\nfrom n = Cons n (primDelay (\\_ => from (n + 1)))\n\
         nats : Stream Int\nnats = from 0\nmain : IO ()\nmain = pure ()\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("W0310"))
        .unwrap_or_else(|| panic!("no W0310: {:?}", codes(&e)));
    assert_eq!(
        d.help,
        ["make `nats` a function (`nats : () -> ...`), or use a region for cyclic data"]
    );
    // The v2 form of the same program (`fn nats() -> …` is the value).
    let e = elab_v2(
        "module Main;\n\
         prim Lazy : Type -> Type;\n\
         prim primDelay : [implicit a : Type] -> (() -> a) -> Lazy a;\n\
         data Stream(a : Type) { Cons a (Lazy (Stream a)); }\n\
         fn from(n : Int) -> Stream Int { Cons n (primDelay (\\_ => from (n + 1))) }\n\
         fn nats() -> Stream Int { from 0 }\n\
         fn main() -> IO () { pure () }\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("W0310"))
        .unwrap_or_else(|| panic!("no W0310: {:?}", codes(&e)));
    assert_eq!(
        d.help,
        ["make `nats` a function (`fn nats(unit : ()) -> …`), or use a region for cyclic data"]
    );
}

/// An `implicit` variable of an `impl` is erased whatever its sort, as an
/// implicit argument of a function is: an earlier variable (`a : k`, a
/// type when `k` is `Type`), and also the type of a value whatever the
/// variables (`List k`); `many` passes it at run time (FEAT-0305, open
/// item 19 of 12-cirkalang.md §9.1).
#[test]
fn impl_variables_of_variable_sorts_are_erased() {
    use tt::Mult::{Many, Zero};
    let mults = |data: &str, vars: &str, head: &str| {
        dict_mults(&format!(
            "{data}\ntrait Sh(t : Type) {{ fn sh(t) -> Int; }}\n\
             impl[{vars}] Sh ({head}) {{ fn sh(_) {{ 1 }} }}\n\
             fn main() -> IO () {{ pure () }}\n"
        ))
    };
    let s = |x: &str| x.to_string();
    let p = "data P(k : Type, a : k) { MkP; }";
    assert_eq!(
        mults(p, "implicit k : Type, implicit a : k", "P k a"),
        [(s("k"), Zero), (s("a"), Zero)]
    );
    assert_eq!(
        mults(p, "implicit k : Type, many a : k", "P k a"),
        [(s("k"), Zero), (s("a"), Many)]
    );
    // Under arrows: a family of types when `k` is `Type`.
    let f = "data F(k : Type, f : Int -> k) { MkF; }";
    assert_eq!(
        mults(f, "implicit k : Type, implicit f : Int -> k", "F k f"),
        [(s("k"), Zero), (s("f"), Zero)]
    );
    // Values whatever the variables are: a list, and a function whose
    // result has the type it takes (not a variable of the `impl`).
    let l = "data L(k : Type, xs : List k) { MkL; }";
    assert_eq!(
        mults(l, "implicit k : Type, implicit xs : List k", "L k xs"),
        [(s("k"), Zero), (s("xs"), Zero)]
    );
    assert_eq!(
        mults(l, "implicit k : Type, many xs : List k", "L k xs"),
        [(s("k"), Zero), (s("xs"), Many)]
    );
    let g = "data G(g : (t : Type) -> t -> t) { MkG; }";
    assert_eq!(
        mults(g, "implicit g : (t : Type) -> t -> t", "G g"),
        [(s("g"), Zero)]
    );
    assert_eq!(
        mults(g, "many g : (t : Type) -> t -> t", "G g"),
        [(s("g"), Many)]
    );
}

/// A variable that an instance takes at run time cannot be a type: a use
/// of the instance that would pass one is E1240, not a Core Lint ICE
/// (FEAT-0305).
#[test]
fn instances_do_not_take_types_at_run_time() {
    let helps = |src: &str| {
        let e = elab_v2(src);
        let errs: Vec<_> = e.diags.iter().filter(|d| d.is_error()).collect();
        assert_eq!(e.program.is_some(), errs.is_empty(), "{:?}", codes(&e));
        assert!(
            errs.iter().all(|d| d.code.as_deref() == Some("E1240")),
            "{:?}",
            codes(&e)
        );
        errs.iter().map(|d| d.help.clone()).collect::<Vec<_>>()
    };
    // `many` on a variable whose sort is an earlier variable: a value at
    // `P Nat Z`, a type at `P Type Int`.
    let kinds = |at: &str| {
        format!(
            "data P(k : Type, a : k) {{ MkP; }}\n\
             trait Sh(t : Type) {{ fn sh(t) -> Int; }}\n\
             impl[implicit k : Type, many a : k] Sh (P k a) {{ fn sh(_) {{ 1 }} }}\n\
             fn main() -> IO () {{ printInt (sh (MkP : P {at})) }}\n"
        )
    };
    assert!(helps(&kinds("Nat Z")).is_empty());
    assert_eq!(
        helps(&kinds("Type Int")),
        [["declare `a` with multiplicity 0 in the `impl` (`erased a : …`)"]]
    );
    // A sort written `_` that the head solves as `Type`: the variable is
    // erased (BUG-0072), as `implicit` is in the v2 syntax, and as the
    // legacy syntax erases a type once the head has solved its sort.
    assert!(
        helps(&format!(
            "{SH_V2}impl[implicit a : _, erased n : Nat] Sh (V a n) {{ fn sh(_) {{ 1 }} }}\n\
             fn main() -> IO () {{ printInt (sh (MkV 1 : V Int Z)) }}\n"
        ))
        .is_empty()
    );
    let (e, _) = elab(
        "data V (a : Type) (n : Nat) = MkV a\ntrait Sh a where\n  sh : a -> Int\n\
         impl {a : _} -> Sh (V a n) where\n  sh _ = 1\n\
         main : IO ()\nmain = printInt (sh (MkV 1 : V Int Z))\n",
    );
    assert!(e.program.is_some(), "{:?}", codes(&e));
}

/// A method that uses an erased variable of its `impl` at run time is
/// told how to pass the variable, in the words of the syntax of the
/// `impl`: `many` in the v2 syntax (where `implicit` erases it), and the
/// sort declared in the legacy syntax (where the head binds it erased).
/// Not for a type, which cannot be passed (open item 19 of
/// 12-cirkalang.md §9.1).
#[test]
fn erased_impl_variables_used_at_run_time_suggest_many() {
    let helps = |e: &Elaborated| {
        let errs: Vec<_> = e.diags.iter().filter(|d| d.is_error()).collect();
        assert!(!errs.is_empty() && e.program.is_none(), "{:?}", codes(e));
        assert!(
            errs.iter().all(|d| d.code.as_deref() == Some("E0304")),
            "{:?}",
            codes(e)
        );
        errs.iter().map(|d| d.help.clone()).collect::<Vec<_>>()
    };
    let w = "data W(n : Int, a : Type) { MkW a; }\ntrait Sh(t : Type) { fn sh(t) -> Int; }\n";
    let main = "fn main() -> IO () { printInt (sh (MkW 1 : W 3 Int)) }\n";
    let many = "declare it `many n : Int` in the `impl` to pass it at run time";
    for n in ["implicit n : Int", "erased n : Int"] {
        let e = elab_v2(&format!(
            "{w}impl[{n}, implicit a : Type] Sh (W n a) {{ fn sh(_) {{ n }} }}\n{main}"
        ));
        assert_eq!(helps(&e), [[many]], "{n}");
    }
    let e = elab_v2(&format!(
        "{w}impl[many n : Int, implicit a : Type] Sh (W n a) {{ fn sh(_) {{ n }} }}\n{main}"
    ));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    // A sort written `_` is shown as the head solves it (review of
    // FEAT-0307): before, the help wrote `many n : _`.
    let e = elab_v2(&format!(
        "{w}impl[implicit n : _, implicit a : Type] Sh (W n a) {{ fn sh(_) {{ n }} }}\n{main}"
    ));
    assert_eq!(helps(&e), [[many]]);
    // A match on it.
    let e = elab_v2(&format!(
        "{SH_V2}impl[implicit a : Type, implicit n : Nat] Sh (V a n) {{\n\
           fn sh(_) {{ match n {{ Z => 0; S _ => 1; }} }}\n\
         }}\nfn main() -> IO () {{ printInt (sh (MkV 1 : V Int Z)) }}\n"
    ));
    let nat = "declare it `many n : Nat` in the `impl` to pass it at run time";
    assert!(helps(&e).iter().all(|h| h == &[nat]), "{:?}", helps(&e));
    // The legacy syntax: a variable that the head binds.
    let legacy = |vars: &str| {
        elab(&format!(
            "data W (n : Int) (a : Type) = MkW a\ntrait Sh t where\n  sh : t -> Int\n\
             impl {vars}Sh (W n a) where\n  sh _ = n\n\
             main : IO ()\nmain = printInt (sh (MkW 1 : W 3 Int))\n"
        ))
        .0
    };
    assert_eq!(
        helps(&legacy("")),
        [["declare it in the `impl` to pass it at run time: `impl {n : Int} -> …`"]]
    );
    let e = legacy("{n : Int} -> ");
    assert!(e.program.is_some(), "{:?}", codes(&e));
}

/// An implicit argument that a function takes at run time (`many k`),
/// inferred from an erased variable, uses the variable at run time: E0304
/// with the help of its binder, also a variable of an `impl` (before, TT
/// Lint reported an internal error). Inferred from a variable passed at
/// run time, given to an erased parameter, or inferred as a value that
/// uses the variable only where it is erased (a parameter of a
/// constructor), it is accepted. A `match` in the value (from a type)
/// uses the value it matches when it has more than one branch.
#[test]
fn implicit_arguments_inferred_from_erased_variables() {
    let w = "data W(n : Int, a : Type) { MkW a; }\n\
             data Is(a : Type, x : a) { MkIs; }\n\
             data U { MkU; }\n\
             fn take[many k : Int](w : W k Int) -> Int { 1 }\n\
             fn keep[implicit k : Int](w : W k Int) -> Int { 1 }\n\
             fn val[implicit a : Type, many x : a](p : Is a x) -> Int { 1 }\n\
             trait Sh(t : Type) { fn sh(t) -> Int; }\n\
             fn main() -> IO () { pure () }\n";
    let errs = |src: &str| {
        let e = elab_v2(&format!("{w}{src}"));
        let errs: Vec<_> = e.diags.into_iter().filter(|d| d.is_error()).collect();
        assert_eq!(e.program.is_some(), errs.is_empty(), "{src}");
        errs
    };
    let e = errs("fn f[implicit n : Int](w : W n Int) -> Int { take w }\n");
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].code.as_deref(), Some("E0304"));
    assert_eq!(
        e[0].message,
        "erased variable `n` is used at runtime by the implicit argument `k` of `Main.take`"
    );
    assert_eq!(
        e[0].notes,
        ["`Main.take` takes `k` at run time, and here `k` is `n`"]
    );
    assert_eq!(e[0].help, ["bind `n` with `many` (`many n : …`)"]);
    let e = errs("impl[implicit n : Int] Sh (W n Int) { fn sh(w) { take w } }\n");
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(
        e[0].help,
        ["declare it `many n : Int` in the `impl` to pass it at run time"]
    );
    // A match in the type: with two branches, the value of `k` chooses
    // one by `b` at run time (before, the value was not looked into, and
    // TT Lint reported an internal error); with one, it does not need the
    // value matched (`u`, in the list below).
    let message =
        "erased variable `b` is used at runtime by the implicit argument `k` of `Main.take`";
    let e =
        errs("fn f[implicit b : Bool](w : W (if (b) { 1 } else { 2 }) Int) -> Int { take w }\n");
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].message, message);
    let (e, _) = elab(
        "module Main\n\
         data W (n : Int) (a : Type) = MkW a\n\
         take : {ω k : Int} -> W k Int -> Int\n\
         take w = 1\n\
         f : {b : Bool} -> W (if b then 1 else 2) Int -> Int\n\
         f w = take w\n",
    );
    let legacy: Vec<&str> = e
        .diags
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(legacy, [message]);
    for ok in [
        "fn f[many n : Int](w : W n Int) -> Int { take w }\n",
        "fn f[implicit n : Int](w : W n Int) -> Int { keep w }\n",
        "impl[many n : Int] Sh (W n Int) { fn sh(w) { take w } }\n",
        "fn f[implicit n : Int](p : Is (W n Int) (MkW 5)) -> Int { val p }\n",
        "fn f[implicit u : U](w : W (match u { MkU => 1; }) Int) -> Int { take w }\n",
    ] {
        assert!(errs(ok).is_empty(), "{ok}");
    }
}

/// A precondition (`requires` in the v2 syntax, FEAT-0305): an erased
/// implicit parameter of type `{u : () | p}` is not inferred (before, it
/// could not be: E1210). Each application that reaches it proves it with
/// `()` marked as a value checked against the refinement, at a site that
/// names the function: a full call, a partial application, and the use of
/// a function without parameters. The function is named only when its
/// own type has the parameter: not a local, nor `ident`, whose result
/// has it (before, the site named the head, `Main.ident`).
#[test]
fn preconditions_are_proved_where_functions_are_applied() {
    let prelude = format!(
        "{PRELUDE}\n\
         prim primLeInt : Int -> Int -> Bool\n\
         prim subsetOf : (a : Type) -> (a -> Bool) -> Type\n\
         prim primRefine : {{a : Type}} -> (0 p : a -> Bool) -> (0 site : Int) -> a -> a\n"
    );
    let (e, _) = elab_with(
        &prelude,
        "module Main\n\
         clamp : (lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int\n\
         clamp lo hi x = x\n\
         full : Int\n\
         full = clamp 1 5 3\n\
         part : Int -> Int\n\
         part = clamp 1 5\n\
         limit : {0 r : {u : () | primLeInt 1 2}} -> Int\n\
         limit = 3\n\
         use : Int\n\
         use = limit\n\
         small : {0 n : {k : Int | primLeInt k 9}} -> Int\n\
         small = 0\n\
         ghost : (0 n : Int) -> Int\n\
         ghost n = 0\n\
         unrun : Int\n\
         unrun = ghost (clamp 1 5 3)\n\
         ident : a -> a\n\
         ident x = x\n\
         viaIdent : Int\n\
         viaIdent = ident clamp 1 5 3\n\
         viaLocal : Int\n\
         viaLocal = let f = clamp in f 1 5 3\n\
         nine : {u : Int | primLeInt u 9}\n\
         nine = 3\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let p = e.program.expect("elaborated");
    let sites: Vec<(&str, bool, Option<&str>, bool)> = p
        .refine_sites
        .iter()
        .map(|s| {
            let def = s.def.as_str();
            (def, s.precondition, s.callee.as_deref(), s.erased)
        })
        .collect();
    // An erased application (in `unrun`) is not run, nor its check.
    assert_eq!(
        sites,
        [
            ("Main.full", true, Some("Main.clamp"), false),
            ("Main.part", true, Some("Main.clamp"), false),
            ("Main.use", true, Some("Main.limit"), false),
            ("Main.unrun", true, Some("Main.clamp"), true),
            ("Main.viaIdent", true, None, false),
            ("Main.viaLocal", true, None, false),
            ("Main.nine", false, None, false),
        ]
    );
    // Only `()`: an erased implicit refined `Int` is still inferred.
    let (e, _) = elab_with(
        &prelude,
        "module Main\n\
         small : {0 n : {k : Int | primLeInt k 9}} -> Int\n\
         small = 0\n\
         use : Int\n\
         use = small\n",
    );
    assert!(e.program.is_none());
    assert!(
        codes(&e).iter().any(|c| c.starts_with("E1210")),
        "{:?}",
        codes(&e)
    );
}

/// Functions with different preconditions (FEAT-0305) have different
/// types: `subsetOf () p` reduces to `()`, but unification compares the
/// predicates (before, a function that assumes more was taken where one
/// that assumes less is wanted, and nothing checked its precondition).
/// The same precondition (up to the names of the parameters) and a type
/// not known yet still unify, and the goal of `with` keeps its
/// preconditions (a goal read back with them reduced to `()` would not).
#[test]
fn preconditions_are_part_of_function_types() {
    let prelude = format!(
        "{PRELUDE}\n\
         prim primLeInt : Int -> Int -> Bool\n\
         prim primLtInt : Int -> Int -> Bool\n\
         prim subsetOf : (a : Type) -> (a -> Bool) -> Type\n\
         prim primRefine : {{a : Type}} -> (0 p : a -> Bool) -> (0 site : Int) -> a -> a\n"
    );
    let weak_ty =
        "(lo : Int) -> (hi : Int) -> {0 r : {u : () | primLeInt lo hi}} -> (x : Int) -> Int";
    let defs = format!(
        "module Main\n\
         weak : {weak_ty}\n\
         weak lo hi x = x\n\
         weak2 : (a : Int) -> (b : Int) -> {{0 r : {{u : () | primLeInt a b}}}} -> (x : Int) -> Int\n\
         weak2 a b x = x\n\
         strong : (lo : Int) -> (hi : Int) -> {{0 r : {{u : () | primLtInt lo hi}}}} -> (x : Int) -> Int\n\
         strong lo hi x = x\n\
         plain : (lo : Int) -> (hi : Int) -> {{0 r : ()}} -> (x : Int) -> Int\n\
         plain lo hi x = x\n\
         pick : a -> a -> a\n\
         pick x y = x\n"
    );
    let (e, _) = elab_with(
        &prelude,
        &format!(
            "{defs}\
             same : List ({weak_ty})\n\
             same = weak :: weak2 :: Nil\n\
             either : {weak_ty}\n\
             either = pick weak weak2\n\
             chosen : (n : Int) -> {weak_ty}\n\
             chosen n = with primEqInt n 0 of\n  \
               True => weak\n  \
               False => weak2\n"
        ),
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    // Two different preconditions (where the type is known, and where a
    // meta took the first), and a precondition against an erased `()`,
    // either way.
    for (ty, body) in [
        (weak_ty, "strong :: Nil"),
        (weak_ty, "pick weak strong :: Nil"),
        (weak_ty, "plain :: Nil"),
        (
            "(lo : Int) -> (hi : Int) -> {0 r : ()} -> (x : Int) -> Int",
            "weak :: Nil",
        ),
    ] {
        let (e, _) = elab_with(
            &prelude,
            &format!("{defs}bad : List ({ty})\nbad = {body}\n"),
        );
        assert!(e.program.is_none(), "{body}");
        let d = e
            .diags
            .iter()
            .find(|d| d.code.as_deref() == Some("E1200"))
            .unwrap_or_else(|| panic!("{body}: {:?}", codes(&e)));
        assert!(
            d.help.iter().any(|h| h.contains("with a lambda")),
            "{body}: {d:?}"
        );
        let two = d
            .notes
            .iter()
            .any(|n| n == "functions with different preconditions have different types");
        assert_eq!(two, body.contains("strong"), "{body}: {d:?}");
    }
}

/// The definition of `plus` in [`VECT`].
const PLUS: &str = "plus : Nat -> Nat -> Nat\nplus Z m = m\nplus (S k) m = S (plus k m)\n";

/// The type of a function may use functions declared after it, and a body
/// computes with them (FEAT-0305 Phase 1-2, 12-cirkalang.md §9.1, design
/// decision 26): with `plus` declared last, after `append`, whose type
/// uses it, and `three`, whose body needs its definition, the program is
/// the one where `plus` comes first, printed in the order of the source.
#[test]
fn declaration_order_is_free() {
    assert!(VECT.contains(PLUS));
    let moved = format!("{}{PLUS}", VECT.replacen(PLUS, "", 1));
    let before = tt::print_program(&ok(VECT));
    let after = tt::print_program(&ok(&moved));
    let sorted = |s: &str| {
        let mut v: Vec<String> = s.lines().map(String::from).collect();
        v.sort();
        v
    };
    assert_eq!(sorted(&before), sorted(&after));
    let at = |name: &str| after.find(&format!("\n{name} = ")).expect(name);
    assert!(at("Main.three") < at("Main.plus"), "{after}");
    assert!(at("Main.append") < at("Main.plus"), "{after}");
    // A refinement type that uses a later function.
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         small : {n : Int | isSmall n} -> Int\n\
         small n = n\n\
         isSmall : Int -> Bool\n\
         isSmall n = primLeInt n 9\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// [`PRELUDE`] with refinement types.
fn refine_prelude() -> String {
    format!(
        "{PRELUDE}\n\
         prim primLeInt : Int -> Int -> Bool\n\
         prim subsetOf : (a : Type) -> (a -> Bool) -> Type\n\
         prim primRefine : {{a : Type}} -> (0 p : a -> Bool) -> (0 site : Int) -> a -> a\n"
    )
}

/// E1123: function types that use each other, or a function type that
/// uses the function, are reported once per cycle. Bodies that use each
/// other are mutual recursion, and a type may use such functions.
#[test]
fn signature_cycles() {
    let prelude = refine_prelude();
    let only = |src: &str| -> Diagnostic {
        let (e, _) = elab_with(&prelude, &format!("module Main\n{src}"));
        assert!(e.program.is_none(), "{src}");
        match &e.diags[..] {
            [d] if d.code.as_deref() == Some("E1123") => d.clone(),
            _ => panic!("{src}: {:?}", codes(&e)),
        }
    };
    let labels = |d: &Diagnostic| -> Vec<(bool, String)> {
        d.labels
            .iter()
            .map(|l| (l.primary, l.message.clone()))
            .collect()
    };
    let d = only(
        "lo : (x : Int) -> {r : Int | primLeInt r (hi x)}\n\
         lo x = x\n\
         hi : (x : Int) -> {r : Int | primLeInt (lo x) r}\n\
         hi x = x\n",
    );
    assert_eq!(d.message, "signature cycle: `lo` -> `hi` -> `lo`");
    assert_eq!(
        labels(&d),
        [
            (true, "the type of `lo` uses `hi`".to_string()),
            (false, "the type of `hi` uses `lo`".to_string())
        ]
    );
    let d = only(
        "fact : (n : Int) -> {r : Int | primLeInt (fact 0) r}\n\
         fact n = n\n",
    );
    assert_eq!(d.message, "the type of `fact` uses `fact` itself");
    // Three types, declared in the order of none of their uses.
    let d = only(
        "a : {r : Int | primLeInt r b}\n\
         a = 1\n\
         c : {r : Int | primLeInt r a}\n\
         c = 1\n\
         b : {r : Int | primLeInt r c}\n\
         b = 1\n",
    );
    assert_eq!(d.message, "signature cycle: `a` -> `b` -> `c` -> `a`");
    assert_eq!(labels(&d).len(), 3, "{d:?}");
    // The first uses in inferred tuples, which are elaborated twice (as a
    // tuple of types first, whose diagnostics are dropped).
    const FIRST: &str = "first : Pair Int Int -> Int\nfirst (MkPair a _) = a\n";
    let d = only(&format!(
        "lo : (x : Int) -> {{r : Int | let p = (hi x, 0) in primLeInt r (first p)}}\n\
         lo x = x\n\
         hi : (x : Int) -> {{r : Int | primLeInt (lo x) r}}\n\
         hi x = x\n\
         {FIRST}"
    ));
    assert_eq!(d.message, "signature cycle: `lo` -> `hi` -> `lo`");
    let d = only(&format!(
        "fact : (n : Int) -> {{r : Int | let p = (fact 0, 1) in primLeInt r (first p)}}\n\
         fact n = n\n\
         {FIRST}"
    ));
    assert_eq!(d.message, "the type of `fact` uses `fact` itself");
    let (e, _) = elab_with(
        &prelude,
        "module Main\n\
         even : {n : Nat | isEven n} -> Nat\n\
         even n = n\n\
         isEven : Nat -> Bool\n\
         isEven Z = True\n\
         isEven (S n) = isOdd n\n\
         isOdd : Nat -> Bool\n\
         isOdd Z = False\n\
         isOdd (S n) = isEven n\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// The code and the line of the first label of each diagnostic.
fn lines(e: &Elaborated, sm: &SourceMap) -> Vec<(String, usize)> {
    e.diags
        .iter()
        .map(|d| {
            let line = d
                .labels
                .first()
                .map_or(0, |l| sm.file(l.span.file).line_col(l.span.start).0);
            (d.code.clone().unwrap_or_default(), line)
        })
        .collect()
}

/// The diagnostics come in the order of the source, although `plus` is
/// elaborated before `first`, whose type uses it.
#[test]
fn diagnostics_stay_in_item_order() {
    const DATA: &str = "data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
                        VNil : Vect Z a\n  \
                        VCons : a -> Vect n a -> Vect (S n) a\n";
    // In the types, then in the bodies.
    for (src, want) in [
        (
            "first : Vect (plus Z Z) List\n\
             first = VNil\n\
             plus : List -> Nat -> Nat\n\
             plus x m = m\n",
            [5, 7],
        ),
        (
            "first : Vect (plus Z (S Z)) Int\n\
             first = VCons True VNil\n\
             plus : Nat -> Nat -> Nat\n\
             plus Z m = m\n\
             plus (S k) m = S (plus k True)\n",
            [6, 9],
        ),
    ] {
        let (e, sm) = elab(&format!("module Main\n{DATA}{src}"));
        let got = lines(&e, &sm);
        let errors: Vec<usize> = got.iter().take(2).map(|(_, l)| *l).collect();
        assert_eq!(errors, want, "{got:?} {:?}", codes(&e));
    }
}

/// E1121: the types of data types, constructors, trait methods,
/// implementations and extern functions are elaborated before the types
/// of the functions, those of data types first; data types and
/// constructors in the order of the source.
#[test]
fn declarations_use_what_is_elaborated_before_them() {
    let only = |src: &str| -> Diagnostic {
        let (e, _) = elab(&format!("module Main\n{src}"));
        assert!(e.program.is_none(), "{src}");
        match &e.diags[..] {
            [d] if d.code.as_deref() == Some("E1121") => d.clone(),
            _ => panic!("{src}: {:?}", codes(&e)),
        }
    };
    // A function in the type of a constructor (not in an invariant).
    let d = only(
        "double : Nat -> Nat\n\
         double n = n\n\
         data Box : Nat -> Type where\n  \
           MkBox : (n : Nat) -> Box (double n)\n",
    );
    assert_eq!(d.message, "`double` cannot be used in this type");
    assert!(d.help.iter().any(|h| h.contains("`invariant`")), "{d:?}");
    // A data type in the type of an earlier data type.
    let d = only(
        "data A : (x : B) -> Type where\n  \
           MkA : (x : B) -> A x\n\
         data B = MkB\n",
    );
    assert_eq!(d.message, "`B` is used before its declaration");
    assert_eq!(d.help, ["declare `B` before the data type that uses it"]);
    // A constructor in the type of a constructor of an earlier data type.
    let d = only(
        "data A : Type where\n  \
           MkA : Box MkB -> A\n\
         data B = MkB\n\
         data Box : B -> Type where\n  \
           MkBox : (b : B) -> Box b\n",
    );
    assert_eq!(d.message, "`MkB` is used before its declaration");
    assert_eq!(
        d.help,
        ["declare the data type of `MkB` before this declaration"]
    );
    // A constructor in the type of a data type.
    let d = only(
        "data Flag : Bool -> Type where\n  \
           On : Flag True\n\
         data Lit : Flag True -> Type where\n  \
           MkLit : Lit On\n",
    );
    assert_eq!(
        d.message,
        "`True` cannot be used in the type of a data type or a type alias"
    );
}

/// A function that moves before the implementations of its module (`ok`,
/// which an earlier implementation or a constructor's invariant uses) is
/// still elaborated after them: instance search does not name the
/// implementation whose method `ok` computes with in a type (`size
/// MkUnit`). Without the edges to the last trait or implementation
/// (`order.rs`), `ok` is elaborated first and its `let` is E1200.
#[test]
fn moved_bodies_see_the_implementations_before_them() {
    const OK: &str = "ok : Int -> Bool\n\
                      ok n = let v : Vect (size MkUnit) Int = VCons 1 VNil in True\n";
    let vect_and_size = "module Main\n\
                         data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
                           VNil : Vect Z a\n  \
                           VCons : a -> Vect n a -> Vect (S n) a\n\
                         trait Size a where\n  \
                           size : a -> Nat\n";
    // An implementation of another trait, declared before that of `Size`,
    // uses `ok`.
    ok(&format!(
        "{vect_and_size}\
         trait Check a where\n  \
           check : a -> Bool\n\
         impl Check Int where\n  \
           check n = ok n\n\
         impl Size Unit where\n  \
           size _ = S Z\n\
         {OK}"
    ));
    // The invariant of a constructor, declared before the implementation.
    let (e, _) = elab_with(
        &refine_prelude(),
        &format!(
            "{vect_and_size}\
             data Pos : Type where\n  \
               MkPos : (n : Int) -> Pos\n  \
               invariant ok n\n\
             impl Size Unit where\n  \
               size _ = S Z\n\
             {OK}"
        ),
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// A function that an implementation uses still computes with the
/// definitions of the functions declared after it that it uses: the
/// implementation and the functions that it uses form a component, whose
/// functions are elaborated after the implementation and in the order of
/// their dependencies (`order.rs`). Here `append`, which computes with
/// `plus`, declared last.
#[test]
fn functions_that_implementations_use_compute_with_later_functions() {
    let moved = VECT.replacen(PLUS, "", 1);
    ok(&format!(
        "{moved}\
         trait Size a where\n  \
           size : a -> Int\n\
         impl Size Int where\n  \
           size x = vlength (append (VCons x VNil) VNil)\n\
         {PLUS}"
    ));
}

/// The v2 syntax: a signature and a type in a body compute with a later
/// function.
#[test]
fn v2_types_may_use_later_functions() {
    let e = elab_v2(
        "module Main;\n\
         data Vect(a : Type) -> (erased n : Nat) -> Type {\n  \
           VNil : Vect a Z;\n  \
           VCons : [implicit n : Nat] -> a -> Vect a n -> Vect a (S n);\n\
         }\n\
         fn vappend[implicit a : Type, implicit n : Nat, implicit m : Nat](xs : Vect a n, ys : Vect a m) -> Vect a (plus n m) {\n  \
           match xs {\n    \
             VNil => ys;\n    \
             VCons x rest => VCons x (vappend rest ys);\n  \
           }\n\
         }\n\
         fn two() -> Vect Int (plus (S Z) (S Z)) {\n  \
           let v : Vect Int (plus (S Z) (S Z)) = vappend (VCons 1 VNil) (VCons 2 VNil);\n  \
           v\n\
         }\n\
         fn plus(n : Nat, m : Nat) -> Nat {\n  \
           match n {\n    \
             Z => m;\n    \
             S k => S (plus k m);\n  \
           }\n\
         }\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    assert!(e.program.is_some());
}

/// BUG-0073: a refinement in the type of a trait method that uses a
/// function or a trait method is E1121 (the types of trait methods are
/// elaborated before functions and trait methods can be used in types),
/// not an error term without a diagnostic (an internal error of TT Lint).
#[test]
fn trait_methods_cannot_refine_with_functions() {
    for (decl, name) in [
        ("isPos : Int -> Bool\nisPos n = primLeInt 1 n\n", "isPos"),
        // A method of a trait declared before.
        (
            "trait Positive a where\n  isPos : a -> Bool\n\
             impl Positive Int where\n  isPos n = primLeInt 1 n\n",
            "isPos",
        ),
    ] {
        let (e, _) = elab_with(
            &refine_prelude(),
            &format!(
                "module Main\n\
                 {decl}\
                 trait Sized a where\n  \
                   sz : (x : a) -> {{k : Int | isPos k}} -> Int\n\
                 impl Sized Int where\n  \
                   sz x k = x + k\n\
                 use : Int\n\
                 use = sz 3 1\n"
            ),
        );
        assert!(e.program.is_none());
        assert_eq!(
            codes(&e),
            [format!("E1121: `{name}` cannot be used in this type")]
        );
        assert!(
            e.diags[0]
                .notes
                .iter()
                .any(|n| n.contains("trait methods can be used")),
            "{:?}",
            e.diags[0]
        );
    }
}

/// The type of a function does not compute with the definitions of
/// functions, declared before it or not (they are elaborated after all the
/// types): a mismatch that needs one says so (FEAT-0305).
#[test]
fn types_of_functions_do_not_compute_with_definitions() {
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
           VNil : Vect Z a\n  \
           VCons : a -> Vect n a -> Vect (S n) a\n\
         plus : Nat -> Nat -> Nat\n\
         plus Z m = m\n\
         plus (S k) m = S (plus k m)\n\
         vhead : Vect (S n) a -> a\n\
         vhead (VCons x _) = x\n\
         g : (v : Vect (plus (S Z) Z) Int) -> {r : Int | primEqInt r (vhead v)}\n\
         g v = vhead v\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.notes.iter().any(|n| n
            == "the types of functions are checked before the definitions of functions, so \
                `plus` is not computed here"),
        "{d:?}"
    );
    // In a body, it computes.
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
           VNil : Vect Z a\n  \
           VCons : a -> Vect n a -> Vect (S n) a\n\
         plus : Nat -> Nat -> Nat\n\
         plus Z m = m\n\
         plus (S k) m = S (plus k m)\n\
         vhead : Vect (S n) a -> a\n\
         vhead (VCons x _) = x\n\
         g : Vect (plus (S Z) Z) Int -> Int\n\
         g v = vhead v\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// Unification unfolds the higher of two definitions first (`Ev::unify`):
/// with `double n = twice n`, `double ?n =? twice n` unfolds `double` and
/// solves `?n := n`, wherever `twice` is declared. Unfolding both sides
/// compared two matches stuck on `?n` and `n`, so the implicit argument
/// was inferred only while `twice` had no definition yet: when bodies were
/// elaborated in the order of the source, with `twice` declared after
/// `useIt` (FEAT-0305).
#[test]
fn unification_unfolds_the_higher_definition_first() {
    const TWICE: &str = "twice : Nat -> Nat\ntwice Z = Z\ntwice (S k) = S (S (twice k))\n";
    for twice_first in [false, true] {
        let p = ok(&format!(
            "module Main\n\
             data Vect : (0 n : Nat) -> (a : Type) -> Type where\n  \
               VNil : Vect Z a\n  \
               VCons : a -> Vect n a -> Vect (S n) a\n\
             {}\
             double : Nat -> Nat\n\
             double n = twice n\n\
             evenLen : Vect (double n) Int -> Int\n\
             evenLen _ = 1\n\
             useIt : Vect n Int -> Int\n\
             useIt xs = evenLen (dup xs)\n\
             {}\
             dup : Vect n a -> Vect (twice n) a\n\
             dup VNil = VNil\n\
             dup (VCons x xs) = VCons x (VCons x (dup xs))\n",
            if twice_first { TWICE } else { "" },
            if twice_first { "" } else { TWICE },
        ));
        let g = |name: &str| tt::GName(p.names.iter().position(|n| n == name).expect(name) as u32);
        // `twice` names only itself and constructors; `double` names it.
        assert_eq!(p.height(g("Main.twice")), 1);
        assert_eq!(p.height(g("Main.double")), 2);
    }
}

/// Refinement types print as written (`{x : A | p}`), in dumps and in the
/// types that diagnostics show: `subsetOf A (\x => p)` is how they are
/// represented, not how they are written (FEAT-0306).
#[test]
fn refinement_types_print_as_written() {
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         small : {n : Int | primLeInt n 9} -> {r : Int | primLeInt 0 r} -> Int\n\
         small n r = n\n\
         use : ({d : Int | primLeInt d 9} -> Int) -> Int\n\
         use f = 1\n\
         bad : Int\n\
         bad = use 5\n",
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.notes
            .iter()
            .any(|n| n == "expected `{d : Int | primLeInt d 9} -> Int`"),
        "{d:?}"
    );
    let p = ok_with(
        &refine_prelude(),
        "module Main\n\
         small : {n : Int | primLeInt n 9} -> {r : Int | primLeInt 0 r} -> Int\n\
         small n r = n\n",
    );
    let out = tt::print_program(&p);
    assert!(
        out.contains("Main.small : {n : Int | primLeInt n 9} -> {r : Int | primLeInt 0 r} -> Int"),
        "{out}"
    );
}

/// [`ok`] with the given Prelude.
fn ok_with(prelude: &str, src: &str) -> tt::Program {
    let (e, _) = elab_with(prelude, src);
    let errs: Vec<String> = codes(&e);
    match e.program {
        Some(p) => p,
        None => panic!("elaboration failed:\n{}", errs.join("\n")),
    }
}

/// A Prelude with refinements, propositional equality and a trait, for
/// the notations of the printer.
fn notation_prelude() -> String {
    format!(
        "{}\n\
         data Equal : {{a : Type}} -> (0 x : a) -> (0 y : a) -> Type where\n  \
         Refl : {{0 x : a}} -> Equal x x\n\
         trait Show a where\n  show : a -> Int\n",
        refine_prelude()
    )
}

/// The global named `name` (qualified) of `p`.
fn global(p: &tt::Program, name: &str) -> tt::GName {
    (0..p.names.len() as u32)
        .map(tt::GName)
        .find(|g| p.name(*g) == name)
        .unwrap_or_else(|| panic!("no global `{name}`"))
}

/// The term printer in its two notations (open item 34 of
/// 12-cirkalang.md §9.1): the v2 notation uses the forms of the v2 syntax,
/// and the legacy notation prints as before. A precondition in a function
/// type has no form in either syntax, and prints alike in both.
#[test]
fn terms_print_in_both_notations() {
    use std::rc::Rc;
    use tt::{Icit::*, Mult::*, Notation, Term};
    let p = ok_with(&notation_prelude(), "module Main\n");
    let g = |n: &str| Term::Global(global(&p, n));
    let app = |f: Term, a: Term| Term::App(Rc::new(f), Rc::new(a), Expl);
    let pi = |x: &str, m: tt::Mult, i: tt::Icit, a: Term, b: Term| {
        Term::Pi(x.into(), m, i, Rc::new(a), Rc::new(b))
    };
    let lam = |x: &str, a: Term, b: Term| Term::Lam(x.into(), Many, Expl, Rc::new(a), Rc::new(b));
    let int = || g("Prelude.Int");
    let lit = |k: i64| Term::Lit(tt::Lit::Int(k));
    let le = |a: Term, b: Term| app(app(g("Prelude.primLeInt"), a), b);
    let both = |t: &Term| {
        (
            tt::print_term(&p, &mut Vec::new(), t, Notation::Legacy),
            tt::print_term(&p, &mut Vec::new(), t, Notation::V2),
        )
    };
    let check = |t: Term, legacy: &str, v2: &str| {
        assert_eq!(both(&t), (legacy.to_string(), v2.to_string()));
    };
    // A refinement type.
    let small = app(
        app(g("Prelude.subsetOf"), int()),
        lam("n", int(), le(Term::Var(0), lit(9))),
    );
    check(
        pi("x", Many, Expl, small, int()),
        "{n : Int | primLeInt n 9} -> Int",
        "refined(n : Int | primLeInt n 9) -> Int",
    );
    // The multiplicities of explicit binders.
    check(
        pi("n", Zero, Expl, int(), int()),
        "(0 n : Int) -> Int",
        "(erased n : Int) -> Int",
    );
    check(
        pi("t", One, Expl, int(), int()),
        "(1 t : Int) -> Int",
        "(lin t : Int) -> Int",
    );
    // Implicit binders, in one pair of brackets in the v2 notation: an
    // instance argument is its constraint.
    let show_a = app(g("Prelude.Show"), Term::Var(0));
    check(
        pi(
            "a",
            Zero,
            Impl,
            Term::Type,
            pi(
                "_",
                Many,
                Impl,
                show_a,
                pi(
                    "k",
                    Many,
                    Impl,
                    int(),
                    pi(
                        "u",
                        One,
                        Impl,
                        int(),
                        pi("x", Many, Expl, Term::Var(3), int()),
                    ),
                ),
            ),
        ),
        "{a : Type} -> {ω _ : Show a} -> {ω k : Int} -> {1 u : Int} -> a -> Int",
        "[implicit a : Type, Show a, many k : Int, lin u : Int] -> a -> Int",
    );
    // Propositional equality.
    let eq = |x: Term, y: Term| {
        app(
            app(
                Term::App(Rc::new(g("Prelude.Equal")), Rc::new(int()), Impl),
                x,
            ),
            y,
        )
    };
    check(
        pi(
            "x",
            Many,
            Expl,
            int(),
            pi(
                "y",
                Many,
                Expl,
                int(),
                pi(
                    "p",
                    Many,
                    Expl,
                    eq(Term::Var(1), Term::Var(0)),
                    eq(Term::Var(1), Term::Var(2)),
                ),
            ),
        ),
        "(x : Int) -> (y : Int) -> Equal x y -> Equal y x",
        "(x : Int) -> (y : Int) -> (x === y) -> y === x",
    );
    // A precondition: display-only in both notations.
    let unit = || g("Prelude.Unit");
    check(
        pi(
            "n",
            Many,
            Expl,
            int(),
            pi(
                "requires$",
                Zero,
                Impl,
                app(
                    app(g("Prelude.subsetOf"), unit()),
                    lam("u", unit(), le(lit(1), Term::Var(1))),
                ),
                int(),
            ),
        ),
        "(n : Int) -> {requires primLeInt 1 n} -> Int",
        "(n : Int) -> {requires primLeInt 1 n} -> Int",
    );
    // `let` and `case`: a block and a `match` in the v2 notation, which
    // are operands (in parentheses as arguments).
    let case = |scrut: Term, alts: Vec<(&str, Term)>| {
        Term::Case(Rc::new(tt::Case {
            scrut,
            ret: int(),
            alts: alts
                .into_iter()
                .map(|(c, body)| tt::Alt::Con {
                    con: global(&p, c),
                    fields: Vec::new(),
                    refine: Vec::new(),
                    body,
                })
                .collect(),
            default: None,
        }))
    };
    let body = lam(
        "b",
        g("Prelude.Bool"),
        lam(
            "x",
            int(),
            Term::Let(
                "y".into(),
                Many,
                Rc::new(int()),
                Rc::new(app(app(g("Prelude.primAddInt"), Term::Var(0)), lit(1))),
                Rc::new(Term::Let(
                    "z".into(),
                    Many,
                    Rc::new(int()),
                    Rc::new(Term::Var(0)),
                    Rc::new(case(
                        Term::Var(3),
                        vec![
                            ("Prelude.True", Term::Var(0)),
                            ("Prelude.False", Term::Var(2)),
                        ],
                    )),
                )),
            ),
        ),
    );
    check(
        body,
        "\\b => \\x => let y = primAddInt x 1 in let z = y in case b of { True => z; False => x }",
        "\\b => \\x => { let y = primAddInt x 1; let z = y; match b { True => z; False => x } }",
    );
    let arg = |t: Term| app(g("Prelude.printInt"), t);
    check(
        arg(case(g("Prelude.True"), vec![("Prelude.True", lit(1))])),
        "printInt (case True of { True => 1 })",
        "printInt (match True { True => 1 })",
    );
    // A block and a `match` are operands in the v2 notation: without
    // parentheses as the operand of an operator and as the domain of a
    // function type (precedence 1).
    let plus = |a: Term, b: Term| app(app(g("Prelude.+"), a), b);
    let block = || {
        Term::Let(
            "y".into(),
            Many,
            Rc::new(int()),
            Rc::new(lit(1)),
            Rc::new(Term::Var(0)),
        )
    };
    let on_true = || case(g("Prelude.True"), vec![("Prelude.True", lit(1))]);
    check(
        plus(on_true(), block()),
        "(case True of { True => 1 }) + (let y = 1 in y)",
        "match True { True => 1 } + { let y = 1; y }",
    );
    check(
        pi("_", Many, Expl, on_true(), int()),
        "(case True of { True => 1 }) -> Int",
        "match True { True => 1 } -> Int",
    );
    // The multiplicity of a `let` is written in the v2 notation, as v2
    // writes it (`let x = v;` alone is ω, or linear by its value); the
    // legacy notation does not write it, as before.
    check(
        Term::Let(
            "y".into(),
            Zero,
            Rc::new(int()),
            Rc::new(lit(1)),
            Rc::new(Term::Let(
                "z".into(),
                One,
                Rc::new(int()),
                Rc::new(lit(2)),
                Rc::new(Term::Var(0)),
            )),
        ),
        "let y = 1 in let z = 2 in z",
        "{ let erased y = 1; let lin z = 2; z }",
    );
    // An operator that is not applied to its two operands is a value:
    // `(-)` in the v2 notation, where `(- n)` is a negative number and
    // `(/ n)` a section.
    check(
        arg(app(g("Prelude.-"), lit(10))),
        "printInt (- 10)",
        "printInt ((-) 10)",
    );
    check(arg(g("Prelude.+")), "printInt +", "printInt (+)");
    check(plus(lit(1), lit(2)), "1 + 2", "1 + 2");
    // Patterns: the v2 notation binds the fields as v2 patterns do, those
    // of an operator constructor infix and an erased field as any other;
    // the legacy notation marks an erased field, as before.
    let con = |c: &str, fields: &[(&str, tt::Mult)], body: Term| tt::Alt::Con {
        con: global(&p, c),
        fields: fields
            .iter()
            .map(|(x, m)| (tt::Name::from(*x), *m, int()))
            .collect(),
        refine: Vec::new(),
        body,
    };
    let match_on = |scrut: Term, alts: Vec<tt::Alt>| {
        Term::Case(Rc::new(tt::Case {
            scrut,
            ret: int(),
            alts,
            default: None,
        }))
    };
    let len = lam(
        "xs",
        int(),
        match_on(
            Term::Var(0),
            vec![
                con("Prelude.Nil", &[], lit(0)),
                con(
                    "Prelude.::",
                    &[("y", Many), ("ys", Many)],
                    plus(lit(1), Term::Var(0)),
                ),
            ],
        ),
    );
    check(
        len,
        "\\xs => case xs of { Nil => 0; :: y ys => 1 + ys }",
        "\\xs => match xs { Nil => 0; y :: ys => 1 + ys }",
    );
    let erased_field = lam(
        "k",
        g("Prelude.Nat"),
        match_on(
            Term::Var(0),
            vec![
                con("Prelude.Z", &[], g("Prelude.True")),
                con("Prelude.S", &[("s", Zero)], g("Prelude.False")),
            ],
        ),
    );
    check(
        erased_field,
        "\\k => case k of { Z => True; S {s} => False }",
        "\\k => match k { Z => True; S s => False }",
    );
    // An implicit field, which no pattern writes: in braces in both
    // (display-only).
    let refl = lam(
        "p",
        int(),
        match_on(
            Term::Var(0),
            vec![con("Prelude.Refl", &[("x", Zero)], lit(1))],
        ),
    );
    check(
        refl,
        "\\p => case p of { Refl {x} => 1 }",
        "\\p => match p { Refl {x} => 1 }",
    );
    // An instance argument that the rest of the type uses is a binder in
    // the brackets of the v2 notation.
    check(
        pi(
            "a",
            Zero,
            Impl,
            Term::Type,
            pi(
                "d",
                Many,
                Impl,
                app(g("Prelude.Show"), Term::Var(0)),
                pi("p", Many, Expl, eq(Term::Var(0), Term::Var(0)), int()),
            ),
        ),
        "{a : Type} -> {ω d : Show a} -> Equal d d -> Int",
        "[implicit a : Type, many d : Show a] -> (d === d) -> Int",
    );
    // An implicit lambda: display-only, alike in both notations.
    check(
        Term::Lam(
            "x".into(),
            Many,
            Impl,
            Rc::new(int()),
            Rc::new(Term::Var(0)),
        ),
        "\\{x} => x",
        "\\{x} => x",
    );
}

/// A lambda whose binder has another multiplicity than its type (E1200)
/// names the multiplicities in the notation of its file: the keywords
/// `lin`, `many` (quoted) in the v2 syntax, `1`, `ω` in the legacy one.
#[test]
fn multiplicity_mismatches_are_named_in_the_notation_of_their_files() {
    let message = |e: &Elaborated| {
        e.diags
            .iter()
            .find(|d| d.message.starts_with("multiplicity mismatch"))
            .map(|d| d.message.clone())
            .unwrap_or_else(|| panic!("{:?}", codes(e)))
    };
    let v2 = elab_v2(
        "module Main;\n\
         fn f(u : Int) -> (lin x : Int) -> Int { \\(many x : Int) => x }\n",
    );
    assert_eq!(
        message(&v2),
        "multiplicity mismatch: the binder has `many` but the type expects `lin`"
    );
    let (legacy, _) = elab(
        "module Main\n\
         f : Int -> (1 x : Int) -> Int\n\
         f u = \\(ω x : Int) => x\n",
    );
    assert_eq!(
        message(&legacy),
        "multiplicity mismatch: the binder has ω but the type expects 1"
    );
}

/// The messages about multiplicities (E0301, E0304) name them in the
/// syntax of the file of their primary label (BUG-0122): `many`, `lin`
/// and `erased` in the v2 syntax, `ω`, `1` and `0` in the legacy one.
#[test]
fn multiplicity_messages_are_worded_in_the_syntax_of_their_files() {
    let find = |e: &Elaborated, code: &str| -> cirka_diagnostics::Diagnostic {
        e.diags
            .iter()
            .find(|d| d.code.as_deref() == Some(code))
            .unwrap_or_else(|| panic!("no {code}: {:?}", codes(e)))
            .clone()
    };
    let v2 = elab_v2(
        "module Main;\n\
         fn shared(u : Unique Int) -> Int { freeze u }\n\
         fn bad(erased n : Int) -> Int { n + 1 }\n\
         fn main() -> IO () { pure () }\n",
    );
    let d = find(&v2, "E0301");
    assert_eq!(
        d.message,
        "parameter of linear type `Unique Int` is bound with `many`"
    );
    assert_eq!(
        d.help,
        ["bind it with `lin`, e.g. `lin x : A`, or make it shareable with `freeze`"]
    );
    let d = find(&v2, "E0304");
    assert_eq!(d.notes, ["`erased` variables do not exist at runtime"]);
    assert_eq!(
        d.help,
        ["give the binder `many` (the default) or `lin` instead of `erased`"]
    );
    let (legacy, _) = elab(
        "shared : Unique Int -> Int\nshared u = freeze u\n\
         bad : (0 n : Int) -> Int\nbad n = n + 1\n\
         main : IO ()\nmain = pure ()\n",
    );
    let d = find(&legacy, "E0301");
    assert_eq!(
        d.message,
        "parameter of linear type `Unique Int` is bound with multiplicity ω"
    );
    assert_eq!(
        d.help,
        ["bind it with multiplicity 1, e.g. `(1 x : A)`, or make it shareable with `freeze`"]
    );
    let d = find(&legacy, "E0304");
    assert_eq!(
        d.notes,
        ["variables of multiplicity 0 do not exist at runtime"]
    );
    assert_eq!(
        d.help,
        ["give the binder multiplicity ω (the default) or 1"]
    );
}

/// A match on an erased variable reports one E0304, the specific one
/// (BUG-0124): not also "is used at runtime" for the same place.
#[test]
fn matching_on_an_erased_variable_reports_one_error() {
    let one = |e: &Elaborated| {
        let errs: Vec<_> = e.diags.iter().filter(|d| d.is_error()).collect();
        assert_eq!(errs.len(), 1, "{:?}", codes(e));
        assert_eq!(errs[0].code.as_deref(), Some("E0304"));
        assert_eq!(errs[0].message, "cannot match on the erased variable `n`");
        assert_eq!(errs[0].notes.len(), 1);
        assert_eq!(errs[0].help.len(), 1);
    };
    let v2 = elab_v2(
        "module Main;\n\
         fn bad(erased n : Nat) -> Int {\n\
           match n {\n\
             Z => 0;\n\
             S _ => 1;\n\
           }\n\
         }\n\
         fn main() -> IO () { pure () }\n",
    );
    one(&v2);
    // The alternatives keep their indentation (a `\` at the end of a line
    // would drop it, and the layout would end the `case`).
    let (legacy, _) = elab(
        "module Main\n\
         bad : (0 n : Nat) -> Int\n\
         bad n = case n of\n  Z => 0\n  S _ => 1\n\
         main : IO ()\n\
         main = pure ()\n",
    );
    one(&legacy);
}

/// Diagnostics print terms in the notation of the file of their primary
/// label (the rule of their helps, ADR-162), and `--dump=tt` in that of
/// the program (its root module).
#[test]
fn diagnostics_print_terms_in_the_notation_of_their_files() {
    let note = |e: &Elaborated, code: &str| -> Vec<String> {
        e.diags
            .iter()
            .find(|d| d.code.as_deref() == Some(code))
            .unwrap_or_else(|| panic!("no {code}: {:?}", codes(e)))
            .notes
            .clone()
    };
    let prelude = notation_prelude();
    let v2 = elab_v2_with(
        &prelude,
        &[],
        "module Main;\n\
         fn use(f : refined(d : Int | primLeInt d 9) -> Int) -> Int { 1 }\n\
         fn bad(n : Int) -> Int { use n }\n\
         fn hole(n : Int) -> Int { ?todo }\n",
    );
    assert!(
        note(&v2, "E1200").contains(&"expected `refined(d : Int | primLeInt d 9) -> Int`".into()),
        "{:?}",
        note(&v2, "E1200")
    );
    assert!(
        note(&v2, "E1211").contains(&"  many n : Int".into()),
        "{:?}",
        note(&v2, "E1211")
    );
    // An error in a module in the legacy syntax that a program in the v2
    // syntax imports: its file is in the legacy syntax.
    let lib = "module Lib\n\
               use : ({d : Int | primLeInt d 9} -> Int) -> Int\n\
               use f = 1\n\
               bad : Int -> Int\n\
               bad n = use n\n";
    let mixed = elab_v2_with(
        &prelude,
        &[("Lib", lib)],
        "module Main;\nimport Lib;\nfn main() -> IO () { printInt 1 }\n",
    );
    assert!(
        note(&mixed, "E1200").contains(&"expected `{d : Int | primLeInt d 9} -> Int`".into()),
        "{:?}",
        note(&mixed, "E1200")
    );
    // The dumps: in the notation of the root module.
    let v2 = elab_v2_with(
        &prelude,
        &[],
        "module Main;\n\
         fn small(refined(n : Int | primLeInt n 9), erased k : Int) -> Int { n }\n\
         fn same[implicit a : Type, Show a](x : a) -> Int { show x }\n",
    );
    let Some(p) = &v2.program else {
        panic!("{:?}", codes(&v2))
    };
    let out = tt::print_program(p);
    assert!(
        out.contains("Main.small : refined(n : Int | primLeInt n 9) -> (erased k : Int) -> Int"),
        "{out}"
    );
    assert!(
        out.contains("Main.same : [implicit a : Type, Show a] -> a -> Int"),
        "{out}"
    );
    // A place in no file (a dummy span) is in the notation of the program,
    // in every stage (`Program::notation_of`: the elaborator and the
    // checker ask it).
    let dummy = cirka_diagnostics::Span::DUMMY.file;
    assert_eq!(p.notation_of(dummy), tt::Notation::V2);
    let p = ok_with(
        &prelude,
        "module Main\n\
         small : {n : Int | primLeInt n 9} -> (0 k : Int) -> Int\n\
         small n k = n\n\
         same : Show a => a -> Int\n\
         same x = show x\n",
    );
    let out = tt::print_program(&p);
    assert!(
        out.contains("Main.small : {n : Int | primLeInt n 9} -> (0 k : Int) -> Int"),
        "{out}"
    );
    assert!(
        out.contains("Main.same : {a : Type} -> {ω _ : Show a} -> a -> Int"),
        "{out}"
    );
    assert_eq!(p.notation_of(dummy), tt::Notation::Legacy);
}

/// E1263 and E1264 print the refinement, and word their help, in the
/// notation of the syntax of the file where they are reported (open item
/// 34 of 12-cirkalang.md §9.1): `refined(d : Int | p)` in a file in the v2
/// syntax, `{d : Int | p}` in one in the legacy syntax.
#[test]
fn refinement_errors_print_in_the_notation_of_their_files() {
    let find = |e: &Elaborated, code: &str| -> cirka_diagnostics::Diagnostic {
        e.diags
            .iter()
            .find(|d| d.code.as_deref() == Some(code))
            .unwrap_or_else(|| panic!("no {code}: {:?}", codes(e)))
            .clone()
    };
    let has = |xs: &[String], text: &str| xs.iter().any(|x| x.contains(text));
    let prelude = refine_prelude();
    // E1264: a refinement inside the type of an implicit parameter.
    let v2 = elab_v2_with(
        &prelude,
        &[],
        "module Main;\n\
         data Listed(xs : List Int) { MkListed; }\n\
         fn firstOf[implicit xs : List (refined(d : Int | primLeInt 1 d))](l : Listed xs) -> Int { 1 }\n",
    );
    let d = find(&v2, "E1264");
    assert!(
        has(
            &d.notes,
            "the refinement `refined(d : Int | primLeInt 1 d)` would not be"
        ),
        "{d:?}"
    );
    assert!(has(&d.help, "in the parentheses of `fn`"), "{d:?}");
    let (legacy, _) = elab_with(
        &prelude,
        "module Main\n\
         data Listed (xs : List Int) = MkListed\n\
         firstOf : {0 xs : List ({d : Int | primLeInt 1 d})} -> Listed xs -> Int\n\
         firstOf l = 1\n",
    );
    let d = find(&legacy, "E1264");
    assert!(
        has(
            &d.notes,
            "the refinement `{d : Int | primLeInt 1 d}` would not be"
        ),
        "{d:?}"
    );
    assert!(has(&d.help, "`(x : …) ->`"), "{d:?}");
    // E1263: a refinement in the head of an `impl`.
    let v2 = elab_v2_with(
        &prelude,
        &[],
        "module Main;\n\
         trait Consume(t : Type) { fn consume(t) -> Int; }\n\
         impl Consume (refined(d : Int | primLeInt 1 d)) { fn consume(d) { 1 } }\n",
    );
    let d = find(&v2, "E1263");
    assert!(
        has(
            &d.notes,
            "the refinement `refined(d : Int | primLeInt 1 d)` would not be checked"
        ),
        "{d:?}"
    );
    assert!(has(&d.help, "a function that `requires` it"), "{d:?}");
    let (legacy, _) = elab_with(
        &prelude,
        "module Main\n\
         trait Consume t where\n\
         \x20 consume : t -> Int\n\
         impl Consume ({d : Int | primLeInt 1 d}) where\n\
         \x20 consume d = 1\n",
    );
    let d = find(&legacy, "E1263");
    assert!(
        has(
            &d.notes,
            "the refinement `{d : Int | primLeInt 1 d}` would not be checked"
        ),
        "{d:?}"
    );
    assert!(
        has(&d.help, "a function whose parameter has the refined type"),
        "{d:?}"
    );
}

/// A literal whose type is known only later, to be refined (`g (ident
/// [0])` with `g : List {d : Int | 1 <= d} -> Int`), is marked like a
/// literal checked against the refinement at once (BUG-0074): before, the
/// refinement was dropped. The mark is erased in an erased argument.
#[test]
fn literals_get_refinements_decided_later() {
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         ident : a -> a\n\
         ident x = x\n\
         g : List ({d : Int | primLeInt 1 d}) -> Int\n\
         g ds = 1\n\
         use : Int\n\
         use = g (ident (0 :: Nil))\n\
         ghost : (0 n : List ({d : Int | primLeInt 1 d})) -> Int\n\
         ghost n = 0\n\
         unrun : Int\n\
         unrun = ghost (ident (0 :: Nil))\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let p = e.program.expect("elaborated");
    let sites: Vec<(&str, bool, bool)> = p
        .refine_sites
        .iter()
        .map(|s| (s.def.as_str(), s.precondition, s.erased))
        .collect();
    assert_eq!(
        sites,
        [("Main.use", false, false), ("Main.unrun", false, true)]
    );
    let out = tt::print_program(&p);
    for def in ["use", "unrun"] {
        assert!(
            body_of(&out, def).contains("primRefine (\\d => primLeInt 1 d)"),
            "{out}"
        );
    }
}

/// The marks of an erased argument of an application (BUG-0075): those of
/// the argument itself, of every layer of its refinement (`pos`, through a
/// type alias), are `hoist` (checked before the application, which then
/// runs them), and `erased` when the application does not run (inside an
/// erased argument). Those inside the argument (in a branch of it) and in
/// an erased `let` never run.
#[test]
fn erased_arguments_are_checked_before_the_application() {
    let (e, _) = elab_with(
        &refine_prelude(),
        "module Main\n\
         half : (0 n : {k : Int | primLeInt 1 k}) -> (x : Int) -> Int\n\
         half n x = x\n\
         pos : Type\n\
         pos = {k : {j : Int | primLeInt 1 j} | primLeInt k 9}\n\
         twice : (0 n : pos) -> Int\n\
         twice n = 0\n\
         ghost : (0 n : Int) -> Int\n\
         ghost n = 0\n\
         direct : Int -> Int\n\
         direct a = half a 3\n\
         layers : Int -> Int\n\
         layers a = twice a\n\
         unrun : Int -> Int\n\
         unrun a = ghost (half a 3)\n\
         branch : Bool -> Int -> Int\n\
         branch c a = half (if c then a else 1) 3\n\
         erasedLet : Int -> Int\n\
         erasedLet a = let 0 y : {k : Int | primLeInt 1 k} = a in a\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let p = e.program.expect("elaborated");
    let sites: Vec<(&str, bool, bool)> = p
        .refine_sites
        .iter()
        .map(|s| (s.def.as_str(), s.erased, s.hoist))
        .collect();
    assert_eq!(
        sites,
        [
            ("Main.direct", false, true),
            ("Main.layers", false, true),
            ("Main.layers", false, true),
            ("Main.unrun", true, true),
            ("Main.branch", true, false),
            ("Main.branch", true, false),
            ("Main.erasedLet", true, false),
        ]
    );
}

/// What is checked against a parameter type that only a refinement solves
/// (the `a` of `mapL pos`), and whose own type is not known then (the
/// result of a method), is checked against the refinement at the base
/// type, like a value checked against the refined type at once (review of
/// FEAT-0306): the type of `sub 5 5` is `Int`, not the refined type that
/// `sub` would be trusted to return, and its literals are not marked.
/// Checked before the function is, it makes the type variable a trait
/// constraint is about, which takes the base type: the use of `pos` shows
/// the refinement. The tests run TT Lint.
#[test]
fn late_values_are_checked_at_the_base_type() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         trait Sub a where\n\
         \x20 sub : a -> a -> a\n\
         impl Sub Int where\n\
         \x20 sub x y = primSubInt x y\n\
         pos : {d : Int | primLeInt 1 d} -> Int\n\
         pos d = d\n\
         flipMap : List a -> (a -> b) -> List b\n\
         flipMap xs f = mapL f xs\n\
         late : List Int\n\
         late = mapL pos (sub 5 5 :: Nil)\n\
         early : List Int\n\
         early = flipMap (sub 5 5 :: Nil) pos\n",
    );
    let out = tt::print_program(&p);
    let late = body_of(&out, "late");
    assert!(
        late.contains("mapL pos (primRefine (\\d => primLeInt 1 d) 0 (sub 5 5) :: Nil)"),
        "{out}"
    );
    assert!(!body_of(&out, "early").contains("primRefine (\\d => primLeInt 1 d) 0 5"));
    assert_eq!(
        coerced_sites(&p),
        [(
            "Main.early".into(),
            Some("d".into()),
            false,
            "Main.pos".into()
        )]
    );
}

/// [`PRELUDE`] with refinement types and coercions (`primCoerce`), which
/// make the refinements of function types exact (FEAT-0306), and `mapL`.
fn coerce_prelude() -> String {
    format!(
        "{}\
         prim primCoerce : {{a : Type}} -> {{b : Type}} -> (0 w : a -> b) -> a -> b\n\
         mapL : (a -> b) -> List a -> List b\n\
         mapL f Nil = Nil\n\
         mapL f (x :: xs) = f x :: mapL f xs\n",
        refine_prelude()
    )
}

/// The refinement sites of coerced function values (`RefineSite::coerced`)
/// in `p`: (definition, parameter, result, function).
fn coerced_sites(p: &tt::Program) -> Vec<(String, Option<String>, bool, String)> {
    p.refine_sites
        .iter()
        .filter_map(|s| {
            let c = s.coerced.as_ref()?;
            let f = match &c.function {
                tt::CoercedFn::Global(f) => f.clone(),
                tt::CoercedFn::Lambda => "lambda".into(),
                tt::CoercedFn::Value => "value".into(),
            };
            Some((s.def.clone(), c.param.clone(), c.result, f))
        })
        .collect()
}

/// With coercions, the refinements in function types are exact
/// (FEAT-0306): a list of functions with a refined parameter is not a list
/// of functions that take any `Int` (before, `subsetOf` reduced away, and
/// nothing checked the parameter). The same refinements, up to the names
/// of the binders, still agree; without `primCoerce` nothing changes.
#[test]
fn function_types_compare_refinements_exactly() {
    let defs = "module Main\n\
                pos : {d : Int | primLeInt 1 d} -> Int\n\
                pos d = d\n\
                fs : List ({d : Int | primLeInt 1 d} -> Int)\n\
                fs = pos :: Nil\n";
    let (e, _) = elab_with(
        &coerce_prelude(),
        &format!("{defs}bad : List (Int -> Int)\nbad = fs\n"),
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.notes.iter().any(|n| n
            == "the types differ only in the refinements of a function type inside them, \
                which must be the same there"),
        "{d:?}"
    );
    assert!(
        d.notes
            .iter()
            .any(|n| n == "   found `List ({d : Int | primLeInt 1 d} -> Int)`"),
        "{d:?}"
    );
    let (e, _) = elab_with(
        &coerce_prelude(),
        &format!("{defs}good : List ({{x : Int | primLeInt 1 x}} -> Int)\ngood = fs\n"),
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let (e, _) = elab_with(
        &refine_prelude(),
        &format!("{defs}bad : List (Int -> Int)\nbad = fs\n"),
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// A function value used at a type with the same refinements is left as
/// it is (FEAT-0306): the elements of `ys` are refined, and the literals
/// of `lits` get the refinement of the parameter (their marks evaluate to
/// `True`). No coercion is left, and no refinement site is made for one.
#[test]
fn agreeing_coercions_leave_nothing() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         pos : {d : Int | primLeInt 1 d} -> Int\n\
         pos d = d\n\
         refinedElems : List ({d : Int | primLeInt 1 d}) -> List Int\n\
         refinedElems ys = mapL pos ys\n\
         lits : List Int\n\
         lits = mapL pos (1 :: 2 :: Nil)\n",
    );
    let out = tt::print_program(&p);
    for def in ["refinedElems", "lits"] {
        assert!(!body_of(&out, def).contains("primCoerce"), "{out}");
    }
    assert!(
        body_of(&out, "lits").contains("primRefine (\\d => primLeInt 1 d)"),
        "{out}"
    );
    assert_eq!(coerced_sites(&p), []);
}

/// A function value used at a type without the refinement of its
/// parameter, or with a refinement of the result that its type does not
/// have, is coerced (BUG-0074): `primCoerce {a} {b} w f`, whose erased
/// wrapper `w` marks the refinement where the parameter is given (or the
/// result is returned). The site says which, and of which function.
#[test]
fn refined_function_values_are_coerced() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         pos : {d : Int | primLeInt 1 d} -> Int\n\
         pos d = d\n\
         weak : List Int -> List Int\n\
         weak xs = mapL pos xs\n\
         lam : List Int -> List Int\n\
         lam xs = mapL (\\(d : {d : Int | primLeInt 1 d}) => pos d) xs\n\
         ident : Int -> Int\n\
         ident x = x\n\
         promise : Int -> {r : Int | primLeInt 1 r}\n\
         promise = ident\n",
    );
    let out = tt::print_program(&p);
    for def in ["weak", "lam", "promise"] {
        let b = body_of(&out, def);
        assert!(b.contains("primCoerce (\\coerced$ =>"), "{out}");
        assert!(b.contains("primRefine"), "{out}");
    }
    assert_eq!(
        coerced_sites(&p),
        [
            (
                "Main.weak".into(),
                Some("d".into()),
                false,
                "Main.pos".into()
            ),
            ("Main.lam".into(), Some("d".into()), false, "lambda".into()),
            ("Main.promise".into(), None, true, "Main.ident".into()),
        ]
    );
}

/// The marks of a wrapper refer to the wrapper's own binders where a
/// refinement mentions an earlier parameter of the value (review of
/// FEAT-0306): the refinement of the third parameter of `g` is about its
/// second one, `d` (before, the mark checked the first, `n`, or referred
/// to the wrapper's own parameter, which TT Lint rejected). Also a
/// refinement that mentions the previous parameter (`lt`, like the index
/// of `Data.Array.index` and its array) and a result refinement that
/// mentions the parameter (`above`). The tests run TT Lint.
#[test]
fn coercion_wrappers_refer_to_their_own_binders() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         g : (n : Int) -> (d : Int) -> {x : Int | primLeInt 1 d} -> Int\n\
         g n d x = d\n\
         app3 : ({n : Int | primLeInt 1 n} -> Int -> Int -> Int) -> Int\n\
         app3 h = h 5 0 7\n\
         use3 : Int\n\
         use3 = app3 g\n\
         lt : (n : Int) -> {i : Int | primLeInt i n} -> Int\n\
         lt n i = i\n\
         app2 : (Int -> Int -> Int) -> Int\n\
         app2 f = f 3 5\n\
         use2 : Int\n\
         use2 = app2 lt\n\
         ident : Int -> Int\n\
         ident x = x\n\
         above : (x : Int) -> {r : Int | primLeInt x r}\n\
         above = ident\n",
    );
    let out = tt::print_program(&p);
    let b = body_of(&out, "use3");
    assert!(
        b.contains("\\n => let r = coerced$ n in \\d => let r1 = r d in \\x => r1 (primRefine (\\x1 => primLeInt 1 d)"),
        "{out}"
    );
    let b = body_of(&out, "use2");
    assert!(
        b.contains("\\n => let r = coerced$ n in \\i => r (primRefine (\\i1 => primLeInt i1 n)"),
        "{out}"
    );
    let b = body_of(&out, "above");
    assert!(
        b.contains("\\x => let r = coerced$ x in primRefine (\\r1 => primLeInt x r1)"),
        "{out}"
    );
}

/// A coercion that evaluation copies elsewhere (here into the solution of
/// the meta `g` of `runAt`, outside the lambda that binds `m`, with `m`
/// replaced by `n`) gets the wrapper of the copy's own types (review of
/// FEAT-0306): before, the wrapper made where the coercion was decided
/// was moved there, which was an internal error (and would refer to `m`).
/// The tests run TT Lint.
#[test]
fn copied_coercions_get_their_own_wrappers() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         data At : (0 f : Int -> Int) -> Type where\n\
         \x20 MkAt : (f : Int -> Int) -> Int -> At f\n\
         runAt : {0 g : Int -> Int} -> At g -> Int\n\
         runAt (MkAt f y) = f y\n\
         below : (n : Int) -> {i : Int | primLeInt i n} -> Int\n\
         below n i = i\n\
         mk : Int -> Int\n\
         mk n = runAt ((\\m => MkAt (below m) 1) n)\n",
    );
    let out = tt::print_program(&p);
    assert!(
        body_of(&out, "mk").contains(
            "MkAt (primCoerce (\\coerced$ => \\i => coerced$ (primRefine (\\i1 => primLeInt i1 m)"
        ),
        "{out}"
    );
    // The original and the copy share the site.
    assert_eq!(
        coerced_sites(&p),
        [(
            "Main.mk".into(),
            Some("i".into()),
            false,
            "Main.below".into()
        )]
    );
}

/// A type given at run time is E1240 where it is given, not a Core Lint
/// ICE (BUG-0076): to a parameter of multiplicity other than 0 whose type
/// is a variable that the application gives a sort (`h Type Int`), to a
/// parameter whose type the argument solves (`konst 1 Int`), and to a
/// constructor field (`Int :: Nil : List Type`). A value at such a
/// parameter (`h Int 3`), and the body of a definition whose value is a
/// type (which does not run), pass.
#[test]
fn types_passed_at_runtime_are_reported() {
    let defs = "h : (k : Type) -> (a : k) -> Int\n\
                h _ _ = 1\n\
                konst : a -> b -> a\n\
                konst x _ = x\n\
                tk : (k : Type) -> (a : k) -> Type\n\
                tk _ _ = Int\n";
    let e1240 = |body: &str| {
        let (e, _) = elab(&format!("{defs}{body}"));
        let (types, other): (Vec<_>, Vec<_>) = e
            .diags
            .iter()
            .filter(|d| d.is_error())
            .partition(|d| d.code.as_deref() == Some("E1240"));
        assert!(other.is_empty(), "{:?}", codes(&e));
        types
            .iter()
            .map(|d| (d.message.clone(), d.notes.join("; "), d.help.join("; ")))
            .collect::<Vec<_>>()
    };
    let s = |x: &str| x.to_string();
    assert_eq!(
        e1240("main : IO ()\nmain = printInt (h Type Int)\n"),
        [(
            s("a type is passed at runtime to `Main.h`"),
            s(
                "`Main.h` takes `a` at run time, and here `a` is the type `Int`; types do not \
               exist at runtime"
            ),
            s(
                "make the parameter `a` of `Main.h` erased, `(0 a : …)`, or do not pass a type \
               here"
            ),
        )]
    );
    assert_eq!(
        e1240("main : IO ()\nmain = printInt (konst 1 Int)\n"),
        [(
            s("a type is passed at runtime to `Main.konst`"),
            s(
                "`Main.konst` takes its 2nd argument at run time, and here it is the type `Int`; \
               types do not exist at runtime"
            ),
            s(
                "a type exists only at compile time: use it in a type, or pass it to a parameter \
               of multiplicity 0"
            ),
        )]
    );
    assert_eq!(
        e1240("ts : List Type\nts = Int :: Nil\nmain : IO ()\nmain = pure ()\n")
            .into_iter()
            .map(|d| d.0)
            .collect::<Vec<_>>(),
        ["a type is passed at runtime to `Prelude.::`"]
    );
    assert_eq!(
        e1240(
            "t : Type\n\
             t = tk Type Int\n\
             g : t -> Int\n\
             g x = x\n\
             main : IO ()\n\
             main = printInt (h Int 3)\n"
        ),
        []
    );
}

/// A refinement written through a type alias is the refinement it unfolds
/// to (BUG-0082): a value checked against the alias is marked, also
/// through an alias of an alias, an alias with a parameter and a
/// refinement of an alias (both refinements); a function whose parameter
/// is the alias is a function whose parameter is the refinement, also
/// inside another type; and the result of a trusted definition written
/// through an alias is assumed, not marked. Before, the alias was not
/// unfolded there: nothing was marked, and `nz -> Int` was not `{d : Int |
/// primLeInt 1 d} -> Int` inside a list (E1200).
#[test]
fn aliases_of_refinements_are_seen() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         nz : Type\n\
         nz = {d : Int | primLeInt 1 d}\n\
         nz2 : Type\n\
         nz2 = nz\n\
         above : Int -> Type\n\
         above n = {x : Int | primLeInt n x}\n\
         small : Type\n\
         small = {x : nz | primLeInt x 9}\n\
         x : nz\n\
         x = 0\n\
         y : nz2\n\
         y = 0\n\
         z : above 3\n\
         z = 0\n\
         w : small\n\
         w = 0\n\
         f : nz -> Int\n\
         f d = d\n\
         fs : List ({d : Int | primLeInt 1 d} -> Int)\n\
         fs = f :: Nil\n\
         trusted\n\
         t : Int -> nz\n\
         t n = n\n",
    );
    let mut sites: Vec<&str> = p.refine_sites.iter().map(|s| s.def.as_str()).collect();
    sites.sort();
    assert_eq!(sites, ["Main.w", "Main.w", "Main.x", "Main.y", "Main.z"]);
    let out = tt::print_program(&p);
    assert!(
        body_of(&out, "x").contains("primRefine (\\d => primLeInt 1 d)"),
        "{out}"
    );
    assert!(
        body_of(&out, "z").contains("primRefine (\\x => primLeInt 3 x)"),
        "{out}"
    );
    let w = body_of(&out, "w");
    assert!(
        w.contains("primRefine (\\x => primLeInt x 9)") && w.contains("primLeInt 1 d"),
        "{out}"
    );
    for def in ["f", "fs", "t"] {
        assert!(!body_of(&out, def).contains("primRefine"), "{out}");
    }
}

/// A type alias whose refinements do not end (`t = {x : t | p}`, also with
/// a parameter) is E1220 at its definition (BUG-0082): refinements are
/// found by unfolding aliases, a layer at a time, which would not end.
#[test]
fn endless_refinements_of_aliases() {
    let (e, _) = elab_with(
        &coerce_prelude(),
        "module Main\n\
         t : Type\n\
         t = {x : t | True}\n\
         u : Int -> Type\n\
         u n = {x : u (primAddInt n 1) | True}\n\
         v : t\n\
         v = 5\n",
    );
    let msgs: Vec<String> = codes(&e);
    assert_eq!(
        msgs,
        [
            "E1220: the refinements of `t` do not end within 64 layers",
            "E1220: the refinements of `u` do not end within 64 layers"
        ],
        "{msgs:?}"
    );
}

/// A chain of type aliases, each a refinement of the one before, that
/// unfolds to more than 64 refinements is E1220 at the first alias that
/// does (BUG-0082): it is not told apart from one that does not end. The
/// aliases after it refine an error, which is not unfolded further.
#[test]
fn deep_chains_of_refinement_aliases() {
    let mut src = String::from("module Main\nt0 : Type\nt0 = {x : Int | True}\n");
    for k in 1..=65 {
        src.push_str(&format!("t{k} : Type\nt{k} = {{x : t{} | True}}\n", k - 1));
    }
    let (e, _) = elab_with(&coerce_prelude(), &src);
    let msgs: Vec<String> = codes(&e);
    assert_eq!(
        msgs,
        ["E1220: the refinements of `t64` do not end within 64 layers"],
        "{msgs:?}"
    );
}

/// The variances of the parameters of data types (BUG-0080), from the
/// types of their constructors: a field is covariant, the parameter of a
/// function type flips, another data type's argument composes with its
/// variance, and a parameter used nowhere, applied, or in an index is
/// invariant.
#[test]
fn variances_of_data_types() {
    use tt::Variance::{Co, Contra, Inv};
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         data Pred a = MkPred (a -> Bool)\n\
         data Endo a = MkEndo (a -> a)\n\
         data Ghost a = MkGhost\n\
         data Rose a = Node a (List (Rose a))\n\
         data Act (a : Type) = MkAct (IO a)\n\
         data Sink a = MkSink (List a -> Int)\n\
         data Twice a = MkTwice (Pred (Pred a))\n\
         data Apply (f : Type -> Type) = MkApply (f Int)\n\
         data Both a b = MkBoth (a -> b) (Pred b)\n\
         data Back a = MkBack (Back a -> Int) a\n",
    );
    let v = |n: &str| {
        let g = p.names.iter().position(|x| x == n).unwrap();
        p.variances[&tt::GName(g as u32)].clone()
    };
    assert_eq!(v("Prelude.List"), [Co]);
    assert_eq!(v("Prelude.Pair"), [Co, Co]);
    assert_eq!(v("Main.Pred"), [Contra]);
    assert_eq!(v("Main.Endo"), [Inv]);
    assert_eq!(v("Main.Ghost"), [Inv]);
    assert_eq!(v("Main.Rose"), [Co]);
    assert_eq!(v("Main.Act"), [Co]);
    assert_eq!(v("Main.Sink"), [Contra]);
    assert_eq!(v("Main.Twice"), [Co]);
    assert_eq!(v("Main.Apply"), [Inv]);
    assert_eq!(v("Main.Both"), [Contra, Inv]);
    assert_eq!(v("Main.Back"), [Inv]);
}

/// The variances of the primitive type formers (BUG-0080), a table that
/// soundness rests on: covariant only where the prim operations take the
/// values of the argument out (the result of an action, also of `RIO r`
/// and `Eff es`, a thunk, a thread, a shared array, a unique value), and
/// invariant everywhere else: cells, channels, references and borrows
/// (written through), `UArray` (filled by IO prims), regions, arenas,
/// capabilities, effect lists and handles. Never contravariant.
#[test]
fn variances_of_primitive_types() {
    use tt::{Prim, Variance};
    let co = [
        (Prim::IO, 0),
        (Prim::IO1, 0),
        (Prim::Lazy, 0),
        (Prim::Array, 0),
        (Prim::Unique, 0),
        (Prim::Thread, 0),
        (Prim::RIO, 1),
        (Prim::Eff, 1),
    ];
    let types: Vec<Prim> = Prim::ALL
        .iter()
        .map(|(_, p)| *p)
        .filter(|p| p.is_type())
        .collect();
    for (p, _) in co {
        assert!(types.contains(&p), "{p:?}");
    }
    for p in &types {
        for k in 0..4 {
            let want = if co.contains(&(*p, k)) {
                Variance::Co
            } else {
                Variance::Inv
            };
            assert_eq!(p.variance(k), want, "{p:?}, argument {k}");
        }
    }
    for p in [
        Prim::MVar,
        Prim::Chan,
        Prim::Cell,
        Prim::Ref,
        Prim::In,
        Prim::RefIn,
        Prim::Borrow,
        Prim::BorrowIO,
        Prim::UArray,
        Prim::Dense,
    ] {
        assert!(types.contains(&p), "{p:?}");
    }
}

/// Refinements inside the arguments of data types and primitive type
/// formers are compared by variance (BUG-0080): forgotten at a covariant
/// place, added at a contravariant one, and the same at an invariant one.
/// Adding one at a covariant place is E1200 with a note, unless the
/// values are checked one by one: the value given to `pure` where an `IO`
/// of a refinement is expected is marked. Before, `subsetOf` reduced away
/// and every such use was accepted unchecked.
#[test]
fn data_arguments_compare_by_variance() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                data Pred a = MkPred (a -> Bool)\n\
                data Endo a = MkEndo (a -> a)\n\
                pos : Int -> nz\n\
                pos x = if primLeInt 1 x then x else 1\n";
    let accepted = [
        "f : List nz -> List Int\nf xs = xs\n",
        "f : IO nz -> IO Int\nf m = m\n",
        "f : Pair Int (List nz) -> Pair Int (List Int)\nf p = p\n",
        "f : Pred Int -> Pred nz\nf p = p\n",
        "f : Endo nz -> Endo nz\nf e = e\n",
        "f : (List Int -> Int) -> List nz -> Int\nf g xs = g xs\n",
        "f : List nz -> Int\nf = \\(xs : List Int) => 0\n",
        "f : IO Int\nf = pure (pos 3)\n",
        "f : IO nz\nf = pure 3\n",
        "f : List nz\nf = mapL pos (1 :: Nil)\n",
    ];
    for src in accepted {
        ok_with(&coerce_prelude(), &format!("{defs}{src}"));
    }
    let p = ok_with(&coerce_prelude(), &format!("{defs}f : IO nz\nf = pure 3\n"));
    let out = tt::print_program(&p);
    assert!(body_of(&out, "f").contains("primRefine"), "{out}");
    let added = "a refinement inside the argument of `List` cannot be added without \
                 checking the elements";
    let rejected = [
        ("f : List Int -> List nz\nf xs = xs\n", added),
        ("g : List (List Int) -> List (List nz)\ng xs = xs\n", added),
        (
            "f : (List nz -> Int) -> List Int -> Int\nf g xs = g xs\n",
            added,
        ),
        // The binder's annotation is the type the lambda takes values at:
        // a caller of `f` passes any list of `Int`.
        (
            "f : List Int -> Int\nf = \\(xs : List nz) => 0\n",
            "the annotation adds a refinement inside the argument of `List`, which the values \
             given to the lambda are not checked against",
        ),
        (
            "f : IO Int -> IO nz\nf m = m\n",
            "a refinement inside the argument of `IO` cannot be added without checking \
             the result",
        ),
        (
            "f : Pred nz -> Pred Int\nf p = p\n",
            "`Pred` takes in values of its argument (it is contravariant there): a \
             refinement inside the argument cannot be forgotten",
        ),
        (
            "f : Endo Int -> Endo nz\nf e = e\n",
            "`Endo` is invariant in its argument (values of it may go both in and \
             out): the refinements inside the argument must be the same",
        ),
        (
            "f : Endo nz -> Endo Int\nf e = e\n",
            "`Endo` is invariant in its argument (values of it may go both in and \
             out): the refinements inside the argument must be the same",
        ),
    ];
    for (src, note) in rejected {
        let (e, _) = elab_with(&coerce_prelude(), &format!("{defs}{src}"));
        let d = e
            .diags
            .iter()
            .find(|d| d.code.as_deref() == Some("E1200"))
            .unwrap_or_else(|| panic!("{src}: {:?}", codes(&e)));
        assert!(d.notes.iter().any(|n| n == note), "{src}: {d:?}");
    }
}

/// With `strict_refinements`, the unifier compares the refinements in the
/// arguments of a constructor exactly too (BUG-0080): a value at the type
/// level (an index) that holds a type, as the parameter of `MkProxy`, is
/// not the one that holds its base. The loose comparison (the checker's,
/// Lint's) unfolds the refinement as before.
#[test]
fn constructor_arguments_compare_refinements_exactly() {
    let p = ok_with(
        &coerce_prelude(),
        "module Main\n\
         nz : Type\n\
         nz = {d : Int | primLeInt 1 d}\n\
         data Proxy (a : Type) = MkProxy\n",
    );
    let g = |n: &str| tt::GName(p.names.iter().position(|x| x == n).expect(n) as u32);
    let global = |n: &str| tt::Val::Neutral(tt::Head::Global(g(n)), Vec::new());
    let proxy = |a: &str| tt::Val::Con(g("Main.MkProxy"), vec![global(a)]);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let loose = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let strict = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel).with_strict_refinements();
    let (nz, int) = (proxy("Main.nz"), proxy("Prelude.Int"));
    assert!(loose.unify(0, &nz, &int).is_ok());
    assert!(strict.unify(0, &nz, &int).is_err());
    assert!(strict.unify(0, &nz, &proxy("Main.nz")).is_ok());
}

/// The result of a function is unified with the expected type before its
/// arguments are checked (F2, BUG-0080) only where the expected type has a
/// refinement inside an argument at a covariant or an invariant place. At
/// a contravariant one (`Pred nz`), a result without it may be used as it
/// is; unified first, it would check the arguments against the refinement
/// (a mark on `n`, which nothing proves; review of S1). At an invariant
/// one (`Endo nz`), it must be the same, so the argument is checked.
#[test]
fn results_are_unified_first_where_refinements_are_taken_out() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                data Pred a = MkPred (a -> Bool)\n\
                data Endo a = MkEndo (a -> a)\n\
                holds : Pred a -> a -> Bool\n\
                holds (MkPred p) x = p x\n\
                always : a -> Pred a\n\
                always x = MkPred (\\y => True)\n\
                ask : a -> Pred (Pred a)\n\
                ask x = MkPred (\\p => holds p x)\n\
                constant : a -> Endo a\n\
                constant x = MkEndo (\\y => x)\n";
    let p = ok_with(
        &coerce_prelude(),
        &format!(
            "{defs}f : Int -> Pred nz\nf n = always n\n\
             g : Int -> Endo nz\ng n = constant n\n\
             h : Int -> Pred (Pred nz)\nh n = always (always n)\n\
             k : Int -> Pred (Pred nz)\nk n = ask n\n"
        ),
    );
    let out = tt::print_program(&p);
    assert!(!body_of(&out, "f").contains("primRefine"), "{out}");
    assert!(body_of(&out, "g").contains("primRefine"), "{out}");
    // Contravariant twice is covariant: the result of the outer `always`
    // is unified first, and its argument `always n`, a `Pred Int`, is used
    // as a `Pred nz` as it is. The predicate that `ask n` makes gives `n`
    // to a `Pred nz`: `n` is checked.
    assert!(!body_of(&out, "h").contains("primRefine"), "{out}");
    assert!(body_of(&out, "k").contains("primRefine"), "{out}");
}

/// The first E1200 of `src` (after `defs`), elaborated with coercions.
fn first_mismatch(defs: &str, src: &str) -> Diagnostic {
    let (e, _) = elab_with(&coerce_prelude(), &format!("{defs}{src}"));
    e.diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{src}: {:?}", codes(&e)))
        .clone()
}

/// The annotation of a lambda's parameter takes the values that the
/// callers give, of the parameter type where the lambda is used
/// (BUG-0080), but a mismatch is shown the usual way round: expected, that
/// type; found, the annotation, with a note on the annotation and a help
/// that fits it (review of S1).
#[test]
fn annotations_are_shown_the_usual_way_round() {
    let defs = "module Main\nnz : Type\nnz = {d : Int | primLeInt 1 d}\n";
    let d = first_mismatch(defs, "f : Int -> Int\nf = \\(x : Bool) => 0\n");
    assert_eq!(d.notes[..2], ["expected `Int`", "   found `Bool`"], "{d:?}");
    let d = first_mismatch(defs, "f : List Int -> Int\nf = \\(xs : List nz) => 0\n");
    assert_eq!(
        d.notes,
        [
            "expected `List Int`",
            "   found `List nz`",
            "the annotation adds a refinement inside the argument of `List`, which the values \
             given to the lambda are not checked against"
        ],
        "{d:?}"
    );
    assert_eq!(
        d.help,
        ["annotate the parameter with `List Int`, the type that it has where the lambda is used"],
        "{d:?}"
    );
}

/// The first value given for a type variable decides it (BUG-0080): in
/// `appendL xs ws`, `xs : List nz` makes it `nz`, and `ws : List Int`
/// cannot then be used as a `List nz` (E1200, with a note on where the
/// refined type comes from), while `appendL ws xs` is a `List Int` (review
/// of S1).
#[test]
fn the_first_value_decides_a_type_variable() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                appendL : List a -> List a -> List a\n\
                appendL Nil ys = ys\n\
                appendL (x :: xs) ys = x :: appendL xs ys\n";
    let sig = "f : List nz -> List Int -> List Int\n";
    ok_with(
        &coerce_prelude(),
        &format!("{defs}{sig}f xs ws = appendL ws xs\n"),
    );
    let d = first_mismatch(defs, &format!("{sig}f xs ws = appendL xs ws\n"));
    for note in [
        "a refinement inside the argument of `List` cannot be added without checking the \
         elements",
        "the refined type there is what a type variable was solved to before this value was \
         checked: by an earlier value, or by the type that the result is used at",
    ] {
        assert!(d.notes.iter().any(|n| n == note), "{d:?}");
    }
    assert!(
        d.help[0].starts_with("if the refinement is not wanted there"),
        "{d:?}"
    );
    // Without a type variable, the note is not given.
    let d = first_mismatch(defs, "f : List Int -> List nz\nf xs = xs\n");
    assert!(
        !d.notes.iter().any(|n| n.contains("type variable")),
        "{d:?}"
    );
}

/// A type alias of a type former applied to arguments is compared by
/// variance against a meta applied to arguments, as the type former is
/// (review of S1): `ret nzs` (the result type `?m (List nz)` of a method)
/// is a `myIO (List Int)`, as it is an `IO (List Int)`.
#[test]
fn aliases_of_type_formers_take_applied_metas() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                myIO : Type -> Type\n\
                myIO a = IO a\n\
                trait Ret (m : Type -> Type) where\n  ret : a -> m a\n\
                impl Ret IO where\n  ret x = pure x\n\
                nzs : List nz\n\
                nzs = 1 :: Nil\n";
    for src in [
        "f : IO (List Int)\nf = ret nzs\n",
        "f : myIO (List Int)\nf = ret nzs\n",
    ] {
        ok_with(&coerce_prelude(), &format!("{defs}{src}"));
    }
    let d = first_mismatch(defs, "g : myIO (List Int) -> myIO (List nz)\ng m = m\n");
    assert!(
        d.notes.iter().any(|n| n
            == "a refinement inside the argument of `List` cannot be added without checking \
                the elements"),
        "{d:?}"
    );
}

/// [`coerce_prelude`] with a trait over numbers (`Add`, implemented for
/// `Int`) and `sumL : Add a => a -> List a -> a` (BUG-0081, BUG-0114).
fn trait_prelude() -> String {
    format!(
        "{}\
         trait Add a where\n\
         \x20 add : a -> a -> a\n\
         impl Add Int where\n\
         \x20 add x y = primAddInt x y\n\
         sumL : Add a => a -> List a -> a\n\
         sumL z Nil = z\n\
         sumL z (x :: xs) = add x (sumL z xs)\n",
        coerce_prelude()
    )
}

/// The implicit argument that the global `g` is first applied to in the
/// body of the definition `def` of `p`.
fn implicit_arg_of(p: &tt::Program, def: &str, g: &str) -> String {
    let find = |n: &str| {
        let i = p
            .names
            .iter()
            .position(|x| x == n)
            .unwrap_or_else(|| panic!("no `{n}`"));
        tt::GName(i as u32)
    };
    let (d, head) = (find(def), find(g));
    let tt::Global::Def { body: Some(b), .. } = p.get(d) else {
        panic!("`{def}` has no body");
    };
    let mut found = None;
    tt::term_any(b, &mut |t| match t {
        tt::Term::App(f, a, tt::Icit::Impl) if matches!(&**f, tt::Term::Global(h) if *h == head) => {
            found = Some(tt::print_term(p, &mut Vec::new(), a, p.notation()));
            true
        }
        _ => false,
    });
    found.unwrap_or_else(|| panic!("`{def}` does not apply `{g}`"))
}

/// The type that a trait constraint is about is a base type where the
/// function is applied (BUG-0081): `sumL 1 ys` with `ys` a list of refined
/// values instantiates `a` to `Int`, so its result is an `Int` that `pos`
/// checks, not a refined value that would be trusted (`sumL` makes new
/// values with `add`). Also with the refinement written through a type
/// alias, an alias of it, and inside the argument of a function whose
/// result is a list. A function without a constraint keeps the refined
/// type (`idL`).
#[test]
fn trait_constrained_metas_take_base_types() {
    let p = ok_with(
        &trait_prelude(),
        "module Main\n\
         nz : Type\n\
         nz = {d : Int | primLeInt 1 d}\n\
         nz2 : Type\n\
         nz2 = nz\n\
         pos : {d : Int | primLeInt 1 d} -> Int\n\
         pos d = d\n\
         idL : List a -> List a\n\
         idL xs = xs\n\
         g : Add a => List a -> List a\n\
         g xs = xs\n\
         direct : List ({d : Int | primLeInt 1 d}) -> Int\n\
         direct ys = pos (sumL 1 ys)\n\
         alias : List nz -> Int\n\
         alias ys = pos (sumL 1 ys)\n\
         alias2 : List nz2 -> Int\n\
         alias2 ys = pos (sumL 1 ys)\n\
         nested : List nz -> List Int\n\
         nested ys = g ys\n\
         kept : List nz -> List nz\n\
         kept ys = idL ys\n",
    );
    for def in ["direct", "alias", "alias2"] {
        assert_eq!(
            implicit_arg_of(&p, &format!("Main.{def}"), "Prelude.sumL"),
            "Int",
            "{def}"
        );
    }
    assert_eq!(implicit_arg_of(&p, "Main.nested", "Main.g"), "Int");
    let kept = implicit_arg_of(&p, "Main.kept", "Main.idL");
    assert!(kept == "nz" || kept.contains("primLeInt 1"), "{kept}");
    // The result of `sumL` is checked where `pos` needs the refinement.
    let out = tt::print_program(&p);
    for def in ["direct", "alias", "alias2"] {
        let body = body_of(&out, def);
        assert!(
            body.starts_with("\\ys => pos (primRefine (\\d => primLeInt 1 d) ")
                && body.ends_with(" (sumL 1 ys))"),
            "{out}"
        );
    }
}

/// A type that a trait constraint is about takes no refinement (BUG-0081):
/// a list of refined values made by a function with the constraint is not
/// such a list (E1200 with the note on adding a refinement inside `List`),
/// nor is a refined type the argument of an invariant data type there, and
/// the value of a method used as a refined type is E1200 with the note on
/// the constraint.
#[test]
fn trait_constrained_metas_take_no_refinements() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                g : Add a => List a -> List a\n\
                g xs = xs\n\
                data Cell a = MkCell (a -> a) a\n\
                useCell : Add a => Cell a -> Int\n\
                useCell c = 0\n\
                trait Dflt t where\n\
                \x20 dflt : t\n\
                impl Dflt (List Int) where\n\
                \x20 dflt = 1 :: Nil\n";
    let first = |src: &str| {
        let (e, _) = elab_with(&trait_prelude(), &format!("{defs}{src}"));
        e.diags
            .iter()
            .find(|d| d.code.as_deref() == Some("E1200"))
            .unwrap_or_else(|| panic!("{src}: {:?}", codes(&e)))
            .clone()
    };
    let d = first("k : List nz -> List nz\nk ys = g ys\n");
    assert!(
        d.notes.iter().any(|n| n
            == "a refinement inside the argument of `List` cannot be added without checking \
                the elements"),
        "{d:?}"
    );
    let d = first("c : Cell nz -> Int\nc x = useCell x\n");
    assert!(
        d.notes.iter().any(|n| n.starts_with(
            "a type here is what the constraint `Add` of `useCell` is about: such a type has \
             no refinements"
        )),
        "{d:?}"
    );
    let d = first("firstNZ : List nz\nfirstNZ = dflt\n");
    assert!(
        d.notes
            .iter()
            .any(|n| n.contains("what the constraint `Dflt` of `dflt` is about")),
        "{d:?}"
    );
}

/// A meta that only the refinement of a function value solves gets the
/// base type by default when a trait constraint is about it (BUG-0081,
/// open item 30): `pos` is then used at `Int -> Int`, a coercion whose
/// mark `cirkalang-check` proves or checks. Without the constraint
/// (`free`), the meta gets the refined type by default; with the parameter
/// of the lambda annotated with the refinement, the meta is the refined
/// type. Then `pos` needs no coercion.
#[test]
fn trait_constrained_defaults_are_base_types() {
    let p = ok_with(
        &trait_prelude(),
        "module Main\n\
         pos : {d : Int | primLeInt 1 d} -> Int\n\
         pos d = d\n\
         both : (a -> b) -> (a -> c) -> a -> Pair b c\n\
         both f g x = MkPair (f x) (g x)\n\
         first : Pair b c -> b\n\
         first (MkPair x _) = x\n\
         plain : Int\n\
         plain = first (both pos (\\d => add d d) 5)\n\
         free : Int\n\
         free = first (both pos (\\d => d) 5)\n\
         annotated : Int\n\
         annotated = first (both pos (\\(d : {d : Int | primLeInt 1 d}) => add d d) 5)\n",
    );
    assert_eq!(
        coerced_sites(&p),
        [(
            "Main.plain".into(),
            Some("d".into()),
            false,
            "Main.pos".into()
        )]
    );
    assert_eq!(implicit_arg_of(&p, "Main.plain", "Main.both"), "Int");
    assert_eq!(
        implicit_arg_of(&p, "Main.free", "Main.both"),
        "{d : Int | primLeInt 1 d}"
    );
}

/// Refinements never choose instances (BUG-0114): a refinement in the head
/// of an `impl` (written directly or inside an argument), in a constraint
/// of an `impl` or of a function, or in a supertrait is E1263, also through
/// a type alias or an alias of it, whose body is known only after the
/// signatures. A type alias cannot be used in the head of an `impl` at all
/// (E1121). A constraint that a refined type reaches only through an
/// explicit argument (`late`) is E1263 where the instance is chosen. The
/// same traits on base types are fine, also with refined values.
#[test]
fn refinements_do_not_choose_instances() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                nz2 : Type\n\
                nz2 = nz\n\
                trait Consume t where\n\
                \x20 consume : t -> Int\n";
    let only = |src: &str, label: &str| {
        let (e, _) = elab_with(&trait_prelude(), &format!("{defs}{src}"));
        let ds: Vec<&Diagnostic> = e
            .diags
            .iter()
            .filter(|d| d.code.as_deref() == Some("E1263"))
            .collect();
        assert!(e.program.is_none(), "{src}");
        assert_eq!(ds.len(), 1, "{src}: {:?}", codes(&e));
        let d = ds[0];
        assert_eq!(d.message, "a refined type cannot choose an instance");
        assert!(d.labels.iter().any(|l| l.message == label), "{src}: {d:?}");
        assert!(
            d.notes
                .iter()
                .any(|n| n.starts_with("instances are chosen by base types")),
            "{src}: {d:?}"
        );
        d.clone()
    };
    let head = "a refinement in the head of an `impl`";
    let d = only(
        "impl Consume ({d : Int | primLeInt 1 d}) where\n\
         \x20 consume d = d\n",
        head,
    );
    assert!(
        d.help[0].starts_with("write the base type `Int` here"),
        "{d:?}"
    );
    only(
        "impl Consume (List ({d : Int | primLeInt 1 d})) where\n\x20 consume d = 0\n",
        head,
    );
    only(
        "data Box a = MkBox a\n\
         impl Consume ({d : Int | primLeInt 1 d}) => Consume (Box a) where\n\
         \x20 consume b = 0\n",
        "a refinement in a constraint of an `impl`",
    );
    let constraint = "a refinement in a constraint";
    only("f : Consume (List nz) => Int\nf = 0\n", constraint);
    only("f : Consume nz2 => Int\nf = 0\n", constraint);
    only(
        "trait Consume (List ({d : Int | primLeInt 1 d})) => Bad a where\n\x20 bad : a -> Int\n",
        "a refinement in a supertrait",
    );
    // Where the instance for the base type is chosen (without one, the
    // goal is not met: E1253).
    let d = only(
        "impl Add (List Int) where\n\
         \x20 add x y = x\n\
         late : (x : a) -> Add a => a\n\
         late x = add x x\n\
         useL : List nz -> List nz\n\
         useL ys = late ys\n",
        "the instance for `Add (List nz)` is chosen here",
    );
    assert_eq!(
        d.help,
        [
            "use `List Int` instead of `List nz` here, and check the refinement where it is \
          needed (with `if`)"
        ]
    );
    // A type alias cannot be used in the head of an `impl` (nor in a
    // supertrait) at all: its type is not known there (E1121). Nor can a
    // function in the refinement of a supertrait, which is then not
    // reported again (its predicate is an error).
    for src in [
        "impl Consume nz where\n\x20 consume d = d\n",
        "isPos : Int -> Bool\n\
         isPos d = primLeInt 1 d\n\
         trait Consume ({d : Int | isPos d}) => Bad a where\n\x20 bad : a -> Int\n",
    ] {
        let (e, _) = elab_with(&trait_prelude(), &format!("{defs}{src}"));
        let found = codes(&e);
        assert!(
            found.iter().any(|c| c.starts_with("E1121"))
                && !found.iter().any(|c| c.starts_with("E1263")),
            "{src}: {found:?}"
        );
    }
    ok_with(
        &trait_prelude(),
        &format!(
            "{defs}impl Consume Int where\n\
             \x20 consume d = d\n\
             f : Consume Int => nz -> Int\n\
             f x = consume x\n\
             g : List nz -> Int\n\
             g ys = sumL 0 ys\n"
        ),
    );
}

/// A function on types that is not applied to all its parameters has the
/// refinements of its body (review of BUG-0114): `Wrap nzOf`, with `nzOf _
/// = {d : Int | primLeInt 1 d}`, is a refined type. Before, `dflt` at `Wrap
/// nzOf` chose `impl Dflt (Wrap f)`, whose constraint `Dflt (f Int)` became
/// `Dflt Int`: `MkWrap 0` was taken for a value whose field has the
/// refinement. Now the type that the constraint of `dflt` is about takes
/// no such type (E1200), and a constraint written with it is E1263. A
/// function on types without refinements (`plainOf`) is not refined.
#[test]
fn refinements_in_type_functions_choose_no_instances() {
    let defs = "module Main\n\
                trait Dflt t where\n\
                \x20 dflt : t\n\
                impl Dflt Int where\n\
                \x20 dflt = 0\n\
                data Wrap (f : Type -> Type) = MkWrap (f Int)\n\
                impl {f : Type -> Type} -> Dflt (f Int) => Dflt (Wrap f) where\n\
                \x20 dflt = MkWrap dflt\n\
                nzOf : Type -> Type\n\
                nzOf _ = {d : Int | primLeInt 1 d}\n\
                plainOf : Type -> Type\n\
                plainOf _ = Int\n";
    let (e, _) = elab_with(
        &trait_prelude(),
        &format!("{defs}w : Wrap nzOf\nw = dflt\n"),
    );
    assert!(e.program.is_none(), "{:?}", codes(&e));
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.notes
            .iter()
            .any(|n| n.contains("what the constraint `Dflt` of `dflt` is about")),
        "{d:?}"
    );
    let (e, _) = elab_with(
        &trait_prelude(),
        &format!("{defs}useW : Dflt (Wrap nzOf) => Int\nuseW = 1\n"),
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1263"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.labels
            .iter()
            .any(|l| l.message == "a refinement in a constraint"),
        "{d:?}"
    );
    ok_with(
        &trait_prelude(),
        &format!(
            "{defs}w : Wrap plainOf\n\
             w = dflt\n\
             useW : Dflt (Wrap plainOf) => Int\n\
             useW = 1\n"
        ),
    );
}

/// A type computed by a recursive function on types (`tuple (S n)`, which
/// unfolds to `Pair Int (tuple n)`, stuck on `n`) has no refinement when
/// the function's clauses give none: they name only the function itself
/// and types without refinements (review of BUG-0081 and BUG-0114).
/// Before, any definition of a type named in a match stuck on a variable
/// counted as a refinement: the constraint `Count (tuple n)` was E1263, and
/// `count t` an E1200 (the type that `Count` is about takes no refinement).
/// One whose clauses give a refinement (`nzs`) is still refined.
#[test]
fn recursive_type_functions_are_not_refinements() {
    let defs = "module Main\n\
                tuple : Nat -> Type\n\
                tuple Z = Unit\n\
                tuple (S n) = Pair Int (tuple n)\n\
                trait Count t where\n\
                \x20 count : t -> Int\n\
                impl Count (Pair a b) where\n\
                \x20 count p = 2\n";
    ok_with(
        &trait_prelude(),
        &format!(
            "{defs}describe : (n : Nat) -> Count (tuple n) => tuple n -> Int\n\
             describe n t = 1\n\
             size : (n : Nat) -> tuple (S n) -> Int\n\
             size n t = count t\n"
        ),
    );
    let (e, _) = elab_with(
        &trait_prelude(),
        &format!(
            "{defs}nzs : Nat -> Type\n\
             nzs Z = {{d : Int | primLeInt 1 d}}\n\
             nzs (S n) = nzs n\n\
             describeNz : (n : Nat) -> Count (nzs n) => nzs n -> Int\n\
             describeNz n t = 1\n"
        ),
    );
    assert!(
        codes(&e).iter().any(|c| c.starts_with("E1263")),
        "{:?}",
        codes(&e)
    );
}

/// The types that choose instances are checked for refinements with the
/// fuel of an item each (review of BUG-0114): one whose type alias does
/// not end (`spin (S Z)`) runs out of it, which is E1220 there, and one
/// after a last body that used up the fuel (`x`) is still checked (E1263
/// for `Add nz`). Before, they were checked with what the last body left
/// of the fuel, and running out of it read as a type without refinements,
/// with no diagnostic.
#[test]
fn instance_types_have_their_own_fuel() {
    let spin = "spin : Nat -> Type\n\
                spin Z = Int\n\
                spin (S n) = spin (S n)\n";
    let (e, sm) = elab_with(
        &trait_prelude(),
        &format!(
            "module Main\n\
             {spin}\
             f : Add (spin (S Z)) => Int\n\
             f = 1\n"
        ),
    );
    assert!(e.program.is_none(), "{:?}", codes(&e));
    assert_eq!(
        lines(&e, &sm),
        [("E1220".to_string(), 5)],
        "{:?}",
        codes(&e)
    );
    let (e, sm) = elab_with(
        &trait_prelude(),
        &format!(
            "module Main\n\
             nz : Type\n\
             nz = {{d : Int | primLeInt 1 d}}\n\
             f : Add nz => Int\n\
             f = 1\n\
             {spin}\
             x : spin (S Z)\n\
             x = 1\n"
        ),
    );
    assert_eq!(
        lines(&e, &sm),
        [("E1220".to_string(), 10), ("E1263".to_string(), 4)],
        "{:?}",
        codes(&e)
    );
}

/// Marking the metas of a trait constraint base-only stops at the stack
/// budget of the front end as running out of fuel (E1220), as the other
/// walks over types do (review of BUG-0081): the metas deeper in the type
/// would stay free to take refined types. Before, it stopped silently.
#[test]
fn base_only_marking_stops_at_the_stack_budget() {
    /// Calls `f` `n` frames deeper.
    fn deeper(n: u32, f: &dyn Fn()) {
        let pad = std::hint::black_box([0u8; 256]);
        if n == 0 {
            f();
        } else {
            deeper(n - 1, f);
        }
        std::hint::black_box(pad);
    }
    std::thread::spawn(|| {
        let p = ok("module Main\nx : Int\nx = 1\n");
        let metas = eval::Metas::default();
        let fuel = std::cell::Cell::new(eval::FUEL);
        let out_of_fuel = std::cell::Cell::new(false);
        let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
        let m = metas.fresh();
        let meta = tt::Val::Neutral(tt::Head::Meta(m), Vec::new());
        deeper(0, &|| ev.mark_base_only(0, &meta));
        assert!(metas.is_base_only(m) && !out_of_fuel.get());
        let m = metas.fresh();
        let meta = tt::Val::Neutral(tt::Head::Meta(m), Vec::new());
        // No stack left below this frame.
        cirka_diagnostics::stack::set_budget(0);
        deeper(8, &|| ev.mark_base_only(0, &meta));
        assert!(!metas.is_base_only(m) && out_of_fuel.get());
    })
    .join()
    .unwrap();
}

/// The base-only marking of BUG-0081 as it was before BUG-0126: the value
/// forced (copied) at every level, the bodies of function types and lambdas
/// evaluated with a fresh variable. `Ev::mark_base_only` must mark the same
/// metas.
fn base_only_reference(ev: &eval::Ev<'_>, lvl: u32, v: &tt::Val, out: &mut HashSet<tt::MetaId>) {
    use tt::{Elim, Head, Term, Val};
    match ev.force(v.clone()) {
        Val::Neutral(h, sp) => {
            if let Head::Meta(m) = h {
                out.insert(m);
            }
            for e in &sp {
                match e {
                    Elim::App(a, _) => base_only_reference(ev, lvl, a, out),
                    Elim::Case(env, c) => {
                        for a in env.iter() {
                            base_only_reference(ev, lvl, a, out);
                        }
                        tt::term_any(&Term::Case(c.clone()), &mut |t| {
                            if let Term::Meta(m) | Term::InsertedMeta(m, _) = t {
                                let mv = Val::Neutral(Head::Meta(*m), Vec::new());
                                base_only_reference(ev, lvl, &mv, out);
                            }
                            false
                        });
                    }
                }
            }
        }
        Val::Data(_, args) => {
            for (a, _) in &args {
                base_only_reference(ev, lvl, a, out);
            }
        }
        Val::Con(_, args) => {
            for a in &args {
                base_only_reference(ev, lvl, a, out);
            }
        }
        Val::Pi(_, _, _, a, c) | Val::Lam(_, _, _, a, c) => {
            base_only_reference(ev, lvl, &a, out);
            base_only_reference(ev, lvl + 1, &ev.inst(&c, Val::var(lvl)), out);
        }
        _ => {}
    }
}

/// Values and terms for the tests of the base-only marking (BUG-0126).
mod mark {
    use crate::tt::{Alt, Case, Closure, Elim, GName, Head, Icit, MetaId, Mult, Term, Val};
    use std::rc::Rc;

    pub fn meta(m: MetaId) -> Val {
        Val::Neutral(Head::Meta(m), Vec::new())
    }

    /// `?m a…`.
    pub fn applied(m: MetaId, args: Vec<Val>) -> Val {
        let sp = args.into_iter().map(|a| Elim::App(a, Icit::Expl)).collect();
        Val::Neutral(Head::Meta(m), sp)
    }

    pub fn closure(env: Vec<Val>, body: Term) -> Closure {
        let body = Rc::new(body);
        Closure { env, body }
    }

    /// `\x => body`, `body` in `env` extended with `x`.
    pub fn lam(env: Vec<Val>, body: Term) -> Val {
        let c = closure(env, body);
        Val::Lam("x".into(), Mult::Many, Icit::Expl, Rc::new(Val::Type), c)
    }

    /// `(x : dom) -> body`, `body` in `env` extended with `x`.
    pub fn pi(dom: Val, env: Vec<Val>, body: Term) -> Val {
        let c = closure(env, body);
        Val::Pi("x".into(), Mult::Many, Icit::Expl, Rc::new(dom), c)
    }

    pub fn app(f: Term, args: Vec<Term>) -> Term {
        let app = |f, a| Term::App(Rc::new(f), Rc::new(a), Icit::Expl);
        args.into_iter().fold(f, app)
    }

    pub fn tpi(dom: Term, body: Term) -> Term {
        let (dom, body) = (Rc::new(dom), Rc::new(body));
        Term::Pi("y".into(), Mult::Many, Icit::Expl, dom, body)
    }

    pub fn tlam(body: Term) -> Term {
        let (dom, body) = (Rc::new(Term::Error), Rc::new(body));
        Term::Lam("y".into(), Mult::Many, Icit::Expl, dom, body)
    }

    /// `let z = v in body`.
    pub fn tlet(v: Term, body: Term) -> Term {
        let (ty, v, body) = (Rc::new(Term::Error), Rc::new(v), Rc::new(body));
        Term::Let("z".into(), Mult::Many, ty, v, body)
    }

    /// `case scrut return ret of { con => body; … }` (constructors without
    /// fields).
    pub fn case(scrut: Term, ret: Term, alts: Vec<(GName, Term)>) -> Term {
        let alts = alts
            .into_iter()
            .map(|(con, body)| Alt::Con {
                con,
                fields: Vec::new(),
                refine: Vec::new(),
                body,
            })
            .collect();
        let default = None;
        Term::Case(Rc::new(Case {
            scrut,
            ret,
            alts,
            default,
        }))
    }

    pub fn inserted(m: MetaId, mask: Vec<bool>) -> Term {
        Term::InsertedMeta(m, Rc::new(mask))
    }
}

/// Marks `v` with `Ev::mark_base_only` and with the reference walk
/// ([`base_only_reference`]), and checks that the same metas are base-only.
fn same_marks(ev: &eval::Ev<'_>, metas: &eval::Metas, seen: &mut HashSet<tt::MetaId>, v: &tt::Val) {
    base_only_reference(ev, 0, v, seen);
    ev.mark_base_only(0, v);
    assert_eq!(*metas.base_only.borrow(), *seen, "{v:?}");
}

/// The globals of a program by name.
fn globals(p: &tt::Program) -> impl Fn(&str) -> tt::GName + '_ {
    |name| tt::GName(p.names.iter().position(|n| n == name).expect(name) as u32)
}

/// The base-only marking reads closures in place (BUG-0126): the bodies of
/// function types and lambdas are walked as terms, and evaluated only where
/// evaluation may drop a part of them. It marks the metas that walking the
/// evaluated bodies marked (BUG-0081): those of nested binders, of the
/// environment, of inserted metas, of every alternative of a match stuck on
/// a variable, and not those that an application of a lambda, a match on a
/// constructor or a `let` drops.
#[test]
fn base_only_marking_of_closures_is_unchanged() {
    use mark::*;
    use tt::{Term, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let mut seen = HashSet::new();
    let mut check = |v: &Val| same_marks(&ev, &metas, &mut seen, v);
    let pair = || Term::Global(g("Prelude.Pair"));
    let int = || Term::Global(g("Prelude.Int"));
    let (tru, fls) = (g("Prelude.True"), g("Prelude.False"));
    let [a, b, c, d, e, f, r, t, u, r2, t2, u2, l, k] = [(); 14].map(|_| metas.fresh());
    // Nested function types: `(x : ?a) -> (y : ?b) -> Pair ?c x`.
    let body = app(pair(), vec![Term::Meta(c), Term::Var(1)]);
    check(&pi(meta(a), Vec::new(), tpi(Term::Meta(b), body)));
    // The environment and an inserted meta: `\x => Pair ?d (?e ?d x)`.
    let body = app(pair(), vec![Term::Var(1), inserted(e, vec![true, true])]);
    check(&lam(vec![meta(d)], body));
    // A lambda of the environment that drops its argument: `(\_ => Int) ?f`.
    let body = app(Term::Var(1), vec![Term::Meta(f)]);
    check(&lam(vec![lam(Vec::new(), int())], body));
    // A match on a constructor of the environment selects one alternative.
    let alts = vec![(tru, Term::Meta(t)), (fls, Term::Meta(u))];
    let body = case(Term::Var(1), Term::Meta(r), alts);
    check(&lam(vec![Val::Con(tru, Vec::new())], body));
    // A match stuck on the bound variable: every alternative.
    let alts = vec![(tru, Term::Meta(t2)), (fls, Term::Meta(u2))];
    let body = tlam(case(Term::Var(1), Term::Meta(r2), alts));
    check(&lam(Vec::new(), body));
    // A `let` whose value is not used: `\x => let z = ?l in x`.
    check(&lam(Vec::new(), tlet(Term::Meta(l), Term::Var(1))));
    // An unsolved meta of the environment applied: `\x y => ?k x y`.
    let body = tlam(app(Term::Var(2), vec![Term::Var(1), Term::Var(0)]));
    check(&lam(vec![meta(k)], body));
    for m in [a, b, c, d, e, t, r2, t2, u2, k] {
        assert!(metas.is_base_only(m), "?{m}");
    }
    for m in [f, r, u, l] {
        assert!(!metas.is_base_only(m), "?{m}");
    }
    assert!(!out_of_fuel.get());
}

/// Solved metas are looked through (BUG-0081), and the solution of each is
/// walked once (BUG-0126): chains of solved metas, a solution that several
/// metas have or that is met several times, a solution applied to
/// arguments that it drops or that select one alternative of a match.
#[test]
fn base_only_marking_through_solutions_is_unchanged() {
    use mark::*;
    use tt::{Icit, Term, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let mut seen = HashSet::new();
    let mut check = |v: &Val| same_marks(&ev, &metas, &mut seen, v);
    let solve = |m: tt::MetaId, v: Val| metas.sol.borrow_mut()[m as usize] = Some(v);
    let pair = || Term::Global(g("Prelude.Pair"));
    let int = || Term::Global(g("Prelude.Int"));
    let list = |a: Val| Val::Data(g("Prelude.List"), vec![(a, Icit::Expl)]);
    let (tru, fls) = (g("Prelude.True"), g("Prelude.False"));
    let con_true = || Val::Con(tru, Vec::new());
    let [s1, s2, w, h1, h2, x1, kk, q, sel, e1, e2, sel2, e3, e4] = [(); 14].map(|_| metas.fresh());
    // A chain: `?s1 := ?s2`, `?s2 := List ?w`.
    solve(s1, meta(s2));
    solve(s2, list(meta(w)));
    check(&meta(s1));
    // The same solution for two metas, met several times.
    solve(h1, list(meta(x1)));
    solve(h2, list(meta(x1)));
    let both = vec![(meta(h1), Icit::Expl), (meta(h2), Icit::Expl)];
    check(&Val::Data(g("Prelude.Pair"), both));
    let body = app(pair(), vec![Term::Meta(h1), inserted(h2, vec![true])]);
    check(&lam(Vec::new(), body));
    // A solution that drops its argument: `?kk := \_ => Int`.
    solve(kk, lam(Vec::new(), int()));
    check(&applied(kk, vec![meta(q)]));
    check(&meta(kk));
    check(&applied(kk, vec![meta(q)]));
    check(&applied(kk, vec![Val::var(0)]));
    // A solution that matches on its argument: applied to a constructor,
    // one alternative; alone or applied to a variable, all.
    let select = |a, b| {
        let alts = vec![(tru, Term::Meta(a)), (fls, Term::Meta(b))];
        lam(Vec::new(), case(Term::Var(0), Term::Error, alts))
    };
    solve(sel, select(e1, e2));
    check(&applied(sel, vec![con_true()]));
    assert!(metas.is_base_only(e1) && !metas.is_base_only(e2));
    check(&meta(sel));
    check(&applied(sel, vec![Val::var(0)]));
    check(&lam(Vec::new(), inserted(sel, vec![true])));
    // In a closure, applied to a constructor of the environment, before and
    // after the solution was walked alone.
    solve(sel2, select(e3, e4));
    check(&lam(
        vec![con_true()],
        app(Term::Meta(sel2), vec![Term::Var(1)]),
    ));
    check(&lam(vec![con_true()], inserted(sel2, vec![true])));
    assert!(metas.is_base_only(e3) && !metas.is_base_only(e4));
    check(&lam(Vec::new(), app(Term::Meta(sel2), vec![Term::Var(0)])));
    for m in [w, x1, e1, e2, e3, e4] {
        assert!(metas.is_base_only(m), "?{m}");
    }
    for m in [s1, s2, h1, h2, kk, q, sel, sel2] {
        assert!(!metas.is_base_only(m), "?{m}");
    }
    assert!(!out_of_fuel.get());
}

/// A meta solved after the marking (BUG-0126): the solution of a base-only
/// meta is marked when it is solved, so walking a value again that the
/// meta is in marks nothing new; a meta solved before it was base-only has
/// its solution walked where it is met.
#[test]
fn base_only_marking_of_metas_solved_later_is_unchanged() {
    use mark::*;
    use tt::{Icit, Term, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let mut seen = HashSet::new();
    let list = |a: Val| Val::Data(g("Prelude.List"), vec![(a, Icit::Expl)]);
    let int = Val::Neutral(tt::Head::Global(g("Prelude.Int")), Vec::new());
    let [a, ga, c, n] = [(); 4].map(|_| metas.fresh());
    // Solves `m` by unification, and marks its solution in the reference
    // when `m` is base-only (as `Ev::solve` did).
    let solve = |m: tt::MetaId, v: Val, seen: &mut HashSet<tt::MetaId>| {
        ev.unify(0, &meta(m), &v).expect("unifies");
        if seen.contains(&m) {
            base_only_reference(&ev, 0, &metas.get(m).unwrap(), seen);
        }
        assert_eq!(*metas.base_only.borrow(), *seen, "?{m}");
    };
    let pair = Term::Global(g("Prelude.Pair"));
    let v = lam(Vec::new(), app(pair, vec![Term::Meta(a), Term::Var(0)]));
    same_marks(&ev, &metas, &mut seen, &v);
    solve(a, list(meta(ga)), &mut seen);
    assert!(metas.is_base_only(ga));
    same_marks(&ev, &metas, &mut seen, &v);
    solve(ga, int, &mut seen);
    same_marks(&ev, &metas, &mut seen, &v);
    // Solved before it is met: neither it nor the metas of its solution are
    // base-only, until a value that has it is marked.
    solve(c, list(meta(n)), &mut seen);
    assert!(!metas.is_base_only(n));
    same_marks(&ev, &metas, &mut seen, &applied(c, Vec::new()));
    assert!(metas.is_base_only(n) && !metas.is_base_only(c) && !out_of_fuel.get());
}

/// A walk of a solution cut at the stack budget (out of fuel, E1220) does
/// not remember the solution as walked (`Metas::base_marked`, BUG-0126):
/// the next walk, with the budget back, walks it again and marks the metas
/// deep in it.
#[test]
fn cut_base_only_walk_leaves_the_solution_unmarked() {
    /// Calls `f` `n` frames deeper.
    fn deeper(n: u32, f: &dyn Fn()) {
        let pad = std::hint::black_box([0u8; 256]);
        if n == 0 {
            f();
        } else {
            deeper(n - 1, f);
        }
        std::hint::black_box(pad);
    }
    let run = || {
        use mark::*;
        use tt::{Icit, Val};
        let p = ok("x : Int\nx = 1\n");
        let g = globals(&p);
        let metas = eval::Metas::default();
        let fuel = std::cell::Cell::new(eval::FUEL);
        let out_of_fuel = std::cell::Cell::new(false);
        let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
        let [s, w] = [(); 2].map(|_| metas.fresh());
        // `?s := List (List (… ?w))`, deeper than the budget below.
        let mut sol = meta(w);
        for _ in 0..2000 {
            sol = Val::Data(g("Prelude.List"), vec![(sol, Icit::Expl)]);
        }
        metas.sol.borrow_mut()[s as usize] = Some(sol);
        // The budget ends a few frames below this one: the walk starts, and
        // stops before it reaches `?w`.
        deeper(8, &|| cirka_diagnostics::stack::set_budget(0));
        ev.mark_base_only(0, &meta(s));
        assert!(out_of_fuel.get() && !metas.is_base_only(w));
        assert!(!metas.base_marked.borrow().contains(&s));
        // With the budget back, the solution is walked again.
        cirka_diagnostics::stack::set_budget(32 << 20);
        out_of_fuel.set(false);
        ev.mark_base_only(0, &meta(s));
        assert!(!out_of_fuel.get() && metas.is_base_only(w));
        assert!(metas.base_marked.borrow().contains(&s));
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(run)
        .unwrap()
        .join()
        .unwrap();
}

/// The skip of a walked solution applied to variables (BUG-0126) when a
/// meta of the solution is solved later by unification: the solution of
/// that meta was marked when it was solved, so skipping marks what the walk
/// would.
#[test]
fn base_only_skip_after_a_meta_of_the_solution_is_solved() {
    use mark::*;
    use tt::{Icit, Term, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let mut seen = HashSet::new();
    let (tru, fls) = (g("Prelude.True"), g("Prelude.False"));
    let [sel, e1, e2, z] = [(); 4].map(|_| metas.fresh());
    // `?sel := \x => case x of { True => ?e1; False => ?e2 }`.
    let alts = vec![(tru, Term::Meta(e1)), (fls, Term::Meta(e2))];
    let sol = lam(Vec::new(), case(Term::Var(0), Term::Error, alts));
    metas.sol.borrow_mut()[sel as usize] = Some(sol);
    same_marks(&ev, &metas, &mut seen, &meta(sel));
    assert!(metas.base_marked.borrow().contains(&sel));
    // `?e2 := List ?z` by unification: `?e2` is base-only, so its solution
    // is marked (as the reference walk did in `Ev::solve`).
    let list = Val::Data(g("Prelude.List"), vec![(meta(z), Icit::Expl)]);
    ev.unify(0, &meta(e2), &list).expect("unifies");
    base_only_reference(&ev, 0, &metas.get(e2).unwrap(), &mut seen);
    assert_eq!(*metas.base_only.borrow(), seen);
    same_marks(&ev, &metas, &mut seen, &applied(sel, vec![Val::var(0)]));
    assert!(metas.is_base_only(z) && !out_of_fuel.get());
}

/// [`trait_prelude`] with `Num` (whose `fromInt` gives the literals of
/// other types) and `Send`.
fn num_prelude() -> String {
    format!(
        "{}\
         trait Num a where\n\
         \x20 fromInt : Int -> a\n\
         impl Num Int where\n\
         \x20 fromInt n = n\n\
         trait Send (a : LType)\n",
        trait_prelude()
    )
}

/// Literals of types with a refinement inside (BUG-0114, review): one
/// whose base type has a `Num` instance (`Box Int`) is E1263, and one whose
/// base type has none (`List Int`) is the type mismatch it was before (not
/// an E1263 whose help, `use List Int`, would not compile either). A
/// literal whose `Num` goal waits for a meta (`5` at `Box ?a`) makes the
/// meta base-only, as a constraint of a function does: `boxWith 5 x`
/// instantiates `a` to `Int`, and `x` is used as an `Int` (otherwise `a`
/// would be `nz`, and the instance for `Box Int` chosen for `Box nz`).
#[test]
fn literal_goals_and_refinements() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                data Box a = MkBox a\n\
                impl Num (Box Int) where\n\
                \x20 fromInt n = MkBox n\n";
    let first = |src: &str| {
        let (e, _) = elab_with(&num_prelude(), &format!("{defs}{src}"));
        assert!(e.program.is_none(), "{src}");
        e.diags[0].clone()
    };
    let d = first("b : Box nz\nb = 5\n");
    assert_eq!(d.code.as_deref(), Some("E1263"), "{d:?}");
    assert_eq!(
        d.labels[0].message,
        "the instance for `Num (Box nz)` is chosen here"
    );
    assert_eq!(
        d.help,
        [
            "use `Box Int` instead of `Box nz` here, and check the refinement where it is needed \
          (with `if`)"
        ]
    );
    for src in ["xs : List nz\nxs = 5\n", "g : nz -> Int\ng = 5\n"] {
        let d = first(src);
        assert_eq!(d.code.as_deref(), Some("E1200"), "{src}: {d:?}");
    }
    let p = ok_with(
        &num_prelude(),
        &format!(
            "{defs}boxWith : Box a -> a -> Box a\n\
             boxWith b x = b\n\
             useIt : nz -> Box Int\n\
             useIt x = boxWith 5 x\n"
        ),
    );
    assert_eq!(implicit_arg_of(&p, "Main.useIt", "Main.boxWith"), "Int");
}

/// `Send` follows from the structure of the type (spec-v0.0.5.md §1.1): no
/// instance is chosen and it has no methods, so the type that it is about
/// keeps its refinements (review of BUG-0081): `mk 5` at `Inv nz`, an
/// invariant type, as `newMVar 5` at `IO (MVar nz)`. Before, it was
/// base-only like the type of any trait constraint, and E1200 there. With
/// another constraint (`Add`), it is base-only: the meta takes `Int`, and
/// `Inv Int` is not `Inv nz` (E1200). A refined `Send` constraint written
/// in a type is not E1263.
#[test]
fn send_constraints_keep_refined_types() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                data Inv a = MkInv (a -> a)\n\
                mk : Send a => a -> Inv a\n\
                mk x = MkInv (\\y => x)\n\
                mkA : Add a => a -> Inv a\n\
                mkA x = MkInv (\\y => add x y)\n\
                useInv : Inv nz -> Int\n\
                useInv i = 0\n";
    ok_with(
        &num_prelude(),
        &format!(
            "{defs}viaSend : Int\n\
             viaSend = useInv (mk 5)\n\
             sendNz : Send nz => Int\n\
             sendNz = 1\n"
        ),
    );
    let (e, _) = elab_with(
        &num_prelude(),
        &format!("{defs}viaAdd : Int\nviaAdd = useInv (mkA 5)\n"),
    );
    let d = e
        .diags
        .iter()
        .find(|d| d.code.as_deref() == Some("E1200"))
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    assert!(
        d.notes.iter().any(|n| n == "expected `Inv nz`")
            && d.notes.iter().any(|n| n == "   found `Inv Int`"),
        "{d:?}"
    );
}

/// Where an instance is chosen for a refined type that is not written in
/// the constraint (BUG-0114): a type given as an explicit argument is
/// E1263 there. A refinement written in a constraint of the type of a
/// trait method is reported once, where it is written, not again where the
/// method is used (review: before, only the constraints of signatures of
/// definitions were known there).
#[test]
fn use_site_refinements() {
    let defs = "module Main\n\
                nz : Type\n\
                nz = {d : Int | primLeInt 1 d}\n\
                useAt : (t : Type) -> Add t => t -> t\n\
                useAt t x = add x x\n\
                k : Int\n\
                k = useAt nz 5\n";
    let (e, _) = elab_with(&trait_prelude(), defs);
    let ds: Vec<&Diagnostic> = e
        .diags
        .iter()
        .filter(|d| d.code.as_deref() == Some("E1263"))
        .collect();
    assert_eq!(ds.len(), 1, "{:?}", codes(&e));
    assert_eq!(
        ds[0].labels[0].message,
        "the instance for `Add nz` is chosen here"
    );
    assert_eq!(
        ds[0].help,
        [
            "use `Int` instead of `nz` here, and check the refinement where it is needed \
          (with `if`)"
        ]
    );
    let (e, _) = elab_with(
        &trait_prelude(),
        "module Main\n\
         nz : Type\n\
         nz = {d : Int | primLeInt 1 d}\n\
         trait Dflt t where\n\
         \x20 dflt : t\n\
         impl Dflt (List Int) where\n\
         \x20 dflt = 1 :: Nil\n\
         trait Foo t where\n\
         \x20 foo : Dflt (List ({d : Int | primLeInt 1 d})) => t -> Int\n\
         impl Foo Int where\n\
         \x20 foo x = x\n\
         k : Int\n\
         k = foo 1\n",
    );
    let ds: Vec<&Diagnostic> = e
        .diags
        .iter()
        .filter(|d| d.code.as_deref() == Some("E1263"))
        .collect();
    assert_eq!(ds.len(), 1, "{:?}", codes(&e));
    assert_eq!(ds[0].labels[0].message, "a refinement in a constraint");
}

/// A loader whose `Prelude` is a library in the legacy syntax (the text of
/// [`PRELUDE`]) and whose other modules are libraries in the syntax `.1`.
struct LibsIn(MemLoader, cirkalang_resolve::Syntax);

impl cirkalang_resolve::Loader for LibsIn {
    fn load(&mut self, sm: &mut SourceMap, path: &[String]) -> Option<cirkalang_resolve::Source> {
        let src = self.0.load(sm, path)?;
        let syntax = if path == ["Prelude"] {
            cirkalang_resolve::Syntax::Legacy
        } else {
            self.1
        };
        Some(cirkalang_resolve::Source {
            syntax: Some((syntax, cirkalang_resolve::Chooser::Compiler)),
            ..src
        })
    }
}

/// The help of E1240 that changes the declaration of the function (it
/// names the parameter) is worded in the syntax of that declaration, and
/// the help about the call (a parameter without a name) in the syntax of
/// the call's file (ADR-162): a legacy program that passes a type to a
/// function of the libraries, which are in the v2 syntax (FEAT-0307), is
/// told in legacy words, and a v2 program that calls a legacy library in
/// v2 words.
#[test]
fn type_at_runtime_helps_are_worded_in_the_syntax_of_what_they_change() {
    use cirkalang_resolve::Syntax;
    let helps = |main: Syntax, lib: Syntax, lib_src: &str, src: &str| {
        let mut files: HashMap<String, String> = HashMap::new();
        files.insert("Prelude".into(), PRELUDE.into());
        files.insert("Lib".into(), lib_src.into());
        let mut sm = SourceMap::new();
        let id = sm.add("Main.cirka", src.to_string());
        let opts = Options {
            syntax: main,
            ..Default::default()
        };
        let mut loader = LibsIn(MemLoader(files), lib);
        let p = match resolve_program(&mut sm, id, src, &mut loader, &opts) {
            Ok(p) => p,
            Err(e) => panic!(
                "resolve errors: {:?}",
                e.iter().map(|d| &d.message).collect::<Vec<_>>()
            ),
        };
        let e = elaborate(&p);
        let (types, other): (Vec<_>, Vec<_>) = e
            .diags
            .iter()
            .filter(|d| d.is_error())
            .partition(|d| d.code.as_deref() == Some("E1240"));
        assert!(other.is_empty(), "{:?}", codes(&e));
        types.iter().map(|d| d.help.join("; ")).collect::<Vec<_>>()
    };
    let legacy_lib = "module Lib\n\
                      h : (0 k : Type) -> (a : k) -> Int\n\
                      h _ _ = 1\n\
                      konst : a -> b -> a\n\
                      konst x _ = x\n";
    let v2_lib = "module Lib;\n\
                  fn h(erased k : Type, a : k) -> Int { 1 }\n\
                  fn konst[implicit a : Type, implicit b : Type](x : a, _ : b) -> a { x }\n";
    let v2_main = |call: &str| {
        format!("module Main;\nimport Lib;\nfn main() -> IO () {{ printInt ({call}) }}\n")
    };
    let legacy_main =
        |call: &str| format!("module Main\nimport Lib\nmain : IO ()\nmain = printInt ({call})\n");
    let named = |example: &str| {
        format!("make the parameter `a` of `Lib.h` erased, {example}, or do not pass a type here")
    };
    let generic = |to: &str| {
        format!("a type exists only at compile time: use it in a type, or pass it to {to}")
    };
    // A v2 program that calls a legacy library.
    assert_eq!(
        helps(
            Syntax::V2,
            Syntax::Legacy,
            legacy_lib,
            &v2_main("h Type Int")
        ),
        [named("`(0 a : …)`")]
    );
    assert_eq!(
        helps(
            Syntax::V2,
            Syntax::Legacy,
            legacy_lib,
            &v2_main("konst 1 Int")
        ),
        [generic("an `erased` parameter")]
    );
    // A legacy program that calls a v2 library.
    assert_eq!(
        helps(
            Syntax::Legacy,
            Syntax::V2,
            v2_lib,
            &legacy_main("h Type Int")
        ),
        [named("`erased a : …`")]
    );
    assert_eq!(
        helps(
            Syntax::Legacy,
            Syntax::V2,
            v2_lib,
            &legacy_main("konst 1 Int")
        ),
        [generic("a parameter of multiplicity 0")]
    );
}

/// Elaborates `src` on a thread with a large stack whose budget is
/// `budget` bytes (as the compiler's thread declares it), returning the
/// code, start and end of each error.
fn elab_with_budget(src: String, budget: usize) -> Vec<(String, u32, u32)> {
    elab_with_budget_in(src, budget, false)
}

/// [`elab_with_budget`] in the v2 syntax (`v2`) or the legacy one.
fn elab_with_budget_in(src: String, budget: usize, v2: bool) -> Vec<(String, u32, u32)> {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            cirka_diagnostics::stack::set_budget(budget);
            let e = if v2 { elab_v2(&src) } else { elab(&src).0 };
            e.diags
                .iter()
                .filter(|d| d.is_error())
                .map(|d| {
                    let (start, end) = d.primary_span().map_or((0, 0), |s| (s.start, s.end));
                    (d.code.clone().unwrap_or_default(), start, end)
                })
                .collect()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// A long chain of operators and a long list literal do not nest in the
/// source (the parser reads them in a loop), but they nest as deeply as
/// they are long when they are elaborated. Beyond the stack budget that is
/// reported once (E1010) at the place in the expression where the budget
/// ran out, instead of overflowing the stack; the errors that the abandoned
/// elaboration would cause are not reported. With the compiler's budget
/// they elaborate (BUG-0069).
#[test]
fn chains_beyond_the_stack_budget() {
    let n = 3000;
    let chain = format!("module Main\n\nf : Int\nf = {}\n", vec!["1"; n].join(" + "));
    let list = format!(
        "module Main\n\nxs : List Int\nxs = [{}]\n",
        vec!["1"; n].join(", ")
    );
    for src in [chain, list] {
        let at = src.find(" = ").unwrap() as u32 + 3;
        let end = src.len() as u32 - 1;
        let errs = elab_with_budget(src.clone(), 1 << 20);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0, "E1010", "{errs:?}");
        assert!(at <= errs[0].1 && errs[0].2 <= end, "{errs:?}");
        assert_eq!(elab_with_budget(src, 128 << 20), vec![]);
    }
    // A list is reported at the element where the stack ran out, not at
    // the whole literal.
    let list = format!(
        "module Main\n\nxs : List Int\nxs = [{}]\n",
        vec!["1"; n].join(", ")
    );
    let errs = elab_with_budget(list, 1 << 20);
    assert_eq!(errs[0].2 - errs[0].1, 1, "{errs:?}");
    // The chain is reported inside it: where its left operands nest.
    let chain = format!("module Main\n\nf : Int\nf = {}\n", vec!["1"; n].join(" + "));
    let errs = elab_with_budget(chain.clone(), 1 << 20);
    assert!(errs[0].2 < chain.len() as u32 - 100, "{errs:?}");
}

/// A list literal elaborates in a number of steps proportional to its
/// length (BUG-0069: it took superlinear time). It is checked
/// as `x1 :: (x2 :: … Nil)`: each element takes 4 calls of `check` and
/// `infer_with` (`check` of its `::` application, which `fallback` infers:
/// `infer_with` of the application and of the head `::`, then `check` of
/// the element; the `check` of the tail is the next element's). Counted
/// beyond those of the same definition with a list of one element (the
/// rest of the program, the end of the list). The bound leaves twice that.
#[test]
fn list_literal_calls_are_linear() {
    let calls = |n: usize| -> u64 {
        let src = format!("fn f() -> List Int {{ [{}] }}\n", vec!["1"; n].join(", "));
        std::thread::Builder::new()
            .stack_size(512 << 20)
            .spawn(move || {
                cirka_diagnostics::stack::set_budget(256 << 20);
                let before = crate::elab::elab_calls();
                let e = elab_v2(&src);
                let calls = crate::elab::elab_calls() - before;
                let errs: Vec<String> = e
                    .diags
                    .iter()
                    .filter(|d| d.is_error())
                    .map(|d| format!("{:?}: {}", d.code, d.message))
                    .collect();
                assert!(errs.is_empty(), "{n} elements: {errs:?}");
                calls
            })
            .unwrap()
            .join()
            .unwrap()
    };
    let one = calls(1);
    for n in [1_000u64, 4_000] {
        let total = calls(n as usize);
        let elements = total - one;
        let report = format!(
            "{n} elements: {total} calls, {one} for one element, {elements} for the other \
             elements ({:.2} per element)",
            elements as f64 / (n - 1) as f64
        );
        eprintln!("[list-literal-calls] {report}");
        assert!(elements <= 8 * n, "{report}, more than {}", 8 * n);
    }
}

/// A nested pattern is matched by splitting once per level of it (and is
/// desugared by recursion): deeper than the stack budget allows, that is
/// reported once (E1010) instead of overflowing the stack, in both
/// syntaxes. A literal pattern of type `Nat` is such a pattern (`S (S …
/// Z)`), however deeply the parser nests it; a shallow one is matched
/// with the same budget (BUG-0069).
#[test]
fn deep_patterns_beyond_the_stack_budget() {
    for v2 in [false, true] {
        let src = |n: u32| {
            if v2 {
                format!("fn f(n : Nat) -> Int {{ match n {{ {n} => 0; _ => 1; }} }}\n")
            } else {
                format!("f : Nat -> Int\nf {n} = 0\nf _ = 1\n")
            }
        };
        let errs = elab_with_budget_in(src(5000), 1 << 20, v2);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0, "E1010", "{errs:?}");
        assert_eq!(elab_with_budget_in(src(20), 1 << 20, v2), vec![]);
    }
}

/// A long list pattern is reported too deep (E1010) at the element where
/// the stack ran out, not at the whole pattern, as list literals are
/// (BUG-0069).
#[test]
fn deep_list_patterns_are_reported_at_an_element() {
    for v2 in [false, true] {
        let pat = format!("[{}]", vec!["_"; 5000].join(", "));
        let src = if v2 {
            format!("fn f(xs : List Int) -> Int {{ match xs {{ {pat} => 0; _ => 1; }} }}\n")
        } else {
            format!("f : List Int -> Int\nf {pat} = 0\nf _ = 1\n")
        };
        let errs = elab_with_budget_in(src, 1 << 20, v2);
        assert_eq!(errs.len(), 1, "{errs:?}");
        assert_eq!(errs[0].0, "E1010", "{errs:?}");
        assert_eq!(errs[0].2 - errs[0].1, 1, "{errs:?}");
    }
}

/// What is reported after the definitions are elaborated belongs to none
/// of them: after a definition too deep (E1010), `main` of the wrong type
/// is still reported (E1200), whichever is elaborated last (BUG-0069).
#[test]
fn errors_after_a_deep_definition_are_reported() {
    let chain = vec!["1"; 3000].join(" + ");
    let main = "main : Int\nmain = 0\n";
    let deep = format!("f : Int\nf = {chain}\n");
    for src in [
        format!("module Main\n\n{main}\n{deep}"),
        format!("module Main\n\n{deep}\n{main}"),
    ] {
        let mut codes: Vec<String> = elab_with_budget(src, 1 << 20)
            .into_iter()
            .map(|e| e.0)
            .collect();
        codes.sort();
        assert_eq!(codes, ["E1010", "E1200"]);
    }
}

/// A definition too deep in its signature is reported once (E1010), not
/// again for its body, which is checked against what the abandoned
/// signature left (BUG-0069).
#[test]
fn deep_signature_and_body_are_reported_once() {
    let chain = vec!["1"; 3000].join(" + ");
    let src = format!("module Main\n\nf : if {chain} == 0 then Int else Int\nf = {chain}\n");
    let sig_end = src.find("\nf = ").unwrap() as u32;
    let errs = elab_with_budget(src, 1 << 20);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert_eq!(errs[0].0, "E1010", "{errs:?}");
    assert!(errs[0].2 <= sig_end, "{errs:?}");
}

/// The checks between the items belong to none of them: after an `impl`
/// whose head is too deep (E1010), the overlap of two other `impl`s is
/// still reported (E1252, BUG-0069). The head nests in elaboration, not in
/// the source: a list literal of 3,000 elements as the index of a data
/// type (made of constructors only: no function is known yet when the
/// heads are checked).
#[test]
fn coherence_after_a_deep_impl_head_is_reported() {
    let ones = vec!["1"; 3000].join(", ");
    let src = format!(
        "module Main\n\ndata P (xs : List Int) = MkP\n\
         trait Sh t where\n  sh : t -> Int\n\
         impl Sh Int where\n  sh _ = 1\n\
         impl {{a : Type}} -> Sh a where\n  sh _ = 2\n\
         impl Sh (P [{ones}]) where\n  sh _ = 3\n"
    );
    let codes: Vec<String> = elab_with_budget(src, 1 << 20)
        .into_iter()
        .map(|e| e.0)
        .collect();
    assert_eq!(
        codes.iter().filter(|c| *c == "E1010").count(),
        1,
        "{codes:?}"
    );
    assert!(codes.iter().any(|c| c == "E1252"), "{codes:?}");
    assert!(
        codes.iter().all(|c| c == "E1010" || c == "E1252"),
        "{codes:?}"
    );
}

/// The same for the check of the extern items, after the constructors of
/// the data types: after a data type whose constructor's field is too deep
/// (E1010), the last whose constructors are elaborated, an extern function
/// of a type that cannot cross to C is still reported (E1270, BUG-0069).
/// The field nests in elaboration, not in the source, as above.
#[test]
fn externs_after_a_deep_constructor_are_reported() {
    let ones = vec!["1"; 3000].join(", ");
    let src = format!(
        "module Main\n\ndata P (xs : List Int) = MkP\n\
         extern \"C\" where\n  bad : List Int -> IO Int\n\
         data D = MkD (P [{ones}])\n"
    );
    let codes: Vec<String> = elab_with_budget(src, 1 << 20)
        .into_iter()
        .map(|e| e.0)
        .collect();
    assert_eq!(
        codes.iter().filter(|c| *c == "E1010").count(),
        1,
        "{codes:?}"
    );
    assert!(codes.iter().any(|c| c == "E1270"), "{codes:?}");
    assert!(
        codes.iter().all(|c| c == "E1010" || c == "E1270"),
        "{codes:?}"
    );
}

/// A walk of the evaluator that stops at the stack budget leaves it out of
/// fuel and tells the elaborator's flag, which then reports the definition
/// as nested too deeply (E1010), not E1220 (BUG-0069: where the stack runs
/// out, in the evaluator or in the elaborator's own recursion, depends on
/// the sizes of their frames). Without the flag (Lint, the checker) it is
/// only out of fuel.
#[test]
fn evaluator_stopped_by_the_stack_is_told_apart() {
    std::thread::spawn(|| {
        let p = ok("two : Type\ntwo = Int\n");
        let metas = eval::Metas::default();
        let fuel = std::cell::Cell::new(eval::FUEL);
        let out_of_fuel = std::cell::Cell::new(false);
        let stack = std::cell::Cell::new(false);
        // No room at all below this frame.
        cirka_diagnostics::stack::set_budget(0);
        let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel).with_stack_flag(&stack);
        assert!(ev.refined_anywhere(0, &tt::Val::Type));
        assert!(out_of_fuel.get() && stack.get());
        out_of_fuel.set(false);
        stack.set(false);
        let plain = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
        assert!(plain.refined_anywhere(0, &tt::Val::Type));
        assert!(out_of_fuel.get() && !stack.get());
    })
    .join()
    .unwrap();
}

/// A tuple's first element is inferred once to tell a tuple of types
/// (`(Int, Bool)`), and what that probe reports is dropped (BUG-0127). A
/// probe that runs out of fuel still leaves E1220 for the definition.
/// Before, the E1220 of the probe was dropped but its place was kept, so
/// the real pass did not report its own, and running out of fuel silenced
/// the later errors of the definition (E1200 for `q`): it had none. The
/// computation is exponential at a linear depth (`b n` twice for `b (S
/// n)`), so it runs out of fuel without a deep recursion.
#[test]
fn probe_out_of_fuel_keeps_its_error() {
    // A few times the fuel (2^22 steps): if the bug comes back, the TT
    // Lint of the looping type is quick to fail on.
    let n22 = format!("{}Z{}", "(S ".repeat(22), ")".repeat(22));
    let src = format!(
        "module Main\n\
         and2 : Bool -> Bool -> Bool\n\
         and2 True x = x\n\
         and2 False _ = False\n\
         b : Nat -> Bool\n\
         b Z = True\n\
         b (S n) = and2 (b n) (b n)\n\
         sel : Bool -> Type\n\
         sel True = Int\n\
         sel False = Int\n\
         idT : (a : Type) -> a -> a\n\
         idT a x = x\n\
         f : Int\n\
         f = let p = (idT (sel (b {n22})) 1, 2) in let q : Bool = \"s\" in 1\n"
    );
    let (failed, cs) = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (e, _) = elab(&src);
            (e.program.is_none(), codes(&e))
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(failed, "{cs:?}");
    assert!(cs.iter().any(|c| c.starts_with("E1220")), "{cs:?}");
}

/// [`elab_with`], elaborating with a stack budget of `budget` bytes from
/// here (the parse and the resolution have none).
fn elab_under_budget(prelude: &str, src: &str, budget: usize) -> Elaborated {
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), prelude.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let mut loader = MemLoader(files);
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::Legacy,
        ..Default::default()
    };
    let Ok(rp) = resolve_program(&mut sm, id, src, &mut loader, &opts) else {
        panic!("resolve errors");
    };
    cirka_diagnostics::stack::set_budget(budget);
    elaborate_in(&rp, &sm, false)
}

/// [`probe_out_of_fuel_keeps_its_error`] for a probe stopped by the stack
/// budget of the front end: a first element nested far deeper than the
/// budget. The definition is too deep (BUG-0069): E1010 once, whether the
/// probe's elaboration or its evaluation stopped (its own E1010 is dropped
/// with its diagnostics, and the real pass or `check_fuel` reports it),
/// and no E1220. The errors after it are not reported (`Elab::report`).
#[test]
fn probe_stack_cut_keeps_its_error() {
    let deep = format!("{}1{}", "negate (".repeat(3000), ")".repeat(3000));
    let src = format!(
        "module Main\n\
         f : Int\n\
         f = let p = ({deep}, 2) in let q : Bool = \"s\" in 1\n"
    );
    let (failed, cs) = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let e = elab_under_budget(PRELUDE, &src, 4 << 20);
            (e.program.is_none(), codes(&e))
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(failed, "{cs:?}");
    let deep = cs.iter().filter(|c| c.starts_with("E1010")).count();
    assert_eq!(deep, 1, "{cs:?}");
    assert!(!cs.iter().any(|c| c.starts_with("E1220")), "{cs:?}");
}

/// [`probe_stack_cut_keeps_its_error`] with the probes nested: the first
/// element of the tuple is a tuple, so its probe runs inside the outer
/// one. E1010 once and no E1220 (BUG-0069): the cut seen by the inner
/// probe stays set for the outer one, which drops the inner E1010 and
/// reports it again.
#[test]
fn nested_probe_stack_cut_keeps_its_error() {
    let deep = format!("{}1{}", "negate (".repeat(3000), ")".repeat(3000));
    let src = format!(
        "module Main\n\
         f : Int\n\
         f = let p = (({deep}, 2), 3) in 1\n"
    );
    let (failed, cs) = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || {
            let e = elab_under_budget(PRELUDE, &src, 4 << 20);
            (e.program.is_none(), codes(&e))
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(failed, "{cs:?}");
    let deep = cs.iter().filter(|c| c.starts_with("E1010")).count();
    assert_eq!(deep, 1, "{cs:?}");
    assert!(!cs.iter().any(|c| c.starts_with("E1220")), "{cs:?}");
}

/// The language server asks for the types of the binders of the source
/// (FEAT-0311): a parameter, a `let` whose type is inferred and a lambda
/// parameter whose type is solved later. Asking changes no result.
#[test]
fn records_the_types_of_binders_on_request() {
    let src = "module Main\n\
               f : Int -> Int\n\
               f x = let y = x + 1 in y\n\
               g : Int -> Int\n\
               g = \\z => negate z\n";
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), PRELUDE.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::Legacy,
        ..Default::default()
    };
    let rp = resolve_program(&mut sm, id, src, &mut MemLoader(files), &opts).unwrap();
    let plain = elaborate_in(&rp, &sm, false);
    let (rec, binders) = elaborate_recording(&rp, &sm, id);
    assert_eq!(plain.program.is_some(), rec.program.is_some());
    assert_eq!(codes(&plain), codes(&rec));
    let ty = |name: &str, at: &str| {
        let start = src.find(at).unwrap() as u32;
        binders
            .iter()
            .find(|b| b.name == name && b.span.file == id && b.span.start == start)
            .map(|b| b.ty.clone())
    };
    assert_eq!(ty("x", "x = let"), Some("Int".to_string()));
    assert_eq!(ty("y", "y = x"), Some("Int".to_string()));
    assert_eq!(ty("z", "z =>"), Some("Int".to_string()));
}

/// Only the binders of the file that is asked for are recorded, not those
/// of the Prelude or the other modules (the language server never reads
/// them).
#[test]
fn records_the_binders_of_one_file_only() {
    let src = "module Main\n\
               f : Int -> Int\n\
               f x = x\n";
    let mut files: HashMap<String, String> = HashMap::new();
    files.insert("Prelude".into(), PRELUDE.into());
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::Legacy,
        ..Default::default()
    };
    let rp = resolve_program(&mut sm, id, src, &mut MemLoader(files), &opts).unwrap();
    let (_, main) = elaborate_recording(&rp, &sm, id);
    assert!(main.iter().any(|b| b.name == "x"));
    assert!(main.iter().all(|b| b.span.file == id), "{main:?}");
    // The Prelude is the other file: it has binders too, and they are
    // recorded when it is the one asked for.
    let prelude = (0u32..8)
        .map(cirka_diagnostics::FileId)
        .find(|f| *f != id && sm.get(*f).is_some())
        .unwrap();
    let (_, other) = elaborate_recording(&rp, &sm, prelude);
    assert!(!other.is_empty());
    assert!(other.iter().all(|b| b.span.file == prelude), "{other:?}");
}

/// `src` (the module `Main`, in the v2 syntax) elaborated with the core
/// libraries of `lib/cirkalang/core` (`Foreign`), as a program that
/// exports to C is.
fn elab_core_v2(src: &str) -> Elaborated {
    let mut sm = SourceMap::new();
    let id = sm.add("Main.cirka", src.to_string());
    let opts = Options {
        syntax: cirkalang_resolve::Syntax::V2,
        ..Default::default()
    };
    let core = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lib/cirkalang/core");
    let mut loader = cirkalang_resolve::FsLoader::new(vec![core], 0);
    match resolve_program(&mut sm, id, src, &mut loader, &opts) {
        Ok(p) => elaborate(&p),
        Err(e) => panic!(
            "resolve errors: {:?}",
            e.iter().map(|d| &d.message).collect::<Vec<_>>()
        ),
    }
}

/// The extern block of BUG-0199: `F0` is `CInt`, and each `F{i}` a function
/// pointer type with 4 parameters of type `F{i-1}`, up to `F{levels}`.
/// Type aliases of an extern block, which the elaborator knows before the
/// types of exports: a function `fn f0() -> Type` has no body yet when the
/// exports are checked (its body comes after every type), so the boundary
/// check refuses it as a parameter before E1277 is reached.
fn alias_tower(levels: usize, f0: &str) -> String {
    let mut s = format!("extern \"C\" {{\n  type F0 = {f0};\n");
    for i in 1..=levels {
        let p = format!("F{}", i - 1);
        s.push_str(&format!(
            "  type F{i} = FunPtr ({p} -> {p} -> {p} -> {p} -> CInt);\n"
        ));
    }
    s.push_str("}\n");
    s
}

/// The program of BUG-0199: [`alias_tower`] of `CInt`, and the export `e`
/// with one parameter of type `cb`.
fn alias_tower_src(levels: usize, cb: &str) -> String {
    format!(
        "module Main;\n\nimport Foreign;\n\n{}\n\
         export \"C\" fn e(cb : {cb}) -> CInt {{ MkCInt 0 }}\n\n\
         fn main() -> IO () {{ pure () }}\n",
        alias_tower(levels, "CInt")
    )
}

/// Whether `e` reports E1277 for a type nested too deep.
fn too_deep_for_export(e: &Elaborated) -> bool {
    e.diags.iter().any(|d| {
        d.code.as_deref() == Some("E1277") && d.message.contains("nested more than 16 levels deep")
    })
}

/// `src` elaborated, and the number of types that the check of the types
/// of exports visited (the calls of `export_bad_fun_ptr`).
fn elab_core_v2_visits(src: &str) -> (Elaborated, u64) {
    let before = crate::elab::export_walk_visits();
    let e = elab_core_v2(src);
    (e, crate::elab::export_walk_visits() - before)
}

/// The check of the types of exports (E1277) walks each function pointer
/// type once per depth (BUG-0199): 16 nested aliases of function pointer
/// types with 4 parameters each used to take about 4^16 visits; now each
/// level is walked once (its 4 parameters and its result, the 3 parameters
/// after the first remembered), about 16 * 5 visits. The innermost `CInt`
/// is at level 16, within the limit, so the export is accepted.
#[test]
fn export_check_walks_nested_aliases_once() {
    let (e, visits) = elab_core_v2_visits(&alias_tower_src(16, "F16"));
    // No error: E1220 (out of fuel) would leave no program either.
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert!((16..1000).contains(&visits), "{visits} visits");
}

/// The memo of the check keeps its depth (BUG-0199): the parameter `F15`
/// passes at level 1 and leaves `F15`, `F14`, ... remembered at levels
/// 1, 2, ...; `F16` at level 1 meets them one level deeper, puts the
/// innermost `CInt` at level 17, and is still E1277. The same tower one
/// level higher (`F17` at level 0) is E1277 too.
#[test]
fn export_check_memo_fails_closed_one_level_deeper() {
    let e = elab_core_v2(&alias_tower_src(16, "FunPtr (F15 -> F15 -> CInt)"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    let e = elab_core_v2(&alias_tower_src(16, "FunPtr (F15 -> F16 -> CInt)"));
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
    let e = elab_core_v2(&alias_tower_src(17, "F17"));
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
}

/// A pass that a skipped cycle got from a frame outside the walk of a
/// function pointer type is not remembered (BUG-0199). `F` is
/// `FunPtr (W -> CInt)`, and `W` wraps a pointer to `F`. In the first
/// parameter, `F` is at level 13 behind `W` (at 11), so its parameter `W`
/// (at 14) is the cycle back to that `W`, and `F` passes. In the second,
/// `F` is at level 13 with no `W` outside: its `W` at 14 is walked, and
/// the `F` inside it, at 16, has its parameter at 17: E1277. Had the first
/// pass been remembered for any place, the second `F` would have passed at
/// once; it is remembered only with its stack, which the second does not
/// have.
#[test]
fn export_check_memo_ignores_passes_from_outer_cycles() {
    let ptrs = |n: usize, t: &str| {
        let mut s = t.to_string();
        for _ in 0..n {
            s = format!("Ptr ({s})");
        }
        s
    };
    let f = "FunPtr (W -> CInt)";
    let src = format!(
        "module Main;\n\nimport Foreign;\n\n\
         data W {{ MkW (Ptr ({f})); }}\n\n\
         export \"C\" fn e(cb : FunPtr ({} -> {} -> CInt)) -> CInt {{ MkCInt 0 }}\n\n\
         fn main() -> IO () {{ pure () }}\n",
        ptrs(10, "W"),
        ptrs(12, f),
    );
    let e = elab_core_v2(&src);
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
    // Each parameter alone: the first passes, the second does not.
    let alone = |t: &str| {
        elab_core_v2(&format!(
            "module Main;\n\nimport Foreign;\n\n\
             data W {{ MkW (Ptr ({f})); }}\n\n\
             export \"C\" fn e(cb : FunPtr ({t} -> CInt)) -> CInt {{ MkCInt 0 }}\n\n\
             fn main() -> IO () {{ pure () }}\n"
        ))
    };
    let e = alone(&ptrs(10, "W"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    let e = alone(&ptrs(12, f));
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
}

/// The second review's input of BUG-0199, written validly: `W` wraps a
/// pointer to `F12`, each `F{i}` takes 4 parameters of type `F{i-1}`, and
/// `F0` is `FunPtr (W -> CInt)`, whose `W` is the cycle back to the `W`
/// outside the tower. The aliases of the extern block are elaborated with
/// the data types, after the type of `W` and before its constructor, so
/// `F0` can name `W` and `MkW` can name `F12`. The export takes `cb`.
fn outer_cycle_tower_src(cb: &str) -> String {
    format!(
        "module Main;\n\nimport Foreign;\n\n\
         data W {{ MkW (Ptr F12); }}\n\n{}\n\
         export \"C\" fn e(cb : {cb}) -> CInt {{ MkCInt 0 }}\n\n\
         fn main() -> IO () {{ pure () }}\n",
        alias_tower(12, "FunPtr (W -> CInt)")
    )
}

/// Passes that a skip back to a frame outside helped are remembered with
/// the stack (BUG-0199, round 2). Every `F0` skips back to the `W` at the
/// bottom of the stack, so no type of the tower passes on its own, and
/// the walk used to visit about 4^12 types. The stack is the same at every
/// place of the tower, so each type is walked once (about 12 * 5 visits)
/// and the export is accepted: `W` at level 1, its pointer at 2, `F12` at
/// 3, ..., `F0` at 15, and its `W` at 16 is the cycle.
#[test]
fn export_check_remembers_passes_at_their_stack() {
    let (e, visits) = elab_core_v2_visits(&outer_cycle_tower_src("FunPtr (W -> CInt)"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    assert!((12..1000).contains(&visits), "{visits} visits");
}

/// A pass remembered with a stack is not reused at another stack
/// (BUG-0199, round 2). The first parameter leaves `F0` remembered at
/// level 15 with the stack of `W` and its pointer. The second reaches `F0`
/// at level 15 behind 14 pointers, with no `W` below: its `W` at 16 is not
/// a cycle there, and the pointer inside `W` is at 17, so the old check
/// refuses it (E1277), alone and after the first parameter. Reused, the
/// remembered pass would have let it through. The first parameter alone
/// passes.
#[test]
fn export_check_reuses_a_stacked_pass_only_at_its_stack() {
    let mut deep = "F0".to_string();
    for _ in 0..14 {
        deep = format!("Ptr ({deep})");
    }
    let e = elab_core_v2(&outer_cycle_tower_src(&format!(
        "FunPtr (W -> {deep} -> CInt)"
    )));
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
    let e = elab_core_v2(&outer_cycle_tower_src(&format!("FunPtr ({deep} -> CInt)")));
    assert!(too_deep_for_export(&e), "{:?}", codes(&e));
    let e = elab_core_v2(&outer_cycle_tower_src("FunPtr (W -> CInt)"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
}

/// A loop that counts `n` down to 0, in the legacy syntax with
/// [`PRELUDE`] (BUG-0250).
const SPIN: &str = "spin : Int -> Int -> Int\n\
                    spin n acc = if n == 0 then acc else spin (n - 1) (acc + 1)\n";

/// The checker runs no computation that no type depends on (BUG-0250): a
/// loop of 10^7 steps applied to closed arguments in a `let`, in the
/// scrutinee of a match and in the condition of an `if`, in `main` and in
/// other definitions, is checked as quickly as with open arguments.
/// Before, evaluating the value of the `let` reduced the match on the
/// call until the fuel ran out (E1220), and the tests of a game ran the
/// game until the memory ran out. Evaluating such a definition now leaves
/// the match stuck and uses no fuel; `whnf` still reduces it.
#[test]
fn closed_calls_are_not_run_by_the_checker() {
    let p = ok(&format!(
        "module Main\n\
         {SPIN}\
         inLet : Int\n\
         inLet = let a = spin 10000000 0 in let b = (if spin 10000000 0 == a then 1 else 2) in a + b\n\
         inMatch : IO ()\n\
         inMatch = case spin 10000000 0 == 0 of\n\
         \x20 True => printInt inLet\n\
         \x20 False => printInt 0\n\
         main : IO ()\n\
         main = if spin 10000000 0 == 0 then printInt 1 else inMatch\n\
         small : Int\n\
         small = if spin 3 0 == 3 then 1 else 2\n"
    ));
    let body = |name: &str| {
        let g = p.names.iter().position(|n| n == name).expect(name);
        match p.get(tt::GName(g as u32)) {
            tt::Global::Def { body: Some(b), .. } => b.clone(),
            _ => panic!("{name} is not a definition"),
        }
    };
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    for name in ["Main.inLet", "Main.inMatch", "Main.main", "Main.small"] {
        let v = ev.eval(&[], &body(name));
        assert!(matches!(v, tt::Val::Neutral(..)), "{name}: {v:?}");
        assert_eq!(fuel.get(), eval::FUEL, "{name} was run");
    }
    // Demanded, the match stuck on a closed call is reduced.
    let v = ev.whnf(ev.eval(&[], &body("Main.small")));
    assert!(matches!(v, tt::Val::Lit(tt::Lit::Int(1))), "{v:?}");
    assert!(fuel.get() < eval::FUEL);
    assert!(!out_of_fuel.get());
    // Read back, it is selected too (round 4): the terms read back go into
    // the program, where lowering takes matches only on variables.
    let t = ev.quote(0, &ev.eval(&[], &body("Main.small")));
    assert!(matches!(t, tt::Term::Lit(tt::Lit::Int(1))), "{t:?}");
}

/// A type that depends on a closed computation is still computed where
/// it is checked (BUG-0250): about 2,000 unfoldings here, through a
/// function on types and through a match in the type itself. A refinement
/// that such a match chooses is still found, so the value is marked for
/// the verifier. A type whose computation does not end is still E1220,
/// also through a match in the type.
#[test]
fn closed_computations_in_types_are_computed() {
    let (e, _) = elab_with(
        &refine_prelude(),
        &format!(
            "module Main\n\
             {SPIN}\
             sel : Bool -> Type\n\
             sel True = Int\n\
             sel False = Bool\n\
             x : sel (spin 60 0 == 60)\n\
             x = 5\n\
             y : (if spin 60 0 == 60 then Int else Bool)\n\
             y = 7\n\
             small : (if spin 3 0 == 3 then {{d : Int | primLeInt d 9}} else Bool)\n\
             small = 5\n"
        ),
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let p = e.program.expect("elaborated");
    assert!(
        p.refine_sites.iter().any(|s| s.def == "Main.small"),
        "the refinement of `small` was not found"
    );
    let src = "module Main\n\
               loopB : Bool -> Bool\n\
               loopB b = loopB b\n\
               w : (if loopB True then Int else Bool)\n\
               w = 5\n";
    let (failed, cs) = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let (e, _) = elab(src);
            (e.program.is_none(), codes(&e))
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(failed, "{cs:?}");
    assert!(cs.iter().any(|c| c.starts_with("E1220")), "{cs:?}");
}

/// [`PRELUDE`] with `&&` (which the elaborator makes an `if`) and
/// propositional equality, for the comparisons of matches (BUG-0250).
fn conversion_prelude() -> String {
    format!(
        "{}\n\
         (&&) : Bool -> Bool -> Bool\n\
         True && b = b\n\
         False && _ = False\n\
         data Equal : {{a : Type}} -> (0 x : a) -> (0 y : a) -> Type where\n  \
         Refl : {{0 x : a}} -> Equal x x\n",
        PRELUDE.replacen("infix 4 ==\n", "infix 4 ==\ninfixr 3 &&\n", 1)
    )
}

/// Two matches stuck on one variable are compared by their alternatives,
/// read back as they read before matches on closed calls were left stuck
/// (BUG-0250, round 2): the closed `if` and the closed `&&` inside an
/// alternative are selected. Read with no unfolding, they stayed, and
/// `prf` was E1200. Also through a type written in place, and with a
/// variable in the alternative that the closed `if` drops (`pick`). A
/// precondition chosen by a closed `if` is still a precondition, proved
/// where the function is used (it had become a meta: E1210). Its other
/// branch is `Unit`: the `if` is checked against a fresh meta, with its
/// alternatives in the order of the constructors, `False` first, so `()`
/// there met the meta first and was the value (the match had type
/// `Unit`).
#[test]
fn stuck_matches_compare_by_their_selected_alternatives() {
    let (e, _) = elab_with(
        &format!(
            "{}{}",
            conversion_prelude(),
            "prim primLeInt : Int -> Int -> Bool\n\
            prim subsetOf : (a : Type) -> (a -> Bool) -> Type\n\
            prim primRefine : {a : Type} -> (0 p : a -> Bool) -> (0 site : Int) -> a -> a\n"
        ),
        "module Main\n\
         f : Bool -> Int\n\
         f b = if b then (if primEqInt 1 1 then 5 else 6) else 0\n\
         g : Bool -> Int\n\
         g b = if b then 5 else 0\n\
         prf : (b : Bool) -> Equal (f b) (g b)\n\
         prf = \\b => Refl\n\
         inPlace : (b : Bool) -> Equal (if b then (if primEqInt 1 1 then 5 else 6) else 0) (g b)\n\
         inPlace = \\b => Refl\n\
         h : Bool -> Bool\n\
         h b = if b then (primEqInt 1 1 && primEqInt 2 2) else False\n\
         k : Bool -> Bool\n\
         k b = if b then primEqInt 2 2 else False\n\
         prfAnd : (b : Bool) -> Equal (h b) (k b)\n\
         prfAnd = \\b => Refl\n\
         pick : Int -> Bool -> Int\n\
         pick y b = if b then (if primEqInt 1 1 then 5 else y) else 0\n\
         solved : (y : Int) -> (b : Bool) -> Equal (pick y b) (g b)\n\
         solved = \\y => \\b => Refl\n\
         limit : {0 r : (if primEqInt 1 1 then {u : () | primLeInt 1 2} else Unit)} -> Int\n\
         limit = 3\n\
         use : Int\n\
         use = limit\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
    let p = e.program.expect("elaborated");
    assert!(
        p.refine_sites
            .iter()
            .any(|s| s.def == "Main.use" && s.precondition),
        "the precondition of `limit` was not proved in `use`"
    );
}

/// The steps of `rewrite` and `with` ([`eval::Ev::normalize_folded`])
/// start from the alternative that a match left stuck on a closed call
/// selects (BUG-0250, round 2): here the match on `primEqInt n 0`, not the
/// closed match on `primEqInt 1 1` around it.
#[test]
fn folded_normal_forms_select_stuck_closed_matches() {
    let p = ok("module Main\n\
                wrap : Int -> Int\n\
                wrap n = if primEqInt 1 1 then (if primEqInt n 0 then 1 else 2) else 3\n");
    let g = global(&p, "Main.wrap");
    let mut body: &tt::Term = match p.get(g) {
        tt::Global::Def { body: Some(b), .. } => b,
        _ => panic!("wrap is not a definition"),
    };
    while let tt::Term::Lam(_, _, _, _, b) = body {
        body = &**b;
    }
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let v = ev.eval(&[tt::Val::var(0)], body);
    let t = ev.normalize_folded(1, &v);
    match &t {
        tt::Term::Case(c) => assert!(format!("{:?}", c.scrut).contains("Var(0)"), "{t:?}"),
        _ => panic!("{t:?}"),
    }
}

/// Two equal types with a match left stuck on one closed call are compared
/// by selecting it (BUG-0250, round 3): the alternative that the call does
/// not select is not evaluated, as it was not before matches were left
/// stuck. Here that alternative runs `sumN` on 2^32 (`p2 (p2 5)`), or
/// never ends (`loopB`); compared by their alternatives, the two types
/// were E1220.
#[test]
fn unselected_alternatives_are_not_evaluated() {
    let inner = [
        "if primEqInt (sumN (p2 (p2 (S (S (S (S (S Z)))))))) 0 then Int else Bool",
        "if loopB True then Int else Bool",
    ];
    for inner in inner {
        let src = format!(
            "module Main\n\
             dbl : Nat -> Nat\n\
             dbl Z = Z\n\
             dbl (S k) = S (S (dbl k))\n\
             p2 : Nat -> Nat\n\
             p2 Z = S Z\n\
             p2 (S k) = dbl (p2 k)\n\
             sumN : Nat -> Int\n\
             sumN Z = 0\n\
             sumN (S k) = primAddInt 1 (sumN k)\n\
             loopB : Bool -> Bool\n\
             loopB b = loopB b\n\
             xs : List (List (if primEqInt 1 1 then Int else ({inner})))\n\
             xs = Nil\n\
             f : List (List (if primEqInt 1 1 then Int else ({inner}))) -> Int\n\
             f ys = 0\n\
             use : Int\n\
             use = f xs\n"
        );
        let cs = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let (e, _) = elab(&src);
                codes(&e)
            })
            .unwrap()
            .join()
            .unwrap();
        assert!(cs.is_empty(), "{inner}: {cs:?}");
    }
}

/// A meta solved with a value that holds a match left stuck on a closed
/// call is solved with the alternative selected (BUG-0250, round 2): the
/// implicit `n` of `fixed`, outside the binder `x`, takes `MkPair 5 0`.
/// Read back with the match, the alternative not selected mentions `x`,
/// which `n` cannot, and `n` was not solved.
#[test]
fn meta_solutions_select_stuck_closed_matches() {
    let (e, _) = elab_with(
        &conversion_prelude(),
        "module Main\n\
         fixed : {n : Pair Int Int} -> ((x : Int) -> Equal n (MkPair (if primEqInt 1 1 then 5 else x) 0)) -> Int\n\
         fixed p = 0\n\
         useFixed : Int\n\
         useFixed = fixed (\\x => Refl)\n",
    );
    assert!(e.diags.is_empty(), "{:?}", codes(&e));
}

/// The program read back from values has no match on a closed call
/// (BUG-0250, round 4): an instance's variable `many n : Int` takes
/// `2 + 5`, stuck while the instance of `+` is not known (BUG-0026), and
/// read back after it is known, its match on that instance (a closed call)
/// left stuck by evaluation is selected. Kept, lowering stopped with an
/// internal error (a match on a non-variable). The program of
/// run/v006/impl_value_expr.cirka.
#[test]
fn programs_have_no_matches_on_closed_calls() {
    let e = elab_core_v2(
        "data Tagged(n : Int, a : Type) { MkTagged a; }\n\
         trait Width(a) { fn width(a) -> Int; }\n\
         impl[many n : Int, erased a : _] Width (Tagged n a) { fn width(_) { n } }\n\
         fn main() -> IO () do {\n\
         \x20 print (width (MkTagged True : Tagged (2 + 5) Bool));\n\
         \x20 print (width (MkTagged 'c' : Tagged (3 * 4 - 2) Char))\n\
         }\n",
    );
    let p = e
        .program
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", codes(&e)));
    let mut checked = 0;
    for g in (0..p.names.len() as u32).map(tt::GName) {
        if !p.name(g).starts_with("Main.") {
            continue;
        }
        if let tt::Global::Def { body: Some(b), .. } = p.get(g) {
            checked += 1;
            let closed = tt::term_any(
                b,
                &mut |t| matches!(t, tt::Term::Case(c) if !matches!(c.scrut, tt::Term::Var(_))),
            );
            assert!(!closed, "a match on a non-variable in `{}`", p.name(g));
        }
    }
    assert!(checked >= 2, "{checked} definitions of `Main`");
}

/// A statement of a `do` block of a monad other than `IO` is checked
/// against `?m ?a` (the first argument of `>>=`). A match on a variable
/// makes the metas of that type independent of the variable
/// (`prune_refined`): `?m` was solved with the argument `?a` too, `\x0 x1
/// x2 => ?m' x0 x2`, and where `?m` stands alone (the monad argument of
/// `>>=`) the program kept `\x2 => Tagged s x2` with no parameter type,
/// which the TT Lint refused (BUG-0285). The shapes that check a statement
/// the same way: a `match`, a match on a tuple of variables, `x <- if`, an
/// `else if` chain, a branch that is a `do` block, a nested `do`, and a
/// monad without an index (`Maybe`).
#[test]
fn statement_match_in_a_do_block_of_a_user_monad() {
    let e = elab_core_v2(
        r#"data Tagged(s : Type, a : Type) { MkTagged (IO a); }

fn runTagged[implicit s : _, implicit a : Type](x0 : Tagged s a) -> IO a {
  match x0 {
    MkTagged m => m;
  }
}

impl[erased s : _] Functor (Tagged s) {
  fn fmap(f, m) { MkTagged (fmap f (runTagged m)) }
}

impl[erased s : _] Monad (Tagged s) {
  fn pure(x) { MkTagged (pure x) }
  fn (>>=)(m, k) { MkTagged (runTagged m >>= \x => runTagged (k x)) }
}

fn say[implicit s : _](msg : String) -> Tagged s () { MkTagged (putStrLn msg) }

fn count[implicit s : _](n : Int) -> Tagged s Int { MkTagged (pure n) }

fn statementIf[implicit s : _](first : Bool) -> Tagged s Int do {
  if (first) { say "first" } else { say "second" };
  pure 1
}

fn statementMatch[implicit s : _](k : Int, a : Bool, b : Bool) -> Tagged s Int do {
  match k {
    0 => say "zero";
    _ => say "other";
  };
  match (a, b) {
    (True, True) => say "both";
    _ => say "not both";
  };
  n <- if (a) { count 3 } else { count 4 };
  _ <- if (b) { count 5 } else { count 6 };
  if (a) { say "a" } else if (b) { say "b" } else { say "neither" };
  if (b) do {
    say "one";
    say "two"
  } else {
    say "three"
  };
  do {
    if (a) { say "inner a" } else { say "inner not a" };
    say "inner end"
  };
  pure n
}

fn guardPos(n : Int, b : Bool) -> Maybe Int do {
  if (b) { Just () } else { Nothing };
  pure n
}

fn main() -> IO () do {
  n <- runTagged (statementIf True : Tagged Int Int);
  m <- runTagged (statementMatch 0 True False : Tagged Int Int);
  print (n + m);
  print (guardPos 3 True)
}
"#,
    );
    assert!(e.program.is_some(), "{:?}", codes(&e));
}

/// A statement `if` whose branches are actions of different monads, or of
/// one monad at different indices, is a type error at the second branch
/// (E1200 with its source position), not an internal error (BUG-0285).
#[test]
fn statement_if_with_branches_of_different_monads_is_a_type_error() {
    let tagged = r#"data Tagged(s : Type, a : Type) { MkTagged (IO a); }

fn runTagged[implicit s : _, implicit a : Type](x0 : Tagged s a) -> IO a {
  match x0 {
    MkTagged m => m;
  }
}

impl[erased s : _] Functor (Tagged s) {
  fn fmap(f, m) { MkTagged (fmap f (runTagged m)) }
}

impl[erased s : _] Monad (Tagged s) {
  fn pure(x) { MkTagged (pure x) }
  fn (>>=)(m, k) { MkTagged (runTagged m >>= \x => runTagged (k x)) }
}

fn sayInt(msg : String) -> Tagged Int () { MkTagged (putStrLn msg) }

fn sayBool(msg : String) -> Tagged Bool () { MkTagged (putStrLn msg) }
"#;
    let cases = [
        format!(
            "{tagged}\nfn mixed(first : Bool) -> Tagged Int Int do {{\n  \
             if (first) {{ sayInt \"a\" }} else {{ sayBool \"b\" }};\n  pure 1\n}}\n\n\
             fn main() -> IO () {{ pure () }}\n"
        ),
        "fn mixed(b : Bool) -> Maybe Int do {\n  \
         if (b) { Just () } else { [()] };\n  pure 1\n}\n\n\
         fn main() -> IO () { pure () }\n"
            .to_string(),
    ];
    for src in &cases {
        let e = elab_core_v2(src);
        assert!(e.program.is_none(), "accepted:\n{src}");
        assert!(
            e.diags.iter().any(|d| d.is_error()
                && d.code.as_deref() == Some("E1200")
                && !d.labels.is_empty()),
            "{:?}",
            codes(&e)
        );
        assert!(
            !e.diags.iter().any(|d| d.message.contains("TT Lint")),
            "{:?}",
            codes(&e)
        );
    }
}

/// Pruning in the renaming of a solution (`Ev::prune`): `?m1 x0 x2 =? List
/// (?m2 x0 x1 x2)`, where `?m2` was made in the context `x0 x1` and is
/// applied to `x2` too. `x1` is out of the scope of `?m1`, so `?m2 :=
/// \y0 y1 => ?m3 y0` and `?m1 := \a b => List (?m3 a b)`: the solution of
/// `?m2` does not take `x2`, which it passes on to `?m3`. Read back with the
/// two variables of its context, it is `?m3 x0`, with no lambda whose
/// parameter has no type (it was `\y2 => ?m3 x0 y2`, BUG-0285).
#[test]
fn pruning_in_a_renaming_leaves_no_lambda_for_extra_arguments() {
    use tt::{Elim, Head, Icit, Term, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel);
    let (m1, m2) = (metas.fresh(), metas.fresh());
    let spine = |ls: &[u32]| -> Vec<Elim> {
        ls.iter()
            .map(|&l| Elim::App(Val::var(l), Icit::Expl))
            .collect()
    };
    let lhs = Val::Neutral(Head::Meta(m1), spine(&[0, 2]));
    let inner = Val::Neutral(Head::Meta(m2), spine(&[0, 1, 2]));
    let rhs = Val::Data(g("Prelude.List"), vec![(inner, Icit::Expl)]);
    assert!(ev.unify(3, &lhs, &rhs).is_ok());
    assert!(ev.unify(3, &lhs, &rhs).is_ok(), "not equal once solved");
    let sol = metas.get(m2).expect("?m2 is solved by pruning");
    let args = vec![(Val::var(0), Icit::Expl), (Val::var(1), Icit::Expl)];
    let read = ev.quote(3, &ev.apply_all(sol, args));
    assert!(
        !tt::term_any(&read, &mut |t| matches!(t, Term::Lam(..) | Term::Error)),
        "{read:?}"
    );
}

/// `CLLong` and `CULLong` (FEAT-1049): integer literals take them with the
/// ranges of `CLong` and `CULong` (E1200 one past each end), they cross
/// the C boundary as C types of `Foreign`, and the C header spells them
/// `long long` and `unsigned long long`.
#[test]
fn long_long_literals_and_c_names() {
    let src = |body: &str| {
        format!(
            "module Main;\n\nimport Foreign;\n\n\
             extern \"C\" {{\n  fn llabs(x : CLLong) -> CLLong;\n}}\n\n\
             export \"C\" fn e(x : CULLong) -> CLLong {{ llabs (MkCLLong (fromCULLong x)) }}\n\n\
             {body}\n\n\
             fn main() -> IO () {{ pure () }}\n"
        )
    };
    let e = elab_core_v2(&src("fn a() -> CLLong { 9223372036854775807 }\n\n\
         fn b() -> CULLong { 18446744073709551615 }"));
    assert!(e.program.is_some(), "{:?}", codes(&e));
    for (body, ty) in [
        ("fn a() -> CLLong { 9223372036854775808 }", "CLLong"),
        ("fn b() -> CULLong { 18446744073709551616 }", "CULLong"),
    ] {
        let e = elab_core_v2(&src(body));
        let cs = codes(&e);
        assert!(
            cs.iter()
                .any(|c| c == &format!("E1200: literal out of range for `{ty}`")),
            "{body}: {cs:?}"
        );
    }
    assert_eq!(tt::foreign_c_name("CLLong"), Some("long long"));
    assert_eq!(tt::foreign_c_name("CULLong"), Some("unsigned long long"));
    assert_eq!(tt::foreign_c_name("CLong"), Some("long"));
}

/// A first-order step that fails leaves the metas as they were (BUG-0327):
/// `?m a =? Pair (?n s) s`, with `s` out of the scope of `?m`, is refused
/// by pattern unification, whose renaming pruned `?n` first; the
/// first-order approximation then solves `?m := Pair ?n'`, pruning `?n`
/// again, and fails on `a =? s`. After it, neither `?m` nor `?n` is solved
/// and the metas made by pruning are gone, by `unify` and by `sub` on
/// either side (`Ev::sub_flex`). A step that succeeds keeps its solutions:
/// `?k ?c =? Pair Int Int` solves `?k := Pair Int` and `?c := Int`.
#[test]
fn a_failed_first_order_step_leaves_the_metas_unsolved() {
    use tt::{Elim, Head, Icit, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel).with_strict_refinements();
    let (m, n) = (metas.fresh(), metas.fresh());
    // `a` is the variable at level 0, `s` the one at level 1.
    let applied =
        |h: tt::MetaId, x: Val| Val::Neutral(Head::Meta(h), vec![Elim::App(x, Icit::Expl)]);
    let pair =
        |x: Val, y: Val| Val::Data(g("Prelude.Pair"), vec![(x, Icit::Expl), (y, Icit::Expl)]);
    let rhs = pair(applied(n, Val::var(1)), Val::var(1));
    let flex = applied(m, Val::var(0));
    let unchanged = |what: &str| {
        assert!(!metas.is_solved(m), "{what}: ?m is solved");
        assert!(!metas.is_solved(n), "{what}: ?n is solved");
        assert_eq!(metas.sol.borrow().len(), 2, "{what}: metas were made");
        assert!(
            metas.pruned_from.borrow().is_empty(),
            "{what}: pruned metas"
        );
    };
    assert!(ev.unify(2, &flex, &rhs).is_err());
    unchanged("unify");
    assert!(ev.sub(2, &flex, &rhs, false).is_err());
    unchanged("sub, the meta expected");
    assert!(ev.sub(2, &rhs, &flex, false).is_err());
    unchanged("sub, the meta found");
    let (k, c) = (metas.fresh(), metas.fresh());
    assert_eq!(
        (k, c),
        (2, 3),
        "the ids of the metas undone are given again"
    );
    let int = || Val::Neutral(Head::Global(g("Prelude.Int")), Vec::new());
    let unknown = Val::Neutral(Head::Meta(c), Vec::new());
    assert!(
        ev.unify(2, &applied(k, unknown), &pair(int(), int()))
            .is_ok()
    );
    assert!(metas.is_solved(k), "?k is not solved");
    assert!(metas.is_solved(c), "?c is not solved");
    assert!(!out_of_fuel.get());
}

/// What [`eval::Ev::as_kept`] leaves (BUG-0327): inside it, a failed
/// first-order step keeps its solution (`?m := Pair ?n'` for `?m a =? Pair
/// (?n s) s`, failing on `a =? s`); after it, the store, the marks, the
/// metas made by pruning, the fuel, the flags of running out of fuel and of
/// stack, the trail and the number of trials under way are as before. The
/// same inside a trial, whose own changes it keeps: the trial undoes them
/// when it fails, and drops its trail when it succeeds.
#[test]
fn as_kept_leaves_no_trace() {
    use tt::{Elim, Head, Icit, Val};
    let p = ok("x : Int\nx = 1\n");
    let g = globals(&p);
    let metas = eval::Metas::default();
    let fuel = std::cell::Cell::new(eval::FUEL);
    let out_of_fuel = std::cell::Cell::new(false);
    let out_of_stack = std::cell::Cell::new(false);
    let ev = eval::Ev::new(&p, &metas, &fuel, &out_of_fuel)
        .with_stack_flag(&out_of_stack)
        .with_strict_refinements();
    let (m, n, k) = (metas.fresh(), metas.fresh(), metas.fresh());
    let applied =
        |h: tt::MetaId, x: Val| Val::Neutral(Head::Meta(h), vec![Elim::App(x, Icit::Expl)]);
    let pair =
        |x: Val, y: Val| Val::Data(g("Prelude.Pair"), vec![(x, Icit::Expl), (y, Icit::Expl)]);
    let int = || Val::Neutral(Head::Global(g("Prelude.Int")), Vec::new());
    // `a` is the variable at level 0, `s` the one at level 1.
    let rhs = pair(applied(n, Val::var(1)), Val::var(1));
    let flex = applied(m, Val::var(0));
    let state = || {
        (
            metas
                .sol
                .borrow()
                .iter()
                .map(Option::is_some)
                .collect::<Vec<_>>(),
            metas.base_only.borrow().clone(),
            metas.base_marked.borrow().clone(),
            metas.pruned_from.borrow().clone(),
            (fuel.get(), out_of_fuel.get(), out_of_stack.get()),
            metas.trail_state(),
        )
    };
    let replay = || {
        ev.as_kept(|| {
            assert!(ev.unify(2, &flex, &rhs).is_err());
            assert!(metas.is_solved(m), "the failed step did not keep ?m");
            assert!(!metas.pruned_from.borrow().is_empty(), "nothing pruned");
            metas.make_base_only(n);
            metas.mark_walked(m);
            fuel.set(0);
            out_of_fuel.set(true);
            out_of_stack.set(true);
        })
    };
    let before = state();
    replay();
    assert_eq!(state(), before, "after as_kept");
    // Inside a trial that fails: its own solution of `?k` stays until it
    // undoes it.
    let r: Result<(), ()> = metas.trial(|| {
        metas.set(k, int());
        let inside = state();
        replay();
        assert_eq!(state(), inside, "after as_kept inside a trial");
        assert!(metas.is_solved(k), "as_kept undid the trial's change");
        Err(())
    });
    assert!(r.is_err());
    assert!(!metas.is_solved(k), "the trial did not undo ?k");
    assert_eq!(state(), before, "after the failed trial");
    // Inside a trial that succeeds: its trail is dropped at the end.
    let r: Result<(), ()> = metas.trial(|| {
        metas.set(k, int());
        replay();
        Ok(())
    });
    assert!(r.is_ok());
    assert!(metas.is_solved(k), "the trial's change was lost");
    assert_eq!(metas.trail_state(), (0, 0));
    assert_eq!(metas.sol.borrow().len(), 3, "metas were left");
}

/// A meta applied only to variables is shown `_` alone where an escape is
/// reported ([`crate::elab::hide_meta_spines`], BUG-0327); applied to other
/// terms, it keeps them, and the rest of the term is kept.
#[test]
fn meta_spines_of_variables_are_hidden() {
    use crate::elab::hide_meta_spines;
    use std::rc::Rc;
    use tt::{Icit, Term};
    let app = |f: Term, a: Term| Term::App(Rc::new(f), Rc::new(a), Icit::Expl);
    let g = Term::Global(tt::GName(0));
    let in_vars = app(app(Term::Meta(3), Term::Var(0)), Term::Var(2));
    assert_eq!(
        hide_meta_spines(&app(g.clone(), in_vars)),
        app(g.clone(), Term::Meta(3))
    );
    let in_type = app(app(Term::Meta(3), Term::Var(0)), g.clone());
    assert_eq!(hide_meta_spines(&in_type), in_type);
    let rigid = app(g.clone(), Term::Var(0));
    assert_eq!(hide_meta_spines(&rigid), rigid);
}

/// The errors of `src` ([`elab_core_v2`]), each as its message and notes.
fn error_notes(src: &str) -> Vec<(String, Vec<String>)> {
    let e = elab_core_v2(src);
    assert!(e.program.is_none(), "it succeeded");
    e.diags
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.message.clone(), d.notes.clone()))
        .collect()
}

/// A region escaping in a function with a parameter (BUG-0327, as
/// `fail/vulkan/escape_arg`): the unknown result type `?a n`, which a
/// failed first-order step solved as `Arena n`, is shown `_`, the note on
/// the escape is given, and it is the only error (the result type is not
/// reported again as not determined).
#[test]
fn an_escape_in_a_function_with_a_parameter_is_explained() {
    let src = "module Main;\n\n\
               import Data.Region;\n\n\
               fn keep[implicit r : _](reg : Arena r) -> RIO r (Arena r) { liftRIO (pure reg) }\n\n\
               fn escape(n : Int) -> IO () do {\n  \
               h <- withRegion (\\r, reg => keep reg);\n  \
               pure ()\n}\n\n\
               fn main() -> IO () { escape 1 }\n";
    let errors = error_notes(src);
    assert_eq!(
        errors,
        vec![(
            "type mismatch".to_string(),
            vec![
                "expected `RIO r _`".to_string(),
                "   found `RIO r (Arena r)`".to_string(),
                "the region `r` exists only inside the borrow or `withRegion` that binds it, \
                 so neither a reference into it nor a computation in it can be the result"
                    .to_string(),
            ]
        )]
    );
}

/// The type found is shown with the head that a failed first-order step
/// solved (BUG-0327, as `fail/refine/refined_function_in_data`): `pure
/// (divNZ 10)` against `IO (Int -> Int)` solves `?f := IO`, then fails on
/// the refinement of the parameter; the error shows `IO (…)` and tells
/// that only the refinements differ.
#[test]
fn a_failed_first_order_head_is_shown() {
    let src = "module Main;\n\n\
               fn k() -> IO (Int -> Int) { pure (divNZ 10) }\n\n\
               fn main() -> IO () { pure () }\n";
    let errors = error_notes(src);
    assert_eq!(
        errors,
        vec![(
            "type mismatch".to_string(),
            vec![
                "expected `IO (Int -> Int)`".to_string(),
                "   found `IO (refined(d : Int | d /= 0) -> Int)`".to_string(),
                "the types differ only in the refinements of a function type inside them, \
                 which must be the same there"
                    .to_string(),
            ]
        )]
    );
}
