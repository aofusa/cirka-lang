# 基本の構文

[目次 (README)](../README.md) | 前: [02-quickstart.md](../02-quickstart.md) | 次: [02-data-and-traits.md](02-data-and-traits.md)

この章では、関数・型・`match`・`do`・モジュール・エラーの扱いを学びます。コードは v2 の構文です。

## 1. 関数と型

関数は `fn` で定義します。仮引数にはすべて名前と型を書き、`->` の後に結果の型を書きます。本体は `{ … }` のブロックです。

```text
fn 名前(仮引数 : 型, …) -> 結果の型 { 本体 }
```

- 関数の呼び出しは**並置**です。`f x y` と書き、`f(x, y)` とは書きません (`f(x, y)` は組への適用になり、`E1200` で書き直しを案内されます)。
- ブロックの値は最後の式です。ブロックの中に書けるのは `let` と最後の式だけで、副作用の並びは `do { … }` に書きます。
- 基本の型は `Int`・`Float`・`Bool`・`Char`・`String`・`Nat`・`List a`・`Maybe a`・組 `(a, b)`・関数 `a -> b` です。
- コメントは `--` から行末までです。ブロックコメントはありません。
- 字下げに意味はありません。タブは書けません。

次は、文字列・文字・数のプログラムです。`match` は、リテラル・変数・`_` で照合できます。

```cirka
module Main;

fn greet(name : String) -> String {
  match name {
    "world" => "Hello, world!";
    name => "Hi, " ++ name;
  }
}

fn classify(c : Char) -> String {
  match c {
    'a' => "letter a";
    c => "other " ++ showChar c;
  }
}

fn main() -> IO () do {
  putStrLn (greet "world");
  putStrLn (greet "CirkaLang");
  putStrLn (showInt 0 ++ " " ++ showInt (-1234567) ++ " " ++ showInt 9000000000);
  putStrLn (showFloat 1.5 ++ " " ++ showFloat (sqrt 16.0));
  putStrLn (classify 'a');
  putStrLn (classify 'あ');
  printInt (strLength "héllo");
  printInt (if (strEq "abc" "abc") { 1 } else { 0 });
  putChar 'λ';
  putChar '\n';
  putStr "no newline";
  putStrLn ""
}
```

```output
Hello, world!
Hi, CirkaLang
0 -1234567 9000000000
1.5 4
letter a
other あ
6
1
λ
no newline
```

- 文字列は UTF-8 です。`strLength "héllo"` は文字ではなくバイトの数 (6) です。
- `if (条件) { … } else { … }` は、括弧と `else` が必須です。`if` は式で、値を持ちます。
- `++` は文字列とリストの連結です。

## 2. `match` と再帰

`match 式 { パターン => 式; … }` で場合分けします。選択肢は `;` で区切り、**すべての場合を網羅**しなければなりません (欠けると `E1230`)。`partial fn` と宣言した関数だけは、欠けた場合に来ると実行時に `panic` します。
関数は、自分自身を呼んで再帰できます。

```cirka
module Main;

fn fib(n : Int) -> Int {
  match n {
    0 => 0;
    1 => 1;
    n => fib (n - 1) + fib (n - 2);
  }
}

fn main() -> IO () do {
  printInt (fib 25);
  mapM_ (\n => printInt (fib n)) (range 0 10)
}
```

```output
75025
0
1
1
2
3
5
8
13
21
34
55
```

網羅していない `match` は、欠けた場合を示して拒否されます。

```cirka,fail=E1230
module Main;

fn g(x0 : List Int, x1 : Maybe Int) -> Int {
  match (x0, x1) {
    (Nil, Nothing) => 0;
    (x :: _, Just y) => x + y;
  }
}

fn main() -> IO () { pure () }
```

`match (x0, x1)` のように変数の組を照合すると、列ごとの照合になります。`Nil` と `[]` は同じ空のリスト、`x :: rest` は先頭と残りです。

## 3. 高階関数とラムダ

関数は値です。`\x => 式` がラムダで、複数の仮引数は `\x, y => 式` と書きます。型の中の小文字の名前 (型変数) は、**必ず宣言**します。
`[implicit a : Type]` で宣言した型変数は、呼び出しのときに型から自動で決まります (くわしくは [02-data-and-traits.md](02-data-and-traits.md))。

```cirka
module Main;

fn twice[implicit a : Type](f : a -> a, x : a) -> a { f (f x) }

fn adder(n : Int) -> Int -> Int { \x => x + n }

fn compose(fs : List (Int -> Int), x : Int) -> Int { foldr (\f, acc => f acc) x fs }

fn main() -> IO () do {
  let xs = range 1 20;
  let ys = map (\x => x * x) xs;
  printInt (sum ys);
  printInt (length (filter (\x => x % 3 == 0) xs));
  printInt (twice (adder 10) 1);
  printInt (compose (map adder [1, 2, 3]) 100);
  printInt (sum (reverse (map (\x => x - 1) [5, 6, 7])));
  printInt (foldl (\acc, x => acc * 10 + x) 0 [1, 2, 3, 4])
}
```

```output
2870
6
21
106
15
1234
```

`map`・`filter`・`foldl`・`foldr`・`sum`・`length`・`reverse`・`range` などは Prelude にあり、`import` なしで使えます。

## 4. `do` と `IO`

副作用のある動作は、`IO a` 型を持ちます。`do { … }` は動作を順に実行するブロックで、文は `;` で区切ります。

| 文 | 意味 |
|----|------|
| `x <- 動作;` | 動作を実行し、結果を `x` に束縛する |
| `let x = 式;` | 純粋な値を束縛する |
| `動作;` | 動作を実行し、結果は捨てる |
| 最後の動作 | `do` ブロック全体の結果 |

本体が 1 つの `do` だけなら、外側の `{ }` を省けます (`fn main() -> IO () do { … }`)。

標準入力を読むプログラムです。`readInt` は 1 つの整数を読みます。入力が要るので実行はせず、検査だけにします。

```cirka,check
module Main;

fn readN(n : Int) -> IO Int {
  match n {
    0 => pure 0;
    n => do {
      x <- readInt;
      rest <- readN (n - 1);
      pure (x + rest)
    };
  }
}

fn main() -> IO () do {
  n <- readInt;
  s <- readN n;
  printInt s
}
```

```sh
printf '4\n10 20\n-5\n  100\n' | cirka run read.cirka    # 125
```

`pure x` は、値 `x` を何もしない動作にします。`IO` の外の純粋な関数からは、`IO` の動作を実行できません。

## 5. モジュール

1 ファイルが 1 モジュールで、拡張子は `.cirka` です。`module A.B;` はソースルートの `A/B.cirka` に置きます。
`module` の宣言は最初に書き、`import` はその後ろ、ほかの宣言の前に書きます。

| 書き方 | 意味 |
|--------|------|
| `import Data.Array;` | 公開されている名前をすべて取り込む |
| `import Data.Array (size, fromList);` | 並べた名前だけを修飾なしで取り込む |
| `import Data.Array as A;` | `A.size` のように、別名の修飾つきで使う |

- 宣言は既定で公開です。`private` を付けるとそのモジュールの中だけで使えます。
- 名前が衝突したら、使った所で曖昧になります (`E1102`)。修飾名 (`A.size`) で区別します。
- `Prelude` は暗黙に import されます。

付属のライブラリには `Data.*` (`Nat`・`Fin`・`Vect`・`Array`・`Array.Unboxed`・`Vec`・`String`・`Borrow`・`Region`・`Lazy`)、
`Std.*` (`IO`・`Fs`・`Env`・`Process`・`Time`・`Thread`・`Async`・`Net`・`Os`・`Math`・`Random`・`Effect`・`Session`)、`Linalg`、`Vulkan` があります。

## 6. エラーの扱い

CirkaLang には例外がありません。起こりうる失敗は、値 (`Maybe a`・`Result e a`) で返すのが基本です。

| 方法 | 使いどころ |
|------|-----------|
| `Maybe a` (`Just x` / `Nothing`) | 値があるかないか |
| `Result e a` (`Ok x` / `Err e`) | 失敗の理由が要る失敗 |
| `panic "message"` | 起きてはいけないこと (プログラムのバグ)。終了コード 1 で終わる |
| `exit n` | 終了コードを決めて終わる (0〜255 の外は 255) |

`Result` では、`IO` の `do` の文で `式?` と書くと、`Err e` のときその `do` ブロックを `pure (Err e)` で終えます (`Ok` なら値を取り出して続けます)。ブロックの型は `IO (Result e a)` でなければなりません (違えば `E1260`)。

```cirka
module Main;

data ParseError deriving (Show) { BadDigit Int; Empty }

fn digit(c : Int) -> Result ParseError Int {
  if (c >= 48 && c <= 57) { Ok (c - 48) } else { Err (BadDigit c) }
}

fn parse(s : String, i : Int, acc : Int) -> Result ParseError Int {
  if (i >= strLength s) {
    Ok acc
  } else do {
    d <- digit (primStrIndex s i);
    parse s (i + 1) (acc * 10 + d)
  }
}

fn parseNum(s : String) -> Result ParseError Int {
  if (strLength s == 0) { Err Empty } else { parse s 0 0 }
}

fn addAll(a : String, b : String) -> IO (Result ParseError Int) do {
  x <- parseNum a?;
  y <- parseNum b?;
  putStrLn ("both parsed: " ++ show x ++ " " ++ show y);
  pure (Ok (x + y))
}

fn report(r : Result ParseError Int) -> IO () {
  match r {
    Ok n => putStrLn ("ok " ++ show n);
    Err e => putStrLn ("error " ++ show e);
  }
}

fn main() -> IO () do {
  r1 <- addAll "12" "30";
  report r1;
  r2 <- addAll "12" "3x";
  report r2;
  r3 <- addAll "" "1";
  report r3;
  printInt (unwrapOr 0 (parseNum "77"));
  printInt (expect "bad number" (parseNum "41"))
}
```

```output
both parsed: 12 30
ok 42
error BadDigit 120
error Empty
77
41
```

`panic` と `exit` は、プログラムを終わらせます。どちらも終了コードが 0 ではないので、実行はせず検査だけにします。

```cirka,check
module Main;

fn check(n : Int) -> Int { if (n > 3) { panic "too big" } else { n } }

fn stop() -> IO () { exit 3 }

fn main() -> IO () do {
  printInt (check 1);
  putStrLn "before";
  stop;
  printInt (check 5)
}
```

## 7. 演算子

| 優先順位 | 演算子 | 結合 |
|----------|--------|------|
| (強い) | 関数の適用 `f x` | 左 |
| 9 | `.` (関数の合成) | 右 |
| 7 | `*` `/` `%` `*.` `/.` | 左 |
| 6 | `+` `-` `++` `+.` `-.` | 左 |
| 5 | `::` | 右 |
| 4 | `==` `/=` `<` `<=` `>` `>=` `==.` `<.` `<=.` `>.` `>=.` | なし |
| 3 | `&&` | 右 |
| 2 | `\|\|` | 右 |
| 1 | `>>=` `>>` | 左 |
| 0 | `$` | 右 |

- 演算子は `infixl 6 <+>;` のように宣言します。宣言のない演算子は `infixl 9` です。
- 等式の命題を書く `===` は、これらより弱い演算子です ([04-dependent-types-and-proofs.md](04-dependent-types-and-proofs.md))。
- `=` は定義と束縛だけに使います。比べるときは `==` です。

## 次の章

[02-data-and-traits.md](02-data-and-traits.md): 自分でデータ型とトレイトを定義します。

---

[目次 (README)](../README.md) | 前: [02-quickstart.md](../02-quickstart.md) | 次: [02-data-and-traits.md](02-data-and-traits.md)
