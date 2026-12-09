{-# LANGUAGE ConstraintKinds #-}
module Main where

-- Kind errors are reported at the type (E0630, as GHC); they were internal
-- errors of Core Lint (BUG-0057).
f :: Maybe Maybe -> Int
f _ = 1

g :: Int Bool -> Int
g _ = 2

data P f = P (f Int)

h :: P Int -> Int
h _ = 3

k :: Maybe -> Int
k _ = 4

-- An instance head and a constraint.
class C f where
  cm :: f a -> Int

instance C Int where
  cm _ = 5

l :: C Bool => Int
l = 6

-- Without PolyKinds the parameter of `Proxy` is `Type` (Haskell 2010).
data Proxy a = Proxy

p :: Proxy Maybe
p = Proxy

-- A class where a type is expected, a type where a constraint is.
class Sh a where
  sh :: a -> Int

m :: Sh -> Int
m _ = 7

type Two a = (Sh a, Int)

n :: Two a => a -> Int
n _ = 8

-- In an expression annotation.
q :: Int
q = case (Nothing :: Maybe Maybe) of
  _ -> 9

main = return ()
