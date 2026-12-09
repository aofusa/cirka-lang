{-# LANGUAGE GADTs, ExistentialQuantification #-}
-- Record syntax for existential and GADT constructors (FEAT-0146):
-- construction, patterns, selectors (which take the type the constructors
-- build, as in GHC) and updates of fields without existential types.
module Main where

data Shape = forall a. Show a => Shape { label :: String, payload :: a, sides :: Int }
           | Dot { label :: String }

data Term a where
  Lit    :: { val :: Int } -> Term Int
  IsZero :: { arg :: Term Int } -> Term Bool
  Pair   :: { arg1 :: Term b, arg2 :: Term c } -> Term (b, c)
  If     :: { cnd :: Term Bool, tru :: Term a, fls :: Term a } -> Term a

eval :: Term a -> a
eval t = case t of
  Lit { val = n } -> n
  IsZero { arg = x } -> eval x == 0
  Pair { arg1 = x, arg2 = y } -> (eval x, eval y)
  If { cnd = c, tru = x, fls = y } -> if eval c then eval x else eval y

describe :: Shape -> String
describe Shape { label = l, payload = p } = l ++ ": " ++ show p
describe Dot { label = l } = l ++ "."

main :: IO ()
main = do
  let s = Shape { label = "tri", payload = (1 :: Int, 'x'), sides = 3 }
  putStrLn (describe s)
  print (sides s)
  putStrLn (label s)
  putStrLn (label (Dot "dot"))
  let s2 = s { sides = 4, label = "quad" }
  putStrLn (describe s2)
  print (sides s2)
  putStrLn (describe ((Dot "a") { label = "b" }))
  let t = If (IsZero (Lit 0)) (Pair (Lit 1) (Lit 2)) (Pair (Lit 3) (Lit 4))
  print (eval t)
  print (val (Lit 7))
  print (eval (arg (IsZero (Lit 5))))
  print (eval (arg1 (Pair (Lit 1) (IsZero (Lit 1)))))
  print (eval (arg2 (Pair (Lit 1) (IsZero (Lit 1)))))
  print (eval (tru t))
  print (eval ((Lit 1) { val = 9 }))
  print (eval (t { cnd = IsZero (Lit 1) }))
  print (eval ((Pair (Lit 1) (Lit 2)) { arg1 = Lit 5 }))
