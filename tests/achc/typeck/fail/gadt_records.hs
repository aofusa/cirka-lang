{-# LANGUAGE GADTs, ExistentialQuantification #-}
-- Records of existential and GADT constructors (FEAT-0146): a field of an
-- existential type has no selector function and cannot be updated
-- (E0621), nor a field whose type mentions a variable that a GADT
-- constructor's result type fixes, and the constructors with a field must
-- build the same type (E0603), as in GHC.
module Main where

data Shape = forall a. Shape { label :: Int, payload :: a }

data T a where
  A :: { fld :: Int } -> T Int
  B :: { fld :: Int } -> T Bool

get s = payload s

upd :: Shape -> Shape
upd s = s { payload = label s }

fine :: Shape -> Shape
fine s = s { label = 3 }

data P a where
  MkP :: { pfst :: b, psnd :: Int } -> P (b, Int)

fixed :: P (Int, Int) -> P (Int, Int)
fixed p = p { pfst = 1 }

other :: P (Int, Int) -> P (Int, Int)
other p = p { psnd = 1 }

main = return ()
