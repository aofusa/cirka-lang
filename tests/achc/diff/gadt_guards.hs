{-# LANGUAGE GADTs, ExistentialQuantification, MultiWayIf #-}
-- Existential and GADT constructors in pattern guards (FEAT-0146): the
-- guard's dictionaries and equalities hold in the guards after it and in
-- the body of its alternative.
module Main where

data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool
  P :: E b -> E c -> E (b, c)

data Showable = forall a. Show a => MkS a

describe :: Maybe Showable -> String
describe m
  | Just s <- m, MkS v <- s = "value " ++ show v
  | otherwise = "nothing"

toInt :: E a -> a -> Int
toInt e x
  | I _ <- e = x + 1
  | B _ <- e, x = 1
  | B _ <- e = 0
  | P l r <- e, (a, b) <- x = toInt l a * 10 + toInt r b
  | otherwise = 0

size :: E a -> Int
size e = case e of
  w | P l r <- w -> size l + size r
    | otherwise -> 1

-- `B _` never matches a value of type `E Int` (W0623).
onlyInt :: E Int -> Int
onlyInt e
  | B _ <- e = 0
  | I n <- e = n

pick :: E a -> a -> String
pick e x = if | I n <- e, n > 0 -> "positive " ++ show (x + n)
              | I _ <- e -> "int " ++ show x
              | otherwise -> "other"

main :: IO ()
main = do
  putStrLn (describe (Just (MkS (42 :: Int))))
  putStrLn (describe (Just (MkS "hi")))
  putStrLn (describe Nothing)
  print (toInt (I 3) 4)
  print (toInt (B True) True)
  print (toInt (B True) False)
  print (toInt (P (I 1) (B False)) (2, True))
  print (size (P (I 1) (P (B True) (I 2))))
  putStrLn (pick (I 2) 5)
  putStrLn (pick (I 0) 5)
  putStrLn (pick (B True) False)
  print (onlyInt (I 7))
