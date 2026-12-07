-- The contexts of derived instances (BUG-0054) are inferred from the
-- field types, as in GHC: a parameter that no field uses is not
-- constrained, a higher-kinded parameter gives `Show (f a)`, and the
-- instances of recursive types (also non-regular and mutually
-- recursive ones) find their contexts together.

data NoShow = NoShow

-- A phantom parameter.
data Phantom a = Phantom Int deriving (Show, Eq, Ord)

-- GHC's tcrun028: the field does not use the parameter.
data PSOp a = V [String] deriving Show

-- `instance Show (f a) => Show (Wrap f a)`.
data Wrap f a = Wrap (f a) deriving (Show, Eq)

data Tree a = Leaf | Node (Tree a) a (Tree a) deriving (Show, Eq, Ord)

data Nest a = NilN | ConsN a (Nest [a]) deriving Show

data Even a = ENil | ECons a (Odd a) deriving Show

data Odd a = OCons a (Even a) deriving Show

data Color a = Red | Green | Blue deriving (Show, Eq, Ord, Enum, Bounded)

data Tag a = Tag Int deriving (Read, Show)

-- `Ord (Box a)` needs `Ord a` and the written `Eq (Box a)`, which needs
-- nothing.
data Box a = Box a deriving Ord

instance Eq (Box a) where
  Box _ == Box _ = True

main :: IO ()
main = do
  print (Phantom 1 :: Phantom NoShow)
  print (Phantom 1 == (Phantom 1 :: Phantom NoShow), compare (Phantom 1) (Phantom 2 :: Phantom (Int -> Int)))
  print (V ["x", "y"] :: PSOp (Int -> Int))
  print (Wrap (Just 3 :: Maybe Int))
  print (Wrap [1, 2 :: Int] == Wrap [1, 2], Wrap "ab" == Wrap "ac")
  let t = Node (Node Leaf 1 Leaf) 2 (Node Leaf 3 Leaf) :: Tree Int
  print t
  print (t == t, compare t (Node Leaf 2 Leaf))
  print (ConsN 1 (ConsN [2, 3] (ConsN [[4]] NilN)) :: Nest Int)
  print (ECons 'a' (OCons 'b' ENil))
  print ([minBound .. maxBound] :: [Color NoShow])
  print (succ Red :: Color (Int -> Int), Red < (Blue :: Color NoShow))
  print (read "Tag 5" :: Tag NoShow)
  print (compare (Box 1) (Box (2 :: Int)), Box 'a' == Box 'b')
