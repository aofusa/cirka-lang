-- same-cost-as: statet_hand.hs
-- One layer of `StateT` over IO costs nothing (FEAT-0156): the loop that
-- keeps its accumulator in the state, through the mtl class methods, runs
-- and compiles like statet_hand.hs, which passes the state by hand.
import Control.Monad.State.Strict

loop :: Int -> StateT Int IO ()
loop i
  | i > 1000 = do
      acc <- get
      lift (print acc)
  | otherwise = do
      acc <- get
      when (i `mod` 100 == 0) (lift (print acc))
      put $! acc + i
      loop (i + 1)

main :: IO ()
main = evalStateT (loop 0) 0
