{-# LANGUAGE GADTs #-}
module Main where

-- Matching a constructor with equalities needs the type of the scrutinee
-- (E0620): it is not inferred from the equalities.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool

eval e = case e of
  IntE n -> n

unwrap = \(IntE n) -> n

-- The type is known, but not at the position of the equality.
data Two a b where
  Same :: Two a a

mk :: () -> Two Int b
mk u = mk u

same = case mk () of
  Same -> True

main = return ()
