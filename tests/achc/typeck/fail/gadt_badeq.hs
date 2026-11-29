{-# LANGUAGE GADTs #-}
module Main where

-- An equality of a constructor context needs a parameter without another
-- equality or a variable of the constructor on one side (E0624).
data T a where
  Twice :: (a ~ Int, a ~ Bool) => a -> T a
  Closed :: (Int ~ Bool) => T a
  Fine :: (b ~ Int) => b -> T a

main = return ()
