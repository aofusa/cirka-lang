-- | Monads in which IO computations can be embedded (base's
-- Control.Monad.IO.Class).
module Control.Monad.IO.Class (MonadIO(..)) where

import Cirka.Base

class Monad m => MonadIO m where
  liftIO :: IO a -> m a

instance MonadIO IO where
  liftIO io = io
