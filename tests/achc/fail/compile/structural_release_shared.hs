{-# LANGUAGE LinearTypes #-}
-- A container of shared values only has no `Release` (FEAT-0129,
-- 03-type-system.md §3.1): the trivial `Drop` of a shared component is
-- for the components of linear-only containers.
module Main where

import Cirka.Ownership

main :: IO ()
main = release (Just (3 :: Int))
