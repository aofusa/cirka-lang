{-# LANGUAGE NoImplicitPrelude #-}
-- | The class of exceptions with its type key, which the type checker
-- defines in every instance (FEAT-0145). The base library's Cirka.Base has
-- the whole exception core; only the tests of the keys import this one.
module Cirka.Base where

import Cirka.Prim

data CirkaProxy e = CirkaProxy

class Exception e where
  cirkaExceptionType :: CirkaProxy e -> [Char]
