{-# LANGUAGE GADTs #-}
module Main where

-- The result of a GADT constructor must be the declared type with the
-- declared arity, after synonym expansion (E0624).
type M = Maybe Int
type Self = T

data T where
  C :: Int -> Maybe Int
  D :: M
  E :: Int -> Self

data U a where
  F :: Bool -> U

main = return ()
