{-# LANGUAGE BangPatterns #-}
-- BUG-0339: a bang binding of a constructor evaluates it, and building it
-- evaluates its strict field, also when nothing uses the binding: `bad`
-- is a top-level value (a CAF) that fails, so the program stops at
-- `let !w = W bad` as GHC does. The field is a `Maybe` (not a box, which
-- unpacking would take apart with a `case`). exit code 1
data W = W !(Maybe Int)

bad :: Maybe Int
bad = error "bad field"

main :: IO ()
main = do
  putStrLn "line 1"
  let !w = W bad
  putStrLn "unreachable"
