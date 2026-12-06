-- Precise exceptions in IO (FEAT-0145, ADR-134): the output of an action
-- comes before the failure of a value that only a later statement
-- demands, at every optimization level. Strictness analysis may not make
-- `report` strict in `n` across the effect (worker/wrapper would then
-- evaluate `undefined` at the call, before "before"; GHC's IO hack keeps
-- this order too). Nothing catches: the program ends with exit 1.
report :: Int -> IO ()
report n = do
  putStrLn "before"
  print (n + 1)

main :: IO ()
main = report undefined
