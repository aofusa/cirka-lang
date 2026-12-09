{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- An existential type variable with the name of another type variable is
-- renamed apart in messages, as GHC does (BUG-0059): `a1`, `a2`, skipping
-- names that are taken.
data T = forall a. MkT a

escape :: T -> Maybe a
escape (MkT y) = Just y

both :: T -> T -> a -> (a, a)
both (MkT x) (MkT y) z = (x, y)

taken :: T -> a -> a1 -> (a, a1)
taken (MkT x) y z = (x, z)

main = return ()
