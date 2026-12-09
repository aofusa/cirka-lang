{-# LANGUAGE PolyKinds, KindSignatures #-}
module Main where

import Data.Kind (Type)

-- A kind variable under an arrow (`f :: k -> Type`) instantiated at a kind
-- of type constructors (`k := Type -> Type`): Core cannot represent the
-- argument (E0624, 14-achc-advanced.md §2.8).
data T (f :: k -> Type) (a :: k) = T (f a)

data App2 (g :: Type -> Type) = App2 (g Int)

z :: T App2 Maybe
z = T (App2 (Just 2))

main :: IO ()
main = case z of
  T (App2 (Just m)) -> print m
  _ -> return ()
