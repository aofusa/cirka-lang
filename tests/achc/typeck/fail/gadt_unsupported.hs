{-# LANGUAGE GADTs, ExistentialQuantification #-}
module Main where

-- GADT constructors with local type equalities, existential constructors
-- and vanilla constructors in GADT syntax work. Not yet supported in this
-- version: matching them in a pattern guard (E0622).
class Pretty a where
  pretty :: a -> Int

instance Pretty Int where
  pretty n = n

data Expr a where
  IntE :: Int -> Expr Int
  Wrap :: a -> Expr a

data Showable = forall a. Pretty a => MkShowable a | Plain Int

data Ctx a = Pretty a => Ctx a

newtype N a where { MkN :: a -> N a }

use :: Expr Int -> Int
use (IntE n) = n
use (Wrap n) = n

three = IntE 3

pack :: Showable
pack = MkShowable (1 :: Int)

plain :: Showable -> Int
plain s = case s of
  Plain n -> n
  MkShowable _ -> 0

mkCtx :: Pretty a => a -> Ctx a
mkCtx = Ctx

unCtx = \(Ctx x) -> x

unN :: N a -> a
unN (MkN x) = x

guarded :: Expr Int -> Int
guarded e | IntE n <- e = n
guarded _ = 0

main = return ()
