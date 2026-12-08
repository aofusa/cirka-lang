module Main where

-- An unsolvable constraint is reported once, at its first occurrence
-- (BUG-0056): `+` and the literal both need `Num a`, which the context
-- does not give.
f :: Show a => a -> String
f x = show (x + 1)

-- At the top level too: both operands and the operator need `Num Bool`.
g = True + False * True

main :: IO ()
main = putStrLn (f (1 :: Int))
