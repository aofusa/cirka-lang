-- `bracket`'s release runs before an `exitWith` in its body ends the
-- program with the code (FEAT-0145: the exit code is an exception).
import Control.Exception
import System.Exit

main :: IO ()
main = do
  bracket (putStrLn "acquire" >> return 5) (\_ -> putStrLn "release") (\n -> exitWith (ExitFailure n))
  putStrLn "not reached"
