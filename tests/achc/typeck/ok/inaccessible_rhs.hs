{-# LANGUAGE GADTs #-}
module Main where

-- The right-hand side of an inaccessible alternative (W0623) is
-- type-checked under the consistent part of its equalities, as GHC does:
-- `(Int, x) ~ (Bool, y)` still gives `x ~ y`. A right-hand side that is
-- well typed without the contradictory equality is accepted.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool

data Eq2 a b where
  Refl :: Eq2 a a

pairs :: Eq2 (Int, x) (Bool, y) -> x -> y
pairs Refl v = v

h :: Expr Int -> Int
h (IntE n) = n
h (BoolE b) = if b then 1 else 0

k :: Expr Bool -> Int
k e = case e of
  BoolE _ -> 1
  IntE n -> n

main = return ()
