{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances,
             UndecidableInstances #-}
-- | The class of writer monads (mtl's Control.Monad.Writer.Class).
module Control.Monad.Writer.Class (MonadWriter(..), listens, censor) where

import Cirka.Base
import Control.Monad.Trans.Class (lift)
import Control.Monad.Trans.Except (ExceptT(..), runExceptT)
import Control.Monad.Trans.Maybe (MaybeT(..))
import Control.Monad.Trans.Reader (ReaderT, mapReaderT)
import qualified Control.Monad.Trans.State.Lazy as Lazy
import qualified Control.Monad.Trans.State.Strict as Strict
import qualified Control.Monad.Trans.Writer.Lazy as LazyW
import qualified Control.Monad.Trans.Writer.Strict as StrictW

class (Monoid w, Monad m) => MonadWriter w m | m -> w where
  writer :: (a, w) -> m a
  writer ~(a, w) = do
    tell w
    return a
  tell :: w -> m ()
  tell w = writer ((), w)
  listen :: m a -> m (a, w)
  pass :: m (a, w -> w) -> m a

listens :: MonadWriter w m => (w -> b) -> m a -> m (a, b)
listens f m = do
  ~(a, w) <- listen m
  return (a, f w)

censor :: MonadWriter w m => (w -> w) -> m a -> m a
censor f m = pass (do
  a <- m
  return (a, f))

instance (Monoid w, Monad m) => MonadWriter w (LazyW.WriterT w m) where
  writer = LazyW.writer
  tell = LazyW.tell
  listen = LazyW.listen
  pass = LazyW.pass

instance (Monoid w, Monad m) => MonadWriter w (StrictW.WriterT w m) where
  writer = StrictW.writer
  tell = StrictW.tell
  listen = StrictW.listen
  pass = StrictW.pass

instance MonadWriter w m => MonadWriter w (ReaderT r m) where
  writer x = lift (writer x)
  tell w = lift (tell w)
  listen m = mapReaderT listen m
  pass m = mapReaderT pass m

instance MonadWriter w m => MonadWriter w (Lazy.StateT s m) where
  writer x = lift (writer x)
  tell w = lift (tell w)
  listen m = Lazy.StateT (\s -> do
    ~((a, s'), w) <- listen (Lazy.runStateT m s)
    return ((a, w), s'))
  pass m = Lazy.StateT (\s -> pass (do
    ~((a, f), s') <- Lazy.runStateT m s
    return ((a, s'), f)))

instance MonadWriter w m => MonadWriter w (Strict.StateT s m) where
  writer x = lift (writer x)
  tell w = lift (tell w)
  listen m = Strict.StateT (\s -> do
    ((a, s'), w) <- listen (Strict.runStateT m s)
    return ((a, w), s'))
  pass m = Strict.StateT (\s -> pass (do
    ((a, f), s') <- Strict.runStateT m s
    return ((a, s'), f)))

instance MonadWriter w m => MonadWriter w (ExceptT e m) where
  writer x = lift (writer x)
  tell w = lift (tell w)
  listen m = ExceptT (do
    (a, w) <- listen (runExceptT m)
    return (fmap (\r -> (r, w)) a))
  pass m = ExceptT (pass (do
    a <- runExceptT m
    return (case a of
      Left l -> (Left l, id)
      Right (r, f) -> (Right r, f))))

instance MonadWriter w m => MonadWriter w (MaybeT m) where
  writer x = lift (writer x)
  tell w = lift (tell w)
  listen m = MaybeT (do
    (a, w) <- listen (runMaybeT m)
    return (fmap (\r -> (r, w)) a))
  pass m = MaybeT (pass (do
    a <- runMaybeT m
    return (case a of
      Nothing -> (Nothing, id)
      Just (v, f) -> (Just v, f))))
