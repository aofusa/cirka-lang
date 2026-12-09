{-# LANGUAGE TypeFamilies #-}
module Main where

-- A family application is compared as what it reduces to; one that does
-- not reduce equals only itself (E0601, with a note).
type family F a
type instance F Int = Bool

type family G a where
  G Int = Char
  G a = a

bad :: F Int -> Int
bad x = x

stuck :: a -> F a
stuck x = x

-- `G b` does not reduce: `b` may still be `Int`.
closed :: b -> G b
closed x = x

ok :: G Bool -> Bool
ok x = x

main = return ()
