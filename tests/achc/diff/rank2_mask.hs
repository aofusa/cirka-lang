-- RankNTypes (FEAT-0143): `mask` with a lambda that uses its restore
-- function, and with a function whose rank-2 type is annotated; the two
-- polymorphic types are equal up to the names of their variables.
{-# LANGUAGE RankNTypes #-}
module Main where

import Control.Exception

body :: (forall a. IO a -> IO a) -> IO Int
body restore = do
  x <- restore (return 2)
  y <- restore (return "two")
  return (x + length y)

apply :: (forall x. [x] -> [x]) -> ([Int], String)
apply f = (f [1, 2, 3], f "abc")

with :: ((forall y. [y] -> [y]) -> ([Int], String)) -> ([Int], String)
with k = k reverse

main :: IO ()
main = do
  r <- mask (\restore -> restore (return (1 :: Int)))
  print r
  s <- mask body
  print s
  t <- uninterruptibleMask (\restore -> fmap (* 2) (restore (return 21)))
  print (t :: Int)
  print (with apply)
