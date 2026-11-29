{-# LANGUAGE GADTs #-}
module Main where

-- Coverage of GADT matches (FEAT-0140): a constructor whose equalities
-- rule out the scrutinee's type needs no alternative (no W0610 for
-- `evalInt`, nor for `unPair`), while a genuinely missing constructor
-- still warns (`partial` has no `Add` alternative).
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  Pair  :: Expr b -> Expr c -> Expr (b, c)

evalInt :: Expr Int -> Int
evalInt (IntE n) = n
evalInt (Add x y) = evalInt x + evalInt y

unPair :: Expr (Int, Bool) -> (Int, Bool)
unPair (Pair x (BoolE b)) = (evalInt x, b)

isTrue :: Expr Bool -> Bool
isTrue e = case e of
  BoolE b -> b

partial :: Expr Int -> Int
partial (IntE n) = n

main :: IO ()
main = print (evalInt (Add (IntE 1) (IntE 2)), unPair (Pair (IntE 3) (BoolE True)), isTrue (BoolE False), partial (IntE 4))
