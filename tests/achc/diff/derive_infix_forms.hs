-- Derived Show and Read follow the form a constructor is declared in
-- (Haskell 2010 §11.4, BUG-0007): an operator record field is read in
-- parentheses, a constructor declared infix in backquotes is shown and read
-- infix (with its fixity), and an operator declared prefix stays prefix.
module Main where

data Hash = Hash { (#) :: Int } deriving (Show, Read, Eq)

data Foo = Int `MkFoo` Int deriving (Show, Read, Eq)

infixl 6 `Plus`
data E = Lit Int | E `Plus` E deriving (Show, Read)

data P = (:+:) Int Int deriving (Show, Read)

data Q = Int :*: Int deriving (Show, Read)

data R = R { (<+>) :: Int, name :: String } deriving (Show, Read)

main :: IO ()
main = do
  print (Hash 3)
  print (read "Hash {(#) = 3}" :: Hash)
  print (read " Hash { (#)  =  4 } " == Hash 4)
  print (MkFoo 3 5)
  print (read "3 `MkFoo` 5" :: Foo)
  print (read " ( 3 `MkFoo` 5 ) " :: Foo)
  let e = Lit 1 `Plus` Lit 2 `Plus` Lit 3
  print e
  print (read (show e) :: E)
  print (Lit 1 `Plus` (Lit 2 `Plus` Lit 3))
  print ((:+:) 1 2, 3 :*: 4)
  print (read "(:+:) 1 2" :: P, read "3 :*: 4" :: Q)
  print (Just (MkFoo 1 2))
  print (read "Just (1 `MkFoo` 2)" :: Maybe Foo)
  print (R 1 "r", read "R {(<+>) = 2, name = \"s\"}" :: R)
