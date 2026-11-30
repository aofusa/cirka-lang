-- `throw` in pure code (FEAT-0145): the exception is raised where the
-- value is demanded, not where it is built, and the uncaught one is shown
-- with `showsPrec 0`; exit code 1
import Control.Exception

data Shape = Circle Double | Square Double

data BadShape = BadShape String (Maybe Int)
  deriving Show

instance Exception BadShape

area :: Shape -> Double
area (Circle r) = 3 * r * r
area (Square s)
  | s < 0 = throw (BadShape "negative side" (Just 3))
  | otherwise = s * s

main :: IO ()
main = do
  let shapes = [Circle 1, Square 2, Square (-1), Circle 2]
      areas = map area shapes
  -- Neither the length nor the other elements demand the third area.
  print (length areas)
  print (take 2 areas)
  print (areas !! 3)
  let pairs = zip [1 :: Int ..] areas
  print (map fst pairs)
  putStrLn "summing"
  print (sum areas)
  putStrLn "not reached"
