-- The results of IO actions and the contents of an `IORef` are not
-- evaluated until they are used, as in GHC (BUG-0048, ADR-138): every
-- undefined value below is bound or stored but never demanded, so the
-- program runs to the end. `evaluate` still evaluates.
import Control.Exception
import Control.Monad (foldM)
import Data.IORef

count :: Int -> Int -> IO Int
count 0 acc = return acc
count n acc = count (n - 1) acc

main :: IO ()
main = do
  _ <- return (error "never" :: Int)
  putStrLn "ok"
  xs <- mapM (\i -> return (10 `div` i)) [1, 0, 2 :: Int]
  putStrLn "mapped"
  print (head xs)
  _ <- count 4 (error "acc")
  putStrLn "done"
  pure (undefined :: Int) >> putStrLn "then"
  mapM_ (\_ -> return (undefined :: Int)) [1, 2 :: Int]
  putStrLn "mapM_"
  s <- foldM (\_ x -> return (if x == 2 then error "two" else x)) 0 [1, 2, 3 :: Int]
  putStrLn "folded"
  print s
  ys <- sequence [return 1, return undefined, return (3 :: Int)]
  print (length ys)
  (_, b) <- (,) <$> return (undefined :: Int) <*> return (2 :: Int)
  print b
  r <- newIORef (undefined :: Int)
  putStrLn "made"
  writeIORef r 1
  readIORef r >>= print
  writeIORef r undefined
  putStrLn "written"
  writeIORef r 2
  readIORef r >>= print
  modifyIORef r (\_ -> error "modified")
  putStrLn "modified"
  writeIORef r 3
  readIORef r >>= print
  writeIORef r (error "never")
  _ <- readIORef r
  putStrLn "ok"
  t <- try (return (undefined :: Int)) :: IO (Either SomeException Int)
  putStrLn (either (const "return: Left") (const "return: Right") t)
  e <- try (evaluate (undefined :: Int)) :: IO (Either SomeException Int)
  putStrLn (either (const "evaluate: Left") (const "evaluate: Right") e)
