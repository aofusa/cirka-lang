use crate::*;
use cirka_diagnostics::SourceMap;
use cirkalang_resolve::{MemLoader, Options, resolve_program};
use std::collections::HashMap;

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
