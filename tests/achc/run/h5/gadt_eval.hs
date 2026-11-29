{-# LANGUAGE GADTs #-}
module Main where

-- A typed expression language with GADT equalities (FEAT-0140): `eval`
-- returns a value of the expression's own type, with no tags and no
-- run-time checks.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a
  Eq    :: Expr Int -> Expr Int -> Expr Bool
  Pair  :: Expr b -> Expr c -> Expr (b, c)
  Fst   :: Expr (b, c) -> Expr b
  Snd   :: Expr (b, c) -> Expr c

eval :: Expr a -> a
eval (IntE n) = n
eval (BoolE b) = b
eval (Add x y) = eval x + eval y
eval (If c t e) = if eval c then eval t else eval e
eval (Eq x y) = eval x == eval y
eval (Pair x y) = (eval x, eval y)
eval (Fst p) = fst (eval p)
eval (Snd p) = snd (eval p)

-- The constructors of other types need no alternative.
evalInt :: Expr Int -> Int
evalInt (IntE n) = n
evalInt (Add x y) = evalInt x + evalInt y
evalInt (If c t e) = if eval c then evalInt t else evalInt e
evalInt (Fst p) = fst (eval p)
evalInt (Snd p) = snd (eval p)

size :: Expr a -> Int
size (Add x y) = 1 + size x + size y
size (If c t e) = 1 + size c + size t + size e
size (Eq x y) = 1 + size x + size y
size (Pair x y) = 1 + size x + size y
size (Fst p) = 1 + size p
size (Snd p) = 1 + size p
size _ = 1

-- Constant folding keeps the type.
fold :: Expr a -> Expr a
fold (Add x y) = case (fold x, fold y) of
  (IntE m, IntE n) -> IntE (m + n)
  (x', y') -> Add x' y'
fold (If c t e) = case fold c of
  BoolE True -> fold t
  BoolE False -> fold e
  c' -> If c' (fold t) (fold e)
fold (Eq x y) = Eq (fold x) (fold y)
fold (Pair x y) = Pair (fold x) (fold y)
fold (Fst p) = Fst (fold p)
fold (Snd p) = Snd (fold p)
fold e = e

seven :: Expr Int
seven = If (Eq (IntE 1) (IntE 2)) (IntE 0) (Add (IntE 3) (IntE 4))

main :: IO ()
main = do
  print (eval seven)
  print (eval (Eq (Add (IntE 1) (IntE 2)) (IntE 3)))
  print (eval (Pair (Fst (Pair (IntE 3) (BoolE True))) (Snd (Pair (IntE 0) (BoolE False)))))
  print (evalInt (Add seven (Fst (Pair (IntE 10) (BoolE True)))))
  print (size seven, size (fold seven), eval (fold seven))
  print (map eval [IntE 1, Add (IntE 2) (IntE 3), If (BoolE False) (IntE 4) (IntE 5)])
