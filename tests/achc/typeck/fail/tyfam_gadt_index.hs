{-# LANGUAGE GADTs, TypeFamilies #-}
module Main where

-- Matching a GADT constructor whose index is a type family application
-- does not decompose the application (FEAT-0141): `F c ~ F Int` gives no
-- `c ~ Int`, since `F Char` is `F Int` too. It used to, and `bad (MkG 'x'
-- fromEnum)` added 1 to a `Char`.
type family F a
type instance F Int = Bool
type instance F Char = Bool

data G x where
  MkG :: c -> (c -> Int) -> G (F c)

bad :: G (F Int) -> Int
bad (MkG v _) = v + 1

main = return ()
