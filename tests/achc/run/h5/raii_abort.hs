{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- ghc: skip
-- A program that catches nothing ends where an exception is raised
-- (abort mode, ADR-125): the release that the end of the block would run
-- does not run, and nothing is unwound (03-type-system.md §3.1). The
-- top-level handler prints the exception; exit 1.
module Main where

import Control.Exception (Exception, throwIO)
import Cirka.Ownership

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

data Boom = Boom String deriving Show

instance Exception Boom

main :: IO ()
main = do
  putStrLn "acquire a"
  a <- returnL (Res (Ur "a"))
  putStrLn "working"
  _ <- throwIO (Boom "abort")
  putStrLn "not reached"
