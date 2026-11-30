{-# LANGUAGE GeneralizedNewtypeDeriving #-}
-- opt-levels: 0 2
-- An uncaught exception of a newtype deriving `Exception` (FEAT-0145). The
-- methods of the derived instance are those of the representation type,
-- coerced (GND): `toException` packs the value with `Inner`'s dictionary,
-- `fromException` finds it at both types, and the top-level handler,
-- which gets the value unevaluated, shows it as an `Inner`; exit code 1.
import Control.Exception

data Inner = Inner Int deriving Show

instance Exception Inner

newtype Outer = Outer Inner deriving (Show, Exception)

main :: IO ()
main = do
  print (fmap (const "outer") (fromException (toException (Outer (Inner 1))) :: Maybe Outer))
  print (fmap (const "inner") (fromException (toException (Outer (Inner 2))) :: Maybe Inner))
  throwIO (Outer (Inner 3))
