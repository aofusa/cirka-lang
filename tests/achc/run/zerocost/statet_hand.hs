-- statet.hs with the state passed by hand: the loop returns its result
-- and the final state, as a step of `StateT Int IO` does.
loop :: Int -> Int -> IO ((), Int)
loop i acc
  | i > 1000 = do
      print acc
      return ((), acc)
  | otherwise = do
      if i `mod` 100 == 0 then print acc else return ()
      let acc' = acc + i
      acc' `seq` loop (i + 1) acc'

main :: IO ()
main = do
  _ <- loop 0 0
  return ()
