-- | Reader monads with the class (mtl's Control.Monad.Reader).
module Control.Monad.Reader
  ( MonadReader(..), asks
  , Reader, runReader, mapReader, withReader
  , ReaderT(..), mapReaderT, withReaderT
  , module Control.Monad, module Control.Monad.Trans
  ) where

import Control.Monad
import Control.Monad.Reader.Class
import Control.Monad.Trans
import Control.Monad.Trans.Reader
  (Reader, runReader, mapReader, withReader, ReaderT(..), mapReaderT, withReaderT)
