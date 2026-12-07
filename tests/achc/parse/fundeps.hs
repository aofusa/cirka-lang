{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies #-}
module Main where

-- Functional dependencies (FEAT-0143): one or several, several variables
-- on a side, an empty left side, and a class context.

class Collection c e | c -> e where
  insert :: e -> c -> c

class Convert a b c | a b -> c, c -> a where
  convert :: a -> b -> c

class Const a | -> a where
  constant :: a

class Monad m => MonadState s m | m -> s where
  get :: m s

main = return ()
