-- Pattern signatures bind the type variables that are not in scope
-- (ScopedTypeVariables, BUG-0053), over the clause: in a case
-- alternative, a function clause, a lambda, a `do` bind (the rest of the
-- block) and a list comprehension generator.
{-# LANGUAGE ScopedTypeVariables #-}
module Main where

class Named a where
  name :: a -> String

instance Named Int where
  name _ = "Int"

instance Named Bool where
  name _ = "Bool"

instance Named a => Named [a] where
  name xs = "[" ++ name (head xs) ++ "]"

describe :: Named a => a -> String
describe x = case x of (_ :: t) -> name (undefined :: t)

describe2 :: Named a => a -> String
describe2 (_ :: t) = name (undefined :: t)

describe3 :: Named a => a -> String
describe3 = \(_ :: t) -> name (undefined :: t)

describeIO :: Named a => IO a -> IO String
describeIO act = do
  (_ :: t) <- act
  return (name (undefined :: t))

-- The variable may stand for any type, here a list.
elems :: Named a => [a] -> String
elems (_ :: [t]) = name (undefined :: t)

main :: IO ()
main = do
  putStrLn (describe (1 :: Int))
  putStrLn (describe2 True)
  putStrLn (describe3 (2 :: Int))
  describeIO (return [False]) >>= putStrLn
  print [name (undefined :: t) | (_ :: t) <- [1 :: Int, 2]]
  putStrLn (elems [True])
