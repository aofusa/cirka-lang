{-# LANGUAGE FlexibleContexts, FlexibleInstances, UndecidableInstances #-}
module Main where

-- Recursive dictionaries (FEAT-0157): solving a constraint meets it again.

-- `Eq (D [])` needs `Eq [D []]`, which needs `Eq (D [])` (tcrun030).
data D r = ZeroD | SuccD (r (D r))

instance Eq (r (D r)) => Eq (D r) where
  ZeroD == ZeroD = True
  SuccD a == SuccD b = a == b
  _ == _ = False

-- The fixed point of a functor.
newtype Fix f = In (f (Fix f))

instance Show (f (Fix f)) => Show (Fix f) where
  showsPrec d (In x) = showParen (d > 10) (showString "In " . showsPrec 11 x)

instance Eq (f (Fix f)) => Eq (Fix f) where
  In x == In y = x == y

data ListF a r = NilF | ConsF a r deriving (Show, Eq)

fromList :: [a] -> Fix (ListF a)
fromList = foldr (\x r -> In (ConsF x r)) (In NilF)

lengthF :: Fix (ListF a) -> Int
lengthF (In NilF) = 0
lengthF (In (ConsF _ r)) = 1 + lengthF r

-- A polymorphic use: the dictionary needs the given `Show a`.
showAll :: Show a => [a] -> String
showAll xs = show (fromList xs)

-- And the given `Eq a`.
sameAs :: Eq a => [a] -> [a] -> Bool
sameAs xs ys = fromList xs == fromList ys

-- Superclasses through a context as large as the head (T5913): the
-- superclass `L0` of an `L1` instance is not taken from its `L2`
-- context, so the recursive dictionaries do not loop.
class L0 a where l0 :: a -> a
class L0 a => L1 a where l1 :: a -> a
class L1 a => L2 a where l2 :: a -> a

data Fine = Fine deriving Show
instance L0 Fine where l0 = id
instance L2 Fine => L1 Fine where l1 = l2
instance L1 Fine => L2 Fine where l2 = id

data Turn = Turn deriving Show
instance L0 Turn where l0 = id
instance L2 Turn => L1 Turn where l1 = l2
instance L1 Turn => L2 Turn where l2 = l0

main :: IO ()
main = do
  let foo = SuccD [SuccD [ZeroD], ZeroD] :: D []
  print (foo == foo, foo == SuccD [])
  print (In (ConsF 'a' (In NilF)))
  -- The element type is defaulted after the dictionary is solved.
  print (In (ConsF 1 (In (ConsF 2 (In NilF)))))
  putStrLn (showAll [True, False])
  print (sameAs "abc" "abc", sameAs [1, 2] [1, 3 :: Int])
  print (In NilF == (In NilF :: Fix (ListF ())))
  -- A deep value: the dictionary of each level.
  let big = fromList [1 .. 10000 :: Int]
  print (big == big, lengthF big, length (showAll [1 .. 1000 :: Int]))
  print (l1 Fine, l2 Fine, l1 Turn, l2 Turn)
