{-# LANGUAGE GADTs, TypeFamilies #-}
module Main where

-- GADTs whose indices are type family applications (FEAT-0141). A type
-- family is not injective: matching `MkG` at `G (F Int)` says nothing
-- about its existential `c` (`F Char` is the same type as `F Int`).
type family F a
type instance F Int = Bool
type instance F Char = Bool
type instance F [a] = a

data G x where
  MkG :: c -> (c -> Int) -> G (F c)
  MkH :: Int -> G Int

useG :: G (F Int) -> Int
useG (MkG v k) = k v

-- `F [Int]` is `Int`: both constructors can match.
useH :: G (F [Int]) -> Int
useH (MkG v k) = k v
useH (MkH n) = n

main :: IO ()
main = do
  print (useG (MkG 'x' fromEnum))
  print (useG (MkG (3 :: Int) (* 2)))
  print (useH (MkG [1, 2, 3 :: Int] length))
  print (useH (MkH 7))
