{-# LANGUAGE GADTs, ExistentialQuantification #-}
module Main where

-- A newtype cannot have a GADT or existential constructor (E0624); a
-- vanilla one in GADT syntax is fine.
newtype N = forall a. MkN a

newtype G a where
  MkG :: Int -> G Int

newtype V a where
  MkV :: a -> V a

main = return ()
