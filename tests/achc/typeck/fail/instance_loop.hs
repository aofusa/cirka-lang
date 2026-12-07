module Main where

-- An instance whose context is larger than its head: solving `Loop Int`
-- applies it without end (E0627 instead of a stack overflow).

class Loop a where
  loop :: a -> Int

instance Loop [[a]] => Loop [a] where
  loop _ = 0

data T = T

instance Loop [T] => Loop T where
  loop _ = 1

use :: Int
use = loop T

main = return ()
