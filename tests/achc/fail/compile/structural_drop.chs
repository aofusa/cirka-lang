-- The structural Drop / Release of Maybe, Either and tuples (FEAT-0129,
-- 03-type-system.md §3.1) leave shared values alone: a linear argument
-- of a shared type, alone or in a container of shared types only, must
-- still be consumed (E0302, as in Linear Haskell). A `Maybe` of a value
-- with `Release` only cannot be discarded in pure code (E0304).
module Main where

import Cirka.Ownership

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

sharedInt :: Int %1 -> Int
sharedInt n = 0

sharedMaybe :: Maybe Int %1 -> Int
sharedMaybe m = 1

sharedPair :: (Int, Bool) %1 -> Int
sharedPair p = 2

pureDiscard :: Maybe Res %1 -> Int
pureDiscard m = 3

main :: IO ()
main = return ()
