-- `writeIORef` stores the value unevaluated and `readIORef` gives it as it
-- is (BUG-0048): "read" comes before the failure.
import Data.IORef

main :: IO ()
main = do
  r <- newIORef (0 :: Int)
  writeIORef r (error "stored")
  v <- readIORef r
  putStrLn "read"
  print v
