{-# LANGUAGE ExistentialQuantification, GADTs, KindSignatures, PolyKinds #-}
-- Existential type constructors (FEAT-0146): a `forall f.` of a higher
-- kind, with class contexts over it, in Haskell 98 and GADT syntax; and an
-- existential whose kind comes only from its class.
module Main where

import Data.Kind (Type)
import Data.Proxy (Proxy (..))

data Box = forall f. (Foldable f, Functor f) => Box (f Int)

data Shown = forall f. (Functor f, Show (f String)) => Shown (f Int)

data Some (g :: Type -> Type) = forall a. Show a => Some (g a)

data Seq where
  Seq :: Traversable t => t Int -> Seq

data Pure = forall f. Applicative f => Pure (f Int -> Int)

-- Only in the context and under a kind-polymorphic `Proxy`: its kind is
-- the class's.
data Wit = forall f. (Functor f, Show (f Int)) => Wit (Proxy f) Int

total :: Box -> Int
total (Box xs) = sum (fmap (* 2) xs)

render :: Shown -> String
render (Shown x) = show (fmap show x)

count :: Seq -> Int
count (Seq t) = length t

doubled :: Seq -> [Int]
doubled (Seq t) = foldr (:) [] (fmap (* 2) t)

firsts :: Some Maybe -> String
firsts (Some m) = maybe "none" show m

run :: Pure -> Int
run (Pure k) = k (pure 41) + 1

unwit :: Wit -> String
unwit (Wit p n) = shown p (n * 3)
  where
    shown :: (Functor g, Show (g Int)) => Proxy g -> Int -> String
    shown _ k = show k

main :: IO ()
main = do
  print (map total [Box [1, 2, 3], Box (Just 5), Box Nothing])
  putStrLn (render (Shown [1, 2]))
  putStrLn (render (Shown (Just 3)))
  print (count (Seq [4, 5, 6]), count (Seq (Just 1)))
  print (doubled (Seq [7, 8]))
  putStrLn (firsts (Some (Just 'x')))
  putStrLn (firsts (Some (Nothing :: Maybe Int)))
  print (run (Pure (maybe 0 id)))
  putStrLn (unwit (Wit (Proxy :: Proxy Maybe) 14))
