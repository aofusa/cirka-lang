-- The result of `return x` is evaluated where it is used, not where the
-- action runs (BUG-0048, ADR-138): "after" comes before the failure.
main :: IO ()
main = do
  r <- return (undefined :: Int)
  putStrLn "after"
  print r
