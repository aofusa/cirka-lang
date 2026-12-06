-- Runtime failures caught as GHC's exception types, with GHC's texts
-- (FEAT-0145, 14-achc-advanced.md §2.2): division by zero, a zero
-- denominator, record selector, construction and update failures, a
-- missing method, pattern match failures and error calls. The texts that
-- start with a source location are shown from after the location.
import Control.Exception
import Data.Ratio

data R = R { fa :: Int } | S { fb :: Int } deriving Show

class C a where
  op :: a -> Int

instance C Bool

partial :: Int -> Int
partial 0 = 1

afterLocation :: String -> String
afterLocation = dropWhile (== ' ') . reverse . takeWhile (/= ':') . reverse

main :: IO ()
main = do
  r1 <- try (evaluate (7 `div` (0 :: Int)))
  either (\e -> putStrLn ("ArithException: " ++ show (e :: ArithException))) print r1
  r2 <- try (evaluate (7 `mod` (0 :: Int)))
  either (\e -> putStrLn ("ArithException: " ++ show (e :: ArithException))) print r2
  r3 <- try (evaluate (numerator (1 % (0 :: Int))))
  either (\e -> putStrLn ("ArithException: " ++ show (e :: ArithException))) print r3
  r4 <- try (evaluate (fa (S 1)))
  either (\(RecSelError s) -> putStrLn ("RecSelError: " ++ s)) print r4
  r5 <- try (evaluate (fa (R {})))
  either (\(RecConError s) -> putStrLn ("RecConError: " ++ show (afterLocation s))) print r5
  r6 <- try (evaluate (op True))
  either (\(NoMethodError s) -> putStrLn ("NoMethodError: " ++ show (afterLocation s))) print r6
  r7 <- try (evaluate (partial 5))
  either (\(PatternMatchFail _) -> putStrLn "PatternMatchFail") print r7
  r8 <- try (evaluate (case (Nothing :: Maybe Int) of Just y -> y))
  either (\(PatternMatchFail _) -> putStrLn "PatternMatchFail (case)") print r8
  r9 <- try (evaluate (fb ((S 2) { fa = 3 })))
  either (\(PatternMatchFail s) -> putStrLn ("PatternMatchFail: " ++ show (afterLocation s))) print r9
  r10 <- try (evaluate (head ([] :: [Int])))
  either (\(ErrorCall s) -> putStrLn ("ErrorCall: " ++ s)) print r10
  r11 <- try (evaluate (error "plain" :: Int))
  either (\(ErrorCall s) -> putStrLn ("ErrorCall: " ++ s)) print r11
  r12 <- try (evaluate (errorWithoutStackTrace "no stack" :: Int))
  either (\(ErrorCall s) -> putStrLn ("ErrorCall: " ++ s)) print r12
  r13 <- try (evaluate (undefined :: Int))
  either (\(ErrorCall s) -> putStrLn ("ErrorCall: " ++ s)) print r13
  r14 <- try (evaluate (7 `quot` (0 :: Int)))
  either (\e -> putStrLn ("SomeException: " ++ show (e :: SomeException))) print r14
  r15 <- try (evaluate (errorWithoutStackTrace "shown whole" :: Int))
  either (\e -> putStrLn ("SomeException: " ++ show (e :: SomeException))) print r15
  r16 <- try (try (evaluate (7 `div` (0 :: Int)))
                >>= either (\e -> putStrLn ("ErrorCall? " ++ show (e :: ErrorCall))) print)
  either (\e -> putStrLn ("not an ErrorCall: " ++ show (e :: ArithException))) return r16
