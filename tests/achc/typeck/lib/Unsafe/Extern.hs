{-# LANGUAGE KindSignatures #-}
-- The owned pointer of lib/cirka-base's Unsafe.Extern, for the type
-- checker tests of W0305 (FEAT-0145): a linear-only type of an `Unsafe.*`
-- module holds a resource that the unwinding cannot free.
module Unsafe.Extern (OwnedPtr (..)) where

import Cirka.Foreign (Ptr)

type OwnedPtr :: Type -> LType
newtype OwnedPtr a = OwnedPtr (Ptr a)
