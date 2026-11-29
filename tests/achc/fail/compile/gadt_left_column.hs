{-# LANGUAGE GADTs #-}
module Main where

-- The equalities of a GADT pattern do not hold for the constraints that
-- arose to its left (FEAT-0140): the literals before `I` need `Eq a` and
-- `Num a` (and `Eq b`, `Num b` in `k`, whose second column is cast by
-- `Refl` only to `Maybe b`), which no signature gives (E0608, as GHC).
data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

data Eq2 a b where
  Refl :: Eq2 a a

f :: Maybe a -> E a -> Int
f (Just 0) (I _) = 1
f _ _ = 2

g :: (a, E a) -> Int
g (0, I _) = 1
g _ = 2

h :: a -> E a -> Int
h x e = case (x, e) of
  (7, I _) -> 1
  _ -> 2

k :: Eq2 a (Maybe b) -> a -> E b -> Int
k Refl (Just 0) (I _) = 1
k _ _ _ = 2

main :: IO ()
main = print (f (Just 0) (I 0))
