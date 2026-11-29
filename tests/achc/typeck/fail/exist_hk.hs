{-# LANGUAGE ExistentialQuantification, KindSignatures #-}
module Main where

-- Existential type variables of a higher kind or of kind LType, and
-- records on existential constructors, are not supported yet (E0624).
data F = forall f. MkF (f Int)

data G = forall (g :: Type -> Type). MkG Int

data L = forall (a :: LType). MkL a

data R = forall a. R { val :: a, next :: a -> a }

main = return ()
