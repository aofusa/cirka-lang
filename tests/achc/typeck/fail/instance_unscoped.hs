module Main where

-- Without ScopedTypeVariables the variables of an instance head are not in
-- scope in the methods (as GHC, BUG-0052): `a` of the annotation is a new
-- variable, and the constraint on it is ambiguous.

class Named a where
  name :: a -> Int

instance Named Int where
  name _ = 1

undef :: b
undef = undef

instance Named a => Named [a] where
  name _ = name (undef :: a)

main = return ()
