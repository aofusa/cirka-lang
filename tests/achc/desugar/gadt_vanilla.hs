{-# LANGUAGE GADTs, KindSignatures #-}
module Main where

-- Vanilla constructors in GADT syntax (own type variable names, an
-- explicit forall, records, a newtype, a kind signature instead of
-- parameters) desugar exactly like the Haskell 98 declarations of
-- gadt_vanilla_h98.hs: the two .core files are identical.
data Tree a where
  Leaf :: Tree a
  Node :: Tree b -> b -> Tree b -> Tree b

data Pair a b where
  MkPair :: { pfst :: a, psnd :: !b } -> Pair a b

newtype Box a where
  Box :: { unBox :: a } -> Box a

data Wrap :: Type -> Type where
  Wrap :: forall x. Maybe x -> Int -> Wrap x

insert :: Int -> Tree Int -> Tree Int
insert x Leaf = Node Leaf x Leaf
insert x t@(Node l y r)
  | x == y = t
  | otherwise = Node (insert x l) y r

toList Leaf = []
toList (Node l x r) = toList l ++ [x] ++ toList r

swap :: Pair a b -> Pair b a
swap p = MkPair { pfst = psnd p, psnd = pfst p }

rebox b = b { unBox = unBox b + 1 }

unwrap (Wrap m n) = case m of
  Just x -> Just (x, n)
  Nothing -> Nothing

main = return ()
