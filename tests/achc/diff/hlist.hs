{-# LANGUAGE DataKinds, GADTs, KindSignatures, TypeOperators, FlexibleInstances, FlexibleContexts, TypeFamilies #-}
module Main where

import Data.Kind (Type)

-- Heterogeneous lists indexed by a type-level list (FEAT-0142): a GADT
-- constructor named by an operator, `'[]`, `':` and `'[a, b]`.
data HList (ts :: [Type]) where
  HNil :: HList '[]
  (:&) :: t -> HList ts -> HList (t ': ts)

infixr 5 :&

instance Show (HList '[]) where
  show HNil = "HNil"

instance (Show t, Show (HList ts)) => Show (HList (t ': ts)) where
  showsPrec d (x :& xs) = showParen (d > 5) $ showsPrec 6 x . showString " :& " . showsPrec 5 xs

hhead :: HList (t ': ts) -> t
hhead (x :& _) = x

htail :: HList (t ': ts) -> HList ts
htail (_ :& xs) = xs

-- A family over a type-level list.
type family Length (xs :: [Type]) :: Type where
  Length '[] = ()
  Length (x ': xs) = Maybe (Length xs)

depth :: Length '[Int, Bool] -> Int
depth (Just (Just ())) = 2
depth _ = 0

hlen :: HList ts -> Int
hlen HNil = 0
hlen (_ :& xs) = 1 + hlen xs

pairUp :: HList '[a, b] -> (a, b)
pairUp (x :& y :& HNil) = (x, y)

main :: IO ()
main = do
  let h = (1 :: Int) :& "two" :& True :& HNil
  print h
  print (hhead h, hhead (htail h))
  print (hlen h)
  print (pairUp ('c' :& [1 :: Int, 2] :& HNil))
  print (htail (htail (htail h)))
  print (depth (Just (Just ())))
