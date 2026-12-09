{-# LANGUAGE TypeFamilies #-}
module Main where

-- A given equality needs a type variable of the signature on one side
-- (E0624); with one, it is solved for that variable.
type family F a
type instance F Int = Bool

needsVar :: (F a ~ Bool) => a -> F a
needsVar _ = True

solved :: (F a ~ b) => a -> b -> F a
solved _ y = y

wrong :: (b ~ Int) => b -> Bool
wrong x = x

main = return ()
