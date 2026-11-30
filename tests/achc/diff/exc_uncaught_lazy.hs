-- opt-levels: 0 2
-- An uncaught exception whose value is not evaluated where it is raised
-- (FEAT-0145): `throwIO` of an element of a list, at an index known only
-- at run time. The top-level handler gets the value unevaluated and
-- evaluates it to show it; exit code 1.
import Control.Exception
import System.Environment

data E = E Int deriving Show

instance Exception E

main :: IO ()
main = do
  n <- fmap length getArgs
  let errs = [toException (E 1), toException (E 2)]
  putStrLn "start"
  throwIO (errs !! (n + 1))
