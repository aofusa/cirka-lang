{-# LANGUAGE TypeFamilies #-}
-- Type and data families (FEAT-0141): declarations, instances, closed
-- equations, associated families with defaults, and equality contexts.
module Main where

type family Elem c
type family Ret a :: Type
type instance Elem [e] = e

type family Add a b where
  Add Z b = b
  Add (S a) b = S (Add a b)

data family Vec a
data instance Vec Int = VInt [Int] deriving Show
newtype instance Vec Bool = VBool Integer

class Container f where
  type Item f
  type Item f = Int
  data Node f
  empty :: f

instance Container [a] where
  type Item [a] = a
  data Node [a] = Leaf a | Branch [Node [a]]
  empty = []

instance (a ~ Char) => Describe [a] where
  describe s = s

sumAll :: (Container f, Item f ~ e, Num e) => f -> e
sumAll = undefined
