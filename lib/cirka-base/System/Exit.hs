-- | Ending the program (base's System.Exit). `exitWith` raises the exit
-- code as an exception (FEAT-0145, 14-achc-advanced.md §2.2): `bracket`'s
-- releases and `finally`'s finalizers run first, a handler of
-- `SomeException` catches it, and the top-level handler ends the program
-- with the code (Cirka.Base's `cirkaUncaught`). Output is flushed first.
module System.Exit
  ( ExitCode(..)
  , exitWith
  , exitFailure
  , exitSuccess
  , die
  ) where

import Cirka.Base

-- | Raises the exit code; `ExitFailure 0` is GHC 9.4's invalid argument.
exitWith :: ExitCode -> IO a
exitWith (ExitFailure 0) =
  ioError (IOError Nothing InvalidArgument "exitWith" "ExitFailure 0" Nothing Nothing)
exitWith code = throwIO code

exitFailure :: IO a
exitFailure = exitWith (ExitFailure 1)

exitSuccess :: IO a
exitSuccess = exitWith ExitSuccess

-- | Writes the message and a newline to stderr (`hPutStrLn stderr`), then
-- `exitFailure`.
die :: String -> IO a
die err = cirkaStdPut 2 err 1 >> exitFailure
