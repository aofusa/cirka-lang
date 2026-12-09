{-# LANGUAGE DataKinds, GADTs, KindSignatures, ScopedTypeVariables, TypeOperators, RankNTypes, NoStarIsType #-}
-- ghc: skip
-- Arithmetic of type-level naturals beyond GHC (FEAT-0144,
-- 14-achc-advanced.md §2.9): sums and products compared as polynomials
-- (`Vect` append, as with ghc-typelits-natnormalise), equalities of GADT
-- patterns that refine through arithmetic, improvement, `KnownNat` of a
-- polynomial (as with ghc-typelits-knownnat) and `withKnownNat`.
module Main where

import Data.Proxy
import GHC.TypeNats (SNat, natSing, withKnownNat)
import GHC.TypeLits

data Vect (n :: Nat) a where
  VNil :: Vect 0 a
  VCons :: a -> Vect n a -> Vect (n + 1) a

infixr 5 `VCons`

-- `(n + 1) + m` and `(n + m) + 1` are one polynomial.
append :: Vect n a -> Vect m a -> Vect (n + m) a
append VNil ys = ys
append (VCons x xs) ys = VCons x (append xs ys)

toList :: Vect n a -> [a]
toList VNil = []
toList (VCons x xs) = x : toList xs

-- `n + 1 ~ k + 1` refines `k` to `n`.
vtail :: Vect (n + 1) a -> Vect n a
vtail (VCons _ xs) = xs

-- Exhaustive: `VNil` cannot be `Vect (n + 1) a`.
vhead :: Vect (n + 1) a -> a
vhead (VCons x _) = x

-- `n + 2 ~ k + 1` makes `k` be `n + 1`: the second element exists.
vsecond :: Vect (n + 2) a -> a
vsecond (VCons _ (VCons y _)) = y

vlast :: Vect (n + 1) a -> a
vlast (VCons x VNil) = x
vlast (VCons _ xs@(VCons _ _)) = vlast xs

vzip :: Vect n a -> Vect n b -> Vect n (a, b)
vzip VNil VNil = VNil
vzip (VCons x xs) (VCons y ys) = VCons (x, y) (vzip xs ys)

-- Products: `n * 2` elements from `n` pairs.
flatten :: Vect n (a, a) -> Vect (n * 2) a
flatten VNil = VNil
flatten (VCons (x, y) ps) = VCons x (VCons y (flatten ps))

-- Improvement: `m + 3 ~ 5` decides `m`.
dropThree :: Vect (m + 3) Int -> Vect m Int
dropThree (VCons _ (VCons _ (VCons _ v))) = v

sum2 :: Vect 2 Int -> Int
sum2 (VCons a (VCons b VNil)) = a + b

-- Not exhaustive: `VNil` is missing (W0610).
first :: Vect n a -> a
first (VCons x _) = x

-- `KnownNat` of a polynomial from `KnownNat` of its atoms.
vlength :: forall n a. KnownNat n => Vect n a -> Integer
vlength _ = natVal (Proxy :: Proxy n)

lengths :: forall n m. (KnownNat n, KnownNat m) => Proxy n -> Proxy m -> [Integer]
lengths _ _ =
  [ natVal (Proxy :: Proxy (n + 1))
  , natVal (Proxy :: Proxy (2 * n + m * m + 3))
  , natVal (Proxy :: Proxy ((n + m) ^ 2))
  ]

-- `withKnownNat` makes the dictionary from a singleton.
viaSing :: forall n. SNat n -> Integer
viaSing s = withKnownNat s (natVal (Proxy :: Proxy n) * 100)

main :: IO ()
main = do
  let v = 1 `VCons` 2 `VCons` VNil :: Vect 2 Int
      w = 3 `VCons` VNil
      vw = append v w
  print (toList vw, vhead vw, toList (vtail vw), vsecond vw, vlast vw)
  print (toList (vzip v (VCons "a" (VCons "b" VNil))))
  print (toList (flatten (VCons (1, 2) (VCons (3, 4) VNil))))
  print (sum2 (dropThree (VCons 0 (VCons 0 (VCons 0 (VCons 7 (VCons 8 VNil)))))))
  print (first vw, vlength vw, vlength (append vw vw))
  print (lengths (Proxy :: Proxy 5) (Proxy :: Proxy 3))
  print (natVal (Proxy :: Proxy (2 ^ 64 + 1)))
  print (viaSing (natSing :: SNat 7))
  case someNatVal 6 of
    Just (SomeNat (_ :: Proxy k)) -> print (lengths (Proxy :: Proxy k) (Proxy :: Proxy 1))
    Nothing -> putStrLn "negative"
