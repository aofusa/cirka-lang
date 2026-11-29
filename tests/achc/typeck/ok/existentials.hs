{-# LANGUAGE ExistentialQuantification, GADTs, MultiParamTypeClasses #-}
module Main where

-- Existential constructors (FEAT-0140): construction packs the context's
-- dictionaries (hidden first arguments), and a match unpacks them as
-- givens of its branch, with a skolem for each existential variable.
class Pretty a where
  pretty :: a -> String

class Pretty a => Ranked a where
  rank :: a -> Int

class Convert a b where
  convert :: a -> b

instance Pretty Int where
  pretty _ = "int"

instance Pretty Bool where
  pretty b = if b then "yes" else "no"

instance Ranked Int where
  rank n = n

instance Convert Int Bool where
  convert n = n == 0

data Showable = forall a. Pretty a => MkShowable a

data Ranking where
  MkRanking :: Ranked a => a -> a -> Ranking

data Conv b = forall a. Convert a b => MkConv a

data Pair = forall a b. MkPair a (a -> b) (b -> Int)

-- A context on a parameter: no existential variable.
data Ctx a = Pretty a => Ctx a

-- The context is inferred from the constructor's.
pack x = MkShowable x

unpack :: Showable -> String
unpack (MkShowable x) = pretty x

-- A superclass of a packed dictionary.
best :: Ranking -> String
best (MkRanking x y) = if rank x == rank y then pretty x else pretty y

-- A multi-parameter context.
run :: Conv b -> b
run (MkConv a) = convert a

apply :: Pair -> Int
apply p = case p of
  MkPair x f g -> g (f x)

-- The packed dictionary is used: no context is inferred.
ctxPretty (Ctx x) = pretty x

pretties :: [Showable] -> [String]
pretties xs = map (\(MkShowable x) -> pretty x) xs

items = [pack (1 :: Int), MkShowable True]

lens = [rank x | MkRanking x _ <- [MkRanking (3 :: Int) 4]]

main = do
  MkShowable s <- return (pack False)
  putStr (pretty s)
