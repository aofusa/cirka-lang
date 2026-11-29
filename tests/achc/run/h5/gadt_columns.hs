{-# LANGUAGE GADTs #-}
module Main where

-- Which equalities hold for each column of a GADT clause (FEAT-0140):
-- a column cast by an earlier pattern (`Refl`, `W`) is cast only under
-- the equalities given before it, so the later clauses still match; a
-- literal to the left of a GADT pattern uses the signature's dictionary,
-- an operation to its right the refined one.
data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

data Eq2 a b where
  Refl :: Eq2 a a

data W a where
  W :: E b -> W (E b)

data J a where
  J :: J Integer
  K :: J Bool

coerced :: Eq2 a (E b) -> a -> Int
coerced Refl (I n) = n
coerced Refl _ = 0

wrapped :: W a -> a -> Int
wrapped (W _) (I n) = n
wrapped _ _ = 0

leftGiven :: (Eq a, Num a) => Integer -> J a -> Int
leftGiven 0 J = 1
leftGiven _ _ = 2

both :: (Eq a, Num a) => a -> E a -> Int
both 0 (I n) = if n == 0 then 10 else 11
both _ (I n) = n
both _ _ = 3

later :: Eq2 a (Maybe b) -> a -> E b -> Int
later Refl (Just x) (I _) = x
later _ _ _ = 2

add :: Num a => a -> E a -> a
add x (I n) = x + n
add x (B _) = x

main :: IO ()
main = do
  print (coerced Refl (I 5), coerced Refl (B True))
  print (wrapped (W (I 1)) (I 7), wrapped (W (B True)) (B False))
  print (leftGiven 0 J, leftGiven 1 J)
  print (both 0 (I 0), both 1 (I 4), both (0 :: Int) (I 2))
  print (later Refl (Just True) (B True), later Refl (Just 5) (I 0))
  print (add 3 (I 4), add (2 :: Int) (I 5))
