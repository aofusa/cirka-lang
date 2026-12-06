-- Catching exceptions (FEAT-0145): the handler of the right type, the
-- wrong type going on to an outer handler, SomeException, rethrowing from
-- a handler, try, handle, catches, catchJust, tryJust, evaluate,
-- fromException, mask_ and mapException. `mask` with its restore
-- function needs RankNTypes with type inference inside (FEAT-0143).
import Control.Exception
import Data.IORef

data MyErr = MyErr Int deriving Show

instance Exception MyErr

data Other = Other String deriving Show

instance Exception Other

anything :: SomeException -> IO String
anything e = return ("some " ++ show e)

positive :: MyErr -> Maybe Int
positive (MyErr n) = if n > 0 then Just n else Nothing

main :: IO ()
main = do
  r1 <- catch (throwIO (MyErr 1) >> return "no") (\(MyErr n) -> return ("caught " ++ show n))
  putStrLn r1
  r2 <- catch (catch (throwIO (Other "x") >> return "no") (\(MyErr _) -> return "inner"))
              (\(Other s) -> return ("outer " ++ s))
  putStrLn r2
  r3 <- catch (throwIO (MyErr 3) >> return "no") anything
  putStrLn r3
  r4 <- catch (catch (throwIO (MyErr 4)) (\(MyErr n) -> throwIO (Other (show (n + 1)))))
              (\(Other s) -> return ("rethrown " ++ s))
  putStrLn r4
  t1 <- try (throwIO (MyErr 5)) :: IO (Either MyErr ())
  print t1
  t2 <- try (return 6) :: IO (Either MyErr Int)
  print t2
  handle (\(Other s) -> putStrLn ("handled " ++ s)) (throwIO (Other "h"))
  let hs = [Handler (\(MyErr n) -> return ("myerr " ++ show n)), Handler (\(Other s) -> return ("other " ++ s))]
  c1 <- catches (throwIO (Other "c")) hs
  putStrLn c1
  c2 <- catches (throwIO (MyErr 7)) hs
  putStrLn c2
  c3 <- catches (return "plain") hs
  putStrLn c3
  j1 <- catchJust positive (throwIO (MyErr 8)) (\n -> return (n * 10))
  print j1
  j2 <- try (catchJust positive (throwIO (MyErr 0)) (\n -> return (n * 10)))
  putStrLn (either (\(MyErr n) -> "passed on " ++ show n) show j2)
  j3 <- handleJust positive (\n -> return (n + 1)) (throwIO (MyErr 9))
  print j3
  tj <- tryJust (\(Other s) -> if s == "y" then Just s else Nothing) (throwIO (Other "y"))
  print (tj :: Either String ())
  e1 <- try (evaluate (if length "abc" > 2 then throw (MyErr 10) else 0 :: Int))
  print (either (\(MyErr n) -> n) id e1)
  print (fromException (toException (MyErr 11)) :: Maybe MyErr)
  print (fromException (toException (MyErr 12)) :: Maybe Other)
  putStrLn (displayException (Other "display"))
  m <- catch (evaluate (error "boom" :: Int) >> return "no") (\(ErrorCall msg) -> return msg)
  putStrLn m
  ref <- newIORef (0 :: Int)
  catch (writeIORef ref 1 >> throwIO (MyErr 13)) (\(MyErr _) -> modifyIORef ref (+ 10))
  readIORef ref >>= print
  mask_ (putStrLn "mask_")
  r5 <- try (evaluate (mapException (\(MyErr n) -> Other ("mapped " ++ show n)) (throw (MyErr 14) :: Int)))
  putStrLn (either (\(Other s) -> s) show r5)
  r6 <- try (catch (throwIO (Other "outer type")) (\(MyErr _) -> putStrLn "wrong"))
  putStrLn (either (\(Other s) -> "went on: " ++ s) (const "no") r6)
