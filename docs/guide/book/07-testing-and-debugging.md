# テストとデバッグ

[目次 (README)](../README.md) | 前: [06-ffi-and-interop.md](06-ffi-and-interop.md) | 次: [../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md)

この章では、ソースの中にテストを書く方法と、リークや誤りを調べる方法を学びます。

## 1. ソースの中のテスト: `test` と `tests`

テストは、ソースの中に `test "名前" { … }` (または `do { … }`) で書きます。`cirka run` と `cirka build` は、テストを取り除いて実行ファイルを作ります。
`cirka test` が、**テストごとに別のプロセス**で実行し、リーク検査をつけて結果を集計します。

- 失敗は、`assert` の失敗・`panic`・0 でない終了コード・**リーク** (テストが解放しなかったオブジェクト) です。
- 通ったテストの出力は隠れ、失敗したテストの出力だけが表示されます。
- `tests { … }` は、テストのための関数 (`fn`) とテストをまとめるブロックです。`private` な関数もテストできます。
- 使えるアサーションは `assert 条件 "メッセージ"`・`assertEqInt 実際 期待`・`assertEq 実際 期待` (`Eq` と `Show` を持つ型) です。失敗は `panic` になり、テストが失敗します。
- `main` のないモジュールもテストできます。

```cirka
module Main;

fn digits(n : Int) -> List Int {
  if (n < 10) { [n] } else { append (digits (n / 10)) [n % 10] }
}

private fn square(x : Int) -> Int { x * x }

fn main() -> IO () { printInt (length (digits 1203)) }

test "digits returns each decimal digit" do {
  assertEqInt (length (digits 1203)) 4;
  assert (sum (digits 1203) == 6) "sum"
}

tests {
  fn sample() -> List Int { [1, 2, 3] }

  test "private functions can be tested" {
    assert (square 7 == 49 && sum sample == 6) "square"
  }
}
```

```output
4
```

```sh
cirka test digits.cirka                    # すべてのテスト
cirka test --filter=private digits.cirka   # 名前に private を含むものだけ
```

```text
running 2 tests
test Main "digits returns each decimal digit" ... ok
test Main "private functions can be tested" ... ok

test result: ok. 2 passed; 0 failed; 0 filtered out
```

失敗すると、その理由が表示され、終了コードは 1 になります。

```text
running 6 tests
test Main "digits returns each decimal digit" ... ok
test Main "private functions can be tested" ... ok
test Main "a failed assertion fails the test" ... FAILED
test Main "a panic fails the test" ... FAILED
test Main "a non-zero exit fails the test" ... FAILED
test Main "output of a passing test is hidden" ... ok

failures:

---- Main "a failed assertion fails the test" ----
digits: assertion failed: 4 /= 5
exit code 1

---- Main "a panic fails the test" ----
digits: boom
exit code 1

---- Main "a non-zero exit fails the test" ----
exiting
exit code 3

test result: FAILED. 3 passed; 3 failed; 0 filtered out
```

(上の出力は、わざと失敗するテストを加えたファイルの結果です。)

`main` のないモジュールのテストです。`test` は、ほかの場所では普通の名前として使えます。

```cirka,check
-- A module without `main` can be tested; every test passes (FEAT-0306;
-- no_main.cirka in the legacy syntax). `test` is a name, also applied to
-- a string inside an expression.
module Main;

fn twice(f : Int -> Int, x : Int) -> Int { f (f x) }

fn countA(test : String -> Int) -> Int { test "abc" }

test "twice applies the function twice" {
  if (twice (\x => x + 3) 1 == 7) { pure () } else { panic "twice" }
}

test "test is still an ordinary name" {
  let test = 5;
  if (test == 5 && countA strLength == 3) { pure () } else { panic "test" }
}
```

### 能力を受け取るテスト

テストも、`main` と同じように能力を引数に取れます。仮引数に `erased` や名前なし (`_`) も書けます。

```cirka
-- Tests receive the capabilities they ask for (spec-v0.0.7.md §1.2), in
-- the v2 syntax (FEAT-0306; caps.cirka in the legacy syntax).
module Main;

import Std.Fs as Fs;
import Std.Time as T;
import Std.Process (processId);

-- Without capabilities, the program itself reaches nothing outside.
fn main() -> IO () { putStrLn "caps" }

test "a test can write and read files" (fs : Cap FileSystem) do {
  pid <- processId;
  let path = "/tmp/cirka-test-caps-v2-" ++ show pid ++ ".txt";
  w <- Fs.writeFile fs path "written";
  r <- Fs.readFile fs path;
  d <- Fs.removeFile fs path;
  assert (isOk w && isOk d) "write and remove";
  match r {
    Ok s => assert (s == "written") "read back";
    Err e => panic (show e);
  }
}

test "erased and unnamed capabilities" (erased clk : Cap Clock, _ : Cap Random) do {
  t0 <- T.monotonic clk;
  t1 <- T.monotonic clk;
  assert (t1 >= t0) "monotonic"
}

test "a test without capabilities runs twice" { assertEqInt (1 + 1) 2 }
```

```output
caps
```

### 効果を偽のハンドラでテストする

効果を使う処理は、本物のハンドラ (時計の能力が要る) の代わりに、偽のハンドラを付けてテストできます。偽のタイマーは、読むたびに 1 進みます。

```cirka
-- Code that uses an effect is tested with a fake handler, without the
-- capability its real handler needs (spec-v0.0.7.md §2.6), in the v2
-- syntax (FEAT-0306; effects.cirka in the legacy syntax).
module Main;

import Std.Effect;
import Std.Time as T;

effect Timer { fn now() -> Int; }

-- Reads the timer until `n` has passed since `t0`; the number of reads.
fn waitFrom[implicit es : List Type, Has Timer es](n : Int, t0 : Int, k : Int) -> Eff es Int do {
  t <- now;
  if (t - t0 >= n) { pure k } else { waitFrom n t0 (k + 1) }
}

fn waitTicks[implicit es : List Type, Has Timer es](n : Int) -> Eff es Int do {
  t0 <- now;
  waitFrom n t0 2
}

-- The real timer, from the capability.
fn realTimer[implicit es : List Type, implicit a : Type](
  erased clk : Cap Clock,
  m : Eff (Timer :: es) a
) -> Eff es a {
  handle (MkTimer (T.monotonic clk)) m
}

-- A fake timer that advances by one at each read.
fn fakeTimer[implicit es : List Type, implicit a : Type, Has (State Int) es](
  m : Eff (Timer :: es) a
) -> Eff es a {
  handleWith (\cx => MkTimer (runIn cx (do { t <- get; put (t + 1); pure t }))) m
}

fn main(clk : Cap Clock) -> IO () do {
  k <- runEff (realTimer clk (waitTicks 0));
  print k
}

test "the fake timer is read once per tick" do {
  r <- runEff (evalState 0 (fakeTimer (waitTicks 5)));
  assertEqInt r 6
}

test "the fake timer starts where it is told" do {
  r <- runEff (runState 100 (fakeTimer (waitTicks 2)));
  assertEqInt (snd r) 103
}
```

```output
2
```

## 2. 契約のテストと実行時の検査

`cirka test --contracts=check` では、Z3 で示せなかった契約が実行時に検査されます。事前条件が壊れると、それを壊したテストが失敗します。
既定の `--contracts=verify` では、示せない事前条件 (下の `clamp lo 0 5` や `half n`) は `E0501` で拒否されます。このプログラムは `--contracts=check` を付けて検査します。

```cirka,check,flags=--contracts=check
-- Contracts in tests (FEAT-0306): with `--contracts=check`, what cannot be
-- proved is checked at run time, and a broken precondition fails the test
-- that breaks it.
module Main;

import Std.Process (processId);

fn clamp(lo : Int, hi : Int, x : Int) -> Int requires (lo <= hi) ensures (r => lo <= r && r <= hi) {
  if (x < lo) { lo } else if (x > hi) { hi } else { x }
}

fn half(n : Int) -> Int requires (n % 2 == 0) { n / 2 }

test "a precondition that holds" { assertEqInt (clamp 0 10 42) 10 }

test "partial applications carry the precondition" {
  assertEqInt (sum (map (clamp 0 3) [1, 5, -2])) 4
}

test "a broken precondition fails the test" do {
  pid <- processId;
  let lo = pid + 10;
  assertEqInt (clamp lo 0 5) 5
}

test "a precondition is checked at each call" do {
  printInt (sum (map (\n => half n) [2, 3]))
}
```

```text
running 4 tests
test Main "a precondition that holds" ... ok
test Main "partial applications carry the precondition" ... ok
test Main "a broken precondition fails the test" ... FAILED
test Main "a precondition is checked at each call" ... FAILED

failures:

---- Main "a broken precondition fails the test" ----
contracts: contract violated in `Main.test$2`: precondition of `Main.clamp`: (pid + 10) <= 0
exit code 1

---- Main "a precondition is checked at each call" ----
contracts: contract violated in `Main.test$3`: precondition of `Main.half`: (n % 2) == 0
exit code 1

test result: FAILED. 2 passed; 2 failed; 0 filtered out
```

## 3. リークの検査

`cirka test` は、各テストでリークを検査します。オブジェクトを残すテストは、終了コードが 0 でも失敗です。

```cirka,check
-- The leak check of `cirka test` (FEAT-0306): a test that leaves objects
-- alive fails even though it exits with 0 (leak.cirka in the legacy
-- syntax).
module Main;

import Foreign;

extern "C" {
  fn mkIntFn(Int -> Int) -> IO (FunPtr (Int -> Int)) = "wrapper";
}

test "a freed callback leaks nothing" do {
  f <- mkIntFn (\x => x + 1);
  freeFunPtr f
}

test "a callback that is never freed leaks its closure" do {
  k <- pure 3;
  f <- mkIntFn (\x => x + k);
  pure ()
}
```

```text
running 2 tests
test Main "a freed callback leaks nothing" ... ok
test Main "a callback that is never freed leaks its closure" ... FAILED

failures:

---- Main "a callback that is never freed leaks its closure" ----
cirka: leaked object #4 kind=1 tag=1 size=16
cirka: 1 objects leaked

test result: FAILED. 1 passed; 1 failed; 0 filtered out
```

自分のプログラムのリークは、デバッグ用のランタイムで調べます。

```sh
CIRKA_LEAK_CHECK=1 cirka run --runtime=debug prog.cirka    # 終了時に残ったオブジェクトを報告する
CIRKA_ALLOC=system valgrind --error-exitcode=1 ./prog      # malloc/free に切り替えて valgrind にかける
```

リークの原因は、ほとんどの場合、終了処理を持つ線形な値を捕らえたクロージャ・部分適用・動作を使わなかったこと (`W0308`)、`FunPtr` を `freeFunPtr` で解放しなかったこと、
(aCHC では) 循環するデータです。

## 4. 診断を読む・機械で読む

- 診断は、コード (`E1200` のような番号)・位置・説明・案内 (`help`) からなります。コードは、設計書とこのガイドで引けます。
- `--error-format=json` を付けると、診断が標準エラー出力に JSON の行で出ます。修正案 (`suggestions`) が付く診断があり、AI エージェントが 1 ターンで直すのに使えます。

```sh
cirka check --error-format=json prog.cirka
```

- **ホール**: 式の代わりに `?名前` と書くと、`E1211` で、その場所の目標の型と使える変数が表示されます。型を調べながら書くときに使います。

```cirka,fail=E1211
module Main;

fn f(n : Int) -> (Int, Bool) { ?todo }

fn main() -> IO () { pure () }
```

- `--dump=rn,tt` は、名前解決の後の形と、推敲した TT を出します (`core`・`mir`・`llvm` も選べます)。`--time-passes` は各段階の時間を出します。

## 5. 整形と Linter

```sh
cirka fmt prog.cirka            # 書き換えて整形する
cirka fmt --check prog.cirka    # 整形が要るファイルを挙げる (CI 向け)。要るなら終了コード 1
cirka lint prog.cirka           # 警告を出す。--fix で安全な修正を書く
```

Linter の警告には、使わない `import` (`W1401`)・使わない局所の変数 (`W1402`)・使わない `private` (`W1403`)・隠された変数 (`W1404`)・
到達しない分岐 (`W1405`)・意味のない契約 (`W1406`)・余分な括弧 (`W1407`)・余分な `do` (`W1408`) があります。

エディタには、Language Server を使います (`cirka lsp --stdio`)。

## 次の章

[../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md): v0.0.x の構文 (legacy) と v2 の対比と、移行の方法です。

---

[目次 (README)](../README.md) | 前: [06-ffi-and-interop.md](06-ffi-and-interop.md) | 次: [../syntax/legacy-vs-v2.md](../syntax/legacy-vs-v2.md)
