{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- ghc: skip
-- An exception that nothing catches in a program that catches elsewhere
-- (FEAT-0145): it unwinds to the top-level handler, so the resources of
-- the blocks it leaves are given up first (the guard of the resource that
-- a later statement would consume, then the one left unused), and the
-- handler then prints it; exit 1.
module Main where

import Control.Exception
import Cirka.Ownership

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

acquire :: String -> IO Res
acquire n = do
  putStrLn ("acquire " ++ n)
  returnL (Res (Ur n))

closeRes :: Res %1 -> IO ()
closeRes (Res (Ur n)) = putStrLn ("close " ++ n)

data Boom = Boom String deriving Show

instance Exception Boom

main :: IO ()
main = do
  r <- try (evaluate (1 `div` (0 :: Int)))
  print (r :: Either ArithException Int)
  a <- acquire "a"
  b <- acquire "b"
  putStrLn "working"
  _ <- throwIO (Boom "uncaught")
  closeRes b
