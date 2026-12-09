{-# LANGUAGE DataKinds, GADTs, KindSignatures, TypeFamilies, TypeOperators #-}
module Main where

-- Promoted constructors as indices (FEAT-0142, 14-achc-advanced.md §2.8).
data Nat = Z | S Nat

-- Length-indexed vectors.
data Vec (n :: Nat) a where
  VNil  :: Vec 'Z a
  VCons :: a -> Vec n a -> Vec ('S n) a

vhead :: Vec ('S n) a -> a
vhead (VCons x _) = x

vtail :: Vec ('S n) a -> Vec n a
vtail (VCons _ xs) = xs

vtoList :: Vec n a -> [a]
vtoList VNil = []
vtoList (VCons x xs) = x : vtoList xs

vmap :: (a -> b) -> Vec n a -> Vec n b
vmap _ VNil = VNil
vmap f (VCons x xs) = VCons (f x) (vmap f xs)

-- Complete without the mixed equations: the first column refines `n`.
vzip :: Vec n a -> Vec n b -> Vec n (a, b)
vzip VNil VNil = VNil
vzip (VCons x xs) (VCons y ys) = VCons (x, y) (vzip xs ys)

-- A closed type family over a promoted kind, named by an operator.
type family (m :: Nat) + (n :: Nat) :: Nat where
  'Z + n = n
  'S m + n = 'S (m + n)

vappend :: Vec m a -> Vec n a -> Vec (m + n) a
vappend VNil ys = ys
vappend (VCons x xs) ys = VCons x (vappend xs ys)

-- Singletons.
data SNat (n :: Nat) where
  SZ :: SNat 'Z
  SS :: SNat n -> SNat ('S n)

replicateV :: SNat n -> a -> Vec n a
replicateV SZ _ = VNil
replicateV (SS n) x = VCons x (replicateV n x)

-- A promoted `Bool` as a phantom index; unticked when no type has the
-- name.
data Door (open :: Bool) = Door String

openDoor :: Door False -> Door 'True
openDoor (Door n) = Door n

doorName :: Door b -> String
doorName (Door n) = n

-- A class over a promoted kind.
data Flag (b :: Bool) = Flag

class KnownBool (b :: Bool) where
  boolVal :: Flag b -> Bool

instance KnownBool 'True where
  boolVal _ = True

instance KnownBool 'False where
  boolVal _ = False

type family Not (b :: Bool) :: Bool where
  Not 'True = 'False
  Not 'False = 'True

main :: IO ()
main = do
  let v = VCons 1 (VCons 2 (VCons (3 :: Int) VNil))
  print (vhead v, vtoList (vtail v))
  print (vtoList (vmap (* 10) v))
  print (vtoList (vzip v (vmap show v)))
  print (vtoList (vappend v v))
  print (vtoList (replicateV (SS (SS (SS SZ))) 'x'))
  putStrLn (doorName (openDoor (Door "front")))
  print (boolVal (Flag :: Flag 'True), boolVal (Flag :: Flag (Not 'True)))
