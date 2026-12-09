{-# LANGUAGE ExistentialQuantification, KindSignatures #-}
module Main where

-- Existential type variables of kind LType are not supported yet (E0624).
-- Those of a higher kind are (FEAT-0146), with the usual errors.
data L = forall (a :: LType). MkL a

data F = forall f. MkF (f Int)

-- The existential is used at two kinds.
data K = forall f. MkK (f Int) f

class Functor f where
  fmap :: (a -> b) -> f a -> f b

-- No `Functor f` comes with the constructor.
bump :: F -> F
bump (MkF x) = MkF (fmap (+ 1) x)

-- The type constructor does not leave its alternative.
open :: F -> Maybe Int
open (MkF x) = x

main = return ()
