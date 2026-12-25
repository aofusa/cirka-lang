-- ghc: skip
-- A `Nullable (OwnedPtr T)` (= `Maybe (OwnedPtr T)`) is released through
-- the pointer's `free with` (FEAT-0129, 08-ffi.md §7.4): left unused, it
-- is closed at the end of the IO block that holds it, and a value that a
-- later statement consumes is closed when a statement before that raises.
-- The stream writes into a buffer of the program only when it is flushed,
-- which closing does: the buffer shows whether it was closed. The stream is
-- made fully buffered, as glibc's memory streams are and Darwin's are not. A program
-- type around the pointer without instances has none in a `Maybe` either:
-- W0305 names that type (.warn).
module Main where

import Cirka.Extern
import Cirka.Ownership (Release (..), returnL)
import Control.Exception
import Data.Char (ord)
import Foreign.C.String (CString, newCString, peekCString)
import Foreign.C.Types (CInt, CSize)
import Foreign.Marshal.Alloc (callocBytes, free)
import Foreign.Ptr (nullPtr)

extern "C" where
  type CFile
  fmemopen :: CString -> CSize -> CString -> IO (Nullable (OwnedPtr CFile)) free with fclose
  fclose :: OwnedPtr CFile %1 -> IO CInt
  fputc :: CInt -> BorrowedPtr CFile -> IO CInt
  setvbuf :: BorrowedPtr CFile -> CString -> CInt -> CSize -> IO CInt

-- A stream into the 64 bytes at `buf`, which start zeroed (an empty
-- string until the stream is flushed).
stream :: CString -> IO (Maybe (OwnedPtr CFile))
stream buf = do
  m <- newCString "w"
  r <- fmemopen buf 64 m
  free m
  fullyBuffered r

-- Full buffering (`_IOFBF`, 0 in both C libraries), as glibc gives a
-- memory stream: Darwin's `fmemopen` (FreeBSD's) turns buffering off, so
-- the buffer would show the text before the stream is closed.
fullyBuffered :: Maybe (OwnedPtr CFile) %1 -> IO (Maybe (OwnedPtr CFile))
fullyBuffered r = case r of
  Nothing -> returnL Nothing
  Just f -> do
    (f, _) <- withBorrowedIO f (\h -> setvbuf h nullPtr 0 1024)
    returnL (Just f)

writeAll :: String -> BorrowedPtr r CFile -> BorrowIO r ()
writeAll s h = mapM_ (\c -> fputc (fromIntegral (ord c)) h) s

-- Writes to the stream, which keeps it until it is flushed.
write :: String -> Maybe (OwnedPtr CFile) %1 -> IO (Maybe (OwnedPtr CFile))
write s r = case r of
  Nothing -> returnL Nothing
  Just f -> do
    (f, ()) <- withBorrowedIO f (writeAll s)
    returnL (Just f)

-- What the stream flushed into the buffer, which is then freed.
flushed :: CString -> IO String
flushed buf = do
  s <- peekCString buf
  free buf
  return s

unused :: CString -> IO ()
unused buf = do
  r <- stream buf
  r <- write "closed at the end of the block" r
  s <- peekCString buf
  putStrLn ("before the end: " ++ show s)

guarded :: CString -> IO ()
guarded buf = do
  r <- stream buf
  r <- write "closed by the exception" r
  _ <- throwIO (userError "boom")
  release r

type Conn :: LType
data Conn = Conn (OwnedPtr CFile)

wrapped :: CString -> IO ()
wrapped buf = do
  r <- stream buf
  c <- case r of
    Nothing -> returnL Nothing
    Just f -> returnL (Just (Conn f))
  putStrLn "wrapped"
  case c of
    Nothing -> putStrLn "no stream"
    Just (Conn f) -> do
      n <- fclose f
      putStrLn ("fclose: " ++ show n)

main :: IO ()
main = do
  b1 <- callocBytes 64
  unused b1
  s1 <- flushed b1
  putStrLn ("after the block: " ++ show s1)
  b2 <- callocBytes 64
  e <- try (guarded b2)
  case e of
    Left x -> putStrLn ("caught " ++ show (x :: IOException))
    Right () -> putStrLn "no exception"
  s2 <- flushed b2
  putStrLn ("after the exception: " ++ show s2)
  b3 <- callocBytes 64
  wrapped b3
  free b3
