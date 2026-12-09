-- | Monad transformers (transformers' Control.Monad.Trans.Class).
module Control.Monad.Trans.Class (MonadTrans(..)) where

import Cirka.Base

class MonadTrans t where
  lift :: Monad m => m a -> t m a
