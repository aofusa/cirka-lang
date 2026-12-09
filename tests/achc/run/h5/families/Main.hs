{-# LANGUAGE TypeFamilies #-}
-- A type family, a data family and an associated data family declared in
-- `Fam`, with their instances in `Inst` (FEAT-0141): the instances and the
-- constructors of the data instances are visible through the imports.
module Main where

import Fam
import Inst

main :: IO ()
main = do
  let s = cinsert 3 (cinsert 1 (cinsert 3 cempty)) :: IntSet
  print (clist s)
  putStrLn (label s)
  let st = SBool [True, False]
  print st
  print (flags st, st == SBool [True, False])
  print (area (Radius 2))
