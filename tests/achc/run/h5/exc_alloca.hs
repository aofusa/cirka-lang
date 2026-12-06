-- ghc: skip
-- skip-backend: interp
-- allocaBytes frees its memory also when an exception leaves the action
-- (FEAT-0145, plan §3.7; alloca, with and the withC* helpers go through
-- it). The C side (exc_alloca.c) reads the bytes that glibc's malloc has
-- mapped: a block of 4 MiB is mapped while the action runs, and no longer
-- after the exception is caught. Native only: the interpreter shares its
-- malloc with the other tests of the process.
import Control.Exception
import Foreign.Marshal.Alloc (allocaBytes)

foreign import ccall unsafe "exc_alloca_mapped" mappedBytes :: IO Int

data E = E deriving Show

instance Exception E

main :: IO ()
main = do
  before <- mappedBytes
  r <- try (allocaBytes (4 * 1024 * 1024) (\_ -> do
         inside <- mappedBytes
         putStrLn ("mapped inside: " ++ show (inside - before >= 4 * 1024 * 1024))
         throwIO E))
  putStrLn (either (\E -> "caught") (const "no exception") r)
  after <- mappedBytes
  putStrLn ("mapped after: " ++ show (after - before))
