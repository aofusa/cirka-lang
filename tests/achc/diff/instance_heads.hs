{-# LANGUAGE MultiParamTypeClasses, FlexibleInstances #-}
-- Instance heads in messages (BUG-0055) are shown as written: the
-- arguments of a multi-parameter class, and a type with arguments in
-- parentheses (the warnings are in instance_heads.warn).

class Convert a b where
  convert :: a -> b
  describe :: a -> b -> String

instance Convert Int Bool where
  convert n = n /= 0

class Box f where
  wrap :: a -> f a
  name :: f a -> String

instance Box Maybe where
  wrap = Just
  name _ = "Maybe"

instance Box (Either e) where
  wrap = Right

main :: IO ()
main = do
  print (convert (3 :: Int) :: Bool)
  print (wrap 'x' :: Maybe Char, name (wrap () :: Maybe ()))
  print (wrap True :: Either String Bool)
