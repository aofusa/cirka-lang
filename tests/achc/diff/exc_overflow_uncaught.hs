-- An uncaught `Overflow` (FEAT-0147) ends the program as GHC's: the text
-- `arithmetic overflow` and exit code 1.
main :: IO ()
main = do
  let xs = [minBound, -1] :: [Int]
  putStrLn "dividing"
  print (head xs `div` last xs)
  putStrLn "not reached"
