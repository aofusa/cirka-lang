{-# LANGUAGE RankNTypes #-}
-- | Exceptions (base's Control.Exception, FEAT-0145;
-- docs/design/14-achc-advanced.md §2.2). The exception types and the
-- class live in Cirka.Base; the type key of `Exception`
-- (`cirkaExceptionType`) is not exported. There are no asynchronous
-- exceptions, so `mask` passes the identity as the restore function.
module Control.Exception
  ( -- * The exception type and the class
    SomeException(..)
  , Exception(toException, fromException, displayException)
    -- * The exceptions of the runtime and the base library
  , ErrorCall(..)
  , ArithException(..)
  , ArrayException(..)
  , AssertionFailed(..)
  , PatternMatchFail(..)
  , RecSelError(..)
  , RecConError(..)
  , RecUpdError(..)
  , NoMethodError(..)
  , NonTermination(..)
  , IOException
    -- * Throwing
  , throw
  , throwIO
  , ioError
    -- * Catching
  , catch
  , catches
  , Handler(..)
  , catchJust
  , handle
  , handleJust
  , try
  , tryJust
  , evaluate
  , mapException
    -- * Cleanup
  , bracket
  , bracket_
  , bracketOnError
  , finally
  , onException
    -- * Masking
  , mask
  , mask_
  , uninterruptibleMask
  , uninterruptibleMask_
  , interruptible
  , allowInterrupt
  ) where

import Cirka.Base
import Cirka.Prim (Exn, primCatch, primRaiseIO, primEvaluate, primRunIO)

-- | Runs the action; an exception of type `e` that it raises goes to the
-- handler. Any other exception goes on as it was raised.
catch :: Exception e => IO a -> (e -> IO a) -> IO a
catch act h = primCatch act (\x -> case fromException (cirkaSomeException x) of
  Just e -> h e
  Nothing -> primRaiseIO x)

-- | A handler of `catches`: the exceptions of one type.
data Handler a = forall e. Exception e => Handler (e -> IO a)

instance Functor Handler where
  fmap f (Handler h) = Handler (\e -> fmap f (h e))

-- | Runs the action; an exception goes to the first handler of its type.
catches :: IO a -> [Handler a] -> IO a
catches act handlers = primCatch act (cirkaHandlers handlers)

cirkaHandlers :: [Handler a] -> Exn -> IO a
cirkaHandlers handlers x = go handlers
  where
    se = cirkaSomeException x
    go [] = primRaiseIO x
    go (Handler h : hs) = case fromException se of
      Just e -> h e
      Nothing -> go hs

-- | `catch` for the exceptions that the predicate selects.
catchJust :: Exception e => (e -> Maybe b) -> IO a -> (b -> IO a) -> IO a
catchJust p act h = primCatch act (\x -> case fromException (cirkaSomeException x) of
  Just e -> case p e of
    Just b -> h b
    Nothing -> primRaiseIO x
  Nothing -> primRaiseIO x)

handle :: Exception e => (e -> IO a) -> IO a -> IO a
handle h act = catch act h

handleJust :: Exception e => (e -> Maybe b) -> (b -> IO a) -> IO a -> IO a
handleJust p h act = catchJust p act h

-- | The result of the action, or the exception of type `e` it raised.
try :: Exception e => IO a -> IO (Either e a)
try act = catch (act >>= \v -> return (Right v)) (\e -> return (Left e))

tryJust :: Exception e => (e -> Maybe b) -> IO a -> IO (Either b a)
tryJust p act = catchJust p (act >>= \v -> return (Right v)) (\b -> return (Left b))

-- | Evaluates the value to weak head normal form when the action runs, so
-- that its exception is raised there.
evaluate :: a -> IO a
evaluate = primEvaluate

-- | The value, with an exception of type `e1` that its evaluation raises
-- replaced by `f` of it.
mapException :: (Exception e1, Exception e2) => (e1 -> e2) -> a -> a
mapException f v = primRunIO (catch (evaluate v) (\e -> throwIO (f e)))

-- | Runs the action; when it raises, runs the second one and raises the
-- same exception again.
onException :: IO a -> IO b -> IO a
onException act what = primCatch act (\x -> what >> primRaiseIO x)

-- | Acquires a resource, uses it, and releases it, also when the use
-- raises an exception.
bracket :: IO a -> (a -> IO b) -> (a -> IO c) -> IO c
bracket before after thing = do
  a <- before
  r <- thing a `onException` after a
  _ <- after a
  return r

bracket_ :: IO a -> IO b -> IO c -> IO c
bracket_ before after thing = bracket before (\_ -> after) (\_ -> thing)

-- | `bracket` that releases the resource only when the use raises.
bracketOnError :: IO a -> (a -> IO b) -> (a -> IO c) -> IO c
bracketOnError before after thing = do
  a <- before
  thing a `onException` after a

-- | Runs the second action after the first, also when the first raises.
finally :: IO a -> IO b -> IO a
finally act sequel = do
  r <- act `onException` sequel
  _ <- sequel
  return r

mask :: ((forall a. IO a -> IO a) -> IO b) -> IO b
mask io = io id

mask_ :: IO a -> IO a
mask_ io = io

uninterruptibleMask :: ((forall a. IO a -> IO a) -> IO b) -> IO b
uninterruptibleMask io = io id

uninterruptibleMask_ :: IO a -> IO a
uninterruptibleMask_ io = io

interruptible :: IO a -> IO a
interruptible io = io

allowInterrupt :: IO ()
allowInterrupt = return ()
