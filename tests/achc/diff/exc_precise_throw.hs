-- ioError, throwIO and fail are precise (FEAT-0145, ADR-134): an argument
-- used only after them is not evaluated before them, so their IOException
-- wins over the argument's failure, and the output before them is kept.
import Control.Exception
import System.IO.Error

viaIoError :: Int -> IO Int
viaIoError x = do
  _ <- ioError (userError "ioError first")
  return (x + 1)

viaThrowIO :: Int -> IO Int
viaThrowIO x = throwIO (userError "throwIO first") >> return (x * 2)

viaFail :: Int -> IO Int
viaFail x = fail "fail first" >> return (x - 1)

viaLoop :: Int -> Int -> IO Int
viaLoop acc n
  | n == 0 = ioError (userError ("loop " ++ show n)) >> return acc
  | otherwise = viaLoop (acc + n) (n - 1)

viaPrint :: Int -> IO ()
viaPrint x = do
  putStrLn "printing"
  _ <- ioError (userError "before the print")
  print x

report :: IO Int -> IO ()
report act = do
  r <- try act
  case r of
    Left e -> putStrLn ("IOException: " ++ show (e :: IOException))
    Right v -> print v

main :: IO ()
main = do
  report (viaIoError undefined)
  report (viaThrowIO undefined)
  report (viaFail undefined)
  report (viaLoop undefined 3)
  report (viaPrint undefined >> return 0)
  r <- try (report (evaluate (undefined :: Int)))
  either (\(ErrorCall s) -> putStrLn ("ErrorCall: " ++ s)) return r
