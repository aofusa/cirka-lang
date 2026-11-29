{-# LANGUAGE GADTs #-}
module Main where

-- Under the equality `a ~ Int` of a branch, a type from outside the branch
-- is not inferred (E0620): `r` needs a signature.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool

k :: Expr a -> Int
k e = let r = case e of { IntE n -> n } in r

w :: Expr a -> Int
w e = r
  where
    r = case e of
      IntE n -> n + 1
      _ -> 0

main = return ()
