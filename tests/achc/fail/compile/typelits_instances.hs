{-# LANGUAGE DataKinds, TypeFamilies, TypeOperators #-}
-- The built-in classes and families of type-level naturals and strings
-- have no instances written by hand (FEAT-0144): the type checker solves
-- and reduces them.
module Main where

import GHC.TypeLits

instance KnownNat 5

type instance 2 + 2 = 5

main :: IO ()
main = return ()
