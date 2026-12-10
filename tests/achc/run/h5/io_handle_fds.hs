-- ghc: skip
-- The descriptor of a file handle is closed on every path (FEAT-0148):
-- `withFile` and `bracket` close it when the action raises (an `IOError`,
-- another exception, the end of the file), `hGetContents` when it has
-- read the file, `openFile` when the path is a directory; 2000 failing
-- `withFile`s keep no descriptor. aCHC's `Eq Handle` compares descriptors
-- and paths (GHC's compares identities, so this is not a GHC-compared
-- test): a new handle equal to an earlier, closed one got its descriptor,
-- the lowest free one, again. The file is in TMPDIR (or /tmp).
import Control.Exception
import System.Environment (lookupEnv)
import System.IO

failing :: FilePath -> IO ()
failing p = do
  r <- try (withFile p ReadMode (\_ -> ioError (userError "x")))
  either (\e -> const (return ()) (e :: IOException)) return r

main :: IO ()
main = do
  tmp <- fmap (maybe "/tmp" id) (lookupEnv "TMPDIR")
  let p = tmp ++ "/achc-io-handle-fds.txt"
  writeFile p "one\ntwo\n"
  h0 <- openFile p ReadMode
  hClose h0
  let again what = do
        h <- openFile p ReadMode
        hClose h
        putStrLn (what ++ ": " ++ show (h == h0))
  again "open and close"
  failing p
  again "withFile and an IOError"
  r1 <- try (withFile p ReadMode (\_ -> evaluate (1 `div` (0 :: Int))))
  putStrLn (either (\e -> show (e :: ArithException)) show r1)
  again "withFile and an ArithException"
  r2 <- try (withFile p ReadMode (\h -> hGetLine h >> hGetLine h >> hGetLine h))
  putStrLn (either (\e -> drop (length tmp) (show (e :: IOException))) id r2)
  again "withFile and the end of the file"
  r3 <- try (bracket (openFile p ReadMode) hClose (\h -> hGetLine h >>= ioError . userError))
  putStrLn (either (\e -> show (e :: IOException)) id r3)
  again "bracket"
  h <- openFile p ReadMode
  s <- hGetContents h
  putStr s
  again "hGetContents"
  r4 <- try (openFile tmp ReadMode)
  putStrLn (either (\e -> drop (length tmp) (show (e :: IOException))) show r4)
  again "a directory"
  mapM_ (\_ -> failing p) [1 .. 2000 :: Int]
  again "2000 failing withFiles"
