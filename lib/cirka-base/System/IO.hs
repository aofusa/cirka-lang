-- | Standard input and output and files (base's System.IO): the three
-- standard handles, whole-file operations, and file handles (FEAT-0148,
-- 09-libraries.md §1.2). A file handle reads ahead in chunks of whole
-- characters; `hGetContents` reads the bytes eagerly and closes the handle
-- (GHC closes it when the lazy string reaches the end, and before that it
-- is semi-closed). Malformed UTF-8 fails as in GHC (BUG-0061): the read
-- that reaches it raises an `InvalidArgument` error and takes nothing, so
-- the sequence stays unread (a failed `hGetLine` or `hGetContents'` leaves
-- the characters before it too). Writing commits the characters with the
-- handle's buffering mode as GHC does (BUG-0063; Cirka.Base's `putStr`);
-- what is committed to a file is written at once. `ReadWriteMode`,
-- seeking, binary mode and GHC's file locks are not supported (02 §10).
module System.IO
  ( IO, FilePath, Handle, IOMode(..), putChar, putStr, putStrLn, print, getChar, getLine
  , getContents, interact, readIO, readLn, readFile, writeFile, appendFile, module System.IO
  ) where

import Cirka.Base
import Cirka.Prim
import Control.Exception (bracket, catch)

-- `Handle` is Cirka.Base's (the standard handles, which `IOError`s name).
stdin, stdout, stderr :: Handle
stdin = Stdin
stdout = Stdout
stderr = Stderr

data BufferMode = NoBuffering | LineBuffering | BlockBuffering (Maybe Int)
  deriving (Eq, Ord, Show, Read)

-- | Opens the file. A directory cannot be opened (GHC's `inappropriate
-- type`); `ReadWriteMode` is an `UnsupportedOperation` error.
openFile :: FilePath -> IOMode -> IO Handle
openFile p m = case m of
  ReadMode -> cirkaOpen p m 0
  WriteMode -> cirkaOpen p m 1
  AppendMode -> cirkaOpen p m 2
  ReadWriteMode ->
    ioError (IOError Nothing UnsupportedOperation "openFile" "ReadWriteMode is not supported"
                     Nothing (Just p))

cirkaOpen :: FilePath -> IOMode -> Int -> IO Handle
cirkaOpen p m k = do
  cirkaCheckPath "openFile" p
  fd <- primFsOpen p k
  if fd < 0 then ioError (cirkaErrnoError "openFile" (negate fd) Nothing (Just p)) else do
    kind <- primFdKind fd
    if kind == 2
      then do
        _ <- primFdClose fd
        ioError (IOError Nothing InappropriateType "openFile" "is a directory" Nothing (Just p))
      else do
        buf <- primNewIORef []
        open <- primNewIORef True
        mode <- primNewIORef 2
        return (CirkaFileHandle (CirkaFile p m fd buf open mode))

-- | Runs the action with the file open and closes it afterwards, also when
-- the action raises. As GHC 9.4, an `IOError` of the opening, the action
-- or the closing gets the location `withFile` and the file's path.
withFile :: FilePath -> IOMode -> (Handle -> IO r) -> IO r
withFile p m act =
  bracket (openFile p m) hClose act `catch` \e ->
    ioError (e { ioe_location = "withFile", ioe_filename = Just p })

-- | Closes the handle (a closed one stays closed). The standard handles
-- stay open: closing standard output flushes it.
hClose :: Handle -> IO ()
hClose h = case h of
  CirkaFileHandle f -> do
    open <- cirkaIsOpen f
    if not open then return () else do
      cirkaSetClosed f
      r <- primFdClose (cirkaFileFd f)
      if r < 0 then ioError (cirkaHandleError "hClose" (negate r) h f) else return ()
  Stdout -> primFlush
  _ -> return ()

-- | The buffering mode with which `hPutStr` and `hPutChar` commit their
-- characters (BUG-0063). Standard output is flushed at exit, before
-- reading input, by `hFlush`, and after each commit in line mode or
-- without a buffer; a file has no buffer of its own. The modes of standard
-- input are kept and do not change how it is read.
hSetBuffering :: Handle -> BufferMode -> IO ()
hSetBuffering h mode = do
  case h of
    CirkaFileHandle f -> cirkaOpenFile "hSetBuffering" h f
    _ -> return ()
  m <- case mode of
    NoBuffering -> return 0
    LineBuffering -> return 1
    BlockBuffering Nothing -> return 2
    BlockBuffering (Just n) ->
      if n <= 0
        then ioError (IOError (Just h) InvalidArgument "hSetBuffering"
                        ("illegal buffer size " ++ showsPrec 9 n "") Nothing (Just (cirkaHandleName h)))
        else return (negate n)
  case h of
    CirkaFileHandle f -> primWriteIORef (cirkaFileBuffering f) m
    Stdin -> primSetStdMode 0 m
    Stdout -> primSetStdMode 1 m
    Stderr -> primSetStdMode 2 m

-- | The buffering mode: GHC's defaults are a line buffer for a terminal
-- and a block buffer otherwise (standard input and output), none for
-- standard error, and a block buffer for a file.
hGetBuffering :: Handle -> IO BufferMode
hGetBuffering h = do
  m <- case h of
    CirkaFileHandle f -> cirkaOpenFile "hGetBuffering" h f >> primReadIORef (cirkaFileBuffering f)
    Stdin -> primStdMode 0
    Stdout -> primStdMode 1
    Stderr -> primStdMode 2
  return (case m of
    0 -> NoBuffering
    1 -> LineBuffering
    2 -> BlockBuffering Nothing
    _ -> BlockBuffering (Just (negate m)))

-- | Flushes standard output; a file handle has no buffer to flush.
hFlush :: Handle -> IO ()
hFlush h = case h of
  CirkaFileHandle f -> cirkaWriting "hFlush" h f
  Stdin -> cirkaIllegal "hFlush" h "handle is not open for writing"
  _ -> primFlush

-- | Whether standard input is at its end.
isEOF :: IO Bool
isEOF = primPeekByte >>= \b -> return (b < 0)

hPutStr :: Handle -> String -> IO ()
hPutStr h s = cirkaPut h s 0

-- | `hPutStr` of the string and a newline, which GHC commits together.
hPutStrLn :: Handle -> String -> IO ()
hPutStrLn h s = cirkaPut h s 1

hPrint :: Show a => Handle -> a -> IO ()
hPrint h x = hPutStrLn h (show x)

hPutChar :: Handle -> Char -> IO ()
hPutChar h c = c `seq` case h of
  Stdout -> cirkaStdPutChar 1 c
  Stderr -> cirkaStdPutChar 2 c
  CirkaFileHandle f -> do
    cirkaWriting "hPutChar" h f
    m <- primReadIORef (cirkaFileBuffering f)
    r <- primPutCharTo (cirkaFileFd f) m c
    if r == 0 then return () else ioError (cirkaPutError "hPutChar" "hPutChar" h (cirkaFilePath f) r)
  Stdin -> cirkaIllegal "hPutChar" h "handle is not open for writing"

-- | `hPutStr` (and a newline when `nl` is 1) with the handle's buffering.
cirkaPut :: Handle -> String -> Int -> IO ()
cirkaPut h s nl = case h of
  Stdout -> cirkaStdPut 1 s nl
  Stderr -> cirkaStdPut 2 s nl
  CirkaFileHandle f -> do
    cirkaWriting "hPutStr" h f
    m <- primReadIORef (cirkaFileBuffering f)
    r <- primPutText (cirkaFileFd f) m nl s
    if r == 0 then return ()
      else ioError (cirkaPutError "hPutStr" (cirkaCommitLoc m) h (cirkaFilePath f) r)
  Stdin -> cirkaIllegal "hPutStr" h "handle is not open for writing"

-- | One line without its newline; at the end of the file, `EOF` (the last
-- line may lack a newline).
hGetLine :: Handle -> IO String
hGetLine h = case h of
  CirkaFileHandle f -> do
    cirkaReading "hGetLine" h f
    more <- cirkaFill "hGetLine" h f
    if more then cirkaFileLine h f "" else cirkaFileEOF "hGetLine" h f
  Stdin -> getLine
  _ -> cirkaIllegal "hGetLine" h "handle is not open for reading"

hGetChar :: Handle -> IO Char
hGetChar h = case h of
  CirkaFileHandle f -> do
    cirkaReading "hGetChar" h f
    more <- cirkaFill "hGetChar" h f
    buf <- primReadIORef (cirkaFileBuf f)
    case buf of
      (c : rest) | more ->
        if cirkaIsMark c then ioError (cirkaFileDecodeError "hGetChar" h f c)
          else primWriteIORef (cirkaFileBuf f) rest >> return c
      _ -> cirkaFileEOF "hGetChar" h f
  Stdin -> getChar
  _ -> cirkaIllegal "hGetChar" h "handle is not open for reading"

-- | Whether the handle is at the end of its input.
hIsEOF :: Handle -> IO Bool
hIsEOF h = case h of
  CirkaFileHandle f -> do
    cirkaReading "hIsEOF" h f
    more <- cirkaFill "hIsEOF" h f
    return (not more)
  Stdin -> isEOF
  _ -> cirkaIllegal "hIsEOF" h "handle is not open for reading"

-- | The rest of the input, whose bytes are read now and decoded as the
-- string is used (GHC reads them lazily); the handle is then closed, as GHC
-- closes it at the end of the string or at a malformed sequence, where the
-- string fails.
hGetContents :: Handle -> IO String
hGetContents h = case h of
  CirkaFileHandle f -> do
    cirkaReading "hGetContents" h f
    cirkaFileRest "hGetContents" h f
  Stdin -> getContents
  _ -> cirkaIllegal "hGetContents" h "handle is not open for reading"

-- | The rest of the input, read and decoded now; the handle is then
-- closed. At a malformed sequence it fails and reads nothing (GHC 9.4).
hGetContents' :: Handle -> IO String
hGetContents' h = case h of
  CirkaFileHandle f -> do
    cirkaReading "hGetContents'" h f
    buf <- primReadIORef (cirkaFileBuf f)
    s <- if any cirkaIsMark buf then return buf else do
      b <- primFdRead (cirkaFileFd f) (negate 1)
      e <- primErrno
      if e /= 0 then ioError (cirkaHandleError "hGetContents'" e h f)
        else return (buf ++ primUnpackText b cirkaMark)
    if not (any cirkaIsMark s)
      then do
        cirkaSetClosed f
        _ <- primFdClose (cirkaFileFd f)
        return s
      else case break cirkaIsMark s of
        (pre, m : _) -> do
          primWriteIORef (cirkaFileBuf f) (pre ++ [m])
          ioError (cirkaFileDecodeError "hGetContents'" h f m)
        (pre, []) -> return pre
  Stdin -> do
    s <- cirkaStdinContents "hGetContents'"
    length s `seq` return s
  _ -> cirkaIllegal "hGetContents'" h "handle is not open for reading"

-- | The whole file, read and decoded now (GHC 9.4: `withFile` and
-- `hGetContents'`, whose failures `withFile` names).
readFile' :: FilePath -> IO String
readFile' p = withFile p ReadMode hGetContents'

hIsOpen :: Handle -> IO Bool
hIsOpen h = case h of
  CirkaFileHandle f -> cirkaIsOpen f
  _ -> return True

hIsClosed :: Handle -> IO Bool
hIsClosed h = case h of
  CirkaFileHandle f -> fmap not (cirkaIsOpen f)
  _ -> return False

hIsReadable :: Handle -> IO Bool
hIsReadable h = case h of
  CirkaFileHandle f -> cirkaOpenFile "hIsReadable" h f >> return (cirkaFileMode f == ReadMode)
  Stdin -> return True
  _ -> return False

hIsWritable :: Handle -> IO Bool
hIsWritable h = case h of
  CirkaFileHandle f -> cirkaOpenFile "hIsWritable" h f >> return (cirkaFileMode f /= ReadMode)
  Stdin -> return False
  _ -> return True

-- | GHC's error of the operation `loc` on a handle in the wrong state.
cirkaIllegal :: String -> Handle -> String -> IO a
cirkaIllegal loc h d =
  ioError (IOError (Just h) IllegalOperation loc d Nothing (Just (cirkaHandleName h)))

-- | The failure of the operation `loc` on the file with the errno.
cirkaHandleError :: String -> Int -> Handle -> CirkaFile -> IOError
cirkaHandleError loc e h f = cirkaErrnoError loc e (Just h) (Just (cirkaFilePath f))

cirkaFileEOF :: String -> Handle -> CirkaFile -> IO a
cirkaFileEOF loc h f = ioError (IOError (Just h) EOF loc "" Nothing (Just (cirkaFilePath f)))

-- | A malformed sequence in the text read ahead (BUG-0061): a character
-- past U+10FFFF, 0x110000 + the sequence's first byte, which ends the text
-- (the reads fail there and do not take it).
cirkaMark :: Int -> String
cirkaMark b = [primCharChr (0x110000 + b)]

cirkaIsMark :: Char -> Bool
cirkaIsMark c = primCharOrd c > 0x10FFFF

-- | GHC's error of the operation `loc` at the malformed sequence `m` (its
-- mark) of the file.
cirkaFileDecodeError :: String -> Handle -> CirkaFile -> Char -> IOError
cirkaFileDecodeError loc h f m =
  cirkaDecodeError loc (Just h) (cirkaFilePath f) (primCharOrd m - 0x110000)

cirkaIsOpen :: CirkaFile -> IO Bool
cirkaIsOpen f = primReadIORef (cirkaFileOpen f)

-- | Marks the file closed and drops the text read ahead.
cirkaSetClosed :: CirkaFile -> IO ()
cirkaSetClosed f = primWriteIORef (cirkaFileOpen f) False >> primWriteIORef (cirkaFileBuf f) []

-- | The operation `loc` needs the file open.
cirkaOpenFile :: String -> Handle -> CirkaFile -> IO ()
cirkaOpenFile loc h f = do
  open <- cirkaIsOpen f
  if open then return () else cirkaIllegal loc h "handle is closed"

cirkaReading, cirkaWriting :: String -> Handle -> CirkaFile -> IO ()
cirkaReading loc h f = do
  cirkaOpenFile loc h f
  if cirkaFileMode f == ReadMode then return ()
    else cirkaIllegal loc h "handle is not open for reading"
cirkaWriting loc h f = do
  cirkaOpenFile loc h f
  if cirkaFileMode f == ReadMode then cirkaIllegal loc h "handle is not open for writing"
    else return ()

-- | Whether text is read ahead: the buffer, refilled from the descriptor
-- (64 KiB of whole characters, decoded as they are used) when it is empty;
-- `False` at the end.
cirkaFill :: String -> Handle -> CirkaFile -> IO Bool
cirkaFill loc h f = do
  buf <- primReadIORef (cirkaFileBuf f)
  case buf of
    (_ : _) -> return True
    [] -> do
      b <- primFdReadText (cirkaFileFd f) 65536
      e <- primErrno
      case primUnpackText b cirkaMark of
        s@(_ : _) -> primWriteIORef (cirkaFileBuf f) s >> return True
        [] -> if e == 0 then return False else ioError (cirkaHandleError loc e h f)

-- | The rest of a line after `pre`, from a buffer that is not empty. At a
-- malformed sequence it fails and reads nothing of the line (GHC's
-- `hGetLine` leaves the characters it decoded before it in its buffer).
cirkaFileLine :: Handle -> CirkaFile -> String -> IO String
cirkaFileLine h f pre = do
  buf <- primReadIORef (cirkaFileBuf f)
  case break (\c -> c == '\n' || cirkaIsMark c) buf of
    (l, '\n' : rest) -> primWriteIORef (cirkaFileBuf f) rest >> return (pre ++ l)
    (_, m : _) -> do
      primWriteIORef (cirkaFileBuf f) (pre ++ buf)
      ioError (cirkaFileDecodeError "hGetLine" h f m)
    (l, []) -> do
      primWriteIORef (cirkaFileBuf f) []
      more <- cirkaFill "hGetLine" h f
      if more then cirkaFileLine h f (pre ++ l) else return (pre ++ l)

-- | The text read ahead and the rest of the file, whose bytes are read now
-- and decoded as the string is used; the string fails at a malformed
-- sequence (`loc`). The handle is closed.
cirkaFileRest :: String -> Handle -> CirkaFile -> IO String
cirkaFileRest loc h f = do
  buf <- primReadIORef (cirkaFileBuf f)
  let bad m = throw (cirkaFileDecodeError loc h f m)
  (rest, e) <- if any cirkaIsMark buf then return ([], 0) else do
    b <- primFdRead (cirkaFileFd f) (negate 1)
    e <- primErrno
    return (primUnpackText b (\c -> bad (primCharChr (0x110000 + c))), e)
  cirkaSetClosed f
  _ <- primFdClose (cirkaFileFd f)
  if e /= 0 then ioError (cirkaHandleError loc e h f) else return (cirkaUnmark bad buf rest)

-- | The text read ahead, where a malformed sequence's mark fails (`bad`),
-- and then `rest`.
cirkaUnmark :: (Char -> String) -> String -> String -> String
cirkaUnmark bad (c : cs) rest
  | cirkaIsMark c = bad c
  | otherwise = c : cirkaUnmark bad cs rest
cirkaUnmark _ [] rest = rest
