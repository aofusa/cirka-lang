-- File handles (FEAT-0148): writing, appending, reading by lines and
-- characters, the rest of a file, the state queries, GHC's errors of a
-- closed handle, a wrong mode, a missing file and a directory, `withFile`
-- (which gives the errors of its action its location and the file in GHC
-- 9.4) and `bracket` closing the file when the action raises, and lines
-- longer than aCHC's 64 KiB chunks, which they cut inside a 2-byte and a
-- 4-byte character. The files are in TMPDIR (or /tmp), shown as <tmp>.
import Control.Exception
import Data.IORef
import System.Environment (getEnv, lookupEnv)
import System.IO

-- | The text with the temporary directory shown as <tmp>.
hide :: String -> String -> String
hide tmp = go
  where
    n = length tmp
    go [] = []
    go t@(c : cs) = if take n t == tmp then "<tmp>" ++ go (drop n t) else c : go cs

attempt :: String -> String -> IO () -> IO ()
attempt tmp name act = do
  r <- try act
  putStrLn (name ++ ": " ++ either (\e -> hide tmp (show (e :: IOException))) (const "ok") r)

readLines :: Handle -> IO [String]
readLines h = do
  eof <- hIsEOF h
  if eof
    then return []
    else do
      l <- hGetLine h
      ls <- readLines h
      return (l : ls)

main :: IO ()
main = do
  tmp <- fmap (maybe "/tmp" id) (lookupEnv "TMPDIR")
  let p = tmp ++ "/achc-io-handles-1.txt"
      q = tmp ++ "/achc-io-handles-2.txt"
  h <- openFile p WriteMode
  putStrLn (hide tmp (show h))
  hSetBuffering h LineBuffering
  hPutStr h "first"
  hPutStrLn h " line"
  hPutChar h 'c'
  hPutStrLn h ""
  hPrint h (Just (3 :: Int))
  hPutStrLn h "ünïcødé 😀"
  hPutStr h "last line without newline"
  sequence [hIsOpen h, hIsClosed h, hIsReadable h, hIsWritable h] >>= print
  hFlush h
  hClose h
  hClose h
  sequence [hIsOpen h, hIsClosed h] >>= print
  h2 <- openFile p ReadMode
  sequence [hIsReadable h2, hIsWritable h2] >>= print
  readLines h2 >>= mapM_ putStrLn
  hIsEOF h2 >>= print
  attempt tmp "hGetLine at the end" (hGetLine h2 >>= putStrLn)
  attempt tmp "hGetChar at the end" (hGetChar h2 >>= print)
  hClose h2
  h3 <- openFile p ReadMode
  cs <- sequence [hGetChar h3, hGetChar h3, hGetChar h3]
  l <- hGetLine h3
  rest <- hGetContents h3
  print (cs, l, rest)
  hIsClosed h3 >>= print
  attempt tmp "hGetLine after hGetContents" (hGetLine h3 >>= putStrLn)
  hr <- openFile p ReadMode
  attempt tmp "hPutStr to a read handle" (hPutStr hr "x")
  attempt tmp "hPutStrLn to a read handle" (hPutStrLn hr "x")
  attempt tmp "hPutChar to a read handle" (hPutChar hr 'x')
  attempt tmp "hFlush of a read handle" (hFlush hr)
  hClose hr
  attempt tmp "hGetLine of a closed handle" (hGetLine hr >>= putStrLn)
  attempt tmp "hGetChar of a closed handle" (hGetChar hr >>= print)
  attempt tmp "hIsEOF of a closed handle" (hIsEOF hr >>= print)
  attempt tmp "hGetContents of a closed handle" (hGetContents hr >>= putStrLn)
  attempt tmp "hIsReadable of a closed handle" (hIsReadable hr >>= print)
  attempt tmp "hPutStr to a closed handle" (hPutStr hr "x")
  attempt tmp "hFlush of a closed handle" (hFlush hr)
  hw <- openFile q WriteMode
  attempt tmp "hGetLine of a write handle" (hGetLine hw >>= putStrLn)
  attempt tmp "hGetContents of a write handle" (hGetContents hw >>= putStrLn)
  attempt tmp "hIsEOF of a write handle" (hIsEOF hw >>= print)
  hClose hw
  attempt tmp "hGetLine of stdout" (hGetLine stdout >>= putStrLn)
  attempt tmp "hPutStr to stdin" (hPutStr stdin "x")
  attempt tmp "hFlush of stdin" (hFlush stdin)
  sequence [hIsReadable stdin, hIsWritable stdin, hIsReadable stdout, hIsWritable stderr] >>= print
  attempt tmp "openFile missing" (openFile (tmp ++ "/achc-none/x.txt") ReadMode >>= hClose)
  attempt tmp "openFile directory" (openFile tmp ReadMode >>= hClose)
  attempt tmp "openFile directory for writing" (openFile tmp WriteMode >>= hClose)
  attempt tmp "withFile missing" (withFile (tmp ++ "/achc-none/x.txt") ReadMode hGetLine >>= putStrLn)
  withFile q WriteMode (\hq -> hPutStrLn hq "one")
  withFile q AppendMode (\hq -> hPutStrLn hq "two")
  appendFile q "three\n"
  readFile q >>= putStr
  readFile' q >>= putStr
  withFile q ReadMode hGetContents' >>= putStr
  ref <- newIORef stdin
  attempt tmp "withFile and the end"
    (withFile q ReadMode (\hq -> writeIORef ref hq >> readLines hq >> hGetLine hq >>= putStrLn))
  readIORef ref >>= hIsClosed >>= print
  attempt tmp "withFile and userError" (withFile q ReadMode (\_ -> ioError (userError "boom")))
  r <- try (withFile q ReadMode (\hq -> writeIORef ref hq >> evaluate (1 `div` (0 :: Int))))
  putStrLn (either (\e -> show (e :: ArithException)) show r)
  readIORef ref >>= hIsClosed >>= print
  r2 <- try (bracket (openFile q ReadMode) hClose
                     (\hq -> writeIORef ref hq >> hGetLine hq >>= ioError . userError))
  putStrLn (either (\e -> show (e :: IOException)) id r2)
  readIORef ref >>= hIsClosed >>= print
  let long1 = 'a' : replicate 40000 'é'
      long2 = "ab" ++ replicate 20000 '😀'
  withFile q WriteMode (\hq -> hPutStrLn hq long1 >> hPutStrLn hq long2)
  xs <- withFile q ReadMode readLines
  print (xs == [long1, long2], map length xs)
  print (h == h, h == stdout, stdin == stdin, show stdout)
  attempt tmp "getEnv" (getEnv "ACHC_TEST_SURELY_UNSET" >>= putStrLn)
