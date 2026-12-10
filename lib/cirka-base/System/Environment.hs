-- | The program's command line and environment (base's System.Environment).
module System.Environment (module System.Environment) where

import Cirka.Base
import Cirka.Prim

getArgs :: IO [String]
getArgs = primArgCount >>= \n -> mapM primGetArg (cirkaIntFromTo 0 (n - 1))

getProgName :: IO String
getProgName = primProgName

-- | The value of the environment variable, if it is set (FEAT-0148). GHC
-- passes the name with its foreign encoding (`//IGNORE`), which drops
-- surrogates (BUG-0062).
lookupEnv :: String -> IO (Maybe String)
lookupEnv n = primEnvHas c >>= \k ->
  if k == 0 then return Nothing else fmap Just (primGetEnv c)
  where c = filter (not . cirkaIsSurrogate) n

-- | The value of the environment variable; GHC's `does not exist` error
-- when it is not set.
getEnv :: String -> IO String
getEnv n = lookupEnv n >>= \r -> case r of
  Just v -> return v
  Nothing -> ioError (IOError Nothing NoSuchThing "getEnv" "no environment variable" Nothing (Just n))
