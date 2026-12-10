{-# LANGUAGE NoImplicitPrelude #-}
-- | The entities of the aCHC Prelude (docs/design/09-libraries.md §1): the
-- Haskell 2010 Prelude with GHC's class hierarchy (Functor / Applicative /
-- Monad / MonadFail, Semigroup / Monoid, Foldable / Traversable).
-- `Prelude` re-exports GHC's selection of them; `Data.*` modules others.
--
-- `Integer` has any size (FEAT-0114). Internal helpers are named
-- `cirka...`.
module Cirka.Base
  ( module Cirka.Base
  , Int, Char, Double, IO, Bool(..)
  ) where

import Cirka.Prim

infixr 9 .
infixl 9 !!
infixr 8 ^, ^^, **
infixl 7 *, /, `quot`, `rem`, `div`, `mod`, :%
infixl 6 +, -
infixr 6 <>
infixr 5 ++
infix 4 ==, /=, <, <=, >, >=, `elem`, `notElem`
infixl 4 <$>, <$, <*>, *>, <*
infixl 3 <|>
infixr 3 &&
infixr 2 ||
infixl 1 >>=, >>
infixr 1 =<<
infixr 0 $, $!, `seq`

type String = [Char]
type Rational = Ratio Integer

-- | Integers of any size. `IS` holds the values that fit in an `Int`, `IP`
-- the others (a runtime big integer): the representation is canonical.
data Integer = IS !Int | IP !BigNat

-- | Single precision: a `Double` rounded to single precision after every
-- operation (exact for + - * / and sqrt).
newtype Float = CirkaFloat Double

-- | Unsigned 64-bit words, stored as the bit pattern of an `Int`.
newtype Word = CirkaWord Int
type ShowS = String -> String
type ReadS a = String -> [(a, String)]
type FilePath = String

data Maybe a = Nothing | Just a
  deriving (Eq, Ord, Show, Read)

data Either a b = Left a | Right b
  deriving (Eq, Ord, Show, Read)

data Ordering = LT | EQ | GT
  deriving (Eq, Ord, Show, Read, Enum, Bounded)

data Ratio a = !a :% !a

-- ---- basic functions ----

id :: a -> a
id x = x

const :: a -> b -> a
const x _ = x

(.) :: (b -> c) -> (a -> b) -> a -> c
(f . g) x = f (g x)

flip :: (a -> b -> c) -> b -> a -> c
flip f x y = f y x

($) :: (a -> b) -> a -> b
f $ x = f x

seq :: a -> b -> b
seq = primSeq

($!) :: (a -> b) -> a -> b
f $! x = x `seq` f x

until :: (a -> Bool) -> (a -> a) -> a -> a
until p f x = if p x then x else until p f (f x)

asTypeOf :: a -> a -> a
asTypeOf = const

error :: [Char] -> a
error = primError

-- | `error` called at a source location (the compiler rewrites calls of
-- `error` to this): the message gets GHC's call stack line.
cirkaErrorCalledAt :: [Char] -> [Char] -> a
cirkaErrorCalledAt site msg =
  primError (msg ++ "\nCallStack (from HasCallStack):\n  " ++ site)

cirkaUndefinedAt :: [Char] -> a
cirkaUndefinedAt site =
  primError ("Prelude.undefined\nCallStack (from HasCallStack):\n  " ++ site)

errorWithoutStackTrace :: [Char] -> a
errorWithoutStackTrace = primError

undefined :: a
undefined = error "Prelude.undefined"

-- ---- Bool ----

(&&) :: Bool -> Bool -> Bool
True && x = x
False && _ = False

(||) :: Bool -> Bool -> Bool
True || _ = True
False || x = x

not :: Bool -> Bool
not True = False
not False = True

otherwise :: Bool
otherwise = True

bool :: a -> a -> Bool -> a
bool f _ False = f
bool _ t True = t

-- ---- Eq and Ord ----

class Eq a where
  (==), (/=) :: a -> a -> Bool
  x /= y = not (x == y)
  x == y = not (x /= y)

class Eq a => Ord a where
  compare :: a -> a -> Ordering
  (<), (<=), (>), (>=) :: a -> a -> Bool
  max, min :: a -> a -> a
  compare x y = if x == y then EQ else if x <= y then LT else GT
  x < y = case compare x y of { LT -> True; _ -> False }
  x <= y = case compare x y of { GT -> False; _ -> True }
  x > y = case compare x y of { GT -> True; _ -> False }
  x >= y = case compare x y of { LT -> False; _ -> True }
  max x y = if x <= y then y else x
  min x y = if x <= y then x else y

comparing :: Ord b => (a -> b) -> a -> a -> Ordering
comparing f x y = compare (f x) (f y)

instance Eq Bool where
  True == True = True
  False == False = True
  _ == _ = False

instance Ord Bool where
  compare False True = LT
  compare True False = GT
  compare _ _ = EQ

instance Eq () where
  _ == _ = True

instance Ord () where
  compare _ _ = EQ

instance Eq Int where
  (==) = primIntEq
  (/=) = primIntNe

instance Ord Int where
  compare x y = if primIntLt x y then LT else if primIntEq x y then EQ else GT
  (<) = primIntLt
  (<=) = primIntLe
  (>) = primIntGt
  (>=) = primIntGe
  max x y = if primIntLe x y then y else x
  min x y = if primIntLe x y then x else y

instance Eq Char where
  c == d = primIntEq (primCharOrd c) (primCharOrd d)
  c /= d = primIntNe (primCharOrd c) (primCharOrd d)

instance Ord Char where
  compare c d = compare (primCharOrd c) (primCharOrd d)
  c < d = primIntLt (primCharOrd c) (primCharOrd d)
  c <= d = primIntLe (primCharOrd c) (primCharOrd d)
  c > d = primIntGt (primCharOrd c) (primCharOrd d)
  c >= d = primIntGe (primCharOrd c) (primCharOrd d)

instance Eq Double where
  (==) = primDoubleEq

instance Ord Double where
  compare x y = if primDoubleLt x y then LT else if primDoubleEq x y then EQ else GT
  (<) = primDoubleLt
  (<=) = primDoubleLe
  x > y = primDoubleLt y x
  x >= y = primDoubleLe y x

instance Eq a => Eq [a] where
  [] == [] = True
  (x:xs) == (y:ys) = x == y && xs == ys
  _ == _ = False

instance Ord a => Ord [a] where
  compare [] [] = EQ
  compare [] (_:_) = LT
  compare (_:_) [] = GT
  compare (x:xs) (y:ys) = case compare x y of
    EQ -> compare xs ys
    other -> other

instance (Eq a, Eq b) => Eq (a, b) where
  (a, b) == (c, d) = a == c && b == d

instance (Ord a, Ord b) => Ord (a, b) where
  compare (a, b) (c, d) = case compare a c of
    EQ -> compare b d
    other -> other

instance (Eq a, Eq b, Eq c) => Eq (a, b, c) where
  (a, b, c) == (d, e, f) = a == d && b == e && c == f

instance (Ord a, Ord b, Ord c) => Ord (a, b, c) where
  compare (a, b, c) (d, e, f) = case compare a d of
    EQ -> case compare b e of
      EQ -> compare c f
      other -> other
    other -> other

instance (Eq a, Eq b, Eq c, Eq d) => Eq (a, b, c, d) where
  (a, b, c, d) == (e, f, g, h) = a == e && b == f && c == g && d == h

instance (Ord a, Ord b, Ord c, Ord d) => Ord (a, b, c, d) where
  compare (a, b, c, d) (e, f, g, h) = compare (a, (b, c, d)) (e, (f, g, h))

instance (Eq a, Eq b, Eq c, Eq d, Eq e) => Eq (a, b, c, d, e) where
  (a, b, c, d, e) == (a', b', c', d', e') = (a, (b, c, d, e)) == (a', (b', c', d', e'))

instance (Ord a, Ord b, Ord c, Ord d, Ord e) => Ord (a, b, c, d, e) where
  compare (a, b, c, d, e) (a', b', c', d', e') = compare (a, (b, c, d, e)) (a', (b', c', d', e'))

instance (Eq a, Eq b, Eq c, Eq d, Eq e, Eq f) => Eq (a, b, c, d, e, f) where
  (a, b, c, d, e, f) == (a', b', c', d', e', f') = (a, (b, c, d, e, f)) == (a', (b', c', d', e', f'))

instance (Ord a, Ord b, Ord c, Ord d, Ord e, Ord f) => Ord (a, b, c, d, e, f) where
  compare (a, b, c, d, e, f) (a', b', c', d', e', f') = compare (a, (b, c, d, e, f)) (a', (b', c', d', e', f'))

instance (Eq a, Eq b, Eq c, Eq d, Eq e, Eq f, Eq g) => Eq (a, b, c, d, e, f, g) where
  (a, b, c, d, e, f, g) == (a', b', c', d', e', f', g') = (a, (b, c, d, e, f, g)) == (a', (b', c', d', e', f', g'))

instance (Ord a, Ord b, Ord c, Ord d, Ord e, Ord f, Ord g) => Ord (a, b, c, d, e, f, g) where
  compare (a, b, c, d, e, f, g) (a', b', c', d', e', f', g') = compare (a, (b, c, d, e, f, g)) (a', (b', c', d', e', f', g'))

-- ---- Enum and Bounded ----

class Enum a where
  succ, pred :: a -> a
  toEnum :: Int -> a
  fromEnum :: a -> Int
  enumFrom :: a -> [a]
  enumFromThen :: a -> a -> [a]
  enumFromTo :: a -> a -> [a]
  enumFromThenTo :: a -> a -> a -> [a]
  succ x = toEnum (fromEnum x + 1)
  pred x = toEnum (fromEnum x - 1)
  enumFrom x = map toEnum (cirkaIntFrom (fromEnum x))
  enumFromThen x y = map toEnum (cirkaIntFromThen (fromEnum x) (fromEnum y))
  enumFromTo x y = map toEnum (cirkaIntFromTo (fromEnum x) (fromEnum y))
  enumFromThenTo x y z = map toEnum (cirkaIntFromThenTo (fromEnum x) (fromEnum y) (fromEnum z))

class Bounded a where
  minBound, maxBound :: a

cirkaIntFrom :: Int -> [Int]
cirkaIntFrom n = n : cirkaIntFrom (primIntAdd n 1)

cirkaIntFromThen :: Int -> Int -> [Int]
cirkaIntFromThen a b = a : cirkaIntFromThen b (primIntSub (primIntAdd b b) a)

cirkaIntFromTo :: Int -> Int -> [Int]
cirkaIntFromTo a b = if primIntGt a b then [] else a : cirkaIntFromTo (primIntAdd a 1) b

cirkaIntFromThenTo :: Int -> Int -> Int -> [Int]
cirkaIntFromThenTo a b c
  | primIntGe b a = if primIntGt a c then [] else a : cirkaIntFromThenTo b (primIntSub (primIntAdd b b) a) c
  | otherwise = if primIntLt a c then [] else a : cirkaIntFromThenTo b (primIntSub (primIntAdd b b) a) c

instance Enum Int where
  succ x = x + 1
  pred x = x - 1
  toEnum x = x
  fromEnum x = x
  enumFrom = cirkaIntFrom
  enumFromThen = cirkaIntFromThen
  enumFromTo = cirkaIntFromTo
  enumFromThenTo = cirkaIntFromThenTo

instance Bounded Int where
  minBound = negate 9223372036854775807 - 1
  maxBound = 9223372036854775807

instance Enum Char where
  toEnum = primCharChr
  fromEnum = primCharOrd
  enumFrom c = enumFromTo c (primCharChr 1114111)

instance Bounded Char where
  minBound = primCharChr 0
  maxBound = primCharChr 1114111

instance Enum Bool where
  toEnum 0 = False
  toEnum 1 = True
  toEnum _ = error "Prelude.Enum.Bool.toEnum: bad argument"
  fromEnum False = 0
  fromEnum True = 1
  enumFrom x = enumFromTo x True
  enumFromThen x y = enumFromThenTo x y (if fromEnum y >= fromEnum x then True else False)

instance Bounded Bool where
  minBound = False
  maxBound = True

instance Enum () where
  toEnum _ = ()
  fromEnum _ = 0
  enumFrom _ = [()]
  enumFromThen _ _ = repeat ()

instance Bounded () where
  minBound = ()
  maxBound = ()

instance (Bounded a, Bounded b) => Bounded (a, b) where
  minBound = (minBound, minBound)
  maxBound = (maxBound, maxBound)

instance Enum Double where
  succ x = x + 1
  pred x = x - 1
  toEnum = primIntToDouble
  fromEnum = primDoubleToInt
  enumFrom = cirkaNumEnumFrom
  enumFromThen = cirkaNumEnumFromThen
  enumFromTo = cirkaNumEnumFromTo
  enumFromThenTo = cirkaNumEnumFromThenTo

-- | GHC's numericEnumFrom family: the k-th element is `x + k * step`
-- (not repeated addition), so rounding errors do not accumulate.
cirkaNumEnumFrom :: Fractional a => a -> [a]
cirkaNumEnumFrom x = go 0
  where go k = (x + k) : go (k + 1)

cirkaNumEnumFromThen :: Fractional a => a -> a -> [a]
cirkaNumEnumFromThen x y = go 0
  where
    step = y - x
    go k = (x + k * step) : go (k + 1)

cirkaNumEnumFromTo :: (Ord a, Fractional a) => a -> a -> [a]
cirkaNumEnumFromTo x lim = takeWhile (<= lim + 1 / 2) (cirkaNumEnumFrom x)

cirkaNumEnumFromThenTo :: (Ord a, Fractional a) => a -> a -> a -> [a]
cirkaNumEnumFromThenTo x y lim
  | y >= x = takeWhile (<= lim + mid) (cirkaNumEnumFromThen x y)
  | otherwise = takeWhile (>= lim + mid) (cirkaNumEnumFromThen x y)
  where mid = (y - x) / 2

-- ---- numbers ----

class Num a where
  (+), (-), (*) :: a -> a -> a
  negate, abs, signum :: a -> a
  fromInteger :: Integer -> a
  x - y = x + negate y
  negate x = fromInteger 0 - x

class (Num a, Ord a) => Real a where
  toRational :: a -> Rational

class (Real a, Enum a) => Integral a where
  quot, rem, div, mod :: a -> a -> a
  quotRem, divMod :: a -> a -> (a, a)
  toInteger :: a -> Integer
  n `quot` d = fst (quotRem n d)
  n `rem` d = snd (quotRem n d)
  n `div` d = fst (divMod n d)
  n `mod` d = snd (divMod n d)
  divMod n d = if signum r == negate (signum d) then (q - 1, r + d) else qr
    where qr = quotRem n d
          q = fst qr
          r = snd qr

class Num a => Fractional a where
  (/) :: a -> a -> a
  recip :: a -> a
  fromRational :: Rational -> a
  recip x = 1 / x
  x / y = x * recip y

class Fractional a => Floating a where
  pi :: a
  exp, log, sqrt :: a -> a
  (**), logBase :: a -> a -> a
  sin, cos, tan, asin, acos, atan :: a -> a
  sinh, cosh, tanh, asinh, acosh, atanh :: a -> a
  x ** y = exp (log x * y)
  logBase x y = log y / log x
  sqrt x = x ** 0.5
  tan x = sin x / cos x
  tanh x = sinh x / cosh x
  asinh x = log (x + sqrt (x * x + 1))
  acosh x = log (x + sqrt (x * x - 1))
  atanh x = (log (1 + x) - log (1 - x)) / 2

class (Real a, Fractional a) => RealFrac a where
  properFraction :: Integral b => a -> (b, a)
  truncate, round, ceiling, floor :: Integral b => a -> b
  truncate x = fst (properFraction x)
  round x =
    let nr = properFraction x
        n = fst nr
        r = snd nr
        m = if r < 0 then n - 1 else n + 1
    in case signum (abs r - 0.5) of
         -1 -> n
         0 -> if even n then n else m
         1 -> m
         _ -> error "round default defn: Bad value"
  ceiling x = let nr = properFraction x in if snd nr > 0 then fst nr + 1 else fst nr
  floor x = let nr = properFraction x in if snd nr < 0 then fst nr - 1 else fst nr

class (RealFrac a, Floating a) => RealFloat a where
  floatRadix :: a -> Integer
  floatDigits :: a -> Int
  floatRange :: a -> (Int, Int)
  decodeFloat :: a -> (Integer, Int)
  encodeFloat :: Integer -> Int -> a
  exponent :: a -> Int
  significand :: a -> a
  scaleFloat :: Int -> a -> a
  isNaN, isInfinite, isDenormalized, isNegativeZero, isIEEE :: a -> Bool
  atan2 :: a -> a -> a
  floatRadix _ = 2
  exponent x = case decodeFloat x of
    (m, n) -> if m == 0 then 0 else n + floatDigits x
  significand x = case decodeFloat x of
    (m, _) -> encodeFloat m (negate (floatDigits x))
  -- The exponent is clamped like GHC's (beyond the range the result is
  -- 0 or infinite anyway).
  scaleFloat k x = if k == 0 || x == 0 || isNaN x || isInfinite x then x else
    case decodeFloat x of
      (m, n) -> case floatRange x of
        (lo, hi) ->
          let b = hi - lo + 4 * floatDigits x
          in encodeFloat m (n + max (negate b) (min b k))
  atan2 y x
    | x > 0 = atan (y / x)
    | x == 0 && y > 0 = pi / 2
    | x < 0 && y > 0 = pi + atan (y / x)
    | (x <= 0 && y < 0) || (x < 0 && isNegativeZero y) || (isNegativeZero x && isNegativeZero y) =
        negate (atan2 (negate y) x)
    | y == 0 && (x < 0 || isNegativeZero x) = pi
    | x == 0 && y == 0 = y
    | otherwise = x + y

instance Num Int where
  (+) = primIntAdd
  (-) = primIntSub
  (*) = primIntMul
  negate = primIntNeg
  abs x = if primIntLt x 0 then primIntNeg x else x
  signum x = if primIntLt x 0 then negate 1 else if primIntEq x 0 then 0 else 1
  fromInteger = cirkaIntegerToInt

instance Real Int where
  toRational x = IS x :% 1

-- `minBound` divided by -1 is GHC's `Overflow` (FEAT-0147); the remainder
-- is 0. A constant divisor folds the test.
instance Integral Int where
  quot x y = cirkaQuotIn cirkaMinInt x y
  rem = primIntRem
  div x y = cirkaDivIn cirkaMinInt x y
  mod x y =
    let r = primIntRem x y
    in if (r < 0 && y > 0) || (r > 0 && y < 0) then r + y else r
  quotRem x y = (quot x y, primIntRem x y)
  divMod x y = (div x y, mod x y)
  toInteger = IS

-- | `quot` and `div` of a signed integer type whose least value is `lo`
-- (`Int`, and `Int8` .. `Int32` in an `Int`): `lo` divided by -1 is GHC's
-- `Overflow` (FEAT-0147).
cirkaQuotIn, cirkaDivIn :: Int -> Int -> Int -> Int
cirkaQuotIn lo x y = if primIntEq y (primIntNeg 1) then cirkaNegateIn lo x else primIntQuot x y
cirkaDivIn lo x y = if primIntEq y (primIntNeg 1) then cirkaNegateIn lo x else cirkaDivInt x y

-- | `x` divided by -1 in a type whose least value is `lo`.
cirkaNegateIn :: Int -> Int -> Int
cirkaNegateIn lo x = if primIntEq x lo then cirkaOverflow () else primIntNeg x

-- | Division rounding toward negative infinity, by a divisor other than -1.
cirkaDivInt :: Int -> Int -> Int
cirkaDivInt x y =
  let q = primIntQuot x y
      r = primIntRem x y
  in if (r < 0 && y > 0) || (r > 0 && y < 0) then q - 1 else q

instance Num Double where
  (+) = primDoubleAdd
  (-) = primDoubleSub
  (*) = primDoubleMul
  negate = primDoubleNeg
  abs x = if x < 0 then negate x else x
  signum x = if x < 0 then negate 1 else if x > 0 then 1 else x
  fromInteger = cirkaIntegerToDouble

instance Real Double where
  toRational x = cirkaDoubleToRational x

instance Fractional Double where
  (/) = primDoubleDiv
  recip x = 1 / x
  fromRational (n :% d) = cirkaRationalToDouble n d

instance Floating Double where
  pi = 3.141592653589793
  exp = primDoubleExp
  log = primDoubleLog
  sqrt = primDoubleSqrt
  x ** y = primDoublePow x y
  sin = primDoubleSin
  cos = primDoubleCos
  tan = primDoubleTan
  asin = primDoubleAsin
  acos = primDoubleAcos
  atan = primDoubleAtan
  sinh = primDoubleSinh
  cosh = primDoubleCosh
  tanh = primDoubleTanh

instance RealFrac Double where
  properFraction x =
    let n = cirkaDoubleTruncate x
    in (fromInteger n, x - cirkaIntegerToDouble n)
  truncate x = fromInteger (cirkaDoubleTruncate x)

instance RealFloat Double where
  floatDigits _ = 53
  floatRange _ = (negate 1021, 1024)
  decodeFloat = cirkaDecodeDouble
  encodeFloat m e = cirkaEncodeDouble m e
  isNaN x = not (primDoubleEq x x)
  isInfinite x = x == 1 / 0 || x == negate 1 / 0
  isDenormalized x = x /= 0 && abs x < 2.2250738585072014e-308
  isNegativeZero x = x == 0 && primIntLt (primDoubleBits x) 0
  isIEEE _ = True
  atan2 = primDoubleAtan2

-- ---- Integer (FEAT-0114) ----

cirkaIntegerLit :: Int -> Integer
cirkaIntegerLit = IS

-- | A literal beyond `Int` (decimal digits).
cirkaIntegerLitBig :: [Char] -> Integer
cirkaIntegerLitBig ('-' : s) = cirkaBigToInteger (primBigRead s 1)
cirkaIntegerLitBig s = cirkaBigToInteger (primBigRead s 0)

cirkaBig :: Integer -> BigNat
cirkaBig (IS i) = primBigFromInt i
cirkaBig (IP b) = b

cirkaBigToInteger :: BigNat -> Integer
cirkaBigToInteger b = if primBigFitsInt b then IS (primBigToInt b) else IP b

-- | 0 add, 1 sub, 2 mul, 3 quot, 4 rem on big integers.
cirkaBigOp :: Int -> Integer -> Integer -> Integer
cirkaBigOp op x y = cirkaBigToInteger (primBigOp op (cirkaBig x) (cirkaBig y))

cirkaMinInt :: Int
cirkaMinInt = primIntSub (primIntNeg 9223372036854775807) 1

cirkaAddOverflows, cirkaSubOverflows, cirkaMulOverflows :: Int -> Int -> Int -> Bool
cirkaAddOverflows a b r =
  if primIntGe a 0 then primIntGe b 0 && primIntLt r 0 else primIntLt b 0 && primIntGe r 0
cirkaSubOverflows a b r =
  if primIntGe a 0 then primIntLt b 0 && primIntLt r 0 else primIntGe b 0 && primIntGe r 0
cirkaMulOverflows a b r =
  primIntNe a 0
    && ((primIntEq a (primIntNeg 1) && primIntEq b cirkaMinInt) || primIntNe (primIntQuot r a) b)

cirkaIntegerToInt :: Integer -> Int
cirkaIntegerToInt (IS i) = i
cirkaIntegerToInt (IP b) = primBigToInt b

cirkaIntegerToDouble :: Integer -> Double
cirkaIntegerToDouble (IS i) = primIntToDouble i
cirkaIntegerToDouble (IP b) = primBigToDouble b

-- | GHC's `divZeroError` and `overflowError` (FEAT-0147): runtime
-- messages, caught as `DivideByZero` and `Overflow`
-- (`cirkaRuntimeException`). Functions, which the optimizer inlines: each
-- use fails in place, and a function whose other branches return a number
-- still returns it unboxed. A shared value (a CAF) would be a thunk that
-- the optimizer cannot see fail: `div` of `Int` returned its result boxed,
-- an allocation per division.
cirkaDivZero, cirkaOverflow :: () -> a
cirkaDivZero _ = errorWithoutStackTrace "divide by zero"
cirkaOverflow _ = errorWithoutStackTrace "arithmetic overflow"

instance Eq Integer where
  IS a == IS b = primIntEq a b
  IP a == IP b = primIntEq (primBigCmp a b) 0
  _ == _ = False

instance Ord Integer where
  compare (IS a) (IS b) = compare a b
  compare x y = compare (primBigCmp (cirkaBig x) (cirkaBig y)) 0
  IS a < IS b = primIntLt a b
  x < y = compare x y == LT
  IS a <= IS b = primIntLe a b
  x <= y = compare x y /= GT
  IS a > IS b = primIntGt a b
  x > y = compare x y == GT
  IS a >= IS b = primIntGe a b
  x >= y = compare x y /= LT

instance Num Integer where
  IS a + IS b = let r = primIntAdd a b in
    if cirkaAddOverflows a b r then cirkaBigOp 0 (IS a) (IS b) else IS r
  x + y = cirkaBigOp 0 x y
  IS a - IS b = let r = primIntSub a b in
    if cirkaSubOverflows a b r then cirkaBigOp 1 (IS a) (IS b) else IS r
  x - y = cirkaBigOp 1 x y
  IS a * IS b = let r = primIntMul a b in
    if cirkaMulOverflows a b r then cirkaBigOp 2 (IS a) (IS b) else IS r
  x * y = cirkaBigOp 2 x y
  negate (IS a) = if primIntEq a cirkaMinInt then cirkaBigOp 1 (IS 0) (IS a) else IS (primIntNeg a)
  negate x = cirkaBigOp 1 (IS 0) x
  abs x = if x < IS 0 then negate x else x
  signum (IS a) = IS (signum a)
  signum (IP b) = IS (primBigCmp b (primBigFromInt 0))
  fromInteger x = x

instance Real Integer where
  toRational x = x :% 1

instance Enum Integer where
  succ x = x + 1
  pred x = x - 1
  toEnum = IS
  fromEnum = cirkaIntegerToInt
  enumFrom x = x : enumFrom (x + 1)
  enumFromThen x y = x : enumFromThen y (y + y - x)
  enumFromTo x lim = if x > lim then [] else x : enumFromTo (x + 1) lim
  enumFromThenTo x y lim
    | y >= x = if x > lim then [] else x : enumFromThenTo y (y + y - x) lim
    | otherwise = if x < lim then [] else x : enumFromThenTo y (y + y - x) lim

instance Integral Integer where
  quot (IS a) (IS b)
    | primIntEq b 0 = cirkaDivZero ()
    | primIntEq b (primIntNeg 1) = negate (IS a)
    | otherwise = IS (primIntQuot a b)
  quot x y = if y == IS 0 then cirkaDivZero () else cirkaBigOp 3 x y
  rem (IS a) (IS b)
    | primIntEq b 0 = cirkaDivZero ()
    | primIntEq b (primIntNeg 1) = IS 0
    | otherwise = IS (primIntRem a b)
  rem x y = if y == IS 0 then cirkaDivZero () else cirkaBigOp 4 x y
  quotRem x y = (quot x y, rem x y)
  div x y = let q = quot x y
                r = rem x y
            in if (r < IS 0 && y > IS 0) || (r > IS 0 && y < IS 0) then q - IS 1 else q
  mod x y = let r = rem x y
            in if (r < IS 0 && y > IS 0) || (r > IS 0 && y < IS 0) then r + y else r
  divMod x y = (div x y, mod x y)
  toInteger x = x

-- | `x` truncated toward zero.
cirkaDoubleTruncate :: Double -> Integer
cirkaDoubleTruncate x =
  if x > negate 9.2e18 && x < 9.2e18 then IS (primDoubleToInt x)
  else cirkaBigToInteger (primBigFromDouble x)

-- | GHC's `decodeFloat` for Double: mantissa (53 bits) and exponent.
cirkaDecodeDouble :: Double -> (Integer, Int)
cirkaDecodeDouble x =
  let bits = primDoubleBits x
      neg = primIntLt bits 0
      b = if neg then primIntSub bits cirkaMinInt else bits
      ex = primIntQuot b 4503599627370496
      fr = primIntRem b 4503599627370496
      m = if primIntEq ex 0 then fr else primIntAdd fr 4503599627370496
      e = if primIntEq ex 0 then negate 1074 else primIntSub ex 1075
  in if primIntEq m 0 then (IS 0, 0) else (IS (if neg then primIntNeg m else m), e)

-- | `m * 2^e`, correctly rounded.
cirkaEncodeDouble :: Integer -> Int -> Double
cirkaEncodeDouble m e =
  if e >= 0 then cirkaIntegerToDouble (m * 2 ^ e)
  else cirkaRationalToDouble m (2 ^ negate e)

cirkaDoubleToRational :: Double -> Rational
cirkaDoubleToRational x = case cirkaDecodeDouble x of
  (m, e) -> if e >= 0 then (m * 2 ^ e) :% 1 else reduce m (2 ^ negate e)

-- | floor (log2 n) for n > 0.
cirkaILog2 :: Integer -> Int
cirkaILog2 (IS i) = go i 0
  where go k acc = if primIntLt k 2 then acc else go (primIntQuot k 2) (primIntAdd acc 1)
cirkaILog2 x = 62 + cirkaILog2 (x `quot` 4611686018427387904)

-- | n / d correctly rounded to the nearest Double (ties to even).
cirkaRationalToDouble :: Integer -> Integer -> Double
cirkaRationalToDouble n d
  | d < 0 = cirkaRationalToDouble (negate n) (negate d)
  | d == 0 = if n > 0 then 1 / 0 else if n < 0 then negate 1 / 0 else 0 / 0
  | n == 0 = 0
  | n < 0 = negate (cirkaPosRatioToDouble (negate n) d)
  | otherwise = cirkaPosRatioToDouble n d

cirkaPosRatioToDouble :: Integer -> Integer -> Double
cirkaPosRatioToDouble n d =
  let k = cirkaILog2 n - cirkaILog2 d
      -- q = n / (d * 2^e) in [2^52, 2^53), fewer bits for subnormals.
      quotAt e = if e >= 0 then quotRem n (d * 2 ^ e) else quotRem (n * 2 ^ negate e) d
      denAt e = if e >= 0 then d * 2 ^ e else d
      e0 = max (k - 53) (negate 1074)
      e1 = if fst (quotAt e0) >= 9007199254740992 then e0 + 1 else e0
      qr = quotAt e1
      q = fst qr
      r2 = 2 * snd qr
      den = denAt e1
      q' = if r2 > den || (r2 == den && odd q) then q + 1 else q
  in cirkaMakeDouble (cirkaIntegerToInt q') e1

-- | The double m * 2^e for 0 < m <= 2^53 (normal when m >= 2^52, else the
-- subnormal at e = -1074).
cirkaMakeDouble :: Int -> Int -> Double
cirkaMakeDouble m e
  | primIntEq m 9007199254740992 = cirkaMakeDouble 4503599627370496 (primIntAdd e 1)
  | primIntLt m 4503599627370496 = primDoubleFromBits m
  | primIntGe (primIntAdd e 1075) 2047 = 1 / 0
  | otherwise =
      primDoubleFromBits (primIntAdd (primIntMul (primIntAdd e 1075) 4503599627370496)
                                     (primIntSub m 4503599627370496))

-- ---- Float (FEAT-0114) ----

cirkaF :: Double -> Float
cirkaF x = CirkaFloat (primFloatRound x)

cirkaD :: Float -> Double
cirkaD (CirkaFloat x) = x

instance Eq Float where
  CirkaFloat a == CirkaFloat b = primDoubleEq a b

instance Ord Float where
  compare (CirkaFloat a) (CirkaFloat b) = compare a b
  CirkaFloat a < CirkaFloat b = primDoubleLt a b
  CirkaFloat a <= CirkaFloat b = primDoubleLe a b
  CirkaFloat a > CirkaFloat b = primDoubleLt b a
  CirkaFloat a >= CirkaFloat b = primDoubleLe b a

instance Num Float where
  CirkaFloat a + CirkaFloat b = cirkaF (primDoubleAdd a b)
  CirkaFloat a - CirkaFloat b = cirkaF (primDoubleSub a b)
  CirkaFloat a * CirkaFloat b = cirkaF (primDoubleMul a b)
  negate (CirkaFloat a) = CirkaFloat (primDoubleNeg a)
  abs (CirkaFloat a) = CirkaFloat (abs a)
  signum (CirkaFloat a) = CirkaFloat (signum a)
  fromInteger n = cirkaF (cirkaIntegerToDouble n)

instance Real Float where
  toRational (CirkaFloat a) = cirkaDoubleToRational a

instance Fractional Float where
  CirkaFloat a / CirkaFloat b = cirkaF (primDoubleDiv a b)
  fromRational (n :% d) = cirkaF (cirkaRationalToDouble n d)

instance Floating Float where
  pi = cirkaF pi
  exp = cirkaLiftF exp
  log = cirkaLiftF log
  sqrt = cirkaLiftF sqrt
  CirkaFloat a ** CirkaFloat b = cirkaF (a ** b)
  logBase (CirkaFloat a) (CirkaFloat b) = cirkaF (logBase a b)
  sin = cirkaLiftF sin
  cos = cirkaLiftF cos
  tan = cirkaLiftF tan
  asin = cirkaLiftF asin
  acos = cirkaLiftF acos
  atan = cirkaLiftF atan
  sinh = cirkaLiftF sinh
  cosh = cirkaLiftF cosh
  tanh = cirkaLiftF tanh
  asinh = cirkaLiftF asinh
  acosh = cirkaLiftF acosh
  atanh = cirkaLiftF atanh

cirkaLiftF :: (Double -> Double) -> Float -> Float
cirkaLiftF f (CirkaFloat a) = cirkaF (f a)

instance RealFrac Float where
  properFraction (CirkaFloat a) = case properFraction a of (n, r) -> (n, CirkaFloat r)
  truncate (CirkaFloat a) = truncate a

instance RealFloat Float where
  floatDigits _ = 24
  floatRange _ = (negate 125, 128)
  decodeFloat (CirkaFloat a) = case cirkaDecodeDouble a of
    (m, e) -> if m == 0 then (0, 0) else cirkaNormFloat m e
  encodeFloat m e = cirkaF (cirkaEncodeDouble m e)
  isNaN (CirkaFloat a) = isNaN a
  isInfinite (CirkaFloat a) = isInfinite a
  isDenormalized (CirkaFloat a) = a /= 0 && abs a < 1.1754943508222875e-38
  isNegativeZero (CirkaFloat a) = isNegativeZero a
  isIEEE _ = True
  atan2 (CirkaFloat a) (CirkaFloat b) = cirkaF (atan2 a b)

-- | A Double's mantissa and exponent as 24-bit ones (the value is a Float).
cirkaNormFloat :: Integer -> Int -> (Integer, Int)
cirkaNormFloat m e =
  if abs m >= 16777216 then cirkaNormFloat (m `quot` 2) (e + 1)
  else if e < negate 149 then cirkaNormFloat (m `quot` 2) (e + 1) else (m, e)

instance Enum Float where
  succ x = x + 1
  pred x = x - 1
  toEnum n = cirkaF (primIntToDouble n)
  fromEnum (CirkaFloat a) = primDoubleToInt a
  enumFrom = cirkaNumEnumFrom
  enumFromThen = cirkaNumEnumFromThen
  enumFromTo = cirkaNumEnumFromTo
  enumFromThenTo = cirkaNumEnumFromThenTo

-- ---- Word (FEAT-0114) ----

-- | Unsigned less-than on the bit patterns.
cirkaWordLt :: Int -> Int -> Bool
cirkaWordLt a b =
  if primIntGe a 0 then (if primIntGe b 0 then primIntLt a b else True)
  else (if primIntGe b 0 then False else primIntLt a b)

instance Eq Word where
  CirkaWord a == CirkaWord b = primIntEq a b

instance Ord Word where
  compare (CirkaWord a) (CirkaWord b)
    | primIntEq a b = EQ
    | cirkaWordLt a b = LT
    | otherwise = GT

instance Num Word where
  CirkaWord a + CirkaWord b = CirkaWord (primIntAdd a b)
  CirkaWord a - CirkaWord b = CirkaWord (primIntSub a b)
  CirkaWord a * CirkaWord b = CirkaWord (primIntMul a b)
  negate (CirkaWord a) = CirkaWord (primIntNeg a)
  abs x = x
  signum (CirkaWord a) = CirkaWord (if primIntEq a 0 then 0 else 1)
  fromInteger n = CirkaWord (cirkaIntegerToInt n)

instance Real Word where
  toRational w = toInteger w :% 1

instance Bounded Word where
  minBound = CirkaWord 0
  maxBound = CirkaWord (primIntNeg 1)

instance Enum Word where
  succ x = x + 1
  pred x = x - 1
  toEnum n = CirkaWord n
  fromEnum (CirkaWord a) = a
  enumFrom x = enumFromTo x maxBound
  enumFromTo x lim = if x > lim then [] else x : (if x == lim then [] else enumFromTo (x + 1) lim)
  enumFromThenTo x y lim = map fromInteger (enumFromThenTo (toInteger x) (toInteger y) (toInteger lim))

instance Integral Word where
  quotRem x y = (quot x y, rem x y)
  quot (CirkaWord a) (CirkaWord b)
    | primIntEq b 0 = cirkaDivZero ()
    | primIntGe a 0 && primIntGe b 0 = CirkaWord (primIntQuot a b)
    | otherwise = fromInteger (toInteger (CirkaWord a) `quot` toInteger (CirkaWord b))
  rem (CirkaWord a) (CirkaWord b)
    | primIntEq b 0 = cirkaDivZero ()
    | primIntGe a 0 && primIntGe b 0 = CirkaWord (primIntRem a b)
    | otherwise = fromInteger (toInteger (CirkaWord a) `rem` toInteger (CirkaWord b))
  div = quot
  mod = rem
  divMod x y = (quot x y, rem x y)
  toInteger (CirkaWord a) = if primIntGe a 0 then IS a else IS a + 18446744073709551616

-- Rationals.

instance Eq a => Eq (Ratio a) where
  (a :% b) == (c :% d) = a == c && b == d

instance Integral a => Ord (Ratio a) where
  compare (a :% b) (c :% d) = compare (a * d) (c * b)

instance Integral a => Num (Ratio a) where
  (a :% b) + (c :% d) = reduce (a * d + c * b) (b * d)
  (a :% b) - (c :% d) = reduce (a * d - c * b) (b * d)
  (a :% b) * (c :% d) = reduce (a * c) (b * d)
  negate (a :% b) = negate a :% b
  abs (a :% b) = abs a :% b
  signum (a :% _) = signum a :% 1
  fromInteger n = fromInteger n :% 1

instance Integral a => Fractional (Ratio a) where
  (a :% b) / (c :% d) = (a * d) % (b * c)
  recip (a :% b) = if a < 0 then negate b :% negate a else b :% a
  fromRational (n :% d) = fromInteger n % fromInteger d

instance Integral a => Real (Ratio a) where
  toRational (a :% b) = toInteger a :% toInteger b

instance Integral a => RealFrac (Ratio a) where
  properFraction (a :% b) =
    let (q, r) = quotRem a b
    in (fromInteger (toInteger q), r :% b)

instance Integral a => Enum (Ratio a) where
  succ x = x + 1
  pred x = x - 1
  toEnum n = fromIntegral n :% 1
  fromEnum = truncate
  enumFrom = cirkaNumEnumFrom
  enumFromThen = cirkaNumEnumFromThen
  enumFromTo = cirkaNumEnumFromTo
  enumFromThenTo = cirkaNumEnumFromThenTo

instance (Show a) => Show (Ratio a) where
  showsPrec p (a :% b) = showParen (p > 7) (showsPrec 8 a . showString " % " . showsPrec 8 b)

(%) :: Integral a => a -> a -> Ratio a
x % y = reduce (x * signum y) (abs y)

reduce :: Integral a => a -> a -> Ratio a
reduce x y
  | y == 0 = errorWithoutStackTrace "Ratio has zero denominator"
  | otherwise = let d = gcd x y in (x `quot` d) :% (y `quot` d)

numerator :: Ratio a -> a
numerator (a :% _) = a

denominator :: Ratio a -> a
denominator (_ :% b) = b

subtract :: Num a => a -> a -> a
subtract x y = y - x

even, odd :: Integral a => a -> Bool
even n = n `rem` 2 == 0
odd n = not (even n)

gcd :: Integral a => a -> a -> a
gcd x y = gcd' (abs x) (abs y)
  where gcd' a b = if b == 0 then a else gcd' b (a `rem` b)

lcm :: Integral a => a -> a -> a
lcm x y
  | x == 0 = 0
  | y == 0 = 0
  | otherwise = abs ((x `quot` gcd x y) * y)

(^) :: (Num a, Integral b) => a -> b -> a
x0 ^ y0
  | y0 < 0 = errorWithoutStackTrace "Negative exponent"
  | y0 == 0 = 1
  | otherwise = f x0 y0
  where f x y | even y = f (x * x) (y `quot` 2)
              | y == 1 = x
              | otherwise = g (x * x) (y `quot` 2) x
        g x y z | even y = g (x * x) (y `quot` 2) z
                | y == 1 = x * z
                | otherwise = g (x * x) (y `quot` 2) (x * z)

(^^) :: (Fractional a, Integral b) => a -> b -> a
x ^^ n = if n >= 0 then x ^ n else recip (x ^ negate n)

fromIntegral :: (Integral a, Num b) => a -> b
fromIntegral x = fromInteger (toInteger x)

realToFrac :: (Real a, Fractional b) => a -> b
realToFrac x = fromRational (toRational x)

-- ---- Semigroup and Monoid ----

class Semigroup a where
  (<>) :: a -> a -> a

class Semigroup a => Monoid a where
  mempty :: a
  mappend :: a -> a -> a
  mconcat :: [a] -> a
  mappend = (<>)
  mconcat = cirkaFoldrList mappend mempty

instance Semigroup [a] where
  (<>) = (++)

instance Monoid [a] where
  mempty = []

instance Semigroup b => Semigroup (a -> b) where
  f <> g = \x -> f x <> g x

instance Monoid b => Monoid (a -> b) where
  mempty = \_ -> mempty

instance Semigroup Ordering where
  LT <> _ = LT
  EQ <> y = y
  GT <> _ = GT

instance Monoid Ordering where
  mempty = EQ

instance Semigroup () where
  _ <> _ = ()

instance Monoid () where
  mempty = ()

instance Semigroup a => Semigroup (Maybe a) where
  Nothing <> b = b
  Just a <> Nothing = Just a
  Just a <> Just b = Just (a <> b)

instance Semigroup a => Monoid (Maybe a) where
  mempty = Nothing

instance (Semigroup a, Semigroup b) => Semigroup (a, b) where
  (a, b) <> (c, d) = (a <> c, b <> d)

instance (Monoid a, Monoid b) => Monoid (a, b) where
  mempty = (mempty, mempty)

-- ---- Functor, Applicative, Monad ----

class Functor f where
  fmap :: (a -> b) -> f a -> f b
  (<$) :: a -> f b -> f a
  x <$ m = fmap (\_ -> x) m

class Functor f => Applicative f where
  pure :: a -> f a
  (<*>) :: f (a -> b) -> f a -> f b
  liftA2 :: (a -> b -> c) -> f a -> f b -> f c
  (*>) :: f a -> f b -> f b
  (<*) :: f a -> f b -> f a
  liftA2 f x y = fmap f x <*> y
  a *> b = fmap (\_ y -> y) a <*> b
  a <* b = liftA2 const a b

class Applicative m => Monad m where
  (>>=) :: m a -> (a -> m b) -> m b
  (>>) :: m a -> m b -> m b
  return :: a -> m a
  m >> k = m >>= \_ -> k
  return = pure

class Monad m => MonadFail m where
  fail :: String -> m a

class Applicative f => Alternative f where
  empty :: f a
  (<|>) :: f a -> f a -> f a
  some :: f a -> f [a]
  many :: f a -> f [a]
  some v = liftA2 (:) v (many v)
  many v = some v <|> pure []

class (Alternative m, Monad m) => MonadPlus m where
  mzero :: m a
  mplus :: m a -> m a -> m a
  mzero = empty
  mplus = (<|>)

instance Alternative Maybe where
  empty = Nothing
  Nothing <|> r = r
  l <|> _ = l

instance MonadPlus Maybe

instance Alternative [] where
  empty = []
  (<|>) = (++)

instance MonadPlus []

(<$>) :: Functor f => (a -> b) -> f a -> f b
(<$>) = fmap

(=<<) :: Monad m => (a -> m b) -> m a -> m b
f =<< m = m >>= f

instance Functor [] where
  fmap = map

instance Applicative [] where
  pure x = [x]
  fs <*> xs = [f x | f <- fs, x <- xs]

instance Monad [] where
  xs >>= f = concatMap f xs

instance MonadFail [] where
  fail _ = []

instance Functor Maybe where
  fmap _ Nothing = Nothing
  fmap f (Just x) = Just (f x)

instance Applicative Maybe where
  pure = Just
  Just f <*> m = fmap f m
  Nothing <*> _ = Nothing

instance Monad Maybe where
  Just x >>= k = k x
  Nothing >>= _ = Nothing

instance MonadFail Maybe where
  fail _ = Nothing

instance Functor (Either e) where
  fmap _ (Left e) = Left e
  fmap f (Right x) = Right (f x)

instance Applicative (Either e) where
  pure = Right
  Left e <*> _ = Left e
  Right f <*> r = fmap f r

instance Monad (Either e) where
  Left e >>= _ = Left e
  Right x >>= k = k x

instance Functor IO where
  fmap f m = primBindIO m (\x -> primReturnIO (f x))

instance Applicative IO where
  pure = primReturnIO
  mf <*> mx = primBindIO mf (\f -> primBindIO mx (\x -> primReturnIO (f x)))
  ma *> mb = primBindIO ma (\_ -> mb)

instance Monad IO where
  (>>=) = primBindIO
  ma >> mb = primBindIO ma (\_ -> mb)

instance MonadFail IO where
  fail s = ioError (userError s)

instance Functor ((,) a) where
  fmap f (x, y) = (x, f y)

-- Functions from a fixed argument (the reader monad, FEAT-0156).
instance Functor ((->) r) where
  fmap f g = \x -> f (g x)

instance Applicative ((->) r) where
  pure x = \_ -> x
  f <*> g = \x -> f x (g x)
  liftA2 q f g = \x -> q (f x) (g x)

instance Monad ((->) r) where
  f >>= k = \r -> k (f r) r

mapM_ :: (Foldable t, Monad m) => (a -> m b) -> t a -> m ()
mapM_ f = foldr (\x k -> f x >> k) (return ())

forM_ :: (Foldable t, Monad m) => t a -> (a -> m b) -> m ()
forM_ = flip mapM_

forM :: (Traversable t, Monad m) => t a -> (a -> m b) -> m (t b)
forM = flip mapM

void :: Functor f => f a -> f ()
void x = () <$ x

-- | Strict left fold (Data.List / Data.Foldable).
foldl' :: Foldable t => (b -> a -> b) -> b -> t a -> b
foldl' f z t = cirkaFoldlList f z (toList t)

find :: Foldable t => (a -> Bool) -> t a -> Maybe a
find p t = case filter p (toList t) of
  [] -> Nothing
  (x:_) -> Just x

maximumBy :: Foldable t => (a -> a -> Ordering) -> t a -> a
maximumBy cmp t = cirkaFoldl1List (\x y -> case cmp x y of { GT -> x; _ -> y }) (toList t)

minimumBy :: Foldable t => (a -> a -> Ordering) -> t a -> a
minimumBy cmp t = cirkaFoldl1List (\x y -> case cmp x y of { GT -> y; _ -> x }) (toList t)

sequence_ :: (Foldable t, Monad m) => t (m a) -> m ()
sequence_ = foldr (>>) (return ())

traverse_ :: (Foldable t, Applicative f) => (a -> f b) -> t a -> f ()
traverse_ f = foldr (\x k -> f x *> k) (pure ())

sequenceA_ :: (Foldable t, Applicative f) => t (f a) -> f ()
sequenceA_ = foldr (*>) (pure ())

-- ---- Foldable and Traversable ----

class Foldable t where
  foldMap :: Monoid m => (a -> m) -> t a -> m
  foldr :: (a -> b -> b) -> b -> t a -> b
  foldl :: (b -> a -> b) -> b -> t a -> b
  foldr1 :: (a -> a -> a) -> t a -> a
  foldl1 :: (a -> a -> a) -> t a -> a
  toList :: t a -> [a]
  null :: t a -> Bool
  length :: t a -> Int
  elem :: Eq a => a -> t a -> Bool
  maximum :: Ord a => t a -> a
  minimum :: Ord a => t a -> a
  sum :: Num a => t a -> a
  product :: Num a => t a -> a
  foldMap f = foldr (\x acc -> f x <> acc) mempty
  foldl f z t = cirkaFoldlList f z (toList t)
  foldr1 f t = cirkaFoldr1List f (toList t)
  foldl1 f t = cirkaFoldl1List f (toList t)
  toList t = foldr (:) [] t
  null t = foldr (\_ _ -> False) True t
  length t = cirkaLength (toList t)
  elem x t = cirkaElem x (toList t)
  maximum t = cirkaFoldl1List max (toList t)
  minimum t = cirkaFoldl1List min (toList t)
  sum t = cirkaFoldlList (+) 0 (toList t)
  product t = cirkaFoldlList (*) 1 (toList t)

class (Functor t, Foldable t) => Traversable t where
  traverse :: Applicative f => (a -> f b) -> t a -> f (t b)
  sequenceA :: Applicative f => t (f a) -> f (t a)
  mapM :: Monad m => (a -> m b) -> t a -> m (t b)
  sequence :: Monad m => t (m a) -> m (t a)
  sequenceA t = traverse id t
  mapM f t = traverse f t
  sequence t = sequenceA t

instance Foldable [] where
  foldr = cirkaFoldrList
  foldl = cirkaFoldlList
  foldr1 = cirkaFoldr1List
  foldl1 = cirkaFoldl1List
  toList xs = xs
  null [] = True
  null _ = False
  length = cirkaLength
  elem = cirkaElem
  sum = cirkaFoldlList (+) 0
  product = cirkaFoldlList (*) 1
  maximum = cirkaFoldl1List max
  minimum = cirkaFoldl1List min

instance Traversable [] where
  traverse f = cirkaFoldrList (\x ys -> liftA2 (:) (f x) ys) (pure [])

instance Foldable Maybe where
  foldr _ z Nothing = z
  foldr f z (Just x) = f x z

instance Traversable Maybe where
  traverse _ Nothing = pure Nothing
  traverse f (Just x) = fmap Just (f x)

instance Foldable (Either a) where
  foldr _ z (Left _) = z
  foldr f z (Right y) = f y z

instance Traversable (Either a) where
  traverse _ (Left x) = pure (Left x)
  traverse f (Right y) = fmap Right (f y)

instance Foldable ((,) a) where
  foldr f z (_, y) = f y z

cirkaFoldrList :: (a -> b -> b) -> b -> [a] -> b
cirkaFoldrList _ z [] = z
cirkaFoldrList f z (x:xs) = f x (cirkaFoldrList f z xs)

cirkaFoldlList :: (b -> a -> b) -> b -> [a] -> b
cirkaFoldlList _ z [] = z
cirkaFoldlList f z (x:xs) = let z' = f z x in z' `seq` cirkaFoldlList f z' xs

cirkaFoldr1List :: (a -> a -> a) -> [a] -> a
cirkaFoldr1List _ [x] = x
cirkaFoldr1List f (x:xs) = f x (cirkaFoldr1List f xs)
cirkaFoldr1List _ [] = errorWithoutStackTrace "Prelude.foldr1: empty list"

cirkaFoldl1List :: (a -> a -> a) -> [a] -> a
cirkaFoldl1List f (x:xs) = cirkaFoldlList f x xs
cirkaFoldl1List _ [] = errorWithoutStackTrace "Prelude.foldl1: empty list"

cirkaLength :: [a] -> Int
cirkaLength xs = go 0 xs
  where go n [] = n
        go n (_:ys) = let m = primIntAdd n 1 in m `seq` go m ys

cirkaElem :: Eq a => a -> [a] -> Bool
cirkaElem _ [] = False
cirkaElem x (y:ys) = x == y || cirkaElem x ys

and, or :: Foldable t => t Bool -> Bool
and = foldr (&&) True
or = foldr (||) False

any, all :: Foldable t => (a -> Bool) -> t a -> Bool
any p = foldr (\x r -> p x || r) False
all p = foldr (\x r -> p x && r) True

notElem :: (Foldable t, Eq a) => a -> t a -> Bool
notElem x t = not (elem x t)

concat :: Foldable t => t [a] -> [a]
concat = foldr (++) []

concatMap :: Foldable t => (a -> [b]) -> t a -> [b]
concatMap f = foldr (\x acc -> f x ++ acc) []

-- ---- tuples, Maybe, Either ----

fst :: (a, b) -> a
fst (x, _) = x

snd :: (a, b) -> b
snd (_, y) = y

curry :: ((a, b) -> c) -> a -> b -> c
curry f x y = f (x, y)

uncurry :: (a -> b -> c) -> (a, b) -> c
uncurry f (x, y) = f x y

maybe :: b -> (a -> b) -> Maybe a -> b
maybe d _ Nothing = d
maybe _ f (Just x) = f x

either :: (a -> c) -> (b -> c) -> Either a b -> c
either f _ (Left x) = f x
either _ g (Right y) = g y

-- ---- lists ----

map :: (a -> b) -> [a] -> [b]
map _ [] = []
map f (x:xs) = f x : map f xs

(++) :: [a] -> [a] -> [a]
[] ++ ys = ys
(x:xs) ++ ys = x : (xs ++ ys)

filter :: (a -> Bool) -> [a] -> [a]
filter _ [] = []
filter p (x:xs) = if p x then x : filter p xs else filter p xs

head :: [a] -> a
head (x:_) = x
head [] = errorWithoutStackTrace "Prelude.head: empty list"

last :: [a] -> a
last [x] = x
last (_:xs) = last xs
last [] = errorWithoutStackTrace "Prelude.last: empty list"

tail :: [a] -> [a]
tail (_:xs) = xs
tail [] = errorWithoutStackTrace "Prelude.tail: empty list"

init :: [a] -> [a]
init [_] = []
init (x:xs) = x : init xs
init [] = errorWithoutStackTrace "Prelude.init: empty list"

(!!) :: [a] -> Int -> a
xs !! n | n < 0 = errorWithoutStackTrace "Prelude.!!: negative index"
(x:xs) !! n = if n == 0 then x else xs !! (n - 1)
[] !! _ = errorWithoutStackTrace "Prelude.!!: index too large"

reverse :: [a] -> [a]
reverse l = rev l []
  where rev [] a = a
        rev (x:xs) a = rev xs (x : a)

scanl :: (b -> a -> b) -> b -> [a] -> [b]
scanl f q ls = q : (case ls of
  [] -> []
  x:xs -> scanl f (f q x) xs)

scanl1 :: (a -> a -> a) -> [a] -> [a]
scanl1 f (x:xs) = scanl f x xs
scanl1 _ [] = []

scanr :: (a -> b -> b) -> b -> [a] -> [b]
scanr _ q0 [] = [q0]
scanr f q0 (x:xs) = case scanr f q0 xs of
  qs@(q:_) -> f x q : qs
  [] -> []

scanr1 :: (a -> a -> a) -> [a] -> [a]
scanr1 _ [] = []
scanr1 _ [x] = [x]
scanr1 f (x:xs) = case scanr1 f xs of
  qs@(q:_) -> f x q : qs
  [] -> []

iterate :: (a -> a) -> a -> [a]
iterate f x = x : iterate f (f x)

repeat :: a -> [a]
repeat x = x : repeat x

replicate :: Int -> a -> [a]
replicate n x = take n (repeat x)

cycle :: [a] -> [a]
cycle [] = errorWithoutStackTrace "Prelude.cycle: empty list"
cycle xs = xs ++ cycle xs

take :: Int -> [a] -> [a]
take n _ | n <= 0 = []
take _ [] = []
take n (x:xs) = x : take (n - 1) xs

drop :: Int -> [a] -> [a]
drop n xs | n <= 0 = xs
drop _ [] = []
drop n (_:xs) = drop (n - 1) xs

splitAt :: Int -> [a] -> ([a], [a])
splitAt n xs = (take n xs, drop n xs)

takeWhile :: (a -> Bool) -> [a] -> [a]
takeWhile _ [] = []
takeWhile p (x:xs) = if p x then x : takeWhile p xs else []

dropWhile :: (a -> Bool) -> [a] -> [a]
dropWhile _ [] = []
dropWhile p xs@(x:xs') = if p x then dropWhile p xs' else xs

span, break :: (a -> Bool) -> [a] -> ([a], [a])
span _ [] = ([], [])
span p xs@(x:xs')
  | p x = let (ys, zs) = span p xs' in (x : ys, zs)
  | otherwise = ([], xs)
break p = span (not . p)

lookup :: Eq a => a -> [(a, b)] -> Maybe b
lookup _ [] = Nothing
lookup k ((k', v):rest) = if k == k' then Just v else lookup k rest

zip :: [a] -> [b] -> [(a, b)]
zip (a:as) (b:bs) = (a, b) : zip as bs
zip _ _ = []

zip3 :: [a] -> [b] -> [c] -> [(a, b, c)]
zip3 (a:as) (b:bs) (c:cs) = (a, b, c) : zip3 as bs cs
zip3 _ _ _ = []

zipWith :: (a -> b -> c) -> [a] -> [b] -> [c]
zipWith f (a:as) (b:bs) = f a b : zipWith f as bs
zipWith _ _ _ = []

zipWith3 :: (a -> b -> c -> d) -> [a] -> [b] -> [c] -> [d]
zipWith3 f (a:as) (b:bs) (c:cs) = f a b c : zipWith3 f as bs cs
zipWith3 _ _ _ _ = []

unzip :: [(a, b)] -> ([a], [b])
unzip = cirkaFoldrList (\(a, b) ~(as, bs) -> (a : as, b : bs)) ([], [])

unzip3 :: [(a, b, c)] -> ([a], [b], [c])
unzip3 = cirkaFoldrList (\(a, b, c) ~(as, bs, cs) -> (a : as, b : bs, c : cs)) ([], [], [])

-- ---- strings ----

cirkaIsSpace :: Char -> Bool
cirkaIsSpace c = let n = primCharOrd c in n == 32 || (n >= 9 && n <= 13) || n == 160

cirkaIsDigit :: Char -> Bool
cirkaIsDigit c = c >= '0' && c <= '9'

cirkaIsAlpha :: Char -> Bool
cirkaIsAlpha c = (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || primCharOrd c > 127

cirkaIsUpper :: Char -> Bool
cirkaIsUpper c = c >= 'A' && c <= 'Z'

lines :: String -> [String]
lines "" = []
lines s = let (l, s') = break (== '\n') s
          in l : (case s' of
                    [] -> []
                    (_:s'') -> lines s'')

unlines :: [String] -> String
unlines = concatMap (++ "\n")

words :: String -> [String]
words s = case dropWhile cirkaIsSpace s of
  "" -> []
  s' -> let (w, s'') = break cirkaIsSpace s' in w : words s''

unwords :: [String] -> String
unwords [] = ""
unwords [w] = w
unwords (w:ws) = w ++ ' ' : unwords ws

-- ---- Show ----

class Show a where
  showsPrec :: Int -> a -> ShowS
  show :: a -> String
  showList :: [a] -> ShowS
  showsPrec _ x s = show x ++ s
  show x = showsPrec 0 x ""
  showList ls s = showList__ shows ls s

showList__ :: (a -> ShowS) -> [a] -> ShowS
showList__ _ [] s = "[]" ++ s
showList__ showx (x:xs) s = '[' : showx x (showl xs)
  where showl [] = ']' : s
        showl (y:ys) = ',' : showx y (showl ys)

shows :: Show a => a -> ShowS
shows = showsPrec 0

showChar :: Char -> ShowS
showChar = (:)

showString :: String -> ShowS
showString = (++)

showParen :: Bool -> ShowS -> ShowS
showParen b p = if b then showChar '(' . p . showChar ')' else p

print :: Show a => a -> IO ()
print x = putStrLn (show x)

instance Show Int where
  showsPrec p n r = if n < 0 && p > 6 then '(' : primShowInt n ++ (')' : r) else primShowInt n ++ r
  show = primShowInt

instance Show Double where
  showsPrec p x = showParen (p > 6 && (x < 0 || isNegativeZero x)) (showString (primShowDoubleHs x))

instance Show Float where
  showsPrec p (CirkaFloat x) =
    showParen (p > 6 && (x < 0 || isNegativeZero x)) (showString (primShowFloatHs x))

instance Show Integer where
  showsPrec p (IS n) = showsPrec p n
  showsPrec p (IP b) = let s = primBigShow b in
    if p > 6 && primIntLt (primBigCmp b (primBigFromInt 0)) 0 then showParen True (showString s)
    else showString s

instance Show Word where
  showsPrec _ w = shows (toInteger w)

instance Show Bool where
  showsPrec _ True = showString "True"
  showsPrec _ False = showString "False"

instance Show () where
  showsPrec _ () = showString "()"

instance Show Char where
  showsPrec _ '\'' = showString "'\\''"
  showsPrec _ c = showChar '\'' . showLitChar c . showChar '\''
  showList cs = showChar '"' . showLitString cs . showChar '"'

instance Show a => Show [a] where
  showsPrec _ = showList

instance (Show a, Show b) => Show (a, b) where
  showsPrec _ (a, b) s = cirkaShowTuple [shows a, shows b] s

instance (Show a, Show b, Show c) => Show (a, b, c) where
  showsPrec _ (a, b, c) s = cirkaShowTuple [shows a, shows b, shows c] s

instance (Show a, Show b, Show c, Show d) => Show (a, b, c, d) where
  showsPrec _ (a, b, c, d) s = cirkaShowTuple [shows a, shows b, shows c, shows d] s

instance (Show a, Show b, Show c, Show d, Show e) => Show (a, b, c, d, e) where
  showsPrec _ (a, b, c, d, e) s = cirkaShowTuple [shows a, shows b, shows c, shows d, shows e] s

instance (Show a, Show b, Show c, Show d, Show e, Show f) => Show (a, b, c, d, e, f) where
  showsPrec _ (a, b, c, d, e, f) s = cirkaShowTuple [shows a, shows b, shows c, shows d, shows e, shows f] s

instance (Show a, Show b, Show c, Show d, Show e, Show f, Show g) => Show (a, b, c, d, e, f, g) where
  showsPrec _ (a, b, c, d, e, f, g) s =
    cirkaShowTuple [shows a, shows b, shows c, shows d, shows e, shows f, shows g] s

cirkaShowTuple :: [ShowS] -> ShowS
cirkaShowTuple ss = showChar '(' . cirkaFoldr1List (\s r -> s . showChar ',' . r) ss . showChar ')'

showLitChar :: Char -> ShowS
showLitChar c s
  | primCharOrd c > 127 = showChar '\\' (cirkaProtectEsc cirkaIsDigit (shows (primCharOrd c)) s)
showLitChar '\DEL' s = showString "\\DEL" s
showLitChar '\\' s = showString "\\\\" s
showLitChar c s | c >= ' ' = showChar c s
showLitChar '\a' s = showString "\\a" s
showLitChar '\b' s = showString "\\b" s
showLitChar '\f' s = showString "\\f" s
showLitChar '\n' s = showString "\\n" s
showLitChar '\r' s = showString "\\r" s
showLitChar '\t' s = showString "\\t" s
showLitChar '\v' s = showString "\\v" s
showLitChar '\SO' s = cirkaProtectEsc (== 'H') (showString "\\SO") s
showLitChar c s = showString ('\\' : (cirkaAsciiTab !! primCharOrd c)) s

showLitString :: String -> ShowS
showLitString [] s = s
showLitString ('"' : cs) s = showString "\\\"" (showLitString cs s)
showLitString (c : cs) s = showLitChar c (showLitString cs s)

cirkaProtectEsc :: (Char -> Bool) -> ShowS -> ShowS
cirkaProtectEsc p f = f . cont
  where cont s@(c:_) | p c = "\\&" ++ s
        cont s = s

cirkaAsciiTab :: [String]
cirkaAsciiTab =
  [ "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL"
  , "BS", "HT", "LF", "VT", "FF", "CR", "SO", "SI"
  , "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB"
  , "CAN", "EM", "SUB", "ESC", "FS", "GS", "RS", "US"
  , "SP" ]

-- ---- Read ----

class Read a where
  readsPrec :: Int -> ReadS a
  readList :: ReadS [a]
  readList = cirkaReadList

cirkaReadList :: Read a => ReadS [a]
cirkaReadList = readParen False (\r -> [pr | ("[", s) <- lex r, pr <- readl s])
  where readl s = [([], t) | ("]", t) <- lex s] ++
                  [(x : xs, u) | (x, t) <- reads s, (xs, u) <- readl' t]
        readl' s = [([], t) | ("]", t) <- lex s] ++
                   [(x : xs, v) | (",", t) <- lex s, (x, u) <- reads t, (xs, v) <- readl' u]

reads :: Read a => ReadS a
reads = readsPrec 0

read :: Read a => String -> a
read s = case [x | (x, t) <- reads s, ("", "") <- lex t] of
  [x] -> x
  [] -> errorWithoutStackTrace "Prelude.read: no parse"
  _ -> errorWithoutStackTrace "Prelude.read: ambiguous parse"

readParen :: Bool -> ReadS a -> ReadS a
readParen b g = if b then mandatory else optional
  where optional r = g r ++ mandatory r
        mandatory r = [(x, u) | ("(", s) <- lex r, (x, t) <- optional s, (")", u) <- lex t]

lex :: ReadS String
lex "" = [("", "")]
lex (c:s) | cirkaIsSpace c = lex (dropWhile cirkaIsSpace s)
lex ('\'':s) = [('\'' : ch ++ "'", t) | (ch, '\'' : t) <- cirkaLexLitChar s, ch /= "'"]
lex ('"':s) = [('"' : str, t) | (str, t) <- lexString s]
  where lexString ('"':s') = [("\"", s')]
        lexString s' = [(ch ++ str, u) | (ch, t) <- lexStrItem s', (str, u) <- lexString t]
        lexStrItem ('\\':'&':s') = [("\\&", s')]
        lexStrItem ('\\':c':s') | cirkaIsSpace c' = [("\\&", t) | '\\' : t <- [dropWhile cirkaIsSpace s']]
        lexStrItem s' = cirkaLexLitChar s'
lex (c:s)
  | isSingle c = [([c], s)]
  | isSym c = [(c : sym, t) | (sym, t) <- [span isSym s]]
  | cirkaIsAlpha c || c == '_' = [(c : nam, t) | (nam, t) <- [span isIdChar s]]
  | cirkaIsDigit c = [(c : ds ++ fe, t) | (ds, s') <- [span cirkaIsDigit s], (fe, t) <- lexFracExp s']
  | otherwise = []
  where isSingle x = x `elem` ",;()[]{}`"
        isSym x = x `elem` "!@#$%&*+./<=>?\\^|:-~"
        isIdChar x = cirkaIsAlpha x || cirkaIsDigit x || x == '_' || x == '\''
        lexFracExp ('.':d:ds) | cirkaIsDigit d = [('.' : d : ds' ++ e, u) | (ds', t) <- [span cirkaIsDigit ds], (e, u) <- lexExp t]
        lexFracExp s' = lexExp s'
        lexExp (e:s') | e == 'e' || e == 'E' =
          [(e : c' : ds, u) | (c' : t) <- [s'], c' == '+' || c' == '-', (ds, u) <- lexDigits t] ++
          [(e : ds, t) | (ds, t) <- lexDigits s']
        lexExp s' = [("", s')]
        lexDigits s' = [(ds, t) | (ds, t) <- [span cirkaIsDigit s'], not (null ds)]

cirkaLexLitChar :: ReadS String
cirkaLexLitChar ('\\':s) = map (\(t, r) -> ('\\' : t, r)) (lexEsc s)
  where lexEsc (c:s')
          | c `elem` "abfnrtv\\\"'" = [([c], s')]
        lexEsc ('^':c:s') | c >= '@' && c <= '_' = [(['^', c], s')]
        lexEsc s'@(d:_) | cirkaIsDigit d = [span cirkaIsDigit s']
        lexEsc s'@(c:_) | cirkaIsUpper c =
          case [(mne, drop (length mne) s') | mne <- "DEL" : cirkaAsciiTab, mne == take (length mne) s'] of
            (pr:_) -> [pr]
            [] -> []
        lexEsc _ = []
cirkaLexLitChar (c:s) = [([c], s)]
cirkaLexLitChar "" = []

cirkaReadDec :: Num a => ReadS a
cirkaReadDec s = case span cirkaIsDigit s of
  ([], _) -> []
  (ds, r) -> [(cirkaFoldlList (\n d -> n * 10 + fromInteger (IS (primCharOrd d - 48))) 0 ds, r)]

-- | `readSigned` of the Haskell 2010 report (the precedence is ignored).
cirkaReadSigned :: Num a => ReadS a -> Int -> ReadS a
cirkaReadSigned readPos _ = readParen False read'
  where read' r = read'' r ++ [(negate x, t) | ("-", s) <- lex r, (x, t) <- read'' s]
        read'' r = [(n, s) | (str, s) <- lex r, (n, "") <- readPos str]

instance Read Int where
  readsPrec = cirkaReadSigned cirkaReadDec

instance Read Integer where
  readsPrec = cirkaReadSigned cirkaReadInteger

cirkaReadInteger :: ReadS Integer
cirkaReadInteger s = case span cirkaIsDigit s of
  ([], _) -> []
  (ds, r) -> [(if length ds <= 18 then IS (cirkaDigitsToInt ds) else cirkaBigToInteger (primBigRead ds 0), r)]

cirkaDigitsToInt :: [Char] -> Int
cirkaDigitsToInt = cirkaFoldlList (\n d -> primIntAdd (primIntMul n 10) (primIntSub (primCharOrd d) 48)) 0

instance Read Word where
  readsPrec p s = [(fromInteger n, t) | (n, t) <- readsPrec p s]

instance Read Float where
  readsPrec p s = [(cirkaF x, t) | (x, t) <- readsPrec p s]

instance Read Double where
  readsPrec = cirkaReadSigned readD
    where readD s = case s of
            "NaN" -> [(0 / 0, "")]
            "Infinity" -> [(1 / 0, "")]
            (c:_) | cirkaIsDigit c -> [(primReadDouble s, "")]
            _ -> []

instance Read Char where
  readsPrec _ = readParen False (\r -> [(c, t) | ('\'' : s, t) <- lex r, (c, "\'") <- cirkaReadLitChar s])
  readList = readParen False (\r -> [(l, t) | ('"' : s, t) <- lex r, (l, _) <- readl s])
    where readl ('"':s) = [("", s)]
          readl ('\\':'&':s) = readl s
          readl s = [(c : cs, u) | (c, t) <- cirkaReadLitChar s, (cs, u) <- readl t]

cirkaReadLitChar :: ReadS Char
cirkaReadLitChar ('\\':s) = readEsc s
  where readEsc ('a':t) = [('\a', t)]
        readEsc ('b':t) = [('\b', t)]
        readEsc ('f':t) = [('\f', t)]
        readEsc ('n':t) = [('\n', t)]
        readEsc ('r':t) = [('\r', t)]
        readEsc ('t':t) = [('\t', t)]
        readEsc ('v':t) = [('\v', t)]
        readEsc ('\\':t) = [('\\', t)]
        readEsc ('"':t) = [('"', t)]
        readEsc ('\'':t) = [('\'', t)]
        readEsc t@(d:_) | cirkaIsDigit d = [(primCharChr n, u) | (n, u) <- cirkaReadDec t]
        readEsc t = [(primCharChr i, drop (length mne) t)
                    | (i, mne) <- zip (cirkaFromTo 0 32) cirkaAsciiTab ++ [(127, "DEL")]
                    , mne == take (length mne) t]
cirkaReadLitChar (c:s) = [(c, s)]
cirkaReadLitChar [] = []

cirkaFromTo :: Int -> Int -> [Int]
cirkaFromTo = cirkaIntFromTo

instance Read Bool where
  readsPrec _ r = [(False, t) | ("False", t) <- lex r] ++ [(True, t) | ("True", t) <- lex r]

instance Read () where
  readsPrec _ = readParen False (\r -> [((), t) | ("(", s) <- lex r, (")", t) <- lex s])

instance Read a => Read [a] where
  readsPrec _ = readList

instance (Read a, Read b) => Read (a, b) where
  readsPrec _ = readParen False (\r -> [((a, b), w) | ("(", s) <- lex r, (a, t) <- reads s,
                                                      (",", u) <- lex t, (b, v) <- reads u,
                                                      (")", w) <- lex v])

instance (Read a, Read b, Read c) => Read (a, b, c) where
  readsPrec _ = readParen False (\r -> [((a, b, c), y) | ("(", s) <- lex r, (a, t) <- reads s,
                                                         (",", u) <- lex t, (b, v) <- reads u,
                                                         (",", w) <- lex v, (c, x) <- reads w,
                                                         (")", y) <- lex x])

-- ---- IO ----

-- | The handles: the standard ones and the files of `openFile` (FEAT-0148;
-- System.IO has the operations), shown as GHC shows a handle.
data Handle = Stdin | Stdout | Stderr | CirkaFileHandle CirkaFile

-- | A file opened by `openFile` (FEAT-0148): its path, mode and
-- descriptor, the text read ahead of the program (whole characters),
-- whether it is open, and its buffering mode for writing (as
-- `primPutText`'s; BUG-0063).
data CirkaFile = CirkaFile
  { cirkaFilePath :: FilePath
  , cirkaFileMode :: IOMode
  , cirkaFileFd :: Int
  , cirkaFileBuf :: IORef [Char]
  , cirkaFileOpen :: IORef Bool
  , cirkaFileBuffering :: IORef Int
  }

-- | GHC's modes of `openFile`. `ReadWriteMode` is not supported (an
-- `UnsupportedOperation` error, 02 §10).
data IOMode = ReadMode | WriteMode | AppendMode | ReadWriteMode
  deriving (Eq, Ord, Enum, Read, Show)

-- | The standard handles by name, a file by its descriptor and path (GHC
-- compares the handles' identities: two openings of a path that reuse a
-- descriptor are equal here).
instance Eq Handle where
  Stdin == Stdin = True
  Stdout == Stdout = True
  Stderr == Stderr = True
  CirkaFileHandle a == CirkaFileHandle b =
    primIntEq (cirkaFileFd a) (cirkaFileFd b) && cirkaFilePath a == cirkaFilePath b
  _ == _ = False

instance Show Handle where
  showsPrec _ h = showString "{handle: " . showString (cirkaHandleName h) . showString "}"

cirkaHandleName :: Handle -> String
cirkaHandleName Stdin = "<stdin>"
cirkaHandleName Stdout = "<stdout>"
cirkaHandleName Stderr = "<stderr>"
cirkaHandleName (CirkaFileHandle f) = cirkaFilePath f

-- | The kinds of IO errors: GHC.IO.Exception's constructors, in its order
-- and with its texts. System.IO.Error exports the type, not them.
data IOErrorType
  = AlreadyExists | NoSuchThing | ResourceBusy | ResourceExhausted | EOF
  | IllegalOperation | PermissionDenied | UserError | UnsatisfiedConstraints
  | SystemError | ProtocolError | OtherError | InvalidArgument | InappropriateType
  | HardwareFault | UnsupportedOperation | TimeExpired | ResourceVanished | Interrupted
  deriving (Eq)

instance Show IOErrorType where
  showsPrec _ t = showString (cirkaIOErrorText t)

cirkaIOErrorText :: IOErrorType -> String
cirkaIOErrorText t = case t of
  AlreadyExists -> "already exists"
  NoSuchThing -> "does not exist"
  ResourceBusy -> "resource busy"
  ResourceExhausted -> "resource exhausted"
  EOF -> "end of file"
  IllegalOperation -> "illegal operation"
  PermissionDenied -> "permission denied"
  UserError -> "user error"
  UnsatisfiedConstraints -> "unsatisfied constraints"
  SystemError -> "system error"
  ProtocolError -> "protocol error"
  OtherError -> "failed"
  InvalidArgument -> "invalid argument"
  InappropriateType -> "inappropriate type"
  HardwareFault -> "hardware fault"
  UnsupportedOperation -> "unsupported operation"
  TimeExpired -> "timeout"
  ResourceVanished -> "resource vanished"
  Interrupted -> "interrupted"

-- | GHC's `IOException` record (GHC.IO.Exception), raised by `ioError`,
-- `fail`, the files and the end of the input. The errno is an `Int` (GHC:
-- `CInt`, which Cirka.Base cannot name); no exported module gives the
-- constructor or the fields (System.IO.Error has the accessors).
data IOException = IOError
  { ioe_handle :: Maybe Handle
  , ioe_type :: IOErrorType
  , ioe_location :: String
  , ioe_description :: String
  , ioe_errno :: Maybe Int
  , ioe_filename :: Maybe FilePath
  }

type IOError = IOException

instance Eq IOException where
  IOError h1 t1 l1 d1 e1 f1 == IOError h2 t2 l2 d2 e2 f2 =
    t1 == t2 && d1 == d2 && h1 == h2 && l1 == l2 && e1 == e2 && f1 == f2

-- | As GHC: the file name (else the handle), the location, the kind and
-- the description in parentheses, each when present.
instance Show IOException where
  showsPrec _ (IOError h t l d _ f) =
    (case f of
       Just name -> showString name . showString ": "
       Nothing -> case h of
         Just hd -> showsPrec 0 hd . showString ": "
         Nothing -> id)
    . (if null l then id else showString l . showString ": ")
    . showsPrec 0 t
    . (if null d then id else showString " (" . showString d . showString ")")

instance Exception IOException

-- | Raises the error, precisely (`throwIO`).
ioError :: IOError -> IO a
ioError = throwIO

userError :: String -> IOError
userError s = IOError Nothing UserError "" s Nothing Nothing

-- | The error of the operation `loc` that failed with `errno` (`n`) on the
-- handle or the file: the kind GHC's `errnoToIOError` gives the number
-- and its `strerror` (Foreign.C.Error's `errnoToIOError` is this).
cirkaErrnoError :: String -> Int -> Maybe Handle -> Maybe FilePath -> IOError
cirkaErrnoError loc n h f = IOError h (cirkaErrnoType n) loc (primStrerror n) (Just n) f

-- | The end of standard input in the operation `loc`, as GHC reports it.
cirkaEOF :: String -> IO a
cirkaEOF loc = ioError (IOError (Just Stdin) EOF loc "" Nothing (Just "<stdin>"))

-- | The kind GHC 9.4's `errnoToIOError` gives an errno of Linux x86-64
-- (generated from GHC's answers for 0..140; tests/achc/diff/exc_errno.hs).
cirkaErrnoType :: Int -> IOErrorType
cirkaErrnoType n = case n of
  1 -> PermissionDenied
  2 -> NoSuchThing
  3 -> NoSuchThing
  4 -> Interrupted
  5 -> HardwareFault
  6 -> NoSuchThing
  7 -> ResourceExhausted
  8 -> InvalidArgument
  9 -> InvalidArgument
  10 -> NoSuchThing
  11 -> ResourceExhausted
  12 -> ResourceExhausted
  13 -> PermissionDenied
  15 -> InvalidArgument
  16 -> ResourceBusy
  17 -> AlreadyExists
  18 -> UnsupportedOperation
  19 -> UnsupportedOperation
  20 -> InappropriateType
  21 -> InappropriateType
  22 -> InvalidArgument
  23 -> ResourceExhausted
  24 -> ResourceExhausted
  25 -> IllegalOperation
  26 -> ResourceBusy
  27 -> PermissionDenied
  28 -> ResourceExhausted
  29 -> UnsupportedOperation
  30 -> PermissionDenied
  31 -> ResourceExhausted
  32 -> ResourceVanished
  33 -> InvalidArgument
  34 -> UnsupportedOperation
  35 -> ResourceBusy
  36 -> InvalidArgument
  37 -> ResourceExhausted
  38 -> UnsupportedOperation
  39 -> UnsatisfiedConstraints
  40 -> InvalidArgument
  42 -> NoSuchThing
  43 -> ResourceVanished
  60 -> InvalidArgument
  61 -> NoSuchThing
  62 -> TimeExpired
  63 -> ResourceExhausted
  64 -> NoSuchThing
  66 -> IllegalOperation
  67 -> ResourceVanished
  69 -> UnsatisfiedConstraints
  70 -> ResourceVanished
  71 -> ProtocolError
  72 -> UnsupportedOperation
  74 -> InappropriateType
  78 -> ResourceVanished
  84 -> InvalidArgument
  87 -> ResourceExhausted
  88 -> InvalidArgument
  89 -> InvalidArgument
  90 -> ResourceExhausted
  91 -> ProtocolError
  92 -> UnsupportedOperation
  93 -> ProtocolError
  94 -> UnsupportedOperation
  95 -> UnsupportedOperation
  96 -> UnsupportedOperation
  97 -> UnsupportedOperation
  98 -> ResourceBusy
  99 -> UnsupportedOperation
  100 -> ResourceVanished
  101 -> NoSuchThing
  102 -> ResourceVanished
  104 -> ResourceVanished
  105 -> ResourceExhausted
  106 -> AlreadyExists
  107 -> InvalidArgument
  108 -> IllegalOperation
  109 -> ResourceExhausted
  110 -> TimeExpired
  111 -> NoSuchThing
  112 -> NoSuchThing
  113 -> NoSuchThing
  114 -> AlreadyExists
  115 -> AlreadyExists
  116 -> ResourceVanished
  122 -> PermissionDenied
  _ -> OtherError

-- Output (BUG-0062, BUG-0063): as GHC's handles, with the buffering mode
-- of the handle. `hPutStr` commits its characters when 2047 are staged,
-- after a newline in line mode, and at the end of the string (without a
-- buffer, one at a time), so an exception in the string leaves the staged
-- ones unwritten. A surrogate cannot be encoded (UTF-8): the characters
-- before it are written and an `InvalidArgument` error is raised.

putChar :: Char -> IO ()
putChar c = cirkaStdPutChar 1 c

putStr :: String -> IO ()
putStr s = cirkaStdPut 1 s 0

putStrLn :: String -> IO ()
putStrLn s = cirkaStdPut 1 s 1

-- | `hPutStr stderr`.
cirkaPutErr :: String -> IO ()
cirkaPutErr s = cirkaStdPut 2 s 0

-- | `hPutStr` (and a newline when `nl` is 1) to the standard handle of the
-- descriptor `d`. A failure (the code + 1 `r` of a character that UTF-8
-- cannot encode; the runtime reports no failed write of the standard
-- descriptors) is a message of the runtime with the text of GHC's error
-- (`primStdPutFailed`), which `cirkaRuntimeException` makes the error when
-- it is caught: a program that does not catch keeps no hook for it
-- (FEAT-0145).
cirkaStdPut :: Int -> String -> Int -> IO ()
cirkaStdPut d s nl = primBindIO (primStdMode d) (\m ->
  primBindIO (primPutText d m nl s) (\r ->
    if r == 0 then return () else primStdPutFailed d m r))

-- | `hPutChar` to the standard handle of the descriptor `d` (the runtime
-- knows its buffering mode). Fails as `cirkaStdPut` without a buffer.
cirkaStdPutChar :: Int -> Char -> IO ()
cirkaStdPutChar d c = primBindIO (primStdPutChar d c) (\r ->
  if r == 0 then return () else primStdPutFailed d 0 r)

-- | The message of `primStdPutFailed` (`<name>: <loc>: invalid argument
-- (<description>)`) for the handle `h`, as GHC's error.
cirkaStdIOError :: Handle -> [Char] -> Maybe IOException
cirkaStdIOError h m =
  let p = cirkaHandleName h
      rest = drop (length p + 2) m
      loc = takeWhile (/= ':') rest
      what = ": invalid argument (cannot encode character "
      d = drop (length loc + length what) rest
  in if cirkaPrefix (p ++ ": ") m && cirkaPrefix what (drop (length loc) rest)
          && notElem '\n' m
       then Just (IOError (Just h) InvalidArgument loc
               ("cannot encode character " ++ take (length d - 1) d) Nothing (Just p))
       else Nothing

-- | Where GHC's `hPutStr` fails to encode with the buffering mode: in
-- `hPutChar` without a buffer, else in `commitBuffer`.
cirkaCommitLoc :: Int -> String
cirkaCommitLoc m = if m == 0 then "hPutChar" else "commitBuffer"

-- | The failure `r` of a write to the handle with the path `p`: the code +
-- 1 of a character that cannot be encoded (located at `enc`), or `-errno`
-- (at `loc`).
cirkaPutError :: String -> String -> Handle -> FilePath -> Int -> IOError
cirkaPutError loc enc h p r =
  if r > 0 then cirkaEncodeError enc (Just h) p (primCharChr (r - 1))
    else cirkaErrnoError loc (negate r) (Just h) (Just p)

-- | GHC's error for a character that an encoding cannot encode.
cirkaEncodeError :: String -> Maybe Handle -> FilePath -> Char -> IOError
cirkaEncodeError loc h p c =
  IOError h InvalidArgument loc ("cannot encode character " ++ show c) Nothing (Just p)

-- | Whether a character is a surrogate (U+D800..U+DFFF), which UTF-8
-- cannot encode.
cirkaIsSurrogate :: Char -> Bool
cirkaIsSurrogate c = let n = primCharOrd c in n >= 0xD800 && n <= 0xDFFF

-- | Fails at the operation `loc` as GHC does when the file name has a
-- character that its file system encoding (`//ROUNDTRIP`) cannot encode: a
-- surrogate other than U+DC80..U+DCFF, which stand for the bytes
-- 0x80..0xFF (BUG-0062).
cirkaCheckPath :: String -> FilePath -> IO ()
cirkaCheckPath loc p = case filter bad p of
  [] -> return ()
  c : _ -> ioError (cirkaEncodeError loc Nothing p c)
  where
    bad c = cirkaIsSurrogate c && (primCharOrd c < 0xDC80 || primCharOrd c > 0xDCFF)

-- | Reads a character of stdin; fails at the end of the input and at a
-- malformed UTF-8 sequence, which stays unread (BUG-0061).
getChar :: IO Char
getChar = primBindIO primReadChar (\c ->
  if c >= 0 then return (primCharChr c) else cirkaStdinFailure "hGetChar" (negate c - 1))

-- | One line of stdin without its newline; fails at the end of the input
-- and at a malformed UTF-8 sequence, and then reads nothing of the line
-- (BUG-0061).
getLine :: IO String
getLine = primBindIO primReadTextLine (\s -> case s of
  [c] | primCharOrd c > 0x10FFFF -> cirkaStdinFailure "hGetLine" (primCharOrd c - 0x110000)
  _ -> return s)

-- | The failure of a read of stdin in the operation `loc`: the end of the
-- input (0) or a malformed UTF-8 sequence that starts with the byte `b`.
cirkaStdinFailure :: String -> Int -> IO a
cirkaStdinFailure loc b =
  if b == 0 then cirkaEOF loc else ioError (cirkaDecodeError loc (Just Stdin) "<stdin>" b)

-- | GHC's error at a malformed UTF-8 sequence of input that starts with the
-- byte `b` (its locale encoding fails on it).
cirkaDecodeError :: String -> Maybe Handle -> FilePath -> Int -> IOError
cirkaDecodeError loc h p b =
  IOError h InvalidArgument loc ("cannot decode byte sequence starting from " ++ show b) Nothing (Just p)

-- | The rest of stdin: the bytes are read now and decoded as the string is
-- used, which fails at a malformed sequence (GHC reads them lazily too).
getContents :: IO String
getContents = cirkaStdinContents "hGetContents"

-- | `getContents` for the operation `loc`.
cirkaStdinContents :: String -> IO String
cirkaStdinContents loc = do
  b <- primFdRead 0 (negate 1)
  e <- primErrno
  if e /= 0 then ioError (cirkaErrnoError loc e (Just Stdin) (Just "<stdin>")) else
    return (primUnpackText b (\c -> throw (cirkaDecodeError loc (Just Stdin) "<stdin>" c)))

-- | Reads the whole file and decodes it as the string is used (GHC reads
-- it lazily). The failures are GHC's: `openFile` when the file cannot be
-- opened or is a directory, `hGetContents` when reading fails, and in the
-- string at a malformed UTF-8 sequence.
readFile :: FilePath -> IO String
readFile p = do
  cirkaCheckPath "openFile" p
  fd <- primFsOpen p 0
  if fd < 0 then ioError (cirkaErrnoError "openFile" (negate fd) Nothing (Just p)) else do
    b <- primFdRead fd (-1)
    e <- primErrno
    _ <- primFdClose fd
    if e == 0 then return (primUnpackText b (\c -> throw (cirkaDecodeError "hGetContents" Nothing p c)))
      else if e == 21
        then ioError (IOError Nothing InappropriateType "openFile" "is a directory" Nothing (Just p))
        else ioError (cirkaErrnoError "hGetContents" e Nothing (Just p))

writeFile :: FilePath -> String -> IO ()
writeFile p s = cirkaWriteFile p s 1

appendFile :: FilePath -> String -> IO ()
appendFile p s = cirkaWriteFile p s 2

-- | Opens the file (`mode` 1 truncates, 2 appends), writes the string as
-- `hPutStr` with a block buffer (BUG-0063) and closes it; the failures are
-- those of GHC 9.4's `withFile`. The descriptor is closed also when an
-- exception leaves the writing (the string may fail when it is forced).
cirkaWriteFile :: FilePath -> String -> Int -> IO ()
cirkaWriteFile p s mode = do
  cirkaCheckPath "withFile" p
  fd <- primFsOpen p mode
  if fd < 0 then ioError (cirkaErrnoError "withFile" (negate fd) Nothing (Just p)) else do
    r <- primCleanup (primPutText fd 2 0 s) (\_ -> primFdClose fd >> return ())
    _ <- primFdClose fd
    if r == 0 then return ()
      else if r > 0 then ioError (cirkaEncodeError "withFile" Nothing p (primCharChr (r - 1)))
      else ioError (cirkaErrnoError "withFile" (negate r) Nothing (Just p))

interact :: (String -> String) -> IO ()
interact f = getContents >>= \s -> putStr (f s)

readLn :: Read a => IO a
readLn = getLine >>= readIO

readIO :: Read a => String -> IO a
readIO s = case [x | (x, t) <- reads s, ("", "") <- lex t] of
  [x] -> return x
  [] -> ioError (userError "Prelude.readIO: no parse")
  _ -> ioError (userError "Prelude.readIO: ambiguous parse")

-- ---- exceptions (FEAT-0145) ----
-- docs/design/14-achc-advanced.md §2.2; Control.Exception re-exports them.
-- An exception value is a message of the runtime (`error`, pattern and
-- runtime failures) or a `SomeException`. Exception types are told apart
-- by name (no `Typeable`, ADR-133): the compiler defines
-- `cirkaExceptionType` in every instance of `Exception` as the qualified
-- name of its type.

-- | Any exception, with the dictionary of its type.
data SomeException = forall e. Exception e => SomeException e

-- | The type `e`, for its type key.
data CirkaProxy e = CirkaProxy

class Show e => Exception e where
  toException :: e -> SomeException
  fromException :: SomeException -> Maybe e
  displayException :: e -> String
  -- | The qualified name of the instance's type (defined by the compiler).
  cirkaExceptionType :: CirkaProxy e -> [Char]
  toException = SomeException
  fromException (SomeException x) = cirkaCast x CirkaProxy
  displayException = show

cirkaProxyOf :: a -> CirkaProxy a
cirkaProxyOf _ = CirkaProxy

-- | `x` as an `e` when its type is `e`: the type keys are the names of the
-- types, unique in the program.
cirkaCast :: (Exception x, Exception e) => x -> CirkaProxy e -> Maybe e
cirkaCast x p
  | cirkaExceptionType (cirkaProxyOf x) == cirkaExceptionType p = Just (primExnValue (primToExn x))
  | otherwise = Nothing

instance Show SomeException where
  showsPrec p (SomeException e) = showsPrec p e

instance Exception SomeException where
  toException se = se
  fromException = Just
  displayException (SomeException e) = displayException e

-- | Raises an exception in pure code (imprecise, as GHC's `throw`).
throw :: Exception e => e -> a
throw e = primRaise (primToExn (toException e))

-- | Raises an exception when the action runs (precise: 06-ir.md §1.8).
throwIO :: Exception e => e -> IO a
throwIO e = primRaiseIO (primToExn (toException e))

-- | The exceptions of `error` and `errorWithoutStackTrace`. GHC's
-- `ErrorCall` is a pattern synonym of `ErrorCallWithLocation`; here it is
-- the constructor, and caught messages of `error` keep their call stack
-- in `CirkaErrorCallAt` (02-language-extensions.md §10).
data ErrorCall = ErrorCall String
  deriving (Eq, Ord)

instance Show ErrorCall where
  showsPrec _ (ErrorCall err) = showString err

instance Exception ErrorCall where
  fromException (SomeException x) = case cirkaCast x CirkaProxy of
    Just (CirkaErrorCallAt err _) -> Just (ErrorCall err)
    Nothing -> cirkaCast x CirkaProxy

-- | The message of `error` with its call stack, which `show` prints as
-- the runtime does. It is caught as an `ErrorCall` as well.
data CirkaErrorCallAt = CirkaErrorCallAt String String

instance Show CirkaErrorCallAt where
  showsPrec _ (CirkaErrorCallAt err loc) = showString err . showString "\n" . showString loc

instance Exception CirkaErrorCallAt

data ArithException
  = Overflow
  | Underflow
  | LossOfPrecision
  | DivideByZero
  | Denormal
  | RatioZeroDenominator
  deriving (Eq, Ord)

instance Show ArithException where
  showsPrec _ Overflow = showString "arithmetic overflow"
  showsPrec _ Underflow = showString "arithmetic underflow"
  showsPrec _ LossOfPrecision = showString "loss of precision"
  showsPrec _ DivideByZero = showString "divide by zero"
  showsPrec _ Denormal = showString "denormal"
  showsPrec _ RatioZeroDenominator = showString "Ratio has zero denominator"

instance Exception ArithException

data ArrayException
  = IndexOutOfBounds String
  | UndefinedElement String
  deriving (Eq, Ord)

instance Show ArrayException where
  showsPrec _ (IndexOutOfBounds s) = showString "array index out of range" . cirkaShowDetail s
  showsPrec _ (UndefinedElement s) = showString "undefined array element" . cirkaShowDetail s

cirkaShowDetail :: String -> ShowS
cirkaShowDetail s = if null s then id else showString ": " . showString s

instance Exception ArrayException

newtype AssertionFailed = AssertionFailed String

instance Show AssertionFailed where
  showsPrec _ (AssertionFailed err) = showString err

instance Exception AssertionFailed

newtype PatternMatchFail = PatternMatchFail String

instance Show PatternMatchFail where
  showsPrec _ (PatternMatchFail err) = showString err

instance Exception PatternMatchFail

newtype RecSelError = RecSelError String

instance Show RecSelError where
  showsPrec _ (RecSelError err) = showString err

instance Exception RecSelError

newtype RecConError = RecConError String

instance Show RecConError where
  showsPrec _ (RecConError err) = showString err

instance Exception RecConError

newtype RecUpdError = RecUpdError String

instance Show RecUpdError where
  showsPrec _ (RecUpdError err) = showString err

instance Exception RecUpdError

newtype NoMethodError = NoMethodError String

instance Show NoMethodError where
  showsPrec _ (NoMethodError err) = showString err

instance Exception NoMethodError

data NonTermination = NonTermination

instance Show NonTermination where
  showsPrec _ NonTermination = showString "<<loop>>"

instance Exception NonTermination

-- | The exception `x` as a `SomeException`. A message of the runtime
-- becomes the exception GHC raises for the same failure
-- (`cirkaRuntimeException`).
cirkaSomeException :: Exn -> SomeException
cirkaSomeException x
  | primExnIsMessage x = cirkaRuntimeException (primExnMessage x)
  | otherwise = primExnValue x

-- | The table of the runtime's messages (FEAT-0145, 14-achc-advanced.md
-- §2.2): the message of a failure as the exception GHC raises for it,
-- with GHC's text. GHC ends the texts of the pattern, record construction
-- and missing method failures with a newline; the compiler's texts of
-- the first two already end with it (BUG-0005: printed uncaught, they
-- leave GHC's empty line).
cirkaRuntimeException :: [Char] -> SomeException
cirkaRuntimeException m
  | m == "divide by zero" = toException DivideByZero
  | m == "arithmetic overflow" = toException Overflow
  | m == "Ratio has zero denominator" = toException RatioZeroDenominator
  | m == "<<loop>>" = toException NonTermination
  | cirkaPrefix "No match in record selector " m = toException (RecSelError m)
  | cirkaInfix ": Missing field in record construction " m = toException (RecConError (cirkaLine m))
  | cirkaPrefix "No instance nor default method for class operation " m =
      toException (NoMethodError (m ++ "\n"))
  | cirkaPatternFailure m = toException (PatternMatchFail (cirkaLine m))
  | Just e <- cirkaStdIOError Stdout m = toException e
  | Just e <- cirkaStdIOError Stderr m = toException e
  | otherwise = case cirkaCallStack m of
      Just (err, loc) -> toException (CirkaErrorCallAt err loc)
      Nothing -> toException (ErrorCall m)

-- | The messages of failed pattern matches: GHC's (BUG-0005), with a
-- location when the source is known, and the desugarer's own of the
-- matches it generates.
cirkaPatternFailure :: [Char] -> Bool
cirkaPatternFailure m =
  m == "non-exhaustive patterns" || m == "irrefutable pattern failed"
    || m == "irrefutable pattern" || cirkaInfix ": Non-exhaustive patterns in " m
    || cirkaInfix ": Non-exhaustive guards in " m
    || cirkaPrefix "Non-exhaustive patterns in " m || cirkaPrefix "Non-exhaustive guards in " m

-- | A text ending with a newline.
cirkaLine :: [Char] -> [Char]
cirkaLine m = case reverse m of
  '\n' : _ -> m
  _ -> m ++ "\n"

-- | A message with GHC's call stack lines (`cirkaErrorCalledAt`), split
-- into the message and the lines.
cirkaCallStack :: [Char] -> Maybe ([Char], [Char])
cirkaCallStack = go []
  where
    marker = "\nCallStack (from HasCallStack):\n"
    go _ [] = Nothing
    go acc s@(c : cs)
      | cirkaPrefix marker s = Just (reverse acc, drop 1 s)
      | otherwise = go (c : acc) cs

cirkaPrefix :: [Char] -> [Char] -> Bool
cirkaPrefix [] _ = True
cirkaPrefix _ [] = False
cirkaPrefix (p : ps) (c : cs) = p == c && cirkaPrefix ps cs

cirkaInfix :: [Char] -> [Char] -> Bool
cirkaInfix p s = cirkaPrefix p s || case s of
  [] -> False
  (_ : cs) -> cirkaInfix p cs

-- | The program's exit code (System.Exit re-exports it): `exitWith`
-- raises it, so that releases and finalizers run first and a handler can
-- catch it, as in GHC; the top-level handler ends the program with it.
data ExitCode = ExitSuccess | ExitFailure Int
  deriving (Eq, Ord, Read, Show)

instance Exception ExitCode

-- | GHC 9.4's top-level handler for an exception nothing caught: an
-- `ExitCode` ends the program with its code, printing nothing (GHC's
-- `exitHelper`: -127..-1 by the signal -n, which `primExitSignal` sends
-- without returning, and the runtime ends a code outside 0..255 with
-- 255: 05-runtime.md §7); any other exception prints `<prog>: ` and
-- `showsPrec 0 e ""` and gives 1. The desugarer makes it the program's
-- uncaught-exception hook (`$uncaught`, 05-runtime.md §6.5). The runtime
-- reports its messages itself and calls the hook only with raised values,
-- which are all `SomeException`s (`throw`, `throwIO`): the hook reads the
-- value without the table of `cirkaSomeException`, so a program that
-- catches nothing has no table.
cirkaUncaught :: Exn -> IO Int
cirkaUncaught x = case fromException se of
    Just ExitSuccess -> return 0
    Just (ExitFailure n)
      | n < 0 && n >= (-127) -> primExitSignal (negate n)
      | otherwise -> return n
    Nothing -> primReportError (showsPrec 0 se "") >> return 1
  where
    se = primExnValue x :: SomeException
