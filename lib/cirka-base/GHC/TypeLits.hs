{-# LANGUAGE DataKinds, PolyKinds, KindSignatures, TypeFamilies, TypeOperators, NoStarIsType #-}
{-# LANGUAGE ScopedTypeVariables, RankNTypes, ExistentialQuantification, ConstraintKinds #-}
-- | Type-level naturals and strings (base's GHC.TypeLits, FEAT-0144):
-- `GHC.TypeNats` with `natVal` and `someNatVal` at `Integer`, and
-- `Symbol`. The families are reduced and `KnownSymbol` is solved by the
-- type checker (14-achc-advanced.md §2.9).
module GHC.TypeLits
  ( Nat, Natural, KnownNat, natVal, SomeNat(..), someNatVal, sameNat
  , Symbol, KnownSymbol, symbolVal, SSymbol, symbolSing, fromSSymbol, withKnownSymbol
  , SomeSymbol(..), someSymbolVal, sameSymbol
  , type (+), type (*), type (^), type (-), Div, Mod, Log2, CmpNat, type (<=?), type (<=)
  , AppendSymbol, CmpSymbol
  ) where

import Cirka.Base
import Data.Proxy
import Data.Type.Equality
import GHC.TypeNats hiding (natVal, someNatVal)
import qualified GHC.TypeNats as N

natVal :: forall n proxy. KnownNat n => proxy n -> Integer
natVal p = toInteger (N.natVal p)

someNatVal :: Integer -> Maybe SomeNat
someNatVal n
  | n >= 0 = Just (N.someNatVal (fromInteger n))
  | otherwise = Nothing

-- | The kind of type-level strings.
data Symbol

-- | The value of a type-level string (its constructor is not exported).
newtype SSymbol (s :: Symbol) = UnsafeSSymbol [Char]

-- | The strings whose value is known: every literal (solved by the type
-- checker).
class KnownSymbol (n :: Symbol) where
  symbolSing :: SSymbol n

fromSSymbol :: SSymbol s -> [Char]
fromSSymbol (UnsafeSSymbol s) = s

symbolVal :: forall n proxy. KnownSymbol n => proxy n -> [Char]
symbolVal _ = fromSSymbol (symbolSing :: SSymbol n)

-- | `KnownSymbol s` from the value of `s` (built in, like `withKnownNat`).
withKnownSymbol :: forall s r. SSymbol s -> (KnownSymbol s => r) -> r
withKnownSymbol = withKnownSymbol

-- | A string whose type-level value is known only at run time.
data SomeSymbol = forall n. KnownSymbol n => SomeSymbol (Proxy n)

instance Eq SomeSymbol where
  SomeSymbol x == SomeSymbol y = symbolVal x == symbolVal y

instance Ord SomeSymbol where
  compare (SomeSymbol x) (SomeSymbol y) = compare (symbolVal x) (symbolVal y)

instance Show SomeSymbol where
  showsPrec d (SomeSymbol x) = showsPrec d (symbolVal x)

ssymbolProxy :: SSymbol s -> Proxy s
ssymbolProxy _ = Proxy

someSymbolOf :: SSymbol s -> SomeSymbol
someSymbolOf s = withKnownSymbol s (SomeSymbol (ssymbolProxy s))

someSymbolVal :: [Char] -> SomeSymbol
someSymbolVal s = someSymbolOf (UnsafeSSymbol s)

-- | Built in, like `withKnownSymbol`: an equality the values have shown.
unsafeSymbolEq :: forall (a :: Symbol) (b :: Symbol). a :~: b
unsafeSymbolEq = unsafeSymbolEq

sameSymbol :: forall a b proxy1 proxy2. (KnownSymbol a, KnownSymbol b)
           => proxy1 a -> proxy2 b -> Maybe (a :~: b)
sameSymbol x y
  | symbolVal x == symbolVal y = Just unsafeSymbolEq
  | otherwise = Nothing

type family AppendSymbol (a :: Symbol) (b :: Symbol) :: Symbol where
type family CmpSymbol (a :: Symbol) (b :: Symbol) :: Ordering where
