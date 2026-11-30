-- opt-levels: 0 2
-- `exitWith (ExitFailure (-20))`: the signal 20 (SIGTSTP) would stop the
-- program instead of ending it, so it ends with 255, as with GHC 9.4
-- (BUG-0050, 05-runtime.md §7).
import System.Exit

main :: IO ()
main = do
  putStrLn "bye"
  exitWith (ExitFailure (-20))
