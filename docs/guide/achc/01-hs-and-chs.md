# aCHC: `.hs` と `.chs`

[目次 (README)](../README.md) | 前: [../syntax/ai-cheatsheet.md](../syntax/ai-cheatsheet.md) | 次: [../examples/01-hello-and-cli.md](../examples/01-hello-and-cli.md)

**aCHC** (aofusa's CirkaHaskellCompiler) は、Haskell の拡張です。CirkaLang と同じバックエンドを使って、**既存の Haskell を GC なしで動かし**、
所有権の拡張を足せます。JavaScript と TypeScript の関係に例えると、**`.hs` が `.js`、`.chs` が `.ts`** です。

| 拡張子 | モード | 既定で有効な拡張 |
|--------|--------|------------------|
| `.hs` | **Haskell モード** | なし (Haskell 2010 と、`{-# LANGUAGE … #-}` で明示した拡張) |
| `.chs` | **Cirka モード** | `CirkaOwnership` (`LinearTypes` を含む)・`BangPatterns`・`LambdaCase`・`ScopedTypeVariables` |

- `.hs` に `{-# LANGUAGE CirkaOwnership #-}` を書けば、`.chs` と同じになります。
- 両モードのモジュールは、相互に `import` できます。
- モードで変わるのは、新しい構文が使えるかと、所有権の診断の既定の水準だけです。**プログラムの意味 (評価結果) は変わりません**。
  拡張は既存の Haskell プログラムの意味を変えません。
- 型の規則 (線形専用の種など) は、どちらのモードでも常に適用されます。

## 1. `.hs`: Haskell を GC なしで動かす

Haskell 2010 と対応する拡張で書かれ、付属の `cirka-base` だけを使う Haskell のプログラムが、そのまま動きます (違いは下の表)。メモリは、参照カウント (Perceus) で管理され、GC はありません。

```hs
-- Factorials with explicit recursion, an accumulator and a fold.
fact :: Int -> Int
fact 0 = 1
fact n = n * fact (n - 1)

factAcc :: Int -> Int
factAcc n = go n 1
  where
    go 0 acc = acc
    go k acc = go (k - 1) (acc * k)

main :: IO ()
main = do
  print (fact 10)
  print (factAcc 20)
  print (product [1 .. 15])
  mapM_ (print . fact) [0 .. 5]
```

```output
3628800
2432902008176640000
1307674368000
1
1
2
6
24
120
```

```sh
achc run fact.hs
achc check fact.hs        # 型と所有権の検査だけ
```

ネイティブの実行ファイルを作らずに動かすには `achc run --interp fact.hs` (保存するたびに動かし直すなら `--watch` を足す)、式を 1 つずつ試すには `achc repl` を使います
(`.hs` の宣言と式を読みます。使い方と違いは [../book/07-testing-and-debugging.md](../book/07-testing-and-debugging.md) の「インタプリタと REPL」、会話の例は [../02-quickstart.md](../02-quickstart.md) にあります)。

遅延評価は、そのまま動きます (サンクも参照カウントで解放されます)。

### GHC との主な違い

| 項目 | aCHC |
|------|------|
| メモリの回収 | 参照カウント。循環するデータ (`let xs = 1 : xs`) は既定では回収できずリークするので、コンパイル時に警告 `W0401` を出す (`--cycles=collect` または `achc.toml` の `cycles = "collect"` で、実行時に回収する。`error` でエラーにする) |
| `performGC`・`Weak` | `performGC` は何もしない。`Weak` は参照カウントに基づく |
| 非同期例外 (`throwTo`・`timeout`・`killThread`) | 非対応 |
| `Control.Exception`・`System.IO` のハンドル | 対応 |
| Template Haskell・GHCi | 非対応 |
| `unsafePerformIO` | 提供しない (純粋性と資源の解放の時期を壊すため) |
| Hackage のパッケージ | 対象外。付属の `cirka-base` (縮小版の base と、transformers・mtl のよく使う部分) だけ |
| RTS のオプション (`+RTS -N`) | 非対応。実行時の設定は環境変数 (`CIRKA_*`) |

## 2. `.hs` で使える拡張

後期の拡張 (H5) として、型システムの拡張が動きます。前期からの `LinearTypes` などと合わせて、次のものが使えます (書き方は GHC と同じ。`LinearTypes` には aCHC の追加 `%0` があります)。

- `LinearTypes` (`%1 ->`、多重度の多相 `%m ->`)
- `GADTs`・`ExistentialQuantification`・`RankNTypes`
- `TypeFamilies`・`DataKinds`・`KindSignatures`・`FunctionalDependencies`・型レベルの `Nat` / `Symbol` (`GHC.TypeLits`)

GADT の例です。型つきの式の言語で、`eval` は式の型そのものの値を返します。

```hs
{-# LANGUAGE GADTs #-}
module Main where

-- A typed expression language with GADT equalities (FEAT-0140): `eval`
-- returns a value of the expression's own type, with no tags and no
-- run-time checks.
data Expr a where
  IntE  :: Int -> Expr Int
  BoolE :: Bool -> Expr Bool
  Add   :: Expr Int -> Expr Int -> Expr Int
  If    :: Expr Bool -> Expr a -> Expr a -> Expr a
  Eq    :: Expr Int -> Expr Int -> Expr Bool
  Pair  :: Expr b -> Expr c -> Expr (b, c)
  Fst   :: Expr (b, c) -> Expr b
  Snd   :: Expr (b, c) -> Expr c

eval :: Expr a -> a
eval (IntE n) = n
eval (BoolE b) = b
eval (Add x y) = eval x + eval y
eval (If c t e) = if eval c then eval t else eval e
eval (Eq x y) = eval x == eval y
eval (Pair x y) = (eval x, eval y)
eval (Fst p) = fst (eval p)
eval (Snd p) = snd (eval p)

-- The constructors of other types need no alternative.
evalInt :: Expr Int -> Int
evalInt (IntE n) = n
evalInt (Add x y) = evalInt x + evalInt y
evalInt (If c t e) = if eval c then evalInt t else evalInt e
evalInt (Fst p) = fst (eval p)
evalInt (Snd p) = snd (eval p)

size :: Expr a -> Int
size (Add x y) = 1 + size x + size y
size (If c t e) = 1 + size c + size t + size e
size (Eq x y) = 1 + size x + size y
size (Pair x y) = 1 + size x + size y
size (Fst p) = 1 + size p
size (Snd p) = 1 + size p
size _ = 1

-- Constant folding keeps the type.
fold :: Expr a -> Expr a
fold (Add x y) = case (fold x, fold y) of
  (IntE m, IntE n) -> IntE (m + n)
  (x', y') -> Add x' y'
fold (If c t e) = case fold c of
  BoolE True -> fold t
  BoolE False -> fold e
  c' -> If c' (fold t) (fold e)
fold (Eq x y) = Eq (fold x) (fold y)
fold (Pair x y) = Pair (fold x) (fold y)
fold (Fst p) = Fst (fold p)
fold (Snd p) = Snd (fold p)
fold e = e

seven :: Expr Int
seven = If (Eq (IntE 1) (IntE 2)) (IntE 0) (Add (IntE 3) (IntE 4))

main :: IO ()
main = do
  print (eval seven)
  print (eval (Eq (Add (IntE 1) (IntE 2)) (IntE 3)))
  print (eval (Pair (Fst (Pair (IntE 3) (BoolE True))) (Snd (Pair (IntE 0) (BoolE False)))))
  print (evalInt (Add seven (Fst (Pair (IntE 10) (BoolE True)))))
  print (size seven, size (fold seven), eval (fold seven))
  print (map eval [IntE 1, Add (IntE 2) (IntE 3), If (BoolE False) (IntE 4) (IntE 5)])
```

```output
7
True
(3,False)
17
(8,6,7)
[1,5,5]
```

`LinearTypes` は、GHC の拡張と同じです。線形な関数 `a %1 -> b` は、GHC と同じく、引数をちょうど 1 回使うものとして検査します (使われないとき (`E0302`) の扱いは `--ownership` の水準によります: §5)。

```hs
{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE LambdaCase #-}
-- LinearTypes without linear-base: linear arrows, constructors as linear
-- functions, case on linear values, and multiplicity polymorphism.
module Main where

data Pair a b = Pair a b

swapPair :: Pair a b %1 -> Pair b a
swapPair (Pair a b) = Pair b a

swapT :: (a, b) %1 -> (b, a)
swapT (x, y) = (y, x)

-- GHC 9.4 needs an eta-expansion to use a linear function as an
-- unrestricted one (aCHC also accepts `applyTwice linId`).
applyTwice :: (a -> a) -> a -> a
applyTwice f x = f (f x)

linId :: a %1 -> a
linId x = x

-- Multiplicity polymorphism.
app :: (a %m -> b) -> a %m -> b
app f x = f x

-- Case: every branch consumes the scrutinee's fields.
choose :: Bool -> (a, a) %1 -> Either (a, a) (a, a)
choose b p = case p of
  (x, y) -> if b then Left (x, y) else Right (y, x)

-- Linear lambdas and \case.
mapPair :: (a %1 -> c) -> (b %1 -> d) -> (a, b) %1 -> (c, d)
mapPair f g = \case (a, b) -> (f a, g b)

data Stream = Cons Int Stream | Nil

toList :: Stream %1 -> [Int]
toList Nil = []
toList (Cons n rest) = n : toList rest

showPair :: (Show a, Show b) => Pair a b -> String
showPair (Pair a b) = "Pair " ++ show a ++ " " ++ show b

main :: IO ()
main = do
  putStrLn (showPair (swapPair (Pair (1 :: Int) "one")))
  print (swapT (True, 'x'))
  print (applyTwice (\x -> linId x) (5 :: Int))
  print (app linId 'q', app negate (3 :: Int))
  print (choose True (1 :: Int, 2), choose False (1 :: Int, 2))
  print (mapPair Just (\x -> [x]) (1 :: Int, 2.5 :: Double))
  print (sum (toList (Cons 1 (Cons 2 (Cons 3 Nil)))))
```

```output
Pair "one" 1
('x',True)
5
('q',-3)
(Left (1,2),Right (2,1))
(Just 1,[2.5])
6
```

## 3. 所有権の拡張 (`Cirka.Ownership`・`Cirka.Borrow`)

線形な型の上に、CirkaLang と同じ所有権の道具を `Cirka.*` のモジュールとして足しています。

| 道具 | 内容 |
|------|------|
| `Unique a` | 一意な値 (その場更新)。種 `LType`。`unique`・`freeze` |
| `type T :: LType` | 利用者定義の線形専用の型 |
| `Ur a` | 線形な文脈に、共有できる値を包む |
| `Drop`・`Release` | 後始末 (RAII)。`IO` のブロックの終わりに、後で束縛したものから `release` を挿入する |
| `borrow x (\a -> …)`・`borrowMut` | 借用。所有者が結果と一緒に戻る |
| `extern "C" where` | C の関数・`OwnedPtr` の宣言 (§4) |

一意な値と線形専用の型の例です (`Cirka.Ownership` を import します)。

```hs
{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- Linear-only types (FEAT-0121): Unique, a user-declared `LType`, the kind
-- of a data type with a linear-only field, U-Arg and linear binders.
module Main where

import Cirka.Ownership
import Prelude.Linear (lseq)

-- A user-defined linear-only type.
type Token :: LType
data Token = Token Int

-- A field of a linear-only type makes the data type linear-only.
data Pair = Pair Token Int

mint :: Int -> Token
mint n = Token n

spend :: Token %1 -> Int
spend (Token n) = n

-- U-Arg: without a signature, the linear-only arguments are linear.
spendBoth a b = spend a + spend b

swapPair :: Pair %1 -> (Int, Token)
swapPair (Pair t n) = (n, t)

bump :: Unique Int %1 -> Unique Int
bump u = unique (freeze u + 1)

-- A let-bound linear-only value is used once.
twice :: Unique Int %1 -> Unique Int
twice u =
  let v = bump u
   in bump v

instance Consumable Token where
  consume (Token n) = consume n

main :: IO ()
main = do
  let u = unique (40 :: Int)
  print (freeze (twice u))
  print (spend (mint 3))
  print (spendBoth (mint 1) (mint 2))
  case swapPair (Pair (mint 7) 5) of
    (n, t) -> print (n + spend t)
  let t = mint 9
  print (t `lseq` "consumed")
  print (consume (unique 'x'))
```

```output
42
3
3
12
"consumed"
()
```

`Release` の例です。`IO` のブロックの終わりに、使われなかった資源の `release` が、後で束縛したものから順に挿入されます。

```hs
{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE KindSignatures #-}
-- RAII with Drop / Release (FEAT-0122): `release` is inserted at the end of
-- the IO block, in reverse binding order; `drop` where a value is left
-- unused (Unique has an implicit Drop).
module Main where

import Cirka.Ownership

type Res :: LType
data Res = Res (Ur String)

instance Release Res where
  release (Res (Ur n)) = putStrLn ("release " ++ n)

acquire :: String -> IO Res
acquire n = do
  putStrLn ("acquire " ++ n)
  returnL (Res (Ur n))

-- Uses a resource and gives it back.
use :: Res %1 -> IO Res
use (Res (Ur n)) = do
  putStrLn ("use " ++ n)
  returnL (Res (Ur n))

-- Consumes it explicitly (no release is inserted for it).
closeNow :: Res %1 -> IO ()
closeNow r = release r

-- A unique value left unused on one branch is dropped there.
pick :: Bool -> Unique Int %1 -> Int
pick b u = if b then freeze u else 0

block :: IO ()
block = do
  a <- acquire "a"
  b <- acquire "b"
  c <- acquire "c"
  b' <- use b
  closeNow c
  putStrLn "end of block"

main :: IO ()
main = do
  block
  print (pick True (unique 7) + pick False (unique 8))
  r <- acquire "main"
  putStrLn "done"
```

```output
acquire a
acquire b
acquire c
use b
release c
end of block
release b
release a
7
acquire main
done
release main
```

配列を借りて、所有者のまま読み書きする例です。

```hs
{-# LANGUAGE LinearTypes #-}
{-# LANGUAGE RankNTypes #-}
-- Borrows (FEAT-0124): reading through a shared borrow, writing in place
-- through an exclusive one, nested borrows; the owner comes back unchanged
-- in identity (no copy). A shareable result is returned in `Ur`.
module Main where

import Cirka.Ownership
import Cirka.Borrow
import Cirka.Array (Array)
import qualified Cirka.Array as A
import qualified Cirka.Array.Unboxed as U

total :: Ref r (Unique (Array Int)) -> Borrow r Int
total a = do
  n <- A.lengthRef a
  xs <- mapM (A.index a) [0 .. n - 1]
  return (sum xs)

double :: MutRef r (Unique (Array Int)) -> Borrow r ()
double m = do
  n <- A.lengthRef (asRef m)
  mapM_ (\i -> A.index (asRef m) i >>= \x -> A.writeAt m i (2 * x)) [0 .. n - 1]

main :: IO ()
main = do
  let arr = A.fromListU [1 .. 5 :: Int]
  case borrow arr (\a -> Ur <$> total a) of
    (arr1, Ur s) -> do
      print s
      case borrowMut arr1 double of
        (arr2, ()) -> case borrow arr2 (\a -> Ur <$> total a) of
          (arr3, Ur s2) -> do
            print s2
            print (A.toList (freeze arr3))
  -- nested: borrow a second array inside the first borrow
  let xs = U.fromListU [10, 20, 30 :: Int]
      ys = U.fromListU [1, 2, 3 :: Int]
  case borrow xs (\a -> borrowIn ys (\b -> Ur <$> mapM (U.index b) [0 .. 2])) of
    (xs', (ys', Ur bs)) -> do
      print bs
      case borrow xs' (\a -> Ur <$> mapM (U.index a) [0 .. 2]) of
        (xs'', Ur as) -> do
          print (zipWith (+) as bs)
          print (U.toList (freeze xs''), U.toList (freeze ys'))
  case borrowMut (U.newArray 3 'a') (\m -> U.writeAt m 1 'z') of
    (cs, ()) -> putStrLn (U.toList (freeze cs))
```

```output
15
30
[2,4,6,8,10]
[1,2,3]
[11,22,33]
([10,20,30],[1,2,3])
aza
```

## 4. `.chs`: Cirka モード

`.chs` では、`CirkaOwnership` などが pragma なしで有効になり、所有権の診断が**常に `strict`** (リークだけの診断もエラー) になります。

```chs
-- Existential types in Cirka mode (FEAT-0140): ownership is checked
-- strictly, a packed value moves through linear functions, and a field
-- whose consumer is linear in the hidden type uses its value once (`Ur`
-- carries an unrestricted value into the linear consumers that `show`).
module Main where

import Cirka.Ownership (Ur (..))

class Describe a where
  describe :: a -> String

instance Describe Int where
  describe n = "int " ++ show n

instance Describe Bool where
  describe b = if b then "yes" else "no"

data Box = forall a. Describe a => Box a

render :: Box -> String
render (Box x) = describe x

-- The pattern consumes the box; its value and dictionary move into the new one.
rebox :: Box %1 -> Box
rebox (Box x) = Box x

-- A hidden state and a linear consumer of it.
data Sink = forall s. Sink s (s %1 -> String)

drain :: Sink %1 -> String
drain (Sink s f) = f s

sinks :: [Sink]
sinks =
  [ Sink (Ur (3 :: Int)) (\(Ur n) -> show n)
  , Sink (Ur "abc") (\(Ur s) -> s ++ "!")
  , Sink (Ur (True, 'x')) (\(Ur (b, c)) -> [c] ++ show b)
  , Sink 'z' (\c -> [c])
  ]

main :: IO ()
main = do
  mapM_ (putStrLn . render . rebox) [Box (1 :: Int), Box True]
  mapM_ (putStrLn . drain) sinks
```

```output
int 1
yes
3
abc!
xTrue
z
```

`extern "C" where` で、C の関数を宣言できます。`OwnedPtr` は所有する C のポインタで、`free with fclose` と書くと、`IO` のブロックの終わりに閉じます (RAII)。
`BorrowedPtr` は、借りている間だけ使えるポインタです。`NULL` は `Nothing` で返ります。

```chs
-- extern "C" blocks (FEAT-0130): a C `FILE*` is an owned pointer that
-- `free with fclose` closes at the end of the IO block that holds it
-- (RAII), and that C functions borrow inside `withBorrowedIO`. NULL comes
-- back as `Nothing`. `open` keeps the result of `fopen` across the two
-- `free` statements: `Maybe (OwnedPtr CFile)` has `Release` from the
-- pointer's (FEAT-0129), so an exception there would close it (no W0305).
module Main where

import Cirka.Extern
import Cirka.Ownership (returnL)
import Data.Char (chr, ord)
import Foreign.C.String (CString, newCString)
import Foreign.C.Types (CInt)
import Foreign.Marshal.Alloc (free)

extern "C" where
  type CFile
  fopen :: CString -> CString -> IO (Nullable (OwnedPtr CFile)) free with fclose
  tmpfile :: IO (Nullable (OwnedPtr CFile)) free with fclose
  fclose :: OwnedPtr CFile %1 -> IO CInt
  fputc :: CInt -> BorrowedPtr CFile -> IO CInt
  fgetc :: BorrowedPtr CFile -> IO CInt
  rewind :: BorrowedPtr CFile -> IO ()

open :: String -> String -> IO (Maybe (OwnedPtr CFile))
open path mode = do
  p <- newCString path
  m <- newCString mode
  r <- fopen p m
  free p
  free m
  returnL r

writeAll :: String -> BorrowedPtr r CFile -> BorrowIO r ()
writeAll s h = mapM_ (\c -> fputc (fromIntegral (ord c)) h) s

readAll :: BorrowedPtr r CFile -> BorrowIO r String
readAll h = do
  c <- fgetc h
  if c < 0
    then return ""
    else do
      rest <- readAll h
      return (chr (fromIntegral c) : rest)

main :: IO ()
main = do
  missing <- open "/nonexistent-dir/file.txt" "r"
  case missing of
    Nothing -> putStrLn "fopen: Nothing"
    Just f -> do
      putStrLn "fopen: opened"
  t <- tmpfile
  case t of
    Nothing -> putStrLn "tmpfile: Nothing"
    Just f -> do
      (f, s) <- withBorrowedIO f (\h -> writeAll "hello, extern\n" h >> rewind h >> readAll h)
      putStr s
  u <- tmpfile
  case u of
    Nothing -> putStrLn "tmpfile: Nothing"
    Just g -> do
      (g, ()) <- withBorrowedIO g (writeAll "x")
      n <- fclose g
      putStrLn ("fclose: " ++ show n)
```

```output
fopen: Nothing
hello, extern
fclose: 0
```

`.chs` では、線形な値を使い忘れると誤りです。

```chs,fail=E0302
module Main where

import Cirka.Ownership

sharedInt :: Int %1 -> Int
sharedInt n = 0

main :: IO ()
main = return ()
```

## 5. 所有権の診断の水準

`.hs` (Haskell モード) では、所有権に関する診断の重大度を `--ownership=off|warn|strict` で選びます (`achc.toml` の `[compiler] ownership` でも指定でき、コマンドラインが優先です。既定は `warn`)。

| 診断 | `off` | `warn` | `strict` |
|------|-------|--------|----------|
| リークだけに関わるもの (`E0302` 使っていない線形値、`E0304` `Release` だけの値を純粋な文脈で捨てた) | 報告しない | 警告 | エラー |
| メモリ安全に関わるもの (`E0301`・`E0303`・`E0310`・`E0320`) | エラー | エラー | エラー |

- 消費されない線形値も、メモリは参照カウントで解放されます (`Release` の資源は閉じられずに残ります)。リークだけの診断を緩めても、メモリ安全は損なわれません。
- 二重使用・線形専用値の無制限な束縛・借用の脱出は、どの水準でも緩めません。
- `.chs` と `CirkaOwnership` つきのモジュールは、常に `strict` です。診断は、モジュールごとに決まります。

```sh
achc check --ownership=strict Main.hs
```

## 6. `.hs` と `.chs` を混ぜる

1 つのプログラムの中で、`.hs` と `.chs` のモジュールを混ぜられます。たとえば、`Main.hs` が `.chs` の `Counter` を import し、
`Counter.chs` が `.hs` の `Util` を import できます。`.hs` の側の、使われなかった線形な引数は、`warn` の水準では警告 (`E0302` の警告) です。

## 7. パッケージ (`achc.toml`)

```toml
[package]
name = "hello"
main = "src/Main.hs"
source-dirs = ["src"]

[compiler]
ownership = "warn"        # off | warn | strict
cycles = "warn"           # warn | error | collect
```

```sh
achc build .          # achc.toml のあるディレクトリを渡すと、それに従ってビルドする
```

## 8. 範囲

aCHC の後期 (H6 以降: 洗練型・契約・全域性・効果・セッション型の Haskell への取り込み) は、このガイドの対象外です (まだありません)。

---

[目次 (README)](../README.md) | 前: [../syntax/ai-cheatsheet.md](../syntax/ai-cheatsheet.md) | 次: [../examples/01-hello-and-cli.md](../examples/01-hello-and-cli.md)
