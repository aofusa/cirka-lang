# legacy (v0.0.x) と v2 (v0.1.0) の構文

[目次 (README)](../README.md) | 前: [../book/07-testing-and-debugging.md](../book/07-testing-and-debugging.md) | 次: [ai-cheatsheet.md](ai-cheatsheet.md)

CirkaLang には、2 つの表層構文があります。

- **v2** (v0.1.0 から。**既定**): AI-First 構文。ブロックは `{ … }`、並びは `;` で区切り、字下げは意味を持ちません。
- **legacy** (v0.0.x の構文): Haskell に似た、字下げで構造を決める構文。v0.0.7 までのソースを読むために残してあります。

2 つの構文は同じ AST を作ります。型検査以降は構文を知らないので、同じ意味のプログラムは同じコードになります。
**意味 (型システム・評価・メモリ管理) は変わりません**。変わるのは書き方と、診断の言葉遣い、名前解決の 2 点 (型の中の宣言していない型変数の扱いと、`impl` の変数の多重度。§3 を参照) だけです。

## 1. 構文の選び方

モジュールごとに、構文は 1 つです。次の順に、先のものが優先されます。

1. コマンドラインの `--syntax=legacy` または `--syntax=v2` (プログラム自身のモジュールにだけ効く)
2. パッケージの `cirka.toml` の `[package] syntax = "legacy"` (または `"v2"`)
3. 既定の `v2`

- 依存するパッケージは、それぞれの `cirka.toml` の `syntax` で読みます。付属のライブラリは、いつも v2 です。
- ファイルの頭のコメント (`-- syntax: v2` など) は、読みません。
- 読むモードと違う構文のファイルは、`E1011` で拒否され、直し方が案内されます。
- `edition` は、`cirka.toml` で `"0.1.0"` でなければなりません。v0.0.7 のソースのパッケージは、`edition = "0.1.0"` に改めて `syntax = "legacy"` を加えます。

## 2. 対比表

| 項目 | legacy | v2 |
|------|--------|----|
| モジュール | `module Main` | `module Main;` |
| 関数 | `f : A -> B` と `f x = e` | `fn f(x : A) -> B { e }` |
| 型変数 | `f : a -> a` (自動で束縛) | `fn f[implicit a : Type](x : a) -> a` (宣言が要る) |
| 制約 | `f : Show a => a -> String` | `fn f[implicit a : Type, Show a](x : a) -> String` |
| 複数の節 (等式の並び) | 関数ごとに `len [] = 0` と `len (_ :: xs) = …` を並べる | 本体の `match` の選択肢にする |
| 場合分け | `case e of { P => a; Q => b }` | `match e { P => a; Q => b; }` |
| 条件 | `if c then a else b` | `if (c) { a } else { b }` |
| 局所の束縛 | `let x = 1 in e` | `{ let x = 1; e }` |
| 動作の並び | 字下げされた `do` | `do { a; b }` |
| データ型 | `data T a = A a \| B` | `data T(a) { A a; B }` |
| 型の形のデータ型 | `data T (a : Type) : Type where` ... | `data T(a : Type) -> Type { C : a -> T a; }` |
| 不変条件 | `invariant p` | `... invariant (p)` (構築子の後) |
| トレイト | `trait Eq a => Ord (a : Type) where` | `trait Ord[Eq a](a : Type) { … }` |
| インスタンス | `impl Show a => Show (List a) where` | `impl[implicit a : Type, Show a] Show (List a) { … }` |
| 多重度 | `(0 x : A)`・`(1 x : A)`・`(ω x : A)` | `(erased x : A)`・`(lin x : A)`・`(many x : A)` |
| 洗練型 | `{x : A \| p}` | `refined(x : A \| p)` |
| 命題の等式 | `a = b` | `a === b` |
| 事前条件 | `requires d /= 0` (シグネチャの後。最後の明示的な仮引数の洗練) | 同じ意味は仮引数の `refined(d : Int \| d /= 0)`。v2 の `requires (p)` (関数の頭) は関数全体の事前条件で、別の機能 |
| 事後条件 | `ensures \r => q` | `ensures (r => q)` |
| 尺度 | 節の後の `decreasing m` | `decreasing (m)` (関数の頭) |
| 借用 | `borrow x (\r, a => e)`・糖衣 `borrow x as a in e` (`in` の後は本体) | `borrow x as a in r { e }` (`in` の後は領域の名前) |
| C の関数 | `extern "C" link "m" where "sym" f : A -> R` | `extern "C" link "m" { fn f(A) -> R = "sym"; }` |
| 演算子の宣言 | `infixl 6 <+>` | `infixl 6 <+>;` |
| コメント | `--` と `{- … -}` | `--` だけ |
| 字下げ・タブ | 構造を決める | 意味を持たない。タブは書けない (`E1001`) |

v2 で書けない形 (legacy の習慣で書くと誤りになるもの) は、診断が書き直しを案内します。

| 形 | 診断 |
|----|------|
| `f(x, y)` (括弧の呼び出し) | `E1200`。`f x y` を案内する |
| `fn f(x : A) -> B = e;` (`=` の本体) | `E1002`。本体は `{ … }` のブロックにする |
| `fn f(x, y : A)` (名前を並べた仮引数) | `E1005`。1 つの仮引数は 1 つの名前 |
| `(Show a) => T` (型の中の `=>` の制約) | `E1002`。角括弧の制約 `[Show a] -> T` に書き直す |
| `[implicit a]` (種を略した型変数) | `E1002`。`implicit a : Type` か `implicit a : _` と書く |
| `\x -> e` | `E1002`。ラムダは `\x => e` |
| `mutual`・局所の `where` | `E1004`・`E1002` |
| 宣言していない型変数 | `E1101`。宣言の書き方を案内する |
| `{- … -}`・`/* … */` | `E1001`。`--` の行コメントへの書き換えを提案する |

## 3. legacy から v2 への移行: `cirka fmt --to-v2`

`cirka fmt --to-v2` が、legacy のソースを v2 の正準の形に書き換えます。**すべてのファイルが変換できたときだけ**書き込みます
(1 つでも変換できないと、何も書かず、理由を示します)。

```sh
cirka fmt --to-v2 --check src/     # 書き込まずに、変換できないものだけを報告する
cirka fmt --to-v2 src/             # 変換して書き込む (対象のファイルを挙げる)
```

変換のあと、`cirka.toml` の `syntax` を `"v2"` に変える (または `syntax` の行を消す) ことを忘れないでください。
変換したファイルを、v2 として読み直して検査してから、コミットします。

| 変換 | 内容 |
|------|------|
| 複数の節 | `match` 1 つにまとめる。仮引数に、本体の名前とぶつからない名前をつける |
| 型変数 | 自動で束縛されていた型変数を、種つきで宣言する (`implicit a : Type`) |
| `impl` の変数 | 型の変数は `implicit`、値の変数は実行時に渡すので `many`、頭が束縛する変数は `erased` |
| `requires p` | 仮引数の洗練 `refined(d : Int \| p)` にする。名前のない仮引数には名前をつける |
| `ensures \r => q` | `ensures (r => q)` |
| コメント | `{- … -}` は `--` の行コメントにする (コメントは残る) |
| タブ | 空白にする (文字列の中は `\t`) |
| `--no-sorts` | 種を推論せず、`_` と書く |

次の 3 組は、実際の変換の入力 (legacy) と結果 (v2) です。

### 節と `match`・尺度

legacy:

```cirka-legacy,check
-- `cirka fmt --to-v2` (FEAT-0306, ADR-167): the clauses of a function are
-- one `match` in its body, and its parameters are named without capturing
-- a name of the body.
module Main

-- The length.
len : List a -> Int
len [] = 0
len (_ :: xs) = 1 + len xs -- the rest

zipSum : List Int -> List Int -> Int
zipSum (x :: xs) (y :: ys) = x + y + zipSum xs ys
zipSum _ _ = 0

n : Int
n = 5

-- The variable of the clauses names the parameter, renamed in the
-- clauses whose variable is another one.
pick : Int -> Int -> Int
pick x 0 = x
pick y k = y + k

-- `n` of the signature would capture the global in the body.
shift : (n : Int) -> Int
shift m = m + n

-- So would the variable `n` of the second clause.
same : Int -> Int
same 0 = n
same n = n

-- A measure stays with the body.
total
gcdPos : Int -> Int -> Int
gcdPos a b = if b <= 0 then a else gcdPos b (a % b) decreasing b

-- The measure is in the scope of its clause: `k` is the first argument,
-- whose parameter is `a` in the header.
total
down : (a : Int) -> (k : Int) -> Int
down k a = if k <= 0 then a else down (k - 1) a decreasing k

main : IO ()
main = printInt (len [1, 2] + zipSum [1] [2] + pick 1 2 + shift 3 + same 4 + gcdPos 12 8 + down 3 4)
```

v2:

```cirka,check
-- `cirka fmt --to-v2` (FEAT-0306, ADR-167): the clauses of a function are
-- one `match` in its body, and its parameters are named without capturing
-- a name of the body.
module Main;

-- The length.
fn len[implicit a : Type](x0 : List a) -> Int {
  match x0 {
    [] => 0;
    _ :: xs => 1 + len xs; -- the rest
  }
}

fn zipSum(x0 : List Int, x1 : List Int) -> Int {
  match (x0, x1) {
    (x :: xs, y :: ys) => x + y + zipSum xs ys;
    (_, _) => 0;
  }
}

fn n() -> Int { 5 }

-- The variable of the clauses names the parameter, renamed in the
-- clauses whose variable is another one.
fn pick(x : Int, k : Int) -> Int {
  match k {
    0 => x;
    k => x + k;
  }
}

-- `n` of the signature would capture the global in the body.
fn shift(m : Int) -> Int { m + n }

-- So would the variable `n` of the second clause.
fn same(x0 : Int) -> Int {
  match x0 {
    0 => n;
    x0 => x0;
  }
}

-- A measure stays with the body.
total fn gcdPos(a : Int, b : Int) -> Int decreasing (b) {
  if (b <= 0) { a } else { gcdPos b (a % b) }
}

-- The measure is in the scope of its clause: `k` is the first argument,
-- whose parameter is `a` in the header.
total fn down(a : Int, k : Int) -> Int decreasing (a) {
  match (a, k) {
    (k, a) => if (k <= 0) { a } else { down (k - 1) a };
  }
}

fn main() -> IO () {
  printInt (len [1, 2] + zipSum [1] [2] + pick 1 2 + shift 3 + same 4 + gcdPos 12 8 + down 3 4)
}
```

### 型変数・`impl`・契約

legacy:

```cirka-legacy,check
-- `cirka fmt --to-v2` (FEAT-0306, ADR-167): the type variables that the
-- legacy syntax binds implicitly are declared with their sorts, the
-- variables of an `impl` are erased, and `requires` is the refinement of
-- its parameter.
module Main

data Box (a : LType) = MkBox a

data Window : Type where
  MkWindow : (lo : Int) -> (hi : Int) -> Window
  invariant 0 <= lo && lo <= hi

pair : a -> b -> (a, b)
pair x y = (x, y)

unbox : {a : LType} -> (1 b : Box a) -> a
unbox (MkBox x) = x

trait Sized a where
  size : a -> Int

impl Sized (Box a) where
  size _ = 1

divide : (n : Int) -> (d : Int) -> Int
  requires d /= 0
divide n d = n / d

-- An unnamed parameter is named for its refinement.
first : Int -> Int -> Int
  requires True
first a _ = a

width : Window -> Int
width (MkWindow lo hi) = hi - lo

collapse : (w : Window) -> Window
  ensures \r => width r <= width w
collapse (MkWindow lo hi) = MkWindow hi hi

main : IO ()
main = printInt (size (MkBox 3) + fst (pair 1 2) + divide 6 3 + first 1 2 + width (collapse (MkWindow 1 2)))
```

v2:

```cirka,check
-- `cirka fmt --to-v2` (FEAT-0306, ADR-167): the type variables that the
-- legacy syntax binds implicitly are declared with their sorts, the
-- variables of an `impl` are erased, and `requires` is the refinement of
-- its parameter.
module Main;

data Box(a : LType) { MkBox a; }

data Window -> Type {
  MkWindow : (lo : Int) -> (hi : Int) -> Window invariant (0 <= lo && lo <= hi);
}

fn pair[implicit a : Type, implicit b : Type](x : a, y : b) -> (a, b) { (x, y) }

fn unbox[implicit a : LType](lin b : Box a) -> a {
  match b {
    MkBox x => x;
  }
}

trait Sized(a) {
  fn size(a) -> Int;
}

impl[erased a : _] Sized (Box a) {
  fn size(_) { 1 }
}

fn divide(n : Int, refined(d : Int | d /= 0)) -> Int { n / d }

-- An unnamed parameter is named for its refinement.
fn first(a : Int, refined(x1 : Int | True)) -> Int { a }

fn width(x0 : Window) -> Int {
  match x0 {
    MkWindow lo hi => hi - lo;
  }
}

fn collapse(w : Window) -> Window ensures (r => width r <= width w) {
  match w {
    MkWindow lo hi => MkWindow hi hi;
  }
}

fn main() -> IO () {
  printInt
    (size (MkBox 3) + fst (pair 1 2) + divide 6 3 + first 1 2 + width (collapse (MkWindow 1 2)))
}
```

### `impl` の変数 (`many`・`implicit`・`erased`)

値を表す変数 (`n : Int` のように、種が値の型の変数) を `impl` が実行時に使うときは、v2 では `many` と書きます。`implicit` は消去されるからです。

legacy:

```cirka-legacy
-- `cirka fmt --to-v2` (open item 19 of 12-cirkalang.md §9.1): a variable
-- that an `impl` declares with the type of a value is passed at run time,
-- `many` in the v2 syntax, where `implicit` erases it. A type, and a `_`
-- that the head solves as a type, stay `implicit` (BUG-0072); the
-- variables that the head binds are `erased`.
module Main

data Tagged (n : Int) (a : Type) = MkTagged a

trait Width a where
  width : a -> Int

impl {n : Int} -> {a : Type} -> Width (Tagged n a) where
  width _ = n

trait Height a where
  height : a -> Int

impl {n : _} -> {a : _} -> Height (Tagged n a) where
  height _ = n

trait Name a where
  name : a -> String

impl Name (Tagged n a) where
  name _ = "tagged"

data Box a = MkBox a

impl {a : _} -> Show a => Show (Box a) where
  show b = case b of
    MkBox x => "MkBox " ++ show x

main : IO ()
main = do
  print (width (MkTagged 'x' : Tagged 3 Char))
  print (height (MkTagged 'y' : Tagged 4 Char))
  putStrLn (name (MkTagged 'z' : Tagged 5 Char))
  putStrLn (show (MkBox 1))
```

```output
3
4
tagged
MkBox 1
```

v2:

```cirka
-- `cirka fmt --to-v2` (open item 19 of 12-cirkalang.md §9.1): a variable
-- that an `impl` declares with the type of a value is passed at run time,
-- `many` in the v2 syntax, where `implicit` erases it. A type, and a `_`
-- that the head solves as a type, stay `implicit` (BUG-0072); the
-- variables that the head binds are `erased`.
module Main;

data Tagged(n : Int, a : Type) { MkTagged a; }

trait Width(a) {
  fn width(a) -> Int;
}

impl[many n : Int, implicit a : Type] Width (Tagged n a) {
  fn width(_) { n }
}

trait Height(a) {
  fn height(a) -> Int;
}

impl[many n : _, implicit a : _] Height (Tagged n a) {
  fn height(_) { n }
}

trait Name(a) {
  fn name(a) -> String;
}

impl[erased n : _, erased a : _] Name (Tagged n a) {
  fn name(_) { "tagged" }
}

data Box(a) { MkBox a; }

impl[implicit a : _, Show a] Show (Box a) {
  fn show(b) {
    match b {
      MkBox x => "MkBox " ++ show x;
    }
  }
}

fn main() -> IO () do {
  print (width (MkTagged 'x' : Tagged 3 Char));
  print (height (MkTagged 'y' : Tagged 4 Char));
  putStrLn (name (MkTagged 'z' : Tagged 5 Char));
  putStrLn (show (MkBox 1))
}
```

```output
3
4
tagged
MkBox 1
```

## 4. 同じプログラムの 2 つの書き方

同じ意味のプログラムを、2 つの構文で書いて、同じ結果を確かめたテストもあります。次は v2 版です (同じ内容の legacy 版は `tests/cirkalang/run/v010/settled_forms_legacy.cirka` にあります)。

```cirka
-- The forms of the v2 syntax settled in Phase 1-2 (FEAT-0305,
-- 12-cirkalang.md §9.1) run as the same program in the legacy syntax
-- (settled_forms_legacy.cirka): the last item of a block of declarations
-- without its `;`, the names of the arguments of an effect operation
-- (labels), a body that is one `do` without the block around it, a
-- borrow that names its region and `ensures (r => …)`.
module Main;

import Data.Array as A;
import Data.Borrow;
import Std.Effect;

data Shape { Circle Int; Rect Int Int }

trait Describe(a : Type) {
  fn describe(x : a) -> String
}

impl Describe Shape {
  fn describe(s) {
    match s {
      Circle _ => "circle";
      Rect _ _ => "rectangle"
    }
  }
}

fn launch(n : Int) -> IO () {
  if (n == 0) { putStrLn "liftoff" } else do {
    printInt n;
    launch (n - 1)
  }
}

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

-- `r` names the result; the contract holds by evaluation.
fn answer() -> Int ensures (r => r == 42) { 6 * 7 }

-- The name of the argument is a label: `tick : Int -> ()`.
effect Counter {
  fn tick(by : Int) -> ()
}

fn countdown[implicit es : List Type, Has Counter es](n : Int) -> Eff es () {
  if (n == 0) { pure () } else do {
    tick n;
    countdown (n - 1)
  }
}

fn counting[implicit es : List Type, implicit a : Type, Has (State Int) es](m : Eff (Counter :: es) a) -> Eff es a {
  handleWith (\cx => MkCounter (\n => runIn cx (modify (\s => s + n)))) m
}

fn main() -> IO () do {
  putStrLn (describe (Rect 1 1));
  putStrLn (describe (Circle 2));
  launch 3;
  printInt (sumAndSize [10, 20, 30]);
  printInt answer;
  r <- runEff (runState 0 (counting (countdown 10)));
  printInt (snd r)
}
```

```output
rectangle
circle
3
2
1
liftoff
603
42
55
```

## 次のページ

[ai-cheatsheet.md](ai-cheatsheet.md): v2 の 1 ページの早見表です。

---

[目次 (README)](../README.md) | 前: [../book/07-testing-and-debugging.md](../book/07-testing-and-debugging.md) | 次: [ai-cheatsheet.md](ai-cheatsheet.md)
