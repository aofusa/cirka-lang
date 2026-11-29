{-# LANGUAGE GADTs #-}
module Main where

-- The kinds of a parameter refined by GADT equalities must agree (E0603,
-- as GHC): in the equalities, in the fields and in the declared kind.
data K a where
  K1 :: K Maybe
  K2 :: K Int

data L f where
  L1 :: f Int -> L f
  L2 :: L Int

data M a where
  M1 :: (a ~ Maybe) => M a
  M2 :: a -> M a

data N :: Type -> Type where
  N1 :: N Maybe

main = return ()
