-- same-cost-as: io_after_effect_hand.hs
-- The effect barrier (FEAT-0145, ADR-134) does not cost an IO loop its
-- unboxed accumulator: `acc` is demanded only after the `print` of every
-- hundredth step, yet the loop runs as the one with bang patterns.
loop :: Int -> Int -> IO ()
loop i acc
  | i > 1000 = print acc
  | otherwise = do
      if i `mod` 100 == 0 then print acc else return ()
      loop (i + 1) (acc + i)

main :: IO ()
main = loop 0 0
