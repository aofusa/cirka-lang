{-# LANGUAGE TypeFamilies, ScopedTypeVariables, FlexibleContexts #-}
-- Type families (FEAT-0141): open, closed and associated type families,
-- data families, and equality constraints.
module Main where

-- An open type family.
type family Elem c
type instance Elem [e] = e
type instance Elem (Maybe e) = e

firstElem :: [e] -> Elem [e]
firstElem (x : _) = x
firstElem [] = error "empty"

fromMaybeElem :: Elem (Maybe Int) -> Maybe Int -> Int
fromMaybeElem d = maybe d id

-- A closed type family: equations tried in order.
type family Ret a where
  Ret Int = Bool
  Ret a = a

class Convert a where
  convert :: a -> Ret a

instance Convert Int where
  convert n = n > 0

instance Convert Char where
  convert c = c

apply :: (a -> Ret a) -> a -> Ret a
apply f x = f x

-- A field of a family type.
data Pair a = Pair a (Ret a)

showPair :: Pair Int -> String
showPair (Pair n b) = show n ++ " " ++ show b

-- Type-level naturals.
data Z
data S n

type family Add a b where
  Add Z b = b
  Add (S a) b = S (Add a b)

data Proxy n = Proxy

class Nat n where
  natV :: Proxy n -> Int

instance Nat Z where
  natV _ = 0

instance Nat n => Nat (S n) where
  natV _ = 1 + natV (Proxy :: Proxy n)

-- An associated type family.
class Container f where
  type Item f
  empty :: f
  insert :: Item f -> f -> f
  toL :: f -> [Item f]

newtype IntBag = IntBag [Int]

instance Container IntBag where
  type Item IntBag = Int
  empty = IntBag []
  insert x (IntBag xs) = IntBag (x : xs)
  toL (IntBag xs) = xs

instance Container [a] where
  type Item [a] = a
  empty = []
  insert = (:)
  toL = id

fromL :: Container f => [Item f] -> f
fromL = foldr insert empty

-- An equality constraint with a variable side.
sumAll :: (Container f, Item f ~ e, Num e) => f -> e
sumAll c = sum (toL c)

-- An associated type with a default.
class Sized a where
  type Measure a
  type Measure a = Int
  size :: a -> Measure a

instance Sized Bool where
  size _ = 1

instance Sized [a] where
  type Measure [a] = Integer
  size xs = fromIntegral (length xs)

-- A data family.
data family Vec a
data instance Vec Int = VInt [Int] deriving Show
newtype instance Vec Bool = VBool Integer deriving Show

class VecLike a where
  vempty :: Vec a
  vcons :: a -> Vec a -> Vec a
  vlen :: Vec a -> Int

instance VecLike Int where
  vempty = VInt []
  vcons x (VInt xs) = VInt (x : xs)
  vlen (VInt xs) = length xs

instance VecLike Bool where
  vempty = VBool 1
  vcons b (VBool n) = VBool (2 * n + (if b then 1 else 0))
  vlen (VBool n) = length (takeWhile (> 1) (iterate (`div` 2) n))

fill :: VecLike a => [a] -> Vec a
fill = foldr vcons vempty

-- An associated data family.
class Shape s where
  data Dim s
  area :: Dim s -> Double

data Square
data Rect

instance Shape Square where
  data Dim Square = Side Double
  area (Side x) = x * x

instance Shape Rect where
  data Dim Rect = WH Double Double
  area (WH w h) = w * h

-- A recursive associated data instance: its constructors' fields mention
-- the family.
class Tree t where
  data Node t
  leaves :: Node t -> Int

instance Tree [a] where
  data Node [a] = Leaf a | Branch [Node [a]]
  leaves (Leaf _) = 1
  leaves (Branch ns) = sum (map leaves ns)

-- An equality in an instance context: the instance is chosen by the
-- head, then the equality decides the element type.
class Describe a where
  describe :: a -> String

instance (a ~ Char) => Describe [a] where
  describe s = "string " ++ show s

main :: IO ()
main = do
  print (firstElem "abc")
  print (fromMaybeElem 7 Nothing, fromMaybeElem 7 (Just 3))
  print (convert (5 :: Int), convert 'x')
  print (apply convert (0 :: Int))
  putStrLn (showPair (Pair 3 True))
  print (natV (Proxy :: Proxy (Add (S (S Z)) (S Z))))
  print (toL (insert 1 (insert 2 empty) :: IntBag))
  print (toL (fromL "hello" :: String))
  print (sumAll (IntBag [1, 2, 3]), sumAll [1.5, 2.5 :: Double])
  print (size True, size "four")
  print (fill [1, 2, 3 :: Int])
  print (fill [True, False, True], vlen (fill [True, False]))
  print (vlen (fill [4, 5 :: Int]))
  print (area (Side 3), area (WH 2 5))
  print (leaves (Branch [Leaf 'x', Branch [Leaf 'y', Leaf 'z'], Branch []]))
  putStrLn (describe "hi")
  putStrLn (describe [])
