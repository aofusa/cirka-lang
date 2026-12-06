-- | Ending the program (base's System.Exit). Output is flushed first.
module System.Exit (module System.Exit) where

import Cirka.Base
import Cirka.Prim

data ExitCode = ExitSuccess | ExitFailure Int
  deriving (Eq, Ord, Read, Show)

exitWith :: ExitCode -> IO a
exitWith ExitSuccess = primExit 0
exitWith (ExitFailure 0) =
  ioError (IOError Nothing InvalidArgument "Control.Exception.Base.exitWith" "ExitFailure 0" Nothing Nothing)
-- As GHC 9.4's exitHelper (05-runtime.md §7, BUG-0050): -127..-1 ends
-- the program by the signal -n (with 255 when the signal does not end
-- the process), and the runtime ends a code outside 0..255 with 255.
exitWith (ExitFailure n)
  | n < 0 && n >= (-127) = primExitSignal (negate n)
  | otherwise = primExit n

exitFailure :: IO a
exitFailure = exitWith (ExitFailure 1)

exitSuccess :: IO a
exitSuccess = exitWith ExitSuccess

die :: String -> IO a
die err = cirkaPutErr (err ++ "\n") >> exitFailure
