-- max-live: 400
-- A top-level action that is not a function (`main` here, an application
-- of `mapM_`) keeps no actions it has run (BUG-0067): as a CAF it held the
-- first action, which held each next one (its evaluated continuation) with
-- what they built, about 10 objects per element here.
import Control.Monad (when)

main :: IO ()
main = mapM_ (\i -> when (i `mod` 25000 == 0) (print i)) [1 .. 100000 :: Int]
