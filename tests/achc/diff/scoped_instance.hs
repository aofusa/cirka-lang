-- ScopedTypeVariables over class and instance declarations (BUG-0052):
-- the variables of an instance head (and of its context) are in scope in
-- the method bodies, in expression and pattern signatures and in local
-- signatures (which do not generalize them); the class variables are in
-- scope in the default methods.
{-# LANGUAGE ScopedTypeVariables, MultiParamTypeClasses, FunctionalDependencies,
             UndecidableInstances #-}
module Main where

class Sized a where
  size :: a -> Int
  -- A default method: the class variable is in scope.
  sizeList :: [a] -> Int
  sizeList xs = sum (map (size :: a -> Int) xs)

instance Sized Bool where
  size _ = 1

instance Sized a => Sized [a] where
  size xs = 1 + sizeList xs
  -- A local signature names the instance's `a`: not generalized.
  sizeList xss = go xss
    where
      go :: [[a]] -> Int
      go [] = 0
      go (ys : yss) = size ys + go yss

class Elem c e | c -> e where
  first :: c -> e

instance Elem [x] x where
  first = head

class Describe a where
  describe :: a -> String

instance Describe Int where
  describe _ = "Int"

instance Describe Bool where
  describe _ = "Bool"

-- A pattern signature and the head variable together.
instance Describe a => Describe (Maybe a) where
  describe (_ :: Maybe a) = "Maybe " ++ describe (undefined :: a)

class Convert a b | a -> b where
  convert :: a -> b

instance Convert Bool Int where
  convert b = if b then 1 else 0

class Twice a where
  twice :: a -> String

-- `r` is only in the context (the functional dependency determines it).
instance (Convert a r, Show r) => Twice [a] where
  twice xs = show (map convert xs :: [r])

main :: IO ()
main = do
  print (sizeList [True, False])
  print (size [[True], [False, True]])
  print (first "abc")
  putStrLn (describe (Just (1 :: Int)))
  putStrLn (describe (Nothing :: Maybe Bool))
  putStrLn (twice [True, False])
