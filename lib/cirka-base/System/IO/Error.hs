-- | IO errors (base's System.IO.Error; FEAT-0145,
-- docs/design/14-achc-advanced.md §2.2): the kinds, the predicates, the
-- accessors and `catchIOError`. The record is GHC's `IOException`, which
-- Cirka.Base defines with the files and standard input that raise it.
module System.IO.Error
  ( IOError, userError, mkIOError, annotateIOError
    -- * Classifying
  , isAlreadyExistsError, isDoesNotExistError, isAlreadyInUseError, isFullError
  , isEOFError, isIllegalOperation, isPermissionError, isUserError
  , isResourceVanishedError
    -- * Attributes
  , ioeGetErrorType, ioeGetLocation, ioeGetErrorString, ioeGetHandle, ioeGetFileName
  , ioeSetErrorType, ioeSetErrorString, ioeSetLocation, ioeSetHandle, ioeSetFileName
    -- * Kinds
  , IOErrorType
  , alreadyExistsErrorType, doesNotExistErrorType, alreadyInUseErrorType, fullErrorType
  , eofErrorType, illegalOperationErrorType, permissionErrorType, userErrorType
  , resourceVanishedErrorType
  , isAlreadyExistsErrorType, isDoesNotExistErrorType, isAlreadyInUseErrorType
  , isFullErrorType, isEOFErrorType, isIllegalOperationErrorType, isPermissionErrorType
  , isUserErrorType, isResourceVanishedErrorType
    -- * Throwing and catching
  , ioError, catchIOError, tryIOError, modifyIOError
  ) where

import Cirka.Base
import Control.Exception (catch, try)

-- | An error of kind `t` at `location`, without a description.
mkIOError :: IOErrorType -> String -> Maybe Handle -> Maybe FilePath -> IOError
mkIOError t location h path = IOError h t location "" Nothing path

-- | Sets the location, and the handle and the file name when given.
annotateIOError :: IOError -> String -> Maybe Handle -> Maybe FilePath -> IOError
annotateIOError e location h path =
  e { ioe_handle = orElse h (ioe_handle e), ioe_location = location
    , ioe_filename = orElse path (ioe_filename e) }

orElse :: Maybe a -> Maybe a -> Maybe a
orElse (Just x) _ = Just x
orElse Nothing y = y

isAlreadyExistsError, isDoesNotExistError, isAlreadyInUseError, isFullError,
  isEOFError, isIllegalOperation, isPermissionError, isUserError,
  isResourceVanishedError :: IOError -> Bool
isAlreadyExistsError = isAlreadyExistsErrorType . ioeGetErrorType
isDoesNotExistError = isDoesNotExistErrorType . ioeGetErrorType
isAlreadyInUseError = isAlreadyInUseErrorType . ioeGetErrorType
isFullError = isFullErrorType . ioeGetErrorType
isEOFError = isEOFErrorType . ioeGetErrorType
isIllegalOperation = isIllegalOperationErrorType . ioeGetErrorType
isPermissionError = isPermissionErrorType . ioeGetErrorType
isUserError = isUserErrorType . ioeGetErrorType
isResourceVanishedError = isResourceVanishedErrorType . ioeGetErrorType

alreadyExistsErrorType, doesNotExistErrorType, alreadyInUseErrorType, fullErrorType,
  eofErrorType, illegalOperationErrorType, permissionErrorType, userErrorType,
  resourceVanishedErrorType :: IOErrorType
alreadyExistsErrorType = AlreadyExists
doesNotExistErrorType = NoSuchThing
alreadyInUseErrorType = ResourceBusy
fullErrorType = ResourceExhausted
eofErrorType = EOF
illegalOperationErrorType = IllegalOperation
permissionErrorType = PermissionDenied
userErrorType = UserError
resourceVanishedErrorType = ResourceVanished

isAlreadyExistsErrorType, isDoesNotExistErrorType, isAlreadyInUseErrorType,
  isFullErrorType, isEOFErrorType, isIllegalOperationErrorType, isPermissionErrorType,
  isUserErrorType, isResourceVanishedErrorType :: IOErrorType -> Bool
isAlreadyExistsErrorType t = t == AlreadyExists
isDoesNotExistErrorType t = t == NoSuchThing
isAlreadyInUseErrorType t = t == ResourceBusy
isFullErrorType t = t == ResourceExhausted
isEOFErrorType t = t == EOF
isIllegalOperationErrorType t = t == IllegalOperation
isPermissionErrorType t = t == PermissionDenied
isUserErrorType t = t == UserError
isResourceVanishedErrorType t = t == ResourceVanished

ioeGetErrorType :: IOError -> IOErrorType
ioeGetErrorType = ioe_type

-- | The description of a user error, else the text of its kind.
ioeGetErrorString :: IOError -> String
ioeGetErrorString e
  | isUserErrorType (ioe_type e) = ioe_description e
  | otherwise = show (ioe_type e)

ioeGetLocation :: IOError -> String
ioeGetLocation = ioe_location

ioeGetHandle :: IOError -> Maybe Handle
ioeGetHandle = ioe_handle

ioeGetFileName :: IOError -> Maybe FilePath
ioeGetFileName = ioe_filename

ioeSetErrorType :: IOError -> IOErrorType -> IOError
ioeSetErrorType e t = e { ioe_type = t }

ioeSetErrorString :: IOError -> String -> IOError
ioeSetErrorString e s = e { ioe_description = s }

ioeSetLocation :: IOError -> String -> IOError
ioeSetLocation e s = e { ioe_location = s }

ioeSetHandle :: IOError -> Handle -> IOError
ioeSetHandle e h = e { ioe_handle = Just h }

ioeSetFileName :: IOError -> FilePath -> IOError
ioeSetFileName e path = e { ioe_filename = Just path }

catchIOError :: IO a -> (IOError -> IO a) -> IO a
catchIOError = catch

tryIOError :: IO a -> IO (Either IOError a)
tryIOError = try

-- | Runs the action and changes the `IOError` it raises with `f`.
modifyIOError :: (IOError -> IOError) -> IO a -> IO a
modifyIOError f io = catch io (\e -> ioError (f e))
