{-# LANGUAGE GADTs, ExistentialQuantification #-}
module Main where

-- GADT equalities in Core (FEAT-0140): a refined parameter stays a data
-- parameter, and every boundary between the refined types of an
-- alternative and the types outside it is a `cast`: the alternative's
-- body to the match's type, a variable bound outside the alternative to
-- its refined type, a given dictionary used through the refinement, and a
-- later column matched at a refined type. `Showable` packs a dictionary of
-- a local class.
class Pretty a where
  pretty :: a -> Int

instance Pretty Int where
  pretty n = n

instance Pretty Bool where
  pretty b = if b then 1 else 0

data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a
  Pair  :: Expr b -> Expr c -> Expr (b, c)

eval :: Expr a -> a
eval (IntE n) = n
eval (BoolE b) = b
eval (Add x y) = eval x + eval y
eval (If c t e) = if eval c then eval t else eval e
eval (Pair x y) = (eval x, eval y)

-- No alternative (and no default) for the constructors of other types.
evalInt :: Expr Int -> Int
evalInt (IntE n) = n
evalInt (Add x y) = evalInt x + evalInt y
evalInt (If c t e) = if eval c then evalInt t else evalInt e

-- A variable bound outside the refined alternative.
bump :: Expr a -> a -> a
bump (IntE _) x = x + 1
bump _ x = x

-- A later column matched at a refined type.
isOne :: Expr a -> a -> Bool
isOne (IntE _) 1 = True
isOne (BoolE _) True = True
isOne _ _ = False

-- The signature's dictionary used through the refinement.
prettyInt :: Pretty a => Expr a -> Int -> Int
prettyInt (IntE _) n = pretty n
prettyInt _ n = n

expr :: Expr Int
expr = If (BoolE True) (IntE 3) (Add (IntE 4) (IntE 5))

pair :: Expr (Int, Bool)
pair = Pair (IntE 1) (BoolE False)

data Showable = forall a. Pretty a => MkShowable a

instance Pretty Showable where
  pretty (MkShowable x) = pretty x

shown :: [Showable]
shown = [MkShowable (1 :: Int), MkShowable True]

main = return (eval expr, eval pair, map pretty shown)
