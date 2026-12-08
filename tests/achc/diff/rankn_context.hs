-- RankNTypes (FEAT-0155): polymorphic types with contexts as arguments,
-- record fields and constructor fields; polymorphic results instantiated
-- along an application; a `forall` between the arguments of a function's
-- equations; an annotated expression with a context; patterns on values of
-- polymorphic types.
{-# LANGUAGE RankNTypes #-}
module Main where

-- A rank-2 argument with a context: its dictionary is passed at each use.
showBoth :: (forall a. Show a => a -> String) -> Int -> Bool -> String
showBoth f n b = f n ++ " " ++ f b

-- The argument passed on to another rank-2 function.
twice :: (forall a. Show a => a -> String) -> String
twice f = showBoth f 1 False ++ " / " ++ f "s"

-- Several equations, the polymorphic argument used in one of them.
showMaybe :: (forall a. Show a => a -> String) -> Maybe Int -> String
showMaybe _ Nothing = "none"
showMaybe f (Just n) = f n ++ "," ++ f (n > 0)

-- Two constraints.
numShow :: (forall a. (Show a, Num a) => a -> String) -> String
numShow f = f (1 :: Int) ++ " " ++ f (2.5 :: Double)

-- A higher-kinded variable with a context.
applyF :: (forall f. Functor f => f Int -> f Int) -> ([Int], Maybe Int)
applyF g = (g [1, 2], g (Just 3))

-- A polymorphic record field with a context.
data Shower = Shower {runShow :: forall a. Show a => a -> String}

useShower :: Shower -> String
useShower s = runShow s (3 :: Int) ++ runShow s "x"

-- The field bound by a pattern.
both :: Shower -> String
both (Shower g) = g [True] ++ g 'c'

-- A constructor field without a record.
data Cmp = Cmp (forall a. Ord a => a -> a -> a)

pickWith :: Cmp -> (Int, String)
pickWith (Cmp c) = (c 3 7, c "pear" "apple")

-- Polymorphic results: a `forall` between the arguments of the equations.
konst :: Int -> forall a. a -> a
konst _ x = x

choose :: Bool -> forall a. a -> a -> a
choose True x _ = x
choose False _ y = y

-- A polymorphic result with a context.
stars :: Int -> forall a. Show a => a -> String
stars n x = replicate n '*' ++ show x

-- The result of a function given directly, not by equations.
prefixed :: String -> forall a. Show a => a -> String
prefixed p = \x -> p ++ show x

-- Patterns that inspect a value of a polymorphic type match it
-- instantiated, with the dictionaries of its context.
newtype Nums = Nums (forall a. Num a => [a])

nums :: Nums
nums = Nums [1, 2, 3]

firstInt :: Nums -> Int
firstInt (Nums (x : _)) = x
firstInt (Nums []) = 0

secondHalf :: Nums -> Double
secondHalf (Nums (_ : y : _)) = y / 2
secondHalf _ = 0

main :: IO ()
main = do
  putStrLn (showBoth show 42 True)
  putStrLn (showBoth (\x -> "<" ++ show x ++ ">") 7 False)
  putStrLn (twice show)
  putStrLn (showMaybe show Nothing)
  putStrLn (showMaybe show (Just 5))
  putStrLn (numShow (\x -> show (x + 1)))
  print (applyF (fmap (* 2)))
  putStrLn (useShower (Shower show))
  putStrLn (useShower (Shower {runShow = \x -> "[" ++ show x ++ "]"}))
  putStrLn (both (Shower show))
  print (pickWith (Cmp max))
  print (pickWith (Cmp min))
  print (konst 0 True, konst 1 'c')
  print (choose True "yes" "no", choose False (1 :: Int) 2)
  putStrLn (stars 3 True ++ " " ++ stars 1 (Just 'q'))
  putStrLn (prefixed "p:" (1.5 :: Double))
  putStrLn (showBoth ((\x -> show x ++ "!") :: forall a. Show a => a -> String) 9 True)
  putStrLn (((\x -> show [x, x]) :: forall a. Show a => a -> String) 'z')
  print (firstInt nums, secondHalf nums, firstInt (Nums []))
