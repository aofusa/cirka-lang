use crate::tast::print_program;
use crate::*;
use achc_rename::{Options, rename_source};
use cirka_diagnostics::SourceMap;

const PRIM_SRC: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Cirka.Prim where
data Int
data Char
data Double
data IO a
data Bool = False | True
foreign import prim \"int_add\" primIntAdd :: Int -> Int -> Int
foreign import prim \"io_return\" primReturnIO :: a -> IO a
foreign import prim \"io_bind\" primBindIO :: IO a -> (a -> IO b) -> IO b
foreign import prim \"put_str\" putStr :: [Char] -> IO ()
";

const PRELUDE: &str = "{-# LANGUAGE NoImplicitPrelude #-}
module Prelude (module Prelude, module Cirka.Prim) where
import Cirka.Prim
infixl 6 +
infixr 9 .
infixr 0 $
infixl 1 >>=, >>
infixr 5 ++
(+) :: Int -> Int -> Int
x + y = primIntAdd x y
negate :: Int -> Int
negate x = x
(.) :: (b -> c) -> (a -> b) -> a -> c
(f . g) x = f (g x)
($) :: (a -> b) -> a -> b
f $ x = f x
(>>=) :: IO a -> (a -> IO b) -> IO b
(>>=) = primBindIO
(>>) :: IO a -> IO b -> IO b
m >> k = m >>= \\_ -> k
return :: a -> IO a
return = primReturnIO
data Maybe a = Nothing | Just a
map :: (a -> b) -> [a] -> [b]
map f [] = []
map f (x:xs) = f x : map f xs
(++) :: [a] -> [a] -> [a]
[] ++ ys = ys
(x:xs) ++ ys = x : (xs ++ ys)
concatMap :: (a -> [b]) -> [a] -> [b]
concatMap f [] = []
concatMap f (x:xs) = f x ++ concatMap f xs
enumFromTo :: Int -> Int -> [Int]
enumFromTo a b = []
";

fn tc(src: &str) -> Result<tast::Program, Vec<String>> {
    let mods = [("Cirka.Prim", PRIM_SRC), ("Prelude", PRELUDE)];
    let mut sm = SourceMap::new();
    let p = rename_source(&mut sm, src, &mods, &Options::default()).map_err(|es| {
        es.iter()
            .map(|d| {
                format!(
                    "rename {}: {}",
                    d.code.clone().unwrap_or_default(),
                    d.message
                )
            })
            .collect::<Vec<_>>()
    })?;
    typecheck(&p).map_err(|es| {
        es.iter()
            .map(|d| format!("{}: {}", d.code.clone().unwrap_or_default(), d.message))
            .collect()
    })
}

/// The type of a top-level binding of `Main`.
fn ty_of(p: &tast::Program, name: &str) -> String {
    let full = format!("Main.{name}");
    for g in &p.binds {
        for b in g.binds() {
            if b.name == full {
                return show(&b.ty);
            }
        }
    }
    panic!("no binding {name}\n{}", print_program(p))
}

fn errs(src: &str) -> Vec<String> {
    match tc(src) {
        Ok(p) => panic!("expected errors\n{}", print_program(&p)),
        Err(e) => e,
    }
}

#[test]
fn infers_polymorphic_functions() {
    let p = tc("id x = x\nconst x y = x\ncompose f g x = f (g x)\npair = (id 1, id 'c')\nmain = putStr \"hi\"\n").unwrap();
    let id = ty_of(&p, "id");
    let (a, b) = id.split_once(" -> ").unwrap();
    assert_eq!(a, b, "{id}");
    let c = ty_of(&p, "compose");
    assert_eq!(c, "(a -> b) -> (c -> a) -> c -> b");
    assert_eq!(ty_of(&p, "pair"), "(Int, Char)");
    assert_eq!(p.main.as_deref(), Some("Main.main"));
}

#[test]
fn recursion_and_mutual_recursion() {
    let p = tc("len [] = 0\nlen (_:xs) = 1 + len xs\n\
         isEven 0 = True\nisEven n = isOdd (n + negate 1)\n\
         isOdd 0 = False\nisOdd n = isEven (n + negate 1)\n\
         main = return ()\n")
    .unwrap();
    assert!(ty_of(&p, "len").ends_with("] -> Int"));
    assert_eq!(ty_of(&p, "isEven"), "Int -> Bool");
    assert_eq!(ty_of(&p, "isOdd"), "Int -> Bool");
    let dump = print_program(&p);
    assert!(dump.contains("rec\nMain.isEven"), "{dump}");
}

#[test]
fn signatures_and_polymorphic_recursion() {
    let p = tc("data Nested a = Flat a | Nest (Nested [a])\n\
         depth :: Nested a -> Int\n\
         depth (Flat _) = 0\n\
         depth (Nest n) = 1 + depth n\n\
         main :: IO ()\nmain = return ()\n")
    .unwrap();
    assert_eq!(ty_of(&p, "depth"), "Nested a -> Int");
}

#[test]
fn let_polymorphism_and_sugar() {
    let p = tc("f = let g x = x in (g 1, g True)\n\
         h xs = [x + 1 | x <- xs, x == x]\n\
         x == y = True\n\
         sec = map (+ 1) [1, 2]\n\
         sec2 = map (1 +) [1]\n\
         k = \\case { Just x -> x; Nothing -> 0 }\n\
         main = do\n  putStr \"a\"\n  s <- return \"b\"\n  let t = s ++ s\n  putStr t\n");
    // `\\case` needs LambdaCase; the renamer/parser accepts it only with
    // the extension, so check the rest without it.
    let p = match p {
        Ok(p) => p,
        Err(_) => tc("f = let g x = x in (g 1, g True)\n\
             h xs = [x + 1 | x <- xs, x == x]\n\
             x == y = True\n\
             sec = map (+ 1) [1, 2]\n\
             sec2 = map (1 +) [1]\n\
             main = do\n  putStr \"a\"\n  s <- return \"b\"\n  let t = s ++ s\n  putStr t\n")
        .unwrap(),
    };
    assert_eq!(ty_of(&p, "f"), "(Int, Bool)");
    assert_eq!(ty_of(&p, "h"), "[Int] -> [Int]");
    assert_eq!(ty_of(&p, "sec"), "[Int]");
    assert_eq!(ty_of(&p, "main"), "IO ()");
}

#[test]
fn records() {
    let p = tc("data P = P { px :: Int, py :: Int }\n\
         mk = P { px = 1, py = 2 }\n\
         sx = px mk\n\
         upd p = p { py = 3 }\n\
         main = return ()\n")
    .unwrap();
    assert_eq!(ty_of(&p, "sx"), "Int");
    assert_eq!(ty_of(&p, "upd"), "P -> P");
}

#[test]
fn type_errors() {
    let e = errs("f = 1 + 'c'\nmain = return ()\n");
    assert!(e[0].starts_with("E0601"), "{e:?}");
    let e = errs("f x = x x\nmain = return ()\n");
    assert!(e[0].starts_with("E0602"), "{e:?}");
    let e = errs("f :: a -> Int\nf x = x\nmain = return ()\n");
    assert!(e[0].starts_with("E0604"), "{e:?}");
    let e = errs("f 0 = 1\nf x y = 2\nmain = return ()\n");
    assert!(e[0].starts_with("E0605"), "{e:?}");
    let e = errs("g :: Int\nmain = return ()\n");
    assert!(e[0].contains("E0606"), "{e:?}");
    let e = errs("main = 1\n");
    assert!(e[0].starts_with("E0601"), "{e:?}");
    let e = errs("class C a where\n  m :: a -> a\nf = m 'c'\nmain = return ()\n");
    assert!(e[0].starts_with("E0608"), "{e:?}");
    let e = errs(
        "class C a where\n  m :: a -> Bool\nclass D a where\n  d :: a\nf = m d\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0609"), "{e:?}");
    let e = errs("class C a where\n  m :: a -> a\nf :: a -> a\nf x = m x\nmain = return ()\n");
    assert!(e[0].starts_with("E0608"), "{e:?}");
    let e = errs(
        "class C a where\n  m :: a\ninstance C Bool where\n  m = True\ninstance C Bool where\n  m = False\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0612"), "{e:?}");
    let e =
        errs("data T = T\nclass C a where\n  m :: a\ndata U = U deriving (C)\nmain = return ()\n");
    assert!(e[0].starts_with("E0615"), "{e:?}");
}

/// The data declaration of a program (FEAT-0140 tests).
fn data_of<'p>(p: &'p tast::Program, name: &str) -> &'p tast::DataDecl {
    let full = format!("Main.{name}");
    p.datas
        .iter()
        .find(|d| d.name == full)
        .unwrap_or_else(|| panic!("no data {name}\n{}", print_program(p)))
}

#[test]
fn vanilla_gadt_syntax_is_haskell98() {
    // Own variable names, an explicit forall, a record with a strict field
    // and a newtype: the typed program equals that of the H98 form.
    let gadt = tc("{-# LANGUAGE GADTs #-}\nmodule Main where\n\
         data T a where\n  A :: T b\n  B :: forall c. { f :: !c, g :: Int } -> T c\n\
         newtype N a where N :: x -> N x\n\
         h (B x _) = N x\nmain = return ()\n")
    .unwrap();
    let h98 = tc("module Main where\n\
         data T a = A | B { f :: !a, g :: Int }\n\
         newtype N a = N a\n\
         h (B x _) = N x\nmain = return ()\n")
    .unwrap();
    assert_eq!(print_program(&gadt), print_program(&h98));
    assert!(data_of(&gadt, "T").cons.iter().all(|c| c.vanilla()));
}

#[test]
fn gadt_and_existential_normal_form() {
    let p = tc(
        "{-# LANGUAGE GADTs, ExistentialQuantification #-}\nmodule Main where\n\
         class Show a where\n  show :: a -> [Char]\n\
         data E a where\n  IntE :: !Int -> E Int\n  If :: E Bool -> E b -> E b -> E b\n  \
         Pair :: forall b c. Show b => E b -> E c -> E (b, c)\n  \
         TInt :: (a ~ Int) => a -> E a\n  Elim :: (b ~ Int) => b -> E a\n\
         data S = forall s. Show s => MkS s | NoS\n\
         data P f where\n  MkP :: P Maybe\n\
         data D a b where\n  Same :: x -> D x x\n\
         main = return ()\n",
    )
    .unwrap();
    let e = data_of(&p, "E");
    let con = |n: &str| {
        e.cons
            .iter()
            .find(|c| c.name == format!("Main.{n}"))
            .unwrap()
    };
    let int_e = con("IntE");
    assert_eq!((int_e.ndicts, int_e.exists.len()), (0, 0));
    assert_eq!(int_e.eqs, vec![(0, Ty::Con(prim("Int")))]);
    assert_eq!(int_e.strict, vec![true]);
    assert!(con("If").vanilla());
    assert_eq!(
        con("If").fields[1],
        Ty::con("Main.E", vec![Ty::Var("a".into())])
    );
    // `forall b c`: b and c are existential, the dictionary comes first.
    let pair = con("Pair");
    assert_eq!(
        (pair.ndicts, pair.exists.len(), pair.fields.len()),
        (1, 2, 3)
    );
    assert_eq!(pair.strict, vec![false, false, false]);
    let b = Ty::Var(pair.exists[0].0.clone());
    let c = Ty::Var(pair.exists[1].0.clone());
    assert_eq!(
        pair.fields[0],
        Ty::App(Box::new(Ty::Con("Main.Show".into())), Box::new(b.clone()))
    );
    assert_eq!(pair.eqs, vec![(0, Ty::con(&tuple_tc(2), vec![b, c]))]);
    // The second `x` of the result is an equality with the first.
    let same = &data_of(&p, "D").cons[0];
    assert!(same.exists.is_empty(), "{same:?}");
    assert_eq!(same.eqs, vec![(1, Ty::Var("a".into()))]);
    assert_eq!(same.fields, vec![Ty::Var("a".into())]);
    // `a ~ Int` joins the equalities; `b ~ Int` replaces `b`.
    let t_int = con("TInt");
    assert_eq!(t_int.eqs, vec![(0, Ty::Con(prim("Int")))]);
    assert_eq!(t_int.fields, vec![Ty::Var("a".into())]);
    let elim = con("Elim");
    assert!(elim.vanilla(), "{elim:?}");
    assert_eq!(elim.fields, vec![Ty::Con(prim("Int"))]);
    let s = data_of(&p, "S");
    assert_eq!((s.cons[0].ndicts, s.cons[0].exists.len()), (1, 1));
    assert!(s.cons[1].vanilla());
    // A parameter used only in an equality has its type's kind.
    assert_eq!(data_of(&p, "P").params[0].1, Kind::arity(1));
}

#[test]
fn gadt_declaration_errors() {
    let e = errs(
        "{-# LANGUAGE GADTs #-}\nmodule Main where\ndata T where\n  C :: Int -> Maybe Int\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0624"), "{e:?}");
    let e = errs(
        "{-# LANGUAGE ExistentialQuantification #-}\nmodule Main where\nnewtype N = forall a. N a\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0624"), "{e:?}");
    // A higher-kinded existential (FEAT-0146): its kind from its uses.
    let p = tc(
        "{-# LANGUAGE ExistentialQuantification #-}\nmodule Main where\ndata F = forall f. F (f Int)\nmain = return ()\n",
    )
    .unwrap();
    assert_eq!(data_of(&p, "F").cons[0].exists[0].1, Kind::arity(1));
    // A record with an existential field is accepted (FEAT-0146); its
    // selector is not a function (E0621).
    let e = errs(
        "{-# LANGUAGE ExistentialQuantification #-}\nmodule Main where\ndata R = forall a. R { r :: a }\ng x = r x\nmain = return ()\n",
    );
    assert!(e.len() == 1 && e[0].starts_with("E0621"), "{e:?}");
    let e = errs(
        "{-# LANGUAGE ExistentialQuantification, KindSignatures #-}\nmodule Main where\ndata L = forall (a :: LType). L a\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0624"), "{e:?}");
    let e = errs(
        "{-# LANGUAGE ExistentialQuantification #-}\nmodule Main where\nclass Eq a where\n  eq :: a -> a -> Bool\ndata S = forall a. S a deriving Eq\nmain = return ()\n",
    );
    assert!(e[0].starts_with("E0615"), "{e:?}");
    // A match on a scrutinee of unknown type is a diagnostic (E0620),
    // never a panic; at a known type it is accepted.
    let e = errs(
        "{-# LANGUAGE GADTs #-}\nmodule Main where\ndata E a where\n  IntE :: Int -> E Int\n\
         f (IntE n) = n\ng = IntE 1\nh = case IntE 2 of { IntE _ -> 0 }\nk = [x | IntE x <- []]\n\
         main = do\n  IntE y <- return (IntE 3)\n  return ()\n",
    );
    assert!(
        e.len() == 2 && e.iter().all(|x| x.starts_with("E0620")),
        "{e:?}"
    );
}

#[test]
fn gadt_equalities() {
    let p = tc("{-# LANGUAGE GADTs #-}\nmodule Main where\n\
         data E a where\n  IntE :: Int -> E Int\n  BoolE :: Bool -> E Bool\n\
         data Eql a b where\n  Refl :: Eql a a\n\
         mk n = IntE n\n\
         eval :: E a -> a\neval (IntE n) = n\neval (BoolE b) = b\n\
         cast :: Eql a b -> a -> b\ncast Refl x = x\n\
         refl = Refl\n\
         main = return (eval (mk 1))\n")
    .unwrap();
    // Construction unifies the equalities.
    assert_eq!(ty_of(&p, "mk"), "Int -> E Int");
    assert_eq!(ty_of(&p, "refl"), "Eql a a");
    assert_eq!(ty_of(&p, "eval"), "E a -> a");
    assert_eq!(ty_of(&p, "cast"), "Eql a b -> a -> b");
    // Refinements are local to their alternative.
    for body in [
        "f :: E a -> a -> Bool\nf (IntE _) x = x",
        "f :: E a -> a -> Int\nf e x = (case e of { IntE n -> n }) + x",
        "f :: Eql a b -> b -> a\nf _ x = x",
    ] {
        let e = errs(&format!(
            "{{-# LANGUAGE GADTs #-}}\nmodule Main where\n\
             data E a where\n  IntE :: Int -> E Int\n\
             data Eql a b where\n  Refl :: Eql a a\n{body}\nmain = return ()\n"
        ));
        assert!(
            e.iter()
                .any(|x| x.starts_with("E0601") || x.starts_with("E0604")),
            "{body}: {e:?}"
        );
    }
}

#[test]
fn gadt_evidence() {
    // The boundaries of a refined alternative are explicit coercions in
    // the typed program (14-achc-advanced.md §2.1).
    let p = tc("{-# LANGUAGE GADTs #-}\nmodule Main where\n\
         data E a where\n  IntE :: Int -> E Int\n  BoolE :: Bool -> E Bool\n\
         bump :: E a -> a -> a\nbump (IntE _) x = x + 1\nbump _ x = x\n\
         col :: E a -> a -> Int\ncol (BoolE _) True = 1\ncol (IntE _) 0 = 2\ncol _ _ = 0\n\
         outer :: E a -> a -> Int\nouter e x = let y = x in case e of { IntE _ -> y; _ -> 0 }\n\
         main = return ()\n")
    .unwrap();
    let out = print_program(&p);
    // (a) the alternative's value; (b) a variable bound outside it.
    assert!(
        out.contains("(coerce ((Prelude.+ (coerce x#") && out.contains(":: Int)) 1) :: a)"),
        "{out}"
    );
    // (b) a let-bound local from outside the alternative.
    assert!(
        out.contains("(coerce y#") && out.contains(" :: Int)"),
        "{out}"
    );
    // (d) a later column matched at the refined type.
    assert!(
        out.contains("(BoolE _) (coerce True :: Bool) -> 1")
            && out.contains("(IntE _) (coerce 0 :: Int) -> 2"),
        "{out}"
    );
    // Without GADT equalities, nothing is coerced.
    let p = tc("module Main where\nf :: Maybe a -> a -> a\nf (Just y) _ = y\nf _ x = x\nmain = return ()\n")
        .unwrap();
    assert!(!print_program(&p).contains("coerce"));
}

#[test]
fn existential_construction_and_matching() {
    let p = tc(
        "{-# LANGUAGE ExistentialQuantification #-}\nmodule Main where\n\
         class Show a where\n  show :: a -> [Char]\n\
         instance Show Int where\n  show _ = \"i\"\n\
         data S = forall s. Show s => MkS s | NoS\n\
         pack x = MkS x\n\
         unpack (MkS x) = show x\nunpack NoS = \"\"\n\
         lam = \\(MkS x) -> show x\n\
         isS MkS {} = True\nisS _ = False\n\
         main = putStr (unpack (pack (1 :: Int)))\n",
    )
    .unwrap();
    // The context is inferred from the constructor's; the packed
    // dictionary solves the constraints of the branch.
    assert_eq!(ty_of(&p, "pack"), "Show a -> a -> S");
    assert_eq!(ty_of(&p, "unpack"), "S -> [Char]");
    assert_eq!(ty_of(&p, "lam"), "S -> [Char]");
    assert_eq!(ty_of(&p, "isS"), "S -> Bool");
    // Each pattern binds its own skolem, which is `Any` in Core.
    let s = data_of(&p, "S");
    assert!(s.cons[0].exists.iter().all(|x| p.any_vars.contains(&x.0)));
    assert!(p.any_vars.len() >= 4, "{:?}", p.any_vars);
}

#[test]
fn existential_errors() {
    let pre = "{-# LANGUAGE ExistentialQuantification, LambdaCase #-}\nmodule Main where\n\
               class Show a where\n  show :: a -> [Char]\n\
               data T = forall a. MkT a | NoT\n\
               data U = forall a. Show a => MkU a\n";
    let case = |body: &str| errs(&format!("{pre}{body}\nmain = return ()\n"));
    // Escapes (E0621), also through a signature's variable and `\case`.
    for body in [
        "f (MkT x) = x",
        "f :: T -> a\nf (MkT x) = x",
        "f = \\case { MkT x -> Just x; NoT -> Nothing }",
        "f t = [y | MkT y <- [t]]",
        "f u = case u of { MkU x -> (\\_ -> x) }",
        "f t | MkT x <- t = Just x\nf _ = Nothing",
    ] {
        let e = case(body);
        assert!(e.iter().any(|x| x.starts_with("E0621")), "{body}: {e:?}");
    }
    // A missing instance names the constructor (E0608).
    let e = case("f (MkT x) = show x");
    assert!(e[0].starts_with("E0608"), "{e:?}");
    // Lazy patterns and pattern bindings (E0622).
    for body in [
        "f ~(MkT _) = 0",
        "f t = let { MkT _ = t } in 0",
        "f t = 0 where { (MkU _, _) = (t, t) }",
    ] {
        let e = case(body);
        assert!(e.iter().any(|x| x.starts_with("E0622")), "{body}: {e:?}");
    }
    // Pattern guards open a branch scope (FEAT-0146), also in the guards
    // of `case` alternatives and after other guards.
    for body in [
        "f t | MkT _ <- t = 0\nf _ = 1",
        "f :: U -> [Char]\nf u | MkU x <- u = show x",
        "f :: Maybe U -> [Char]\nf m = case m of { Just u | MkU x <- u, True -> show x; _ -> [] }",
    ] {
        let r = tc(&format!("{pre}{body}\nmain = return ()\n"));
        assert!(r.is_ok(), "{body}: {:?}", r.err());
    }
}

/// The representation kinds of the parameters of data type `name`.
fn data_kinds(p: &tast::Program, name: &str) -> Vec<Kind> {
    let full = format!("Main.{name}");
    p.datas
        .iter()
        .find(|d| d.name == full)
        .unwrap_or_else(|| panic!("no data {name}"))
        .params
        .iter()
        .map(|x| x.1.clone())
        .collect()
}

#[test]
fn kinds_are_inferred_from_uses() {
    // FEAT-0142: `f` takes a type constructor (BUG-0057 had `Type -> Type`).
    let p = tc("data T f = T (f Maybe)\ndata G m = G (m Int)\nx :: T G\nx = T (G Nothing)\nmain = return ()\n")
        .unwrap();
    let star = || Box::new(Kind::Star);
    assert_eq!(
        data_kinds(&p, "T"),
        vec![Kind::Arrow(Box::new(Kind::Arrow(star(), star())), star())]
    );
    assert_eq!(data_kinds(&p, "G"), vec![Kind::Arrow(star(), star())]);
    // Mutually recursive declarations get their kinds together.
    let p = tc("data A f = A (f Int) (B f)\ndata B g = B (A g)\nmain = return ()\n").unwrap();
    assert_eq!(data_kinds(&p, "B"), vec![Kind::Arrow(star(), star())]);
}

#[test]
fn kinds_default_to_type_without_poly_kinds() {
    let e = errs("data P a = P\nx :: P Maybe\nx = P\nmain = return ()\n");
    assert!(
        e.iter()
            .any(|m| m.starts_with("E0630: expected a type, but `Maybe` has kind `Type -> Type`")),
        "{e:?}"
    );
    let p = tc("{-# LANGUAGE PolyKinds #-}\nmodule Main where\ndata P a = P\nx :: P Maybe\nx = P\ny :: P Int\ny = P\nmain = return ()\n")
        .unwrap();
    assert_eq!(data_kinds(&p, "P"), vec![Kind::Star]);
}

#[test]
fn promoted_constructors_in_messages() {
    let e = errs(
        "{-# LANGUAGE DataKinds, GADTs, KindSignatures #-}\nmodule Main where\n\
         data Nat = Z | S Nat\n\
         data V (n :: Nat) where\n  VN :: V 'Z\n  VC :: V n -> V ('S n)\n\
         f :: V ('S 'Z) -> Int\nf _ = 1\n\
         g = f VN\nmain = return ()\n",
    );
    assert!(
        e.iter().any(|m| m.contains("'S 'Z") && m.contains("'Z")),
        "{e:?}"
    );
}

#[test]
fn ltype_constructors_are_not_promoted() {
    let e = errs(
        "{-# LANGUAGE DataKinds, KindSignatures #-}\nmodule Main where\n\
         data H :: LType where\n  H :: Int -> H\n\
         data P (h :: H) = P\nx :: P 'H\nx = P\nmain = return ()\n",
    );
    assert!(
        e.iter()
            .any(|m| m.contains("the linear-only type `H` cannot be used as a kind")),
        "{e:?}"
    );
}

/// A type from outside a GADT alternative is decided by the code outside
/// the alternatives, and the alternative's equality on it is checked under
/// the alternative's equalities (FEAT-0146), as in GHC.
#[test]
fn gadt_outside_types_are_decided_outside() {
    let head = "{-# LANGUAGE GADTs #-}\nmodule Main where\ndata E a where\n  I :: Int -> E Int\n  \
                B :: Bool -> E Bool\nnot :: Bool -> Bool\nnot True = False\nnot False = True\n";
    for b in [
        "f :: E a -> a -> Int\nf e x = let r = case e of { I _ -> x } in r + 1\n",
        "f :: E a -> Int\nf e = r\n  where\n    r = case e of { I n -> n; B b -> 0 }\n",
        "f :: E a -> a -> Bool\nf e x = let r = case e of { B _ -> x; I _ -> True } in not r\n",
    ] {
        let src = format!("{head}{b}main = return ()\n");
        assert!(tc(&src).is_ok(), "{b}: {:?}", tc(&src).err());
    }
    // Nothing outside decides it, or the alternatives disagree.
    for b in [
        "f :: E a -> a -> Int\nf e x = let r = case e of { I _ -> x } in 0\n",
        "f :: E a -> Int\nf e = let r = case e of { I n -> n; B b -> b } in 0\n",
    ] {
        let e = errs(&format!("{head}{b}main = return ()\n"));
        assert!(e.len() == 1 && e[0].starts_with("E0620"), "{b}: {e:?}");
    }
    // The code outside contradicts the alternative's equality.
    let e = errs(&format!(
        "{head}f :: E a -> a -> Int\nf e x = let r = case e of {{ I _ -> x }} in if not r then 1 else 2\n\
         main = return ()\n"
    ));
    assert!(e.len() == 1 && e[0].starts_with("E0601"), "{e:?}");
}

/// A chain of operators is flat in the source but nested in the type
/// checker: beyond the stack budget it is reported once (E0003) instead of
/// overflowing the stack; with the compiler's budget it is checked
/// (BUG-0070).
#[test]
fn chains_beyond_the_stack_budget() {
    let chain = vec!["1"; 3000].join(" + ");
    let src =
        format!("module Main where\nx :: Int\nx = {chain}\nmain :: IO ()\nmain = return ()\n");
    let check = |budget: usize| {
        let src = src.clone();
        std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn(move || {
                cirka_diagnostics::stack::set_budget(budget);
                tc(&src).map(|_| ())
            })
            .unwrap()
            .join()
            .unwrap()
    };
    assert_eq!(
        check(2 << 20),
        Err(vec!["E0003: the program is nested too deeply".to_string()])
    );
    assert_eq!(check(256 << 20), Ok(()));
}
