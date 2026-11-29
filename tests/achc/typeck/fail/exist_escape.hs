{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- The type of an existential field is only known in its alternative
-- (E0621).
data T = forall a. MkT a

un (MkT x) = x

toInt :: T -> Int
toInt (MkT x) = x

toList t = case t of
  MkT x -> [x]

main = do
  MkT y <- return (MkT 'c')
  return y
