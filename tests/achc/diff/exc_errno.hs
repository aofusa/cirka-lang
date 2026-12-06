-- The kind and the text of the IOError of every errno of Linux (FEAT-0145):
-- aCHC's table of kinds (Cirka.Base.cirkaErrnoType) and strerror give
-- GHC 9.4's errnoToIOError.
import Foreign.C.Error
import System.IO.Error

main :: IO ()
main = mapM_ (\n -> do
    let e = errnoToIOError "loc" (Errno n) Nothing (Just "f")
    putStrLn (show n ++ " " ++ show (ioeGetErrorType e) ++ " | " ++ show e)) [0 .. 133]
