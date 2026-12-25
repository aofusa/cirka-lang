{-# LANGUAGE NoImplicitPrelude #-}
-- BUG-0179: the file found for `Helper` declares another module. The error
-- names the file and both modules, and the file is not loaded further (it
-- imports `Helper` again, which the renamer used to load forever).
module Main (main) where

import Helper

main = helper
