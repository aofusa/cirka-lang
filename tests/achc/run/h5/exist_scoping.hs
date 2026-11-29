{-# LANGUAGE ExistentialQuantification, ScopedTypeVariables, LambdaCase #-}
module Main where

-- The scope of what an existential pattern gives (FEAT-0140):
-- a packed dictionary only serves the constraints that arise after its
-- pattern (to its right and in the right-hand side), and a pattern
-- signature names the existential type over the clause.

data Ctx a = (Eq a, Num a) => Ctx a

data S = forall a. Show a => MkS a

-- The literal to the left of `Ctx` uses the signature's `Eq a`/`Num a`.
f :: (Eq a, Num a) => a -> Ctx a -> Bool
f 1 (Ctx _) = True
f _ _ = False

-- The same in a tuple column of `case` and in a lambda.
g :: (Eq a, Num a) => (a, Ctx a) -> String
g p = case p of
  (0, Ctx y) -> if y == 0 then "both zero" else "first zero"
  _ -> "other"

h :: (Eq a, Num a) => a -> Ctx a -> Bool
h = \x c -> case (x, c) of
  (2, Ctx _) -> True
  _ -> False

-- To the right, the packed dictionary is the one used.
r :: Ctx a -> a -> Bool
r (Ctx _) 3 = True
r _ _ = False

-- A pattern signature binds the existential type.
s :: S -> String
s (MkS (y :: b)) = show (y :: b) ++ " " ++ twice y
  where
    twice :: b -> String
    twice z = show z ++ show z

ls :: [S] -> [String]
ls = map (\case MkS (v :: t) -> show [v :: t, v])

main :: IO ()
main = do
  print (f (1 :: Int) (Ctx 2), f 3 (Ctx (4 :: Int)))
  putStrLn (g (0 :: Int, Ctx 0))
  putStrLn (g (0 :: Integer, Ctx 5))
  putStrLn (g (1 :: Int, Ctx 0))
  print (h (2 :: Int) (Ctx 7), h 5 (Ctx (2 :: Int)))
  print (r (Ctx (1 :: Int)) 3, r (Ctx (1 :: Int)) 4)
  putStrLn (s (MkS 'c'))
  mapM_ putStrLn (ls [MkS True, MkS (1.5 :: Double)])
