-- gadt.hs without the type index.
module Main where

data E = Lit Int | Add E E | Mul E E

eval :: E -> Int
eval (Lit n) = n
eval (Add x y) = eval x + eval y
eval (Mul x y) = eval x * eval y

expr :: Int -> E
expr n = Add (Mul (Lit 2) (Lit n)) (Add (Lit n) (Lit 1))

loop :: Int -> Int -> Int
loop acc 0 = acc
loop acc n = loop (acc + eval (expr n)) (n - 1)

main :: IO ()
main = print (loop 0 100000)
