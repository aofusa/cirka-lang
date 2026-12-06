{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- W0305 (FEAT-0145, 03-type-system.md §8): a linear value that may hold a
-- resource the unwinding cannot free (an `OwnedPtr` in a field, or a value
-- of an `LType` variable) and has neither `Drop` nor `Release` leaks when a
-- statement of an `IO` block raises while it is live. The warning is at
-- the first such statement, once per variable, at every ownership level
-- but `off` (here the default of these tests, `strict`, where it stays a
-- warning).
module Main where

import Unsafe.Extern (OwnedPtr)

type Conn :: LType
data Conn = Conn (OwnedPtr Int)

-- (Only type checked.)
connect :: Int -> IO Conn
connect n = connect (n + 1)

closePtr :: OwnedPtr Int %1 -> IO ()
closePtr p = closePtr p

close :: Conn %1 -> IO ()
close (Conn p) = closePtr p

-- W0305 at `putStr "a"` only.
leaky :: IO ()
leaky = do
  c <- connect 1
  putStr "a"
  putStr "b"
  close c

-- Consumed by the next statement: no warning.
tight :: IO ()
tight = do
  c <- connect 2
  close c
  putStr "after"

-- A `let` statement runs nothing: no warning there.
withLet :: IO ()
withLet = do
  c <- connect 3
  let n = 4
  close c

-- A linear parameter.
param :: Conn %1 -> IO ()
param c = do
  putStr "p"
  close c

-- A linear value with memory only: the unwinding gives it back (the
-- landing pads), so no warning, here or in `fell`.
type Tree :: LType
data Tree = Leaf | Node Tree Tree

grow :: Int -> IO Tree
grow n = grow (n + 1)

fell :: Tree %1 -> IO ()
fell Leaf = return ()
fell (Node l r) = do
  fell l
  fell r

memoryOnly :: IO ()
memoryOnly = do
  t <- grow 1
  putStr "m"
  fell t

-- A value of an `LType` variable may be a resource, and the compiler
-- inserts finalization only for closed types.
poly :: forall (a :: LType). (a %1 -> IO ()) -> a %1 -> IO ()
poly fin x = do
  putStr "poly"
  fin x
