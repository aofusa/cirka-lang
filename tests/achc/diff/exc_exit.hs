-- `exitWith` raises the exit code as an exception (FEAT-0145, GHC's
-- semantics): `try` catches it as an `ExitCode` or a `SomeException`,
-- `ExitFailure 0` is GHC 9.4's invalid-argument `IOError`, `die` writes
-- to stderr first, and `finally`'s finalizer runs before the top-level
-- handler ends the program with the code, printing nothing.
import Control.Exception
import System.Exit
import System.IO.Error

main :: IO ()
main = do
  r <- try (exitWith (ExitFailure 3))
  print (r :: Either ExitCode ())
  r2 <- try (exitSuccess >> return "no")
  print (r2 :: Either ExitCode String)
  r3 <- try (exitWith (ExitFailure 2))
  putStrLn (either (\e -> "some: " ++ show (e :: SomeException)) (const "no") r3)
  r4 <- try (exitWith (ExitFailure 0))
  putStrLn (either (\e -> "ioe: " ++ show (e :: IOException) ++ " | " ++ show (isUserError e) ++ " | " ++ ioeGetLocation e) (const "no") r4)
  r5 <- try (die "dying")
  print (r5 :: Either ExitCode ())
  r6 <- try exitFailure
  print (r6 :: Either ExitCode ())
  print (fromException (toException (ExitFailure 9)) :: Maybe ExitCode)
  print [ExitSuccess, ExitFailure 1, ExitFailure (-2)]
  print (read "ExitFailure 5" :: ExitCode, ExitSuccess < ExitFailure 1, compare (ExitFailure 2) (ExitFailure 1))
  displayExit <- try (exitWith (ExitFailure 7))
  putStrLn (either (\e -> displayException (e :: ExitCode)) (const "no") displayExit)
  (putStrLn "in finally" >> exitWith (ExitFailure 4)) `finally` putStrLn "finalizer"
  putStrLn "not reached"
