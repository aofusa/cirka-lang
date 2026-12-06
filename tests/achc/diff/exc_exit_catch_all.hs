-- A handler of `SomeException` catches `exitWith`, and `handle` an
-- `ExitCode` (FEAT-0145, GHC's semantics); the program goes on, and the
-- last `exitWith` nothing catches ends it with its code.
import Control.Exception
import System.Exit

main :: IO ()
main = do
  catch (exitWith (ExitFailure 5)) (\e -> putStrLn ("caught " ++ show (e :: SomeException)))
  handle (\e -> case e of
                  ExitFailure n -> putStrLn ("exit " ++ show n)
                  ExitSuccess -> putStrLn "success") exitSuccess
  putStrLn "still running"
  exitWith (ExitFailure 6)
