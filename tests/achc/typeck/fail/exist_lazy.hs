{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- An existential constructor cannot be matched lazily (E0622).
data T = forall a. MkT a

f :: T -> Int
f ~(MkT _) = 0

g :: Maybe T -> Int
g (Just ~(MkT _)) = 1
g Nothing = 2

main = return ()
