{-# LANGUAGE TypeOperators, TypeFamilies, DataKinds, ExplicitNamespaces, PolyKinds #-}
-- A type family and a value named by the same operator, exported apart.
module Ops (type (++), type (:+:)(..), (++), Lst(..)) where

import Prelude hiding ((++))
import qualified Prelude as P

data a :+: b = L a | R b deriving Show
infixr 5 :+:

data Lst = Lst [Int] deriving Show

-- A value and a type family of the same name.
(++) :: Lst -> Lst -> Lst
Lst a ++ Lst b = Lst (a P.++ b)

type family (xs :: [k]) ++ (ys :: [k]) :: [k] where
  '[] ++ ys = ys
  (x ': xs) ++ ys = x ': (xs ++ ys)
