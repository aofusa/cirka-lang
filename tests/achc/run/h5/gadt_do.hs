{-# LANGUAGE GADTs #-}
module Main where

-- A do bind or a generator with GADT equalities (FEAT-0140): the type of
-- the statements after the bind (and the element type of the
-- comprehension) comes from the expected type, so it is not inferred
-- under the equalities.
data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

f :: E a -> IO ()
f e = do
  I n <- return e
  print n

g :: E a -> IO a
g e = do
  I n <- return e
  return (n + 1)

m :: E a -> Maybe a
m e = do
  B b <- Just e
  return (not b)

ints :: [E a] -> [Int]
ints es = [n | I n <- es]

same :: [E a] -> [a]
same es = [n * 2 | I n <- es]

nested :: E a -> [Int]
nested e = [n + k | I n <- [e], n > 0, k <- [1, 2]]

main :: IO ()
main = do
  f (I 3)
  x <- g (I 4)
  print x
  print (m (B True), m (I 1) == Nothing)
  print (ints [I 1, I 2], same [I 3], nested (I 4), nested (I 0))
