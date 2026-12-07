{-# LANGUAGE MultiParamTypeClasses, FlexibleInstances #-}
-- Instance heads in messages (BUG-0055) are shown as written: the
-- arguments of a multi-parameter class, and a type with arguments in
-- parentheses.

data T = T

data U = U

data E a b = L a | R b

class Convert a b where
  convert :: a -> b

instance Convert T U where
  convert _ = U

instance Convert T U where
  convert _ = U

class Box f where
  wrap :: a -> f a

instance Box (E e) where
  wrap = R

instance Box (E T) where
  wrap = R

main = return ()
