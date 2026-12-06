-- Releasing on the exception path (FEAT-0145): bracket, bracket_,
-- bracketOnError, finally and onException run their release exactly once,
-- on the normal path and when the use raises; an exception in the release
-- replaces the use's; nested brackets release from the inside out.
import Control.Exception
import Data.IORef

data Boom = Boom String deriving Show

instance Exception Boom

report :: Either Boom Int -> IO ()
report (Left (Boom s)) = putStrLn ("caught " ++ s)
report (Right v) = putStrLn ("result " ++ show v)

main :: IO ()
main = do
  r1 <- bracket (putStrLn "acquire 1" >> return 1)
                (\x -> putStrLn ("release " ++ show x))
                (\x -> putStrLn ("use " ++ show x) >> return (x + 1))
  print (r1 :: Int)
  r2 <- try (bracket (putStrLn "acquire 2" >> return 2)
                     (\x -> putStrLn ("release " ++ show x))
                     (\x -> putStrLn ("use " ++ show x) >> throwIO (Boom "in use") >> return x))
  report r2
  r3 <- try (bracket (return 3) (\_ -> throwIO (Boom "in release")) (\x -> return (x * 2)))
  report r3
  r4 <- try (bracket (return 4) (\_ -> throwIO (Boom "release wins"))
                     (\x -> throwIO (Boom "use loses") >> return x))
  report r4
  bracket_ (putStrLn "in") (putStrLn "out") (putStrLn "middle")
  r5 <- try ((putStrLn "body" >> throwIO (Boom "finally body") >> return 5) `finally` putStrLn "finalizer")
  report r5
  putStrLn "fine" `finally` putStrLn "finalizer 2"
  putStrLn "quiet" `onException` putStrLn "not printed"
  r6 <- try ((throwIO (Boom "oe") >> return 6) `onException` putStrLn "onException ran")
  report r6
  r7 <- bracketOnError (return 7) (\_ -> putStrLn "not printed") (\x -> return (x + 1))
  print (r7 :: Int)
  r8 <- try (bracketOnError (return 8) (\x -> putStrLn ("error release " ++ show x))
                            (\x -> throwIO (Boom "boe") >> return x))
  report r8
  counter <- newIORef (0 :: Int)
  r9 <- try (bracket (return "outer") (\n -> putStrLn ("release " ++ n)) (\_ ->
          bracket (return "inner") (\n -> putStrLn ("release " ++ n)) (\_ ->
            modifyIORef counter (+ 1) >> throwIO (Boom "nested") >> return 9)))
  report r9
  readIORef counter >>= print
  r10 <- try (bracket (return ()) (\_ -> putStrLn "released after div")
                      (\_ -> evaluate (10 `div` (0 :: Int))))
  case r10 of
    Left e -> putStrLn ("arith: " ++ show (e :: ArithException))
    Right v -> print v
  r11 <- try (bracket (return ()) (\_ -> putStrLn "released after error")
                      (\_ -> evaluate (error "inside" :: Int)))
  case r11 of
    Left (ErrorCall s) -> putStrLn ("error: " ++ s)
    Right v -> print v
