{-# LANGUAGE TypeOperators, DataKinds, ExplicitNamespaces, KindSignatures, GADTs #-}
module Main where

-- `type` in import and export lists (ExplicitNamespaces, FEAT-0142): the
-- type family `++` and the value `++` of module `Ops` are imported apart.

import Prelude hiding ((++))
import Ops (type (++), type (:+:)(..), (++), Lst(..))
import Data.Kind (type Type)

data HL (ts :: [Type]) where
  HN :: HL '[]
  HC :: t -> HL ts -> HL (t ': ts)

happ :: HL xs -> HL ys -> HL (xs ++ ys)
happ HN ys = ys
happ (HC x xs) ys = HC x (happ xs ys)

hlen :: HL ts -> Int
hlen HN = 0
hlen (HC _ r) = 1 + hlen r

main :: IO ()
main = do
  print (Lst [1] ++ Lst [2, 3])
  print (L 1 :: Int :+: Bool)
  print (hlen (happ (HC 'a' HN) (HC True (HC () HN))))
