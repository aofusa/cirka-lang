# 代数的データ型・暗黙の引数・トレイト

[目次 (README)](../README.md) | 前: [01-basics.md](01-basics.md) | 次: [03-ownership-and-borrowing.md](03-ownership-and-borrowing.md)

この章では、自分の型を `data` で作り、`trait` と `impl` で型ごとの振る舞いを書きます。型変数の宣言 (`[implicit a : Type]`) もここで学びます。

## 1. `data`: 代数的データ型

`data` は、構築子 (値の作り方) を並べて型を作ります。構築子は `名前 フィールドの型 …;` と書きます。

```text
data Shape { Circle Int; Rect Int Int; }          -- フィールドの形
data Pair(a : Type, b : Type) -> Type { MkPair a b; }   -- 型の引数を持つ
```

- 構築子の最後の `;` は省けます (`data T { A; B }`)。
- 型の引数は `data Box(a) { MkBox a; }` のように丸括弧に書きます。
- 値は構築子を関数のように適用して作り (`Rect 2 3`)、`match` で取り出します。

## 2. 暗黙の引数と型変数

型の中の小文字の名前 (型変数) は、**宣言してから使います**。宣言していない名前は `E1101` (見つからない名前) になります。
関数の角括弧 `[ … ]` に書きます。

| 書き方 | 意味 |
|--------|------|
| `[implicit a : Type]` | 型変数 `a`。呼び出しの引数の型から自動で決まる (実行時には存在しない) |
| `[implicit n : _]` | 種 (`n` の型) を推論する型変数 |
| `[Show a]` | 制約 (インスタンスの引数)。`a` に `Show` のインスタンスが要る |
| `[implicit a : Type, Show a]` | 組み合わせる。コンマで区切る |

型変数を `[implicit a]` と略して書くことはできません (`: Type` か `: _` が要ります)。
制約は `Show a => …` ではなく、必ず角括弧の中に書きます。

次のプログラムは、データ型・トレイト・`impl`・`match`・`if`・ラムダ・暗黙の引数を一度に使います。

```cirka
module Main;

data Shape { Circle Int; Rect Int Int; }

data Pair(a : Type, b : Type) -> Type { MkPair a b; }

trait Describe(a : Type) {
  fn describe(a) -> String;
}

impl Describe Shape {
  fn describe(s) {
    match s {
      Circle _ => "circle";
      Rect _ _ => "rectangle";
    }
  }
}

fn area(s : Shape) -> Int {
  match s {
    Circle r => 3 * r * r;
    Rect w h => w * h;
  }
}

fn first[implicit a : Type, implicit b : Type](p : Pair a b) -> a {
  match p { MkPair x _ => x; }
}

fn sumAreas(xs : List Shape) -> Int {
  match xs {
    Nil => 0;
    x :: rest => area x + sumAreas rest;
  }
}

fn main() -> IO () {
  do {
    let shapes = [Circle 1, Rect 2 3];
    printInt (sumAreas shapes);
    putStrLn (describe (Rect 1 1));
    printInt (first (MkPair 7 "seven"));
    let twice = \(x : Int) => x + x;
    printInt (twice 21);
    if (sumAreas shapes > 5) { putStrLn "big" } else { putStrLn "small" }
  }
}
```

```output
9
rectangle
7
42
big
```

## 3. トレイト

`trait` は、型に対して持つべき関数 (メソッド) の組です。`impl` で型ごとの実装を書きます。

- `trait Name(a) { fn method(a) -> R; }`: メソッドの型だけを書いた宣言。引数は型だけでもかまいません。
- メソッドには既定の定義を書けます。`impl` で上書きしてもしなくてもかまいません。
- `impl Trait Type { fn method(x0) { … } }`: `impl` のメソッドの仮引数には、型を書きません (型はトレイトから決まります)。
- 関数に制約をつけるには、角括弧に `Area a` のように書きます。
- 型に対するトレイトの実装 (`impl`) は、トレイトか型を定義したモジュールにだけ書けます (孤児の `impl` は `E1251`)。
- インスタンスがなければ `E1253` です。

```cirka
module Main;

-- A trait with a default method, used through a constrained function.
trait Area(a) {
  fn area(a) -> Int;
  fn twice(x : a) -> Int { area x * 2 }
}

data Shape { Circle Int; Rect Int Int; }

impl Area Shape {
  fn area(x0) {
    match x0 {
      Circle r => 3 * r * r;
      Rect w h => w * h;
    }
  }
}

data Square { MkSquare Int; }

impl Area Square {
  fn area(x0) {
    match x0 {
      MkSquare s => s * s;
    }
  }
  fn twice(x0) {
    match x0 {
      MkSquare s => s * s * 10;
    }
  }
}

fn both[implicit a : Type, Area a](x : a, y : a) -> Int { area x + twice y }

fn main() -> IO () do {
  printInt (area (Rect 2 3));
  printInt (twice (Circle 1));
  printInt (twice (MkSquare 2));
  printInt (both (Rect 1 2) (Rect 3 4));
  printInt (both (MkSquare 1) (MkSquare 2))
}
```

```output
6
6
40
26
41
```

インスタンスのない型にトレイトのメソッドを使うと、コンパイルできません。

```cirka,fail=E1253
module Main;

data Opaque { MkOpaque; }

fn main() -> IO () { putStrLn (show MkOpaque) }
```

### スーパートレイト

トレイトの角括弧に、スーパートレイトの制約を書きます (`trait Greet[Named a](a : Type)`)。`Greet a` があれば `Named a` のメソッドも使えます。

```cirka
module Main;

-- A method of a supertrait is reachable from a subtrait's constraint.
trait Named(a) {
  fn name(a) -> String;
}

trait Greet[Named a](a : Type) {
  fn greet(x : a) -> String { "hello, " ++ name x }
}

data Cat { MkCat; }
data Dog { MkDog; }

impl Named Cat {
  fn name(_) { "cat" }
}

impl Named Dog {
  fn name(_) { "dog" }
}

impl Greet Cat {}

impl Greet Dog {
  fn greet(x) { name x ++ "!" }
}

fn announce[implicit a : Type, Greet a](x : a) -> IO () do {
  putStrLn (name x);
  putStrLn (greet x)
}

-- `Ord` has `Eq` as a supertrait.
fn count[implicit a : Type, Ord a](x : a, x1 : List a) -> Int {
  match x1 {
    [] => 0;
    y :: ys => (if (x == y) { 1 } else { 0 }) + count x ys;
  }
}

fn main() -> IO () do {
  announce MkCat;
  announce MkDog;
  printInt (count 2 [1, 2, 2, 3])
}
```

```output
cat
hello, cat
dog
dog!
2
```

## 4. `deriving`

`deriving (Eq, Ord, Show)` は、データ型のインスタンスを自動で作ります。`deriving` は型の頭 (構築子のブロックの前) に書きます。
線形な型 (`-> LType` と宣言した型や、線形なフィールドを持つ型) では、`Drop` と `Release` も導出できます (共有できる型に書くと `E1258`。[03-ownership-and-borrowing.md](03-ownership-and-borrowing.md))。

```cirka
module Main;

data Color deriving (Eq, Ord, Show) { Red; Green; Blue }

data Version deriving (Eq, Ord, Show) { MkVersion Int Int }

fn main() -> IO () do {
  putStrLn (show Green);
  putStrLn (show (Red == Red && Red /= Blue));
  putStrLn (show (compare Red Blue));
  putStrLn (show (max Green Blue));
  putStrLn (show (MkVersion 1 2 < MkVersion 1 3));
  putStrLn (show (MkVersion 2 0 <= MkVersion 1 9))
}
```

```output
Green
True
LT
Blue
True
False
```

## 5. 型の形で書く `data`

構築子を `名前 : 型;` と書くこともできます。型の引数が値に依存する型 (添字のある型) は、この形で書きます。
次の章 ([04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md)) の `Vect` がその例です。

## 次の章

[03-ownership-and-borrowing.md](03-ownership-and-borrowing.md): CirkaLang の所有権と借用を、Rust と比べながら学びます。

---

[目次 (README)](../README.md) | 前: [01-basics.md](01-basics.md) | 次: [03-ownership-and-borrowing.md](03-ownership-and-borrowing.md)
