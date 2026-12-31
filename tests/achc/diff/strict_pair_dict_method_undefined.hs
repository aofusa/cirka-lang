-- BUG-0344: a pair with strict fields passed to a recursive class method
-- whose dictionary is known at compile time (the call is resolved to the
-- instance's method). The second call passes the thunk `q`, whose strict
-- field is `undefined`: the program prints the first result and stops
-- there, as GHC does. exit code 1
data P = P !Int !Int

class Total a where
  total :: a -> Int -> Int

instance Total P where
  total (P a b) n
    | n <= 0 = a + b
    | otherwise = total (P (a + b) b) (n - 1)

main :: IO ()
main = do
  print (total (P 1 2) 2)
  let q = P 3 undefined
  print (total q 1)
