{-# LANGUAGE PolyKinds #-}
-- | A value that carries only a type, of any kind (base's Data.Proxy).
module Data.Proxy (Proxy(..), asProxyTypeOf, KProxy(..)) where

import Cirka.Base

data Proxy t = Proxy
  deriving (Eq, Ord, Show, Bounded)

instance Enum (Proxy s) where
  succ _ = errorWithoutStackTrace "Proxy.succ"
  pred _ = errorWithoutStackTrace "Proxy.pred"
  fromEnum _ = 0
  toEnum 0 = Proxy
  toEnum _ = errorWithoutStackTrace "Proxy.toEnum: 0 expected"
  enumFrom _ = [Proxy]
  enumFromThen _ _ = repeat Proxy
  enumFromThenTo _ _ _ = repeat Proxy
  enumFromTo _ _ = [Proxy]

instance Semigroup (Proxy s) where
  _ <> _ = Proxy

instance Monoid (Proxy s) where
  mempty = Proxy

instance Functor Proxy where
  fmap _ _ = Proxy

instance Applicative Proxy where
  pure _ = Proxy
  _ <*> _ = Proxy

instance Monad Proxy where
  _ >>= _ = Proxy

instance Foldable Proxy where
  foldr _ z _ = z

instance Traversable Proxy where
  traverse _ _ = pure Proxy

-- | `asProxyTypeOf x p` is `x` at the type `p` carries.
asProxyTypeOf :: a -> proxy a -> a
asProxyTypeOf x _ = x

-- | A proxy for a kind (base's, for old code).
data KProxy t = KProxy
