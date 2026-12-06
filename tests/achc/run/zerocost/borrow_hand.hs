{-# LANGUAGE LinearTypes #-}
-- ghc: skip
-- opt-levels: 2
-- The loop of borrow.hs with the array passed linearly (`U.read` /
-- `U.write`).
module Main where

import Cirka.Ownership
import qualified Cirka.Array.Unboxed as U

type Cells = Unique (U.UArray Double)

step :: Cells %1 -> Cells
step c0 = go c0 0
  where
    go c i
      | i >= 3 = c
      | otherwise =
          case U.read c i of
            (c1, Ur x) -> case U.read c1 (i + 1) of
              (c2, Ur y) -> go (U.write c2 i ((x + y) / 2)) (i + 1)

run :: Int -> Cells %1 -> Cells
run 0 c = c
run n c = run (n - 1) (step c)

main :: IO ()
main = do
  let c = run 10000 (U.fromListU [0, 10, 20, 30])
  print (map truncate (U.toList (freeze c)) :: [Int])
