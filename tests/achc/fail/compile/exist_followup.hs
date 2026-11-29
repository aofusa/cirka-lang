{-# LANGUAGE ExistentialQuantification, GADTs #-}
module Main where

-- Follow-up errors of refused patterns are not reported: only the E0622,
-- not an ambiguity on the fields' types (`h`, a GADT match, is accepted).
-- Two existential types with the same name are told apart (`a`, `a1`).
-- A `forall` binds a name once (E0203).
data S = forall a. Show a => MkS a

data T = forall a. MkT a (a -> Int)

data U = forall a a. MkU a

data E a where
  I :: Int -> E Int

f s | MkS x <- s = show x

g s = [show x | let MkS x = s]

h :: E a -> String
h (I n) = show n

two (MkS x) (MkS y) = show [x, y]

cross t u = case t of
  MkT y g -> case u of
    MkT z k -> g z + k y

main :: IO ()
main = return ()
