{-# LANGUAGE GeneralizedNewtypeDeriving #-}
-- opt-levels: 0 2
-- An `Exception` instance derived for a newtype (GND, BUG-0049): its
-- methods are the representation's, cast, and its `Show` superclass is
-- the newtype's own. `show` under an `Exception` constraint shows an
-- `Outer`; `displayException` is `Inner`'s method and shows an `Inner`.
-- A derived instance may have a head with arguments (E0625 is only for
-- written instances): it shares the representation's type key, so
-- `fromException` finds a `Tagged Bool` at `Tagged Int`, as with GHC.
-- `toException` packs the value with `Inner`'s dictionary: uncaught, it
-- shows as an `Inner`; exit code 1.
import Control.Exception

data Inner = Inner Int deriving Show

instance Exception Inner

newtype Outer = Outer Inner deriving (Show, Exception)

newtype Tagged t = Tagged Inner deriving (Show, Exception)

describe :: Exception e => e -> String
describe e = show e ++ " / " ++ displayException e

main :: IO ()
main = do
  putStrLn (describe (Outer (Inner 1)))
  putStrLn (show (Outer (Inner 1)))
  putStrLn (describe (Inner 2))
  putStrLn (describe (Tagged (Inner 3) :: Tagged Bool))
  print (fmap (const "tagged") (fromException (toException (Tagged (Inner 4) :: Tagged Bool)) :: Maybe (Tagged Int)))
  print (fmap describe (fromException (toException (Outer (Inner 5))) :: Maybe Outer))
  throwIO (Tagged (Inner 6) :: Tagged ())
