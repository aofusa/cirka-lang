{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- An existential constructor cannot be matched by a pattern binding
-- (E0622). A pattern guard can match it (FEAT-0146).
data T = forall a. MkT a Int

f :: T -> Int
f t = let MkT _ n = t in n

g :: T -> Int
g t = n
  where MkT _ n = t

h :: T -> Int
h t
  | MkT _ n <- t = n
  | otherwise = 0

MkT _ top = MkT 'c' 1

main = return ()
