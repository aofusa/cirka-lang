{-# LANGUAGE TypeOperators, MultiParamTypeClasses, FlexibleInstances, RankNTypes #-}
module Main where

-- Type operators (FEAT-0142, 14-achc-advanced.md §2.8).

-- A sum type written infix.
data a :+: b = L a | R b
  deriving Show

infixr 5 :+:

-- A product type with an infix constructor.
data a :*: b = a :*: b
  deriving Show

infixr 6 :*:

-- A synonym operator.
type a ~> b = a -> b

-- `a :*: b :+: c` is `(a :*: b) :+: c` (infixr 6 binds tighter).
classify :: Int -> Int :*: Bool :+: String
classify n
  | n > 0 = L (n :*: even n)
  | otherwise = R "non-positive"

apply :: (a ~> b) -> a -> b
apply f = f

-- Backticks and the prefix form.
swapE :: a `Either` b -> b `Either` a
swapE (Left a) = Right a
swapE (Right b) = Left b

firsts :: (:+:) a b -> Maybe a
firsts (L a) = Just a
firsts (R _) = Nothing

class a <: b where
  up :: a -> b

instance Int <: Integer where
  up = toInteger

-- A type variable written infix.
both :: (forall x y. x `p` y -> y `p` x) -> a `p` a -> a `p` a
both f = f

main :: IO ()
main = do
  print (classify 4)
  print (classify (-1))
  print (apply (+ 1) (41 :: Int))
  print (swapE (Left 1 :: Int `Either` Bool))
  print (firsts (L 'x' :: Char :+: Int))
  print (up (3 :: Int) + (2 ^ 70 :: Integer))
  print ((1 :: Int) :*: 'a' :*: True)
  print (both (\(a, b) -> (b, a)) (1 :: Int, 2))
