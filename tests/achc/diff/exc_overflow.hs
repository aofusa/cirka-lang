-- GHC's `Overflow` (FEAT-0147): `minBound` divided by -1 with `div` and
-- `quot` (the remainder is 0, also as the second component of `quotRem`
-- and `divMod`), and a shift by a negative amount (GHC 9), for `Int`, the
-- sized types, `Word` and `Integer`. `shift` by a negative amount shifts
-- the other way, and `testBit` of `Integer` at a negative index is the
-- sign.
import Control.Exception
import Data.Bits
import Data.Int
import Data.Word

probe :: Show a => String -> a -> IO ()
probe name x = do
  r <- try (evaluate x)
  case r of
    Left e -> putStrLn (name ++ ": " ++ show (e :: ArithException))
    Right v -> putStrLn (name ++ " = " ++ show v)

-- The divisor is not a constant.
minus1 :: Num a => Int -> a
minus1 n = fromIntegral (negate n)
{-# NOINLINE minus1 #-}

main :: IO ()
main = do
  let m = minus1 1 :: Int
  probe "quot Int" (minBound `quot` m)
  probe "div Int" (minBound `div` m)
  probe "rem Int" (minBound `rem` m)
  probe "mod Int" (minBound `mod` m)
  probe "fst quotRem" (fst (quotRem minBound m))
  probe "snd quotRem" (snd (quotRem minBound m))
  probe "snd divMod" (snd (divMod minBound m))
  probe "quot 7" (7 `quot` m)
  probe "div -7" ((-7) `div` m)
  probe "quot max" (maxBound `quot` m)
  probe "div Int8" ((minBound :: Int8) `div` minus1 1)
  probe "quot Int8" ((minBound :: Int8) `quot` minus1 1)
  probe "rem Int8" ((minBound :: Int8) `rem` minus1 1)
  probe "quot Int8 ok" ((-127 :: Int8) `quot` minus1 1)
  probe "div Int16" ((minBound :: Int16) `div` minus1 1)
  probe "mod Int16" ((minBound :: Int16) `mod` minus1 1)
  probe "quot Int32" ((minBound :: Int32) `quot` minus1 1)
  probe "div Int64" ((minBound :: Int64) `div` minus1 1)
  probe "quot Word8" ((200 :: Word8) `quot` 7)
  probe "div Word16" ((60000 :: Word16) `div` 7)
  probe "mod Word32" ((4000000000 :: Word32) `mod` 7)
  probe "div zero" ((minBound :: Int) `div` (m + 1))
  probe "quot Integer" (toInteger (minBound :: Int) `quot` toInteger m)
  probe "shiftL Int" (1 `shiftL` m :: Int)
  probe "shiftR Int" (8 `shiftR` m :: Int)
  probe "shiftL Word" (1 `shiftL` m :: Word)
  probe "shiftR Word" (8 `shiftR` m :: Word)
  probe "shiftL Int8" (1 `shiftL` m :: Int8)
  probe "shiftR Word8" (8 `shiftR` m :: Word8)
  probe "shiftR Int64" (8 `shiftR` m :: Int64)
  probe "shiftL Integer" (1 `shiftL` m :: Integer)
  probe "shiftR Integer" (8 `shiftR` m :: Integer)
  probe "shift Int" (8 `shift` m :: Int)
  probe "shift Word8" (8 `shift` m :: Word8)
  probe "shift Integer" (8 `shift` m :: Integer)
  probe "bit Int" (bit m :: Int)
  probe "testBit Int" (testBit (5 :: Int) m)
  probe "testBit Int8" (testBit (5 :: Int8) m)
  probe "testBit Word" (testBit (5 :: Word) m)
  probe "testBit Integer" (testBit (5 :: Integer) m, testBit (-5 :: Integer) m)
  probe "unsafeShiftL Int" (1 `unsafeShiftL` 3 :: Int)
  probe "shiftL 64" (1 `shiftL` 64 :: Int, (-8) `shiftR` 64 :: Int, 8 `shiftR` 64 :: Word)
  r <- try (evaluate (minBound `div` m))
  case r of
    Left Overflow -> putStrLn "caught Overflow"
    Left e -> putStrLn ("other: " ++ show e)
    Right v -> print (v :: Int)
