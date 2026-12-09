{-# LANGUAGE TypeFamilies, UndecidableInstances #-}
module Main where

-- The reductions of an application that does not end stop after 200
-- steps (E0629).
type family Loop a where
  Loop a = Loop [a]

f :: Loop Int -> Int
f x = x

main = return ()
