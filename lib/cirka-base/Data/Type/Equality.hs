{-# LANGUAGE GADTs, PolyKinds, TypeOperators #-}
-- | Propositional equality of types (base's Data.Type.Equality, a subset).
module Data.Type.Equality ((:~:)(..), sym, trans, castWith) where

import Cirka.Base

infix 4 :~:

-- | `a :~: b` has a value only when `a` and `b` are the same type.
data a :~: b where
  Refl :: a :~: a

instance Eq (a :~: b) where
  _ == _ = True

instance Ord (a :~: b) where
  compare _ _ = EQ

instance Show (a :~: b) where
  showsPrec _ Refl = showString "Refl"

sym :: (a :~: b) -> (b :~: a)
sym Refl = Refl

trans :: (a :~: b) -> (b :~: c) -> (a :~: c)
trans Refl Refl = Refl

castWith :: (a :~: b) -> a -> b
castWith Refl x = x
