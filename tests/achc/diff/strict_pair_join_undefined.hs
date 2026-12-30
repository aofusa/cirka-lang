-- BUG-0344: the same loop over a pair with strict fields, where each step
-- builds the next pair in one of two branches and passes it on (a product
-- join, FEAT-1009). The second call passes a pair whose strict field is
-- `undefined`: the program prints the first result and stops there, as
-- GHC does. exit code 1
data P = P !Int !Int

loop :: P -> Int -> Int
loop p n = case p of
  P a b
    | n <= 0 -> a + b
    | otherwise ->
        let q = if even n then P (a + 1) b else P a (b + 1)
        in loop q (n - 1)

main :: IO ()
main = do
  print (loop (P 1 2) 3)
  print (loop (P 1 undefined) 3)
