-- The transformers and mtl modules of cirka-base (FEAT-0156): state,
-- reader, writer and exceptions, alone and stacked, through the classes
-- (`MonadState`, `MonadReader`, `MonadWriter`, `MonadError`, `MonadIO`)
-- and through the transformer functions; the lazy and strict variants;
-- `Identity`; the reader instances of functions; the monoids that
-- `Control.Monad.Writer` re-exports; and a class whose superclass
-- constrains a type of its variable (FlexibleContexts).
{-# LANGUAGE FlexibleContexts #-}
module Main where

import Control.Monad.Except
import Control.Monad.Reader
import Control.Monad.State
import Control.Monad.Writer
import qualified Control.Monad.State.Strict as S
import Control.Monad.Trans.Maybe
import Data.Functor.Identity

-- State alone.
counter :: State Int Int
counter = do
  modify (+ 1)
  x <- get
  put (x * 10)
  gets (+ 2)

labels :: [String] -> State Int [String]
labels = mapM (\s -> do
  n <- get
  put (n + 1)
  return (show n ++ ":" ++ s))

-- A strict state loop.
sumTo :: Int -> Int
sumTo n = S.execState (mapM_ (\i -> S.modify' (+ i)) [1 .. n]) 0

-- Reader alone and with `local`.
data Config = Config { verbose :: Bool, name :: String }

greeting :: Reader Config String
greeting = do
  n <- asks name
  v <- asks verbose
  inner <- local (\c -> c { name = "inner" }) (asks name)
  return ((if v then "Hello, " else "Hi, ") ++ n ++ " / " ++ inner)

-- Writer alone, `listen` and `censor`.
logged :: Int -> Writer [String] Int
logged x = do
  tell ["got " ++ show x]
  (y, w) <- listen (tell ["inner"] >> return (x * 2))
  tell ["inner wrote " ++ show (length w)]
  censor (map (map succ)) (tell ["abc"])
  return y

-- Except alone.
safeDiv :: Int -> Int -> Except String Int
safeDiv _ 0 = throwError "division by zero"
safeDiv a b = return (a `div` b)

calc :: Except String Int
calc = do
  a <- safeDiv 100 5
  b <- safeDiv a 0 `catchError` (\e -> return (length e))
  liftEither (Right (a + b))

-- A stack through the classes only.
step :: (MonadReader Int m, MonadState Int m, MonadWriter [String] m, MonadError String m)
     => Int -> m ()
step x = do
  k <- ask
  s <- get
  when (x < 0) (throwError ("negative: " ++ show x))
  put (s + k * x)
  tell ["step " ++ show x]

type App = ReaderT Int (StateT Int (WriterT [String] (Except String)))

runApp :: App a -> Int -> Int -> Either String ((a, Int), [String])
runApp m k s = runExcept (runWriterT (runStateT (runReaderT m k) s))

-- An IO stack with `liftIO` and `lift`.
countdown :: StateT Int IO ()
countdown = do
  n <- get
  if n <= 0
    then liftIO (putStrLn "liftoff")
    else do
      lift (putStrLn ("t-" ++ show n))
      put (n - 1)
      countdown

-- MaybeT over State.
pop :: MaybeT (State [Int]) Int
pop = do
  xs <- lift get
  case xs of
    [] -> MaybeT (return Nothing)
    (y : ys) -> do
      lift (put ys)
      return y

popTwo :: MaybeT (State [Int]) (Int, Int)
popTwo = do
  a <- pop
  b <- pop
  return (a, b)

-- The reader instance of functions.
combined :: Int -> (Int, Int, String)
combined = do
  a <- (+ 1)
  b <- asks (* 2)
  c <- reader show
  return (a, b, c)

-- A class whose superclass constrains a type of its variable.
class MonadState Int m => Counter m where
  tick :: m Int

instance Counter (StateT Int Identity) where
  tick = do
    modify (+ 1)
    get

ticks :: Counter m => m [Int]
ticks = sequence [tick, tick, tick]

-- Lazy state: an infinite result whose prefix is used.
naturals :: State Int [Int]
naturals = do
  n <- get
  put (n + 1)
  rest <- naturals
  return (n : rest)

main :: IO ()
main = do
  print (runState counter 4)
  print (evalState (labels ["a", "b", "c"]) 7)
  print (sumTo 100000)
  putStrLn (runReader greeting (Config True "world"))
  putStrLn (runReader greeting (Config False "you"))
  print (runWriter (logged 21))
  print (runExcept calc)
  print (runExcept (safeDiv 1 0))
  print (runApp (mapM_ step [1, 2, 3]) 10 5)
  print (runApp (mapM_ step [1, -2, 3]) 10 5)
  execStateT countdown 3 >>= print
  print (runState (runMaybeT popTwo) [1, 2, 3])
  print (runState (runMaybeT popTwo) [9])
  print (combined 20)
  print (runIdentity (evalStateT ticks 40))
  print (take 5 (evalState naturals 0))
  print (runIdentity (Identity 3 >>= \x -> return (x + 1)), Identity 'x')
  print (execWriter (mapM_ (\x -> tell (Sum x, [x])) [1 .. 5 :: Int]))
