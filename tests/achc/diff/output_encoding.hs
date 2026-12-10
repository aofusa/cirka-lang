-- Characters that UTF-8 cannot encode (surrogates) in output (BUG-0062),
-- as GHC 9.4 handles them. A handle raises an `InvalidArgument` error
-- after it writes the characters before the surrogate: located at
-- `hPutChar` without a buffer, at `commitBuffer` with one (at its commit,
-- so an exception in a later character of the chunk wins), at `withFile`
-- in `withFile`, `writeFile` and `appendFile`. A file name is encoded as
-- GHC's file system encoding (`//ROUNDTRIP`: U+DC80..U+DCFF are the bytes
-- 0x80..0xFF, other surrogates fail), the name of an environment variable
-- and a C string as its foreign encoding (`//IGNORE`: surrogates are
-- dropped). The message of `error` keeps them. Standard error gets the
-- characters before the surrogates of the last cases (`.stderr`). The
-- files are in TMPDIR (or /tmp), shown as <tmp>. The surrogates are made
-- by `chr` (aCHC's literals cannot have them yet, BUG-0068).
import Control.Exception
import Data.Char (chr)
import Foreign.C.String
import System.Environment (getEnv, lookupEnv)
import System.Exit (die)
import System.IO

-- | The text with the temporary directory shown as <tmp> and the
-- characters past ASCII as `\code`, which can be written.
safe :: String -> String -> String
safe tmp = go
  where
    n = length tmp
    go [] = []
    go t@(c : cs)
      | take n t == tmp = "<tmp>" ++ go (drop n t)
      | fromEnum c > 126 = "\\" ++ show (fromEnum c) ++ go cs
      | otherwise = c : go cs

-- | The character with the code `n` as a string.
u :: Int -> String
u n = [chr n]

attempt :: String -> String -> IO () -> IO ()
attempt tmp name act = do
  r <- try act
  hFlush stdout
  putStrLn ("|" ++ name ++ ": " ++ either (\e -> safe tmp (takeWhile (/= '\n') (show (e :: SomeException)))) (const "ok") r)

main :: IO ()
main = do
  tmp <- fmap (maybe "/tmp" id) (lookupEnv "TMPDIR")
  let try' = attempt tmp
  -- standard output: a block buffer (a pipe)
  try' "block" (putStr ("ef" ++ u 0xDFFF ++ "gh"))
  try' "block, then an error" (putStr ("a" ++ u 0xD800 ++ error "boom"))
  try' "hPutChar" (hPutChar stdout (chr 0xDABC))
  try' "print" (print (u 0xD800))
  hSetBuffering stdout LineBuffering
  try' "line" (putStr ("ab" ++ u 0xD800 ++ "cd\nef"))
  try' "second line" (putStr ("gh\nij" ++ u 0xD800 ++ "kl\nmn"))
  hSetBuffering stdout NoBuffering
  try' "none" (putStrLn ("a" ++ u 0xDC80 ++ "b"))
  try' "none putChar" (putChar (chr 0xD800))
  hSetBuffering stdout (BlockBuffering Nothing)
  -- files
  let p = tmp ++ "/achc-output-encoding.txt"
  try' "withFile" (withFile p WriteMode (\h -> hPutStr h ("12" ++ u 0xD800 ++ "34")))
  readFile p >>= print
  h <- openFile p WriteMode
  try' "hPutStr" (hPutStr h ("56" ++ u 0xD800 ++ "78"))
  hPutStr h "9"
  try' "file hPutChar" (hPutChar h (chr 0xDFFF))
  hClose h
  readFile p >>= print
  try' "appendFile" (appendFile p (u 0xDBFF ++ "0"))
  readFile p >>= print
  -- file names
  let q = tmp ++ "/achc-output-encoding-" ++ u 0xDC80 ++ u 0xDCFF ++ ".txt"
  try' "writeFile dc80" (writeFile q "named")
  try' "readFile dc80" (readFile q >>= putStrLn)
  try' "openFile d800" (openFile (tmp ++ "/x" ++ u 0xD800) ReadMode >> return ())
  try' "readFile d800" (readFile (tmp ++ "/x" ++ u 0xD800) >>= putStr)
  try' "writeFile dc7f" (writeFile (tmp ++ "/x" ++ u 0xDC7F) "s")
  try' "appendFile dfff" (appendFile (tmp ++ "/y" ++ u 0xDFFF) "s")
  try' "readFile missing dc80" (readFile (tmp ++ "/achc-nonexistent" ++ u 0xDC80) >>= putStr)
  -- the environment
  try' "lookupEnv" (lookupEnv ("PA" ++ u 0xD800 ++ "TH" ++ u 0xDC80) >>= \v -> putStrLn (maybe "unset" (const "set") v))
  try' "getEnv" (getEnv ("ACHC_UNSET" ++ u 0xD800) >>= putStrLn)
  -- C strings
  withCString ("a" ++ u 0xD800 ++ "b" ++ u 0xDC80 ++ "c" ++ u 0xDCFF ++ "d") peekCString >>= putStrLn
  withCStringLen ("a" ++ u 0xD800 ++ "b" ++ u 0xDC80 ++ "c") (return . snd) >>= print
  -- the message of `error`
  r <- try (evaluate (length (error ("m" ++ u 0xD800 ++ "n" ++ u 0xDC80 ++ "o") :: String)))
  case r of
    Left (ErrorCall m) -> print m
    Right n -> print n
  -- standard error: no buffer
  try' "stderr" (hPutStrLn stderr ("u" ++ u 0xD800))
  try' "die" (die ("x" ++ u 0xD800 ++ "y"))
  putStrLn "end"
