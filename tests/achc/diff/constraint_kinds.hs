{-# LANGUAGE ConstraintKinds, KindSignatures #-}
module Main where

import Data.Kind (Constraint)

-- Constraint synonyms (ConstraintKinds, FEAT-0142): expanded in
-- signatures, class and instance contexts; `()` is the empty constraint.
type Stringy a = (Show a, Read a)
type Showish = Show
type Numeric a = (Num a, Ord a, Show a)
type NoConstraint = (() :: Constraint)

trivial :: NoConstraint => Int
trivial = 7

roundTrip :: Stringy a => a -> a
roundTrip = read . show

describe :: Showish a => a -> String
describe x = "<" ++ show x ++ ">"

clampShow :: Numeric a => a -> a -> String
clampShow lo x = show (max lo x)

-- A synonym in a class context and an instance context.
class Stringy a => Pretty a where
  pretty :: a -> String
  pretty = show

instance Pretty Int
instance Pretty Bool where
  pretty b = if b then "yes" else "no"

newtype Wrap a = Wrap a
instance Showish a => Show (Wrap a) where
  show (Wrap a) = "Wrap " ++ show a

-- A synonym with more arguments than its parameters.
type ShowF = Show

twice :: (ShowF a, Eq a) => a -> a -> String
twice x y = if x == y then show x else show (x, y)

main :: IO ()
main = do
  print (roundTrip (42 :: Int))
  putStrLn (describe [True, False])
  putStrLn (clampShow 0 (-5 :: Int))
  putStrLn (pretty (7 :: Int) ++ " " ++ pretty True)
  print (Wrap 'x')
  putStrLn (twice 'a' 'b')
  print trivial
