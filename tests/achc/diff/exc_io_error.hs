-- IO errors (FEAT-0145, 14-achc-advanced.md §2.2): GHC's IOException
-- record from the files, user errors, fail, the end of standard input
-- (stdin is empty here) and the failed pattern of a do binding, and the
-- System.IO.Error API. Not here: the handle of a failed write, a file
-- handle in GHC (02 §10), and errors that depend on the user running the
-- test (permissions).
import Control.Exception
import System.IO
import System.IO.Error

describe :: IOError -> String
describe e = show e ++ " | " ++ show (ioeGetErrorType e) ++ " | " ++ ioeGetErrorString e
  ++ " | " ++ ioeGetLocation e ++ " | " ++ show (ioeGetFileName e)
  ++ " | " ++ show [isAlreadyExistsError e, isDoesNotExistError e, isAlreadyInUseError e,
                    isFullError e, isEOFError e, isIllegalOperation e, isPermissionError e,
                    isUserError e, isResourceVanishedError e]

attempt :: String -> IO () -> IO ()
attempt name act = do
  r <- tryIOError act
  putStrLn (name ++ ": " ++ either describe (const "ok") r)

withHandle :: String -> IO () -> IO ()
withHandle name act = do
  r <- tryIOError act
  putStrLn (name ++ ": " ++ either (\e -> describe e ++ " | " ++ show (ioeGetHandle e)) (const "ok") r)

-- The text before the location, which GHC gives as an absolute path.
beforeAt :: String -> String
beforeAt s = case s of
  [] -> []
  (' ' : 'a' : 't' : ' ' : _) -> []
  (c : cs) -> c : beforeAt cs

main :: IO ()
main = do
  attempt "readFile missing" (readFile "/nonexistent/achc/file.txt" >>= putStr)
  attempt "readFile dir" (readFile "/" >>= putStr)
  attempt "writeFile missing dir" (writeFile "/nonexistent/achc/out.txt" "x")
  attempt "appendFile missing dir" (appendFile "/nonexistent/achc/out.txt" "x")
  attempt "writeFile dir" (writeFile "/" "x")
  attempt "writeFile full" (writeFile "/dev/full" "x")
  attempt "userError" (ioError (userError "boom"))
  attempt "fail" (fail "failed here")
  attempt "readIO" (readIO "x" >>= print . (+ (1 :: Int)))
  withHandle "readLn" (readLn >>= print . (+ (1 :: Int)))
  withHandle "getLine" (getLine >>= putStrLn)
  withHandle "getChar" (getChar >>= print)
  attempt "getContents" (getContents >>= putStrLn)
  attempt "mkIOError" (ioError (mkIOError doesNotExistErrorType "myLoc" Nothing (Just "my/file")))
  withHandle "mkIOError handle" (ioError (mkIOError eofErrorType "myLoc" (Just stdin) Nothing))
  attempt "mkIOError none" (ioError (mkIOError illegalOperationErrorType "" Nothing Nothing))
  attempt "annotate" (ioError (annotateIOError (userError "u") "annLoc" Nothing (Just "ann/file")))
  attempt "modify" (modifyIOError (\e -> ioeSetErrorString (ioeSetLocation e "newLoc") "new text")
                                  (ioError (userError "old")))
  attempt "setType" (ioError (ioeSetErrorType (userError "t") fullErrorType))
  attempt "setFile" (ioError (ioeSetFileName (userError "t") "set/file"))
  withHandle "setHandle" (ioError (ioeSetHandle (userError "t") stdout))
  r <- tryIOError (do { Just x <- return (Nothing :: Maybe Int); print x })
  case r of
    Left e -> print (beforeAt (show e), isUserError e, ioeGetLocation e, ioeGetFileName e)
    Right () -> putStrLn "no"
  print (map show [alreadyExistsErrorType, doesNotExistErrorType, alreadyInUseErrorType,
                   fullErrorType, eofErrorType, illegalOperationErrorType, permissionErrorType,
                   userErrorType, resourceVanishedErrorType])
  print (userError "a" == userError "a", userError "a" == userError "b",
         doesNotExistErrorType == fullErrorType)
  print (show stdin, show stdout, show stderr)
  print (stdin == stdin, stdin == stdout)
  r2 <- try (ioError (userError "as SomeException"))
  putStrLn (either (\e -> show (e :: SomeException)) (const "no") r2)
  r3 <- catchIOError (ioError (userError "caught by catchIOError") >> return "no") (return . show)
  putStrLn r3
  r4 <- try (tryIOError (evaluate (1 `div` (0 :: Int))))
  putStrLn (either (\e -> "tryIOError passed on: " ++ show (e :: ArithException)) (const "caught") r4)
