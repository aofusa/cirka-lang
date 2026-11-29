{-# LANGUAGE ExistentialQuantification, GADTs #-}
module Main where

-- Existential constructors (FEAT-0140): values packed with their
-- dictionaries, unpacked by case, function clauses, lambdas, do binds and
-- list-comprehension generators.
data Showable = forall a. Show a => MkShowable a

instance Show Showable where
  showsPrec d (MkShowable x) = showsPrec d x

-- Two packed dictionaries.
data General = forall a. (Num a, Show a) => MkGeneral a

data Shape where
  MkShape :: (Show s, Eq s) => s -> s -> Shape

-- A strict existential field, without any dictionary.
data Counter = forall s. MkCounter !s (s -> s) (s -> Int)

foo :: (Num a, Show a) => a -> a -> String
foo k x = show (k * x)

pack :: Show a => a -> Showable
pack = MkShowable

-- The context is inferred.
packTwice x = [MkShowable x, MkShowable [x, x]]

run :: Counter -> Int -> Int
run (MkCounter s step out) n = out (go n s)
  where
    go 0 x = x
    go k x = go (k - 1) (step x)

describe :: Shape -> String
describe (MkShape a b) = show a ++ (if a == b then " == " else " /= ") ++ show b

getShowable :: Int -> IO Showable
getShowable n = return (if n > 0 then MkShowable n else MkShowable "none")

main :: IO ()
main = do
  mapM_ print [MkShowable (1 :: Int), MkShowable True, MkShowable "x", pack (Just 'c')]
  print (packTwice (2 :: Int))
  let xs = [MkGeneral (2 :: Int), MkGeneral (1.5 :: Double), MkGeneral (7 :: Integer)]
  mapM_ putStrLn [foo 3 x | MkGeneral x <- xs]
  MkShowable v <- getShowable 5
  print v
  MkShowable w <- getShowable 0
  putStrLn (show w)
  print (run (MkCounter (0 :: Int) (+ 2) (* 10)) 5)
  print (run (MkCounter "" ('a' :) length) 3)
  putStrLn (describe (MkShape 'a' 'a'))
  putStrLn (describe (MkShape [1, 2 :: Int] [3]))
  print (map (\(MkShowable x) -> length (show x)) [MkShowable (), MkShowable [True, False]])
  case MkShowable (Just (-3 :: Int)) of
    s@(MkShowable _) -> putStrLn (showsPrec 11 s "")
