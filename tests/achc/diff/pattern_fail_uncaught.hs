-- A failed match nothing catches (BUG-0005): GHC prints its text, which
-- ends with a newline, after the program name and another newline.
f :: Int -> Int
f 0 = 1

main :: IO ()
main = do
  putStrLn "before"
  print (f 2)
