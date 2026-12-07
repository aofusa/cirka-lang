{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances #-}
module Main where

-- Functional dependencies (FEAT-0143): the checks of the instances, of the
-- declarations and of the types they determine.

class Convert a b | a -> b where
  convert :: a -> b

instance Convert Int Bool where
  convert _ = True

instance Convert Int Char where
  convert _ = 'c'

instance Convert [a] (Maybe b) where
  convert _ = Nothing

class Size a where
  size :: a -> Int

instance Size b => Convert (Maybe a) [a] where
  convert _ = []

class Pair a b where
  pairUp :: a -> b

class Pair [a] b => Shown a b where
  shown :: a -> b

wrong :: Char
wrong = convert (1 :: Int)

main = return ()
