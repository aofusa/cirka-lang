-- A derived instance whose fields need an instance that does not exist
-- (BUG-0054): the context has constraints on type variables only, as in
-- GHC, and the rest is reported where the methods need it.

data NoShow = NoShow

data T = T NoShow deriving Show

data Succ a = S a

data Seq a = Nil | Cons a (Seq (Succ a)) deriving Show

data Fixed f = Fixed (f Int) deriving Show

main = return ()
