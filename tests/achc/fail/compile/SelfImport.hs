-- BUG-0179: the file of the main module, reached again through an import
-- (`import SelfImport` in `SelfImport.hs`), is an import cycle keyed by the
-- file. The renamer used to load it again and again.
module Main where

import SelfImport

main :: IO ()
main = print 1
