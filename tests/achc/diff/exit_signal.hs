-- opt-levels: 0 2
-- `exitWith (ExitFailure (-1))` ends the program by the signal 1
-- (SIGHUP) once the output is flushed, as with GHC 9.4 (its `exitHelper`;
-- BUG-0050, 05-runtime.md §7). The harness shows a signal as 128 + its
-- number, as the interpreter does.
import System.Exit

main :: IO ()
main = do
  putStrLn "bye"
  exitWith (ExitFailure (-1))
