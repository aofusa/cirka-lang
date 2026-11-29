{-# LANGUAGE GADTs #-}
module Main where

-- The right-hand side of an inaccessible alternative (W0623) is still
-- type-checked, as GHC does: under the clause's other equalities, without
-- the contradictory one.
data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

data Eq2 a b where
  Refl :: Eq2 a a

h :: E Int -> Int
h (I n) = n
h (B b) = b

w :: E Int -> Int
w (B b) = y
  where y = b
w _ = 0

r :: Eq2 Int Bool -> Int -> Bool
r Refl x = x

-- `Maybe x ~ [y]` gives no `x ~ y`.
m :: Eq2 (Maybe x) [y] -> x -> y
m Refl v = v

main = return ()
