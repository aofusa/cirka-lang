{-# LANGUAGE GeneralizedNewtypeDeriving #-}
-- opt-levels: 0 2
-- The superclasses of an instance derived for a newtype (GND, BUG-0049)
-- are the newtype's own instances, as with GHC: derived (`Score`),
-- written (`Name`), or derived with a context (`Tagged t`: aCHC's
-- derived `Show (Tagged t)` has the Haskell 98 context `Show t`, which
-- the derived `Pretty (Tagged t)` then needs too). A superclass may be
-- derived later in the clause (`Fractional` before `Num`), and a written
-- instance may have a derived superclass (`Real N` needs `Num N`). The
-- methods are the representation's (`prettyList` is `Int`'s default).
-- Classes of a higher kind over a type variable (`Wrap m`): the
-- contexts `Functor m`, `Applicative m`, `Monad m` entail the
-- superclasses' needs.

class Show a => Pretty a where
  pretty :: a -> String
  pretty x = "<" ++ show x ++ ">"
  prettyList :: [a] -> String
  prettyList xs = concatMap pretty xs

instance Pretty Int where
  pretty n = "#" ++ show n

newtype Score = Score Int deriving (Show, Pretty)

newtype Name = Name Int deriving Pretty

instance Show Name where
  show (Name n) = "Name " ++ show n

newtype Tagged t = Tagged Int deriving (Show, Pretty)

both :: Pretty a => a -> String
both x = show x ++ " " ++ pretty x

newtype Money = Money Double deriving (Show, Fractional, Num)

ratio :: Fractional a => a -> a -> a
ratio x y = x / y + fromInteger 1

newtype N = N Int deriving (Show, Eq, Ord, Num)

instance Real N where
  toRational (N n) = toRational n

newtype Wrap m a = Wrap (m a) deriving (Functor, Applicative, Monad)

runWrap :: Wrap m a -> m a
runWrap (Wrap x) = x

twice :: Monad m => m Int -> m Int
twice act = do
  x <- act
  y <- act
  return (x + y)

main :: IO ()
main = do
  putStrLn (both (Score 3))
  putStrLn (both (Name 4))
  putStrLn (both (Tagged 5 :: Tagged Bool))
  putStrLn (prettyList [Score 1, Score 2])
  print (ratio (Money 3) (Money 4))
  print (toRational (N 3 + N 4))
  n <- runWrap (twice (Wrap (putStrLn "step" >> return 21)))
  print n
  print (runWrap (fmap (* 2) (Wrap (Just 4)) >>= \x -> pure (x + 1)))
