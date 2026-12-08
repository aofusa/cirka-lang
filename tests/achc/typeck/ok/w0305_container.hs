{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- W0305 for a container (FEAT-0129, 03-type-system.md §8): a container
-- whose instance needs its component's has no `Drop` or `Release` when
-- the component has neither, and the help names that component. (With a
-- component that has `Release`, the value is guarded instead: the run
-- test h4/extern_nullable.)
module Main where

import Cirka.Ownership
import Unsafe.Extern (OwnedPtr)

type Conn :: LType
data Conn = Conn (OwnedPtr Int)

data Box a = Box a

instance Release a => Release (Box a) where
  release (Box x) = release x

-- (Only type checked.)
closePtr :: OwnedPtr Int %1 -> IO ()
closePtr p = closePtr p

connectBox :: Int -> IO (Box Conn)
connectBox n = connectBox (n + 1)

unbox :: Box Conn %1 -> IO ()
unbox (Box (Conn p)) = closePtr p

-- W0305 at `putStr "a"`, naming `Conn`.
boxed :: IO ()
boxed = do
  b <- connectBox 1
  putStr "a"
  unbox b

main :: IO ()
main = boxed
