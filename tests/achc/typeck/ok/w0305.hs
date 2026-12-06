{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- W0305 (FEAT-0145, 03-type-system.md §8): a linear value that may hold a
-- resource and has neither `Drop` nor `Release` leaks when a statement of
-- an `IO` block raises while it is live. The warning is at the first such
-- statement, once per variable, at every ownership level but `off` (here
-- the default of these tests, `strict`, where it stays a warning).
module Main where

type Conn :: LType
data Conn = Conn

-- (Only type checked.)
connect :: Int -> IO Conn
connect n = connect (n + 1)

close :: Conn %1 -> IO ()
close Conn = return ()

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

-- A value of an `LType` variable: the compiler inserts no finalization
-- for it, even with an instance in the context.
poly :: forall (a :: LType). (a %1 -> IO ()) -> a %1 -> IO ()
poly fin x = do
  putStr "poly"
  fin x
