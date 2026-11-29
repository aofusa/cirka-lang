{-# LANGUAGE GADTs, KindSignatures, ExistentialQuantification #-}
module Main where

-- Vanilla constructors in GADT syntax (FEAT-0140): own type variable
-- names, an explicit forall, records with a strict field, an operator, a
-- newtype, a kind signature instead of parameters and deriving. The GADT
-- and existential constructors at the end are declared but not used yet;
-- the vanilla constructor of Mixed is.
import Data.Kind (Type)

data Tree a where
  Leaf :: Tree a
  Node :: Tree b -> b -> Tree b -> Tree b
  deriving Show

data Person where
  Person :: { name :: String, age :: !Int } -> Person
  deriving (Eq, Show)

data Pair a b where
  (:*:) :: a -> b -> Pair a b
  deriving (Eq, Ord, Show)

-- With a fixity declaration, an operator in GADT syntax shows infix.
infixl 6 :+:

data Sum where
  (:+:) :: Int -> Int -> Sum
  deriving Show

newtype Box a where
  Box :: { unBox :: a } -> Box a

data Wrap :: Type -> Type where
  Wrap :: forall x. Maybe x -> Wrap x
  deriving Show

data Expr a where
  IntE :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  If :: Expr Bool -> Expr a -> Expr a -> Expr a

data Showable = forall s. Show s => MkShowable s | NoShow

data Mixed a where
  Plain :: a -> Mixed a
  Special :: Int -> Mixed Int

fromMixed :: a -> Mixed a -> a
fromMixed _ (Plain x) = x
fromMixed d _ = d

insert :: Ord a => a -> Tree a -> Tree a
insert x Leaf = Node Leaf x Leaf
insert x t@(Node l y r)
  | x < y = Node (insert x l) y r
  | x > y = Node l y (insert x r)
  | otherwise = t

toList :: Tree a -> [a]
toList Leaf = []
toList (Node l x r) = toList l ++ [x] ++ toList r

main :: IO ()
main = do
  let t = foldr insert Leaf [5, 2, 8, 1 :: Int]
  print (toList t)
  print t
  let p = Person { name = "Ada", age = 36 }
  print p
  print (p { age = 37 } == p, age p)
  print (1 :*: 'x' < (1 :: Int) :*: 'y', 2 :*: "two")
  print (1 :+: 2, Just (3 :+: 4))
  print (unBox (Box 41) + 1 :: Int)
  print (Wrap (Just "w"))
  print (Wrap (Nothing :: Maybe Int))
  putStrLn (map (fromMixed '?') [Plain 'o', Plain 'k'])
