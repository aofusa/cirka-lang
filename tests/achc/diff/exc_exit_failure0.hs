-- `exitWith (ExitFailure 0)` that nothing catches: GHC 9.4's
-- invalid-argument error, printed by the top-level handler; exit 1
-- (FEAT-0145). The program catches nothing (no unwinding).
import System.Exit

main :: IO ()
main = do
  putStrLn "before"
  exitWith (ExitFailure 0)
