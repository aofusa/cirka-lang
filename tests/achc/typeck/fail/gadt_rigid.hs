{-# LANGUAGE GADTs #-}
module Main where

-- A refinement holds only in its alternative.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Pair  :: Expr b -> Expr c -> Expr (b, c)

eval :: Expr a -> a
eval (IntE n) = n
eval (BoolE b) = b
eval (Pair x y) = (eval x, eval y)

-- The refinement is `a ~ Int`, not `a ~ Bool`.
bad :: Expr a -> Bool
bad (IntE n) = n
bad _ = False

-- `x` has the type `a` outside the case alternative.
leak :: Expr a -> a -> Int
leak e x = (case e of { IntE n -> n; _ -> 0 }) + x

-- Another clause is not refined.
later :: Expr a -> a -> Int
later (IntE _) _ = 0
later _ x = x

-- The fields' types of `Pair` stay existential.
escape :: Expr a -> Int
escape (Pair x _) = eval x
escape _ = 0

-- In this alternative `a` is `Bool`, not `Int`.
wrong :: Expr a -> a -> Int
wrong e x = case e of
  BoolE _ -> x
  _ -> 0

main = return ()
