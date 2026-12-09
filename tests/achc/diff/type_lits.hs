{-# LANGUAGE DataKinds, KindSignatures, ScopedTypeVariables, TypeOperators, NoStarIsType #-}
-- Type-level naturals and strings (FEAT-0144): literals, the built-in
-- families, KnownNat / KnownSymbol and their run-time forms.
module Main where

import Data.Proxy
import Data.Type.Equality
import GHC.TypeLits

-- Arithmetic modulo a type-level natural.
newtype Zn (n :: Nat) = Zn Integer deriving (Eq, Show)

zn :: forall n. KnownNat n => Integer -> Zn n
zn x = Zn (x `mod` natVal (Proxy :: Proxy n))

instance KnownNat n => Num (Zn n) where
  Zn a + Zn b = zn (a + b)
  Zn a * Zn b = zn (a * b)
  Zn a - Zn b = zn (a - b)
  abs x = x
  signum _ = zn 1
  fromInteger = zn

-- A value tagged with a type-level string.
newtype Tagged (s :: Symbol) = Tagged Int

describe :: forall s. KnownSymbol s => Tagged s -> String
describe (Tagged v) = symbolVal (Proxy :: Proxy s) ++ "=" ++ show v

-- Type-level comparisons choose instances.
class Pick (o :: Ordering) where
  pick :: Proxy o -> String

instance Pick 'LT where
  pick _ = "less"

instance Pick 'EQ where
  pick _ = "equal"

instance Pick 'GT where
  pick _ = "greater"

class Truth (b :: Bool) where
  truth :: Proxy b -> Bool

instance Truth 'True where
  truth _ = True

instance Truth 'False where
  truth _ = False

-- The length of a list as a natural known only at run time.
lengthNat :: [a] -> SomeNat
lengthNat xs = case someNatVal (toInteger (length xs)) of
  Just n -> n
  Nothing -> error "negative length"

main :: IO ()
main = do
  print (natVal (Proxy :: Proxy 0), natVal (Proxy :: Proxy 12345678901234567890123))
  print (natVal (Proxy :: Proxy (3 + 4 * 5)), natVal (Proxy :: Proxy (2 ^ 100)))
  print
    ( natVal (Proxy :: Proxy (10 - 3))
    , natVal (Proxy :: Proxy (Div 17 5))
    , natVal (Proxy :: Proxy (Mod 17 5))
    , natVal (Proxy :: Proxy (Log2 1025))
    )
  putStrLn (unwords [pick (Proxy :: Proxy (CmpNat 3 5)), pick (Proxy :: Proxy (CmpNat 5 5)), pick (Proxy :: Proxy (CmpSymbol "b" "a"))])
  print (truth (Proxy :: Proxy (3 <=? 5)), truth (Proxy :: Proxy (6 <=? 5)))
  putStrLn (symbolVal (Proxy :: Proxy "hello") ++ ", " ++ symbolVal (Proxy :: Proxy (AppendSymbol "type " "level")))
  print (symbolVal (Proxy :: Proxy "quote \" and \\ and \1234 and \n"))
  let x = 5 :: Zn 7
  print (x + 4, x * 3, x - 6)
  putStrLn (describe (Tagged 3 :: Tagged "width"))
  case someNatVal 42 of
    Just (SomeNat p) -> print (natVal p)
    Nothing -> putStrLn "negative"
  print (fmap (\(SomeNat p) -> natVal p) (someNatVal (-1)))
  case someSymbolVal "runtime" of
    SomeSymbol p -> putStrLn (symbolVal p)
  print (sameNat (Proxy :: Proxy 4) (Proxy :: Proxy (2 * 2)), sameNat (Proxy :: Proxy 4) (Proxy :: Proxy 5))
  print (sameSymbol (Proxy :: Proxy "ab") (Proxy :: Proxy (AppendSymbol "a" "b")))
  print (someNatVal 7 == someNatVal 7, compare (someNatVal 3) (someNatVal 4))
  print (someSymbolVal "x", someNatVal 10, lengthNat "abc")
