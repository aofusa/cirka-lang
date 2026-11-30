-- Exception types are told apart by name (FEAT-0145): an instance for a
-- type with arguments is E0625, and the type key is the compiler's (E0201).
module Main where

import Cirka.Base

data Wrap a = Wrap a

instance Exception (Wrap a)

data Pair a b = Pair a b

instance Exception (Pair Int b)

data Mine = Mine

instance Exception Mine where
  cirkaExceptionType CirkaProxy = "Main.Wrap"
  cirkaExceptionType _ = "Main.Pair"

main :: IO ()
main = return ()
