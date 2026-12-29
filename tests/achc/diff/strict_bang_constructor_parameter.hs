{-# LANGUAGE BangPatterns #-}
-- BUG-0339: a bang binding of a constructor with a strict field evaluates
-- the field, also when the field is a parameter that is a thunk and
-- nothing uses the binding. `f` is called twice with other arguments (and
-- is too big to be inlined), so `x` is its parameter; the second call
-- passes `error "bad"`, and the program stops at `let !w = W x` after the
-- first two lines of that call, as GHC does. exit code 1
data W = W !(Maybe Int)

f :: String -> Maybe Int -> IO ()
f name x = do
  putStrLn ("start " ++ name)
  putStrLn (name ++ " " ++ show (length name))
  let !w = W x
  putStrLn ("done " ++ name)
  putStrLn (reverse name ++ " " ++ show (length (reverse name) + 1))

main :: IO ()
main = do
  f "one" (Just 1)
  f "two" (error "bad")
