-- same-cost-as: gadt_hand.hs
-- GADT equalities cost nothing (FEAT-0140): the evaluator of a typed
-- expression, whose alternatives cast their results to the index, runs and
-- compiles like gadt_hand.hs, the evaluator of the same expressions without
-- the index.
{-# LANGUAGE GADTs #-}
module Main where

data E a where
  Lit :: Int -> E Int
  Add :: E Int -> E Int -> E Int
  Mul :: E Int -> E Int -> E Int

eval :: E a -> a
eval (Lit n) = n
eval (Add x y) = eval x + eval y
eval (Mul x y) = eval x * eval y

expr :: Int -> E Int
expr n = Add (Mul (Lit 2) (Lit n)) (Add (Lit n) (Lit 1))

loop :: Int -> Int -> Int
loop acc 0 = acc
loop acc n = loop (acc + eval (expr n)) (n - 1)

main :: IO ()
main = print (loop 0 100000)
