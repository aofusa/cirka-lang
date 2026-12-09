-- Superclasses on types built from the class variables (FlexibleContexts)
-- and improvement through the superclasses of wanted constraints
-- (FEAT-0156).
{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances,
             FlexibleContexts #-}
module Main where

class Convert a b | a -> b where
  convert :: a -> b

instance Convert Int Bool where
  convert n = n > 0

instance Convert Char String where
  convert c = [c, c]

instance Convert [Int] [Bool] where
  convert = map convert

-- A superclass on lists of the class variables.
class Convert [a] [b] => ConvertAll a b where
  convertAll :: [a] -> [b]

instance ConvertAll Int Bool where
  convertAll xs = reverse (convert xs)

-- The superclass of the given gives `convert` at lists, and determines
-- its result type.
both :: ConvertAll a b => [a] -> ([b], [b])
both xs = (convertAll xs, convert xs)

-- The superclass `Convert Int b` of the wanted `Twice Int b` determines
-- `b` as `Bool`: the type `read` returns is not ambiguous.
class Convert a b => Twice a b where
  twice :: a -> b -> (b, b)

instance Twice Int Bool where
  twice n b = (convert n, b)

main :: IO ()
main = do
  print (convertAll [1, -2, 3 :: Int])
  print (both [7, 0 :: Int])
  print (twice (5 :: Int) (read "False"))
  print (twice (-5 :: Int) (read "True"))
  putStrLn (convert 'x')
