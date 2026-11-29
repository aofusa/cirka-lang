-- ghc: skip
-- Existential types in Cirka mode (FEAT-0140): ownership is checked
-- strictly, a packed value moves through linear functions, and a field
-- whose consumer is linear in the hidden type uses its value once (`Ur`
-- carries an unrestricted value into the linear consumers that `show`).
module Main where

import Cirka.Ownership (Ur (..))

class Describe a where
  describe :: a -> String

instance Describe Int where
  describe n = "int " ++ show n

instance Describe Bool where
  describe b = if b then "yes" else "no"

data Box = forall a. Describe a => Box a

render :: Box -> String
render (Box x) = describe x

-- The pattern consumes the box; its value and dictionary move into the new one.
rebox :: Box %1 -> Box
rebox (Box x) = Box x

-- A hidden state and a linear consumer of it.
data Sink = forall s. Sink s (s %1 -> String)

drain :: Sink %1 -> String
drain (Sink s f) = f s

sinks :: [Sink]
sinks =
  [ Sink (Ur (3 :: Int)) (\(Ur n) -> show n)
  , Sink (Ur "abc") (\(Ur s) -> s ++ "!")
  , Sink (Ur (True, 'x')) (\(Ur (b, c)) -> [c] ++ show b)
  , Sink 'z' (\c -> [c])
  ]

main :: IO ()
main = do
  mapM_ (putStrLn . render . rebox) [Box (1 :: Int), Box True]
  mapM_ (putStrLn . drain) sinks
