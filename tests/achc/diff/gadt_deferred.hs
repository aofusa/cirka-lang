{-# LANGUAGE GADTs #-}
-- A type from outside a GADT alternative (FEAT-0146): the code after the
-- alternatives decides it, and the alternative's equality is checked
-- under the alternative's equalities, as in GHC.
module Main where

data E a where
  I :: Int -> E Int
  B :: Bool -> E Bool
  P :: E b -> E c -> E (b, c)

-- The result decides the type of `r`.
plusOne :: E a -> a -> Int
plusOne e x = let r = case e of { I _ -> x; _ -> 0 } in r + 1

-- A `where` binding, and alternatives without equalities.
size :: E a -> Int
size e = r
  where
    r = case e of
      I n -> n + 1
      B b -> if b then 1 else 0
      P _ _ -> 2

-- A later use decides the type.
twice :: E a -> a -> String
twice e x =
  let v = case e of
        I _ -> x
        _ -> 7
  in show (v * 2 :: Int)

-- Inside a lambda and a nested case.
both :: E a -> E a -> [Int]
both e1 e2 =
  map (\k -> k + case e1 of { I n -> n; _ -> case e2 of { B _ -> 1; _ -> 0 } }) [10, 20]

-- A pair whose parts come from the alternatives' equalities.
pair :: E a -> a -> (Int, Bool)
pair e x = let p = case e of { I n -> (x + n, False); B b -> (0, x && b); _ -> (1, True) } in p

-- The last statement of a `do` block: the block's type decides.
report :: E a -> IO ()
report e = do
  putStr "report: "
  case e of
    I n -> print n
    B b -> print b
    P _ _ -> putStrLn "pair"

main :: IO ()
main = do
  print (plusOne (I 3) 4)
  print (plusOne (B True) False)
  print (map size [I 4])
  print (size (B True), size (P (I 1) (B False)))
  putStrLn (twice (I 0) 21)
  putStrLn (twice (B True) True)
  print (both (I 5) (I 6))
  print (both (B False) (B True))
  print (pair (I 2) 3, pair (B True) True, pair (P (I 1) (B True)) (1, True))
  report (I 7)
  report (B False)
  report (P (I 1) (B True))
