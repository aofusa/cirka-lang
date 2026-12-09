{-# LANGUAGE TypeFamilies, GeneralizedNewtypeDeriving #-}
module Main where

-- Associated families: an instance's arguments at the class's parameters
-- are the instance head's types, and the instances are written in the
-- class's instances; a class with one cannot be derived for a newtype
-- (E0628).
class Container f where
  type Item f
  toL :: f -> [Item f]

newtype Bag = Bag [Int]

instance Container Bag where
  type Item Int = Int
  toL (Bag xs) = xs

type instance Item [a] = a

class Sized a where
  size :: a -> Size a

type family Size a
type instance Size Int = Int

instance Sized Int where
  size n = n

newtype Age = Age Int deriving (Sized)

data family V a
data instance V Int where
  VI :: Int -> V Int

main = return ()
