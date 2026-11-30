-- | Exceptions (base's Control.Exception, FEAT-0145;
-- docs/design/14-achc-advanced.md §2.2). The exception types and the
-- class live in Cirka.Base; the type key of `Exception`
-- (`cirkaExceptionType`) is not exported.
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
    -- * Throwing
  , throw
  , throwIO
  ) where

import Cirka.Base
