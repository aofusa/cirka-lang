{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- An existential type has only the instances its constructor packs
-- (E0608, with a help naming the constructor).
class Pretty a where
  pretty :: a -> String

data T = forall a. MkT a

data U = forall b. Pretty b => MkU b [b]

s (MkT x) = pretty x

u :: U -> String
u (MkU _ ys) = pretty ys

main = return ()
