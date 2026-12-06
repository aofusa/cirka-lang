{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE NoImplicitPrelude #-}
{-# LANGUAGE KindSignatures #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- | Uniqueness (FEAT-0121, 02-language-extensions.md §3): `Unique a` is the
-- only reference to a value. Its kind is `LType`, so it is bound with
-- multiplicity one only (U-Bind) and never copied; `freeze` gives up the
-- uniqueness. The representation is that of `a` (the newtype is erased).
-- `Drop` / `Release` give linear-only types RAII (FEAT-0122,
-- 02-language-extensions.md §4): the compiler inserts `drop x` where `x` is
-- left unused and `release x` at the end of the `IO` block that bound it,
-- which also runs when the rest of the block raises (FEAT-0145).
module Cirka.Ownership
  ( Unique
  , unique
  , freeze
  , Drop (..)
  , Release (..)
  , returnL
  , dropThen
  , dropAfter
  , dropAfterUnique
  , releaseAfter
  , dropOnUnwind
  , releaseOnUnwind
  , Consumable (..)
  , Dupable (..)
  , Movable (..)
  , Ur (..)
  ) where

import Cirka.Base hiding (drop)
import Prelude.Linear (Consumable (..), Dupable (..), Movable (..), Ur (..))
import Unsafe.Linear (toLinear, unsafeReturnIO)
import Unsafe.Ownership (finalizeAfter, finalizeAfterIO, finalizeOnReturn, onUnwind, onUnwindIO)

type Unique :: Type -> LType
newtype Unique a = Unique a

-- | Makes a value unique. Values are immutable until the in-place
-- operations of FEAT-0123, which copy a shared value before updating it
-- (the reference count check of `reuse`); until then this is O(1).
unique :: a -> Unique a
unique a = Unique a

-- | Gives up uniqueness: the value becomes an ordinary shared value.
freeze :: Unique a %1 -> a
freeze (Unique a) = a

instance Consumable (Unique a) where
  consume (Unique a) = toLinear (\_ -> ()) a

-- | Pure finalization: gives memory or off-heap storage back, with no
-- observable effect. Inserted wherever a value is left unused.
class Drop (a :: LType) where
  drop :: a %1 -> ()

-- | Finalization with effects (closing a file, unlocking): inserted at the
-- end of the `IO` block that bound the value, in reverse binding order.
-- Leaving such a value unused in pure code is an error (E0304).
class Release (a :: LType) where
  release :: a %1 -> IO ()

instance Drop (Unique a) where
  drop (Unique a) = toLinear (\_ -> ()) a

-- | `return` for linear-only values.
returnL :: forall (a :: LType). a %1 -> IO a
returnL x = unsafeReturnIO x

-- | `drop x` before `b` (inserted by the compiler).
dropThen :: forall (a :: LType) b. Drop a => a %1 -> b -> b
dropThen x b = case drop x of
  () -> b

-- | Runs the action, then drops `x`; drops it also when the action raises
-- (inserted around the rest of an `IO` block, FEAT-0145).
dropAfter :: forall (a :: LType) r. Drop a => IO r -> a %1 -> IO r
dropAfter act x = finalizeAfter drop act x

-- | Runs the action, then releases `x`; releases it also when the action
-- raises (inserted around the rest of an `IO` block, FEAT-0145).
releaseAfter :: forall (a :: LType) r. Release a => IO r -> a %1 -> IO r
releaseAfter act x = finalizeAfterIO release act x

-- | Runs the action, then drops `x`, and nothing when the action raises:
-- inserted for `Unique` values, whose `drop` only gives memory back,
-- which the unwinding frees as well (03-type-system.md §3.1).
dropAfterUnique :: forall (a :: LType) r. Drop a => IO r -> a %1 -> IO r
dropAfterUnique act x = finalizeOnReturn drop act x

-- | Runs the action; drops `x` only when it raises (inserted around a
-- statement between the binding of `x` and the statement that consumes
-- it, FEAT-0145). `x` is not consumed when the action returns: the type
-- says `%1` so that this module passes the linearity check; the compiler
-- inserts the call after the check.
dropOnUnwind :: forall (a :: LType) r. Drop a => a %1 -> IO r -> IO r
dropOnUnwind x act = onUnwind drop x act

-- | Runs the action; releases `x` only when it raises (as `dropOnUnwind`).
releaseOnUnwind :: forall (a :: LType) r. Release a => a %1 -> IO r -> IO r
releaseOnUnwind x act = onUnwindIO release x act
