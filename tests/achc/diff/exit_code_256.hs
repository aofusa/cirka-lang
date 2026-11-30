-- opt-levels: 0 2
-- `exitWith (ExitFailure 256)` ends the program with 255, as with GHC 9.4
-- (its `exitHelper`; BUG-0050): an exit code outside 0..255 is 255
-- (05-runtime.md §7), not its low 8 bits (0, success). The output is
-- flushed first.
import System.Exit

main :: IO ()
main = do
  putStrLn "bye"
  exitWith (ExitFailure 256)
