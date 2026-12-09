{-# LANGUAGE GADTs #-}
module Main where

-- A type equality `~` in a signature is solved for the signature's
-- variables (FEAT-0141); in a class context it is not supported yet
-- (E0624). The other errors of the module are still reported.
h :: (a ~ Int) => a -> a
h x = x

useH :: Bool
useH = h True

class (a ~ Int) => C a where
  c :: a -> a

k :: Int
k = True

main = return ()
