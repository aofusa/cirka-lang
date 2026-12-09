-- A type-level literal needs DataKinds, as in GHC (FEAT-0144).
module Main where

import Data.Proxy

three :: Proxy 3
three = Proxy

main :: IO ()
main = return ()
