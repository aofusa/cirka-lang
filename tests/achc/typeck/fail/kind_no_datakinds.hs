module Main where

-- Without DataKinds a data constructor is not a type and a data type is not
-- a kind (as GHC; FEAT-0142).
data Nat = Z | S Nat

data P (n :: Nat) = P

x :: Maybe Just -> Int
x _ = 1

y :: Maybe 'Z -> Int
y _ = 2

main = return ()
