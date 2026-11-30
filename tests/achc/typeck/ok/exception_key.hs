-- The type key of an `Exception` instance (FEAT-0145): the qualified name
-- of the instance's type, defined by the type checker.
module Main where

import Cirka.Base

data Mine = Mine

instance Exception Mine

newtype Wrapped = Wrapped [Char]

instance Exception Wrapped

keys :: [[Char]]
keys = [cirkaExceptionType (CirkaProxy :: CirkaProxy Mine), cirkaExceptionType (CirkaProxy :: CirkaProxy Wrapped)]

main :: IO ()
main = return ()
