{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- ghc: skip
-- Exception-safe RAII (FEAT-0145, 03-type-system.md §3.1): in a program
-- that catches, a value bound in an `IO` `do` block and left unused is
-- finalized after the rest of the block, and also when the rest raises,
-- in reverse binding order, before the handler sees the exception. A
-- value that a later statement consumes is guarded: the statements before
-- that one release it when they raise. The normal path is as before
-- (h3/raii). `exitWith` raises too, so the last resource is released
-- before the program ends with the code.
module Main where

import Control.Exception
import System.Exit
import Cirka.Ownership

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

-- A pure finalizer (as a buffer's): `dropAfter` takes the same path
-- (not visible in the output; the leak check sees the value freed).
type Buf :: LType
data Buf = Buf (Ur String)

instance Drop Buf where
  drop (Buf (Ur _)) = ()

acquire :: String -> IO Res
acquire n = do
  putStrLn ("acquire " ++ n)
  returnL (Res (Ur n))

data Boom = Boom String deriving Show

instance Exception Boom

-- Two resources left unused: the exception two statements later releases
-- both, `b` first.
twoThenThrow :: IO ()
twoThenThrow = do
  a <- acquire "a"
  b <- acquire "b"
  putStrLn "working"
  _ <- throwIO (Boom "in block")
  putStrLn "not reached"

-- The exception comes from a nested block, which releases its own first.
nested :: IO ()
nested = do
  r <- acquire "outer"
  inner
  putStrLn "not reached"
  where
    inner = do
      s <- acquire "inner"
      throwIO (Boom "inner")

-- A resource that a `case` alternative binds (FEAT-0130): released when
-- the alternative's block raises.
alt :: Bool -> IO ()
alt b = do
  m <- acquireIf b
  case m of
    Just' r -> do
      putStrLn "in alternative"
      throwIO (Boom "alt")
    Nothing' -> putStrLn "nothing"

type MaybeRes :: LType
data MaybeRes = Just' Res | Nothing'

acquireIf :: Bool -> IO MaybeRes
acquireIf b =
  if b
    then do
      r <- acquire "alt"
      returnL (Just' r)
    else returnL Nothing'

-- A runtime message (`div` by zero) unwinds the same way.
withError :: IO ()
withError = do
  r <- acquire "e"
  _ <- evaluate (length [1 .. 10 :: Int] `div` 0)
  putStrLn "not reached"

-- Drop on the exception path.
dropped :: IO ()
dropped = do
  buf <- returnL (Buf (Ur "buf"))
  _ <- throwIO (Boom "dropped")
  putStrLn "not reached"

-- The normal path: released after the block, in reverse binding order.
normal :: IO ()
normal = do
  a <- acquire "n1"
  b <- acquire "n2"
  putStrLn "body"

-- Guards (FEAT-0145): a resource that a later statement consumes is
-- released when a statement before that one raises.
consumedLater :: IO ()
consumedLater = do
  r <- acquire "g"
  putStrLn "before"
  _ <- throwIO (Boom "guarded")
  closeRes r

-- A linear parameter is guarded the same way.
param :: Res %1 -> IO ()
param r = do
  putStrLn "param body"
  _ <- throwIO (Boom "param")
  closeRes r

-- Once consumed, a resource has no guard: only `c2` is released.
twoConsumed :: IO ()
twoConsumed = do
  a <- acquire "c1"
  b <- acquire "c2"
  closeRes a
  _ <- throwIO (Boom "after c1")
  closeRes b

-- The normal path: the resource is consumed once, by `closeRes`.
guardedNormal :: IO ()
guardedNormal = do
  r <- acquire "gn"
  putStrLn "step"
  closeRes r

closeRes :: Res %1 -> IO ()
closeRes (Res (Ur n)) = putStrLn ("close " ++ n)

main :: IO ()
main = do
  r1 <- try twoThenThrow
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r1)
  r2 <- try nested
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r2)
  r3 <- try (alt True)
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r3)
  alt False
  r4 <- try withError
  print (r4 :: Either ArithException ())
  r5 <- try dropped
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r5)
  r6 <- try consumedLater
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r6)
  r7 <- try (do { p <- acquire "p"; param p })
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r7)
  r8 <- try twoConsumed
  putStrLn (either (\(Boom s) -> "caught " ++ s) (const "no") r8)
  guardedNormal
  normal
  m <- acquire "main"
  catch (throwIO (Boom "handled")) (\(Boom s) -> putStrLn ("handled " ++ s))
  putStrLn "exiting"
  exitWith (ExitFailure 2)
