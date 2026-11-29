{-# LANGUAGE ExistentialQuantification #-}
module Main where

-- A packed dictionary does not solve a constraint that arose before its
-- pattern was matched: the literal to the left of `Ctx` needs `Eq a` and
-- `Num a` from the signature (E0608, as GHC).
data Ctx a = (Eq a, Num a) => Ctx a

f :: a -> Ctx a -> Bool
f 0 (Ctx _) = True
f _ _ = False

g :: (a, Ctx a) -> Bool
g p = case p of
  (0, Ctx _) -> True
  _ -> False

main :: IO ()
main = print (f (0 :: Int) (Ctx 1))
