{-# LANGUAGE GADTs #-}
module Main where

-- An alternative whose equalities contradict the scrutinee's type can
-- never match (W0623): its right-hand side is not checked and becomes a
-- run-time error (the scrutinee is still evaluated).
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  Pair  :: Expr b -> Expr c -> Expr (b, c)

h :: Expr Int -> Int
h (IntE n) = n
h (BoolE _) = 0
h (Add x y) = h x + h y

k :: Expr Bool -> Int
k e = case e of
  BoolE b -> if b then 1 else 0
  IntE n -> n
  _ -> 2

-- In a nested pattern.
p :: Expr (Int, Int) -> Int
p (Pair (BoolE _) _) = 0
p (Pair (IntE n) (IntE m)) = n + m
p _ = 1

main = return ()
