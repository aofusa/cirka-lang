{-# LANGUAGE TypeFamilies #-}
module Main where

-- Errors in the declarations of families and their instances (E0628).
type family F a
type instance F Int = Bool
type instance F Int = Char

type family G a where
  G Int = Bool
type instance G Char = Int

type family H a b
type instance H Int = Bool

type family K a
type instance K (F a) = Int

data family D a
type instance D Int = Bool

class C a where
  m :: a -> Int

instance C (F Int) where
  m _ = 0

x :: F -> Int
x _ = 0

main = return ()
