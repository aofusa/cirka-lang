-- | Bitwise operations (base's Data.Bits). A shift by a negative amount
-- is `Overflow`, as in GHC 9 (FEAT-0147).
module Data.Bits
  ( Bits(..), FiniteBits(..), toIntegralSized, (.^.)
  ) where

import Cirka.Foreign
