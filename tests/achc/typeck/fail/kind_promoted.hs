{-# LANGUAGE DataKinds, KindSignatures, GADTs, ExistentialQuantification #-}
module Main where

-- Kind errors with promoted constructors (E0630, FEAT-0142).
data Nat = Z | S Nat

data Vec (n :: Nat) a where
  VNil :: Vec 'Z a
  VCons :: a -> Vec n a -> Vec ('S n) a

-- A type where a `Nat` is expected, a `Nat` where a type is expected.
bad1 :: Vec Int Bool -> Int
bad1 _ = 1

bad2 :: Vec 'Z 'Z -> Int
bad2 _ = 2

bad3 :: Vec ('S Int) Bool -> Int
bad3 _ = 3

-- A promoted list of types where one of `Nat`s is expected.
data Lens (ns :: [Nat]) = Lens

bad4 :: Lens '[Int, Bool] -> Int
bad4 _ = 4

-- A constructor with an existential variable is not promoted.
data Box = forall a. Box a

data Q (b :: Box) = Q

bad5 :: Q 'Box -> Int
bad5 _ = 5

-- Nor is one of a type with a parameter that is not a type.
data Wrap f = Wrap (f Int)

data K (w :: Wrap Maybe) = K

bad6 :: K ('Wrap Maybe) -> Int
bad6 _ = 6

-- A class is not a kind.
class Cl a where
  cl :: a -> Int

data R (x :: Cl) = R

main = return ()
