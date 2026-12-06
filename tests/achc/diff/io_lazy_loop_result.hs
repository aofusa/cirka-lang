-- A loop returning its accumulator does not evaluate it (BUG-0048): `count`
-- is not strict in `acc`, so "done" comes before the failure.
count :: Int -> Int -> IO Int
count 0 acc = return acc
count n acc = count (n - 1) acc

main :: IO ()
main = do
  n <- count 4 (error "acc")
  putStrLn "done"
  print n
