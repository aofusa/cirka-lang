-- Malformed UTF-8 in files (BUG-0061), as GHC 9.4: `readFile` and
-- `hGetContents` give the characters before it and fail where the string
-- gets there (`hGetContents`, which closes the handle), and the other
-- reads of a handle fail under their names (`withFile` puts its own). A
-- failed read takes nothing: the sequence and the characters that a
-- failed `hGetLine` or `hGetContents'` decoded before it stay unread, and
-- the handle is not at its end. A file that ends inside a sequence fails at
-- its first byte. `peekCString` drops malformed sequences (`//IGNORE`).
-- utf8_file_errors.bin: "ok\nbad \xE3A line\nmore\n"; utf8_file_errors_end.bin:
-- "end \xF0\x9F" (GHC's results are cached by this source, not by them). The
-- tests run in `tests/`, the directory of the integration tests.
import Control.Exception
import Control.Monad
import Foreign
import Foreign.C.String
import System.IO

attempt :: String -> IO String -> IO ()
attempt name act = do
  r <- try act
  putStrLn (name ++ ": " ++ either (\e -> show (e :: IOException)) show r)

forced :: String -> IO String
forced s = evaluate (length s) >> return s

main :: IO ()
main = do
  let p = "achc/diff/utf8_file_errors.bin"
      q = "achc/diff/utf8_file_errors_end.bin"
  s <- readFile p
  putStrLn (take 7 s)
  attempt "readFile" (forced s)
  attempt "readFile of the end" (readFile q >>= forced)
  attempt "readFile'" (readFile' p)
  attempt "withFile" (withFile p ReadMode (\h -> hGetLine h >> hGetLine h))
  h2 <- openFile p ReadMode
  _ <- hGetLine h2
  attempt "hGetLine of a line" (hGetLine h2)
  hGetChar h2 >>= print
  attempt "hGetContents'" (hGetContents' h2)
  hIsClosed h2 >>= print
  attempt "hGetChar after hGetContents'" (fmap (: []) (hGetChar h2))
  hClose h2
  h <- openFile p ReadMode
  hGetLine h >>= putStrLn
  replicateM_ 4 (hGetChar h >>= print)
  attempt "hGetChar" (fmap (: []) (hGetChar h))
  attempt "hGetLine" (hGetLine h)
  attempt "hGetLine again" (hGetLine h)
  hIsEOF h >>= print
  attempt "hGetContents" (hGetContents h >>= forced)
  hIsClosed h >>= print
  forM_ [ [0x61, 0xE3, 0x81, 0x41], [0x62, 0xFF, 0x63], [0xC0, 0x80, 0x64]
        , [0xED, 0xA0, 0x80, 0x65], [0xF4, 0x90, 0x80, 0x80, 0x66], [0xF0, 0x9F, 0x41]
        , [0x67, 0xE3], [0xE3, 0x81, 0x82, 0xF0, 0x9F, 0x98, 0x80, 0xC3, 0xA9] ] $ \bs -> do
    a <- newArray0 0 (bs :: [Word8])
    t <- peekCString (castPtr a)
    u <- peekCStringLen (castPtr a, length bs)
    free a
    print (map fromEnum t, t == u)
