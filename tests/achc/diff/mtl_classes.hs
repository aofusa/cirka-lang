-- mtl-style classes (FEAT-0143): `MonadState` and `MonadReader` with
-- functional dependencies over hand-written transformers, lifting
-- instances (the liberal coverage condition), a `MonadTrans` class (a
-- class variable of kind `(* -> *) -> * -> *`), functions polymorphic in
-- the stack, and an inferred binding whose state type the monad
-- determines.
{-# LANGUAGE MultiParamTypeClasses, FunctionalDependencies, FlexibleInstances,
             UndecidableInstances #-}
module Main where

newtype Identity a = Identity { runIdentity :: a }

instance Functor Identity where
  fmap f (Identity a) = Identity (f a)
instance Applicative Identity where
  pure = Identity
  Identity f <*> Identity a = Identity (f a)
instance Monad Identity where
  Identity a >>= k = k a

newtype StateT s m a = StateT { runStateT :: s -> m (a, s) }

instance Monad m => Functor (StateT s m) where
  fmap f m = StateT $ \s -> do
    (a, s') <- runStateT m s
    return (f a, s')
instance Monad m => Applicative (StateT s m) where
  pure a = StateT $ \s -> return (a, s)
  mf <*> ma = StateT $ \s -> do
    (f, s1) <- runStateT mf s
    (a, s2) <- runStateT ma s1
    return (f a, s2)
instance Monad m => Monad (StateT s m) where
  m >>= k = StateT $ \s -> do
    (a, s') <- runStateT m s
    runStateT (k a) s'

newtype ReaderT r m a = ReaderT { runReaderT :: r -> m a }

instance Monad m => Functor (ReaderT r m) where
  fmap f m = ReaderT $ \r -> fmap f (runReaderT m r)
instance Monad m => Applicative (ReaderT r m) where
  pure a = ReaderT $ \_ -> return a
  mf <*> ma = ReaderT $ \r -> do
    f <- runReaderT mf r
    a <- runReaderT ma r
    return (f a)
instance Monad m => Monad (ReaderT r m) where
  m >>= k = ReaderT $ \r -> do
    a <- runReaderT m r
    runReaderT (k a) r

class MonadTrans t where
  lift :: Monad m => m a -> t m a

instance MonadTrans (StateT s) where
  lift m = StateT $ \s -> do
    a <- m
    return (a, s)
instance MonadTrans (ReaderT r) where
  lift m = ReaderT $ \_ -> m

class Monad m => MonadState s m | m -> s where
  get :: m s
  put :: s -> m ()

modify :: MonadState s m => (s -> s) -> m ()
modify f = do
  s <- get
  put (f s)

gets :: MonadState s m => (s -> a) -> m a
gets f = do
  s <- get
  return (f s)

class Monad m => MonadReader r m | m -> r where
  ask :: m r

asks :: MonadReader r m => (r -> a) -> m a
asks f = do
  r <- ask
  return (f r)

instance Monad m => MonadState s (StateT s m) where
  get = StateT $ \s -> return (s, s)
  put s = StateT $ \_ -> return ((), s)

instance Monad m => MonadReader r (ReaderT r m) where
  ask = ReaderT return

-- Lifting instances (liberal coverage).
instance MonadState s m => MonadState s (ReaderT r m) where
  get = lift get
  put = lift . put

instance MonadReader r m => MonadReader r (StateT s m) where
  ask = lift ask

type App = ReaderT Int (StateT [String] Identity)

-- Polymorphic in the stack: the fundeps fix the state and environment.
step :: (MonadReader Int m, MonadState [String] m) => String -> m ()
step x = do
  n <- ask
  modify (\l -> (x ++ show n) : l)

counter :: MonadState Int m => m Int
counter = do
  n <- get
  put (n + 1)
  return n

-- Inferred, with the state determined by the monad.
bump k = do
  modify (+ k)
  get

run :: App a -> Int -> [String] -> (a, [String])
run m r s = runIdentity (runStateT (runReaderT m r) s)

main :: IO ()
main = do
  let ((), logs) = run (mapM_ step ["a", "b", "c"]) 7 []
  print (reverse logs)
  let (k, s) = runIdentity (runStateT (counter >> counter >> counter) 10)
  print (k, s)
  let (b, s2) = runIdentity (runStateT (bump 5) (1 :: Int))
  print (b, s2)
  let (l, _) = run (asks (* 2)) 21 []
  print l
