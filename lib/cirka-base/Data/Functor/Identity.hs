-- | The identity functor and monad (base's Data.Functor.Identity).
module Data.Functor.Identity (Identity(..)) where

import Cirka.Base

newtype Identity a = Identity { runIdentity :: a }
  deriving (Eq, Ord)

-- Shown as if the field were not a record field, as in base.
instance Show a => Show (Identity a) where
  showsPrec d (Identity x) = showParen (d >= 11) (showString "Identity " . showsPrec 11 x)

instance Functor Identity where
  fmap f (Identity a) = Identity (f a)

instance Applicative Identity where
  pure = Identity
  Identity f <*> Identity a = Identity (f a)

instance Monad Identity where
  Identity a >>= k = k a

instance Foldable Identity where
  foldr f z (Identity x) = f x z

instance Traversable Identity where
  traverse f (Identity x) = fmap Identity (f x)
