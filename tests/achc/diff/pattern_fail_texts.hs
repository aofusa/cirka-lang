{-# LANGUAGE LambdaCase, MultiWayIf, BangPatterns #-}
-- The texts of failed pattern matches (BUG-0005): GHC 9.4's
-- `<loc>: Non-exhaustive patterns in function f` and the like, with the
-- location of the whole binding or expression and, for pattern bindings
-- and lazy patterns, the pattern as GHC shows it. The texts are shown
-- from after the file name, which depends on where the test runs.
import Control.Exception

data R = R { fa :: Int, fb :: Int } | Q deriving Show

data T = A | B | C deriving Show

class D a where
  dm :: a -> Int

instance D T where
  dm A = 1

f :: Int -> Int
f 0 = 1

g :: Int -> Int
g x | x > 0 = 1

two :: Int -> Int -> Int
two 0 y = y
two 1 y =
  y + 1

h :: Maybe Int -> Int
h m = case m of
  Just y -> y

k :: Maybe Int -> Int
k m = case m of
  Just y | y > 0 -> y

(|+|) :: Int -> Int -> Int
0 |+| y = y

inf :: Int -> Int -> Int
0 `inf` y = y

lz :: Maybe Int -> Int
lz ~(Just x) = x

withWhere :: Int -> Int
withWhere 0 = y
  where y = 1

Just topv = (Nothing :: Maybe Int)

-- | The text after the file name of the location.
afterFile :: String -> String
afterFile s = case s of
  '.' : 'h' : 's' : ':' : rest -> rest
  _ : rest -> afterFile rest
  [] -> s

report :: String -> IO Int -> IO ()
report name act = do
  r <- try (act >>= evaluate)
  case r of
    Left (PatternMatchFail s) -> putStrLn (name ++ ": " ++ show (afterFile s))
    Right v -> putStrLn (name ++ ": " ++ show v)

main :: IO ()
main = do
  report "function" (return (f 2))
  report "guards" (return (g (-1)))
  report "two equations" (return (two 5 1))
  report "case" (return (h Nothing))
  report "case guards" (return (k (Just 0)))
  report "lambda" (return ((\(Just x) -> x) (Nothing :: Maybe Int)))
  report "lambda two" (return ((\0 y -> y) (1 :: Int) (2 :: Int)))
  report "lambda case" (return ((\case Just x -> x) (Nothing :: Maybe Int)))
  report "lambda case guards" (return ((\case Just x | x > 0 -> x) (Just (0 :: Int))))
  report "multi-way if" (return (let n = 3 :: Int in if | n < 0 -> 1 | n > 5 -> 2))
  report "multi-line lambda" (return ((\(Just x)
      -> x) (Nothing :: Maybe Int)))
  report "instance method" (return (dm B))
  report "operator" (return ((1 :: Int) |+| 2))
  report "infix definition" (return (3 `inf` (4 :: Int)))
  report "with where" (return (withWhere 1))
  report "local function" (return (let loc 0 = 1 :: Int in loc (1 :: Int)))
  report "where function" (return (wf 2))
  report "where equations" (return (wm 2))
  report "string pattern" (return (sp "x"))
  report "variable guards" (return (let v | False = 1 :: Int in v))
  report "lazy function" (return (lz Nothing))
  report "lazy case" (return (case (Nothing :: Maybe Int) of ~(Just x) -> x))
  report "lazy lambda" (return ((\ ~(Just x) -> x) (Nothing :: Maybe Int)))
  report "top pattern" (return topv)
  report "let pattern" (return (let (a : _) = ([] :: [Int]) in a))
  report "let Just" (return (let Just b = (Nothing :: Maybe Int) in b))
  report "where pattern" (return (wh 1))
  report "guarded pattern binding" (return (let (a, b) | False = (1 :: Int, 2 :: Int) in a))
  report "nested infix" (return (let (a : b : _) = ([] :: [Int]) in a))
  report "nested infix parens" (return (let (a : (b : _)) = ([] :: [Int]) in b))
  report "infix no spaces" (return (let (a:_) = ([] :: [Int]) in a))
  report "record" (return (let R { fa = c } = Q in c))
  report "as" (return (let w@(Just _) = (Nothing :: Maybe Int) in maybe 0 id w))
  report "bang" (return (let !(Just b) = (Nothing :: Maybe Int) in b))
  report "list" (return (let [p, q] = [1 :: Int] in p))
  report "nested con" (return (let Just (Just d) = Just (Nothing :: Maybe Int) in d))
  report "negative literal" (return (let (x, -1) = (1 :: Int, 2 :: Int) in x))
  report "char literal" (return (let (y, 'a') = (1 :: Int, 'b') in y))
  report "string literal" (return (let (z, "s") = (1 :: Int, "t") in z))
  report "hex literal" (return (let (e, 0x10) = (1 :: Int, 2 :: Int) in e))
  report "spaces" (return (let (  m  ,   Just   n  ) = (1 :: Int, Nothing :: Maybe Int) in m + n))
  report "redundant parens" (return (let Just (o) = (Nothing :: Maybe Int) in o))
  r <- try (do { Just z <- return (Nothing :: Maybe Int); return z })
  either (\e -> putStrLn ("do bind: " ++ afterFile (show (e :: IOException)))) print r
  r2 <- try (evaluate (let (a : _) = ([] :: [Int]) in a))
  either (\e -> putStrLn ("shown: " ++ afterFile (show (e :: SomeException)))) print r2
  where
    wh x = let (p, Just q) = (x, Nothing :: Maybe Int) in p + q
    wf 0 = 1 :: Int
    wm 0 = 1 :: Int
    wm 1 = 2
    sp :: String -> Int
    sp "abc" = 1
