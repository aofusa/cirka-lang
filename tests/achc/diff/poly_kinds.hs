{-# LANGUAGE PolyKinds, DataKinds, KindSignatures, ScopedTypeVariables, FlexibleInstances #-}
module Main where

import Data.Kind (Type)

-- Kind polymorphism (FEAT-0142, 14-achc-advanced.md §2.8): in Core a type
-- argument of an arrow kind at a poly-kinded parameter is `Any`.

-- A poly-kinded proxy.
data Proxy (a :: k) = Proxy

-- Names of types of different kinds.
class Named (a :: k) where
  name :: Proxy a -> String

instance Named Int where name _ = "Int"
instance Named Maybe where name _ = "Maybe"
instance Named Either where name _ = "Either"
instance Named 'True where name _ = "'True"
instance Named '[] where name _ = "'[]"
instance Named [] where name _ = "[]"

data Nat = Z | S Nat

class KnownNat (n :: Nat) where
  natVal :: Proxy n -> Int

instance KnownNat 'Z where natVal _ = 0
instance KnownNat n => KnownNat ('S n) where
  natVal _ = 1 + natVal (Proxy :: Proxy n)

-- A poly-kinded type with a higher-kinded use.
newtype Const a (b :: k) = Const a

getConst :: Const a b -> a
getConst (Const a) = a

-- Kind inference with PolyKinds generalizes: `App f a` works at any kind.
data App f a = App (f a)

unApp :: App f a -> f a
unApp (App x) = x

proxyOf :: f a -> Proxy f
proxyOf _ = Proxy

-- A kind variable under an arrow, instantiated at `Type`, and at
-- `Type -> Type` with a poly-kinded argument.
data T (f :: k -> Type) (a :: k) = T (f a)

tval :: T Maybe Int
tval = T (Just 5)

tproxy :: T Proxy Maybe
tproxy = T Proxy

main :: IO ()
main = do
  putStrLn (name (Proxy :: Proxy Int))
  putStrLn (name (Proxy :: Proxy Maybe))
  putStrLn (name (Proxy :: Proxy Either))
  putStrLn (name (Proxy :: Proxy 'True))
  putStrLn (name (Proxy :: Proxy '[]))
  print (natVal (Proxy :: Proxy ('S ('S ('S 'Z)))))
  print (getConst (Const 'c' :: Const Char Maybe), getConst (Const True :: Const Bool 'Z))
  print (unApp (App (Just 3)) :: Maybe Int)
  putStrLn (name (proxyOf [True]))
  case (tval, tproxy) of
    (T (Just n), T Proxy) -> print n
    _ -> return ()
