{-# LANGUAGE GeneralizedNewtypeDeriving #-}
-- The superclasses of an instance derived for a newtype (GND) are the
-- newtype's own instances (BUG-0049): without one, E0608 at the
-- `deriving` clause, as with GHC. The representation's would not do.
import Control.Exception

class Show a => Pretty a where
  pretty :: a -> String

instance Pretty Int where
  pretty = show

newtype Plain = Plain Int deriving Pretty

data Inner = Inner deriving Show

instance Exception Inner

newtype Outer = Outer Inner deriving Exception

main :: IO ()
main = putStrLn (pretty (Plain 1))
