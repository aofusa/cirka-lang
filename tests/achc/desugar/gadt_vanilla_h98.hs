{-# LANGUAGE GADTs, KindSignatures #-}
module Main where

-- The Haskell 98 twin of gadt_vanilla.hs: the two .core files are
-- identical.
--
data Tree a = Leaf | Node (Tree a) a (Tree a)


data Pair a b = MkPair { pfst :: a, psnd :: !b }


newtype Box a = Box { unBox :: a }


-- (`data Wrap :: Type -> Type` has the parameter `$k1`, which the
-- source cannot name; `k`, like it, is a name of no other parameter.)
data Wrap k = Wrap (Maybe k) Int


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
