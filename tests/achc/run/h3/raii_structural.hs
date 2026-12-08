{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- ghc: skip
-- Drop / Release of Maybe, Either and tuples from those of their
-- components (FEAT-0129, 03-type-system.md §3.1). Left unused, a
-- `Maybe Res` is released at the end of the IO block like a `Res`
-- (`Nothing` releases nothing), an `Either` releases the side it holds,
-- and a tuple releases its components in order: a `Unique` or a `Buf` by
-- dropping it (a type with `Drop` has `Release` too), an `Int` by doing
-- nothing. When releasing a component raises, the later ones are still
-- released. A value that a later statement consumes is released when a
-- statement before that raises. A `Maybe (Unique Char)` left unused is
-- dropped (the leak check sees it freed).
module Main where

import Cirka.Ownership
import Control.Exception

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

-- Releasing it raises.
type Bad :: LType
data Bad = Bad (Ur String)

instance Release Bad where
  release (Bad (Ur n)) = do
    putStrLn ("release " ++ n ++ " raises")
    throwIO (userError n)

-- A pure finalizer.
type Buf :: LType
data Buf = Buf (Ur String)

instance Drop Buf where
  drop (Buf (Ur _)) = ()

acquire :: String -> IO Res
acquire n = do
  putStrLn ("acquire " ++ n)
  returnL (Res (Ur n))

maybeRes :: Bool -> String -> IO (Maybe Res)
maybeRes ok n =
  if ok
    then do
      r <- acquire n
      returnL (Just r)
    else returnL Nothing

useMaybe :: Maybe Res %1 -> IO ()
useMaybe m = case m of
  Nothing -> putStrLn "nothing to use"
  Just r -> release r

-- Released at the end of the block, in reverse binding order.
unused :: IO ()
unused = do
  m <- maybeRes True "m"
  n <- maybeRes False "n"
  e <- returnL (Right (Res (Ur "e")) :: Either (Unique Char) Res)
  l <- returnL (Left (unique 'l') :: Either (Unique Char) Res)
  p <- returnL (Res (Ur "p1"), Res (Ur "p2"))
  t <- returnL (Res (Ur "t1"), 7 :: Int, Res (Ur "t3"))
  b <- returnL (Just (Buf (Ur "b")), Res (Ur "r"))
  u <- returnL (Just (unique 'u'))
  putStrLn "end of block"

-- Releasing the first component raises: the second is released, then
-- the exception goes on.
raising :: IO ()
raising = do
  p <- returnL (Bad (Ur "first"), Res (Ur "second"))
  putStrLn "end of raising"

-- `m` is consumed after the statement that raises: it is released first.
guarded :: IO ()
guarded = do
  m <- maybeRes True "g"
  _ <- throwIO (userError "boom")
  useMaybe m

main :: IO ()
main = do
  unused
  r <- try raising
  case r of
    Left e -> putStrLn ("caught " ++ show (e :: IOException))
    Right () -> putStrLn "no exception"
  s <- try guarded
  case s of
    Left e -> putStrLn ("caught " ++ show (e :: IOException))
    Right () -> putStrLn "no exception"
