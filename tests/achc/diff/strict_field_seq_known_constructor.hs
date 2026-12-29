-- BUG-0340: `seq` of a lazily bound constructor with a strict field
-- evaluates the field, also when it holds a variable that is a thunk.
-- `bad` is passed to `g` twice, so that it stays a variable where `g` is
-- inlined (as `x` does where `g` is not). The program prints the first
-- line and stops at ``w `seq` 3`` with `bad`, as GHC does. exit code 1
data W = W !(Maybe Int)

g :: Maybe Int -> Int
g x = let w = W x in w `seq` 3

main :: IO ()
main = do
  print (g (Just 1))
  let bad = error "bad" :: Maybe Int
  print (g bad + g bad)
