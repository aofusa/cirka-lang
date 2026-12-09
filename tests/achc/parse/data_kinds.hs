{-# LANGUAGE DataKinds, PolyKinds, TypeOperators, ConstraintKinds, ExplicitNamespaces #-}
-- DataKinds, PolyKinds, type operators and constraint kinds (FEAT-0142):
-- promoted constructors, lists and tuples, kinds with data types and
-- variables, operator heads, infix types and namespace-qualified items.
module Main (type (++), HList(..), type (:+:)(..)) where

import Data.Kind (type Type, Constraint)

data Nat = Z | S Nat

data HList (ts :: [Type]) where
  HNil :: HList '[]
  (:&) :: t -> HList ts -> HList (t ': ts)

infixr 5 :&

data Proxy (a :: k) = Proxy

type family (xs :: [k]) ++ (ys :: [k]) :: [k] where
  '[] ++ ys = ys
  (x ': xs) ++ ys = x ': (xs ++ ys)

type Pairs = '[ '( 'Z, Int), '( 'S 'Z, Bool)]
type Two = [Int, Bool]
type Units = '[ '(), '()]

data a :+: b = L a | R b
type a ~> b = a -> b
infixr 6 :+:

class a <: b where
  up :: a -> b

type Stringy a = (Show a, Read a)
type Showish = Show

type T :: (k -> Type) -> k -> Type
data T f a = T (f a)

f :: Proxy ('S 'Z) -> a `Either` b -> Int :+: Bool :+: Char -> (a ~> b)
f = undefined

g :: forall k (a :: k). Proxy a -> Proxy (Maybe :: Type -> Type)
g = undefined
