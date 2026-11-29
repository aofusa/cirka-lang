{-# LANGUAGE ExistentialQuantification #-}
-- Heterogeneous collections through existential types (FEAT-0140): each
-- value carries the dictionaries of its class constraints.
module Main where

import Data.List (sortBy)

class Shape s where
  area :: s -> Double
  perimeter :: s -> Double
  name :: s -> String
  describe :: s -> String
  describe s = name s ++ " with area " ++ show (area s)

data Circle = Circle Double
data Rect = Rect Double Double
data Triangle = Triangle Double Double Double

instance Shape Circle where
  area (Circle r) = 3 * r * r
  perimeter (Circle r) = 6 * r
  name _ = "circle"

instance Shape Rect where
  area (Rect w h) = w * h
  perimeter (Rect w h) = 2 * (w + h)
  name _ = "rect"
  describe r = "a " ++ show (area r) ++ " rectangle"

instance Shape Triangle where
  area (Triangle a b c) = let s = (a + b + c) / 2 in sqrt (s * (s - a) * (s - b) * (s - c))
  perimeter (Triangle a b c) = a + b + c
  name _ = "triangle"

data AnyShape = forall s. Shape s => AnyShape s

instance Shape AnyShape where
  area (AnyShape s) = area s
  perimeter (AnyShape s) = perimeter s
  name (AnyShape s) = "any " ++ name s
  describe (AnyShape s) = describe s

-- Two constraints packed together, and a strict existential field.
data Summary = forall a. (Show a, Ord a) => Summary String ![a]

summarize :: Summary -> String
summarize (Summary label xs) = case xs of
  [] -> label ++ ": empty"
  _ -> label ++ ": " ++ show (minimum xs) ++ ".." ++ show (maximum xs) ++ " of " ++ show (length xs)

-- A counter whose state type is hidden.
data Counter = forall s. Counter s (s -> s) (s -> Int)

runCounter :: Int -> Counter -> Int
runCounter n (Counter s step get) = get (iterate step s !! n)

shapes :: [AnyShape]
shapes = [AnyShape (Circle 1), AnyShape (Rect 2 3), AnyShape (Triangle 3 4 5), AnyShape (AnyShape (Circle 0.5))]

main :: IO ()
main = do
  mapM_ (\s -> putStrLn (name s ++ ": " ++ show (area s) ++ ", " ++ show (perimeter s))) shapes
  mapM_ (putStrLn . describe) shapes
  print (sum (map area shapes))
  putStrLn (name (foldr1 (\a b -> if area a >= area b then a else b) shapes))
  mapM_ (putStrLn . name) (sortBy (\a b -> compare (perimeter a) (perimeter b)) shapes)
  mapM_ (putStrLn . summarize)
    [Summary "ints" [3, 1, 2 :: Int], Summary "chars" "existential", Summary "none" ([] :: [Bool])]
  print [runCounter 10 c | c <- [Counter (0 :: Int) (+ 3) id, Counter "" ('x' :) length, Counter (1 :: Int, 1 :: Int) (\(a, b) -> (b, a + b)) fst]]
