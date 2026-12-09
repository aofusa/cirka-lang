{-# LANGUAGE FlexibleContexts, UndecidableInstances #-}
module Main where

-- A superclass of an instance is taken from the instance context only
-- through a constraint smaller than the head (GHC's rule, FEAT-0157):
-- `Show (Box a)` is not taken from `Named (Box a)`.

class Show a => Named a where
  name :: a -> String

class Show a => Pretty a where
  pretty :: a -> String

data Box a = Box a

instance Named (Box a) => Pretty (Box a) where
  pretty = name

main :: IO ()
main = return ()
