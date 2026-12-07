-- Superclasses of multi-parameter classes (FEAT-0143, the shape of GHC's
-- tcrun016): `Environment e l t` has the superclass `Domain e l`, which
-- has `Eq l`. A signature's context gives both through the chain, and
-- the functional dependencies fix the types of the methods used at the
-- superclass.
{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances #-}
module Main where

class Eq l => Domain d l | d -> l where
  (<<) :: d -> d -> d
  dempty :: d

class Domain e l => Environment e l t | e -> l t where
  get :: e -> l -> Maybe t
  attribute :: l -> t -> e

data Env l t = Empty | Leaf l t | Union (Env l t) (Env l t)

instance Eq l => Domain (Env l t) l where
  Empty << d = d
  d << Empty = d
  d << d' = Union d d'
  dempty = Empty

instance Eq l => Environment (Env l t) l t where
  get Empty _ = Nothing
  get (Leaf l t) l' = if l == l' then Just t else Nothing
  get (Union d d') l = maybe (get d' l) Just (get d l)
  attribute = Leaf

lookupBoth :: Environment e l t => e -> e -> l -> l -> (Maybe t, Bool)
lookupBoth e1 e2 k1 k2 = (get (e1 << e2) k1, k1 == k2)

build :: Environment e l t => [(l, t)] -> e
build = foldr (\(l, t) e -> attribute l t << e) dempty

main :: IO ()
main = do
  let e = build [("x", 1), ("y", 2)] :: Env String Int
  print (get e "y", get e "z")
  print (lookupBoth e (attribute "z" 3) "z" "z")
