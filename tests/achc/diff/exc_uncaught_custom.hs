-- An uncaught exception of the program's own type whose `show` and
-- `displayException` differ (FEAT-0145): GHC 9.4's top-level handler
-- prints `showsPrec 0 e ""` after what was written to stdout; exit code 1
import Control.Exception

data AppError = AppError Int String

instance Show AppError where
  showsPrec d (AppError c r) =
    showParen (d > 10) $ showString "AppError " . showsPrec 11 c . showChar ' ' . showsPrec 11 r

instance Exception AppError where
  displayException (AppError c r) = "application error " ++ show c ++ ": " ++ r

check :: Int -> IO Int
check n
  | n > 2 = throwIO (AppError (negate n) "disk full")
  | otherwise = return (n * 10)

main :: IO ()
main = do
  putStrLn "starting"
  putStrLn (displayException (AppError 7 "example"))
  putStrLn (showsPrec 11 (AppError 7 "x") "")
  mapM_ (\n -> check n >>= print) [1, 2, 3, 4]
  putStrLn "not reached"
