{-# LANGUAGE GADTs, ExistentialQuantification #-}
module Main where

-- Instances of types with a GADT or existential constructor cannot be
-- derived (E0615); a vanilla GADT-syntax type can derive them.
class Eq a where
  (==) :: a -> a -> Bool

(&&) :: Bool -> Bool -> Bool
True && b = b
False && _ = False

data T a where
  TInt :: Int -> T Int
  TAny :: a -> T a
  deriving Eq

data S = forall a. MkS a | Other
  deriving (Eq)

data V a where
  V :: a -> V a
  deriving Eq

main = return ()
