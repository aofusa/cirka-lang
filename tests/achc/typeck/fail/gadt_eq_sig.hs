{-# LANGUAGE GADTs #-}
module Main where

-- A type equality `~` is supported only in the context of a GADT
-- constructor (E0624); the other errors of the module are still reported.
h :: (a ~ Int) => a -> a
h x = x

k :: Int
k = True

main = return ()
