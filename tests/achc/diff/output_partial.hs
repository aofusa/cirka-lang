-- What `putStr` and `hPutStr` write when the string raises (BUG-0063): GHC
-- commits the characters to the handle when 2047 are staged (before it
-- evaluates the next one), after a newline in line mode, and at the end,
-- and an exception drops the staged ones; without a buffer each character
-- is written as it is evaluated. Standard input and output are pipes here
-- (block buffers); standard error has no buffer and gets only the writes
-- of the last cases (`.stderr`). The files are in TMPDIR (or /tmp).
import Control.Exception
import System.Environment (lookupEnv)
import System.IO

-- | Runs the case and prints `|name: ` and the first line of its
-- exception, if any, with the temporary directory shown as <tmp>.
attempt :: String -> String -> IO () -> IO ()
attempt tmp name act = do
  r <- try act
  putStrLn ("|" ++ name ++ ": " ++ either (\e -> hide (takeWhile (/= '\n') (show (e :: SomeException)))) (const "ok") r)
  where
    n = length tmp
    hide [] = []
    hide t@(c : cs) = if take n t == tmp then "<tmp>" ++ hide (drop n t) else c : hide cs

-- | The text run-length encoded: `3a 1\n`.
runs :: String -> String
runs [] = ""
runs (c : cs) = let (same, rest) = span (== c) cs in show (length same + 1) ++ shown c ++ " " ++ runs rest
  where
    shown '\n' = "\\n"
    shown x = [x]

main :: IO ()
main = do
  tmp <- fmap (maybe "/tmp" id) (lookupEnv "TMPDIR")
  let attempt' = attempt tmp
  b0 <- hGetBuffering stdin
  b1 <- hGetBuffering stdout
  b2 <- hGetBuffering stderr
  putStrLn ("modes: " ++ show (b0, b1, b2))
  -- a block buffer: chunks of 2047 characters
  attempt' "2046 a" (putStr (replicate 2046 'a' ++ error "x"))
  attempt' "2047 b" (putStr (replicate 2047 'b' ++ error "x"))
  attempt' "2047 c, error character" (putStr (replicate 2047 'c' ++ [error "x"]))
  attempt' "2048 d" (putStr (replicate 2048 'd' ++ error "x"))
  attempt' "4094 e" (putStr (replicate 4094 'e' ++ error "x"))
  attempt' "4095 f, error character" (putStr (replicate 4095 'f' ++ [error "x"]))
  attempt' "newline" (putStr ("g\nh" ++ error "x"))
  attempt' "putStrLn" (putStrLn (replicate 3 'i' ++ error "x"))
  attempt' "print" (print [1, 2, error "x" :: Int])
  attempt' "2047 j and a newline" (putStrLn (replicate 2047 'j'))
  -- a line buffer
  hSetBuffering stdout LineBuffering
  attempt' "lines" (putStr ("l\nm\nn" ++ error "x"))
  attempt' "2050 k" (putStr (replicate 2050 'k' ++ error "x"))
  attempt' "line print" (print [3, 4, error "x" :: Int])
  -- no buffer
  hSetBuffering stdout NoBuffering
  attempt' "none" (putStr ("rs" ++ error "x"))
  attempt' "none print" (print [5, 6, error "x" :: Int])
  attempt' "none putStrLn" (putStrLn ("tu" ++ error "x"))
  -- a block buffer of a given size still stages 2047 characters
  attempt' "block 0" (hSetBuffering stdout (BlockBuffering (Just 0)))
  attempt' "block -1" (hSetBuffering stdout (BlockBuffering (Just (-1))))
  hSetBuffering stdout (BlockBuffering (Just 4))
  hGetBuffering stdout >>= print
  attempt' "block 4" (putStr ("vw" ++ error "x"))
  hSetBuffering stdin NoBuffering
  hGetBuffering stdin >>= print
  hSetBuffering stdout (BlockBuffering Nothing)
  -- files
  let p = tmp ++ "/achc-output-partial.txt"
  attempt' "writeFile" (writeFile p ("def" ++ error "x"))
  readFile p >>= putStrLn . ("file: " ++) . runs
  attempt' "withFile 3000 z" (withFile p WriteMode (\h -> hPutStr h (replicate 3000 'z' ++ error "x")))
  readFile p >>= putStrLn . ("file: " ++) . runs
  attempt' "appendFile 5000 y" (appendFile p (replicate 5000 'y' ++ error "x"))
  readFile p >>= putStrLn . ("file: " ++) . runs
  h <- openFile p WriteMode
  hGetBuffering h >>= print
  hSetBuffering h NoBuffering
  attempt' "file none" (hPutStr h ("ab" ++ error "x"))
  hSetBuffering h LineBuffering
  hGetBuffering h >>= print
  attempt' "file lines" (hPutStr h ("l\nm" ++ error "x"))
  attempt' "file hPutStrLn" (hPutStrLn h "n")
  hSetBuffering h (BlockBuffering (Just 2))
  attempt' "file block" (hPutStr h ("op" ++ error "x"))
  attempt' "file hPutChar" (hPutChar h 'q')
  hClose h
  readFile p >>= putStrLn . ("file: " ++) . runs
  attempt' "closed hGetBuffering" (hGetBuffering h >>= print)
  attempt' "closed hSetBuffering" (hSetBuffering h NoBuffering)
  -- standard error
  attempt' "stderr" (hPutStr stderr ("st" ++ error "x"))
  attempt' "stderr hPutStrLn" (hPutStrLn stderr "uv")
  attempt' "stderr line" (hSetBuffering stderr LineBuffering >> hPutStr stderr ("w\nx" ++ error "x"))
  putStrLn "end"
