{-# LANGUAGE GADTs, LambdaCase #-}
module Main where

-- GADT equalities (FEAT-0140): construction unifies a constructor's
-- equalities; a match gives them to its branch as a refinement of the
-- scrutinee's rigid type variables (`a ~ Int` in `eval (IntE n) = n`).
class Add a where
  add :: a -> a -> a

class Same a where
  same :: a -> a -> Bool

-- No instance: only a given solves it.
class Pretty a where
  pretty :: a -> Int

instance Add Int where
  add = (+)

instance Same Int where
  same = (==)

instance Same Bool where
  same x y = if x then y else if y then False else True

data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a
  Eq    :: Expr Int -> Expr Int -> Expr Bool
  Pair  :: Expr b -> Expr c -> Expr (b, c)
  Fst   :: Expr (b, c) -> Expr b

eval :: Expr a -> a
eval (IntE n) = n
eval (BoolE b) = b
eval (Add x y) = add (eval x) (eval y)
eval (If c t e) = if eval c then eval t else eval e
eval (Eq x y) = same (eval x) (eval y)
eval (Pair x y) = (eval x, eval y)
eval (Fst p) = case eval p of
  (x, _) -> x

-- No alternative for the constructors of other types.
evalInt :: Expr Int -> Int
evalInt (IntE n) = n
evalInt (Add x y) = evalInt x + evalInt y
evalInt (If c t e) = if eval c then evalInt t else evalInt e
evalInt (Fst p) = case eval p of
  (x, _) -> x

-- A variable bound outside the refined alternative, at the refined type.
bump :: Expr a -> a -> a
bump (IntE _) x = x + 1
bump (BoolE _) x = if x then False else True
bump _ x = x

-- A constraint solved through the refinement: `Add a` is `Add Int`.
double :: Expr a -> a -> a
double (IntE _) x = add x x
double _ x = x

-- The signature's `Pretty a` solves `Pretty Int` through the refinement.
prettyInt :: Pretty a => Expr a -> Int -> Int
prettyInt (IntE _) n = pretty n
prettyInt _ n = n

-- A later column matched at a refined type.
g :: Expr a -> a -> Int
g (BoolE _) True = 1
g (IntE _) 0 = 2
g _ _ = 0

-- A nested pattern refines an existential type of the outer one.
left :: Expr a -> Int
left (Pair (IntE n) y) = n + size y
left _ = 0

-- Equalities between the scrutinee's variables and existential ones.
first :: Expr (a, b) -> a
first (Pair x _) = eval x
first (Fst p) = case eval p of
  (x, _) -> fst' x
  where
    fst' (u, _) = u

size :: Expr a -> Int
size (Add x y) = size x + size y
size (If c t e) = size c + size t + size e
size (Eq x y) = size x + size y
size (Pair x y) = size x + size y
size (Fst p) = size p
size _ = 1

describe :: Expr a -> Int
describe e = case e of
  IntE n -> n
  BoolE b -> if b then 1 else 0
  _ -> 2

isTrue :: Expr Bool -> Bool
isTrue = \case
  BoolE b -> b
  _ -> False

unInt :: Expr Int -> Int
unInt = \(IntE n) -> n

-- A type equality witness: equalities between two rigid variables.
data Equal a b where
  Refl :: Equal a a

castWith :: Equal a b -> a -> b
castWith Refl x = x

sym :: Equal a b -> Equal b a
sym Refl = Refl

trans :: Equal a b -> Equal b c -> Equal a c
trans Refl Refl = Refl

-- A typed representation of types.
data Ty a where
  TInt :: Ty Int
  TBool :: Ty Bool

eqT :: Ty a -> a -> a -> Bool
eqT TInt x y = x == y
eqT TBool x y = same x y

intRefl :: Equal Int Int
intRefl = Refl

three = IntE 3

expr1 = If (Eq (IntE 1) (IntE 2)) (IntE 3) (Add (IntE 4) (IntE 5))

pair = Pair (IntE 1) (BoolE True)

main = return (eval expr1, eval (Fst pair), castWith intRefl 1)
