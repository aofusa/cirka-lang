{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE NoImplicitPrelude #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- | The exception-safe finalization that the compiler inserts for RAII
-- (FEAT-0145, 03-type-system.md §3.1): Cirka.Ownership's `dropAfter` and
-- `releaseAfter` pass the instance's method. `x` is used on two exclusive
-- paths (the cleanup runs only when the action raises, and the exception
-- then goes on), which the linearity check cannot see: modules named
-- `Unsafe.*` are not checked (03-type-system.md §2.5). In a program that
-- catches nothing, the cleanup is the action itself (`primCleanup`,
-- 06-ir.md §1.8), so the code is that of finalizing after the action.
module Unsafe.Ownership (finalizeAfter, finalizeAfterIO) where

import Cirka.Base
import Cirka.Prim (primCleanup)

-- | Runs `act`, then gives `x` to the pure finalizer `fin`; when `act`
-- raises, `fin x` runs before the exception goes on.
finalizeAfter :: forall (a :: LType) r. (a %1 -> ()) -> IO r -> a %1 -> IO r
finalizeAfter fin act x = do
  r <- primCleanup act (\_ -> case fin x of () -> return ())
  case fin x of
    () -> return r

-- | Runs `act`, then gives `x` to the finalizer `fin`; when `act` raises,
-- `fin x` runs before the exception goes on (an exception `fin` raises
-- replaces it, as with `bracket`).
finalizeAfterIO :: forall (a :: LType) r. (a %1 -> IO ()) -> IO r -> a %1 -> IO r
finalizeAfterIO fin act x = do
  r <- primCleanup act (\_ -> fin x)
  fin x
  return r
