-- evaluate and precise exceptions (FEAT-0145, ADR-134): a write before a
-- failing demand inside catch is kept (the review's g1 and g3 shapes);
-- evaluate forces to weak head normal form when the action runs, not when
-- it is built. Not here: `return ⊥` and `writeIORef r ⊥`, which aCHC
-- evaluates when the action runs (BUG-0048).
import Control.Exception
import Data.IORef

data E = E Int deriving Show

instance Exception E

number :: Either E Int -> Int
number = either (\(E n) -> n) id

main :: IO ()
main = do
  r <- newIORef (0 :: Int)
  let x = throw (E 1) :: Int
  catch (writeIORef r 9 >> print x) (\(E n) -> putStrLn ("caught " ++ show n))
  readIORef r >>= print
  catch (writeIORef r 1 >> evaluate x >> putStrLn "not reached") (\(E n) -> putStrLn ("caught " ++ show n))
  readIORef r >>= print
  _ <- evaluate (Just (throw (E 2) :: Int))
  putStrLn "whnf only"
  let act = evaluate (throw (E 3) :: Int)
  putStrLn "built"
  res <- try act
  print (number res)
  res2 <- try (putStrLn "before length" >> evaluate (length [1, 2, throw (E 4) :: Int]))
  print (number res2)
  res3 <- try (putStrLn "before sum" >> evaluate (sum [1, 2, throw (E 5)] :: Int))
  print (number res3)
  catch (evaluate (throw (E 6) `seq` ()) >> putStrLn "no") (\(E n) -> putStrLn ("seq " ++ show n))
  a <- try (evaluate (1 `div` (0 :: Int)))
  case a of
    Left DivideByZero -> putStrLn "divide by zero caught"
    Left e -> putStrLn ("other arith " ++ show e)
    Right v -> print v
  counter <- newIORef (0 :: Int)
  let loop i = if i == 3 then throwIO (E i) else modifyIORef counter (+ 1) >> loop (i + 1)
  res4 <- try (loop (0 :: Int))
  print (number (fmap (const 0) res4))
  readIORef counter >>= print
