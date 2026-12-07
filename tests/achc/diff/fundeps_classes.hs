-- Functional dependencies (FEAT-0143): improvement from instances, from
-- the context of a signature and between constraints; an inferred type
-- over a class whose element type the collection determines; a type
-- variable only in the context; two arguments determining a third; and
-- type-level arithmetic, whose instances need the liberal coverage
-- condition and a context variable that the instance head does not bind.
{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances,
             FlexibleContexts, UndecidableInstances #-}
module Main where

class Collection c e | c -> e where
  cinsert :: e -> c -> c
  cempty :: c
  ctoList :: c -> [e]

instance Collection [a] a where
  cinsert = (:)
  cempty = []
  ctoList = id

newtype IntBag = IntBag [Int]

instance Collection IntBag Int where
  cinsert x (IntBag xs) = IntBag (x : xs)
  cempty = IntBag []
  ctoList (IntBag xs) = xs

-- Inferred: the element type is determined by the collection.
insert2 x y c = cinsert x (cinsert y c)

sumInts :: Collection c Int => c -> Int
sumInts c = sum (ctoList c)

size :: Collection c e => c -> Int
size c = length (ctoList c)

fromL :: Collection c e => [e] -> c
fromL = foldr cinsert cempty

-- Both wanted constraints share the collection, so their elements are
-- one type (improvement between constraints).
pair :: Collection c e => c -> (c, [e])
pair c = (cinsert (head (ctoList c)) c, ctoList c)

class Add a b c | a b -> c where
  add :: a -> b -> c

instance Add Int Int Int where
  add = (+)

instance Add Int Double Double where
  add x y = fromIntegral x + y

data Z = Z
data S n = S n

class Nat n where
  toInt :: n -> Int

instance Nat Z where
  toInt Z = 0

instance Nat n => Nat (S n) where
  toInt (S n) = 1 + toInt n

class Plus a b c | a b -> c where
  plus :: a -> b -> c

instance Plus Z b b where
  plus Z b = b

instance Plus a b c => Plus (S a) b (S c) where
  plus (S a) b = S (plus a b)

class Twice a d | a -> d where
  twice :: a -> d

instance Plus a a d => Twice a d where
  twice a = plus a a

class Times a b c | a b -> c where
  times :: a -> b -> c

instance Times Z b Z where
  times Z _ = Z

-- `p` is in the context only: `Times a b p` determines it.
instance (Times a b p, Plus b p c) => Times (S a) b c where
  times (S a) b = plus b (times a b)

main :: IO ()
main = do
  print (ctoList (insert2 1 2 (cempty :: [Int])))
  print (sumInts (insert2 3 4 (IntBag [5])))
  print (size "abc", size (IntBag [1, 2]))
  print (ctoList (fromL [1, 2, 3] :: IntBag))
  print (pair "xy")
  print (add (1 :: Int) (2 :: Int), add (1 :: Int) (0.5 :: Double))
  print (toInt (plus (S (S Z)) (S Z)))
  print (toInt (twice (S (S (S Z)))))
  print (toInt (times (S (S Z)) (S (S (S Z)))))
