-- RankNTypes (FEAT-0155): arguments that are not polymorphic enough for a
-- rank-2 parameter with a context (one needs a constraint the context does
-- not give, one works at a single type), and equations that use the
-- variable of a polymorphic result at a single type.
{-# LANGUAGE RankNTypes #-}
module Main where

showOnly :: (forall a. Show a => a -> String) -> String
showOnly f = f (1 :: Int)

addTo :: Int -> forall a. a -> a
addTo n x = x + n

main :: IO ()
main = do
  putStrLn (showOnly (\x -> show (negate x)))
  putStrLn (showOnly (show :: Int -> String))
  print (addTo 1 2)
