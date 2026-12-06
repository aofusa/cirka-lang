{-# LANGUAGE BangPatterns #-}
-- The hand-written strict loop of io_after_effect_catch.hs.
import Control.Exception
import Data.IORef

loop :: IORef Int -> Int -> Int -> IO ()
loop !r !i !acc
  | i > 1000 = print acc
  | otherwise = do
      writeIORef r i
      if i `mod` 100 == 0 then print acc else return ()
      loop r (i + 1) (acc + i)

main :: IO ()
main = do
  r <- newIORef 0
  catch (loop r 0 0) (\e -> putStrLn ("caught " ++ show (e :: ArithException)))
  readIORef r >>= print
