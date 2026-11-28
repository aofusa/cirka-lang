{-# LANGUAGE GADTs, ExistentialQuantification #-}
module Main where

-- Until FEAT-0140 is complete, constructors with a `forall`, a context or
-- a GADT result type (even a vanilla one) are E0624; the others are fine.
class Pretty a where
  pretty :: a -> Int

data Expr a where
  IntE :: Int -> Expr Int
  Wrap :: a -> Expr a

data Showable = forall a. Pretty a => MkShowable a | Plain Int

data Ctx a = Pretty a => Ctx a

newtype N a where { MkN :: a -> N a }

use :: Expr Int -> Int
use (IntE n) = n
use (Wrap n) = n

pack :: Showable
pack = MkShowable (1 :: Int)

main = return ()
