{-# LANGUAGE GADTs, LambdaCase #-}
module Main where

-- The evidence of GADT equalities (FEAT-0140, 14-achc-advanced.md §2.1):
-- each boundary between the refined types of an alternative and the types
-- outside it becomes a cast in Core. This program uses every kind: the
-- alternative's value, variables and let/where bindings from outside the
-- alternative, dictionaries given outside it, and later columns matched
-- at a refined type.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Pair  :: Expr b -> Expr c -> Expr (b, c)

-- An outer variable at the refined type.
bump :: Expr a -> a -> a
bump (IntE _) x = x + 1
bump (BoolE _) x = not x
bump (Pair _ _) (x, y) = (x, y)

-- Later columns matched at the refined type: a constructor, an
-- overloaded literal and a tuple.
classify :: Expr a -> a -> Int
classify (BoolE _) True = 1
classify (IntE _) 0 = 2
classify (IntE _) n = n
classify (Pair (IntE _) _) (0, _) = 3
classify _ _ = 0

-- A let-bound variable and a where-bound function from outside the
-- alternative, and a nested case.
local :: Expr a -> a -> Int
local e x = let y = x in case e of
  IntE _ -> y + twice 1
  BoolE _ -> if y then 1 else 0
  Pair a _ -> case a of
    IntE _ -> twice (fst y)
    _ -> 3
  where
    twice z = z * 2

-- Dictionaries given outside the alternative and used through the
-- refinement: the signature's `Read b` is `Read [a]` (tcrun039), and
-- `Show a` is `Show Int`.
data GADT a where
  MkG :: Num a => a -> GADT [a]

g :: Read b => GADT b -> String -> b
g (MkG n) s = (n + 1) : read s

display :: Show a => Expr a -> a -> String
display (IntE _) x = show (x * 10)
display (BoolE _) x = show (not x)
display _ x = show x

-- A typed representation of types.
data Ty a where
  TInt :: Ty Int
  TBool :: Ty Bool
  TList :: Ty a -> Ty [a]
  TPair :: Ty a -> Ty b -> Ty (a, b)

eqT :: Ty a -> a -> a -> Bool
eqT TInt x y = x == y
eqT TBool x y = x == y
eqT (TList t) xs ys = length xs == length ys && and (zipWith (eqT t) xs ys)
eqT (TPair s t) (a, b) (c, d) = eqT s a c && eqT t b d

render :: Ty a -> a -> String
render = \case
  TInt -> show
  TBool -> \b -> if b then "yes" else "no"
  TList t -> \xs -> "[" ++ concatMap (render t) xs ++ "]"
  TPair s t -> \(a, b) -> "<" ++ render s a ++ "," ++ render t b ++ ">"

-- A type equality witness.
data Equal a b where
  Refl :: Equal a a

castWith :: Equal a b -> a -> b
castWith Refl x = x

sym :: Equal a b -> Equal b a
sym Refl = Refl

trans :: Equal a b -> Equal b c -> Equal a c
trans Refl Refl = Refl

tyEq :: Ty a -> Ty b -> Maybe (Equal a b)
tyEq TInt TInt = Just Refl
tyEq TBool TBool = Just Refl
tyEq (TList s) (TList t) = case tyEq s t of
  Just Refl -> Just Refl
  Nothing -> Nothing
tyEq (TPair a b) (TPair c d) = case (tyEq a c, tyEq b d) of
  (Just Refl, Just Refl) -> Just Refl
  _ -> Nothing
tyEq _ _ = Nothing

-- A dynamically typed value, cast back with the witness.
data Dyn where
  Dyn :: Ty a -> a -> Dyn

fromDyn :: Ty a -> Dyn -> Maybe a
fromDyn t (Dyn s x) = case tyEq s t of
  Just e -> Just (castWith e x)
  Nothing -> Nothing

-- Nested refinements: the inner pattern refines an existential type of
-- the outer one, and two scrutinees refine two variables.
inner :: Expr a -> Int
inner (Pair (IntE n) (Pair (BoolE b) _)) = if b then n else negate n
inner (Pair (IntE n) _) = n
inner _ = 0

both :: Expr a -> Expr b -> a -> b -> Int
both e1 e2 x y = case e1 of
  IntE _ -> case e2 of
    IntE _ -> x + y
    BoolE _ -> if y then x else 0
    _ -> x
  BoolE _ -> case e2 of
    IntE _ -> if x then y else 0
    _ -> 0
  _ -> 0

-- Refinements in a do block and a list comprehension.
ints :: [Expr Int] -> [Int]
ints es = [n | IntE n <- es]

firstInt :: Expr Int -> Maybe Int
firstInt e = do
  IntE n <- Just e
  return (n * 3)

main :: IO ()
main = do
  print (bump (IntE 41) 1, bump (BoolE True) False, bump (Pair (IntE 0) (BoolE True)) (1, False))
  print (map (classify (IntE 0)) [0, 5], classify (BoolE True) True, classify (Pair (IntE 1) (IntE 2)) (0, 1))
  print (local (IntE 0) 5, local (BoolE True) True, local (Pair (IntE 0) (IntE 1)) (4, 2))
  print (g (MkG (1 :: Int)) "[2,3]", g (MkG 2.5) "[1.5]")
  putStrLn (display (IntE 0) 4 ++ " " ++ display (BoolE True) True ++ " " ++ display (Pair (IntE 1) (BoolE True)) (1, True))
  print (eqT (TList TInt) [1, 2, 3] [1, 2, 3], eqT (TPair TBool TInt) (True, 1) (True, 2))
  putStrLn (render (TList (TPair TInt TBool)) [(1, True), (2, False)])
  print (castWith Refl 'x', castWith (sym Refl) (3 :: Int), castWith (trans Refl Refl) True)
  print (fromDyn TInt (Dyn TInt 7), fromDyn TBool (Dyn TInt 7), fromDyn (TList TBool) (Dyn (TList TBool) [True]))
  print (inner (Pair (IntE 5) (Pair (BoolE False) (IntE 0))), inner (Pair (IntE 6) (BoolE True)), inner (IntE 1))
  print (both (IntE 0) (IntE 0) 3 4, both (IntE 0) (BoolE True) 5 True, both (BoolE True) (IntE 0) True 9)
  print (ints [IntE 1, IntE 2], firstInt (IntE 5))
