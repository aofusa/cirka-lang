-- BUG-0344: a loop over a pair with strict fields, which worker/wrapper
-- unboxes. The simplifier takes a worker's parameter for evaluated only
-- when every call passes it evaluated; the second call passes the thunk
-- `q`, whose strict field is `undefined`, so the loop still evaluates it.
-- The program prints the first result and stops at the second call, as
-- GHC does. exit code 1
data P = P !Int !Int

loop :: P -> Int -> Int
loop (P a b) n
  | n <= 0 = a + b
  | otherwise = loop (P (a + 1) b) (n - 1)

main :: IO ()
main = do
  print (loop (P 1 2) 3)
  let q = P 1 undefined
  print (loop q 3)
