{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- flags: --ownership=off
-- Under `ownership = off`, W0305 (FEAT-0145) is not reported in `.hs` files.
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

leaky :: IO ()
leaky = do
  c <- connect 1
  putStr "a"
  close c
