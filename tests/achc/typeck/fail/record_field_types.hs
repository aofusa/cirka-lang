module Main where

-- Constructors that share a record field give it the same type (BUG-0060):
-- otherwise E0603, as in GHC. Types equal up to synonyms and strictness
-- are the same.
data Q = Q1 { b :: Int } | Q2 { b :: Bool }

type Count = Int

data R = R1 { n :: !Int, m :: Maybe Count } | R2 { n :: Count, m :: Maybe Int }

data P a = P1 { v :: a } | P2 { v :: Maybe a }

main = return ()
