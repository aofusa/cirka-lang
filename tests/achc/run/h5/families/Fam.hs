{-# LANGUAGE TypeFamilies, FlexibleContexts #-}
-- Families declared in one module and instantiated in another (FEAT-0141).
module Fam (Elem, Coll (..), Store, Shape (..), label) where

type family Elem c

class Coll c where
  cinsert :: Elem c -> c -> c
  cempty :: c
  clist :: c -> [Elem c]

data family Store a

class Shape s where
  data Dim s
  area :: Dim s -> Int

label :: (Coll c, Show (Elem c)) => c -> String
label c = unwords (map show (clist c))
