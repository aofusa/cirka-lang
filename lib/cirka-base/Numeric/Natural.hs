-- | Natural numbers (base's Numeric.Natural): an `Integer` that is never
-- negative. An operation whose result would be negative raises the
-- `Underflow` arithmetic exception, as in base. It is also the kind of
-- type-level naturals (`GHC.TypeNats.Nat`, FEAT-0144).
module Numeric.Natural (Natural) where

import Cirka.Base

newtype Natural = MkNatural Integer
  deriving (Eq, Ord)

-- A natural from an integer: `Underflow` when it is negative.
natural :: Integer -> Natural
natural n = if n < 0 then throw Underflow else MkNatural n

instance Show Natural where
  showsPrec d (MkNatural n) = showsPrec d n

instance Read Natural where
  readsPrec d s = [(MkNatural n, r) | (n, r) <- readsPrec d s, n >= 0]

instance Num Natural where
  MkNatural a + MkNatural b = MkNatural (a + b)
  MkNatural a - MkNatural b = natural (a - b)
  MkNatural a * MkNatural b = MkNatural (a * b)
  negate (MkNatural n) = natural (negate n)
  abs n = n
  signum (MkNatural n) = MkNatural (signum n)
  fromInteger = natural

instance Real Natural where
  toRational (MkNatural n) = toRational n

instance Enum Natural where
  succ (MkNatural n) = MkNatural (n + 1)
  pred (MkNatural n) = natural (n - 1)
  toEnum i
    | i >= 0 = MkNatural (toInteger i)
    | otherwise = errorWithoutStackTrace "toEnum: unexpected negative Int"
  fromEnum (MkNatural n)
    | n > toInteger (maxBound :: Int) = errorWithoutStackTrace "fromEnum: out of Int range"
    | otherwise = fromInteger n
  enumFrom (MkNatural a) = map MkNatural (enumFrom a)
  enumFromThen (MkNatural a) (MkNatural b)
    | a <= b = map MkNatural (enumFromThen a b)
    | otherwise = map MkNatural (enumFromThenTo a b 0)
  enumFromTo (MkNatural a) (MkNatural b) = map MkNatural (enumFromTo a b)
  enumFromThenTo (MkNatural a) (MkNatural b) (MkNatural c) =
    map MkNatural (enumFromThenTo a b c)

instance Integral Natural where
  quot (MkNatural a) (MkNatural b) = MkNatural (quot a b)
  rem (MkNatural a) (MkNatural b) = MkNatural (rem a b)
  div (MkNatural a) (MkNatural b) = MkNatural (div a b)
  mod (MkNatural a) (MkNatural b) = MkNatural (mod a b)
  quotRem (MkNatural a) (MkNatural b) = case quotRem a b of (q, r) -> (MkNatural q, MkNatural r)
  divMod (MkNatural a) (MkNatural b) = case divMod a b of (q, r) -> (MkNatural q, MkNatural r)
  toInteger (MkNatural n) = n
