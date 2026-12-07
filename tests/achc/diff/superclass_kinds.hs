-- The kind of a class variable that only superclasses constrain (FEAT-0143,
-- the shape of GHC's tcrun018): `m` of `C1` is `* -> *` from `Monad m`,
-- and `m` of `C0`, declared before `C1`, from `C1 m x`.
{-# LANGUAGE MultiParamTypeClasses, FlexibleInstances #-}
module Main where

class C1 m x => C0 m x

class Monad m => C1 m x

class C0 m x => C2 m x where
  c2 :: x -> m x

instance Monad m => C1 m Bool

instance Monad m => C0 m Bool

instance C2 Maybe Bool where
  c2 = return

instance C2 [] Bool where
  c2 x = [x, not x]

main :: IO ()
main = do
  print (c2 True :: Maybe Bool)
  print (c2 False :: [Bool])
