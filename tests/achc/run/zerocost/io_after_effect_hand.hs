{-# LANGUAGE BangPatterns #-}
-- The hand-written strict loop of io_after_effect.hs.
loop :: Int -> Int -> IO ()
loop !i !acc
  | i > 1000 = print acc
  | otherwise = do
      if i `mod` 100 == 0 then print acc else return ()
      loop (i + 1) (acc + i)

main :: IO ()
main = loop 0 0
