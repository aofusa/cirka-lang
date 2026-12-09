{-# LANGUAGE DataKinds, PolyKinds, KindSignatures, TypeFamilies, TypeOperators, NoStarIsType #-}
{-# LANGUAGE ScopedTypeVariables, RankNTypes, ExistentialQuantification, ConstraintKinds #-}
-- | Type-level naturals (base's GHC.TypeNats, FEAT-0144). The families are
-- reduced and `KnownNat` is solved by the type checker; the families have
-- no equations here (14-achc-advanced.md §2.9).
module GHC.TypeNats
  ( Nat, Natural, KnownNat, natVal, SNat, natSing, fromSNat, withKnownNat
  , SomeNat(..), someNatVal, sameNat
  , type (+), type (*), type (^), type (-), Div, Mod, Log2, CmpNat, type (<=?), type (<=)
  ) where

import Cirka.Base
import Data.Proxy
import Data.Type.Equality
import Numeric.Natural

infixl 6 +, -
infixl 7 *, `Div`, `Mod`
infixr 8 ^
infix 4 <=?, <=

-- | The kind of type-level naturals.
type Nat = Natural

-- | The value of a type-level natural (its constructor is not exported:
-- only the type checker and this module make them).
newtype SNat (n :: Nat) = UnsafeSNat Natural

-- | The naturals whose value is known: every literal (solved by the type
-- checker); a value of a type variable is given by its context.
class KnownNat (n :: Nat) where
  natSing :: SNat n

fromSNat :: SNat n -> Natural
fromSNat (UnsafeSNat n) = n

natVal :: forall n proxy. KnownNat n => proxy n -> Natural
natVal _ = fromSNat (natSing :: SNat n)

-- | `KnownNat n` from the value of `n` (built in: the type checker makes
-- the body, which passes the dictionary holding the value).
withKnownNat :: forall n r. SNat n -> (KnownNat n => r) -> r
withKnownNat = withKnownNat

-- | A natural whose type-level value is known only at run time.
data SomeNat = forall n. KnownNat n => SomeNat (Proxy n)

instance Eq SomeNat where
  SomeNat x == SomeNat y = natVal x == natVal y

instance Ord SomeNat where
  compare (SomeNat x) (SomeNat y) = compare (natVal x) (natVal y)

instance Show SomeNat where
  showsPrec d (SomeNat x) = showsPrec d (natVal x)

snatProxy :: SNat n -> Proxy n
snatProxy _ = Proxy

someNatOf :: SNat n -> SomeNat
someNatOf s = withKnownNat s (SomeNat (snatProxy s))

someNatVal :: Natural -> SomeNat
someNatVal n = someNatOf (UnsafeSNat n)

-- | Built in, like `withKnownNat`: an equality the values have shown.
unsafeNatEq :: forall (a :: Nat) (b :: Nat). a :~: b
unsafeNatEq = unsafeNatEq

sameNat :: forall a b proxy1 proxy2. (KnownNat a, KnownNat b)
        => proxy1 a -> proxy2 b -> Maybe (a :~: b)
sameNat x y
  | natVal x == natVal y = Just unsafeNatEq
  | otherwise = Nothing

-- The type checker's dictionaries of literals.
natFromInt :: Int -> Natural
natFromInt i = fromInteger (toInteger i)

natFromDigits :: [Char] -> Natural
natFromDigits s = fromInteger (read s)

type family (a :: Nat) + (b :: Nat) :: Nat where
type family (a :: Nat) * (b :: Nat) :: Nat where
type family (a :: Nat) ^ (b :: Nat) :: Nat where
type family (a :: Nat) - (b :: Nat) :: Nat where
type family Div (a :: Nat) (b :: Nat) :: Nat where
type family Mod (a :: Nat) (b :: Nat) :: Nat where
type family Log2 (a :: Nat) :: Nat where
type family CmpNat (a :: Nat) (b :: Nat) :: Ordering where
type family (a :: Nat) <=? (b :: Nat) :: Bool where

type x <= y = (x <=? y) ~ 'True

-- The type checker's dictionaries of sums and products of known naturals
-- (`KnownNat (n + 1)` from `KnownNat n`).
natPlus :: Natural -> Natural -> Natural
natPlus a b = a + b

natTimes :: Natural -> Natural -> Natural
natTimes a b = a * b

natPower :: Natural -> Int -> Natural
natPower a e = a ^ e
