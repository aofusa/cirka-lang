{-# LANGUAGE DataKinds, KindSignatures, ScopedTypeVariables, TypeOperators #-}
-- Equalities of type-level naturals that cannot hold, and `KnownNat` of a
-- type that is not a polynomial of known naturals (FEAT-0144).
module Main where

import Data.Proxy
import GHC.TypeLits

three :: Proxy 3
three = Proxy

wrong :: Proxy 4
wrong = three

-- `n + 5 ~ 3` has no solution in the naturals.
plusFive :: Proxy (n + 5) -> Proxy 3
plusFive p = p

-- `(n + 1) + m` is `(m + n) + 1`, but not `m + n`.
swap :: Proxy ((n + 1) + m) -> Proxy (m + n)
swap p = p

-- `KnownNat (n - 1)` is not solved: `n - 1` is not a polynomial.
predVal :: forall n. KnownNat n => Proxy n -> Integer
predVal _ = natVal (Proxy :: Proxy (n - 1))

-- `AppendSymbol "ab" s ~ "xyz"` has no solution.
suffix :: Proxy (AppendSymbol "ab" s) -> Proxy "xyz"
suffix p = p

main :: IO ()
main = return ()
