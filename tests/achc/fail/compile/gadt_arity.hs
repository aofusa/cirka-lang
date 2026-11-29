{-# LANGUAGE GADTs #-}
module Main where

-- A GADT pattern with the wrong number of arguments is reported once: its
-- equalities are unknown, so the right-hand side is not checked (no
-- follow-up `no instance for Num a`).
data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

f :: E a -> a
f I = 0
f (B x y) = x
f _ = undefined

main :: IO ()
main = return ()
