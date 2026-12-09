{-# LANGUAGE ScopedTypeVariables #-}
-- A local signature with a context on the enclosing signature's type
-- variables and no type variables of its own (BUG-0058): its uses pass the
-- dictionaries, as for any signature with a context.
module Main where

scoped :: forall a. (Show a, Num a) => a -> String
scoped x = go ++ "," ++ twice
  where
    go :: Show a => String
    go = show (x + 1)

    twice :: (Show a, Num a) => String
    twice = show (x * 2) ++ go

counter :: forall a. (Ord a, Num a, Show a) => a -> [String]
counter limit = loop 0
  where
    loop :: (Ord a, Show a) => a -> [String]
    loop n
      | n >= limit = []
      | otherwise = show n : loop (n + 1)

main :: IO ()
main = do
  putStrLn (scoped (3 :: Int))
  putStrLn (scoped (2.5 :: Double))
  print (counter (3 :: Integer))
