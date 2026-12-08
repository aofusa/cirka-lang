{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE NoImplicitPrelude #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- | The finalization that the compiler inserts for RAII (FEAT-0122,
-- FEAT-0145, 03-type-system.md §3.1), with the finalizer as an argument:
-- Cirka.Ownership's `dropAfter`, `releaseAfter`, `dropAfterUnique`,
-- `dropOnUnwind` and `releaseOnUnwind` pass the instance's method (this
-- module cannot import the classes, as Cirka.Ownership imports it). `x` is
-- used on two exclusive paths (the cleanup runs only when the action
-- raises, and the exception then goes on), or not at all when the action
-- returns (a guard), which the linearity check cannot see: modules named
-- `Unsafe.*` are not checked (03-type-system.md §2.5). In a program that
-- catches nothing, the cleanup is the action itself (`primCleanup`,
-- 06-ir.md §1.8), so the code is that of finalizing after the action.
module Unsafe.Ownership
  ( finalizeAfter
  , finalizeAfterIO
  , finalizeOnReturn
  , onUnwind
  , onUnwindIO
  , finalizeBoth
  ) where

import Cirka.Base
import Cirka.Prim (primCleanup)

-- | Runs `act`, then gives `x` to the pure finalizer `fin`; when `act`
-- raises, `fin x` runs before the exception goes on.
finalizeAfter :: forall (a :: LType) r. (a %1 -> ()) -> IO r -> a %1 -> IO r
finalizeAfter fin act x = do
  r <- primCleanup act (\_ -> case fin x of () -> return ())
  case fin x of
    () -> return r

-- | Runs `act`, then gives `x` to the pure finalizer `fin`, and nothing
-- when `act` raises: for `Unique` values, whose `drop` only gives memory
-- back, which the unwinding frees as well (03-type-system.md §3.1).
finalizeOnReturn :: forall (a :: LType) r. (a %1 -> ()) -> IO r -> a %1 -> IO r
finalizeOnReturn fin act x = do
  r <- act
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

-- | Runs `act`; when it raises, gives `x` to the pure finalizer `fin`
-- before the exception goes on. When `act` returns, `x` is not consumed:
-- a later statement consumes it (the guard of 03-type-system.md §3.1).
-- The handler, and so the reference it holds to `x`, is built only on
-- the exception path (06-ir.md §1.8).
onUnwind :: forall (a :: LType) r. (a %1 -> ()) -> a %1 -> IO r -> IO r
onUnwind fin x act = primCleanup act (\_ -> case fin x of () -> return ())

-- | `onUnwind` with a finalizer in `IO` (`release`).
onUnwindIO :: forall (a :: LType) r. (a %1 -> IO ()) -> a %1 -> IO r -> IO r
onUnwindIO fin x act = primCleanup act (\_ -> fin x)

-- | Gives `x` to `fx`, then `y` to `fy`; `y` also when `fx x` raises (an
-- exception `fy` raises then replaces it). The components of a tuple, in
-- order (FEAT-0129): Cirka.Ownership passes the `release` of each.
finalizeBoth
  :: forall (a :: LType) (b :: LType). (a %1 -> IO ()) -> (b %1 -> IO ()) -> a %1 -> b %1 -> IO ()
finalizeBoth fx fy x y = finalizeAfterIO fy (fx x) y
