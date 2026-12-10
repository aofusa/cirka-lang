{-# LANGUAGE NoImplicitPrelude #-}
-- | Primitive types and operations of aCHC (docs/design/09-libraries.md).
-- Each `foreign import prim "p"` is implemented by the Core definition
-- `prim$p` of the desugarer (crates/achc-desugar/src/prims.core).
module Cirka.Prim where

data Int
data Char
data Double
data IO a
data IORef a
-- | A region: an arena of cells (Cirka.Region).
data Region
data Array e
data ArrayPair e b = ArrayPair (Array e) b
data Bytes
data BytesPair b = BytesPair Bytes b
data BigNat
data Bool = False | True

foreign import prim "int_add" primIntAdd :: Int -> Int -> Int
foreign import prim "int_sub" primIntSub :: Int -> Int -> Int
foreign import prim "int_mul" primIntMul :: Int -> Int -> Int
foreign import prim "int_quot" primIntQuot :: Int -> Int -> Int
foreign import prim "int_rem" primIntRem :: Int -> Int -> Int
foreign import prim "int_neg" primIntNeg :: Int -> Int
foreign import prim "int_eq" primIntEq :: Int -> Int -> Bool
foreign import prim "int_ne" primIntNe :: Int -> Int -> Bool
foreign import prim "int_lt" primIntLt :: Int -> Int -> Bool
foreign import prim "int_le" primIntLe :: Int -> Int -> Bool
foreign import prim "int_gt" primIntGt :: Int -> Int -> Bool
foreign import prim "int_ge" primIntGe :: Int -> Int -> Bool
foreign import prim "show_int" primShowInt :: Int -> [Char]

foreign import prim "dbl_add" primDoubleAdd :: Double -> Double -> Double
foreign import prim "dbl_sub" primDoubleSub :: Double -> Double -> Double
foreign import prim "dbl_mul" primDoubleMul :: Double -> Double -> Double
foreign import prim "dbl_div" primDoubleDiv :: Double -> Double -> Double
foreign import prim "dbl_neg" primDoubleNeg :: Double -> Double
foreign import prim "dbl_sqrt" primDoubleSqrt :: Double -> Double
foreign import prim "dbl_eq" primDoubleEq :: Double -> Double -> Bool
foreign import prim "dbl_lt" primDoubleLt :: Double -> Double -> Bool
foreign import prim "dbl_le" primDoubleLe :: Double -> Double -> Bool
foreign import prim "int_to_double" primIntToDouble :: Int -> Double
foreign import prim "double_to_int" primDoubleToInt :: Double -> Int
foreign import prim "show_double" primShowDouble :: Double -> [Char]
foreign import prim "dbl_show_hs" primShowDoubleHs :: Double -> [Char]
foreign import prim "dbl_parse" primReadDouble :: [Char] -> Double
foreign import prim "dbl_exp" primDoubleExp :: Double -> Double
foreign import prim "dbl_log" primDoubleLog :: Double -> Double
foreign import prim "dbl_sin" primDoubleSin :: Double -> Double
foreign import prim "dbl_cos" primDoubleCos :: Double -> Double
foreign import prim "dbl_tan" primDoubleTan :: Double -> Double
foreign import prim "dbl_asin" primDoubleAsin :: Double -> Double
foreign import prim "dbl_acos" primDoubleAcos :: Double -> Double
foreign import prim "dbl_atan" primDoubleAtan :: Double -> Double
foreign import prim "dbl_sinh" primDoubleSinh :: Double -> Double
foreign import prim "dbl_cosh" primDoubleCosh :: Double -> Double
foreign import prim "dbl_tanh" primDoubleTanh :: Double -> Double
foreign import prim "dbl_atan2" primDoubleAtan2 :: Double -> Double -> Double
foreign import prim "dbl_pow" primDoublePow :: Double -> Double -> Double

foreign import prim "char_ord" primCharOrd :: Char -> Int
foreign import prim "char_chr" primCharChr :: Int -> Char

foreign import prim "io_return" primReturnIO :: a -> IO a
foreign import prim "io_bind" primBindIO :: IO a -> (a -> IO b) -> IO b
-- The output of the handles (BUG-0062, BUG-0063): GHC's `hPutStr` (a
-- newline follows when the third argument is 1) and `hPutChar` to a
-- descriptor (1 stdout, 2 stderr, or a file's) with a buffering mode (0
-- none, 1 line, 2 block, `-n` a block of n). The result is 0, the code + 1
-- of a character that UTF-8 cannot encode, or `-errno`. The modes of the
-- standard descriptors are kept by the runtime (GHC's defaults until set).
foreign import prim "put_text" primPutText :: Int -> Int -> Int -> [Char] -> IO Int
foreign import prim "put_char_to" primPutCharTo :: Int -> Int -> Char -> IO Int
foreign import prim "std_put_char" primStdPutChar :: Int -> Char -> IO Int
foreign import prim "std_put_failed" primStdPutFailed :: Int -> Int -> Int -> IO a
foreign import prim "std_mode" primStdMode :: Int -> IO Int
foreign import prim "set_std_mode" primSetStdMode :: Int -> Int -> IO ()
foreign import prim "flush" primFlush :: IO ()
foreign import prim "peek_byte" primPeekByte :: IO Int
foreign import prim "prog_name" primProgName :: IO [Char]
foreign import prim "ioref_new" primNewIORef :: a -> IO (IORef a)
foreign import prim "ioref_read" primReadIORef :: IORef a -> IO a
foreign import prim "ioref_write" primWriteIORef :: IORef a -> a -> IO ()
-- Regions (Cirka.Region, FEAT-0127): an arena of cells addressed by Int.
foreign import prim "region_new" primRegionNew :: IO Region
foreign import prim "region_free" primRegionFree :: Region -> IO ()
foreign import prim "region_cell" primRegionCell :: Region -> a -> IO Int
foreign import prim "region_get" primRegionGet :: Int -> IO a
foreign import prim "region_set" primRegionSet :: Int -> a -> IO ()
foreign import prim "array_new" primArrayNew :: Int -> e -> Array e
foreign import prim "array_write" primArrayWrite :: Array e -> Int -> e -> Array e
foreign import prim "array_read" primArrayRead :: Array e -> Int -> ArrayPair e e
foreign import prim "array_length" primArrayLength :: Array e -> ArrayPair e Int
foreign import prim "array_index" primArrayIndex :: Array e -> Int -> e
foreign import prim "array_size" primArraySize :: Array e -> Int
foreign import prim "array_thaw" primArrayThaw :: Array e -> Array e
foreign import prim "uarr_new" primUArrNew :: Int -> Bytes
foreign import prim "uarr_size" primUArrSize :: Bytes -> Int
foreign import prim "uarr_size_u" primUArrSizeU :: Bytes -> BytesPair Int
foreign import prim "uarr_thaw" primUArrThaw :: Bytes -> Bytes
foreign import prim "uarr_index_int" primUArrIndexInt :: Bytes -> Int -> Int
foreign import prim "uarr_read_int" primUArrReadInt :: Bytes -> Int -> BytesPair Int
foreign import prim "uarr_write_int" primUArrWriteInt :: Bytes -> Int -> Int -> Bytes
foreign import prim "uarr_index_dbl" primUArrIndexDbl :: Bytes -> Int -> Double
foreign import prim "uarr_read_dbl" primUArrReadDbl :: Bytes -> Int -> BytesPair Double
foreign import prim "uarr_write_dbl" primUArrWriteDbl :: Bytes -> Int -> Double -> Bytes
foreign import prim "io_run" primRunIO :: IO a -> a
foreign import prim "array_write_shared" primArrayWriteShared :: Array e -> Int -> e -> IO ()
foreign import prim "uarr_write_int_shared" primUArrWriteIntShared :: Bytes -> Int -> Int -> IO ()
foreign import prim "uarr_write_dbl_shared" primUArrWriteDblShared :: Bytes -> Int -> Double -> IO ()
-- Standard input (BUG-0061): the next character, -1 at the end, or -1 - b
-- at a malformed sequence that starts with the byte b; the next line, or a
-- character past U+10FFFF: 0x110000 at the end, 0x110000 + b at a malformed
-- sequence (then nothing of the line is read).
foreign import prim "read_char" primReadChar :: IO Int
foreign import prim "read_text_line" primReadTextLine :: IO [Char]
foreign import prim "exit_signal" primExitSignal :: Int -> IO a
foreign import prim "arg_count" primArgCount :: IO Int
foreign import prim "get_arg" primGetArg :: Int -> IO [Char]

foreign import prim "error" primError :: [Char] -> a
foreign import prim "seq" primSeq :: a -> b -> b

-- Integer (FEAT-0114): big integers in the runtime (cirka-bigint).
foreign import prim "big_from_int" primBigFromInt :: Int -> BigNat
foreign import prim "big_fits_int" primBigFitsInt :: BigNat -> Bool
foreign import prim "big_to_int" primBigToInt :: BigNat -> Int
foreign import prim "big_to_double" primBigToDouble :: BigNat -> Double
foreign import prim "big_from_double" primBigFromDouble :: Double -> BigNat
-- 0 add, 1 sub, 2 mul, 3 quot, 4 rem (the divisor is not zero).
foreign import prim "big_op" primBigOp :: Int -> BigNat -> BigNat -> BigNat
foreign import prim "big_cmp" primBigCmp :: BigNat -> BigNat -> Int
foreign import prim "big_show" primBigShow :: BigNat -> [Char]
-- Decimal digits (checked by the caller), negated when the flag is 1.
foreign import prim "big_read" primBigRead :: [Char] -> Int -> BigNat

-- Float as a Double rounded to single precision; Double bits.
foreign import prim "flt_round" primFloatRound :: Double -> Double
foreign import prim "flt_show_hs" primShowFloatHs :: Double -> [Char]
foreign import prim "dbl_bits" primDoubleBits :: Double -> Int
foreign import prim "dbl_from_bits" primDoubleFromBits :: Int -> Double

-- Bits and raw memory (FEAT-0116).
foreign import prim "int_and" primIntAnd :: Int -> Int -> Int
foreign import prim "int_or" primIntOr :: Int -> Int -> Int
foreign import prim "int_xor" primIntXor :: Int -> Int -> Int
foreign import prim "int_shl" primIntShl :: Int -> Int -> Int
foreign import prim "int_shr" primIntShr :: Int -> Int -> Int
foreign import prim "mem_read" primMemRead :: Int -> Int -> IO Int
foreign import prim "mem_write" primMemWrite :: Int -> Int -> Int -> IO ()
foreign import prim "mem_read_f" primMemReadF :: Int -> Int -> IO Double
foreign import prim "mem_write_f" primMemWriteF :: Int -> Int -> Double -> IO ()

-- C function pointers of closures and errno (FEAT-0047).
foreign import prim "callback_free" primCallbackFree :: Int -> IO ()
foreign import prim "errno" primErrno :: IO Int
foreign import prim "strerror" primStrerror :: Int -> [Char]
-- Files through descriptors (FEAT-0145): a descriptor or 0, or `-errno`;
-- `primFdRead` (all of it for a negative size) gives the bytes, none and
-- errno set after a failure. `primUnpackText` decodes UTF-8 lazily; a
-- malformed sequence ends the string with the function's string for its
-- first byte (BUG-0061).
foreign import prim "fs_open" primFsOpen :: [Char] -> Int -> IO Int
foreign import prim "fd_read" primFdRead :: Int -> Int -> IO Bytes
foreign import prim "unpack_text" primUnpackText :: Bytes -> (Int -> [Char]) -> [Char]
foreign import prim "fd_write" primFdWrite :: Int -> [Char] -> IO Int
foreign import prim "fd_close" primFdClose :: Int -> IO Int
-- The handles of System.IO (FEAT-0148): the bytes of a chunk of text that
-- ends with a whole character (unless the input ends inside one), and the
-- kind of an open file (1 regular, 2 directory, 0 other, or `-errno`).
foreign import prim "fd_read_text" primFdReadText :: Int -> Int -> IO Bytes
foreign import prim "fd_kind" primFdKind :: Int -> IO Int
-- The environment (System.Environment): the value ("" when unset) and
-- whether the variable is set (1 or 0).
foreign import prim "getenv" primGetEnv :: [Char] -> IO [Char]
foreign import prim "env_has" primEnvHas :: [Char] -> IO Int

-- Exceptions (Control.Exception, FEAT-0145): an exception is a message of
-- the runtime or a `SomeException` (Cirka.Base); in Core, a newtype of
-- `Any` (prims.core).
data Exn

foreign import prim "raise" primRaise :: Exn -> a
foreign import prim "raise_io" primRaiseIO :: Exn -> IO a
foreign import prim "catch" primCatch :: IO a -> (Exn -> IO a) -> IO a
-- | Runs the handler when an exception leaves the action, then raises it
-- again (only in a program that catches: 06-ir.md §1.8).
foreign import prim "cleanup" primCleanup :: IO a -> (Exn -> IO ()) -> IO a
foreign import prim "exn" primToExn :: a -> Exn
foreign import prim "exn_value" primExnValue :: Exn -> a
-- | Whether the exception is a message of the runtime (evaluates it).
foreign import prim "exn_is_message" primExnIsMessage :: Exn -> Bool
foreign import prim "exn_message" primExnMessage :: Exn -> [Char]
foreign import prim "evaluate" primEvaluate :: a -> IO a
-- | Prints `<prog>: <msg>` to stderr, as the runtime reports its errors.
foreign import prim "report_error" primReportError :: [Char] -> IO ()
