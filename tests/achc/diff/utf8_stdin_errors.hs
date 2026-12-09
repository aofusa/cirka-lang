-- Malformed UTF-8 on standard input (BUG-0061), as GHC's handles: the
-- characters before it are read, and a read that reaches it fails with
-- `cannot decode byte sequence starting from <byte>` under the name of the
-- operation. The sequence stays unread, so the next read fails too, and
-- `isEOF` (which looks at the bytes) is `False`. A failed `getLine` reads
-- nothing of the line (GHC keeps the characters it decoded before the
-- sequence in its buffer). `getContents` gives the characters before it
-- and fails where the string gets there.
import Control.Exception
import System.IO

attempt :: String -> IO String -> IO ()
attempt name act = do
  r <- try act
  putStrLn (name ++ ": " ++ either (\e -> show (e :: IOException)) show r)

main :: IO ()
main = do
  getLine >>= putStrLn
  getChar >>= print
  attempt "getLine" getLine
  attempt "getLine again" getLine
  isEOF >>= print
  attempt "getChar" (fmap (: []) getChar)
  attempt "hGetLine stdin" (hGetLine stdin)
  s <- getContents
  print (take 0 s)
  attempt "the rest" (evaluate (length s) >> return s)
