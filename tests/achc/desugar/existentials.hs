{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- Existential constructors in Core (FEAT-0140): the existential type is
-- `Any` in the fields, a packed dictionary of `Pretty a` is a field of
-- type `Pretty Any`, and construction casts what it packs.
class Pretty a where
  pretty :: a -> String

instance Pretty Int where
  pretty _ = "int"

data Showable = forall a. Pretty a => MkShowable a

data Box = forall a. MkBox !a (a -> Int)

pack :: Int -> Showable
pack n = MkShowable n

packAny x = MkShowable x

-- A partial application is eta-expanded at the source type.
mk :: Int -> Showable
mk = MkShowable

unpack :: Showable -> String
unpack (MkShowable x) = pretty x

repack :: Showable -> Showable
repack (MkShowable x) = MkShowable x

useBox :: Box -> Int
useBox (MkBox x f) = f x

box :: Box
box = MkBox 1 (\n -> n + 1)

main = return ()
