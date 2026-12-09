{-# LANGUAGE RankNTypes, ScopedTypeVariables #-}
-- A context in an argument's type without variables of its own
-- (`(Show a => a -> String)`) is given to the argument; a constraint is
-- solved by it even when it mentions only outer type variables (FEAT-0144,
-- as GHC).
module Main where

class Shape s where
  area :: s -> Double
  name :: s -> String

data Square = Square Double

instance Shape Square where
  area (Square a) = a * a
  name _ = "square"

twice :: Show a => a -> (Show a => a -> String) -> String
twice x k = k x ++ "/" ++ k x

report :: forall s. Shape s => s -> (Shape s => String) -> String
report _ msg = "<" ++ msg ++ ">"

main :: IO ()
main = do
  putStrLn (twice (42 :: Int) show)
  putStrLn (twice "hi" (\s -> s ++ "!"))
  putStrLn (report (Square 2) (name (Square 2) ++ " " ++ show (area (Square 2))))
