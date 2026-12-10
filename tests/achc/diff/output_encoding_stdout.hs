-- An uncaught failure to encode a character on standard output (BUG-0062):
-- GHC's error after the characters before the surrogate. aCHC raises it as
-- a message of the runtime, which reports it itself, so the program keeps
-- no hook for it (`achc_uncaught_hook_only_when_raising`). The surrogate
-- is made by `chr` (BUG-0068).
import Data.Char (chr)

main :: IO ()
main = do
  putStrLn "before"
  putStr ("ef" ++ [chr 0xDFFF] ++ "gh")
  putStrLn "not reached"
