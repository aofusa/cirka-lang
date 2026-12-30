-- BUG-0344: `seq` of a lazily bound constructor with a strict field
-- evaluates the field. `g` is also used as a value (passed to `map`, and
-- bound to `h`), and called through `h` with `error "bad"`: the program
-- prints the first two lines and stops at ``w `seq` 3``, as GHC does.
-- exit code 1
data W = W !(Maybe Int)

g :: Maybe Int -> Int
g p = let w = W p in w `seq` 3

main :: IO ()
main = do
  print (g (Just 1))
  print (sum (map g [Just 2, Nothing]))
  let h = g
  print (h (error "bad"))
