{-# LANGUAGE DataKinds, TypeOperators, TypeFamilies, NoStarIsType #-}
-- Type-level literals (FEAT-0144): naturals and strings in types and
-- kinds, `*` as an operator with NoStarIsType, and `~` as an infix
-- operator among others.
module Main where

type Five = 2 + 3
type Big = 2 ^ 70 * 12345678901234567890
type Greeting = AppendSymbol "hello, " "world\n"

data Vec (n :: Nat) a = Vec [a]

f :: Vec (n + 1) a -> Proxy (n * 2) -> Proxy "x"
f = undefined

g :: (n + 1 ~ m, KnownNat m) => Proxy n -> Integer
g = undefined
