module Main where

-- The kinds of parameters are inferred from their uses (FEAT-0142): `f`
-- is `(Type -> Type) -> Type`. Before, only the number of its arguments
-- was looked at, and `T G` was an internal error of Core Lint (BUG-0057).
data T f = T (f Maybe)

data G m = G (m Int)

unT :: T G -> Maybe Int
unT (T (G m)) = m

newtype Compose f g a = Compose (f (g a))

getCompose :: Compose f g a -> f (g a)
getCompose (Compose x) = x

-- Kinds through a type synonym and a class.
type Wrapped f = T f

class Container f where
  empty :: f a
  insert :: a -> f a -> f a
  toL :: f a -> [a]

newtype Stack a = Stack [a]

instance Container Stack where
  empty = Stack []
  insert x (Stack xs) = Stack (x : xs)
  toL (Stack xs) = xs

fill :: Container f => [a] -> f a
fill = foldr insert empty

data Fix f = Fix (f (Fix f))

data ListF a r = NilF | ConsF a r

fixToList :: Fix (ListF a) -> [a]
fixToList (Fix NilF) = []
fixToList (Fix (ConsF x r)) = x : fixToList r

main :: IO ()
main = do
  print (unT (T (G (Just 1))))
  print (getCompose (Compose [Just 'a', Nothing]))
  let w = T (G Nothing) :: Wrapped G
  print (unT w)
  print (toL (fill "abc" :: Stack Char))
  print (fixToList (Fix (ConsF 1 (Fix (ConsF 2 (Fix NilF))))))
