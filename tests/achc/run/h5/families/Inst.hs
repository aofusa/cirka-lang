{-# LANGUAGE TypeFamilies #-}
module Inst (IntSet (..), Store (..), Circle, Dim (..)) where

import Fam

newtype IntSet = IntSet [Int]

type instance Elem IntSet = Int

instance Coll IntSet where
  cinsert x (IntSet xs) = IntSet (if x `elem` xs then xs else x : xs)
  cempty = IntSet []
  clist (IntSet xs) = xs

data instance Store Bool = SBool { flags :: [Bool] } deriving (Show, Eq)

data Circle

instance Shape Circle where
  data Dim Circle = Radius Int
  area (Radius r) = 3 * r * r
