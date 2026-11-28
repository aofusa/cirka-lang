{-# LANGUAGE GADTs, KindSignatures #-}
module Gadts where

-- A typed expression language: refined results, strict fields, a
-- multi-name signature with a context, a vanilla record and an operator.
data Expr a where
  IntE  :: !Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a
  Pair, Pair2 :: forall b c. (Show b, Show c) => Expr b -> Expr c -> Expr (b, c)
  (:+:) :: Expr Int ⊸ Expr Int %1 -> Expr Int
 deriving Show

data Lit where
  Lit :: { litVal :: !Int, litName, litAlias :: String } -> Lit

-- Explicit braces, a kind signature instead of parameters, an empty
-- declaration and a local equality.
newtype N a where { MkN :: a -> N a }

data Empty where

data K :: Type -> Type where
  MkK :: (Int -> Int) -> a -> K a

data T a where
  TInt :: (a ~ Int) => a -> T a
  TEq :: (Eq a, a ~ [b]) => b -> T a
  TNone :: T a
  deriving (Eq)

eval :: Expr a -> a
eval e = case e of
  IntE n -> n
  BoolE b -> b
  Add x y -> eval x + eval y
  If c t f -> if eval c then eval t else eval f
  Pair x y -> (eval x, eval y)
