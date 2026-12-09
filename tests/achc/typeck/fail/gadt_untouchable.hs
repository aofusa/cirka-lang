{-# LANGUAGE GADTs #-}
module Main where

-- A type from outside an alternative with GADT equalities is not inferred
-- from them (E0620): only the code outside the alternatives decides it,
-- and then the alternative's equality is checked under its equalities
-- (FEAT-0146).
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool

class Def a where
  def :: a

not :: Bool -> Bool
not True = False
not False = True

-- Nothing outside decides the type of `r`.
unused :: Expr a -> a -> Int
unused e x = let r = case e of { IntE _ -> x; BoolE _ -> x } in 0

-- The alternatives disagree, and nothing outside decides.
disagree :: Expr a -> Int
disagree e = let r = case e of { IntE n -> n; BoolE b -> b } in 0

-- Only class constraints are left on it.
classes :: Expr a -> a -> Int
classes e x = let v = case e of { IntE _ -> x; BoolE _ -> def } in 0

-- The code outside decides a type that the equality contradicts.
contradict :: Expr a -> a -> Int
contradict e x = let y = case e of { IntE _ -> x; BoolE _ -> x } in if not y then 1 else 2

main = return ()
