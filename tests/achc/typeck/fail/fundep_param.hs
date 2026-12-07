{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies #-}
module Main where

-- The variables of a functional dependency are the class's (FEAT-0143).

class Bad a b | a -> c where
  bad :: a -> b

main = return ()
