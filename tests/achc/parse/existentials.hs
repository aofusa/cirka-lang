{-# LANGUAGE ExistentialQuantification, RankNTypes #-}
module Existentials where

data Showable = forall a. Show a => MkShowable a | Other

data Box = forall a b. (Show a, Eq b) => Box !a ~b

data Machine = forall s. Machine { st :: !s, step :: s -> s }

data Both = forall a. Eq a => a :&: a

data Ctx a = Eq a => Ctx a

data Kinded = forall (f :: * -> *) a. MkKinded (f a)

-- A rank-n field is unchanged.
data Poly = Poly (forall a. a -> a)

unpack :: Showable -> String
unpack (MkShowable x) = show x
unpack Other = ""
