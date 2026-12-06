-- The end of standard input in getLine, uncaught (FEAT-0145): GHC's
-- IOError of kind EOF on the handle <stdin>, printed after the output by
-- the top-level handler; exit 1. stdin is empty.
main :: IO ()
main = do
  putStrLn "before"
  s <- getLine
  putStrLn s
