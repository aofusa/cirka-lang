module Main where

-- A class cannot be its own superclass (UndecidableSuperClasses is not
-- supported): the closure of the superclasses would not end.

class B a => A a where
  fa :: a -> Int

class C a => B a where
  fb :: a -> Int

class A a => C a where
  fc :: a -> Int

-- After the error, only the superclass closing the cycle (`A` of `C`) is
-- dropped: `C a` still follows from `A a`, and this use reports nothing.
f :: A a => a -> Int
f x = fc x

main = return ()
