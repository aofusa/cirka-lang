{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- flags: --ownership=off
-- Under `ownership = off`, W0305 (FEAT-0145) is not reported in `.hs` files.
module Main where

type Conn :: LType
data Conn = Conn

-- (Only type checked.)
connect :: Int -> IO Conn
connect n = connect (n + 1)

close :: Conn %1 -> IO ()
close Conn = return ()

leaky :: IO ()
leaky = do
  c <- connect 1
  putStr "a"
  close c
