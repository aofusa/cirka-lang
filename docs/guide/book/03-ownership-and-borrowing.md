# 所有権と借用

[目次 (README)](../README.md) | 前: [02-data-and-traits.md](02-data-and-traits.md) | 次: [04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md)

CirkaLang には GC がありません。メモリは、所有権・精密な参照カウント (Perceus)・リージョンで管理します。
この章では、Rust を知っている人が対応を掴めるように、Rust との対比から始めます。

## 1. Rust との対比

| 考え方 | Rust | CirkaLang |
|--------|------|-----------|
| 値を 1 回だけ使わせる | 所有権の移動 (既定)。移動した後に使うと `E0382` | 多重度 `lin` の束縛子。2 回使うと `E0303`。使わなければ、捨てられる型ならコンパイラが後始末を入れ、捨てられない型 (構築子のない `LType` など) なら `E0302` |
| 何回でも使える値 | `Copy` の型・`Rc` / `Arc` | 共有できる型 (`Type`)。値の複製は参照カウントが行い、利用者は意識しない |
| 一意な値 (その場で更新) | `&mut T`・所有している `Vec<T>` | `Unique a` (線形な型 `LType`)。更新は、共有されていなければその場で行われる |
| 一時的に貸す | `&T` / `&mut T` | `borrow x as a { … }`。ブロックの中だけ `a` で読み書きし、終わると所有者に戻る |
| 貸す期間 | ライフタイム `'a` | 領域の変数 `r` (多重度 0 で消える)。貸した値は、領域の外に出せない |
| 破棄の処理 | `Drop` (スコープの終わりで自動) | 純粋な `Drop` と、`IO` の `Release`。使わなかった線形な値には、コンパイラが挿入する |
| メモリの解放 | 所有者のスコープの終わり | 参照カウント (Perceus) が、最後の使用の直後に行う。リージョンは、終わりでまとめて |
| 使い忘れ・リーク | 安全 (検出しない) | 安全だが検出して警告する (`W0308`、`CIRKA_LEAK_CHECK=1`) |
| 循環する参照 | `Rc` の循環はリーク | リージョンの中のハンドルなら、リージョンの終わりで解放される |
| スレッドに渡せるか | `Send` / `Sync` | `Send` (コンパイラが型の構造から解く。利用者は `impl` を書けない) |
| `unsafe` | 利用者が書ける | `unsafe` の印はない。ただし C との境界 (`extern` の宣言と `Foreign` のポインタの操作 `peek`・`poke`・`mallocBytes`・`freeBytes`・`freeFunPtr` など) は検査されず、誤った使い方 (解放後の使用・誤った宣言) はメモリ安全を壊しうる ([06](06-ffi-and-interop.md) §5)。それ以外の利用者のコードはメモリ安全 |
| 型で証明する | (ない) | 多重度 0 の証明・洗練型。示された義務は消去され、実行時の費用はない (示せず実行時に検査する義務だけが費用になる: [04](04-dependent-types-and-proofs.md)) |

Rust との大きな違いは 2 つです。

- 共有できる値には、所有権の注釈が要りません。参照カウントが、複製と解放を自動で行います。
  所有権の道具 (`lin`・`Unique`・`borrow`) は、**その場更新**と**資源の確実な後始末**が欲しいときだけ使います。
- 借用に、ライフタイムの注釈 (`'a`) の代わりに領域の変数 `r` を使います。`r` は型の中だけにあり、実行時には消えます。

## 2. 多重度: `erased`・`lin`・`many`

束縛子 (仮引数や `let`) には、使える回数を表す**多重度**があります (QTT: Quantitative Type Theory)。

| 書き方 | 多重度 | 意味 |
|--------|--------|------|
| `erased x : A` | 0 | 実行時に存在しない。型・証明・述語に使う。実行時に使うと `E0304` |
| `lin x : A` | 1 | 多くて 1 回使う (資源を持つ型の値を 2 回使うと `E0303`。使わないのは、捨てられる型のときだけ許される: §4) |
| `many x : A`、または仮引数で何も書かない | ω | 何回でも使える (既定。型が `Type` などの宇宙の仮引数は 0) |
| `let x = e` (何も書かない) | `e` の型が `LType` なら 1、そうでなければ ω | `let lin`・`let many`・`let erased` で明示できる |

型にも種類があります。

- `Type` は、共有できる値の型です。
- `LType` は、線形にしか使えない値の型です。`Unique a`、`data Box -> LType { … }` と明示した型、線形な値をフィールドに持つデータ型が `LType` です。
- `Int`・`Char`・`String` のような資源を持たない型の値は、`lin` の束縛子でも何回使ってもかまいません。

多重度 ω の束縛子に線形な型を使うと `E0301` です。

```cirka,fail=E0301
module Main;

fn shared(u : Unique Int) -> Int { freeze u }

fn main() -> IO () { pure () }
```

`lin` に書き直します。`Unique a` は `freeze` で、共有できる値 `a` に戻せます。

## 3. 線形な値

`lin` の値は、多くて 1 回使います (使わないときは、捨てられる型ならコンパイラが後始末を入れます)。次のプログラムでは、`Box` が線形な型で、`open` が受け取った `Box` を 1 回だけ使って取り出します。
分岐では、すべての枝で同じように使わなければなりません (使わない枝があるときは、その型を捨ててよい場合だけ許されます)。

```cirka
module Main;

-- Linear values: consumed exactly once (or dropped implicitly).
data Box -> LType {
  MkBox : (lin u : Unique Int) -> Box;
}

fn open(lin b : Box) -> Int {
  match b {
    MkBox u => freeze u;
  }
}

fn swap[implicit a : Type, implicit b : Type](lin p : (a, b)) -> (b, a) {
  match p {
    (x, y) => (y, x);
  }
}

fn consume(lin u : Unique Int, b : Bool) -> Int { if (b) { freeze u + 1 } else { 0 } }

fn main() -> IO () do {
  printInt (open (MkBox (unique 41)) + 1);
  printInt (fst (swap (1, 2)));
  printInt (consume (unique 1) True + consume (unique 2) False);
  let lin b = MkBox (unique 7);
  printInt (open b)
}
```

```output
42
2
2
7
```

線形な値の使い方を間違えると、次の診断になります。

| コード | 内容 |
|--------|------|
| `E0301` | 線形な型の値を `many` で束縛した (トップレベルの値にした) |
| `E0302` | 線形な値を使っていない (捨てられない型) |
| `E0303` | 線形な値を 2 回使った |
| `E0305` | 線形な値を、何回も使われうる値 (クロージャなど) が捕らえた |
| `E0306` | 線形な値を、ある枝では使い、ほかの枝では使っていない |

```cirka,fail=E0303
module Main;

fn twice(lin u : Unique Int) -> Int { freeze u + freeze u }

fn main() -> IO () { pure () }
```

```cirka,fail=E0302
module Main;

data Token -> LType {}

fn forget(lin t : Token) -> Int { 0 }

fn main() -> IO () { pure () }
```

線形な値をクロージャが捕らえると、そのクロージャも「1 回だけ使う」ものになります。何回も呼ばれうる関数に渡すと `E0305` です。

```cirka,fail=E0305
module Main;

fn applyTwice(f : Int -> Int) -> Int { f (f 0) }

fn leak(lin u : Unique Int) -> Int { applyTwice (\x => x + freeze u) }

fn main() -> IO () { pure () }
```

## 4. 解放: Perceus・`Drop`・`Release`

### 参照カウント (Perceus)

コンパイラは、共有できる値の参照カウントの増減 (`dup` と `drop`) を、変数の最後の使用に合わせて**正確に**挿入します (Perceus)。
値の最後の使用の直後に解放されるので、不要なメモリが長く残りません。値を作り直す代わりに、共有されていなければ**その場で再利用**します
(一意な配列の更新がコピーなしで済むのはこのためです)。

### 線形な値を使わなかったとき

線形な値を使わずに捨てるとき、型によってコンパイラが後始末を挿入します。

- メモリだけの型は、何もしません (Perceus が解放します)。
- 終了処理を持つ型は、`Drop` か `Release` の `impl` で終了処理を書きます。

```text
trait Drop(a : LType)    { fn drop(lin x : a) -> (); }       -- 純粋
trait Release(a : LType) { fn release(lin x : a) -> IO (); } -- IO
```

純粋な式では、値を使わないパスの先頭で `drop` が呼ばれます。動作 (`IO`) の中では、`Drop` もパスの終わりに呼ばれます (`Drop` が `Release` より優先されます)。

```cirka
-- Finalizers outside actions (spec-v0.0.2.md §5.3): `drop` before the
-- rest of the path that does not use the value; in an action, `Drop` is
-- preferred to `Release`.

data Buf -> LType {
  MkBuf : Int -> Buf;
}

impl Drop Buf {
  fn drop(x0) {
    match x0 {
      MkBuf _ => MkUnit;
    }
  }
}

-- Dropped before the rest of the path (the function keeps its arity).
fn ignore(lin b : Buf, n : Int) -> Int { n * 2 }

fn pick(c : Bool, lin b : Buf) -> Int { if (c) { match b { MkBuf n => n; } } else { 0 } }

-- A let binding that is not used.
fn letUnused(n : Int) -> Int { let b = MkBuf n; n + 1 }

-- In an action, dropped at the end (Drop is preferred over Release).
fn act() -> IO () do {
  b <- pure1 (MkBuf 3);
  putStrLn "act"
}

fn main() -> IO () do {
  printInt (ignore (MkBuf 1) 5);
  printInt (pick True (MkBuf 7));
  printInt (pick False (MkBuf 7));
  printInt (letUnused 4);
  act
}
```

```output
10
7
0
5
act
```

`Release` は `IO` の動作の中で、値を使わない**パスの終わりに、あとで束縛したものから**呼ばれます (分岐の片方だけで使う値は、使わない枝の終わりで解放されます。Rust の `Drop` に近い使い方です)。純粋な式で `Release` しか持たない値を捨てると `E0307` です。
`deriving (Release)` で、フィールドを順に解放する `impl` を作れます。

```cirka
-- Finalizers in actions (spec-v0.0.2.md §5.3): a linear value that a path
-- does not use is released at the end of the action, the last bound first.

data Res -> LType {
  MkRes : String -> Res;
}

impl Release Res {
  fn release(x0) {
    match x0 {
      MkRes n => putStrLn ("release " ++ n);
    }
  }
}

fn open(n : String) -> IO1 Res do {
  putStrLn ("open " ++ n);
  pure1 (MkRes n)
}

fn use(lin r : Res) -> IO () {
  match r {
    MkRes n => putStrLn ("use " ++ n);
  }
}

fn twoUnused() -> IO () do {
  a <- open "a";
  b <- open "b";
  putStrLn "body"
}

-- Used on one path only: released at the end of the other path.
fn maybeUse(c : Bool) -> IO () do {
  r <- open "r";
  if (c) { use r } else { putStrLn "not used" };
  putStrLn "after"
}

data Two -> LType {
  MkTwo : Res -> Res -> Two;
}

-- The fields of a matched value belong to the branch.
fn oneField(lin t : Two) -> IO () {
  match t {
    MkTwo x y => use y;
  }
}

-- A type that holds resources gets its finalizer by deriving: the fields
-- are released in order.
data Three -> LType deriving (Release) {
  MkThree : Res -> Int -> Res -> Three;
}

data Box(a) deriving (Release) { MkBox a; }

fn derived() -> IO () do {
  a <- open "a";
  b <- open "b";
  t <- pure1 (MkThree a 1 b);
  c <- open "c";
  bx <- pure1 (MkBox c);
  putStrLn "body"
}

-- A parameter of a function returning an action.
fn later(lin r : Res, n : Int) -> IO () { printInt n }

fn main() -> IO () do {
  twoUnused;
  maybeUse True;
  maybeUse False;
  x <- open "x";
  y <- open "y";
  oneField (MkTwo x y);
  derived;
  z <- open "z";
  later z 7;
  putStrLn "end"
}
```

```output
open a
open b
body
release b
release a
open r
use r
after
open r
not used
release r
after
open x
open y
use y
release x
open a
open b
open c
body
release c
release a
release b
open z
7
release z
end
```

- 共有できる型には `Drop`・`Release` の `impl` を書けません (`E1258`)。
- 終了処理を持つ値を保持する束縛子を使わないままにすると、`W0308` (リークの警告) です。

## 5. 借用

線形な値 (`Unique`) を一時的に読み書きするには、**借用**を使います。`borrow x as a { … }` は、ブロックの間だけ `x` を `a` として貸し、
終わると所有者に結果と一緒に戻します。結果の型は `(返ってくる所有者, ブロックの結果)` の組です。

```text
borrow arr as a in r do { … }     -- 領域に名前をつけるとき (`in r`)
borrow arr as a { … }             -- 名前をつけないとき
borrowIO f as h do { … }          -- IO の動作の中で借りる
```

- 貸した値は `Ref (Unique T) r` の型で、`Borrow (Unique T) r a` の動作で読み書きします。
- 領域 `r` は多重度 0 で、型の中だけにあります。借用の結果に `a` を含められないので、**借りた値はブロックの外に出せません**。

```cirka
module Main;

import Data.Array as A;
import Data.Borrow;

fn sumFrom[implicit r : Region](a : Ref (Unique (A.Array Int)) r, i : Int, n : Int, acc : Int) -> Borrow (Unique (A.Array Int)) r Int {
  if (i >= n) { pure acc } else do {
    x <- A.readB a i;
    sumFrom a (i + 1) n (acc + x)
  }
}

-- The region is named to give an operation its type.
fn sumAll(lin arr : Unique (A.Array Int)) -> (Unique (A.Array Int), Int) {
  borrow arr as a in r do {
    n <- (A.lengthB a : Borrow (Unique (A.Array Int)) r Int);
    sumFrom a 0 n 0
  }
}

-- The sum and the size of the array, which the borrow gives back.
fn sumAndSize(xs : List Int) -> Int {
  match sumAll (A.fromListU xs) {
    (b, s) => s * 10 + A.size (freeze b)
  }
}

fn main() -> IO () do {
  printInt (sumAndSize [10, 20, 30])
}
```

```output
603
```

`IO` の動作の中で、ファイルを借りることもできます (`borrowIO`)。ブロックの中で書き、終わったら所有者がファイルを閉じます。

```cirka
-- A file lent to a block of actions (spec-v0.0.3.md §2): the block writes
-- and the owner gets the file back to close it.
import Data.Borrow;
import Std.Fs as Fs;
import Std.Process as P;

-- Two writes through a borrow; the results are combined in the block.
fn writeTwice(lin f : Fs.File) -> IO1 (Fs.File, Bool) {
  borrowIO f as h do {
    a <- Fs.writeB h "one\n";
    b <- Fs.writeB h "two\n";
    liftIO (putStrLn "written");
    pure (isOk a && isOk b)
  }
}

-- The first bytes, then the rest, through one borrow.
fn readParts(lin f : Fs.File) -> IO1 (Fs.File, String) {
  borrowIO f as h do {
    a <- Fs.readB h 4;
    b <- Fs.readAllB h;
    pure (show a ++ " " ++ show b)
  }
}

fn main(fs : Cap FileSystem) -> IO () do {
  pid <- P.processId;
  let path = "/tmp/cirka-borrow-file-" ++ show pid ++ ".txt";
  r <- Fs.create fs path;
  match r {
    Err e => print e;
    Ok f => do {
      p <- writeTwice f;
      match p {
        (f, ok) => do {
          c <- Fs.close f;
          print (ok && isOk c)
        };
      }
    };
  };
  r2 <- Fs.openRead fs path;
  match r2 {
    Err e => print e;
    Ok f => do {
      p <- readParts f;
      match p {
        (f, s) => do {
          putStrLn s;
          c <- Fs.close f;
          print (isOk c)
        };
      }
    };
  };
  d <- Fs.removeFile fs path;
  print (isOk d)
}
```

```output
written
True
Ok "one\n" Ok "two\n"
True
True
```

借りた値を結果に入れると、型が合わず拒否されます。

```cirka,fail=E1200
import Data.Array.Unboxed as U;
import Data.Borrow;

fn main() -> IO () do {
  let arr = U.new 4 (0 : Int);
  match (borrow arr as a { pure a }) {
    (arr2, t) => print (U.size (freeze arr2));
  }
}
```

## 6. 一意な配列をその場で更新する

`Unique (Array a)` は、共有されていなければ、更新がコピーなしで済む配列です。`read`・`write`・`swap` が、新しい所有者を返します。
`freeze` で共有できる値に戻します。次は、一意な配列でのクイックソートです。更新のたびにコピーしないので、配列は 1 つのまま並べ替わります。

```cirka
-- Unique boxed arrays (FEAT-0211): in-place quicksort with `read` /
-- `write` / `swap`, `Ur` results, and `freeze` at the end. No update copies.
import Data.Array as A;

fn partition(
  lin u : Unique (A.Array Int),
  p : Int,
  i : Int,
  j : Int,
  hi : Int
) -> (Unique (A.Array Int), Int) {
  if (j >= hi) {
    (A.swap u i hi, i)
  } else {
    match A.read u j {
      (u, MkUr x) => if (x < p) {
        partition (A.swap u i j) p (i + 1) (j + 1) hi
      } else {
        partition u p i (j + 1) hi
      };
    }
  }
}

fn qsort(lin u : Unique (A.Array Int), lo : Int, hi : Int) -> Unique (A.Array Int) {
  if (lo >= hi) {
    u
  } else {
    match A.read u hi {
      (u, MkUr p) => match partition u p lo lo hi {
        (u, m) => qsort (qsort u lo (m - 1)) (m + 1) hi;
      };
    }
  }
}

fn fill(lin u : Unique (A.Array Int), i : Int, n : Int, seed : Int) -> Unique (A.Array Int) {
  if (i >= n) {
    u
  } else {
    fill (A.write u i (seed % 1000)) (i + 1) n ((seed * 1103515245 + 12345) % 2147483648)
  }
}

fn sorted(a : A.Array Int, i : Int) -> Bool {
  if (i + 1 >= A.size a) { True } else { a A.! i <= a A.! (i + 1) && sorted a (i + 1) }
}

fn sortAll(lin u : Unique (A.Array Int)) -> A.Array Int {
  match A.length u {
    (u, len) => freeze (qsort u 0 (len - 1));
  }
}

fn main() -> IO () do {
  let n = 2000;
  let u = fill (A.new n 0) 0 n 42;
  let u = A.modify u 0 (\x => x + 1);
  let a = sortAll u;
  printInt (A.size a);
  putStrLn (show (sorted a 0));
  printInt (a A.! 0 + a A.! (n - 1));
  let small = A.fromListU [5, 3, 9, 1];
  putStrLn (show (sortAll small))
}
```

```output
2000
True
999
[1, 3, 5, 9]
```

## 7. リージョン

`Data.Region` の `withRegion` は、新しいリージョンを作って関数を実行し、終わりにその中の値をまとめて解放します。
リージョンの中のハンドル (`RefIn r a`) は参照カウントを持たないので、**循環する構造**も、回収器なしに安全に扱えます。
ハンドルをリージョンの外に出すことはできません (領域の変数 `r` が型に残るため、`E1200` になります)。

次の例は、互いを指すノードの輪を作ります。(legacy の構文で書かれたテストです。構文の違いは [../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md) にあります。)

```cirka-legacy
-- A cyclic graph in a region (spec-v0.0.3.md §3): nodes refer to each
-- other through handles, which are not reference counted, and the whole
-- graph is freed when `withRegion` ends (no leak, no cycle collector).
import Data.Borrow (Region)
import Data.Region

-- A node: its label and its successors.
data Node (r : Region) = MkNode Int (List (RefIn r (Node r)))

label : Node r -> Int
label (MkNode n _) = n

succs : Node r -> List (RefIn r (Node r))
succs (MkNode _ s) = s

-- The labels of `k` steps along the first successors.
walk : RefIn r (Node r) -> Int -> RIO r (List Int)
walk h k = if k <= 0 then pure [] else do
  n <- readRefIn h
  rest <- next n (k - 1)
  pure (label n :: rest)

next : Node r -> Int -> RIO r (List Int)
next n k = case succs n of
  [] => pure []
  (s :: _) => walk s k

-- A ring of `n` nodes: node i points to node i + 1, the last to the first.
ring : Arena r -> Int -> RIO r (RefIn r (Node r))
ring reg n = do
  first <- newRefIn reg (MkNode 0 [])
  last <- chain reg first 1 n
  writeRefIn last (MkNode (n - 1) [first])
  pure first

-- Nodes i .. n - 1 after `prev`; the last one.
chain : Arena r -> RefIn r (Node r) -> Int -> Int -> RIO r (RefIn r (Node r))
chain reg prev i n = if i >= n then pure prev else do
  h <- newRefIn reg (MkNode i [])
  p <- readRefIn prev
  writeRefIn prev (MkNode (label p) [h])
  chain reg h (i + 1) n

-- The sum of the labels met in `k` steps.
sumWalk : RefIn r (Node r) -> Int -> Int -> RIO r Int
sumWalk h k acc = if k <= 0 then pure acc else do
  n <- readRefIn h
  case succs n of
    [] => pure (acc + label n)
    (s :: _) => sumWalk s (k - 1) (acc + label n)

-- Immutable values and a counter in the region.
counter : Arena r -> RIO r Int
counter reg = do
  greeting <- allocIn reg "hello"
  c <- newRefIn reg (0 : Int)
  modifyRefIn c (\x => x + 40)
  modifyRefIn c (\x => x + 2)
  g <- readIn greeting
  liftRIO (putStrLn g)
  readRefIn c

main : IO ()
main = do
  pair <- withRegion (\r, reg => do
    a <- newRefIn reg (MkNode 1 [])
    b <- newRefIn reg (MkNode 2 [a])
    writeRefIn a (MkNode 1 [b])
    walk a 5)
  print pair
  ringSum <- withRegion (\r, reg => do
    h <- ring reg 1000
    sumWalk h 3000 0)
  print ringSum
  c <- withRegion (\r, reg => counter reg)
  print c
```

```output
[1, 2, 1, 2, 1]
1498500
hello
42
```

ハンドルをリージョンの外に出そうとすると、拒否されます。

```cirka,fail=E1200
-- A handle cannot leave its region (spec-v0.0.3.md §3.1).
import Data.Region;

fn main() -> IO () do {
  h <- withRegion (\r, reg => newRefIn reg (1 : Int));
  print 0
}
```

## 8. リークを調べる

リークは安全の違反ではありませんが、見つけて知らせます。

- 実行テスト (`cirka test`) は、テストごとにリークを検査し、残ったオブジェクトがあると失敗にします ([07-testing-and-debugging.md](07-testing-and-debugging.md))。
- 自分のプログラムでは、デバッグ用のランタイムで `CIRKA_LEAK_CHECK=1` を付けて実行すると、終了時に残っているオブジェクトを報告します。

```sh
CIRKA_LEAK_CHECK=1 cirka run --runtime=debug prog.cirka
```

## 次の章

[04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md): 型で値の性質を表し、証明します。

---

[目次 (README)](../README.md) | 前: [02-data-and-traits.md](02-data-and-traits.md) | 次: [04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md)
