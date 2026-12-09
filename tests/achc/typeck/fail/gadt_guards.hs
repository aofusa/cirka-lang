{-# LANGUAGE GADTs, ExistentialQuantification #-}
-- Pattern guards with GADT and existential constructors (FEAT-0146): the
-- scrutinee's type must be known where the equality applies (E0620), and
-- an existential type does not leave the guard's alternative (E0621).
module Main where

data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool

data T = forall a. MkT a

unknown x
  | I n <- x = n
  | otherwise = 0

escape :: T -> Maybe b
escape t
  | MkT y <- t = Just y
  | otherwise = Nothing

later :: [T] -> Int
later ts
  | (t : _) <- ts, MkT y <- t, True = foldr (\_ n -> n + 1) 0 [y]
  | otherwise = 0

leak ts
  | (t : _) <- ts, MkT y <- t = [y]
  | otherwise = []

main :: IO ()
main = return ()
